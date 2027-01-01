//! The lines of a piece for a window to draw: few bytes, and no more stretches than are seen.
use crate::{
    area::dist,
    gcode::Plastic,
    plan::{Kind, Line, Plan},
};
use geo::Coord;

/// What a stretch may leave its line by, and two widths differ by, to be told as one: nobody sees it.
const OFF: f64 = 0.03;
const WIDER: f64 = 0.06;

/// Each layer: how many stretches it has, then each as x0 y0 x1 y1, in hundredths of a millimetre from the piece's
/// corner (i16), its width in the same (u8) and its kind (u8, the order in [`Kind`]). All of it little-endian.
pub fn lines(plan: &Plan) -> Vec<u8> {
    let mut out = vec![];
    for layer in &plan.layers {
        let all: Vec<_> = layer.parts.iter().flatten().flat_map(stretches).collect();
        out.extend((all.len() as u32).to_le_bytes());
        for (a, b, wide, kind) in all {
            for v in [a.x, a.y, b.x, b.y] {
                out.extend(((v * 100.).round().clamp(-32768., 32767.) as i16).to_le_bytes());
            }
            out.extend([(wide * 100.).round().min(255.) as u8, kind as u8]);
        }
    }
    out
}

fn stretches(l: &Line) -> Vec<(Coord, Coord, f64, Kind)> {
    let (mut out, mut from) = (vec![], 0);
    while from + 1 < l.path.len() {
        let mut to = from + 1;
        while to + 1 < l.path.len() && straight(&l.path[from..=to + 1]) && (l.width[to] - l.width[from]).abs() < WIDER {
            to += 1;
        }
        out.push((l.path[from], l.path[to], l.width[from], l.kind));
        from = to;
    }
    out
}

/// Whether all that is between its two ends is on the way from one to the other.
fn straight(p: &[Coord]) -> bool {
    let (a, b) = (p[0], p[p.len() - 1]);
    let (way, long) = (b - a, dist(a, b));
    long > OFF
        && p[1..p.len() - 1].iter().all(|q| {
            let d = *q - a;
            let along = (d.x * way.x + d.y * way.y) / long;
            (d.x * way.y - d.y * way.x).abs() / long < OFF && (0. ..=long).contains(&along)
        })
}

/// Grams of plastic in it, its supports included.
pub fn grams(plan: &Plan, plastic: &Plastic) -> f64 {
    let lines = plan.layers.iter().flat_map(|l| l.parts.iter().flatten());
    let area: f64 = lines.flat_map(|l| l.path.windows(2).zip(&l.width).map(|(p, w)| dist(p[0], p[1]) * w)).sum();
    area * plan.height * plastic.density
}
