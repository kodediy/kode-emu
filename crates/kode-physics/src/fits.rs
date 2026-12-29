//! Whether what the pieces touch with fits as the pieces do: a shape simpler
//! than its piece can close a hole that something goes in, and nothing would say it.

use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, CStr};

use super::{kp_touch, kp_touches, Data, Geom, Model, World, BODY, GEOM};

extern "C" {
    fn kp_try(m: *const Model, d: *mut Data, j: c_int, k: c_int, n: c_int, at: *mut f64) -> c_int;
    fn kp_joints(m: *const Model) -> c_int;
    fn kp_joint_name(m: *const Model, j: c_int) -> *const c_char;
    fn kp_slides(m: *const Model, j: c_int) -> c_int;
    fn kp_deep(d: *const Data, i: c_int, at: *mut f64, along: *mut f64) -> f64;
    fn kp_now(d: *const Data, i: c_int, pos: *mut f64, mat: *mut f64);
}

/// Deeper than this is said: m. Less is lost in how round a hole of flat sides is.
const DEEP: f64 = 0.00015;
const BESIDE: f64 = 0.00005;
/// How far apart to look for the pieces along what is in each other: less than any wall is thick.
const STEP: f64 = 0.0002;
/// How many places each joint is tried at.
const PLACES: c_int = 24;

/// Two bodies whose shapes are in each other where the pieces themselves are not.
#[derive(Clone, Debug, PartialEq)]
pub struct Sunk {
    pub bodies: [String; 2],
    /// How deep, and where on the table: m.
    pub deep: f64,
    pub at: [f64; 3],
    /// The joint that takes them there; none, they are so from the start.
    pub joint: Option<Turned>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    pub joint: String,
    pub slides: bool,
    /// How far it is then: rad, or m if it slides.
    pub at: f64,
}

impl World {
    /// The deepest of each two bodies, as everything starts and all along each
    /// joint. It moves things: for a world that is not going to run.
    pub fn sunk(&mut self) -> Vec<Sunk> {
        // The pieces' own meshes: those of a file, and not made to touch with.
        let mut solid: BTreeMap<c_int, Vec<(c_int, c_int)>> = BTreeMap::new();
        for i in 0..self.count(GEOM) {
            let mut g = Geom::default();
            unsafe { super::kp_geom(self.model, i, &mut g) };
            let own = |m: c_int| self.raw_mesh(m).file.is_some_and(|f| !f.trim_end_matches(".stl").ends_with("-touch"));
            if g.mesh >= 0 && own(g.mesh) {
                solid.entry(g.body).or_default().push((i, g.mesh));
            }
        }
        let mut found: BTreeMap<[c_int; 2], Sunk> = BTreeMap::new();
        for j in -1..unsafe { kp_joints(self.model) } {
            for k in 0..=if j < 0 { 0 } else { PLACES } {
                let mut angle = 0.0;
                // SAFETY: a joint of this model, or none.
                if unsafe { kp_try(self.model, self.data, j, k, PLACES, &mut angle) } == 0 {
                    break;
                }
                for c in 0..unsafe { kp_touches(self.data) } {
                    let (mut at, mut along, mut geoms, mut bodies) = ([0.0; 3], [0.0; 3], [0; 2], [0; 2]);
                    // SAFETY: a contact of now, and room for what they write.
                    let deep = unsafe {
                        kp_touch(self.model, self.data, c, geoms.as_mut_ptr(), bodies.as_mut_ptr());
                        kp_deep(self.data, c, at.as_mut_ptr(), along.as_mut_ptr())
                    };
                    bodies.sort_unstable();
                    if deep < DEEP || found.get(&bodies).is_some_and(|f| f.joint.is_none() || f.deep >= deep) {
                        continue;
                    }
                    let [Some(a), Some(b)] = bodies.map(|b| solid.get(&b)) else { continue };
                    // All the way that one is in the other, as two thin walls that went past each other
                    // are not in its middle; and beside it: where two faces are level, there is on both.
                    let steps = (deep / STEP).ceil();
                    let mut near = (0..=steps as i32).flat_map(|n| {
                        let far = (f64::from(n) / steps - 0.5) * deep;
                        (0..8).map(move |k| -> [f64; 3] {
                            std::array::from_fn(|i| {
                                at[i] + along[i] * far + if k >> i & 1 == 1 { BESIDE } else { -BESIDE }
                            })
                        })
                    });
                    if near.any(|p| self.has(a, p) && self.has(b, p)) {
                        continue;
                    }
                    let joint = (j >= 0).then(|| {
                        let n = unsafe { kp_joint_name(self.model, j) };
                        let n = if n.is_null() { "".into() } else { unsafe { CStr::from_ptr(n) }.to_string_lossy() };
                        Turned { joint: n.into_owned(), slides: unsafe { kp_slides(self.model, j) } != 0, at: angle }
                    });
                    let names = bodies.map(|b| self.name(BODY, b).unwrap_or_default());
                    found.insert(bodies, Sunk { bodies: names, deep, at, joint });
                }
            }
        }
        found.into_values().collect()
    }

    /// Whether @p, on the table, is inside one of @meshes, each of a geom.
    fn has(&self, meshes: &[(c_int, c_int)], p: [f64; 3]) -> bool {
        meshes.iter().any(|(geom, mesh)| {
            let (mut pos, mut mat) = ([0.0; 3], [0.0; 9]);
            unsafe { kp_now(self.data, *geom, pos.as_mut_ptr(), mat.as_mut_ptr()) };
            let from: [f64; 3] = std::array::from_fn(|i| p[i] - pos[i]);
            let p: [f64; 3] = std::array::from_fn(|i| (0..3).map(|r| mat[3 * r + i] * from[r]).sum());
            let m = self.raw_mesh(*mesh);
            let corner =
                |i: c_int| -> [f64; 3] { std::array::from_fn(|k| f64::from(m.vert[3 * i as usize + k]) - p[k]) };
            // What it covers of all that is seen from there.
            let seen = m.face.as_chunks::<3>().0.iter().map(|f| {
                let [a, b, c] = f.map(corner);
                let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let cross = [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]];
                let [x, y, z] = [a, b, c].map(|v| dot(v, v).sqrt());
                2.0 * dot(a, cross).atan2(x * y * z + dot(a, b) * z + dot(b, c) * x + dot(c, a) * y)
            });
            seen.sum::<f64>().abs() > 2.0 * std::f64::consts::PI
        })
    }
}
