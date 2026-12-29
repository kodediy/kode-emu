//! What a piece touches with. The physics takes a mesh as its convex hull,
//! which closes a tray, a fork or a hole: such a piece is cut here into
//! convex ones that together are as it is.

use std::collections::HashMap;

use parry3d_f64::math::Vector;
use parry3d_f64::transformation::vhacd::{VHACDParameters, VHACD};

/// How much emptier than its hull a piece may be, and still be taken as it.
const FULL: f64 = 0.95;
/// What two shapes made one may fill that neither did, of what the piece fills:
/// little, or the small notch that something must rest in closes.
const SPARE: f64 = 0.002;

type Mesh = (Vec<Vector>, Vec<[u32; 3]>);

/// The convex shapes that a binary STL is made of, each by its corners; none,
/// when its hull does for it.
pub fn shapes(stl: &[u8]) -> Vec<Vec<[f64; 3]>> {
    let Some(mesh) = read(stl) else { return vec![] };
    let whole = hull(&mesh.0);
    let all = volume(&whole);
    let own = volume(&mesh);
    if own >= FULL * all {
        return vec![];
    }
    // It leaves alone what is this much emptier than its hull, of the whole's.
    let concavity = SPARE * own / all;
    let how = VHACDParameters { resolution: 96, concavity, max_convex_hulls: 64, ..Default::default() };
    // Its hulls are the piece's own, cut, not the little cubes'.
    let cut = VHACD::decompose(&how, &mesh.0, &mesh.1, true).compute_exact_convex_hulls(&mesh.0, &mesh.1);
    let mut cut: Vec<(f64, Mesh)> = cut.into_iter().map(|m| (volume(&m), m)).filter(|m| m.0 > 1e-6 * all).collect();
    // It cuts more than it needs: what is as good in one goes in one, the best first.
    let one = |a: &(f64, Mesh), b: &(f64, Mesh)| {
        let one = hull(&[a.1 .0.as_slice(), b.1 .0.as_slice()].concat());
        volume(&one) - a.0 - b.0
    };
    let mut spare: Vec<Vec<f64>> = (0..cut.len()).map(|i| (0..i).map(|j| one(&cut[i], &cut[j])).collect()).collect();
    loop {
        let all = spare.iter().enumerate().flat_map(|(i, r)| r.iter().enumerate().map(move |(j, v)| (*v, i, j)));
        let Some((v, i, j)) = all.min_by(|a, b| a.0.total_cmp(&b.0)) else { break };
        if v >= SPARE * own {
            break;
        }
        let both = hull(&[cut[i].1 .0.as_slice(), cut[j].1 .0.as_slice()].concat());
        cut[j] = (volume(&both), both);
        cut.remove(i);
        spare.remove(i);
        spare.iter_mut().skip(i).for_each(|r| {
            r.remove(i);
        });
        for k in 0..cut.len() {
            if k != j {
                spare[k.max(j)][k.min(j)] = one(&cut[k], &cut[j]);
            }
        }
    }
    cut.iter().map(|m| m.1 .0.iter().map(|p| [p.x, p.y, p.z]).collect()).collect()
}

fn hull(points: &[Vector]) -> Mesh {
    parry3d_f64::transformation::convex_hull(points)
}

/// In the STL's own unit, cubed.
fn volume((points, faces): &Mesh) -> f64 {
    let six = |f: &[u32; 3]| {
        let [a, b, c] = f.map(|i| points[i as usize]);
        a.dot(b.cross(c))
    };
    (faces.iter().map(six).sum::<f64>() / 6.0).abs()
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
        let (points, faces) = hull(&shape.iter().map(|p| Vector::new(p[0], p[1], p[2])).collect::<Vec<_>>());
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
}
