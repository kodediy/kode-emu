//! Reads the G-code again, as the printer would, and looks at what it leaves on the bed.
//! It shares nothing with what wrote it but the shape that each layer should have.
use geo::{Coord, LineString, MultiPolygon};
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Side of a pixel, in mm.
const PIXEL: f64 = 0.1;

#[derive(Clone)]
pub struct Stroke {
    pub from: Coord,
    pub to: Coord,
    /// Plastic left, in mm3.
    pub left: f64,
    pub speed: f64,
    pub kind: String,
}

#[derive(Default, Clone)]
pub struct Sheet {
    pub z: f64,
    pub strokes: Vec<Stroke>,
}

/// Over all layers, in the worst one, and which one that is.
#[derive(Default, Debug)]
pub struct Found {
    pub all: f64,
    pub worst: f64,
    pub layer: usize,
}

#[derive(Default, Debug)]
pub struct Report {
    /// mm3 of plastic by kind of line.
    pub plastic: BTreeMap<String, f64>,
    /// mm2 that the piece has near its edges, where it is always solid, to compare.
    pub edge: f64,
    /// mm2 of that with no plastic.
    pub bare: Found,
    /// mm2 of the piece's plastic that falls outside of it.
    pub outside: Found,
    /// mm2 with more than one and a half times the plastic that fits.
    pub heaped: Found,
    /// mm2 of plastic, bridges aside, laid with nothing below nor around.
    pub in_air: Found,
    pub faults: Vec<String>,
    pub retractions: usize,
    pub travel: f64,
}

/// What the printer's own words say, layer by layer.
pub fn read(gcode: &str, bed: [f64; 3], free: [f64; 2], report: &mut Report) -> Vec<Sheet> {
    let (mut at, mut z, mut speed, mut kind, mut pulled) = (Coord::zero(), 0., 0., String::new(), 0f64);
    let mut out: Vec<Sheet> = vec![];
    let round = 1.75f64 * 1.75 / 4. * std::f64::consts::PI;
    for (n, line) in gcode.lines().enumerate() {
        if line == ";LAYER_CHANGE" || line == "; CHANGE_LAYER" {
            out.push(Sheet::default());
        }
        if line == ";END" {
            break;
        }
        if let Some(k) = line.strip_prefix(";TYPE:").or(line.strip_prefix("; FEATURE: ")) {
            kind = k.into();
        }
        // Before the first layer go the printer's own steps.
        if out.is_empty() {
            continue;
        }
        if !(line.starts_with("G1 ") || line.starts_with("G0 ")) {
            continue;
        }
        let (mut to, mut push) = (at, 0.);
        for word in line.split(' ').skip(1) {
            let Ok(v) = word[1..].parse::<f64>() else {
                report.faults.push(format!("line {}: {line}", n + 1));
                continue;
            };
            match word.as_bytes()[0] {
                b'X' => to.x = v,
                b'Y' => to.y = v,
                b'Z' => z = v,
                b'E' => push = v,
                b'F' => speed = v / 60.,
                _ => report.faults.push(format!("line {}: {line}", n + 1)),
            }
        }
        if to.x < 0. || to.y < 0. || to.x > bed[0] || to.y > bed[1] || z > bed[2] {
            report.faults.push(format!("line {}: outside the bed: {line}", n + 1));
        }
        let touches = |k: i32| {
            let p = at + (to - at) * (k as f64 / 20.);
            p.x < free[0] && p.y < free[1]
        };
        if at != Coord::zero() && (0..=20).any(touches) {
            report.faults.push(format!("line {}: in the corner that has to be free: {line}", n + 1));
        }
        let long = (to.x - at.x).hypot(to.y - at.y);
        if long == 0. {
            pulled -= push;
            report.retractions += usize::from(push < 0.);
        } else if push > 0. {
            if pulled.abs() > 1e-6 {
                report.faults.push(format!("line {}: draws with the plastic pulled back", n + 1));
            }
            let left = push * round;
            // The ends are written to a thousandth, which in a very short one counts.
            if left / (long + 0.0015) * speed > 15.1 {
                report.faults.push(format!("line {}: {:.1} mm3/s", n + 1, left / long * speed));
            }
            let sheet = out.last_mut().expect("a layer");
            sheet.z = z;
            sheet.strokes.push(Stroke { from: at, to, left, speed, kind: kind.clone() });
        } else {
            report.travel += long;
        }
        at = to;
    }
    report.faults.truncate(10);
    out
}

/// A layer as a picture; each pixel holds how full of plastic it is.
pub struct Grid {
    pub lo: Coord,
    pub w: usize,
    pub h: usize,
    pub full: Vec<f32>,
}

impl Grid {
    fn new(lo: Coord, hi: Coord) -> Grid {
        let side = |a: f64, b: f64| ((b - a) / PIXEL).ceil() as usize + 1;
        let (w, h) = (side(lo.x, hi.x), side(lo.y, hi.y));
        Grid { lo, w, h, full: vec![0.; w * h] }
    }

    /// Ends without caps: where two strokes meet, what one lacks the other has twice.
    fn stroke(&mut self, s: &Stroke, height: f64) {
        let d = s.to - s.from;
        let long = d.x.hypot(d.y);
        let wide = s.left / long / height;
        let (ux, uy) = (d.x / long, d.y / long);
        let clamp = |v: f64, n: usize| (v / PIXEL).floor().clamp(0., n as f64 - 1.) as usize;
        let (x0, x1) = (s.from.x.min(s.to.x) - wide, s.from.x.max(s.to.x) + wide);
        let (y0, y1) = (s.from.y.min(s.to.y) - wide, s.from.y.max(s.to.y) + wide);
        for j in clamp(y0 - self.lo.y, self.h)..=clamp(y1 - self.lo.y, self.h) {
            for i in clamp(x0 - self.lo.x, self.w)..=clamp(x1 - self.lo.x, self.w) {
                let p = Coord {
                    x: self.lo.x + (i as f64 + 0.5) * PIXEL - s.from.x,
                    y: self.lo.y + (j as f64 + 0.5) * PIXEL - s.from.y,
                };
                let (along, across) = (p.x * ux + p.y * uy, (p.x * uy - p.y * ux).abs());
                // The part of the pixel that the stroke covers, across and along.
                let a = ((wide / 2. - across) / PIXEL + 0.5).clamp(0., 1.);
                let b = ((along.min(long - along)) / PIXEL + 0.5).clamp(0., (long / PIXEL).min(1.));
                self.full[j * self.w + i] += (a * b) as f32;
            }
        }
    }

    fn shape(&mut self, a: &MultiPolygon) {
        for j in 0..self.h {
            let y = self.lo.y + (j as f64 + 0.5) * PIXEL;
            let mut xs: Vec<f64> = vec![];
            let mut ring = |r: &LineString| {
                for s in r.0.windows(2) {
                    if (s[0].y > y) != (s[1].y > y) {
                        xs.push(s[0].x + (y - s[0].y) / (s[1].y - s[0].y) * (s[1].x - s[0].x));
                    }
                }
            };
            a.0.iter().for_each(|p| std::iter::once(p.exterior()).chain(p.interiors()).for_each(&mut ring));
            xs.sort_by(f64::total_cmp);
            for s in xs.as_chunks::<2>().0 {
                let at = |x: f64| ((x - self.lo.x) / PIXEL + 0.5).clamp(0., self.w as f64) as usize;
                let (a, b) = (at(s[0]), at(s[1]));
                self.full[j * self.w + a..j * self.w + b.max(a)].fill(1.);
            }
        }
    }

    /// Whether anything within @r is above @least.
    fn spread(&self, r: f64, least: f32) -> Vec<bool> {
        let r = (r / PIXEL).round() as usize;
        let pass = |from: &[bool], n: usize, rows: usize, at: &dyn Fn(usize, usize) -> usize| {
            let mut out = vec![false; from.len()];
            for row in 0..rows {
                let mut last = None;
                let mut next = 0;
                for i in 0..n {
                    while next < n && next <= i + r {
                        if from[at(row, next)] {
                            last = Some(next);
                        }
                        next += 1;
                    }
                    out[at(row, i)] = last.is_some_and(|l| l + r >= i);
                }
            }
            out
        };
        let on: Vec<bool> = self.full.iter().map(|v| *v > least).collect();
        let on = pass(&on, self.w, self.h, &|row, i| row * self.w + i);
        pass(&on, self.h, self.w, &|row, i| i * self.w + row)
    }
}

/// @shapes is what each layer should have, where it is on the bed, and @free its corner where nothing may go.
pub fn check(gcode: &str, shapes: &[MultiPolygon], height: f64, bed: [f64; 3], free: [f64; 2]) -> (Report, Vec<Sheet>) {
    let mut report = Report::default();
    let mut sheets: Vec<Sheet> = vec![];
    for s in read(gcode, bed, free, &mut report) {
        // When a colour goes after another, each one has its own sheet at the same height.
        match sheets.iter_mut().find(|o| (o.z - s.z).abs() < 1e-6) {
            Some(o) => o.strokes.extend(s.strokes),
            None => sheets.push(s),
        }
    }
    sheets.sort_by(|a, b| a.z.total_cmp(&b.z));
    if sheets.len() != shapes.len() {
        report.faults.push(format!("{} layers, and not {}", sheets.len(), shapes.len()));
    }
    for s in sheets.iter().flat_map(|s| &s.strokes) {
        *report.plastic.entry(s.kind.clone()).or_default() += s.left;
    }
    let ends = || sheets.iter().flat_map(|s| &s.strokes).flat_map(|s| [s.from, s.to]);
    let edge = |f: fn(f64, f64) -> f64, by: f64| Coord {
        x: ends().map(|p| p.x).reduce(f).unwrap_or(0.) + by,
        y: ends().map(|p| p.y).reduce(f).unwrap_or(0.) + by,
    };
    let (lo, hi) = (edge(f64::min, -1.), edge(f64::max, 1.));
    let own = |s: &&Stroke| !s.kind.starts_with("Support") && s.kind != "Skirt" && s.kind != "Prime tower";
    let paint = |sheet: &Sheet, f: &dyn Fn(&&Stroke) -> bool| {
        let mut g = Grid::new(lo, hi);
        sheet.strokes.iter().filter(f).for_each(|s| g.stroke(s, height));
        g
    };
    let px = PIXEL * PIXEL;
    let found: Vec<[f64; 5]> = (0..sheets.len().min(shapes.len()))
        .into_par_iter()
        .map(|i| {
            let mine = paint(&sheets[i], &own);
            let firm = paint(&sheets[i], &|s| own(s) && !s.kind.contains("ridge"));
            let mut shape = Grid::new(lo, hi);
            shape.shape(&shapes[i]);
            // Near its edge the piece is always solid.
            let air = Grid { full: shape.full.iter().map(|v| 1. - v).collect(), ..Grid::new(lo, hi) };
            let (near, touching) = (air.spread(0.7, 0.5), air.spread(0.1, 0.5));
            let inside = shape.spread(0.1, 0.5);
            let below = (i > 0).then(|| paint(&sheets[i - 1], &|_| true).spread(0.4, 0.3));
            // A support stops short of what it holds.
            let held = (i > 1).then(|| paint(&sheets[i - 2], &|s| s.kind.starts_with("Support")).spread(0.8, 0.3));
            let mut sum = [0.; 5];
            for k in 0..mine.full.len() {
                let full = mine.full[k];
                let edge = near[k] && !touching[k];
                let nothing = below.as_ref().is_some_and(|b| !b[k]) && !held.as_ref().is_some_and(|h| h[k]);
                sum[0] += f64::from(edge);
                sum[1] += f64::from(edge && full < 0.3);
                sum[2] += f64::from(full > 0.5 && !inside[k]);
                sum[3] += f64::from(full > 1.5);
                sum[4] += f64::from(firm.full[k] > 0.5 && nothing);
            }
            sum.map(|v| v * px)
        })
        .collect();
    for (i, [edge, bare, outside, heaped, air]) in found.into_iter().enumerate() {
        report.edge += edge;
        let all = [&mut report.bare, &mut report.outside, &mut report.heaped, &mut report.in_air];
        for (f, v) in all.into_iter().zip([bare, outside, heaped, air]) {
            f.all += v;
            if v > f.worst {
                (f.worst, f.layer) = (v, i);
            }
        }
    }
    (report, sheets)
}

/// A layer as a picture to look at, in SVG.
pub fn picture(sheet: &Sheet, shape: &MultiPolygon, height: f64) -> String {
    use std::fmt::Write;
    let all = || sheet.strokes.iter().flat_map(|s| [s.from, s.to]);
    let (x0, x1) = all().fold((f64::MAX, f64::MIN), |b, p| (b.0.min(p.x), b.1.max(p.x)));
    let (y0, y1) = all().fold((f64::MAX, f64::MIN), |b, p| (b.0.min(p.y), b.1.max(p.y)));
    let mut s = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='{:.2} {:.2} {:.2} {:.2}'><g transform='scale(1 -1)'>",
        x0 - 1.,
        -y1 - 1.,
        x1 - x0 + 2.,
        y1 - y0 + 2.
    );
    s += "<path fill='#ccc' fill-rule='evenodd' d='";
    for r in shape.0.iter().flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors())) {
        for (i, p) in r.0.iter().enumerate() {
            let _ = write!(s, "{}{:.3} {:.3}", if i == 0 { 'M' } else { 'L' }, p.x, p.y);
        }
    }
    s += "'/>";
    for t in &sheet.strokes {
        let colour = match t.kind.as_str() {
            "Outer wall" => "#e4572e",
            "Inner wall" => "#f3a712",
            "Gap infill" => "#8b2fc9",
            "Bridge" | "Internal Bridge" => "#17bebb",
            "Internal solid infill" => "#3a6ea5",
            "Sparse infill" => "#76b041",
            _ => "#777",
        };
        let wide = t.left / (t.to.x - t.from.x).hypot(t.to.y - t.from.y) / height;
        let _ = write!(
            s,
            "<path stroke='{colour}' stroke-width='{wide:.3}' opacity='.75' d='M{:.3} {:.3}L{:.3} {:.3}'/>",
            t.from.x, t.from.y, t.to.x, t.to.y
        );
    }
    s + "</g></svg>"
}

/// Where the printer would hit what it has finished, when it does some pieces after others. Finished is all that there
/// is when it goes down to start again. @around is how far the nozzle has to stay from it, and @under how high it may be.
pub fn hits(gcode: &str, around: f64, under: f64) -> Vec<String> {
    let (mut at, mut z, mut out) = ([0f64; 2], 0f64, vec![]);
    let empty = ([f64::MAX; 2], [f64::MIN; 2], 0f64);
    let (mut done, mut now) = (vec![], empty);
    let body = gcode.split_once(";LAYER_CHANGE").map_or("", |b| b.1);
    for (n, line) in body.lines().take_while(|l| *l != ";END").enumerate() {
        if !(line.starts_with("G1 ") || line.starts_with("G0 ")) {
            continue;
        }
        let word = |a: char| line.split(' ').find_map(|w| w.strip_prefix(a)?.parse::<f64>().ok());
        z = word('Z').unwrap_or(z);
        let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
        let draws = to != at && word('E').is_some_and(|e| e > 0.);
        if draws && z < now.2 - 1e-6 {
            if now.2 > under {
                out.push(format!("a finished piece is {:.1} mm high, and only {under} fit under the rod", now.2));
            }
            done.push(std::mem::replace(&mut now, empty));
        }
        for (lo, hi, top) in done.iter().filter(|d| z < d.2 + 1.) {
            let near = (0..=20).any(|k| {
                let p: [f64; 2] = std::array::from_fn(|a| at[a] + (to[a] - at[a]) * k as f64 / 20.);
                let far: [f64; 2] = std::array::from_fn(|a| (lo[a] - p[a]).max(p[a] - hi[a]).max(0.));
                far[0].hypot(far[1]) < around
            });
            if near {
                out.push(format!("move {n}: hits a finished piece {top:.1} mm high: {line}"));
            }
        }
        if draws {
            for a in 0..2 {
                now.0[a] = now.0[a].min(at[a]).min(to[a]);
                now.1[a] = now.1[a].max(at[a]).max(to[a]);
            }
            now.2 = z;
        }
        at = to;
    }
    out.truncate(10);
    out
}
