//! What hits what, and how hard, so that it can be heard. The journal's
//! `touch` (news.rs) is for reading: it takes a thing that bounces for one that
//! touches, and says how fast it goes, not how fast it goes into the other.

use std::ffi::c_int;

use crate::World;

/// Slower than this (m/s), two things meet in silence: what rolls or rests.
const HEARD: f64 = 0.03;
/// The same two sound again after this long, or if they hit this much harder.
const AGAIN_NS: u64 = 30_000_000;
const HARDER: f64 = 1.5;
/// More at once than this is one noise.
const MOST: usize = 48;

struct Knock {
    at_ns: u64,
    geoms: [c_int; 2],
    speed: f64,
    at: [f64; 3],
}

#[derive(Default)]
pub(crate) struct Knocks {
    new: Vec<Knock>,
    /// The bodies of each knock not long ago, when, and how fast.
    last: Vec<([c_int; 2], u64, f64)>,
}

impl World {
    /// After a step: what has just hit what.
    pub(crate) fn hear_knocks(&mut self) {
        let now = self.at_ns();
        self.knocks.last.retain(|(_, at, _)| *at <= now && now - at < AGAIN_NS);
        for i in 0..unsafe { crate::kp_touches(self.data) } {
            let mut at = [0.0; 3];
            // SAFETY: one of its contacts, and room for a point.
            let speed = unsafe { crate::kp_knock(self.model, self.data, i, at.as_mut_ptr()) };
            if speed < HEARD {
                continue;
            }
            let (mut geoms, mut bodies) = ([0; 2], [0; 2]);
            unsafe { crate::kp_touch(self.model, self.data, i, geoms.as_mut_ptr(), bodies.as_mut_ptr()) };
            let k = &mut self.knocks;
            match k.last.iter_mut().find(|(b, ..)| *b == bodies) {
                Some((_, _, was)) if speed < *was * HARDER => continue,
                Some(l) => *l = (bodies, now, speed),
                None => k.last.push((bodies, now, speed)),
            }
            if k.new.len() < MOST {
                k.new.push(Knock { at_ns: now, geoms, speed, at });
            }
        }
    }

    /// The knocks since this was last asked, little-endian, seven f32 each: how
    /// long ago (ms), its two geoms, how fast they met (m/s), and where.
    pub fn knocks(&mut self) -> Vec<u8> {
        let now = self.at_ns();
        std::mem::take(&mut self.knocks.new)
            .into_iter()
            .flat_map(|k| {
                let [a, b] = k.geoms.map(f64::from);
                let [x, y, z] = k.at;
                [now.saturating_sub(k.at_ns) as f64 / 1e6, a, b, k.speed, x, y, z]
            })
            .flat_map(|v| (v as f32).to_le_bytes())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Wired;

    fn heard(w: &mut World) -> Vec<[f32; 7]> {
        let b = w.knocks();
        let all: Vec<f32> = b.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        all.chunks(7).map(|k| k.try_into().unwrap()).collect()
    }

    fn scene(name: &str, body: &str) -> World {
        let file = std::env::temp_dir().join(format!("kode-knock-{name}-{}.xml", std::process::id()));
        let xml = format!(
            r#"<mujoco><option timestep=".001"/><worldbody><geom type="plane" size="1 1 .01"/>{body}</worldbody></mujoco>"#
        );
        std::fs::write(&file, xml).unwrap();
        let w = World::open(&file, &Wired::default()).unwrap();
        std::fs::remove_file(file).unwrap();
        w
    }

    fn run(w: &mut World, ms: u64) {
        (0..=ms).step_by(5).for_each(|t| w.run_to(t * 1_000_000));
    }

    #[test]
    fn what_falls_is_heard_as_fast_as_it_came() {
        // 5 cm down: the square root of 2 g h is 0.99 m/s.
        let mut w =
            scene("falls", r#"<body pos="0 0 .06"><freejoint/><geom type="sphere" size=".01" mass=".01"/></body>"#);
        run(&mut w, 1000);
        let all = heard(&mut w);
        assert!((all[0][3] - 0.99).abs() < 0.03, "{all:?}");
        assert!((895.0..=900.0).contains(&all[0][0]), "it took 101 ms to fall: {all:?}");
        assert!(all[0][6].abs() < 0.002, "on the table: {all:?}");
        assert!(all.len() < 6, "it rests in silence: {all:?}");
        assert!(heard(&mut w).is_empty(), "each is said once");
    }

    #[test]
    fn what_rolls_or_rests_is_not() {
        let mut w = scene(
            "rests",
            r#"<body pos="0 0 .01"><freejoint/><geom size=".01 .01 .01" type="box" mass=".01"/></body>
            <body pos=".1 0 .01"><joint type="slide" axis="1 0 0"/><joint type="hinge" axis="0 1 0"/><geom type="cylinder" quat="1 1 0 0" size=".01 .005" mass=".01"/></body>"#,
        );
        run(&mut w, 500);
        assert!(heard(&mut w).is_empty());
    }
}
