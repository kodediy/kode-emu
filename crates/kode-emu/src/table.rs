//! The table: what the Kode Dot's servos move, by the laws of physics
//! ([`kode_physics`]), on a thread of its own. The bridge tells it each pulse
//! and how far the emulated time has come; it says back where everything is.

use std::path::Path;
use std::sync::mpsc::{channel, Sender};

use kode_physics::{Grab, World};
use serde_json::{json, Value};

/// How often a page is told where things are, in emulated time: a little
/// over 60 times a second.
const POSES_NS: u64 = 15_000_000;

enum Said {
    Pulse {
        part: String,
        at_ns: u64,
        high_ns: u64,
    },
    Clock(u64),
    Grab(Option<Grab>),
    Reset,
    /// How it is, for whoever asked; and with true, count what happens from here.
    State(bool, tokio::sync::oneshot::Sender<Value>),
}

pub struct Table {
    tx: Sender<Said>,
    scene: Value,
    meshes: Vec<Vec<u8>>,
    undriven: Vec<String>,
}

impl Table {
    /// The scene of @xml, its servos called as @servos (J3's parts). @poses
    /// takes where everything is, each time it is said.
    pub fn open(xml: &Path, servos: &[String], poses: impl Fn(Vec<u8>) + Send + 'static) -> Result<Table, String> {
        let mut world = World::open(xml, servos)?;
        let scene = world.scene();
        let meshes = (0..).map_while(|i| world.mesh(i)).collect();
        let undriven = world.undriven();
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("table".into())
            .spawn(move || {
                let mut told = None::<u64>;
                while let Ok(m) = rx.recv() {
                    match m {
                        Said::Pulse { part, at_ns, high_ns } => {
                            world.pulse(&part, at_ns, high_ns);
                            continue;
                        }
                        Said::Grab(g) => {
                            world.grab(g);
                            continue;
                        }
                        Said::State(anew, to) => {
                            if anew {
                                world.watch();
                            }
                            let _ = to.send(world.state());
                            continue;
                        }
                        Said::Clock(ns) => world.run_to(ns),
                        Said::Reset => {
                            world.restart();
                            told = None;
                        }
                    }
                    let now = world.at_ns();
                    if told.is_none_or(|t| now < t || now - t >= POSES_NS) {
                        told = Some(now);
                        poses(world.poses());
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Table { tx, scene, meshes, undriven })
    }

    /// What a page draws: see [`World::scene`].
    pub fn scene(&self) -> &Value {
        &self.scene
    }

    /// How it is now: see [`World::state`]. @anew, what has happened is
    /// counted from here on.
    pub async fn state(&self, anew: bool) -> Value {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = self.tx.send(Said::State(anew, tx));
        rx.await.unwrap_or_default()
    }

    /// See [`World::undriven`].
    pub fn undriven(&self) -> &[String] {
        &self.undriven
    }

    /// A hand takes the middle of the body called @name to @to, in metres.
    /// False: nothing of that name can be moved.
    pub fn take(&self, name: &str, to: [f64; 3]) -> bool {
        let Some(body) = self.scene["bodies"].as_array().and_then(|b| b.iter().position(|b| b["name"] == name)) else {
            return false;
        };
        body > 0 && self.tx.send(Said::Grab(Some(Grab { body, at: [0.0; 3], to }))).is_ok()
    }

    pub fn let_go(&self) {
        let _ = self.tx.send(Said::Grab(None));
    }

    /// See [`World::mesh`].
    pub fn mesh(&self, i: usize) -> Option<&Vec<u8>> {
        self.meshes.get(i)
    }

    pub fn pulse(&self, part: &str, at_ns: u64, high_ns: u64) {
        let _ = self.tx.send(Said::Pulse { part: part.into(), at_ns, high_ns });
    }

    pub fn clock(&self, ns: u64) {
        let _ = self.tx.send(Said::Clock(ns));
    }

    /// What a page asks of it: `{"grab": {"body", "at", "to"}}`, `{"grab":
    /// null}` to let go, `{"reset": true}` as the Kode Dot is reset too.
    pub fn asked(&self, j: &Value) {
        if let Some(g) = j.get("grab") {
            let point = |k: &str| -> Option<[f64; 3]> {
                let a = g[k].as_array().filter(|a| a.len() == 3)?;
                Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
            };
            let grab = (|| Some(Grab { body: g["body"].as_u64()? as usize, at: point("at")?, to: point("to")? }))();
            if grab.is_some() || g.is_null() {
                let _ = self.tx.send(Said::Grab(grab));
            }
        }
        if j["reset"] == json!(true) {
            let _ = self.tx.send(Said::Reset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_says_where_things_are_as_the_emulated_time_goes_on() {
        let xml = crate::files::home().join("examples/servo-arm/hardware/physics/scene.xml");
        let (tx, rx) = channel();
        let t = Table::open(&xml, &["shoulder".into(), "elbow".into()], move |p| {
            let _ = tx.send(f64::from_le_bytes(p[..8].try_into().unwrap()));
        })
        .unwrap();
        t.pulse("shoulder", 0, 1_500_000);
        for ms in (0..=60).step_by(5) {
            t.clock(ms * 1_000_000);
        }
        let times = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!([times(), times(), times()], [0.0, 15.0, 30.0]);
        assert!(!t.scene()["servos"].as_array().unwrap().is_empty());
        assert!(t.mesh(0).is_some());
    }
}
