//! The piece as triangles: reading it, laying it down and cutting it in layers.
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon, Simplify};
use rayon::prelude::*;
use std::collections::HashMap;

pub type V = [f64; 3];
pub type Tri = [V; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    a.map(|x| x / l)
}

/// A binary STL, in millimetres.
pub fn read_stl(bytes: &[u8]) -> Result<Vec<Tri>, String> {
    let count = bytes.get(80..84).ok_or("too short for an STL")?;
    let n = u32::from_le_bytes(count.try_into().unwrap()) as usize;
    if bytes.len() < 84 + 50 * n {
        return Err("not a binary STL".into());
    }
    let float = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as f64;
    let at = |i: usize, v: usize, k: usize| float(84 + 50 * i + 12 + 12 * v + 4 * k);
    Ok((0..n).map(|i| std::array::from_fn(|v| std::array::from_fn(|k| at(i, v, k)))).collect())
}

pub fn volume(t: &[Tri]) -> f64 {
    (t.iter().map(|q| dot(q[0], cross(q[1], q[2]))).sum::<f64>() / 6.).abs()
}

pub fn bounds(t: &[Tri]) -> (V, V) {
    let end = |k: usize, from: f64, f: fn(f64, f64) -> f64| t.iter().flatten().map(|p| p[k]).fold(from, f);
    (std::array::from_fn(|k| end(k, f64::MAX, f64::min)), std::array::from_fn(|k| end(k, f64::MIN, f64::max)))
}

/// The same piece with its corner at the origin.
fn settle(t: &mut [Tri]) {
    let (lo, _) = bounds(t);
    t.iter_mut().flatten().for_each(|p| *p = sub(*p, lo));
}

/// The piece lying on each of the faces that look best for it.
pub fn ways(t: &[Tri]) -> Vec<Vec<Tri>> {
    let mut faces: HashMap<[i32; 3], f64> = HashMap::new();
    for q in t {
        let n = cross(sub(q[1], q[0]), sub(q[2], q[0]));
        let area = dot(n, n).sqrt();
        if area > 1e-9 {
            *faces.entry(n.map(|x| (x / area * 100.).round() as i32)).or_default() += area / 2.;
        }
    }
    let mut faces: Vec<_> = faces.into_iter().collect();
    faces.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut tries: Vec<(f64, Vec<Tri>)> = faces
        .par_iter()
        .take(40)
        .map(|(n, _)| {
            let z = unit(n.map(|x| -x as f64));
            let x = unit(cross(if z[0].abs() < 0.9 { [1., 0., 0.] } else { [0., 1., 0.] }, z));
            let turn = [x, cross(z, x), z];
            let mut m: Vec<Tri> = t.iter().map(|q| q.map(|p| turn.map(|r| dot(r, p)))).collect();
            settle(&mut m);
            (burden(&m), m)
        })
        .collect();
    tries.sort_by(|a, b| a.0.total_cmp(&b.0));
    tries.into_iter().take(8).map(|t| t.1).collect()
}

/// At a glance, how bad it is to print it as it lies: what is in the air, a small foot, height.
fn burden(t: &[Tri]) -> f64 {
    let (mut foot, mut air, mut high) = (0., 0., 0f64);
    for q in t {
        let c = cross(sub(q[1], q[0]), sub(q[2], q[0]));
        let area = dot(c, c).sqrt();
        if area < 1e-9 {
            continue;
        }
        let top = q.iter().map(|p| p[2]).fold(0., f64::max);
        high = high.max(top);
        let down = -c[2] / area;
        if down > 0.99 && top < 0.05 {
            foot += area / 2.;
        } else if down > 0.72 {
            air += area / 2. * down * (2. + (q[0][2] + q[1][2] + q[2][2]) / 3.);
        }
    }
    air * 0.3 + high * 10. + 2e5 / (foot + 20.)
}

/// What there is of the piece at each of @heights.
pub fn cut(t: &[Tri], heights: &[f64]) -> Vec<MultiPolygon> {
    heights.par_iter().map(|z| cut_one(t, *z)).collect()
}

fn cut_one(t: &[Tri], z: f64) -> MultiPolygon {
    type Key = (i64, i64);
    let key = |p: Coord| -> Key { ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64) };
    let mut next: HashMap<Key, Vec<(Key, Coord)>> = HashMap::new();
    for q in t {
        let up = q.map(|p| p[2] >= z);
        if up[0] == up[1] && up[1] == up[2] {
            continue;
        }
        // Always from the same end, so that the two triangles of an edge agree.
        let at = |a: V, b: V| {
            let (a, b) = if (a[2], a[0], a[1]) < (b[2], b[0], b[1]) { (a, b) } else { (b, a) };
            let k = (z - a[2]) / (b[2] - a[2]);
            Coord { x: a[0] + k * (b[0] - a[0]), y: a[1] + k * (b[1] - a[1]) }
        };
        let (mut from, mut to) = (Coord::zero(), Coord::zero());
        for i in 0..3 {
            let j = (i + 1) % 3;
            match (up[i], up[j]) {
                (true, false) => from = at(q[i], q[j]),
                (false, true) => to = at(q[i], q[j]),
                _ => {}
            }
        }
        if key(from) != key(to) {
            next.entry(key(from)).or_default().push((key(to), to));
        }
    }
    let mut starts: Vec<Key> = next.keys().copied().collect();
    starts.sort();
    let mut all = MultiPolygon(vec![]);
    for start in starts {
        loop {
            let (mut at, mut ring) = (start, vec![]);
            while let Some((k, p)) = next.get_mut(&at).and_then(Vec::pop) {
                ring.push(p);
                at = k;
                if at == start {
                    break;
                }
            }
            if ring.is_empty() {
                break;
            }
            if at == start && ring.len() > 2 {
                all = all.xor(&Polygon::new(LineString(ring), vec![]));
            }
        }
    }
    all.simplify(0.005)
}
