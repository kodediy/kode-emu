//! What a piece touches with. The physics takes a mesh as its convex hull,
//! which closes a tray, a fork or a hole: such a piece is cut here into
//! convex ones that together are as it is, to a twentieth of a millimetre.
//!
//! A cell is a convex part of space, cut by planes. What the piece has in it is
//! closed by the hull of the piece's surface there and of the cell's own corners
//! that are inside the piece. From a point of the surface straight out, the way
//! still inside that hull is what the hull fills and the piece does not: the cell
//! where it is longest is cut there, until none is long.

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use parry3d_f64::math::Vector;

/// What may be filled that the piece leaves free, straight out of its surface: mm.
/// A pin in its hole has 0.1 to 0.3 mm around it.
const FILLED: f64 = 0.05;
/// More shapes than this are slow to touch with: the deepest hollows are cut first.
const MOST: usize = 3000;
/// Closer to a plane than this is on it: mm.
const ON: f64 = 1e-4;
/// A triangle no higher than this does not know which way it looks, and what is no
/// thicker than this is not worth a shape: mm.
const THIN: f64 = 0.01;
/// Points of a hull closer than this are one: mm.
const SAME: f64 = 1e-3;

type Mesh = (Vec<Vector>, Vec<[u32; 3]>);
/// What two hulls made one would fill more than they do, the least first, and which they are.
type Pairs = BinaryHeap<Reverse<(i64, usize, usize)>>;
/// A flat face, by its corners in order.
type Face = Vec<Vector>;

/// A plane: what is at `of` or less along `along` is behind it.
#[derive(Clone, Copy)]
struct Plane {
    along: Vector,
    of: f64,
}

impl Plane {
    fn far(&self, p: Vector) -> f64 {
        self.along.dot(p) - self.of
    }
}

/// @face cut by @plane: what is behind it, and what is before it.
fn cut(face: &Face, plane: &Plane) -> [Face; 2] {
    let far: Vec<f64> = face.iter().map(|p| plane.far(*p)).collect();
    // What is on the plane belongs to the side its middle is, or to both: a face that lies in it goes behind or before by its neighbours.
    let mut sides = [vec![], vec![]];
    for (i, (&p, &a)) in face.iter().zip(&far).enumerate() {
        let (q, b) = (face[(i + 1) % face.len()], far[(i + 1) % face.len()]);
        if a <= ON {
            sides[0].push(p);
        }
        if a >= -ON {
            sides[1].push(p);
        }
        if a.abs() > ON && b.abs() > ON && (a > 0.0) != (b > 0.0) {
            let on = p + (q - p) * (a / (a - b));
            sides.iter_mut().for_each(|s| s.push(on));
        }
    }
    sides
}

fn normal(face: &Face) -> Vector {
    let twice =
        (1..face.len().max(2) - 1).fold(Vector::ZERO, |s, i| s + (face[i] - face[0]).cross(face[i + 1] - face[0]));
    twice.normalize_or_zero()
}

/// A bit of the piece's surface, and the way out of it.
#[derive(Clone)]
struct Skin {
    face: Face,
    out: Vector,
    /// Of a triangle too thin to know which way it looks: what is beside it does.
    thin: bool,
}

struct Cell {
    /// The faces of the cell itself.
    walls: Vec<Face>,
    skin: Vec<Skin>,
    hull: Mesh,
    volume: f64,
    /// What it fills, at most, and the skin it is before.
    worst: (f64, usize),
}

impl Cell {
    fn of(walls: Vec<Face>, skin: Vec<Skin>, whole: &Whole) -> Option<Cell> {
        let mut points: Vec<Vector> = skin.iter().flat_map(|s| s.face.iter().copied()).collect();
        let mut corners: Vec<Vector> = vec![];
        for p in walls.iter().flatten() {
            if !corners.iter().any(|q| (*q - *p).length_squared() < ON * ON) {
                corners.push(*p);
            }
        }
        // Just inside the cell: one that is on the surface is of the cell the piece is in.
        let within = corners.iter().fold(Vector::ZERO, |s, p| s + *p) / corners.len().max(1) as f64;
        let inner = |p: Vector| p + (within - p).normalize_or_zero() * (2.0 * ON);
        points.extend(corners.into_iter().filter(|p| whole.has(inner(*p))));
        let hull = hull(&points)?;
        let volume = volume(&hull);
        let across = filled(&planes(&hull), &skin, whole);
        let over = bridged(&hull, &skin.iter().collect::<Vec<_>>(), whole, across.0.max(FILLED));
        let worst = over.unwrap_or(across);
        Some(Cell { walls, skin, hull, volume, worst })
    }

    /// Cut by @plane: a side with nothing in it is none, and so is what is thin as a
    /// hair. How much is in both, that one's too: not to be cut away hair by hair.
    fn cut(&self, plane: &Plane, whole: &Whole) -> (f64, [Option<Cell>; 2]) {
        let mut walls = [vec![], vec![]];
        let mut section: Vec<Vector> = vec![];
        for w in &self.walls {
            for (to, side) in walls.iter_mut().zip(cut(w, plane)) {
                if side.len() > 2 && side.iter().any(|p| plane.far(*p).abs() > ON) {
                    section.extend(side.iter().filter(|p| plane.far(**p).abs() <= ON));
                    to.push(side);
                }
            }
        }
        // The new wall, its corners in order around it.
        let middle = section.iter().fold(Vector::ZERO, |s, p| s + *p) / section.len().max(1) as f64;
        let x = plane.along.any_orthonormal_vector();
        let y = plane.along.cross(x);
        section.sort_by(|a, b| {
            let turn = |p: &Vector| (*p - middle).dot(y).atan2((*p - middle).dot(x));
            turn(a).total_cmp(&turn(b))
        });
        section.dedup_by(|a, b| (*a - *b).length_squared() < ON * ON);
        let mut skin = [vec![], vec![]];
        for s in &self.skin {
            let sides = cut(&s.face, plane);
            for (k, face) in sides.into_iter().enumerate() {
                let flat = face.iter().all(|p| plane.far(*p).abs() <= ON);
                // In the plane itself, it is of the side the piece is on.
                let mine = if flat { (s.out.dot(plane.along) > 0.0) == (k == 0) } else { true };
                if face.len() > 2 && mine {
                    skin[k].push(Skin { face, ..*s });
                }
            }
        }
        let [a, b] = walls;
        let [i, j] = skin;
        let mut both = 0.0;
        let two = [(a, i), (b, j)].map(|(mut walls, skin)| {
            walls.push(section.clone());
            let cell = Cell::of(walls, skin, whole)?;
            both += cell.volume;
            (2.0 * cell.volume > THIN * area(&cell.hull)).then_some(cell)
        });
        (both, two)
    }

    /// Through its middle, across where it is longest.
    fn half(&self) -> Plane {
        let (low, high) = ends(&self.hull);
        let long = high - low;
        let along = [Vector::X, Vector::Y, Vector::Z].into_iter().max_by(|a, b| a.dot(long).total_cmp(&b.dot(long)));
        let along = along.unwrap_or(Vector::X);
        Plane { along, of: along.dot((low + high) / 2.0) }
    }

    /// The planes it may be cut by, where it fills the most.
    fn cuts(&self) -> Vec<Plane> {
        let s = &self.skin[self.worst.1];
        let at = middle(&s.face);
        let mut all = vec![s.out];
        for (i, p) in s.face.iter().enumerate() {
            let across = s.out.cross(s.face[(i + 1) % s.face.len()] - *p).normalize_or_zero();
            if across != Vector::ZERO && !all.iter().any(|a| a.dot(across).abs() > 0.9999) {
                all.push(across);
            }
        }
        // A face of many corners has many sides, and they are much the same.
        all.truncate(5);
        all.into_iter().map(|along| Plane { along, of: along.dot(at) }).collect()
    }
}

fn middle(face: &Face) -> Vector {
    face.iter().fold(Vector::ZERO, |s, p| s + *p) / face.len() as f64
}

fn planes(hull: &Mesh) -> Vec<Plane> {
    let faces = hull.1.iter().map(|f| f.map(|i| hull.0[i as usize]));
    let mut all: Vec<Plane> = vec![];
    for [a, b, c] in faces {
        let along = (b - a).cross(c - a).normalize_or_zero();
        let of = along.dot(a);
        if along != Vector::ZERO && !all.iter().any(|p| p.along.dot(along) > 1.0 - 1e-12 && (p.of - of).abs() < 1e-6) {
            all.push(Plane { along, of });
        }
    }
    all
}

fn thin(face: &Face) -> bool {
    let long = (0..face.len()).map(|i| (face[(i + 1) % face.len()] - face[i]).length()).fold(0.0, f64::max);
    let twice = (1..face.len() - 1).fold(Vector::ZERO, |s, i| s + (face[i] - face[0]).cross(face[i + 1] - face[0]));
    twice.length() < THIN * long
}

/// The longest way straight out of @skin that is still inside @planes, and out of which.
fn filled(planes: &[Plane], skin: &[Skin], whole: &Whole) -> (f64, usize) {
    let mut worst = (0.0, 0);
    for (i, s) in skin.iter().enumerate().filter(|(_, s)| !s.thin) {
        let far = way(planes, middle(&s.face), s.out);
        if far > worst.0 && (far <= FILLED || free(whole, middle(&s.face), s.out)) {
            worst = (far, i);
        }
    }
    worst
}

/// The place of @hull farthest from the piece, if more than @least, and the skin it is
/// nearest to. A hull is widest open along its own edges and in its faces' middles.
/// It finds what `way` does not: many slices that cross a hole, each too thin to go far in.
fn bridged(hull: &Mesh, skin: &[&Skin], whole: &Whole, least: f64) -> Option<(f64, usize)> {
    let mut worst = None;
    for f in &hull.1 {
        let [a, b, c] = f.map(|i| hull.0[i as usize]);
        let edges = [(a, b, f[0] < f[1]), (b, c, f[1] < f[2]), (c, a, f[2] < f[0])];
        let along = edges.into_iter().filter(|e| e.2).flat_map(|(a, b, _)| [0.25, 0.5, 0.75].map(|t| a + (b - a) * t));
        for p in along.chain([(a + b + c) / 3.0]) {
            let enough = worst.map_or(least, |(far, _)| far);
            let mut near = (f64::INFINITY, 0);
            for (i, s) in skin.iter().enumerate() {
                let far = apart(&s.face, s.out, p);
                if far < near.0 {
                    near = (far, i);
                    if far <= enough {
                        break;
                    }
                }
            }
            if near.0 > enough && near.0.is_finite() && !whole.has(p) {
                worst = Some(near);
            }
        }
    }
    worst
}

/// From @p to the nearest of @face, that looks @out.
fn apart(face: &Face, out: Vector, p: Vector) -> f64 {
    let (mut inside, mut near) = (true, f64::INFINITY);
    for (i, a) in face.iter().enumerate() {
        let (side, to) = (face[(i + 1) % face.len()] - *a, p - *a);
        inside &= out.dot(side.cross(to)) >= 0.0;
        let t = (to.dot(side) / side.length_squared().max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        near = near.min((to - side * t).length_squared());
    }
    if inside {
        out.dot(p - face[0]).abs()
    } else {
        near.sqrt()
    }
}

/// Whether out of the skin @at there is nothing: two bodies made one can have it inside the other.
fn free(whole: &Whole, at: Vector, out: Vector) -> bool {
    !whole.has(at + out * (2.0 * ON))
}

/// From @at along @out to the end of what is behind all of @planes; 0 from outside.
fn way(planes: &[Plane], at: Vector, out: Vector) -> f64 {
    let mut far = f64::INFINITY;
    for p in planes {
        let (left, goes) = (-p.far(at), p.along.dot(out));
        if left < -2.0 * SAME {
            return 0.0;
        }
        if goes > 1e-9 {
            far = far.min(left.max(0.0) / goes);
        }
    }
    if far.is_finite() {
        far
    } else {
        0.0
    }
}

/// The convex shapes that a binary STL, in mm, touches with, each by its corners.
/// None, when the piece's own hull does for it.
pub fn shapes(stl: &[u8]) -> Vec<Vec<[f64; 3]>> {
    let Some(whole) = read(stl) else { return vec![] };
    let skin: Vec<Skin> = whole
        .1
        .iter()
        .map(|f| f.map(|i| whole.0[i as usize]).to_vec())
        .map(|face| Skin { out: normal(&face), thin: thin(&face), face })
        .filter(|s| s.out != Vector::ZERO)
        .collect();
    let (low, high) = ends(&whole);
    let whole = Whole::of(&whole);
    let Some(first) = Cell::of(block(low - Vector::ONE, high + Vector::ONE), skin.clone(), &whole) else {
        return vec![];
    };
    if first.worst.0 <= FILLED {
        return vec![];
    }
    let all = skin;
    let mut cells = vec![first];
    let mut done = vec![];
    while cells.len() + done.len() < MOST {
        let Some(i) = (0..cells.len()).max_by(|a, b| cells[*a].worst.0.total_cmp(&cells[*b].worst.0)) else { break };
        if cells[i].worst.0 <= FILLED {
            break;
        }
        let cell = cells.swap_remove(i);
        let best = [cell.cuts(), vec![cell.half()]].iter().find_map(|all| {
            all.iter()
                .map(|p| cell.cut(p, &whole))
                // With nothing on one side, it is only of use if it took away what was in the way.
                .filter(|(_, two)| {
                    two.iter().all(Option::is_some)
                        || two.iter().flatten().all(|c| c.worst.0 < 0.9 * cell.worst.0 || c.volume < 0.9 * cell.volume)
                })
                // The one that leaves the least filled; when it is all the same, along the surface.
                .reduce(|a, b| if b.0 < 0.99 * a.0 { b } else { a })
        });
        match best {
            Some((_, two)) => cells.extend(two.into_iter().flatten()),
            None => done.push(cell),
        }
    }
    cells.append(&mut done);
    let cut = joined(cells, &all, &whole);
    cut.iter().map(|m| m.0.iter().map(|p| [p.x, p.y, p.z]).collect()).collect()
}

/// The hulls of @cells, those that are as good in one made one: cuts go
/// further than they need.
fn joined(cells: Vec<Cell>, skin: &[Skin], whole: &Whole) -> Vec<Mesh> {
    let limit = FILLED;
    let skin: Vec<_> = skin
        .iter()
        .filter(|s| !s.thin)
        .map(|s| {
            let (low, high) = around(&s.face);
            (s, low, high, OnceCell::new())
        })
        .collect();
    let mut all: Vec<Option<(Mesh, f64)>> = cells.into_iter().map(|c| Some((c.hull, c.volume))).collect();
    let one = |a: &(Mesh, f64), b: &(Mesh, f64)| -> Option<(f64, Mesh, f64)> {
        let both = hull(&[a.0 .0.as_slice(), b.0 .0.as_slice()].concat())?;
        let volume = volume(&both);
        Some((volume - a.1 - b.1, both, volume))
    };
    let near = |a: &Mesh, b: &Mesh| {
        let ((al, ah), (bl, bh)) = (ends(a), ends(b));
        let apart = (al - bh).max(bl - ah);
        apart.x.max(apart.y).max(apart.z) < FILLED
    };
    let mut pairs = Pairs::new();
    let look = |all: &[Option<(Mesh, f64)>], i: usize, upto: usize, pairs: &mut Pairs| {
        let Some(a) = &all[i] else { return };
        for (j, b) in all.iter().enumerate().take(upto) {
            if let Some(b) = b.as_ref().filter(|b| j != i && near(&a.0, &b.0)) {
                if let Some((spare, ..)) = one(a, b) {
                    pairs.push(Reverse(((spare * 1e12) as i64, i, j)));
                }
            }
        }
    };
    for i in 0..all.len() {
        look(&all, i, i, &mut pairs);
    }
    while let Some(Reverse((_, i, j))) = pairs.pop() {
        let (Some(a), Some(b)) = (&all[i], &all[j]) else { continue };
        let Some((_, both, volume)) = one(a, b) else { continue };
        let behind = planes(&both);
        let (low, high) = ends(&both);
        let mut near = skin.iter().filter(|(_, l, h, _)| l.cmple(high).all() && h.cmpge(low).all());
        let closed = near.any(|(s, _, _, is)| {
            // What of it is in there, which may be a corner alone.
            let mut face = s.face.clone();
            for p in &behind {
                [face, _] = cut(&face, p);
                if face.len() < 3 {
                    return false;
                }
            }
            way(&behind, middle(&face), s.out) > limit && *is.get_or_init(|| free(whole, middle(&s.face), s.out))
        });
        let by = Vector::splat(limit);
        let beside = || {
            let near = skin.iter().filter(|(_, l, h, _)| l.cmple(high + by).all() && h.cmpge(low - by).all());
            near.map(|(s, ..)| *s).collect::<Vec<_>>()
        };
        if closed || bridged(&both, &beside(), whole, limit).is_some() {
            continue;
        }
        all[i] = None;
        all[j] = None;
        all.push(Some((both, volume)));
        let last = all.len() - 1;
        look(&all, last, last, &mut pairs);
    }
    all.into_iter().flatten().map(|m| m.0).collect()
}

fn ends(m: &Mesh) -> (Vector, Vector) {
    around(&m.0)
}

fn around(points: &[Vector]) -> (Vector, Vector) {
    points.iter().fold((points[0], points[0]), |(l, h), p| (l.min(*p), h.max(*p)))
}

/// A box, by its six faces.
fn block(low: Vector, high: Vector) -> Vec<Face> {
    let at = |k: usize| {
        let of = |bit: usize, l: f64, h: f64| if k >> bit & 1 == 1 { h } else { l };
        Vector::new(of(0, low.x, high.x), of(1, low.y, high.y), of(2, low.z, high.z))
    };
    const SIDES: [[usize; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    SIDES.iter().map(|s| s.map(at).to_vec()).collect()
}

/// The whole piece, to ask it what is in it: its triangles by where they are seen
/// from one side, that no edge of a piece is likely to be along.
struct Whole {
    seen: [Vector; 3],
    low: Vector,
    step: f64,
    wide: usize,
    boxes: Vec<Vec<[Vector; 3]>>,
}

impl Whole {
    fn of((points, faces): &Mesh) -> Whole {
        let z = Vector::new(0.363_74, 0.571_33, 0.735_71).normalize();
        let x = z.any_orthonormal_vector();
        let seen = [x, z.cross(x), z];
        let all: Vec<Vector> = points.iter().map(|p| turned(&seen, *p)).collect();
        let (low, high) = around(&all);
        let wide = ((faces.len() as f64).sqrt() as usize).clamp(1, 256);
        let step = ((high - low).x.max((high - low).y) / wide as f64).max(ON);
        let mut whole = Whole { seen, low, step, wide, boxes: vec![vec![]; wide * wide] };
        for f in faces {
            let f = f.map(|i| all[i as usize]);
            let (l, h) = around(&f);
            for j in whole.at(l.y - low.y)..=whole.at(h.y - low.y) {
                for i in whole.at(l.x - low.x)..=whole.at(h.x - low.x) {
                    whole.boxes[j * wide + i].push(f);
                }
            }
        }
        whole
    }

    fn at(&self, far: f64) -> usize {
        ((far / self.step).max(0.0) as usize).min(self.wide - 1)
    }

    /// Whether @p is inside: more of the surface is left than entered on the way from it.
    fn has(&self, p: Vector) -> bool {
        let p = turned(&self.seen, p);
        let from = p - self.low;
        let mut deep = 0;
        for [a, b, c] in &self.boxes[self.at(from.y) * self.wide + self.at(from.x)] {
            let side = |a: &Vector, b: &Vector| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let (u, v, w) = (side(b, c), side(c, a), side(a, b));
            let up = u >= 0.0 && v >= 0.0 && w >= 0.0;
            if (up || (u < 0.0 && v < 0.0 && w < 0.0)) && (a.z * u + b.z * v + c.z * w) / (u + v + w) > p.z {
                deep += if up { 1 } else { -1 };
            }
        }
        deep > 0
    }
}

fn turned(seen: &[Vector; 3], p: Vector) -> Vector {
    Vector::new(seen[0].dot(p), seen[1].dot(p), seen[2].dot(p))
}

/// The convex hull; none, of what is flat. In whole steps of `SAME`, so that which
/// side of a face a point is on is exact: what touches with a hole's many thin
/// strips is no place for rounding.
fn hull(points: &[Vector]) -> Option<Mesh> {
    type Step = [i64; 3];
    let less = |a: Step, b: Step| -> Step { std::array::from_fn(|k| a[k] - b[k]) };
    let cross = |a: Step, b: Step| -> Step {
        std::array::from_fn(|k| a[(k + 1) % 3] * b[(k + 2) % 3] - a[(k + 2) % 3] * b[(k + 1) % 3])
    };
    let dot = |a: Step, b: Step| (0..3).map(|k| i128::from(a[k]) * i128::from(b[k])).sum::<i128>();

    let mut seen = HashSet::new();
    let round = |v: f64| (v / SAME).round() as i64;
    let all: Vec<Step> =
        points.iter().map(|p| [round(p.x), round(p.y), round(p.z)]).filter(|p| seen.insert(*p)).collect();
    // Four that are not in one plane, as far apart as is easy to say.
    let a = *all.iter().min()?;
    let b = *all.iter().max_by_key(|p| dot(less(**p, a), less(**p, a)))?;
    let off = |p: Step| cross(less(b, a), less(p, a));
    let c = *all.iter().max_by_key(|p| dot(off(**p), off(**p)))?;
    let up = off(c);
    let d = *all.iter().max_by_key(|p| dot(up, less(**p, a)).abs())?;
    let high = dot(up, less(d, a));
    if high == 0 {
        return None;
    }
    let (b, c) = if high > 0 { (c, b) } else { (b, c) };

    /// Its corners, seen from outside in the way a clock does not go, and its plane.
    struct Side([Step; 3], Step, i128);
    let side = |a: Step, b: Step, c: Step| {
        let out = cross(less(b, a), less(c, a));
        Side([a, b, c], out, dot(out, a))
    };
    let mut sides = vec![side(a, b, c), side(a, d, b), side(b, d, c), side(c, d, a)];
    let mut edges = HashSet::new();
    for p in all {
        if !sides.iter().any(|s| dot(s.1, p) > s.2) {
            continue;
        }
        // It takes the place of all the sides it sees, those in whose plane it is among them.
        edges.clear();
        sides.retain(|s| {
            let stays = dot(s.1, p) < s.2;
            if !stays {
                edges.extend((0..3).map(|k| (s.0[k], s.0[(k + 1) % 3])));
            }
            stays
        });
        sides.extend(edges.iter().filter(|(a, b)| !edges.contains(&(*b, *a))).map(|(a, b)| side(*a, *b, p)));
    }
    let (mut points, mut faces, mut at) = (vec![], vec![], HashMap::new());
    for s in sides {
        faces.push(s.0.map(|p| {
            *at.entry(p).or_insert_with(|| {
                points.push(Vector::new(p[0] as f64, p[1] as f64, p[2] as f64) * SAME);
                points.len() as u32 - 1
            })
        }));
    }
    Some((points, faces))
}

/// In the STL's own unit, cubed.
fn volume((points, faces): &Mesh) -> f64 {
    let six = |f: &[u32; 3]| {
        let [a, b, c] = f.map(|i| points[i as usize]);
        a.dot(b.cross(c))
    };
    (faces.iter().map(six).sum::<f64>() / 6.0).abs()
}

fn area((points, faces): &Mesh) -> f64 {
    let twice = |f: &[u32; 3]| {
        let [a, b, c] = f.map(|i| points[i as usize]);
        (b - a).cross(c - a).length()
    };
    faces.iter().map(twice).sum::<f64>() / 2.0
}

fn read(stl: &[u8]) -> Option<Mesh> {
    let n = u32::from_le_bytes(stl.get(80..84)?.try_into().ok()?) as usize;
    let body = stl.get(84..84 + n * 50)?;
    let (mut points, mut faces, mut at) = (vec![], vec![], HashMap::new());
    for t in body.as_chunks::<50>().0 {
        let mut face = [0; 3];
        for (k, corner) in face.iter_mut().enumerate() {
            let v: [[u8; 4]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| t[12 + 12 * k + 4 * i + j]));
            *corner = *at.entry(v).or_insert_with(|| {
                let [x, y, z] = v.map(|b| f64::from(f32::from_le_bytes(b)));
                points.push(Vector::new(x, y, z));
                points.len() as u32 - 1
            });
        }
        faces.push(face);
    }
    (faces.len() > 3).then_some((points, faces))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write((points, faces): &Mesh) -> Vec<u8> {
        let mut b = vec![0; 80];
        b.extend((faces.len() as u32).to_le_bytes());
        for f in faces {
            b.extend([0; 12]);
            for i in f {
                let p = points[*i as usize];
                for v in [p.x, p.y, p.z] {
                    b.extend((v as f32).to_le_bytes());
                }
            }
            b.extend([0; 2]);
        }
        b
    }

    /// Boxes one beside another, each by two corners.
    fn boxes(all: &[[[f64; 3]; 2]]) -> Vec<u8> {
        let (mut points, mut faces) = (vec![], vec![]);
        for [a, b] in all {
            let n = points.len() as u32;
            for k in 0..8 {
                let at = |i: usize| if k >> i & 1 == 1 { b[i] } else { a[i] };
                points.push(Vector::new(at(0), at(1), at(2)));
            }
            const SIDES: [[u32; 4]; 6] =
                [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
            for [p, q, r, s] in SIDES {
                faces.extend([[p, q, r], [p, r, s]].map(|f| f.map(|i| i + n)));
            }
        }
        write(&(points, faces))
    }

    fn inside(shape: &[[f64; 3]], p: [f64; 3]) -> bool {
        let (points, faces) = hull(&shape.iter().map(|p| Vector::new(p[0], p[1], p[2])).collect::<Vec<_>>()).unwrap();
        let p = Vector::new(p[0], p[1], p[2]);
        let middle = points.iter().fold(Vector::ZERO, |s, v| s + *v) / points.len() as f64;
        faces.iter().all(|f| {
            let [a, b, c] = f.map(|i| points[i as usize]);
            let n = (b - a).cross(c - a);
            let n = if n.dot(middle - a) > 0.0 { -n } else { n };
            n.dot(p - a) <= 1e-9
        })
    }

    #[test]
    fn a_tray_stays_open_and_a_block_stays_whole() {
        assert!(shapes(&boxes(&[[[0., 0., 0.], [30., 20., 10.]]])).is_empty());
        let tray = boxes(&[
            [[0., 0., 0.], [40., 30., 3.]],
            [[0., 0., 3.], [3., 30., 15.]],
            [[37., 0., 3.], [40., 30., 15.]],
            [[3., 0., 3.], [37., 3., 15.]],
            [[3., 27., 3.], [37., 30., 15.]],
        ]);
        let cut = shapes(&tray);
        assert!((5..=16).contains(&cut.len()), "{}", cut.len());
        let touches = |p| cut.iter().any(|s| inside(s, p));
        for free in [[20., 15., 4.5], [5., 5., 5.], [35., 25., 12.]] {
            assert!(!touches(free), "{free:?}");
        }
        for full in [[20., 15., 1.5], [1.5, 15., 10.], [20., 28.5, 10.]] {
            assert!(touches(full), "{full:?}");
        }
    }

    #[test]
    fn a_small_notch_stays_open() {
        // A long tine, 5 wide, with a notch of 4 by 4 near its end.
        let tine = boxes(&[
            [[0., 0., 0.], [60., 5., 8.]],
            [[0., 0., 8.], [45., 5., 12.]],
            [[49., 0., 8.], [60., 5., 12.]],
            [[0., 0., 0.], [5., 50., 8.]],
        ]);
        let cut = shapes(&tine);
        assert!(cut.len() <= 12, "{}", cut.len());
        for x in [46., 47., 48.] {
            assert!(!cut.iter().any(|s| inside(s, [x, 2.5, 9.])), "{x}");
        }
    }

    /// A plate of 20 by 20 by 3 with a round hole of @r in the middle.
    fn holed(r: f64) -> Vec<u8> {
        let n = 48;
        let around = |k: usize, z: f64| {
            let (sin, cos) = (std::f64::consts::TAU * k as f64 / f64::from(n)).sin_cos();
            (
                Vector::new(r * cos, r * sin, z),
                Vector::new(cos, sin, 0.) * (10. / sin.abs().max(cos.abs())) + Vector::new(0., 0., z),
            )
        };
        let (mut points, mut faces) = (vec![], vec![]);
        for k in 0..n as usize {
            let n = points.len() as u32;
            for (at, z) in [(k, 0.), (k + 1, 0.), (k, 3.), (k + 1, 3.)] {
                let (near, far) = around(at, z);
                points.extend([near, far]);
            }
            // near: 0 2 4 6; far: 1 3 5 7
            for [a, b, c, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [1, 3, 7, 5], [0, 4, 6, 2]] {
                faces.extend([[a, b, c], [a, c, d]].map(|f: [u32; 3]| f.map(|i| i + n)));
            }
        }
        write(&(points, faces))
    }

    #[test]
    fn a_hole_across_a_post_stays_open_from_end_to_end() {
        // As a CAD writes it: long thin strips along the hole, not the same at both ends.
        let (n, m, r) = (31u32, 37u32, 2.8);
        let on = |k: u32, n: u32, x: f64| {
            let (sin, cos) = (std::f64::consts::TAU * f64::from(k % n) / f64::from(n) + 0.013).sin_cos();
            Vector::new(x, r * cos, 22. + r * sin)
        };
        let (mut points, mut faces) = (vec![], vec![]);
        let mut put = |[a, b, c]: [Vector; 3]| {
            let k = points.len() as u32;
            points.extend([a, b, c]);
            faces.push([k, k + 1, k + 2]);
        };
        // The hole, looking at its middle.
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            let (a, b) = (on(i, n, -2.), on(j, m, 2.));
            if j == m || (i < n && (i + 1) * m <= (j + 1) * n) {
                put([a, b, on(i + 1, n, -2.)]);
                i += 1;
            } else {
                put([a, b, on(j + 1, m, 2.)]);
                j += 1;
            }
        }
        // Its two ends, each a fan from the post's corners, and the post around it.
        for (n, x) in [(n, -2.), (m, 2.)] {
            let corner = |k: u32| {
                let (y, z) = [(10., 10.), (-10., 10.), (-10., -10.), (10., -10.)][(k % 4) as usize];
                Vector::new(x, y, 22. + z)
            };
            let near = |k: u32| {
                let p = on(k, n, x);
                u32::from(p.y < 0.) ^ (3 * u32::from(p.z < 22.))
            };
            let mut way = |t: [Vector; 3]| if x > 0. { put(t) } else { put([t[0], t[2], t[1]]) };
            for k in 0..n {
                let (c, d) = (near(k), near(k + 1));
                way([on(k, n, x), corner(c), on(k + 1, n, x)]);
                if c != d {
                    way([on(k + 1, n, x), corner(c), corner(d)]);
                }
            }
        }
        for [a, b, c, d] in [[0, 2, 6, 4], [1, 5, 7, 3], [0, 4, 5, 1], [2, 3, 7, 6]] {
            let at = |k: u32| {
                let of = |bit: u32, l, h| if k >> bit & 1 == 1 { h } else { l };
                Vector::new(of(2, -2., 2.), of(1, -10., 10.), of(0, 12., 32.))
            };
            put([at(a), at(b), at(c)]);
            put([at(a), at(c), at(d)]);
        }
        let touch = shapes(&write(&(points, faces)));
        assert!((8..=200).contains(&touch.len()), "{}", touch.len());
        for k in 0..90 {
            let (sin, cos) = (std::f64::consts::TAU * (f64::from(k) + 0.3) / 90.).sin_cos();
            for x in [-1.9, 0., 1.9] {
                for (r, full) in [(0., false), (1.5, false), (2.6, false), (3., true), (8., true)] {
                    let is = touch.iter().any(|s| inside(s, [x, r * cos, 22. + r * sin]));
                    assert_eq!(is, full, "{r} at {k}, {x}");
                }
            }
        }
    }

    #[test]
    fn a_small_hole_stays_as_wide_as_it_is() {
        let touch = shapes(&holed(2.8));
        assert!(touch.len() <= 32, "{}", touch.len());
        for k in 0..90 {
            let (sin, cos) = (std::f64::consts::TAU * (f64::from(k) + 0.3) / 90.).sin_cos();
            for (r, full) in [(2.7, false), (1., false), (2.85, true), (6., true), (9.9, true)] {
                let is = touch.iter().any(|s| inside(s, [r * cos, r * sin, 1.5]));
                assert_eq!(is, full, "{r} at {k}");
            }
        }
    }
}
