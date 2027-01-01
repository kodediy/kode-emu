//! Slices pieces and looks at what the G-code leaves, with the reader that shares nothing with the writer.
use std::ops::RangeInclusive;

use kode_slicer::{
    check::{check, Report},
    gcode::{shape, write, Print, Printer, A1, A1_MINI, P1S, PLA, VORON_350},
    mesh::{read_stl, volume, Tri},
    pack::{link, pack},
    plan::{plan, How, Use},
};

fn block(lo: [f64; 3], hi: [f64; 3]) -> Vec<Tri> {
    let p = |i: usize| std::array::from_fn(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] });
    let faces = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    faces.iter().flat_map(|f| [[p(f[0]), p(f[1]), p(f[2])], [p(f[0]), p(f[2]), p(f[3])]]).collect()
}

fn slice(t: &[Tri], how: &How) -> (Print, Report) {
    let plan = plan(t, how);
    let plans = [&plan];
    let print = write(&plans, how, &VORON_350, &PLA).unwrap();
    let shapes: Vec<_> = (0..print.layers).map(|i| shape(&plans, &print.places, i)).collect();
    let (report, _) = check(&print.gcode, &shapes, how.height, VORON_350.bed, VORON_350.corner_out);
    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert!(report.outside.all < 1. && report.bare.all < report.edge * 0.025, "{report:?}");
    (print, report)
}

#[test]
fn a_solid_block_weighs_what_it_should() {
    let t = block([0.; 3], [20., 15., 6.]);
    let (print, _) = slice(&t, &How { walls: 99, ..How::to(Use::Use) });
    let solid = volume(&t) * PLA.density;
    assert!((solid * 0.95..solid * 1.01).contains(&(print.grams - 0.05)), "{} {solid}", print.grams);
}

#[test]
fn a_thin_wall_is_filled_whatever_its_width() {
    for wide in [0.5, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.5, 2.0, 2.4] {
        let t = block([0.; 3], [30., wide, 2.]);
        let (_, r) = slice(&t, &How::to(Use::Use));
        let put: f64 = r.plastic.iter().filter(|(k, _)| *k != "Skirt").map(|(_, v)| v).sum();
        assert!((0.78..1.03).contains(&(put / volume(&t))), "{wide} mm: {}", put / volume(&t));
    }
}

#[test]
fn what_is_held_at_both_ends_is_a_bridge() {
    let legs = [block([0.; 3], [6., 10., 4.]), block([16., 0., 0.], [22., 10., 4.])].concat();
    let (_, r) = slice(&[legs, block([0., 0., 4.], [22., 10., 6.])].concat(), &How::to(Use::Use));
    assert!(r.plastic.contains_key("Bridge") && !r.plastic.contains_key("Support"), "{:?}", r.plastic);
}

#[test]
fn what_is_held_at_one_end_gets_a_support() {
    let t = [block([0.; 3], [6., 10., 4.]), block([0., 0., 4.], [22., 10., 6.])].concat();
    let (_, r) = slice(&t, &How::to(Use::Use));
    assert!(r.plastic.contains_key("Support") && r.in_air.all < 3., "{r:?}");
    let plans = plan(&t, &How { supports: false, ..How::to(Use::Use) });
    assert!(plans.layers.iter().all(|l| l.parts.len() == 1));
}

#[test]
fn a_real_piece_comes_out_whole() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/line-follower/hardware/models/pivot.stl");
    let t = kode_slicer::plan::lay(&read_stl(&std::fs::read(file).unwrap()).unwrap());
    for what in [Use::Try, Use::Use, Use::Strong] {
        slice(&t, &How::to(what));
    }
}

#[test]
fn a_bambu_lab_file_has_all_its_papers() {
    // How far it may go in its own steps: from the wiper, at the left, to behind the bed.
    for (printer, x, y) in
        [(P1S, 18. ..=240., -3. ..=265.), (A1, -48.2..=153., -0.5..=254.), (A1_MINI, -13.5..=113., -2.5..=175.)]
    {
        bambu(&printer, x, y);
    }
}

fn bambu(printer: &Printer, reach_x: RangeInclusive<f64>, reach_y: RangeInclusive<f64>) {
    // Big enough to have to move out of the corner that a P1S keeps free.
    let t = block([0.; 3], [printer.bed[0] * 0.88, printer.bed[1] * 0.78, 1.]);
    let how = How::to(Use::Use);
    let plan = plan(&t, &how);
    let plans = [&plan];
    let print = write(&plans, &how, printer, &PLA).unwrap();
    let shapes: Vec<_> = (0..print.layers).map(|i| shape(&plans, &print.places, i)).collect();
    let (r, _) = check(&print.gcode, &shapes, how.height, printer.bed, printer.corner_out);
    assert!(r.faults.is_empty() && r.outside.all < 1., "{r:?}");

    // Its own steps: nothing left to fill, inside what it reaches, and at the end above the piece.
    let g = &print.gcode;
    assert!(!g.contains(['{', '}', '@']) && !g.contains("SET_"));
    let (start, end) = (g.split("; CHANGE_LAYER").next().unwrap(), g.split(";END").nth(1).unwrap());
    let axis = |text: &str, a: char| -> Vec<f64> {
        let moves = text.lines().filter(|l| l.starts_with("G1 "));
        moves.flat_map(|l| l.split(' ').filter_map(|w| w.strip_prefix(a)?.parse().ok()).collect::<Vec<_>>()).collect()
    };
    for text in [start, end] {
        assert!(axis(text, 'X').iter().all(|x| reach_x.contains(x)));
        assert!(axis(text, 'Y').iter().all(|y| reach_y.contains(y)));
    }
    assert!(axis(end, 'Z').iter().all(|z| (3. ..=printer.bed[2]).contains(z)));
    assert_eq!(g.lines().filter(|l| l.starts_with("M991 S0 P") && !l.ends_with("-1")).count(), print.layers);

    let file = pack(&print, &plans, &[&t], &how, printer, &PLA).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut read = |name: &str| {
        let mut out = vec![];
        std::io::Read::read_to_end(&mut zip.by_name(name).unwrap(), &mut out).unwrap();
        out
    };
    assert_eq!(read("Metadata/plate_1.gcode"), g.as_bytes());
    assert_eq!(read("Metadata/plate_1.gcode.md5").len(), 32);
    assert!(read("Metadata/plate_1.png").starts_with(b"\x89PNG"));
    let settings: serde_json::Value = serde_json::from_slice(&read("Metadata/project_settings.config")).unwrap();
    assert_eq!(settings["print_compatible_printers"][0], settings["printer_settings_id"]);
    assert!(pack(&print, &plans, &[], &how, &VORON_350, &PLA).is_err());
    let to = link("/tmp/a b.gcode.3mf", "brazo ñ");
    assert_eq!(to, "bambu-connect://import-file?path=%2Ftmp%2Fa%20b.gcode.3mf&name=brazo%20%C3%B1&version=1.0.0");
}
