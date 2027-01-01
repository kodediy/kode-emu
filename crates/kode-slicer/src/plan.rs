//! What the nozzle draws in each layer of a piece.
use crate::area::*;
use crate::medial::middle;
use crate::mesh::{bounds, cut, ways, Tri};
use geo::{Area, BooleanOps, BoundingRect, ConvexHull, Coord, Intersects, MultiPolygon, Polygon, Simplify};
use rayon::prelude::*;
use std::f64::consts::{FRAC_PI_4, PI};

/// What a line is for, in the order in which each part of a layer is drawn.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Skirt,
    Support,
    SupportTop,
    Inner,
    Outer,
    Thin,
    Bridge,
    /// Solid on top of the sparse filling: short bridges from line to line.
    Over,
    Solid,
    Sparse,
    /// Where each colour starts. The printer draws it before the rest.
    Tower,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    /// A closed one ends where it starts.
    pub path: Path,
    /// One for each stretch between two points. Lines this far apart fill the area between them.
    pub width: Vec<f64>,
    /// The stretches with nothing under them.
    pub hangs: Vec<bool>,
}

impl Line {
    fn new(kind: Kind, path: Path, width: f64) -> Line {
        let n = path.len() - 1;
        Line { kind, path, width: vec![width; n], hangs: vec![false; n] }
    }
    pub fn closed(&self) -> bool {
        self.path.len() > 2 && dist(self.path[0], self.path[self.path.len() - 1]) < 1e-6
    }
}

pub struct Layer {
    /// Where the nozzle goes.
    pub z: f64,
    /// Each separate part of the piece in this layer, with its lines. The supports are one more.
    pub parts: Vec<Vec<Line>>,
    pub shape: MultiPolygon,
}

pub struct Plan {
    pub layers: Vec<Layer>,
    pub height: f64,
    pub size: [f64; 3],
}

/// What the piece is for. It is the only thing a person chooses.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Use {
    /// To see whether it fits: fast and light.
    Try,
    Use,
    /// To take knocks and loads.
    Strong,
}

pub struct How {
    pub height: f64,
    /// Of a line as it is left on the piece, its rounded sides included.
    pub line: f64,
    pub walls: usize,
    /// Of solid layers above and below, in millimetres.
    pub skin: f64,
    pub fill: f64,
    pub supports: bool,
}

impl How {
    pub fn to(what: Use) -> How {
        let (height, walls, skin, fill) = match what {
            Use::Try => (0.28, 2, 0.8, 0.08),
            Use::Use => (0.20, 3, 0.8, 0.15),
            Use::Strong => (0.20, 5, 1.0, 0.35),
        };
        How { height, line: 0.45, walls, skin, fill, supports: true }
    }
    /// From one line to the next one: a line's sides are round, so they overlap a little.
    pub fn step(&self) -> f64 {
        self.line - self.height * (1. - PI / 4.)
    }
}

/// The steepest a layer may go beyond the one below, in layers' heights: 50 degrees.
const LEAN: f64 = 1.2;
const LONGEST_BRIDGE: f64 = 15.;
/// Air between a support and the sides of the piece, and layers of it above and below.
const SUPPORT_GAP: f64 = 0.35;
const SUPPORT_SKIP: usize = 1;

pub fn plan(t: &[Tri], how: &How) -> Plan {
    let (lo, hi) = bounds(t);
    let n = ((hi[2] / how.height).round() as usize).max(1);
    let heights: Vec<f64> = (0..n).map(|i| (i as f64 + 0.5) * how.height).collect();
    let cuts = cut(t, &heights);
    let held = if how.supports { supports(&cuts, how) } else { vec![none(); n] };
    let inner: Vec<Vec<Part>> = (0..n).into_par_iter().map(|i| parts(&cuts, i, how)).collect();
    let sparse: Vec<_> =
        inner.iter().map(|l| MultiPolygon(l.iter().flat_map(|p| p.hollow.0.clone()).collect())).collect();
    // A hollow of a few layers is not worth it: it is filled.
    let thick = ((1. / how.height).ceil() as usize).max(2);
    let run = |from: usize| match sparse.get(from..from + thick) {
        Some(all) => all[1..].iter().fold(all[0].clone(), |s, a| if s.0.is_empty() { s } else { s.intersection(a) }),
        None => none(),
    };
    let runs: Vec<MultiPolygon> = (0..n).into_par_iter().map(run).collect();
    let sparse: Vec<MultiPolygon> = (0..n)
        .into_par_iter()
        .map(|i| {
            let all = (i.saturating_sub(thick - 1)..=i).filter(|j| !runs[*j].0.is_empty());
            let all = all.fold(none(), |s, j| if s.0.is_empty() { runs[j].clone() } else { s.union(&runs[j]) });
            drop_small(open(&all, how.step()), 15.)
        })
        .collect();
    let layers = inner.into_par_iter().enumerate();
    let layers = layers.map(|(i, parts)| layer(&cuts, &held, &sparse, i, parts, how)).collect();
    Plan { layers, height: how.height, size: std::array::from_fn(|k| hi[k] - lo[k]) }
}

/// The way in which the lines over @hole lie best on what there is at their two ends, if there is one.
/// @reach is how far from the hole that may be.
fn bridge(hole: &Polygon, reach: f64, over: &MultiPolygon, below: &MultiPolygon) -> Option<f64> {
    let span = grow(&MultiPolygon(vec![hole.clone()]), reach).intersection(over);
    let below = grow(below, 0.05);
    let tries = (0..18).filter_map(|k| {
        let angle = k as f64 * PI / 18.;
        let (mut all, mut on, mut longest) = (0., 0., 0f64);
        for (_, l) in hatch(&span, 0.5, angle) {
            let long = dist(l[0], l[1]);
            all += long;
            if below.intersects(&l[0]) && below.intersects(&l[1]) {
                on += long;
            }
            longest = longest.max(long);
        }
        (on > all * 0.9 && all > 0. && longest < LONGEST_BRIDGE).then_some((longest, angle))
    });
    tries.min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
}

/// Lays the piece on the face that asks for least support, holds it best and leaves it low.
pub fn lay(t: &[Tri]) -> Vec<Tri> {
    let how = How { height: 0.5, ..How::to(Use::Use) };
    let tries = ways(t).into_par_iter().map(|t| {
        let high = bounds(&t).1[2];
        let heights: Vec<f64> =
            (0..(high / how.height).ceil() as usize).map(|i| (i as f64 + 0.5) * how.height).collect();
        let cuts = cut(&t, &heights);
        let held: f64 = supports(&cuts, &how).iter().map(|s| s.unsigned_area() * how.height).sum();
        // How narrow it stands: that is what makes a tall one fall.
        let base = cuts[0].convex_hull();
        let wide = base.bounding_rect().map_or(0., |r| base.unsigned_area() / r.width().hypot(r.height()));
        (held + high * 25. + 3. * high * high / (wide + 0.1), t)
    });
    tries.min_by(|a, b| a.0.total_cmp(&b.0)).map_or_else(|| t.to_vec(), |b| b.1)
}

/// What has to be held in each layer, down to the bed or to the piece itself.
fn supports(cuts: &[MultiPolygon], how: &How) -> Vec<MultiPolygon> {
    let n = cuts.len();
    let needs: Vec<MultiPolygon> = (0..n)
        .into_par_iter()
        .map(|i| {
            if i == 0 {
                return none();
            }
            let hangs = open(&cuts[i].difference(&grow(&cuts[i - 1], LEAN * how.height)), 0.05);
            let needs = hangs
                .0
                .into_iter()
                .filter(|p| p.unsigned_area() > 0.3 && bridge(p, 0.8, &cuts[i], &cuts[i - 1]).is_none());
            grow(&MultiPolygon(needs.collect()), 1.)
        })
        .collect();
    let near: Vec<MultiPolygon> = cuts.par_iter().map(|c| grow(c, SUPPORT_GAP)).collect();
    let mut out = vec![none(); n];
    let mut all = none();
    for i in (0..n).rev() {
        if let Some(more) = needs.get(i + 1 + SUPPORT_SKIP) {
            if !more.0.is_empty() {
                all = all.union(more);
            }
        }
        if all.0.is_empty() {
            continue;
        }
        // The further down, the wider, so that a tall one stands.
        if i.is_multiple_of((2. / how.height) as usize) {
            all = grow(&all, 0.08).simplify(0.05);
        }
        all = drop_small(open(&all.difference(&near[i]), 0.3), 2.);
        out[i] = if i > 0 { all.difference(&near[i - 1]) } else { all.clone() };
    }
    out
}

/// A separate part of a layer: its walls, what is left inside them, and what of that may be hollow.
struct Part {
    lines: Vec<Line>,
    inside: MultiPolygon,
    hollow: MultiPolygon,
}

fn parts(cuts: &[MultiPolygon], i: usize, how: &How) -> Vec<Part> {
    let (n, step) = (cuts.len(), how.step());
    let skins = (how.skin / how.height).round() as usize;
    // The first layer is pressed against the bed and spreads.
    let squash = if i == 0 { 0.1 } else { 0. };
    let shape = grow(&cuts[i], -(how.line - step) / 2. - squash);
    let wide_below = if i == 0 { none() } else { grow(&cuts[i - 1], how.line / 2.) };
    let part = |p: Polygon| {
        let part = MultiPolygon(vec![p]);
        let (mut lines, inside) = walls(&part, how.walls, step, Kind::Outer);
        if i > 0 && !part.difference(&wide_below).0.is_empty() {
            lines.iter_mut().for_each(|l| mark_hanging(l, &cuts[i - 1]));
        }
        let mut hollow = none();
        if i >= skins && i + skins < n && !inside.0.is_empty() {
            let around = (i - skins..=i + skins).filter(|j| *j != i);
            let covered = around.fold(inside.clone(), |s, j| if s.0.is_empty() { s } else { s.intersection(&cuts[j]) });
            hollow = open(&inside.difference(&grow(&inside.difference(&covered), 2. * step)), step);
        }
        Part { lines, inside, hollow }
    };
    shape.0.into_iter().map(part).collect()
}

fn layer(
    cuts: &[MultiPolygon],
    held: &[MultiPolygon],
    hollow: &[MultiPolygon],
    i: usize,
    parts: Vec<Part>,
    how: &How,
) -> Layer {
    let step = how.step();
    let below = if i == 0 { cuts[0].clone() } else { cuts[i - 1].clone() };
    let angle = if i.is_multiple_of(2) { FRAC_PI_4 } else { -FRAC_PI_4 };
    let mut out = vec![];
    for Part { mut lines, inside, .. } in parts {
        let mut sparse = inside.intersection(&hollow[i]);
        let mut solid = inside.difference(&sparse);

        // Over the air the lines go from one side to the other.
        if i > 0 {
            let supported = held.get(i.wrapping_sub(1 + SUPPORT_SKIP)).map(|h| below.union(h));
            let air = open(&solid.difference(supported.as_ref().unwrap_or(&below)), step);
            for hole in drop_small(air, 1.).0 {
                let Some(angle) = bridge(&hole, how.walls as f64 * step + 0.8, &cuts[i], &below) else { continue };
                let span = grow(&MultiPolygon(vec![hole]), 1.2).intersection(&inside);
                for l in zigzag(&grow(&span, -step * 0.35), step, angle) {
                    lines.push(Line::new(Kind::Bridge, l, step));
                }
                solid = solid.difference(&span);
                sparse = sparse.difference(&span);
            }
        }
        // What is narrow is filled along, not with thousands of tiny lines across.
        let wide = open(&solid, step * 2.5);
        let beside = grow(&wide, 0.02);
        let (narrow, scraps): (Vec<_>, Vec<_>) = (solid.difference(&wide).0.into_iter())
            .partition(|p| p.unsigned_area() > 9. * step * step || !beside.intersects(p));
        let wide = if scraps.is_empty() { wide } else { wide.union(&MultiPolygon(scraps)) };
        lines.extend(walls(&open(&MultiPolygon(narrow), 0.05), 99, step, Kind::Solid).0);
        let over = i > 0 && wide.intersection(&hollow[i - 1]).unsigned_area() > 2.;
        let kind = if over { Kind::Over } else { Kind::Solid };
        for l in zigzag(&grow(&wide, -step * 0.4), step, angle) {
            lines.push(Line::new(kind, l, step));
        }
        for l in gyroid(&grow(&sparse, -step * 0.1), step, how.fill, (i as f64 + 0.5) * how.height) {
            if length(&l) > 1. {
                lines.push(Line::new(Kind::Sparse, geo::LineString(l).simplify(0.02).0, step));
            }
        }
        out.push(lines);
    }

    if !held[i].0.is_empty() {
        let top = (1..=2).fold(none(), |s, k| match held.get(i + k) {
            Some(above) => s.union(&held[i].difference(above)),
            None => held[i].clone(),
        });
        let top = open(&top, 0.3);
        let mut lines = vec![];
        let (close, far) = if i == 0 { (step * 2., step * 4.) } else { (step * 1.5, step * 5.) };
        let rest = held[i].difference(&top);
        // Lines alone would fall: an outline ties them.
        for l in rings(&grow(&rest, -step / 2.)).into_iter().chain(zigzag(&grow(&rest, -step * 1.2), far, 0.)) {
            lines.push(Line::new(Kind::Support, l, step));
        }
        for l in zigzag(&grow(&top, -step / 2.), close, PI / 2.) {
            lines.push(Line::new(Kind::SupportTop, l, step));
        }
        out.push(lines);
    }
    Layer { z: (i + 1) as f64 * how.height, parts: out, shape: cuts[i].clone() }
}

/// Up to @count lines along the edge of the area, and what is left inside them.
/// Where two lines do not fit, one goes down the middle, as wide as the gap.
fn walls(area: &MultiPolygon, count: usize, step: f64, outer: Kind) -> (Vec<Line>, MultiPolygon) {
    let (mut lines, mut rest) = (vec![], area.clone());
    for k in 0..count {
        if rest.0.is_empty() {
            break;
        }
        let kind = if k > 0 && outer == Kind::Outer { Kind::Inner } else { outer };
        // What would leave a gap too thin to fill goes as two lines, a little wider.
        let wide = open(&rest, step * 1.25);
        for ring in rings(&grow(&wide, -step / 2.)) {
            if length(&ring) > step {
                lines.push(Line::new(kind, with_seam(ring), step));
            }
        }
        let thin = rest.difference(&wide);
        let thin = thin.0.into_iter().filter(|p| !grow(&MultiPolygon(vec![p.clone()]), -0.08).0.is_empty());
        let single = if outer == Kind::Outer { Kind::Thin } else { outer };
        for (path, width) in middle(&MultiPolygon(thin.collect()), 0.2, &rest) {
            thin_lines(path, width, step, single, &mut lines);
        }
        rest = grow(&wide, -step);
    }
    (lines, drop_small(open(&rest, step * 0.25), step * step))
}

/// One line along the middle or, where it would be too wide for the nozzle, two beside each other.
fn thin_lines(path: Path, width: Vec<f64>, step: f64, kind: Kind, out: &mut Vec<Line>) {
    let mut from = 0;
    while from + 1 < path.len() {
        let two = |k: usize| width[k] + width[k + 1] > step * 3.3;
        let to = (from + 1..path.len() - 1).find(|k| two(*k) != two(from)).unwrap_or(path.len() - 1);
        let (p, w) = (&path[from..=to], &width[from..=to]);
        let mean: Vec<f64> = w.windows(2).map(|w| (w[0] + w[1]) / 2.).collect();
        if !two(from) {
            let n = mean.len();
            out.push(Line { kind, path: p.to_vec(), width: mean, hangs: vec![false; n] });
        } else {
            let (n, ring) = (p.len(), p.len() > 3 && dist(p[0], p[p.len() - 1]) < 1e-6);
            let way = |a: Coord, b: Coord| (b - a) / dist(a, b).max(1e-9);
            let side = |k: usize, s: f64| {
                let before = if k > 0 { Some(way(p[k - 1], p[k])) } else { ring.then(|| way(p[n - 2], p[0])) };
                let after = if k + 1 < n { Some(way(p[k], p[k + 1])) } else { ring.then(|| way(p[0], p[1])) };
                let (u, v) = (before.or(after).unwrap(), after.or(before).unwrap());
                // At a corner it goes out to where the two sides meet, as long as that is near.
                let t = (u + v) / (1. + u.x * v.x + u.y * v.y).max(0.5);
                let far = s * w[k] / 4.;
                // The line that closes the end has to reach it.
                let along = match (k, ring) {
                    (0, false) if from == 0 => -w[k] / 4.,
                    (_, false) if k + 1 == n && to + 1 == path.len() => w[k] / 4.,
                    _ => 0.,
                };
                Coord { x: p[k].x - t.y * far + t.x * along, y: p[k].y + t.x * far + t.y * along }
            };
            let half: Vec<f64> = mean.iter().map(|w| w / 2.).collect();
            let (there, back): (Path, Path) =
                ((0..n).map(|k| side(k, 1.)).collect(), (0..n).map(|k| side(k, -1.)).collect());
            if ring {
                for path in [there, back] {
                    out.push(Line { kind, path, width: half.clone(), hangs: vec![false; n - 1] });
                }
            } else {
                let path: Path = there.iter().chain(back.iter().rev()).chain([&there[0]]).copied().collect();
                let ends = ([w[n - 1] / 2.], [w[0] / 2.]);
                let width: Vec<f64> =
                    half.iter().chain(&ends.0).chain(half.iter().rev()).chain(&ends.1).copied().collect();
                let n = width.len();
                out.push(Line { kind, path, width, hangs: vec![false; n] });
            }
        }
        from = to;
    }
}

/// A closed line starts where it shows least: in an inner corner, in an outer one or at the back.
fn with_seam(mut ring: Path) -> Path {
    ring.pop();
    let n = ring.len();
    let back = ring.iter().map(|p| p.y).fold(f64::MIN, f64::max);
    let cost = |i: usize| {
        let (a, b, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let (u, v) = (b - a, c - b);
        let turn = (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y);
        let hides = match turn {
            t if t < -0.6 => 30. - 5. * t,
            t if t > 0.6 => 15. + 5. * t,
            _ => 0.,
        };
        (back - b.y) * 0.3 - b.x * 0.01 - hides
    };
    let at = (0..n).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap();
    ring.rotate_left(at);
    ring.push(ring[0]);
    ring
}

/// Cuts the line in short stretches and marks those whose middle has nothing under it.
fn mark_hanging(l: &mut Line, below: &MultiPolygon) {
    let (mut path, mut width, mut hangs) = (vec![l.path[0]], vec![], vec![]);
    for (k, s) in l.path.windows(2).enumerate() {
        let parts = (dist(s[0], s[1]) / 0.8).ceil().max(1.) as usize;
        let at = |j: f64| s[0] + (s[1] - s[0]) * (j / parts as f64);
        for j in 0..parts {
            let air = !below.intersects(&at(j as f64 + 0.5));
            if hangs.last() == Some(&air) && j > 0 {
                *path.last_mut().unwrap() = at(j as f64 + 1.);
                continue;
            }
            path.push(at(j as f64 + 1.));
            width.push(l.width[k]);
            hangs.push(air);
        }
    }
    (l.path, l.width, l.hangs) = (path, width, hangs);
}

/// A few lines around everything before starting, and wider when the piece stands on little.
pub fn skirt(first: &MultiPolygon, size: [f64; 3], how: &How) -> Vec<Line> {
    let step = how.step();
    let foot = first.unsigned_area();
    let brim = size[2] > 6. * foot.sqrt() || foot < 40.;
    let (around, loops, gap) =
        if brim { (first.clone(), 10, step / 2.) } else { (MultiPolygon(vec![first.convex_hull()]), 2, 3.) };
    let mut out = vec![];
    for k in (0..loops).rev() {
        let edge = MultiPolygon(
            grow(&around, gap + k as f64 * step).0.iter().map(|p| Polygon::new(p.exterior().clone(), vec![])).collect(),
        );
        out.extend(rings(&edge).into_iter().map(|r| Line::new(Kind::Skirt, r, step)));
    }
    out
}

/// Lines of the tower where each colour starts: squares one inside another, from the edge in. The ones below 0 go out
/// of it, to hold it to the bed.
pub fn tower(corner: Coord, side: f64, lines: std::ops::Range<i32>, how: &How) -> Vec<Line> {
    let step = how.step();
    let square = |k: i32| {
        let (a, b) = ((k as f64 + 0.5) * step, side - (k as f64 + 0.5) * step);
        let path = [(a, a), (b, a), (b, b), (a, b), (a, a)].map(|(x, y)| corner + Coord { x, y }).to_vec();
        Line::new(Kind::Tower, path, step)
    };
    lines.filter(|k| (*k as f64 + 1.5) * step < side / 2.).map(square).collect()
}
