//! From the lines to the printer's own orders, and how long they take.
use crate::area::{dist, Path};
use crate::plan::{skirt, tower, How, Kind, Line, Plan};
use geo::{BooleanOps, Contains, Coord, Intersects, LineString, MultiPolygon, Translate};
use std::fmt::Write;

/// The orders that change from one maker to another.
#[derive(Clone, Copy, PartialEq)]
pub enum Talk {
    Klipper,
    /// With the name that the printer gives to its own model: it refuses a file for another.
    Bambu(&'static str),
    /// Klipper inside, but it does not take all of its orders.
    Anycubic,
}

/// A box that changes the plastic by itself. The printer cuts it, loads the other and throws away what is mixed.
#[derive(Clone, Copy)]
pub struct Reels<'a> {
    pub count: usize,
    /// `{reel}` is the one that comes, from 0.
    pub change: &'a str,
    /// What a change takes, in seconds, and throws away, in mm of filament.
    pub seconds: f64,
    pub purge: f64,
}

/// To print a piece beside one that is finished: how far the nozzle has to stay, and how high the finished one may be.
#[derive(Clone, Copy)]
pub struct Beside {
    pub around: f64,
    pub under: f64,
}

pub struct Printer<'a> {
    pub name: &'a str,
    pub talk: Talk,
    pub bed: [f64; 3],
    /// From the front left corner, where the nozzle must not go.
    pub corner_out: [f64; 2],
    pub accel: f64,
    pub travel: f64,
    /// Speed at which it takes a square corner, as Klipper names it.
    pub corner: f64,
    pub retract: f64,
    pub retract_speed: f64,
    /// Plastic that its hot end melts, in mm3 a second.
    pub melts: f64,
    /// What it takes to get ready, in seconds.
    pub ready: f64,
    /// `{nozzle}` and `{bed}` are the temperatures; the others are in `fill`.
    pub start: &'a str,
    pub end: &'a str,
    /// Where its own things are, by the name that the start and the end give them.
    pub spots: &'a [(&'a str, f64)],
    pub reels: Option<Reels<'a>>,
    pub beside: Option<Beside>,
}

/// Estimates for a stock one; the start and the end are the macros that nearly every Voron has.
pub const VORON_350: Printer<'static> = Printer {
    name: "Voron 2.4 350",
    talk: Talk::Klipper,
    bed: [350., 350., 330.],
    corner_out: [0., 0.],
    accel: 4000.,
    travel: 300.,
    corner: 5.,
    retract: 0.6,
    retract_speed: 35.,
    melts: 12.,
    ready: 0.,
    start: "PRINT_START EXTRUDER={nozzle} BED={bed}",
    end: "PRINT_END",
    spots: &[],
    reels: None,
    beside: None,
};

/// Figures from what Bambu Lab publishes, but the plastic it melts, which is kept low. Not tried on a real one.
pub const P1S: Printer<'static> = Printer {
    name: "Bambu Lab P1S",
    talk: Talk::Bambu("C12"),
    bed: [256., 256., 250.],
    corner_out: [18., 28.],
    accel: 8000.,
    travel: 400.,
    corner: 9.,
    retract: 0.8,
    retract_speed: 30.,
    melts: 12.,
    ready: 360.,
    start: include_str!("p1s-start.gcode"),
    end: include_str!("p1s-end.gcode"),
    spots: &[],
    reels: None,
    beside: None,
};

/// Here it is the bed that moves, so it goes slower. Where its wiper and the line are, from Kiri:Moto. Not tried.
pub const A1: Printer<'static> = Printer {
    name: "Bambu Lab A1",
    talk: Talk::Bambu("N2S"),
    bed: [256., 256., 250.], // a little less than it has, to lift the nozzle at the end
    corner_out: [0., 0.],
    accel: 6000.,
    start: include_str!("a1-start.gcode"),
    end: include_str!("a1-end.gcode"),
    spots: &[
        ("{currentx}", 0.65),
        ("{currenty}", 1.2),
        ("{currentz}", 0.6),
        ("{homex}", 128.),
        ("{homey}", 254.),
        ("{near}", -28.5),
        ("{wiper}", -48.2),
        ("{linex}", 108.),
        ("{thick}", 128.),
        ("{thin}", 153.),
        ("{liney}", -0.5),
        ("{mid}", 128.),
        ("{show}", 180.),
    ],
    ..P1S
};

pub const A1_MINI: Printer<'static> = Printer {
    name: "Bambu Lab A1 mini",
    talk: Talk::Bambu("N1"),
    bed: [180., 180., 176.],
    spots: &[
        ("{currentx}", 0.7),
        ("{currenty}", 0.9),
        ("{currentz}", 0.5),
        ("{homex}", 50.),
        ("{homey}", 175.),
        ("{near}", 0.),
        ("{wiper}", -13.5),
        ("{linex}", 68.),
        ("{thick}", 88.),
        ("{thin}", 113.),
        ("{liney}", -2.5),
        ("{mid}", 90.),
        ("{show}", 170.),
    ],
    ..A1
};

/// By the name they have in a command.
pub const PRINTERS: [(&str, Printer<'static>); 4] =
    [("voron-350", VORON_350), ("p1s", P1S), ("a1", A1), ("a1-mini", A1_MINI)];

pub struct Plastic<'a> {
    pub name: &'a str,
    pub nozzle: u32,
    pub bed: u32,
    /// Grams in a mm3.
    pub density: f64,
    pub fan: f64,
    /// A layer takes at least this, so that the one below is cold, in seconds.
    pub layer: f64,
}

pub const PLA: Plastic<'static> = Plastic { name: "PLA", nozzle: 220, bed: 60, density: 1.24e-3, fan: 1., layer: 8. };

/// A plastic of a colour, as it is loaded in the printer.
pub struct Reel<'a> {
    pub plastic: &'a Plastic<'a>,
    pub colour: [u8; 3],
}

const FILAMENT: f64 = 1.75;
/// The bed's edge that is left free, and the air between pieces.
const MARGIN: f64 = 10.;
const APART: f64 = 8.;
/// Plastic that a colour leaves on the tower before it goes to the piece, in mm3, and what the tower's foot sticks out.
const PRIME: f64 = 30.;
const BRIM: f64 = 4.;

#[derive(Clone, Copy)]
struct Move {
    to: Coord,
    /// Plastic pushed, in mm of filament.
    push: f64,
    speed: f64,
    accel: f64,
    kind: Option<Kind>,
}

pub struct Print {
    pub gcode: String,
    pub seconds: f64,
    pub grams: f64,
    /// Of which, what is thrown away.
    pub waste: f64,
    /// Where the corner of each piece is on the bed.
    pub places: Vec<Coord>,
    pub layers: usize,
    /// Plastic used, in mm of filament.
    pub long: f64,
    /// Seconds of the first layer.
    pub first: f64,
    /// Times that it changes from one reel to another, and the grams of each one that it takes, without what the
    /// printer throws away in a change: that is in `grams` and in `waste`.
    pub changes: usize,
    pub by_reel: Vec<f64>,
    /// Whether all of a colour is finished before the next one begins.
    pub beside: bool,
}

fn speed(kind: Kind, first: bool) -> (f64, f64) {
    let (v, a) = match kind {
        Kind::Outer => (100., 2000.),
        Kind::Thin => (60., 2000.),
        Kind::Inner => (150., 4000.),
        Kind::Solid => (160., 4000.),
        Kind::Sparse => (200., 4000.),
        Kind::Bridge => (30., 2000.),
        Kind::Over => (60., 2000.),
        Kind::Support => (120., 3000.),
        Kind::SupportTop => (60., 2000.),
        Kind::Skirt => (50., 1000.),
        Kind::Tower => (90., 4000.),
    };
    if first {
        (f64::min(v, 45.), 1000.)
    } else {
        (v, a)
    }
}

/// Puts the pieces side by side in the middle of the bed.
fn arrange(sizes: &[[f64; 3]], bed: [f64; 3], out: [f64; 2], apart: f64) -> Result<Vec<Coord>, String> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b][1].total_cmp(&sizes[*a][1]));
    let wide = sizes.iter().map(|s| (s[0] + apart) * (s[1] + apart)).sum::<f64>().sqrt() * 1.15;
    let wide = sizes.iter().map(|s| s[0]).fold(wide, f64::max).min(bed[0] - 2. * MARGIN);
    let (mut x, mut y, mut row, mut right) = (0., 0., 0., 0f64);
    let mut at = vec![Coord::zero(); sizes.len()];
    for i in order {
        if x > 0. && x + sizes[i][0] > wide {
            (x, y, row) = (0., y + row + apart, 0.);
        }
        at[i] = Coord { x, y };
        x += sizes[i][0] + apart;
        right = right.max(x - apart);
        row = f64::max(row, sizes[i][1]);
    }
    let high = sizes.iter().map(|s| s[2]).fold(0., f64::max);
    if right > bed[0] - 2. * MARGIN || y + row > bed[1] - 2. * MARGIN || high > bed[2] {
        return Err("they do not fit on the bed".into());
    }
    let mut corner = Coord { x: (bed[0] - right) / 2., y: (bed[1] - y - row) / 2. };
    let free = |c: Coord| c.x >= out[0] + MARGIN || c.y >= out[1] + MARGIN;
    if out[0] > 0. && !free(corner) {
        // Away from the corner it must not touch: to the back, or to the right.
        corner.y = bed[1] - MARGIN - y - row;
        if !free(corner) {
            corner.x = bed[0] - MARGIN - right;
        }
        if !free(corner) {
            return Err("they do not fit on the bed: its front left corner has to be free".into());
        }
    }
    Ok(at.into_iter().map(|p| p + corner).collect())
}

fn moved(l: &Line, by: Coord) -> Line {
    Line { path: l.path.iter().map(|p| *p + by).collect(), ..l.clone() }
}

/// What the piece, or all of them, should have in a layer, on the bed.
pub fn shape(plans: &[&Plan], places: &[Coord], i: usize) -> MultiPolygon {
    let all = plans.iter().zip(places).filter_map(|(p, at)| Some(p.layers.get(i)?.shape.translate(at.x, at.y)));
    MultiPolygon(all.flat_map(|s| s.0).collect())
}

/// Draws the parts of a layer, each time the nearest one.
#[allow(clippy::too_many_arguments)]
fn fill_in(
    mut parts: Vec<Vec<Line>>,
    at: &mut Coord,
    moves: &mut Vec<Move>,
    here: &MultiPolygon,
    first: bool,
    how: &How,
    printer: &Printer,
    round: f64,
) {
    while let Some(k) = nearest(&parts, *at) {
        let mut lines = parts.swap_remove(k);
        while let Some(kind) = lines.iter().map(|l| l.kind).min() {
            let (k, turn) = (0..lines.len())
                .filter(|k| lines[*k].kind == kind)
                .flat_map(|k| [(k, false), (k, true)])
                .filter(|(k, turn)| !turn || !lines[*k].closed())
                .min_by(|a, b| {
                    let d = |(k, turn): (usize, bool)| {
                        let l = &lines[k].path;
                        dist(if turn { l[l.len() - 1] } else { l[0] }, *at)
                    };
                    d(*a).total_cmp(&d(*b))
                })
                .unwrap();
            let mut l = lines.swap_remove(k);
            if turn {
                l.path.reverse();
                l.width.reverse();
                l.hangs.reverse();
            }
            go(l.path[0], l.kind, at, here, moves, printer);
            *at = l.path[0];
            draw(&l, at, moves, first, how, printer, round);
        }
    }
}

/// All of it in one plastic.
pub fn write(plans: &[&Plan], how: &How, printer: &Printer, plastic: &Plastic) -> Result<Print, String> {
    write_reels(plans, how, printer, &[Reel { plastic, colour: [242, 242, 240] }], &vec![0; plans.len()])
}

/// The pieces of each colour in a place of their own, each place far enough from the others to do one after another.
/// The low ones go first, as what moves the nozzle passes over them.
fn beside(sizes: &[[f64; 3]], uses: &[usize], printer: &Printer) -> Option<(Vec<Vec<usize>>, Vec<Coord>)> {
    let room = printer.beside.filter(|_| printer.corner_out == [0., 0.])?;
    let mut runs: Vec<Vec<usize>> = vec![];
    for k in 0..sizes.len() {
        match runs.iter_mut().find(|r| uses[r[0]] == uses[k]) {
            Some(r) => r.push(k),
            None => runs.push(vec![k]),
        }
    }
    let high = |r: &Vec<usize>| r.iter().map(|k| sizes[*k][2]).fold(0., f64::max);
    runs.sort_by(|a, b| high(a).total_cmp(&high(b)));
    if runs.len() < 2 || runs[..runs.len() - 1].iter().any(|r| high(r) > room.under) {
        return None;
    }
    let mut blocks = vec![];
    let mut within = vec![];
    for r in &runs {
        let own: Vec<_> = r.iter().map(|k| sizes[*k]).collect();
        let places = arrange(&own, printer.bed, [0., 0.], APART).ok()?;
        let (lo, hi) = area(&places, &own);
        blocks.push([hi.x - lo.x, hi.y - lo.y, high(r)]);
        within.push(places.into_iter().map(|p| p - lo).collect::<Vec<_>>());
    }
    // Each piece has lines around it, and the nozzle has to go that far too.
    let at = arrange(&blocks, printer.bed, [0., 0.], room.around + 10.).ok()?;
    let mut places = vec![Coord::zero(); sizes.len()];
    for ((r, within), at) in runs.iter().zip(within).zip(at) {
        r.iter().zip(within).for_each(|(k, p)| places[*k] = p + at);
    }
    Some((runs, places))
}

/// The reels of each layer, in the order that changes least.
fn orders(plans: &[&Plan], run: &[usize], uses: &[usize]) -> Vec<Vec<usize>> {
    let count = run.iter().map(|k| plans[*k].layers.len()).max().unwrap_or(0);
    let mut loaded = None;
    let layer = |i: usize| {
        let mut all: Vec<usize> = run.iter().filter(|k| i < plans[**k].layers.len()).map(|k| uses[*k]).collect();
        all.sort_by_key(|r| (Some(*r) != loaded, *r));
        all.dedup();
        loaded = all.last().copied();
        all
    };
    (0..count).map(layer).collect()
}

/// @uses is the reel of each piece.
pub fn write_reels(
    plans: &[&Plan],
    how: &How,
    printer: &Printer,
    reels: &[Reel],
    uses: &[usize],
) -> Result<Print, String> {
    let plastic = reels.first().ok_or("no reel")?.plastic;
    let changer = printer.reels.filter(|_| reels.len() > 1);
    if uses.len() != plans.len() || uses.iter().any(|u| *u >= reels.len()) {
        return Err("each piece needs one of the reels".into());
    }
    if reels.len() > printer.reels.map_or(1, |r| r.count) {
        let has = printer.reels.map_or(1, |r| r.count);
        return Err(format!("{} takes {has} reel(s) at a time, and not {}", printer.name, reels.len()));
    }
    if reels.iter().any(|r| r.plastic.name != plastic.name) {
        return Err("two plastics do not go in the same print yet, only colours of one".into());
    }
    let mut sizes: Vec<_> = plans.iter().map(|p| p.size).collect();
    let all: Vec<usize> = (0..plans.len()).collect();
    let apart = beside(&sizes, uses, printer);
    let one_by_one = apart.is_some();
    let (runs, mut places) = apart.unwrap_or((vec![all], vec![]));
    let orders: Vec<_> = runs.iter().map(|r| orders(plans, r, uses)).collect();

    // Where a layer has several colours, each one starts on a tower, so that the piece does not get what is left
    // of the one before, nor lacks plastic.
    let mut loaded = orders[0].first().and_then(|o| o.first()).copied().unwrap_or(0);
    let first_reel = loaded;
    let changes_in: Vec<Vec<usize>> = orders
        .iter()
        .map(|run| {
            let count = |o: &Vec<usize>| o.iter().filter(|r| std::mem::replace(&mut loaded, **r) != **r).count();
            run.iter().map(count).collect()
        })
        .collect();
    let changes: usize = changes_in.iter().flatten().sum();
    let bands = if one_by_one { 0 } else { changes_in[0].iter().copied().max().unwrap_or(0) };
    let tall = if bands > 0 { changes_in[0].iter().rposition(|c| *c > 0).map_or(0, |i| i + 1) } else { 0 };
    let side = (tall as f64 * how.height / 5.).clamp(30., 60.);
    let loops = (PRIME / (4. * side * how.step() * how.height)).ceil() as i32;
    if tall > 0 {
        sizes.push([side + 2. * BRIM, side + 2. * BRIM, tall as f64 * how.height]);
    }
    if !one_by_one {
        places = arrange(&sizes, printer.bed, printer.corner_out, APART)?;
    }
    let tower_at = (tall > 0).then(|| places.pop().expect("its place") + Coord { x: BRIM, y: BRIM });
    sizes.truncate(plans.len());

    let round = FILAMENT * FILAMENT / 4. * std::f64::consts::PI;
    let (mut total, mut used, mut waste, mut body) = (0., vec![0.; reels.len()], 0., String::new());
    let mut at = Coord { x: printer.bed[0] / 2., y: 5. };
    let mut ends = vec![];
    let count: usize = orders.iter().map(Vec::len).sum();
    let top = plans.iter().map(|p| p.layers.len()).max().unwrap_or(0) as f64 * how.height;
    let mut loaded = first_reel;
    // Above all that is finished.
    let mut over: f64 = 5.;
    for (run, (orders, changes_in)) in runs.iter().zip(orders.iter().zip(&changes_in)) {
        for (i, order) in orders.iter().enumerate() {
            let first = i == 0;
            let n = ends.len();
            let z = (i + 1) as f64 * how.height;
            let here = shape(plans, &places, i);
            let mut steps: Vec<(Option<usize>, Vec<Move>)> = vec![];
            let mut band = 0;
            for reel in order {
                let change = (std::mem::replace(&mut loaded, *reel) != *reel).then_some(*reel);
                let mine = || run.iter().filter(|k| uses[**k] == *reel).map(|k| (&plans[*k], places[*k]));
                let mut moves: Vec<Move> = vec![];
                if let Some(corner) = tower_at.filter(|_| i < tall) {
                    let mut lines = vec![];
                    if change.is_some() {
                        lines.extend(tower(corner, side, band * loops..(band + 1) * loops, how));
                        band += 1;
                    }
                    if steps.is_empty() {
                        // What no change uses in this layer is there too, to hold the next one.
                        lines.extend(tower(corner, side, changes_in[i] as i32 * loops..bands as i32 * loops, how));
                        if first {
                            lines.splice(0..0, tower(corner, side, -((BRIM / how.step()) as i32)..0, how));
                        }
                    }
                    for l in &lines {
                        go(l.path[0], l.kind, &at, &here, &mut moves, printer);
                        at = l.path[0];
                        draw(l, &mut at, &mut moves, first, how, printer, round);
                    }
                }
                let mut parts: Vec<Vec<Line>> = vec![];
                for (p, place) in mine() {
                    let Some(l) = p.layers.get(i) else { continue };
                    parts.extend(l.parts.iter().map(|p| p.iter().map(|l| moved(l, place)).collect()));
                }
                if first {
                    for (p, place) in mine() {
                        let s = skirt(&p.layers[0].shape.translate(place.x, place.y), p.size, how);
                        s.iter().for_each(|l| draw(l, &mut at, &mut moves, first, how, printer, round));
                    }
                }
                fill_in(parts, &mut at, &mut moves, &here, first, how, printer, round);
                steps.push((change, moves));
            }
            let pause = changes_in[i] as f64 * printer.reels.map_or(0., |r| r.seconds);
            let time = |steps: &[(Option<usize>, Vec<Move>)]| {
                steps.iter().map(|s| seconds(&s.1, printer)).sum::<f64>() + pause
            };
            // A short layer goes slower, so that it does not pile up hot.
            let mut long = time(&steps);
            for _ in 0..3 {
                if first || long >= plastic.layer {
                    break;
                }
                for m in steps.iter_mut().flat_map(|s| &mut s.1).filter(|m| m.kind.is_some()) {
                    m.speed = f64::max(m.speed * long / plastic.layer, f64::min(m.speed, 15.));
                }
                long = time(&steps);
            }
            total += long;
            ends.push(total);
            for ((_, moves), reel) in steps.iter().zip(order) {
                for m in moves {
                    used[*reel] += m.push.max(0.) * f64::from(m.kind.is_some());
                    if matches!(m.kind, Some(Kind::Skirt | Kind::Tower | Kind::Support | Kind::SupportTop)) {
                        waste += m.push;
                    }
                }
            }
            let fan = if i < 2 { 0. } else { plastic.fan };
            let _ = match printer.talk {
                Talk::Klipper | Talk::Anycubic => {
                    write!(body, ";LAYER_CHANGE\n;Z:{z:.2}\n;HEIGHT:{:.2}\n@{n}\n", how.height)
                }
                Talk::Bambu(_) => {
                    write!(body, "; CHANGE_LAYER\n; Z_HEIGHT: {z:.2}\n; LAYER_HEIGHT: {:.2}\n@{n}\n", how.height)
                }
            };
            for (change, moves) in &steps {
                if let Some((r, b)) = change.zip(changer) {
                    // The nozzle leaves the piece before the printer takes it away.
                    let up = f64::min(if first { over } else { z + 1. }, printer.bed[2]);
                    let change = b.change.replace("{reel}", &r.to_string());
                    let _ = write!(body, "G1 Z{up:.3} F1200\n{change}\nG90\nG21\nM83\n");
                }
                layer(&mut body, moves, z, i, over, fan, printer);
            }
        }
        over = f64::min(over.max(orders.len() as f64 * how.height + 5.), printer.bed[2]);
    }
    let long: f64 = used.iter().sum();
    let purge = changes as f64 * printer.reels.map_or(0., |r| r.purge);

    // How much is left is only known at the end.
    let mut whole_body = String::with_capacity(body.len() + 64 * count);
    let mut rest = body.as_str();
    for i in 0..count {
        let done = if i == 0 { 0. } else { ends[i - 1] };
        let (at, left) = (done / total * 100., (total - done) / 60.);
        let n = i + 1;
        let layer = match printer.talk {
            Talk::Klipper => format!("SET_PRINT_STATS_INFO CURRENT_LAYER={n}\n"),
            Talk::Anycubic => String::new(),
            Talk::Bambu(_) => format!("; layer num/total_layer_count: {n}/{count}\nM73 L{n}\nM991 S0 P{i}\n"),
        };
        let (before, after) = rest.split_once(&format!("@{i}\n")).expect("each layer has its mark");
        whole_body += before;
        let _ = writeln!(whole_body, "{layer}M73 P{at:.0} R{left:.0}");
        rest = after;
    }
    whole_body += rest;
    let body = whole_body;
    let weigh = |long: f64| long * round * plastic.density;
    let by_reel: Vec<f64> = used.iter().map(|u| weigh(*u)).collect();
    let grams = weigh(long + purge);
    let fill = |text: &str| fill(text, &places, &sizes, top, printer, plastic);
    let whole = total + printer.ready;
    let mut g = String::new();
    let _ = match printer.talk {
        Talk::Klipper => {
            let _ = write!(g, "; generated by Kode Emu\n; printer = {}\n", printer.name);
            let _ = write!(g, "; filament_type = {}\n; layer_height = {}\n", plastic.name, how.height);
            let _ = writeln!(g, "; total filament used [g] = {grams:.2}");
            let _ =
                write!(g, "; estimated printing time (normal mode) = {}\n\nM73 P0 R{:.0}\n", clock(whole), whole / 60.);
            let _ = writeln!(g, "{}\nSET_PRINT_STATS_INFO TOTAL_LAYER={count}", fill(printer.start));
            write!(g, "G90\nG21\nM83\nM107\n{body};END\nM107\nSET_VELOCITY_LIMIT ACCEL={}\n", printer.accel)
        }
        Talk::Anycubic => {
            let _ = write!(g, "; HEADER_BLOCK_START\n; generated by Kode Emu\n; total layer number: {count}\n");
            let _ = write!(g, "; HEADER_BLOCK_END\n\n; printer_model = {}\n", printer.name);
            let each = |f: &dyn Fn(usize) -> String, by: &str| (0..reels.len()).map(f).collect::<Vec<_>>().join(by);
            let _ = writeln!(g, "; filament_type = {}", each(&|k| reels[k].plastic.name.into(), ";"));
            let hex = |k: usize| reels[k].colour.iter().fold("#".to_string(), |s, c| format!("{s}{c:02X}"));
            let _ = writeln!(g, "; filament_colour = {}", each(&hex, ";"));
            let _ = writeln!(g, "; filament used [mm] = {}", each(&|k| format!("{:.2}", used[k]), ", "));
            let _ = writeln!(g, "; filament used [g] = {}", each(&|k| format!("{:.2}", by_reel[k]), ", "));
            let _ = write!(g, "; layer_height = {}\n; total layers count = {count}\n", how.height);
            let _ = writeln!(g, "; estimated printing time (normal mode) = {}\n", clock(whole));
            let _ = write!(g, "; EXECUTABLE_BLOCK_START\nM73 P0 R{:.0}\n{}\n", whole / 60., fill(printer.start));
            if let Some(b) = changer {
                let _ = writeln!(g, "{}", b.change.replace("{reel}", &first_reel.to_string()));
            }
            write!(g, "G90\nG21\nM83\nM106 S0\n{body};END\nM106 S0\n")
        }
        Talk::Bambu(_) => {
            let _ = write!(g, "; HEADER_BLOCK_START\n; Kode Emu {}\n", env!("CARGO_PKG_VERSION"));
            let _ = writeln!(g, "; model printing time: {}; total estimated time: {}", clock(total), clock(whole));
            let _ = write!(g, "; total layer number: {count}\n; total filament length [mm] : {long:.2}\n");
            let _ = writeln!(g, "; total filament volume [cm^3] : {:.2}", long * round / 1e3);
            let _ = writeln!(g, "; total filament weight [g] : {grams:.2}");
            let _ = write!(g, "; filament_density: {:.2}\n; filament_diameter: {FILAMENT}\n", plastic.density * 1e3);
            let _ = write!(g, "; max_z_height: {top:.2}\n; filament: 1\n; HEADER_BLOCK_END\n\n; CONFIG_BLOCK_START\n");
            let _ = write!(g, "; printer_model = {}\n; nozzle_diameter = 0.4\n", printer.name);
            let _ = write!(g, "; layer_height = {}\n; filament_type = {}\n", how.height, plastic.name);
            let _ = write!(g, "; CONFIG_BLOCK_END\n\n; EXECUTABLE_BLOCK_START\nM73 P0 R{:.0}\n", whole / 60.);
            write!(g, "{}G90\nG21\nM83\nM106 S0\n{body};END\nM106 S0\n", fill(printer.start))
        }
    };
    let _ = writeln!(g, "{}\nM73 P100 R0", fill(printer.end).trim_end());
    if printer.talk != Talk::Klipper {
        g += "; EXECUTABLE_BLOCK_END\n";
    }
    let waste = weigh(waste + purge);
    let first = ends.first().copied().unwrap_or(0.);
    Ok(Print {
        gcode: g,
        seconds: whole,
        grams,
        waste,
        places,
        layers: count,
        long,
        first,
        changes,
        by_reel,
        beside: one_by_one,
    })
}

fn clock(t: f64) -> String {
    let t = t as u64;
    format!("{}h {}m {}s", t / 3600, t / 60 % 60, t % 60)
}

/// The start and the end, with what changes from one print to another.
fn fill(text: &str, places: &[Coord], sizes: &[[f64; 3]], top: f64, printer: &Printer, plastic: &Plastic) -> String {
    let (lo, hi) = area(places, sizes);
    let clear = top + 2.;
    let values = [
        ("{nozzle}", plastic.nozzle as f64),
        ("{cool}", plastic.nozzle as f64 - 20.),
        ("{bed}", plastic.bed as f64),
        ("{feed}", printer.melts / (FILAMENT * FILAMENT / 4. * std::f64::consts::PI) * 60.),
        ("{x}", lo.x),
        ("{y}", lo.y),
        ("{wide}", hi.x - lo.x),
        ("{deep}", hi.y - lo.y),
        ("{clear}", clear),
        ("{low}", f64::max(clear, f64::min(top + 25., printer.bed[2]))),
    ];
    let round = |v: f64| (v * 100.).round() / 100.;
    let all = values.iter().chain(printer.spots);
    let text = text.replace("{plastic}", plastic.name);
    all.fold(text, |t, (k, v)| t.replace(k, &round(*v).to_string()))
}

/// The part of the bed that the pieces take.
pub fn area(places: &[Coord], sizes: &[[f64; 3]]) -> (Coord, Coord) {
    places.iter().zip(sizes).fold((Coord { x: f64::MAX, y: f64::MAX }, Coord::zero()), |(lo, hi), (p, s)| {
        (Coord { x: lo.x.min(p.x), y: lo.y.min(p.y) }, Coord { x: hi.x.max(p.x + s[0]), y: hi.y.max(p.y + s[1]) })
    })
}

fn nearest(parts: &[Vec<Line>], at: Coord) -> Option<usize> {
    let far = |p: &Vec<Line>| {
        let first = p.iter().map(|l| l.kind).min();
        let starts = p.iter().filter(|l| Some(l.kind) == first).map(|l| dist(l.path[0], at));
        starts.fold(f64::MAX, f64::min)
    };
    (0..parts.len()).min_by(|a, b| far(&parts[*a]).total_cmp(&far(&parts[*b])))
}

/// Goes to the next line, with the plastic pulled back if it leaves the piece or goes far.
fn go(to: Coord, kind: Kind, at: &Coord, here: &MultiPolygon, moves: &mut Vec<Move>, p: &Printer) {
    let far = dist(*at, to);
    if far < 1e-3 {
        return;
    }
    let stays = || {
        let shows = matches!(kind, Kind::Support | Kind::SupportTop | Kind::Skirt);
        if shows {
            return false;
        }
        // Most often it meets no edge at all, and that is soon known.
        let way = geo::Line::new(*at, to);
        let rings = here.iter().flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()));
        if !rings.flat_map(|r| r.lines()).any(|l| l.intersects(&way)) {
            return here.contains(at);
        }
        let way = LineString(vec![*at, to]);
        here.clip(&geo::MultiLineString::new(vec![way]), true).0.is_empty()
    };
    let pull = far > 1.5 && (far > 40. || !stays());
    let turn = |push: f64| Move { to: *at, push, speed: p.retract_speed, accel: p.accel, kind: None };
    if pull {
        moves.push(turn(-p.retract));
    }
    moves.push(Move { to, push: 0., speed: p.travel, accel: p.accel, kind: None });
    if pull {
        moves.push(Move { to, ..turn(p.retract) });
    }
}

fn draw(l: &Line, at: &mut Coord, moves: &mut Vec<Move>, first: bool, how: &How, p: &Printer, round: f64) {
    if l.kind == Kind::Skirt {
        go(l.path[0], l.kind, at, &MultiPolygon(vec![]), moves, p);
    }
    let (v, accel) = speed(l.kind, first);
    let mut path: Path = l.path.clone();
    if l.closed() {
        // It stops a hair before its start, where the plastic that is left closes it.
        let n = path.len();
        let (a, b) = (path[n - 2], path[n - 1]);
        let long = dist(a, b);
        path[n - 1] = a + (b - a) * ((long - 0.1).max(long * 0.5) / long);
    }
    let mut from = path[0];
    for (k, to) in path.iter().skip(1).enumerate() {
        // Shorter than this is nothing for the printer.
        if dist(from, *to) < 0.01 {
            continue;
        }
        let section = l.width[k] * how.height;
        let v = if l.hangs[k] { f64::min(v, 25.) } else { f64::min(v, p.melts / section) };
        let push = dist(from, *to) * section / round;
        moves.push(Move { to: *to, push, speed: v, accel, kind: Some(l.kind) });
        from = *to;
    }
    *at = from;
}

/// As Klipper plans it: every move speeds up, goes, and slows down to what the next corner allows.
fn seconds(moves: &[Move], p: &Printer) -> f64 {
    let mut from: Option<Coord> = None;
    let mut all: Vec<(f64, f64, f64, f64)> = vec![]; // length, speed2, accel, corner2
    let (mut pause, mut last): (f64, Coord) = (0., Coord::zero());
    for m in moves {
        let Some(a) = from.replace(m.to) else { continue };
        let d = m.to - a;
        let long = d.x.hypot(d.y);
        if long < 1e-6 {
            pause += m.push.abs() / m.speed;
            last = Coord::zero(); // it stands still meanwhile
            continue;
        }
        let way = d / long;
        let cos = -(way.x * last.x + way.y * last.y);
        let corner = if last == Coord::zero() {
            0.
        } else if cos < -0.999999 {
            f64::MAX
        } else {
            let half = ((1. - cos) / 2.).sqrt();
            let r = half / (1. - half).max(1e-9);
            let side = half / ((1. + cos) / 2.).sqrt().max(1e-9);
            let before = all.last().map_or(0., |b| 0.5 * b.0 * side * b.2);
            (p.corner * p.corner * (2f64.sqrt() - 1.) * r).min(before).min(0.5 * long * side * m.accel)
        };
        let slowest = all.last().map_or(0., |b| b.1).min(m.speed * m.speed);
        all.push((long, m.speed * m.speed, m.accel, corner.min(slowest)));
        last = way;
    }
    let mut out = vec![0.; all.len() + 1];
    for i in (0..all.len()).rev() {
        out[i] = f64::min(all[i].3, out[i + 1] + 2. * all[i].2 * all[i].0);
    }
    let (mut t, mut v2) = (pause, 0f64);
    for (i, (long, top, a, _)) in all.iter().enumerate() {
        v2 = v2.min(out[i]);
        let end = out[i + 1].min(v2 + 2. * a * long);
        let peak = top.min((v2 + end) / 2. + a * long);
        let (v0, v1, v) = (v2.sqrt(), end.sqrt(), peak.sqrt());
        let ramps = ((peak - v2) + (peak - end)) / (2. * a);
        t += (v - v0 + v - v1) / a + (long - ramps).max(0.) / v;
        v2 = end;
    }
    t
}

/// @over is a height where nothing is in the way.
fn layer(g: &mut String, moves: &[Move], z: f64, i: usize, over: f64, fan: f64, p: &Printer) {
    let (mut kind, mut accel, mut speed, mut blows) = (None, 0., 0., -1.);
    // It comes down on the bed only once it is over the place where it starts.
    let mut high = i == 0;
    let _ = writeln!(g, "G1 Z{:.3} F1200", if high { over } else { z });
    for m in moves {
        if high && m.push > 0. {
            high = false;
            let _ = writeln!(g, "G1 Z{z:.3} F1200");
            speed = 0.;
        }
        if m.accel != accel {
            accel = m.accel;
            let _ = match p.talk {
                Talk::Klipper => writeln!(g, "SET_VELOCITY_LIMIT ACCEL={accel:.0}"),
                Talk::Bambu(_) | Talk::Anycubic => writeln!(g, "M204 S{accel:.0}"),
            };
        }
        if let Some(k) = m.kind.filter(|k| kind != Some(*k)) {
            kind = Some(k);
            let mark = if matches!(p.talk, Talk::Bambu(_)) { "; FEATURE: " } else { ";TYPE:" };
            let _ = writeln!(g, "{mark}{}", name(k));
            let want = if matches!(k, Kind::Bridge | Kind::Over) && i > 0 { 1. } else { fan };
            if want != blows {
                blows = want;
                let _ = writeln!(g, "M106 S{:.0}", want * 255.);
            }
        }
        if m.push != 0. && m.kind.is_none() {
            let _ = writeln!(g, "G1 E{:.4} F{:.0}", m.push, p.retract_speed * 60.);
            speed = 0.;
            continue;
        }
        let _ = write!(g, "{} X{:.3} Y{:.3}", if m.kind.is_some() { "G1" } else { "G0" }, m.to.x, m.to.y);
        if m.push != 0. {
            let _ = write!(g, " E{:.5}", m.push);
        }
        if m.speed != speed {
            speed = m.speed;
            let _ = write!(g, " F{:.0}", speed * 60.);
        }
        g.push('\n');
    }
}

/// The names that the printers' own pages know how to colour.
pub fn name(k: Kind) -> &'static str {
    match k {
        Kind::Skirt => "Skirt",
        Kind::Tower => "Prime tower",
        Kind::Support => "Support",
        Kind::SupportTop => "Support interface",
        Kind::Inner => "Inner wall",
        Kind::Outer => "Outer wall",
        Kind::Thin => "Gap infill",
        Kind::Bridge => "Bridge",
        Kind::Over => "Internal Bridge",
        Kind::Solid => "Internal solid infill",
        Kind::Sparse => "Sparse infill",
    }
}
