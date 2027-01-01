//! The line down the middle of what is too thin for two: how a thin wall is filled.
use crate::area::{dist, grow, length, Path};
use boostvoronoi::prelude::*;
use geo::{Coord, Intersects, MultiPolygon, Polygon, Simplify};
use std::collections::BTreeMap;

const SCALE: f64 = 1e4;
const HAIR: f64 = 0.003;

/// A path and how wide it has to be at each of its points.
pub type Wide = (Path, Vec<f64>);

/// The middle of every part of @thin, except where it is narrower than @least.
/// Its ends grow until the line reaches the end of the area, inside @room.
pub fn middle(thin: &MultiPolygon, least: f64, room: &MultiPolygon) -> Vec<Wide> {
    let mut out = vec![];
    // A hair smaller, so that no edge touches another one.
    for p in &grow(&thin.simplify(0.01), -HAIR).0 {
        for (path, width) in skeleton(p).unwrap_or_default() {
            for (mut path, mut width) in wide_enough(path, width, least) {
                for _ in 0..2 {
                    path.reverse();
                    width.reverse();
                    reach(&mut path, &mut width, room);
                }
                if length(&path) > 0.25 {
                    out.push((path, width));
                }
            }
        }
    }
    out
}

fn wide_enough(path: Path, width: Vec<f64>, least: f64) -> Vec<Wide> {
    let mut out: Vec<Wide> = vec![(vec![], vec![])];
    for i in 0..path.len() {
        if i > 0 && (width[i] >= least) != (width[i - 1] >= least) {
            let t = (least - width[i - 1]) / (width[i] - width[i - 1]);
            let (a, b) = (path[i - 1], path[i]);
            let last = out.last_mut().unwrap();
            last.0.push(a + (b - a) * t);
            last.1.push(least);
            if width[i] < least {
                out.push((vec![], vec![]));
            }
        }
        if width[i] >= least {
            let last = out.last_mut().unwrap();
            last.0.push(path[i]);
            last.1.push(width[i]);
        }
    }
    out.retain(|w| w.0.len() > 1);
    out
}

/// The end of a line stops half its width before the edge; where it stops earlier, it goes on.
fn reach(path: &mut Path, width: &mut Vec<f64>, room: &MultiPolygon) {
    let n = path.len();
    let (a, b, w) = (path[n - 2], path[n - 1], width[n - 1]);
    let l = dist(a, b);
    if l < 1e-6 || path[0] == b {
        return;
    }
    let way = (b - a) / l;
    if room.intersects(&(b + way * (w + 0.02))) {
        path.push(b + way * (w / 2.));
        width.push(w);
    }
}

fn skeleton(p: &Polygon) -> Result<Vec<Wide>, BvError> {
    let mut sides: Vec<[i32; 4]> = vec![];
    for r in std::iter::once(p.exterior()).chain(p.interiors()) {
        let mut q: Vec<[i32; 2]> =
            r.0.iter().map(|c| [(c.x * SCALE).round() as i32, (c.y * SCALE).round() as i32]).collect();
        q.dedup();
        sides.extend(q.windows(2).map(|s| [s[0][0], s[0][1], s[1][0], s[1][1]]));
    }
    let d = Builder::<i32>::default().with_segments(sides.iter())?.build()?;
    let place = |v: VertexIndex| -> Result<Coord, BvError> {
        let v = d.vertex(v)?;
        Ok(Coord { x: v.x() / SCALE, y: v.y() / SCALE })
    };
    // What the middle is made of: points, how far the edge is, and who is beside whom.
    let mut at: BTreeMap<usize, (Coord, f64)> = BTreeMap::new();
    let mut links: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for e in d.edges() {
        if !e.is_primary() || e.id().usize() > e.twin()?.usize() {
            continue;
        }
        let (Some(a), Some(b)) = (e.vertex0(), d.edge_get_vertex1(e.id())?) else { continue };
        let (pa, pb) = (place(a)?, place(b)?);
        if a == b || !p.intersects(&((pa + pb) / 2.)) {
            continue;
        }
        let side = sides[d.cell(e.cell()?)?.source_index().usize()].map(|v| v as f64 / SCALE);
        for (v, c) in [(a, pa), (b, pb)] {
            at.insert(v.usize(), (c, far(c, side) + HAIR));
        }
        links.entry(a.usize()).or_default().push(b.usize());
        links.entry(b.usize()).or_default().push(a.usize());
    }
    prune(&at, &mut links);
    Ok(chains(&at, links))
}

fn far(p: Coord, s: [f64; 4]) -> f64 {
    let (a, b) = (Coord { x: s[0], y: s[1] }, Coord { x: s[2], y: s[3] });
    let (d, e) = (b - a, p - a);
    let t = ((d.x * e.x + d.y * e.y) / (d.x * d.x + d.y * d.y)).clamp(0., 1.);
    dist(p, a + d * t)
}

type Points = BTreeMap<usize, (Coord, f64)>;
type Links = BTreeMap<usize, Vec<usize>>;

/// Takes away the twigs that go into each corner.
fn prune(at: &Points, links: &mut Links) {
    let mut twigs = vec![];
    for (end, l) in links.iter().filter(|(_, l)| l.len() == 1) {
        let (mut path, mut to) = (vec![*end], l[0]);
        while links[&to].len() == 2 {
            let from = *path.last().unwrap();
            path.push(to);
            let l = &links[&to];
            to = if l[0] == from { l[1] } else { l[0] };
            if to == *end {
                break;
            }
        }
        if links[&to].len() < 3 {
            continue;
        }
        let points: Path = path.iter().chain([&to]).map(|v| at[v].0).collect();
        // A twig gets narrower all the way and ends in a corner, about as far as the line is wide.
        if length(&points) < at[&to].1 * 1.6 + 0.02 {
            twigs.push((path, to));
        }
    }
    for (path, to) in twigs {
        let last = *path.last().unwrap();
        links.get_mut(&to).unwrap().retain(|v| *v != last);
        path.iter().for_each(|v| drop(links.remove(v)));
    }
}

fn chains(at: &Points, mut links: Links) -> Vec<Wide> {
    let mut out = vec![];
    let take = |links: &mut Links, a: usize, b: usize| {
        for (x, y) in [(a, b), (b, a)] {
            let l = links.get_mut(&x).unwrap();
            let i = l.iter().position(|v| *v == y).unwrap();
            l.swap_remove(i);
        }
    };
    let mut starts: Vec<(bool, usize)> = links.iter().map(|(v, l)| (l.len() != 1, *v)).collect();
    starts.sort();
    for (_, start) in starts {
        while let Some(first) = links[&start].first().copied() {
            take(&mut links, start, first);
            let mut path = vec![start, first];
            loop {
                let n = path.len();
                let (a, b) = (at[&path[n - 2]].0, at[&path[n - 1]].0);
                // At a crossing it goes on with the straightest one.
                let straight = |v: &usize| {
                    let (p, q) = (b - a, at[v].0 - b);
                    (p.x * q.x + p.y * q.y) / (p.x.hypot(p.y) * q.x.hypot(q.y) + 1e-12)
                };
                let here = &links[&path[n - 1]];
                let crossing = here.len() > 1;
                let next = here.iter().copied().max_by(|p, q| straight(p).total_cmp(&straight(q)));
                match next {
                    Some(v) if !crossing || straight(&v) > 0.3 => {
                        take(&mut links, path[n - 1], v);
                        path.push(v);
                    }
                    _ => break,
                }
            }
            out.push((path.iter().map(|v| at[v].0).collect(), path.iter().map(|v| at[v].1 * 2.).collect()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{LineString, Rect};

    #[test]
    fn a_thin_wall_is_one_line_from_end_to_end() {
        let wall = MultiPolygon(vec![Rect::new(Coord { x: 0., y: 0. }, Coord { x: 20., y: 0.6 }).to_polygon()]);
        let m = middle(&wall, 0.2, &wall);
        assert_eq!(m.len(), 1);
        assert!((length(&m[0].0) - 19.4).abs() < 0.05 && m[0].1.iter().all(|w| (w - 0.6).abs() < 1e-3), "{m:?}");
    }

    #[test]
    fn a_wedge_stops_where_it_is_too_thin() {
        let p = |x, y| Coord { x, y };
        let wedge = MultiPolygon(vec![Polygon::new(LineString(vec![p(0., 0.), p(20., 0.), p(0., 0.8)]), vec![])]);
        let m = middle(&wedge, 0.2, &wedge);
        assert_eq!(m.len(), 1);
        let end = m[0].0.iter().map(|p| p.x).fold(0., f64::max);
        assert!((14.5..15.2).contains(&end), "{m:?}");
    }
}
