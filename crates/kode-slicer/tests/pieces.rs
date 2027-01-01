//! Slices pieces and looks at what the G-code leaves, with the reader that shares nothing with the writer.
use std::ops::RangeInclusive;

use kode_slicer::{
    check::{check, hits, Report},
    gcode::{shape, write, write_reels, Print, Printer, Reel, A1, A1_MINI, P1S, PLA, VORON_350},
    mesh::{read_stl, volume, Tri},
    pack::{link, pack},
    plan::{plan, How, Use},
    printer_file,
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

/// Not a real one.
const MADE_UP: &str = r#"{
    "format": 1, "name": "Made up", "talks": "anycubic", "nozzle": 0.4,
    "bed": { "wide": 300, "deep": 200, "high": 200 },
    "moves": { "accel": 8000, "travel": 300, "corner": 8, "retract": 0.5, "retract_speed": 30, "melts": 15, "ready": 60 },
    "most": { "nozzle": 300, "bed": 100 },
    "plastics": {
        "PLA": { "nozzle": 215, "bed": 55, "density": 1.24, "fan": 100, "layer": 5 },
        "PETG": { "nozzle": 240, "bed": 70, "density": 1.27, "fan": 50, "layer": 5 }
    },
    "start": ["READY {nozzle} {bed}"], "end": ["G1 Z{clear} F600", "M104 S0", "M140 S0 ; the bed"],
    "reels": { "count": 3, "change": ["T{reel}"], "seconds": 100, "purge": 200 },
    "beside": { "around": 40, "under": 10 },
    "from": { "bed": "a", "moves": "a", "most": "a", "plastics": "a", "start": "a", "end": "a", "reels": "a", "beside": "a" }
}"#;

fn in_colours(sizes: &[[f64; 3]], uses: &[usize]) -> (Print, Report, Vec<String>) {
    let file = printer_file::read(MADE_UP).unwrap();
    let (printer, plastics) = (file.printer(), file.plastics());
    let reels: Vec<_> = (0..3).map(|k| Reel { plastic: &plastics[0], colour: [k, 0, 255] }).collect();
    let how = How::to(Use::Use);
    let plans: Vec<_> = sizes.iter().map(|s| plan(&block([0.; 3], *s), &how)).collect();
    let plans: Vec<_> = plans.iter().collect();
    let print = write_reels(&plans, &how, &printer, &reels, uses).unwrap();
    let tall = plans.iter().map(|p| p.layers.len()).max().unwrap();
    let shapes: Vec<_> = (0..tall).map(|i| shape(&plans, &print.places, i)).collect();
    let (r, _) = check(&print.gcode, &shapes, how.height, printer.bed, printer.corner_out);
    assert!(r.faults.is_empty() && r.outside.all < 1. && r.bare.all < r.edge * 0.025, "{r:?}");
    let changes = print.gcode.lines().filter(|l| l.starts_with('T')).map(String::from).collect();
    (print, r, changes)
}

#[test]
fn low_pieces_go_one_colour_after_another() {
    let (print, r, changes) =
        in_colours(&[[20., 20., 15.], [20., 10., 4.], [15., 15., 4.], [10., 10., 6.]], &[0, 1, 1, 2]);
    assert!(print.beside && !r.plastic.contains_key("Prime tower"));
    assert_eq!((changes, print.changes), (vec!["T1".into(), "T2".into(), "T0".into()], 2));
    assert_eq!(hits(&print.gcode, 40., 10.), Vec::<String>::new());
    assert!(!hits(&print.gcode, 70., 10.).is_empty() && !hits(&print.gcode, 40., 5.).is_empty());
}

#[test]
fn tall_pieces_go_layer_by_layer_with_a_tower() {
    let (print, r, changes) = in_colours(&[[20., 20., 12.], [20., 10., 11.]], &[0, 1]);
    // Each layer begins with the colour of the one before.
    assert!(!print.beside && r.plastic["Prime tower"] > 30. * 55.);
    assert_eq!((print.changes, changes.len()), (56, 57));
    assert!(changes.windows(2).all(|c| c[0] != c[1]));
    let thrown = 56. * 200. * 1.75f64.powi(2) / 4. * std::f64::consts::PI * 1.24e-3;
    let put: f64 = r.plastic.values().sum::<f64>() * 1.24e-3;
    assert!((print.grams - thrown - put).abs() < 0.05, "{} {thrown} {put}", print.grams);
}

#[test]
fn a_colour_more_than_it_holds_is_refused() {
    let plans = [plan(&block([0.; 3], [10., 10., 1.]), &How::to(Use::Use))];
    let plans: Vec<_> = plans.iter().collect();
    let reels = [Reel { plastic: &PLA, colour: [0; 3] }, Reel { plastic: &PLA, colour: [255; 3] }];
    assert!(write_reels(&plans, &How::to(Use::Use), &VORON_350, &reels, &[1]).is_err());
}

#[test]
fn a_printer_s_file_says_all_that_is_wrong_at_once() {
    let change = |a: &str, b: &str| {
        assert!(MADE_UP.contains(a));
        printer_file::read(&MADE_UP.replace(a, b)).err().unwrap_or_default()
    };
    assert!(change("\"wide\": 300, ", "").contains("bed.wide: it is missing"));
    assert!(change("215", "320").contains("320 is not between 150 and 300"));
    assert!(change("READY {nozzle}", "READY [temp]").lines().count() == 2);
    assert!(change("\"M104 S0\", ", "").contains("turn off the heat"));
    assert!(change("\"M104 S0\"", "\"; M104 S0\"").contains("turn off the heat"));
    assert!(change("G1 Z{clear}", "G1 X301 Z{clear}").contains("off the bed"));
    assert!(change("T{reel}", "T1").contains("which one comes"));
    assert!(change("\"bed\": \"a\", ", "").contains("from.bed"));
    assert!(change("\"most\": {", "\"fastest\": 3, \"most\": {").contains("fastest"));
    assert!(printer_file::read("[").is_err());
}
