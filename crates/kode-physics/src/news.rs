//! What happens on the table, as it happens, for whoever cannot stand there
//! and look: things that touch and let go, that start and stop, that tip over,
//! and how near they came; and where everything is, ten times a second.

use std::ffi::c_int;

use serde_json::{json, Map, Value};

use crate::{round, turn, World, BODY, GEOM};

/// How often it says where everything is, and works out how far things are.
const SAYS_NS: u64 = 100_000_000;
const NEAR_NS: u64 = 25_000_000;
/// Further than this, how far two things are is not worked out.
pub(crate) const FAR: f64 = 0.3;
/// Things that bounce are touching yet, until this long after.
const APART_NS: u64 = 200_000_000;
/// It moves from here (m/s, rad/s) on; and it stopped if it was under a third of it this long.
const GOES: (f64, f64) = (0.015, 0.15);
const STOPPED_NS: u64 = 300_000_000;
/// It tipped over, in degrees from how it stood; and it is up again.
const TIPPED: (f64, f64) = (20.0, 10.0);
/// They came near, and are going away again: in metres.
const CAME: f64 = 0.15;
const LEAVES: f64 = 0.02;
/// With more things than this, how far each is from each other is not worked out.
const MANY: usize = 12;
/// What nobody comes for is not kept for ever.
const KEPT: usize = 2000;

struct Touch {
    /// What stands on the table, by its root; and of the table, the shape.
    a: (c_int, c_int),
    b: (c_int, c_int),
    since: u64,
    last: u64,
}

struct Thing {
    root: c_int,
    loose: bool,
    moves: bool,
    /// Since when it is as slow as something that stopped.
    slow: Option<u64>,
    tipped: bool,
}

struct Near {
    a: c_int,
    b: c_int,
    now: f64,
    /// Since [`World::watch`], and when.
    least: (f64, u64),
    /// While they come near, the least; as they go away, the most; and when.
    turned: (f64, u64),
    leaving: bool,
}

#[derive(Default)]
pub(crate) struct Heed {
    things: Vec<Thing>,
    touches: Vec<Touch>,
    near: Vec<Near>,
    said_ns: Option<u64>,
    near_ns: Option<u64>,
    /// The figures last said, by their name.
    said: Map<String, Value>,
    news: Vec<Value>,
}

impl Heed {
    pub(crate) fn of(w: &World) -> Heed {
        // SAFETY: bodies of this model.
        let roots = (1..w.count(BODY)).filter(|i| unsafe { crate::kp_root(w.model, *i) == *i });
        let things: Vec<Thing> = roots
            .filter(|i| unsafe { crate::kp_moves(w.model, *i) } != 0)
            .map(|root| Thing { root, loose: w.loose(root), moves: false, slow: None, tipped: false })
            .collect();
        let mut near = vec![];
        if things.len() <= MANY {
            for (n, a) in things.iter().enumerate() {
                near.extend(things[n + 1..].iter().map(|b| Near {
                    a: a.root,
                    b: b.root,
                    now: FAR,
                    least: (FAR, 0),
                    turned: (FAR, 0),
                    leaving: false,
                }));
            }
        }
        Heed { things, near, ..Heed::default() }
    }

    /// The clock says @now and not what follows the last step: the Kode Dot has
    /// started again, or was waited for. What waits for a time is not held up.
    pub(crate) fn clock_from(&mut self, now: u64) {
        (self.said_ns, self.near_ns) = (None, None);
        self.things.iter_mut().for_each(|t| t.slow = None);
        self.touches.iter_mut().for_each(|t| (t.since, t.last) = (now, now));
    }

    fn tell(&mut self, ms: u64, is: &str, mut what: Value) {
        what["is"] = json!(is);
        what["ms"] = json!(ms);
        if self.news.len() < KEPT {
            self.news.push(what);
        }
    }
}

impl World {
    fn loose(&self, i: c_int) -> bool {
        let (mut parent, mut mass, mut loose) = (0, 0.0, 0);
        unsafe { crate::kp_body(self.model, i, &mut parent, &mut mass, &mut loose) };
        loose != 0
    }

    /// How near things came is counted from now on.
    pub(crate) fn heed_from_here(&mut self) {
        let now = self.at_ns();
        for n in &mut self.heed.near {
            // SAFETY: two bodies of this model.
            n.now = unsafe { crate::kp_apart(self.model, self.data, n.a, n.b, FAR) };
            n.least = (n.now, now);
        }
    }

    /// A hand takes the body @takes, or lets go of what it had.
    pub(crate) fn heed_hand(&mut self, takes: Option<c_int>) {
        let had = self.grab.as_ref().map(|g| g.body as c_int);
        if had == takes {
            return;
        }
        let ms = self.at_ns() / 1_000_000;
        for (body, does) in [(had, "lets_go"), (takes, "takes")] {
            if let Some(b) = body {
                let what = json!({"does": does, "body": self.body_name(b)});
                self.heed.tell(ms, "hand", what);
            }
        }
    }

    pub(crate) fn heed_put(&mut self, name: &str, at: [f64; 3]) {
        let ms = self.at_ns() / 1_000_000;
        self.heed.tell(ms, "put", json!({"body": name, "at_mm": at.map(|v| round(v * 1000.0))}));
        // How near it came to things before, on another way, is over.
        for n in &mut self.heed.near {
            (n.turned, n.leaving) = ((FAR, 0), false);
        }
    }

    /// Who touches whom after a step: only here is a short knock not missed.
    pub(crate) fn heed_touches(&mut self) {
        let now = self.at_ns();
        for i in 0..unsafe { crate::kp_touches(self.data) } {
            let (mut geom, mut body) = ([0; 2], [0; 2]);
            // SAFETY: one of its contacts, and room for two of each.
            unsafe { crate::kp_touch(self.model, self.data, i, geom.as_mut_ptr(), body.as_mut_ptr()) };
            let root = body.map(|b| unsafe { crate::kp_root(self.model, b) });
            if root[0] == root[1] {
                continue;
            }
            let side = |k: usize| if root[k] == 0 { (0, geom[k]) } else { (root[k], -1) };
            // The table comes second.
            let (a, b) = if root[0] == 0 || (root[1] != 0 && root[1] < root[0]) { (1, 0) } else { (0, 1) };
            let (sa, sb) = (side(a), side(b));
            if let Some(t) = self.heed.touches.iter_mut().find(|t| t.a == sa && t.b == sb) {
                t.last = now;
                continue;
            }
            self.heed.touches.push(Touch { a: sa, b: sb, since: now, last: now });
            let speed = [root[a], root[b]].map(|r| self.going(r).0).into_iter().fold(0.0, f64::max);
            let mut what =
                json!({"a": self.side_name(sa), "b": self.side_name(sb), "speed_mm_s": round(speed * 1000.0)});
            let by = [a, b].map(|k| if body[k] == 0 { self.side_name(sb) } else { self.body_name(body[k]) });
            if by[0] != what["a"] || by[1] != what["b"] {
                what["by"] = json!(by);
            }
            self.heed.tell(now / 1_000_000, "touch", what);
        }
    }

    fn side_name(&self, (root, geom): (c_int, c_int)) -> String {
        if root != 0 {
            return self.body_name(root);
        }
        self.name(GEOM, geom).unwrap_or_else(|| "the table".into())
    }

    fn going(&self, i: c_int) -> (f64, f64) {
        let (mut speed, mut spin) = (0.0, 0.0);
        // SAFETY: a body of this model, and room for both.
        unsafe { crate::kp_going(self.model, self.data, i, &mut speed, &mut spin) };
        (speed, spin)
    }

    /// How far it leans from how it stood at the start, in degrees.
    fn lean(&self, i: c_int) -> f64 {
        let ((_, quat), (_, stood)) = (self.pose(i), self.starts[i as usize]);
        turn(quat, turn(crate::back(stood), [0.0, 0.0, 1.0]))[2].clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// What has happened since it was last asked, in order: each with its
    /// emulated `ms` and what it `is`. See docs/MAKING.md.
    pub fn news(&mut self) -> Vec<Value> {
        let now = self.at_ns();
        let ms = now / 1_000_000;
        let mut h = std::mem::take(&mut self.heed);

        let (over, on): (Vec<Touch>, Vec<Touch>) =
            std::mem::take(&mut h.touches).into_iter().partition(|t| now.saturating_sub(t.last) >= APART_NS);
        h.touches = on;
        for t in over {
            let what =
                json!({"a": self.side_name(t.a), "b": self.side_name(t.b), "for_ms": (t.last - t.since) / 1_000_000});
            h.tell(t.last / 1_000_000, "apart", what);
        }

        let mut told = vec![];
        for t in h.things.iter_mut().filter(|t| t.loose) {
            let (speed, spin) = self.going(t.root);
            let at = || self.pose(t.root).0.map(|v| round(v * 1000.0));
            if speed > GOES.0 || spin > GOES.1 {
                t.slow = None;
                if !t.moves {
                    t.moves = true;
                    told.push(("goes", json!({"body": self.body_name(t.root), "at_mm": at()})));
                }
            } else if t.moves && speed < GOES.0 / 3.0 && spin < GOES.1 / 3.0 {
                if now - *t.slow.get_or_insert(now) >= STOPPED_NS {
                    t.moves = false;
                    told.push(("stops", json!({"body": self.body_name(t.root), "at_mm": at()})));
                }
            } else {
                t.slow = None;
            }
            let lean = self.lean(t.root);
            if (!t.tipped && lean > TIPPED.0) || (t.tipped && lean < TIPPED.1) {
                t.tipped = !t.tipped;
                let is = if t.tipped { "tips" } else { "upright" };
                told.push((is, json!({"body": self.body_name(t.root), "tilt_deg": round(lean)})));
            }
        }

        if h.near_ns.is_none_or(|t| now >= t + NEAR_NS) {
            h.near_ns = Some(now);
            for n in &mut h.near {
                // SAFETY: two bodies of this model.
                n.now = unsafe { crate::kp_apart(self.model, self.data, n.a, n.b, FAR) };
                if n.now < n.least.0 {
                    n.least = (n.now, now);
                }
                let (turned, at) = n.turned;
                let on = if n.leaving { n.now >= turned } else { n.now <= turned };
                if on {
                    n.turned = (n.now, now);
                } else if (n.now - turned.max(0.0)).abs() > LEAVES {
                    if !n.leaving && turned < CAME {
                        let two = self.two(n);
                        let what = json!({"between": two, "mm": round(turned * 1000.0), "at_ms": at / 1_000_000});
                        told.push(("closest", what));
                    }
                    n.leaving = !n.leaving;
                    n.turned = (n.now, now);
                }
            }
        }
        for (is, what) in told {
            h.tell(ms, is, what);
        }

        if h.said_ns.is_none_or(|t| now >= t + SAYS_NS) {
            h.said_ns = Some(now);
            let mut what = Map::new();
            let mut say = |kind: &str, name: String, v: Vec<f64>, least: f64| {
                let key = format!("{kind}/{name}");
                let same = |was: &Value| {
                    was.as_array().is_some_and(|w| {
                        w.iter().zip(&v).all(|(a, b)| a.as_f64().is_some_and(|a| (a - b).abs() < least))
                    })
                };
                if h.said.get(&key).is_some_and(same) {
                    return;
                }
                let v = json!(v.into_iter().map(|v| (v * 10.0).round() / 10.0 + 0.0).collect::<Vec<_>>());
                h.said.insert(key, v.clone());
                what.entry(kind).or_insert_with(|| json!({}))[name] = v;
            };
            for t in h.things.iter().filter(|t| t.loose) {
                let (pos, quat) = self.pose(t.root);
                let ahead = turn(quat, [1.0, 0.0, 0.0]);
                let [x, y, z] = pos.map(|v| v * 1000.0);
                let faces = ahead[1].atan2(ahead[0]).to_degrees();
                say("bodies", self.body_name(t.root), vec![x, y, z, faces, self.lean(t.root)], 0.3);
            }
            for s in &self.servos {
                let Some(ns) = s.pulse_ns else { continue };
                let (mut angle, mut force) = (0.0, 0.0);
                // SAFETY: a servo's actuator is one of the model's, on a hinge.
                unsafe { crate::kp_servo(self.model, self.data, s.actuator, &mut angle, &mut force) };
                say("servos", s.part.clone(), vec![s.angle(ns).to_degrees(), angle.to_degrees()], 0.5);
            }
            for m in &self.motors {
                // SAFETY: as above.
                let speed = unsafe { crate::kp_speed(self.model, self.data, m.actuator) };
                say("motors", m.on.part.clone(), vec![speed * 60.0 / std::f64::consts::TAU], 3.0);
            }
            for (part, site) in &self.rangers {
                say("sensors", part.clone(), vec![self.range(*site).map_or(-1.0, f64::from)], 2.0);
            }
            for (e, site) in &self.eyes {
                say("sensors", format!("{}:{}", e.part, e.pin), vec![f64::from(self.eye(*site))], 100.0);
            }
            for n in h.near.iter().filter(|n| n.now < FAR) {
                say("near", format!("{} {}", self.body_name(n.a), self.body_name(n.b)), vec![n.now * 1000.0], 1.0);
            }
            if !what.is_empty() {
                h.tell(ms, "table", Value::Object(what));
            }
        }
        let news = std::mem::take(&mut h.news);
        self.heed = h;
        news
    }

    fn two(&self, n: &Near) -> [String; 2] {
        [self.body_name(n.a), self.body_name(n.b)]
    }

    /// Each two things that can move: how far they are, and were at the least
    /// since [`World::watch`], and when. [`FAR`] is that or more.
    pub(crate) fn nearest(&self) -> Vec<Value> {
        let of = |n: &Near| {
            json!({
                "between": self.two(n), "mm": round(n.now * 1000.0),
                "closest_mm": round(n.least.0 * 1000.0), "at_ms": n.least.1 / 1_000_000,
            })
        };
        self.heed.near.iter().map(of).collect()
    }
}
