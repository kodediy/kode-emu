//! The table: what the Kode Dot's servos move, by the laws of physics
//! ([`kode_physics`]), on a thread of its own. The bridge tells it each pulse
//! and how far the emulated time has come; it says back where everything is.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};

use kode_physics::{Grab, Senses, Wired, World};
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
    /// A motor's input: its GPIO, and how much of each period it is high.
    Input {
        pin: u8,
        at_ns: Option<u64>,
        high: f64,
        period_ns: u64,
    },
    Power(bool),
    Clock(u64),
    Grab(Option<Grab>),
    Put {
        name: String,
        at: [f64; 2],
        z: Option<f64>,
        turn: f64,
        done: tokio::sync::oneshot::Sender<bool>,
    },
    Reset,
    /// How it is, for whoever asked; and with true, count what happens from here.
    State(bool, tokio::sync::oneshot::Sender<Value>),
}

pub struct Table {
    tx: Sender<Said>,
    /// What a page draws, as it is sent: thousands of shapes take ten times as much apart.
    scene: String,
    /// Of the same, what is asked here: no shapes but those of each body with a mesh.
    knows: Value,
    meshes: Vec<Vec<u8>>,
    looks: Vec<Option<PathBuf>>,
    undriven: Vec<String>,
}

impl Table {
    /// The scene of @xml, moved and looked at by the parts of @wired (J3's).
    /// @news takes what happens ([`World::news`]), and
    /// @poses takes where everything is and what has hit what, each time it is said, and @senses
    /// what the sensors see, each time that
    /// changes, and says whether it reached the Kode Dot.
    pub fn open(
        xml: &Path,
        wired: &Wired,
        poses: impl Fn(Vec<u8>) + Send + 'static,
        senses: impl Fn(&Senses) -> bool + Send + 'static,
        news: impl Fn(Value) + Send + 'static,
    ) -> Result<Table, String> {
        let mut world = World::open(xml, wired)?;
        let mut scene = world.scene();
        // A mesh the physics takes is drawn from the GLB beside it, if there is one.
        let looks: Vec<_> = scene["meshes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| m["file"].as_str().map(|f| Path::new(f).with_extension("glb")).filter(|f| f.is_file()))
            .collect();
        for (i, look) in looks.iter().enumerate() {
            scene["meshes"][i]["look"] = json!(look.is_some());
        }
        let meshes = (0..).map_while(|i| world.mesh(i)).collect();
        let undriven = world.undriven();
        let mut knows = scene;
        let scene = knows.to_string();
        knows["meshes"].take();
        if let Some(geoms) = knows["geoms"].as_array_mut() {
            let mut on = std::collections::HashSet::new();
            geoms.retain(|g| g["mesh"].is_u64() && on.insert(g["body"].as_u64()));
            geoms.shrink_to_fit();
        }
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("table".into())
            .spawn(move || {
                let mut told = None::<u64>;
                let mut felt = None::<Senses>;
                while let Ok(m) = rx.recv() {
                    match m {
                        Said::Pulse { part, at_ns, high_ns } => {
                            world.pulse(&part, at_ns, high_ns);
                            continue;
                        }
                        Said::Input { pin, at_ns, high, period_ns } => {
                            world.input(pin, at_ns, high, period_ns);
                            continue;
                        }
                        Said::Power(on) => {
                            world.power(on);
                            continue;
                        }
                        Said::Grab(g) => {
                            world.grab(g);
                            continue;
                        }
                        Said::Put { name, at, z, turn, done } => {
                            let _ = done.send(world.put(&name, at, z, turn));
                            continue;
                        }
                        Said::State(anew, to) => {
                            if anew {
                                world.watch();
                            }
                            let _ = to.send(world.state());
                            continue;
                        }
                        Said::Clock(ns) => {
                            if ns < world.at_ns() {
                                felt = None; // another boot
                            }
                            world.run_to(ns);
                        }
                        Said::Reset => {
                            world.restart();
                            told = None;
                            felt = None;
                        }
                    }
                    world.news().into_iter().for_each(&news);
                    let feels = world.senses();
                    if felt.as_ref() != Some(&feels) {
                        felt = senses(&feels).then_some(feels);
                    }
                    let now = world.at_ns();
                    if told.is_none_or(|t| now < t || now - t >= POSES_NS) {
                        told = Some(now);
                        let mut is = world.poses();
                        is.extend(world.knocks());
                        poses(is);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Table { tx, scene, knows, meshes, looks, undriven })
    }

    /// What a page draws, in JSON: see [`World::scene`].
    pub fn scene(&self) -> &str {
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

    /// Is the servo or motor @part drawn, by one of Kode's own models (a site
    /// called kode:...) or, a servo, by a mesh of the project's?
    pub fn drawn(&self, part: &str) -> bool {
        // On J3 it is tt_motor_left, and in the project tt-motor-left.
        let same = |a: &str, b: &str| a.replace('-', "_") == b.replace('-', "_");
        let list = |k: &str| self.knows[k].as_array().map(Vec::as_slice).unwrap_or_default();
        let site = |what: &str| {
            list("sites")
                .iter()
                .filter_map(|s| s["name"].as_str())
                .any(|n| n == what || same(n, &format!("{what}/{part}")))
        };
        if let Some(s) = list("servos").iter().find(|s| s["part"] == part) {
            let on = &list("bodies")[s["moves"].as_u64().unwrap_or(0) as usize]["parent"];
            return site("kode:servo")
                || site("kode:smart-servo")
                || list("geoms").iter().any(|g| &g["body"] == on && g["mesh"].is_u64());
        }
        list("motors").iter().all(|m| m["part"] != part) || site("kode:tt-motor") || site("kode:dc-motor")
    }

    /// A hand takes the middle of the body called @name to @to, in metres.
    /// False: nothing of that name can be moved.
    pub fn take(&self, name: &str, to: [f64; 3]) -> bool {
        let Some(body) = self.knows["bodies"].as_array().and_then(|b| b.iter().position(|b| b["name"] == name)) else {
            return false;
        };
        body > 0 && self.tx.send(Said::Grab(Some(Grab { body, at: [0.0; 3], to }))).is_ok()
    }

    /// See [`World::put`].
    pub async fn put(&self, name: &str, at: [f64; 2], z: Option<f64>, turn: f64) -> bool {
        let (done, put) = tokio::sync::oneshot::channel();
        let _ = self.tx.send(Said::Put { name: name.into(), at, z, turn, done });
        put.await.unwrap_or(false)
    }

    pub fn let_go(&self) {
        let _ = self.tx.send(Said::Grab(None));
    }

    /// See [`World::mesh`].
    pub fn mesh(&self, i: usize) -> Option<&Vec<u8>> {
        self.meshes.get(i)
    }

    /// The GLB that mesh @i is drawn from: `X.glb` beside its `X.stl`.
    pub fn look(&self, i: usize) -> Option<&Path> {
        self.looks.get(i)?.as_deref()
    }

    pub fn pulse(&self, part: &str, at_ns: u64, high_ns: u64) {
        let _ = self.tx.send(Said::Pulse { part: part.into(), at_ns, high_ns });
    }

    /// GPIO @pin, one that a motor hears, is high @high of each @period_ns
    /// from the emulated time @at_ns on; None, from where the table is.
    pub fn input(&self, pin: u8, at_ns: Option<u64>, high: f64, period_ns: u64) {
        let _ = self.tx.send(Said::Input { pin, at_ns, high, period_ns });
    }

    /// Whether J3 has its 5 V.
    pub fn power(&self, on: bool) {
        let _ = self.tx.send(Said::Power(on));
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

    fn scene(t: &Table) -> Value {
        serde_json::from_str(t.scene()).unwrap()
    }

    #[test]
    fn a_piece_is_drawn_from_the_glb_beside_its_mesh() {
        let dir = std::env::temp_dir().join(format!("kode-emu-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shape = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
        for name in ["with", "without"] {
            std::fs::write(dir.join(format!("{name}.obj")), shape).unwrap();
        }
        std::fs::write(dir.join("with.glb"), "glTF").unwrap();
        std::fs::write(
            dir.join("scene.xml"),
            r#"<mujoco><asset><mesh file="with.obj"/><mesh file="without.obj"/></asset><worldbody>
               <geom type="mesh" mesh="with"/><geom type="mesh" mesh="without"/></worldbody></mujoco>"#,
        )
        .unwrap();
        let t = Table::open(&dir.join("scene.xml"), &Wired::default(), |_| {}, |_| true, |_| {}).unwrap();
        let looks: Vec<_> = scene(&t)["meshes"].as_array().unwrap().iter().map(|m| m["look"] == true).collect();
        assert_eq!(looks, [true, false]);
        assert_eq!(t.look(0), Some(dir.join("with.glb").as_path()));
        assert_eq!([t.look(1), t.look(2)], [None, None]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_motor_with_no_model_of_kodes_is_known() {
        let dir = std::env::temp_dir().join(format!("kode-emu-drawn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let motor = |pin| kode_physics::OnBridge { part: format!("m_{pin}"), awake: 19, inputs: [pin, pin + 1] };
        let body =
            |n: &str, site: &str| format!(r#"<body name="{n}"><joint name="{n}"/><geom size=".01"/></body>{site}"#);
        std::fs::write(
            dir.join("scene.xml"),
            format!(
                r#"<mujoco><worldbody>{}{}</worldbody><actuator><motor name="m_1" joint="a"/><motor name="m_3" joint="b"/></actuator></mujoco>"#,
                body("a", r#"<site name="kode:dc-motor/m-1"/>"#),
                body("b", "")
            ),
        )
        .unwrap();
        let wired = Wired { motors: vec![motor(1), motor(3)], ..Wired::default() };
        let t = Table::open(&dir.join("scene.xml"), &wired, |_| {}, |_| true, |_| {}).unwrap();
        assert_eq!([t.drawn("m_1"), t.drawn("m_3")], [true, false]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn it_says_where_things_are_as_the_emulated_time_goes_on() {
        let xml = crate::files::home().join("examples/servo-arm/hardware/physics/scene.xml");
        let (tx, rx) = channel();
        let t = Table::open(
            &xml,
            &Wired { servos: vec!["servo-shoulder".into(), "servo-elbow".into()], ..Wired::default() },
            move |p| {
                let _ = tx.send(f64::from_le_bytes(p[..8].try_into().unwrap()));
            },
            |_| true,
            |_| {},
        )
        .unwrap();
        t.pulse("servo-shoulder", 0, 1_500_000);
        for ms in (0..=60).step_by(5) {
            t.clock(ms * 1_000_000);
        }
        let times = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!([times(), times(), times()], [0.0, 15.0, 30.0]);
        assert!(!scene(&t)["servos"].as_array().unwrap().is_empty());
        assert!(t.mesh(0).is_some());
        assert!(t.drawn("servo-shoulder") && t.drawn("servo-elbow"));
    }
}
