//! Areas of one layer: growing and shrinking them, and filling them with lines.
use geo::{
    buffer::{Buffer, BufferStyle, LineJoin},
    Area, BooleanOps, BoundingRect, Coord, Intersects, LineString, MultiLineString, MultiPolygon, Simplify,
};
use std::collections::HashMap;

pub type Path = Vec<Coord>;

pub fn none() -> MultiPolygon {
    MultiPolygon(vec![])
}

/// Grown by @d (shrunk if negative), with its corners kept sharp.
pub fn grow(a: &MultiPolygon, d: f64) -> MultiPolygon {
    if a.0.is_empty() || d == 0. {
        return a.clone();
    }
    a.buffer_with_style(BufferStyle::new(d).line_join(LineJoin::Miter(0.9)))
}

/// Without what is narrower than twice @r.
pub fn open(a: &MultiPolygon, r: f64) -> MultiPolygon {
    let core = grow(a, -r);
    if core.0.is_empty() {
        return core;
    }
    grow(&core, r + 0.001).intersection(a)
}

/// Without the pieces smaller than @mm2.
pub fn drop_small(a: MultiPolygon, mm2: f64) -> MultiPolygon {
    MultiPolygon(a.0.into_iter().filter(|p| p.unsigned_area() > mm2).collect())
}

/// Every edge of the area, as closed paths whose last point is the first one.
pub fn rings(a: &MultiPolygon) -> Vec<Path> {
    let s = a.simplify(0.008);
    s.0.iter().flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors())).map(|r| r.0.clone()).collect()
}

pub fn dist(a: Coord, b: Coord) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn length(p: &[Coord]) -> f64 {
    p.windows(2).map(|s| dist(s[0], s[1])).sum()
}

fn clip(area: &MultiPolygon, lines: Vec<LineString>) -> Vec<Path> {
    area.clip(&MultiLineString::new(lines), false).0.into_iter().map(|l| l.0).filter(|l| l.len() > 1).collect()
}

/// Straight lines that keep their place from one layer to the next, each with its number.
pub fn hatch(area: &MultiPolygon, step: f64, angle: f64) -> Vec<(i64, Path)> {
    let Some(b) = area.bounding_rect() else { return vec![] };
    let (c, s) = (angle.cos(), angle.sin());
    let m = b.center();
    let r = b.width().hypot(b.height()) / 2. + step;
    let base = m.y * c - m.x * s;
    let line = |i: i64| {
        let d = i as f64 * step - base;
        let p = |r: f64| Coord { x: m.x - s * d + c * r, y: m.y + c * d + s * r };
        LineString(vec![p(-r), p(r)])
    };
    let all = (((base - r) / step) as i64..=((base + r) / step) as i64).map(line).collect();
    let number = |p: &Path| ((p[0].y * c - p[0].x * s) / step).round() as i64;
    clip(area, all).into_iter().map(|p| (number(&p), vec![p[0], *p.last().unwrap()])).collect()
}

/// The lines of a hatch joined end to end, back and forth, where the next one is beside.
pub fn zigzag(area: &MultiPolygon, step: f64, angle: f64) -> Vec<Path> {
    let mut rows: HashMap<i64, Vec<Path>> = HashMap::new();
    for (i, p) in hatch(area, step, angle) {
        rows.entry(i).or_default().push(p);
    }
    let mut order: Vec<i64> = rows.keys().copied().collect();
    order.sort();
    let edge = grow(area, 0.02);
    let mut out = vec![];
    for first in order {
        while let Some(mut path) = rows.get_mut(&first).and_then(Vec::pop) {
            let mut row = first + 1;
            while let Some(beside) = rows.get_mut(&row) {
                let end = *path.last().unwrap();
                let near = |p: &Path| dist(p[0], end).min(dist(p[1], end));
                let Some(k) = (0..beside.len()).min_by(|a, b| near(&beside[*a]).total_cmp(&near(&beside[*b]))) else {
                    break;
                };
                let mut next = beside[k].clone();
                if dist(next[1], end) < dist(next[0], end) {
                    next.reverse();
                }
                let middle = Coord { x: (next[0].x + end.x) / 2., y: (next[0].y + end.y) / 2. };
                if dist(next[0], end) > step * 2.5 || !edge.intersects(&middle) {
                    break;
                }
                beside.swap_remove(k);
                path.extend(next);
                row += 1;
            }
            out.push(path);
        }
    }
    out
}

/// A filling that is as strong in every direction and never crosses itself in a layer.
/// @fill is the part of the area that the lines cover.
pub fn gyroid(area: &MultiPolygon, width: f64, fill: f64, z: f64) -> Vec<Path> {
    /// Length of its lines over the area, for a wave of one radian a millimetre (`gyroid_density`).
    const DENSITY: f64 = 0.3938;
    let Some(b) = area.bounding_rect() else { return vec![] };
    let k = fill / width / DENSITY;
    let all = gyroid_lines(b.min(), b.max(), k, z, 0.3 / k).into_iter().map(LineString).collect();
    clip(area, all)
}

fn gyroid_lines(lo: Coord, hi: Coord, k: f64, z: f64, step: f64) -> Vec<Path> {
    let (cz, sz) = ((z * k).cos(), (z * k).sin());
    let value = |i: i64, j: i64| {
        let (x, y) = (i as f64 * step * k, j as f64 * step * k);
        x.sin() * y.cos() + y.sin() * cz + sz * x.cos() + 1e-9
    };
    let range = |lo: f64, hi: f64| (lo / step).floor() as i64..(hi / step).ceil() as i64;
    // Where the wave crosses zero on each edge of a fine grid; an edge is its cell and its way.
    type Edge = (i64, i64, bool);
    let point = |(i, j, up): Edge| {
        let (a, b) = (value(i, j), if up { value(i, j + 1) } else { value(i + 1, j) });
        let t = a / (a - b);
        let (x, y) = (i as f64 + if up { 0. } else { t }, j as f64 + if up { t } else { 0. });
        Coord { x: x * step, y: y * step }
    };
    let mut links: HashMap<Edge, Vec<Edge>> = HashMap::new();
    for i in range(lo.x, hi.x) {
        for j in range(lo.y, hi.y) {
            let c = [value(i, j), value(i + 1, j), value(i + 1, j + 1), value(i, j + 1)].map(|v| v > 0.);
            let sides = [(i, j, false), (i + 1, j, true), (i, j + 1, false), (i, j, true)];
            let cuts: Vec<Edge> = (0..4).filter(|s| c[*s] != c[(s + 1) % 4]).map(|s| sides[s]).collect();
            for pair in cuts.chunks(2) {
                links.entry(pair[0]).or_default().push(pair[1]);
                links.entry(pair[1]).or_default().push(pair[0]);
            }
        }
    }
    let mut starts: Vec<(usize, Edge)> = links.iter().map(|(e, l)| (l.len(), *e)).collect();
    starts.sort(); // the loose ends first
    let mut out = vec![];
    for (_, start) in starts {
        let (mut at, mut path) = (start, vec![point(start)]);
        while let Some(to) = links.get_mut(&at).and_then(Vec::pop) {
            let back = links.get_mut(&to).unwrap();
            if let Some(i) = back.iter().position(|e| *e == at) {
                back.swap_remove(i);
            }
            path.push(point(to));
            at = to;
        }
        if path.len() > 1 {
            out.push(path);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gyroid_density() {
        let (n, side) = (40, 63.);
        let long = |z: usize| -> f64 {
            let all = gyroid_lines(
                Coord::zero(),
                Coord { x: side, y: side },
                1.,
                z as f64 * std::f64::consts::TAU / n as f64,
                0.1,
            );
            all.iter().map(|p| length(p)).sum()
        };
        let density = (0..n).map(long).sum::<f64>() / n as f64 / side / side;
        assert!((density - 0.3938).abs() < 0.004, "{density}");
    }
}
