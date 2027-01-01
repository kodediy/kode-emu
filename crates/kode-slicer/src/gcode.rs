//! From the lines to the printer's own orders, and how long they take.
use crate::area::{dist, Path};
use crate::plan::{skirt, How, Kind, Line, Plan};
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Translate};
use std::fmt::Write;

pub struct Printer {
    pub name: &'static str,
    pub bed: [f64; 3],
    pub accel: f64,
    pub travel: f64,
    /// Speed at which it takes a square corner, as Klipper names it.
    pub corner: f64,
    pub retract: f64,
    pub retract_speed: f64,
    /// Plastic that its hot end melts, in mm3 a second.
    pub melts: f64,
    /// `{nozzle}` and `{bed}` are the temperatures.
    pub start: &'static str,
    pub end: &'static str,
}

/// Estimates for a stock one; the start and the end are the macros that nearly every Voron has.
pub const VORON_350: Printer = Printer {
    name: "Voron 2.4 350",
    bed: [350., 350., 330.],
    accel: 4000.,
    travel: 300.,
    corner: 5.,
    retract: 0.6,
    retract_speed: 35.,
    melts: 12.,
    start: "PRINT_START EXTRUDER={nozzle} BED={bed}",
    end: "PRINT_END",
};

pub struct Plastic {
    pub name: &'static str,
    pub nozzle: u32,
    pub bed: u32,
    /// Grams in a mm3.
    pub density: f64,
    pub fan: f64,
    /// A layer takes at least this, so that the one below is cold, in seconds.
    pub layer: f64,
}

pub const PLA: Plastic = Plastic { name: "PLA", nozzle: 210, bed: 60, density: 1.24e-3, fan: 1., layer: 8. };

const FILAMENT: f64 = 1.75;
/// The bed's edge that is left free, and the air between pieces.
const MARGIN: f64 = 10.;
const APART: f64 = 8.;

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
    };
    if first {
        (f64::min(v, 45.), 1000.)
    } else {
        (v, a)
    }
}

/// Puts the pieces side by side in the middle of the bed.
fn arrange(sizes: &[[f64; 3]], bed: [f64; 3]) -> Result<Vec<Coord>, String> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b][1].total_cmp(&sizes[*a][1]));
    let wide = sizes.iter().map(|s| (s[0] + APART) * (s[1] + APART)).sum::<f64>().sqrt() * 1.15;
    let wide = sizes.iter().map(|s| s[0]).fold(wide, f64::max).min(bed[0] - 2. * MARGIN);
    let (mut x, mut y, mut row, mut right) = (0., 0., 0., 0f64);
    let mut at = vec![Coord::zero(); sizes.len()];
    for i in order {
        if x > 0. && x + sizes[i][0] > wide {
            (x, y, row) = (0., y + row + APART, 0.);
        }
        at[i] = Coord { x, y };
        x += sizes[i][0] + APART;
        right = right.max(x - APART);
        row = f64::max(row, sizes[i][1]);
    }
    let high = sizes.iter().map(|s| s[2]).fold(0., f64::max);
    if right > bed[0] - 2. * MARGIN || y + row > bed[1] - 2. * MARGIN || high > bed[2] {
        return Err("they do not fit on the bed".into());
    }
    let corner = Coord { x: (bed[0] - right) / 2., y: (bed[1] - y - row) / 2. };
    Ok(at.into_iter().map(|p| p + corner).collect())
}

fn moved(l: &Line, by: Coord) -> Line {
    Line { path: l.path.iter().map(|p| *p + by).collect(), ..l.clone() }
}

/// What the piece, or all of them, should have in a layer, on the bed.
pub fn shape(plans: &[Plan], places: &[Coord], i: usize) -> MultiPolygon {
    let all = plans.iter().zip(places).filter_map(|(p, at)| Some(p.layers.get(i)?.shape.translate(at.x, at.y)));
    MultiPolygon(all.flat_map(|s| s.0).collect())
}

pub fn write(plans: &[Plan], how: &How, printer: &Printer, plastic: &Plastic) -> Result<Print, String> {
    let places = arrange(&plans.iter().map(|p| p.size).collect::<Vec<_>>(), printer.bed)?;
    let count = plans.iter().map(|p| p.layers.len()).max().unwrap_or(0);
    let round = FILAMENT * FILAMENT / 4. * std::f64::consts::PI;
    let (mut total, mut used, mut waste, mut body) = (0., 0., 0., String::new());
    let mut at = Coord { x: printer.bed[0] / 2., y: 5. };
    let mut ends = vec![];
    for i in 0..count {
        let first = i == 0;
        let z = (i + 1) as f64 * how.height;
        let here = shape(plans, &places, i);
        let mut parts: Vec<Vec<Line>> = vec![];
        for (p, place) in plans.iter().zip(&places) {
            let Some(l) = p.layers.get(i) else { continue };
            parts.extend(l.parts.iter().map(|p| p.iter().map(|l| moved(l, *place)).collect()));
        }
        let mut moves: Vec<Move> = vec![];
        if first {
            for (p, place) in plans.iter().zip(&places) {
                let s = skirt(&p.layers[0].shape.translate(place.x, place.y), p.size, how);
                s.iter().for_each(|l| draw(l, &mut at, &mut moves, first, how, printer, round));
            }
        }
        while let Some(k) = nearest(&parts, at) {
            let mut lines = parts.swap_remove(k);
            while let Some(kind) = lines.iter().map(|l| l.kind).min() {
                let (k, turn) = (0..lines.len())
                    .filter(|k| lines[*k].kind == kind)
                    .flat_map(|k| [(k, false), (k, true)])
                    .filter(|(k, turn)| !turn || !lines[*k].closed())
                    .min_by(|a, b| {
                        let d = |(k, turn): (usize, bool)| {
                            let l = &lines[k].path;
                            dist(if turn { l[l.len() - 1] } else { l[0] }, at)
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
                go(l.path[0], l.kind, &at, &here, &mut moves, printer);
                at = l.path[0];
                draw(&l, &mut at, &mut moves, first, how, printer, round);
            }
        }
        // A short layer goes slower, so that it does not pile up hot.
        let mut long = seconds(&moves, printer);
        for _ in 0..3 {
            if first || long >= plastic.layer {
                break;
            }
            for m in moves.iter_mut().filter(|m| m.kind.is_some()) {
                m.speed = f64::max(m.speed * long / plastic.layer, f64::min(m.speed, 15.));
            }
            long = seconds(&moves, printer);
        }
        total += long;
        ends.push(total);
        for m in &moves {
            used += m.push.max(0.) * f64::from(m.kind.is_some());
            if matches!(m.kind, Some(Kind::Skirt | Kind::Support | Kind::SupportTop)) {
                waste += m.push;
            }
        }
        let fan = if i < 2 { 0. } else { plastic.fan };
        let _ = write!(body, ";LAYER_CHANGE\n;Z:{z:.2}\n;HEIGHT:{:.2}\n@{i}\n", how.height);
        layer(&mut body, &moves, z, i, fan, printer);
    }

    // How much is left is only known at the end.
    for (i, end) in ends.iter().enumerate().rev() {
        let done = ends.get(i.wrapping_sub(1)).copied().unwrap_or(0.);
        let _ = end;
        let mark = format!(
            "SET_PRINT_STATS_INFO CURRENT_LAYER={}\nM73 P{:.0} R{:.0}\n",
            i + 1,
            done / total * 100.,
            (total - done) / 60.
        );
        body = body.replacen(&format!("@{i}\n"), &mark, 1);
    }
    let grams = used * round * plastic.density;
    let mut g = String::new();
    let _ = write!(g, "; generated by Kode Emu\n; printer = {}\n; filament_type = {}\n", printer.name, plastic.name);
    let _ = write!(g, "; layer_height = {}\n; total filament used [g] = {grams:.2}\n", how.height);
    let (h, m, s) = (total as u64 / 3600, total as u64 / 60 % 60, total as u64 % 60);
    let _ = write!(g, "; estimated printing time (normal mode) = {h}h {m}m {s}s\n\nM73 P0 R{:.0}\n", total / 60.);
    let start = printer.start.replace("{nozzle}", &plastic.nozzle.to_string());
    let _ = writeln!(g, "{}", start.replace("{bed}", &plastic.bed.to_string()));
    let _ = write!(g, "SET_PRINT_STATS_INFO TOTAL_LAYER={count}\nG90\nG21\nM83\nM107\n");
    g += &body;
    let _ = write!(g, "M107\nSET_VELOCITY_LIMIT ACCEL={}\nM73 P100 R0\n{}\n", printer.accel, printer.end);
    Ok(Print { gcode: g, seconds: total, grams, waste: waste * round * plastic.density, places, layers: count })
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
        let way = LineString(vec![*at, to]);
        let shows = matches!(kind, Kind::Support | Kind::SupportTop | Kind::Skirt);
        !shows && here.clip(&geo::MultiLineString::new(vec![way]), true).0.is_empty()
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

fn layer(g: &mut String, moves: &[Move], z: f64, i: usize, fan: f64, p: &Printer) {
    let (mut kind, mut accel, mut speed, mut blows) = (None, 0., 0., -1.);
    // It comes down on the bed only once it is over the place where it starts.
    let mut high = i == 0;
    let _ = writeln!(g, "G1 Z{:.3} F1200", if high { 5. } else { z });
    for m in moves {
        if high && m.push > 0. {
            high = false;
            let _ = writeln!(g, "G1 Z{z:.3} F1200");
            speed = 0.;
        }
        if m.accel != accel {
            accel = m.accel;
            let _ = writeln!(g, "SET_VELOCITY_LIMIT ACCEL={accel:.0}");
        }
        if let Some(k) = m.kind.filter(|k| kind != Some(*k)) {
            kind = Some(k);
            let _ = writeln!(g, ";TYPE:{}", name(k));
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
