//! What a Kode Dot's servos and motors move, and what its sensors see of it: a
//! MuJoCo scene, stepped on the emulated clock. No threads and no sockets
//! here: kode-emu carries it.
//!
//! The scene is MuJoCo's own format, and what is asked of it is that an
//! actuator is called as the part that drives it, and that a sensor's eye is a
//! site called as it, `line:OUT1`, looking along its own z. Its unit is the
//! metre and its Z goes up; what looks at it turns that into its own.

mod fits;
pub use fits::Sunk;
mod knock;
mod motor;
mod news;
pub mod smart;
pub use smart::{Bus, Smart};

use std::collections::BTreeMap;
use std::f64::consts::PI;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{json, Value};

/// A servo's pulse: from one end of its actuator's range to the other.
const PULSE_NS: (f64, f64) = (1_000_000.0, 2_000_000.0);
/// The most a hand pulls with, in newtons, unless what is loose weighs more: enough to stall a micro servo,
/// far from what would throw the scene.
const HAND_N: f64 = 4.0;
/// An emulated clock this far back is a Kode Dot that was reset.
const RESET_NS: u64 = 1_000_000_000;
/// The most emulated time taken in one go: past it the clock jumped, and
/// what it jumped over is not worth holding everything else up for.
const MOST_NS: u64 = 500_000_000;

#[repr(C)]
struct Model {
    _p: [u8; 0],
}
#[repr(C)]
struct Data {
    _p: [u8; 0],
}
/// What clear.c knows of the bodies that cannot touch yet.
#[repr(C)]
struct Clear {
    _p: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
struct Geom {
    kind: c_int,
    body: c_int,
    mesh: c_int,
    group: c_int,
    collides: c_int,
    size: [f64; 3],
    pos: [f64; 3],
    quat: [f64; 4],
    rgba: [f32; 4],
}

extern "C" {
    fn kp_quiet();
    fn kp_load(path: *const c_char, at: *mut f64, err: *mut c_char, len: c_int) -> *mut Model;
    fn kp_count(m: *const Model, what: c_int) -> c_int;
    fn kp_name(m: *const Model, what: c_int, i: c_int) -> *const c_char;
    fn kp_timestep(m: *const Model) -> f64;
    fn kp_body(m: *const Model, i: c_int, parent: *mut c_int, mass: *mut f64, loose: *mut c_int);
    fn kp_joint(m: *const Model, i: c_int, axis: *mut f64, pos: *mut f64, range: *mut f64) -> c_int;
    fn kp_geom(m: *const Model, i: c_int, g: *mut Geom);
    fn kp_site(m: *const Model, i: c_int, body: *mut c_int, pos: *mut f64, quat: *mut f64);
    fn kp_speed(m: *const Model, d: *const Data, i: c_int) -> f64;
    fn kp_look(m: *const Model, d: *mut Data, site: c_int, n: c_int, ways: *const f64, seen: *mut f64);
    #[allow(clippy::too_many_arguments)]
    fn kp_mesh(
        m: *const Model,
        i: c_int,
        vert: *mut *const f32,
        nvert: *mut c_int,
        face: *mut *const c_int,
        nface: *mut c_int,
        scale: *mut f64,
        pos: *mut f64,
        quat: *mut f64,
        file: *mut *const c_char,
    );
    fn kp_hinge(m: *const Model, i: c_int, body: *mut c_int, range: *mut f64) -> c_int;
    fn kp_ctrl(d: *mut Data, i: c_int, v: f64);
    fn kp_place(m: *const Model, d: *mut Data, i: c_int, v: f64);
    fn kp_servo(m: *const Model, d: *const Data, i: c_int, angle: *mut f64, force: *mut f64);
    fn kp_pose(d: *const Data, body: c_int, pos: *mut f64, quat: *mut f64);
    fn kp_pull(m: *const Model, d: *mut Data, body: c_int, at: *const f64, to: *const f64, held: *const f64, most: f64);
    fn kp_let_go(m: *const Model, d: *mut Data);
    fn kp_most(m: *const Model, i: c_int) -> f64;
    fn kp_touches(d: *const Data) -> c_int;
    fn kp_touch(m: *const Model, d: *const Data, i: c_int, geom: *mut c_int, body: *mut c_int);
    fn kp_knock(m: *const Model, d: *const Data, i: c_int, at: *mut f64) -> f64;
    fn kp_root(m: *const Model, i: c_int) -> c_int;
    fn kp_moves(m: *const Model, i: c_int) -> c_int;
    fn kp_apart(m: *const Model, d: *mut Data, a: c_int, b: c_int, most: f64) -> f64;
    fn kp_going(m: *const Model, d: *const Data, i: c_int, speed: *mut f64, spin: *mut f64);
    fn kp_put(m: *const Model, d: *mut Data, i: c_int, pos: *const f64, quat: *const f64) -> c_int;

    fn mj_getCache() -> *mut c_void;
    fn mj_clearCache(cache: *mut c_void);
    fn mj_makeData(m: *const Model) -> *mut Data;
    fn mj_deleteData(d: *mut Data);
    fn mj_deleteModel(m: *mut Model);
    fn mj_resetData(m: *const Model, d: *mut Data);
    fn mj_forward(m: *const Model, d: *mut Data);
    fn kp_step(m: *const Model, d: *mut Data);
    fn kp_clear_new(m: *const Model) -> *mut Clear;
    fn kp_clear_free(c: *mut Clear);
    fn kp_clear(c: *mut Clear, m: *mut Model, d: *mut Data) -> c_int;
    fn kp_cleared(c: *mut Clear, m: *mut Model, d: *const Data);
}

const BODY: c_int = 0;
const GEOM: c_int = 1;
const MESH: c_int = 2;
const SITE: c_int = 3;
const ACTUATOR: c_int = 4;

/// One servo of the scene: the part that sends its pulses, and its actuator.
#[derive(Debug)]
struct Servo {
    part: String,
    actuator: c_int,
    /// The body its hinge turns.
    moves: c_int,
    range: (f64, f64),
    pulse_ns: Option<u64>,
    /// One on a serial bus: it is told where to go there, and drives its own motor.
    smart: Option<Arc<Mutex<Smart>>>,
    /// The most torque it has, in N m; 0, no limit is set.
    most: f64,
    seen: Seen,
}

/// The parts of the project that move the scene or look at it, as they are wired.
#[derive(Clone, Debug, Default)]
pub struct Wired {
    pub servos: Vec<String>,
    /// The servos on a serial bus, each shared with its [`Bus`].
    pub smart: Vec<(String, Arc<Mutex<Smart>>)>,
    pub motors: Vec<OnBridge>,
    pub eyes: Vec<Eye>,
    /// The distance sensors.
    pub rangers: Vec<String>,
}

/// A DC motor on a channel of the Robotics module's bridge, by the GPIOs of
/// the channel's two inputs and of the bridge's nSLEEP.
#[derive(Clone, Debug)]
pub struct OnBridge {
    pub part: String,
    pub inputs: [u8; 2],
    pub awake: u8,
}

/// One eye of a line sensor: its part, its pin, and the GPIO that reads it.
#[derive(Clone, Debug)]
pub struct Eye {
    pub part: String,
    pub pin: String,
    pub gpio: u8,
}

/// What the sensors give now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Senses {
    /// Each eye's GPIO and its voltage, in mV.
    pub eyes: Vec<(u8, u32)>,
    /// What each distance sensor is from what it looks at, in mm; None, nothing in reach.
    pub ranges: Vec<Option<u16>>,
    /// What the motors and the servos take from J3's 5 V, in mA, to the nearest 20.
    pub five_volts_ma: u32,
}

#[derive(Debug)]
struct Motor {
    on: OnBridge,
    actuator: c_int,
    moves: c_int,
    does: motor::Does,
    /// Since [`World::watch`]: its hardest current, its fastest, and how long it
    /// pushed all it could and stood nearly still.
    most_amps: f64,
    fastest: f64,
    stalled_ns: u64,
}

/// What everything takes from J3's 5 V, in amperes, since [`World::watch`].
#[derive(Clone, Copy, Debug, Default)]
struct Taken {
    now: f64,
    most: f64,
    /// Ampere-nanoseconds, over these nanoseconds.
    all: f64,
    over: u64,
    /// How long it was over [`BUDGET_A`].
    too_much_ns: u64,
}

/// What Kode says J3's 5 V give.
const BUDGET_A: f64 = 1.0;
/// A micro servo's current, estimated: its electronics, turning, and at its
/// full torque (an SG90's, held still).
const SERVO_A: (f64, f64, f64) = (0.010, 0.10, 0.65);
/// A line sensor's eye over black, and how much of it white takes away, up to
/// this far from it; further, it fades.
const EYE_MV: f64 = 3300.0;
const EYE_WHITE: f64 = 0.93;
const EYE_NEAR: f64 = 0.006;
/// The spot an eye looks at, as a slope off its axis.
const EYE_SPOT: f64 = 0.35;
/// A distance sensor's half cone (13.5 degrees), and its reach in metres.
const RANGE_CONE: f64 = 0.24;
const RANGE_FAR: f64 = 1.3;
/// The least light back that it sees: a white wall across all of it at its reach.
const RANGE_LEAST: f64 = 0.5 / (RANGE_FAR * RANGE_FAR);

/// What a servo has done since [`World::watch`]: the angles it was sent to and
/// was at (radians), its hardest pull, and how long it pulled all it could and
/// was still away from where it was sent.
#[derive(Clone, Copy, Debug)]
struct Seen {
    sent: (f64, f64),
    angle: (f64, f64),
    torque: f64,
    overcome_ns: u64,
}

const NOTHING: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);

impl Default for Seen {
    fn default() -> Seen {
        Seen { sent: NOTHING, angle: NOTHING, torque: 0.0, overcome_ns: 0 }
    }
}

fn wider(r: &mut (f64, f64), v: f64) {
    *r = (r.0.min(v), r.1.max(v));
}

/// Further than this from where it was sent, pulling all it can, a servo is
/// being overcome: 5 degrees.
const AWAY: f64 = 0.087;

impl Servo {
    /// Where it was told to be, if it was.
    fn sent(&self) -> Option<f64> {
        match &self.smart {
            Some(s) => lock(s).sent(),
            None => self.pulse_ns.map(|ns| self.angle(ns)),
        }
    }

    /// The most torque it has; 0, no limit is set.
    fn most(&self) -> f64 {
        self.smart.as_ref().map_or(self.most, |s| lock(s).most())
    }

    fn angle(&self, pulse_ns: u64) -> f64 {
        let f = ((pulse_ns as f64 - PULSE_NS.0) / (PULSE_NS.1 - PULSE_NS.0)).clamp(0.0, 1.0);
        self.range.0 + f * (self.range.1 - self.range.0)
    }
}

/// A hand on something: which body, where on it, and where it is pulled to.
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    pub body: usize,
    pub at: [f64; 3],
    pub to: [f64; 3],
}

/// The scene, and how far it has come.
pub struct World {
    model: *mut Model,
    data: *mut Data,
    /// Null when no two bodies are of so many pieces that it is worth it.
    clear: *mut Clear,
    servos: Vec<Servo>,
    motors: Vec<Motor>,
    eyes: Vec<(Eye, c_int)>,
    rangers: Vec<(String, c_int)>,
    blind: Vec<String>,
    /// What each GPIO a motor hears is at.
    inputs: BTreeMap<u8, motor::Input>,
    /// Are there 5 V on J3?
    power: bool,
    taken: Taken,
    /// Where the Kode Dot lies; None, the scene carries it itself.
    dot: Option<[f64; 2]>,
    grab: Option<Grab>,
    /// How what is held stood when it was taken.
    held: [f64; 4],
    /// Each body's place and turn when [`World::watch`] was last asked.
    from: Vec<([f64; 3], [f64; 4])>,
    /// The same as the scene starts.
    starts: Vec<([f64; 3], [f64; 4])>,
    /// The emulated time it has reached; None until one is heard.
    at_ns: Option<u64>,
    step_ns: u64,
    /// What happens, for the journal.
    heed: news::Heed,
    /// What hits what, for whoever makes it sound.
    knocks: knock::Knocks,
}

/// MuJoCo keeps the meshes it has read, in case the same scene is opened
/// again: once it is laid, nobody will.
pub fn forget_files() {
    // SAFETY: MuJoCo's own, with its own lock.
    unsafe { mj_clearCache(mj_getCache()) };
}

// MuJoCo's model and data are plain memory, only ever touched through this.
unsafe impl Send for World {}

impl World {
    /// The scene of @xml, moved by the parts of @wired: those with an actuator,
    /// or with sites, of their name.
    pub fn open(xml: &Path, wired: &Wired) -> Result<World, String> {
        let path = CString::new(xml.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let (mut err, mut dot) = ([0 as c_char; 1000], [0.0; 2]);
        static QUIET: std::sync::Once = std::sync::Once::new();
        QUIET.call_once(|| unsafe { kp_quiet() });
        // SAFETY: a NUL-terminated path, and a buffer of the length said.
        let model = unsafe { kp_load(path.as_ptr(), dot.as_mut_ptr(), err.as_mut_ptr(), err.len() as c_int) };
        if model.is_null() {
            let said = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy();
            return Err(format!("{}: {said}", xml.display()));
        }
        let data = unsafe { mj_makeData(model) };
        if data.is_null() {
            unsafe { mj_deleteModel(model) };
            return Err("MuJoCo has no memory for the scene".into());
        }
        let step_ns = ((unsafe { kp_timestep(model) } * 1e9).round() as u64).max(1);
        let mut w = World {
            model,
            data,
            // SAFETY: the model is whole, and its pieces stay as they are.
            clear: unsafe { kp_clear_new(model) },
            servos: vec![],
            motors: vec![],
            eyes: vec![],
            rangers: vec![],
            blind: vec![],
            inputs: BTreeMap::new(),
            power: true,
            taken: Taken::default(),
            dot: dot[0].is_finite().then_some(dot),
            grab: None,
            held: [1.0, 0.0, 0.0, 0.0],
            from: vec![],
            starts: vec![],
            at_ns: None,
            step_ns,
            heed: news::Heed::default(),
            knocks: knock::Knocks::default(),
        };
        // kode-emu's part is called without dashes.
        let same = |a: &str, b: &str| a.replace('-', "_") == b.replace('-', "_");
        for i in 0..w.count(ACTUATOR) {
            let Some(name) = w.name(ACTUATOR, i) else { continue };
            let (mut moves, mut range) = (0, [0.0; 2]);
            // SAFETY: an actuator of this model, and room for what it writes.
            if unsafe { kp_hinge(model, i, &mut moves, range.as_mut_ptr()) } == 0 {
                continue;
            }
            if let Some(on) = wired.motors.iter().find(|m| same(&m.part, &name)) {
                w.motors.push(Motor {
                    on: on.clone(),
                    actuator: i,
                    moves,
                    does: motor::Does::default(),
                    most_amps: 0.0,
                    fastest: 0.0,
                    stalled_ns: 0,
                });
            }
            let smart = wired.smart.iter().find(|(p, _)| same(p, &name));
            let part = smart.map(|(p, _)| p).or_else(|| wired.servos.iter().find(|p| same(p, &name)));
            if let Some(part) = part {
                if let Some((_, s)) = smart {
                    lock(s).on_table();
                }
                w.servos.push(Servo {
                    part: part.clone(),
                    smart: smart.map(|(_, s)| s.clone()),
                    actuator: i,
                    moves,
                    // A smart one's actuator is told a torque, and it goes all the way round.
                    range: if smart.is_some() { (-PI, PI) } else { (range[0], range[1]) },
                    pulse_ns: None,
                    most: unsafe { kp_most(model, i) },
                    seen: Seen::default(),
                });
            }
        }
        for i in 0..w.count(SITE) {
            let Some(name) = w.name(SITE, i) else { continue };
            if let Some(p) = wired.rangers.iter().find(|p| same(p, &name)) {
                w.rangers.push((p.clone(), i));
            }
            let eye =
                wired.eyes.iter().find(|e| name.split_once(':').is_some_and(|(p, n)| same(p, &e.part) && n == e.pin));
            w.eyes.extend(eye.map(|e| (e.clone(), i)));
        }
        let seen = |e: &Eye| w.eyes.iter().any(|(s, _)| s.gpio == e.gpio);
        let mut blind: Vec<String> = wired.eyes.iter().filter(|e| !seen(e)).map(|e| e.part.clone()).collect();
        blind.extend(wired.rangers.iter().filter(|r| !w.rangers.iter().any(|(s, _)| s == *r)).cloned());
        blind.dedup();
        w.blind = blind;
        unsafe { mj_forward(w.model, w.data) };
        w.watch();
        w.starts = w.from.clone();
        w.heed = news::Heed::of(&w);
        Ok(w)
    }

    fn count(&self, what: c_int) -> c_int {
        unsafe { kp_count(self.model, what) }
    }

    fn name(&self, what: c_int, i: c_int) -> Option<String> {
        let p = unsafe { kp_name(self.model, what, i) };
        (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }

    /// Everything a page needs to draw it: bodies, where they start and what
    /// they are made of, the
    /// servos, the marked points, and where on the table the middle of the Kode
    /// Dot's screen is. The meshes' own points: [`World::mesh`].
    pub fn scene(&self) -> Value {
        let bodies: Vec<Value> = (0..self.count(BODY))
            .map(|i| {
                let (mut parent, mut mass, mut loose) = (0, 0.0, 0);
                unsafe { kp_body(self.model, i, &mut parent, &mut mass, &mut loose) };
                let (pos, quat) = self.starts[i as usize];
                let (mut axis, mut at, mut range) = ([0.0; 3], [0.0; 3], [0.0; 2]);
                // SAFETY: a body of this model, and room for what it writes.
                let kind = unsafe {
                    kp_joint(self.model, i, axis.as_mut_ptr(), at.as_mut_ptr(), range.as_mut_ptr())
                };
                // mjtJoint's order, after the free one, which is what "loose" says, and the ball.
                let joint = matches!(kind, 2 | 3).then(
                    || json!({"slides": kind == 2, "axis": axis, "pos": at, "range": (range[0] < range[1]).then_some(range)}),
                );
                json!({"name": self.name(BODY, i), "parent": parent, "mass": mass, "loose": loose != 0, "joint": joint,
                    "starts": {"pos": pos, "quat": quat}})
            })
            .collect();
        let geoms: Vec<Value> = (0..self.count(GEOM))
            .map(|i| {
                let mut g = Geom::default();
                unsafe { kp_geom(self.model, i, &mut g) };
                // mjtGeom's order.
                const KINDS: [&str; 8] =
                    ["plane", "hfield", "sphere", "capsule", "ellipsoid", "cylinder", "box", "mesh"];
                json!({
                    "name": self.name(GEOM, i), "kind": KINDS.get(g.kind as usize), "body": g.body,
                    "mesh": (g.mesh >= 0).then_some(g.mesh), "group": g.group, "collides": g.collides != 0,
                    "size": g.size, "pos": g.pos, "quat": g.quat, "rgba": g.rgba,
                })
            })
            .collect();
        let sites: Vec<Value> = (0..self.count(SITE))
            .map(|i| {
                let (mut body, mut pos, mut quat) = (0, [0.0; 3], [0.0; 4]);
                unsafe { kp_site(self.model, i, &mut body, pos.as_mut_ptr(), quat.as_mut_ptr()) };
                json!({"name": self.name(SITE, i), "body": body, "pos": pos, "quat": quat})
            })
            .collect();
        let meshes: Vec<Value> = (0..self.count(MESH))
            .map(|i| {
                let m = self.raw_mesh(i);
                json!({"name": self.name(MESH, i), "file": m.file, "scale": m.scale, "pos": m.pos, "quat": m.quat})
            })
            .collect();
        let servos: Vec<Value> = self
            .servos
            .iter()
            .map(|s| json!({"part": s.part, "moves": s.moves, "range": [s.range.0, s.range.1]}))
            .collect();
        let motors: Vec<Value> = self.motors.iter().map(|m| json!({"part": m.on.part, "moves": m.moves})).collect();
        json!({
            "bodies": bodies, "geoms": geoms, "sites": sites, "meshes": meshes,
            "servos": servos, "motors": motors, "dot": self.dot,
        })
    }

    fn raw_mesh(&self, i: c_int) -> RawMesh<'_> {
        let (mut vert, mut face, mut file) = (std::ptr::null(), std::ptr::null(), std::ptr::null());
        let (mut nvert, mut nface) = (0, 0);
        let (mut scale, mut pos, mut quat) = ([0.0; 3], [0.0; 3], [0.0; 4]);
        // SAFETY: @i is one of the model's meshes; what it hands out lives as
        // long as the model, which self holds.
        unsafe {
            kp_mesh(
                self.model,
                i,
                &mut vert,
                &mut nvert,
                &mut face,
                &mut nface,
                scale.as_mut_ptr(),
                pos.as_mut_ptr(),
                quat.as_mut_ptr(),
                &mut file,
            );
            RawMesh {
                vert: std::slice::from_raw_parts(vert, nvert as usize * 3),
                face: std::slice::from_raw_parts(face, nface as usize * 3),
                scale,
                pos,
                quat,
                file: (!file.is_null()).then(|| CStr::from_ptr(file).to_string_lossy().into_owned()),
            }
        }
    }

    /// Mesh @i's points and triangles, little-endian: how many of each (u32,
    /// u32), the points (three f32 each), the triangles (three u32 each).
    pub fn mesh(&self, i: usize) -> Option<Vec<u8>> {
        let i = c_int::try_from(i).ok().filter(|i| *i < self.count(MESH))?;
        let m = self.raw_mesh(i);
        let mut out = Vec::with_capacity(8 + 4 * (m.vert.len() + m.face.len()));
        out.extend(((m.vert.len() / 3) as u32).to_le_bytes());
        out.extend(((m.face.len() / 3) as u32).to_le_bytes());
        out.extend(m.vert.iter().flat_map(|v| v.to_le_bytes()));
        out.extend(m.face.iter().flat_map(|f| f.to_le_bytes()));
        Some(out)
    }

    /// The pulses on servo @part's wire last @high_ns from the emulated time
    /// @at_ns on; 0, there are none, and it stays where it was sent.
    pub fn pulse(&mut self, part: &str, at_ns: u64, high_ns: u64) {
        self.run_to(at_ns);
        let Some(i) = self.servos.iter().position(|s| s.part == part) else { return };
        if high_ns == 0 {
            return;
        }
        let angle = self.servos[i].angle(high_ns);
        let first = self.servos[i].pulse_ns.replace(high_ns).is_none();
        // SAFETY: a servo's actuator is one of the model's, on a hinge.
        unsafe {
            kp_ctrl(self.data, self.servos[i].actuator, angle);
            if first {
                // Where someone left it before it had power, nobody knows:
                // where it is first sent.
                kp_place(self.model, self.data, self.servos[i].actuator, angle);
                mj_forward(self.model, self.data);
            }
        }
    }

    /// GPIO @pin is high @high of the time from the emulated time @at_ns on
    /// (None, from now), in periods of @period_ns; 0, it is still.
    pub fn input(&mut self, pin: u8, at_ns: Option<u64>, high: f64, period_ns: u64) {
        if let Some(ns) = at_ns {
            self.run_to(ns);
        }
        self.inputs.insert(pin, motor::Input { high, period_ns });
    }

    /// Whether J3 has its 5 V: without them no motor nor servo pushes.
    pub fn power(&mut self, on: bool) {
        self.power = on;
    }

    /// What the sensors see now.
    pub fn senses(&self) -> Senses {
        let eyes = self.eyes.iter().map(|(e, site)| (e.gpio, self.eye(*site))).collect();
        Senses {
            eyes,
            ranges: self.rangers.iter().map(|(_, site)| self.range(*site)).collect(),
            five_volts_ma: (self.taken.now * 50.0).round() as u32 * 20,
        }
    }

    /// From @site, along each of @ways off its axis, by x and y: how far what
    /// is there is, how light it is, and how squarely it is seen.
    fn look(&self, site: c_int, ways: &[(f64, f64)]) -> Vec<Option<(f64, f64, f64)>> {
        let to: Vec<[f64; 3]> = ways.iter().map(|(x, y)| [*x, *y, 1.0]).collect();
        let mut seen = vec![[0.0; 3]; ways.len()];
        // SAFETY: a site of this model, three numbers for each way, and room for as many.
        unsafe {
            kp_look(self.model, self.data, site, to.len() as c_int, to.as_ptr().cast(), seen.as_mut_ptr().cast())
        };
        seen.into_iter().map(|[far, light, facing]| (far >= 0.0).then_some((far, light, facing))).collect()
    }

    /// A reflectance eye: black under it, or nothing, is a high voltage.
    fn eye(&self, site: c_int) -> u32 {
        let spot = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|k| k * EYE_SPOT);
        let ways: Vec<_> =
            spot.iter().flat_map(|x| spot.map(|y| (*x, y))).filter(|(x, y)| x.hypot(*y) <= EYE_SPOT).collect();
        let seen = self.look(site, &ways).into_iter().flatten();
        let back: f64 = seen.map(|(far, light, _)| light * (EYE_NEAR / far.max(EYE_NEAR)).powi(2)).sum();
        (EYE_MV * (1.0 - EYE_WHITE * back / ways.len() as f64)).round() as u32
    }

    /// A time of flight sensor: what sends most light back, of all in its cone.
    fn range(&self, site: c_int) -> Option<u16> {
        let ring = |r: f64, n: usize| {
            (0..n).map(move |i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                (r * a.cos(), r * a.sin())
            })
        };
        let ways: Vec<_> = ring(0.0, 1)
            .chain(ring(RANGE_CONE * 0.35, 6))
            .chain(ring(RANGE_CONE * 0.7, 10))
            .chain(ring(RANGE_CONE, 14))
            .collect();
        let hits: Vec<(f64, f64)> = self
            .look(site, &ways)
            .into_iter()
            .flatten()
            .map(|(far, light, facing)| (far, light * facing / far.max(0.01).powi(2)))
            .collect();
        // All at about one distance add up: 1.5 cm to each side of it.
        let near = |at: f64| hits.iter().filter(move |(far, _)| (far - at).abs() < 0.015);
        let light = |at: f64| near(at).map(|(_, l)| l).sum::<f64>();
        let best = hits.iter().map(|(far, _)| *far).max_by(|a, b| light(*a).total_cmp(&light(*b)))?;
        let all = light(best);
        let far = near(best).map(|(far, l)| far * l).sum::<f64>() / all;
        (all >= RANGE_LEAST && far <= RANGE_FAR).then(|| (far * 1000.0).round() as u16)
    }

    /// Each motor's push for the next step, and each servo's.
    fn push(&mut self) {
        let now = self.at_ns();
        for m in &mut self.motors {
            let input = |g: u8| self.inputs.get(&g).copied().unwrap_or_default();
            // SAFETY: a motor's actuator is one of the model's, on a hinge.
            let speed = unsafe { kp_speed(self.model, self.data, m.actuator) };
            m.does = if self.power && input(m.on.awake).high > 0.5 {
                motor::drive(input(m.on.inputs[0]), input(m.on.inputs[1]), speed)
            } else {
                motor::Does::default()
            };
            unsafe { kp_ctrl(self.data, m.actuator, m.does.torque()) };
        }
        for s in &self.servos {
            if let Some(smart) = &s.smart {
                let (mut angle, mut force) = (0.0, 0.0);
                // SAFETY: a servo's actuator is one of the model's, on a hinge.
                unsafe {
                    kp_servo(self.model, self.data, s.actuator, &mut angle, &mut force);
                    let speed = kp_speed(self.model, self.data, s.actuator);
                    let mut smart = lock(smart);
                    smart.power(self.power);
                    smart.scene_at(now);
                    kp_ctrl(self.data, s.actuator, smart.step(angle, speed, self.step_ns));
                }
                continue;
            }
            let Some(ns) = s.pulse_ns else { continue };
            let (mut to, mut force) = (s.angle(ns), 0.0);
            if !self.power {
                // Limp: it wants to be where it is.
                unsafe { kp_servo(self.model, self.data, s.actuator, &mut to, &mut force) };
            }
            unsafe { kp_ctrl(self.data, s.actuator, to) };
        }
    }

    /// On to the emulated time @ns, and no further: how fast the computer
    /// emulates does not change what happens.
    pub fn run_to(&mut self, ns: u64) {
        let at = match self.at_ns {
            Some(at) if ns + RESET_NS > at && ns <= at + MOST_NS => at,
            // The first time heard, a reset, or a jump: from here on.
            _ => {
                self.at_ns = Some(ns);
                self.heed.clock_from(ns);
                return;
            }
        };
        let steps = ns.saturating_sub(at) / self.step_ns;
        for _ in 0..steps {
            self.push();
            // SAFETY: the grab's body was checked as it was taken.
            unsafe {
                if let Some(g) = &self.grab {
                    kp_let_go(self.model, self.data);
                    kp_pull(
                        self.model,
                        self.data,
                        g.body as c_int,
                        g.at.as_ptr(),
                        g.to.as_ptr(),
                        self.held.as_ptr(),
                        HAND_N,
                    );
                }
                if !self.clear.is_null() {
                    kp_clear(self.clear, self.model, self.data);
                }
                kp_step(self.model, self.data);
                if !self.clear.is_null() {
                    kp_cleared(self.clear, self.model, self.data);
                }
            }
            self.see();
            self.at_ns = Some(self.at_ns() + self.step_ns);
            self.heed_touches();
            self.hear_knocks();
        }
    }

    /// A hand takes something, moves it, or lets go. False: there is no such
    /// thing, or the place is not a place.
    pub fn grab(&mut self, g: Option<Grab>) -> bool {
        if let Some(g) = &g {
            let real = g.at.iter().chain(&g.to).all(|v| v.is_finite());
            if g.body == 0 || g.body >= self.count(BODY) as usize || !real {
                return false;
            }
        }
        if let Some(g) = g.filter(|g| self.grab.is_none_or(|was| was.body != g.body)) {
            self.held = self.pose(g.body as c_int).1;
        }
        self.heed_hand(g.as_ref().map(|g| g.body as c_int));
        self.grab = g;
        unsafe { kp_let_go(self.model, self.data) };
        true
    }

    /// The loose body called @name put there at once, still and as it stood when
    /// the scene started, turned by @turn (radians, seen from above). Without a
    /// height, the one it started at. False: there is none, or it is not loose.
    pub fn put(&mut self, name: &str, at: [f64; 2], z: Option<f64>, turn: f64) -> bool {
        let Some(i) = (1..self.count(BODY)).find(|i| self.name(BODY, *i).as_deref() == Some(name)) else {
            return false;
        };
        let (pos, [w, x, y, z0]) = self.starts[i as usize];
        let (s, c) = (turn / 2.0).sin_cos();
        // The turn about up, after how it stood.
        let quat = [c * w - s * z0, c * x - s * y, c * y + s * x, c * z0 + s * w];
        let pos = [at[0], at[1], z.unwrap_or(pos[2])];
        // SAFETY: a body of this model, and the numbers it reads.
        let put = pos.iter().all(|v| v.is_finite())
            && unsafe { kp_put(self.model, self.data, i, pos.as_ptr(), quat.as_ptr()) } != 0;
        if put {
            self.heed_put(name, pos);
        }
        put
    }

    /// Everything back where the scene puts it, the servos where they are
    /// being sent.
    pub fn reset(&mut self) {
        self.grab = None;
        unsafe { mj_resetData(self.model, self.data) };
        for s in &self.servos {
            if let Some(to) = s.sent() {
                unsafe {
                    if s.smart.is_none() {
                        kp_ctrl(self.data, s.actuator, to);
                    }
                    kp_place(self.model, self.data, s.actuator, to);
                }
            }
        }
        unsafe { mj_forward(self.model, self.data) };
        self.heed = news::Heed::of(self);
        self.watch();
    }

    /// Everything as the scene starts, for a Kode Dot that starts too: no
    /// servo has been sent anywhere yet.
    pub fn restart(&mut self) {
        for s in &mut self.servos {
            s.pulse_ns = None;
            // The 5 V go and come back: a smart one forgets but what it keeps.
            if let Some(s) = &s.smart {
                lock(s).power(false);
                lock(s).power(true);
            }
        }
        self.inputs.clear();
        self.reset();
    }

    /// The emulated time it has reached.
    pub fn at_ns(&self) -> u64 {
        self.at_ns.unwrap_or(0)
    }

    /// What [`World::state`] says has happened, is counted from now on.
    pub fn watch(&mut self) {
        self.servos.iter_mut().for_each(|s| s.seen = Seen::default());
        for m in &mut self.motors {
            (m.most_amps, m.fastest, m.stalled_ns) = (0.0, 0.0, 0);
        }
        self.taken = Taken { now: self.taken.now, ..Taken::default() };
        self.from = (0..self.count(BODY)).map(|i| self.pose(i)).collect();
        self.heed_from_here();
    }

    fn see(&mut self) {
        let mut taken = 0.0;
        for m in &mut self.motors {
            // SAFETY: a motor's actuator is one of the model's, on a hinge.
            let speed = unsafe { kp_speed(self.model, self.data, m.actuator) };
            m.most_amps = m.most_amps.max(m.does.amps.abs());
            m.fastest = m.fastest.max(speed.abs());
            if m.does.amps.abs() >= 0.98 * motor::LIMIT_A && speed.abs() < 0.5 {
                m.stalled_ns += self.step_ns;
            }
            taken += m.does.supply;
        }
        for s in &mut self.servos {
            if let Some(s) = &s.smart {
                taken += lock(s).supply();
            }
            let Some(sent) = s.sent() else { continue };
            let most = s.most();
            let (mut angle, mut force) = (0.0, 0.0);
            // SAFETY: a servo's actuator is one of the model's, on a hinge.
            unsafe { kp_servo(self.model, self.data, s.actuator, &mut angle, &mut force) };
            wider(&mut s.seen.sent, sent);
            wider(&mut s.seen.angle, angle);
            if self.power && s.smart.is_none() {
                let turning = (unsafe { kp_speed(self.model, self.data, s.actuator) }.abs() / 2.0).min(1.0);
                let hard = if most > 0.0 { (force.abs() / most).min(1.0) } else { 0.0 };
                taken += SERVO_A.0 + SERVO_A.1 * turning + SERVO_A.2 * hard;
            }
            s.seen.torque = s.seen.torque.max(force.abs());
            if most > 0.0 && force.abs() >= 0.98 * most && (sent - angle).abs() > AWAY {
                s.seen.overcome_ns += self.step_ns;
            }
        }
        let t = &mut self.taken;
        t.now = taken;
        t.most = t.most.max(taken);
        t.all += taken * self.step_ns as f64;
        t.over += self.step_ns;
        t.too_much_ns += if taken > BUDGET_A { self.step_ns } else { 0 };
    }

    fn pose(&self, i: c_int) -> ([f64; 3], [f64; 4]) {
        let (mut pos, mut quat) = ([0.0; 3], [0.0; 4]);
        // SAFETY: @i is one of the model's bodies, and there is room for both.
        unsafe { kp_pose(self.data, i, pos.as_mut_ptr(), quat.as_mut_ptr()) };
        (pos, quat)
    }

    /// The names a person knows a body by: its own, or body3.
    fn body_name(&self, i: c_int) -> String {
        self.name(BODY, i).unwrap_or_else(|| format!("body{i}"))
    }

    /// Where everything is and what it has done since [`World::watch`], to
    /// read and to check: millimetres (z up) and degrees.
    ///
    /// A body: `at_mm`, `moved_mm` (how far from where it was), `tilt_deg` (how
    /// far it leans from how it stood), `design_tilt_deg` (the same, from how the
    /// scene has it: something already crooked by then is seen), and what it `touches` (the bodies, and
    /// the shapes fixed to the table by their names). A servo: where it was
    /// `sent_deg`, its `angle_deg`, its torque, and each of them over all this time.
    /// A motor: its `rpm`, its coil's current and its torque. What both take
    /// from J3's 5 V, estimated; a line sensor's eyes, and a distance sensor's mm.
    /// `nearest`: how far each two things are now, and were at the least.
    pub fn state(&self) -> Value {
        let mut touches: Vec<Vec<String>> = vec![vec![]; self.count(BODY) as usize];
        for i in 0..unsafe { kp_touches(self.data) } {
            let (mut geom, mut body) = ([0; 2], [0; 2]);
            // SAFETY: one of its contacts, and room for two of each.
            unsafe { kp_touch(self.model, self.data, i, geom.as_mut_ptr(), body.as_mut_ptr()) };
            for (me, it) in [(0, 1), (1, 0)] {
                let what = match body[it] {
                    0 => self.name(GEOM, geom[it]).unwrap_or_else(|| "the table".into()),
                    b => self.body_name(b),
                };
                let mine = &mut touches[body[me] as usize];
                if body[me] != 0 && !mine.contains(&what) {
                    mine.push(what);
                }
            }
        }
        let mut bodies = serde_json::Map::new();
        for i in 1..self.count(BODY) {
            let ((pos, quat), (from, stood)) = (self.pose(i), self.from[i as usize]);
            let moved = pos.iter().zip(from).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
            // What pointed up as it stood, and how far from up it points now.
            let lean = |stood| {
                let up = turn(quat, turn(back(stood), [0.0, 0.0, 1.0]));
                round(up[2].clamp(-1.0, 1.0).acos().to_degrees())
            };
            bodies.insert(
                self.body_name(i),
                json!({
                    "at_mm": pos.map(|v| round(v * 1000.0)), "moved_mm": round(moved * 1000.0),
                    "tilt_deg": lean(stood), "design_tilt_deg": lean(self.starts[i as usize].1), "touches": touches[i as usize],
                }),
            );
        }
        let mut servos = serde_json::Map::new();
        for s in &self.servos {
            let (mut angle, mut force) = (0.0, 0.0);
            // SAFETY: a servo's actuator is one of the model's, on a hinge.
            unsafe { kp_servo(self.model, self.data, s.actuator, &mut angle, &mut force) };
            let over = |r: (f64, f64)| (r.0 <= r.1).then(|| [r.0, r.1].map(|v| round(v.to_degrees())));
            servos.insert(
                s.part.clone(),
                json!({
                    "sent_deg": s.sent().map(|to| round(to.to_degrees())),
                    "angle_deg": round(angle.to_degrees()), "torque_mNm": round(force * 1000.0),
                    "most_torque_mNm": (s.most() > 0.0).then(|| round(s.most() * 1000.0)),
                    "so_far": {
                        "sent_deg": over(s.seen.sent), "angle_deg": over(s.seen.angle),
                        "torque_mNm": round(s.seen.torque * 1000.0), "overcome_ms": s.seen.overcome_ns / 1_000_000,
                    },
                }),
            );
            if let Some(smart) = &s.smart {
                let (smart, said) = (lock(smart), &mut servos[&s.part]);
                said["id"] = json!(smart.id());
                said["current_mA"] = json!(round(smart.amps() * 1000.0));
                // It was held for too long and gave up: a new goal wakes it.
                said["overloaded"] = json!(smart.overloaded());
            }
        }
        let mut motors = serde_json::Map::new();
        let rpm = |v: f64| round(v * 60.0 / std::f64::consts::TAU);
        for m in &self.motors {
            // SAFETY: a motor's actuator is one of the model's, on a hinge.
            let speed = unsafe { kp_speed(self.model, self.data, m.actuator) };
            motors.insert(
                m.on.part.clone(),
                json!({
                    "rpm": rpm(speed), "current_mA": round(m.does.amps * 1000.0),
                    "torque_mNm": round(m.does.torque() * 1000.0),
                    "so_far": {
                        "rpm": rpm(m.fastest), "current_mA": round(m.most_amps * 1000.0),
                        "stalled_ms": m.stalled_ns / 1_000_000,
                    },
                }),
            );
        }
        let mut out = json!({"at_ms": self.at_ns() / 1_000_000, "bodies": bodies, "servos": servos});
        let smart = self.servos.iter().any(|s| s.smart.is_some());
        if !self.motors.is_empty() {
            out["motors"] = json!(motors);
        }
        if smart || !self.motors.is_empty() {
            let t = &self.taken;
            let average = if t.over > 0 { t.all / t.over as f64 } else { 0.0 };
            out["five_volts"] = json!({
                "on": self.power, "now_mA": round(t.now * 1000.0), "budget_mA": BUDGET_A * 1000.0,
                "so_far": {
                    "most_mA": round(t.most * 1000.0), "average_mA": round(average * 1000.0),
                    "over_budget_ms": t.too_much_ns / 1_000_000,
                },
            });
        }
        out["nearest"] = json!(self.nearest());
        let mut sensors = serde_json::Map::new();
        for (e, site) in &self.eyes {
            sensors.entry(e.part.clone()).or_insert_with(|| json!({}))[&e.pin] = json!(self.eye(*site));
        }
        for (part, site) in &self.rangers {
            sensors.insert(part.clone(), json!({"mm": self.range(*site)}));
        }
        if !sensors.is_empty() {
            out["sensors"] = json!(sensors);
        }
        out
    }

    /// The sensors, by their part's name, with no site to look from.
    pub fn blind(&self) -> Vec<String> {
        self.blind.clone()
    }

    /// The names of the actuators that no part drives: what they turn stays still.
    pub fn undriven(&self) -> Vec<String> {
        // Two on one joint (a CAD's motor and the servo that replaces it) are one.
        let driven: Vec<c_int> =
            self.servos.iter().map(|s| s.moves).chain(self.motors.iter().map(|m| m.moves)).collect();
        (0..self.count(ACTUATOR))
            .filter(|i| {
                let (mut moves, mut range) = (0, [0.0; 2]);
                let hinge = unsafe { kp_hinge(self.model, *i, &mut moves, range.as_mut_ptr()) } != 0;
                !(hinge && driven.contains(&moves))
            })
            .map(|i| self.name(ACTUATOR, i).unwrap_or_else(|| format!("actuator{i}")))
            .collect()
    }

    /// Where everything is, little-endian: the emulated time in ms (f64);
    /// each body's place and turn (w first) in the world, seven f32; each
    /// servo's angle sent, angle and torque, three f32; each motor's speed
    /// (rad/s) and current (A), two f32. After them, [`World::knocks`].
    pub fn poses(&self) -> Vec<u8> {
        let mut out = (self.at_ns() as f64 / 1e6).to_le_bytes().to_vec();
        let mut put = |v: f64| out.extend((v as f32).to_le_bytes());
        for i in 0..self.count(BODY) {
            let (mut pos, mut quat) = ([0.0; 3], [0.0; 4]);
            unsafe { kp_pose(self.data, i, pos.as_mut_ptr(), quat.as_mut_ptr()) };
            pos.into_iter().chain(quat).for_each(&mut put);
        }
        for s in &self.servos {
            let (mut angle, mut force) = (0.0, 0.0);
            unsafe { kp_servo(self.model, self.data, s.actuator, &mut angle, &mut force) };
            [s.sent().unwrap_or(angle), angle, force].into_iter().for_each(&mut put);
        }
        for m in &self.motors {
            // SAFETY: a motor's actuator is one of the model's, on a hinge.
            put(unsafe { kp_speed(self.model, self.data, m.actuator) });
            put(m.does.amps);
        }
        out
    }
}

fn lock(s: &Mutex<Smart>) -> MutexGuard<'_, Smart> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// To a hundredth: more is noise to whoever reads it.
fn round(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 {
        0.0 // and not -0
    } else {
        r
    }
}

/// @v turned by the quaternion @q (w first).
fn turn(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let [w, x, y, z] = q;
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [
        v[0] + w * t[0] + y * t[2] - z * t[1],
        v[1] + w * t[1] + z * t[0] - x * t[2],
        v[2] + w * t[2] + x * t[1] - y * t[0],
    ]
}

/// The turn that undoes @q.
fn back([w, x, y, z]: [f64; 4]) -> [f64; 4] {
    [w, -x, -y, -z]
}

struct RawMesh<'a> {
    vert: &'a [f32],
    face: &'a [c_int],
    scale: [f64; 3],
    pos: [f64; 3],
    quat: [f64; 4],
    file: Option<String>,
}

impl Drop for World {
    fn drop(&mut self) {
        // SAFETY: both are this world's own, made in open().
        unsafe {
            kp_clear_free(self.clear);
            mj_deleteData(self.data);
            mj_deleteModel(self.model);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn arm() -> World {
        let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/servo-arm/hardware/physics/scene.xml");
        World::open(&xml, &Wired { servos: vec!["servo-shoulder".into(), "servo-elbow".into()], ..Wired::default() })
            .unwrap()
    }

    fn follower() -> World {
        let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/line-follower/hardware/physics/scene.xml");
        World::open(&xml, &Wired { servos: vec!["servo".into()], ..Wired::default() }).unwrap()
    }

    fn tilt(w: &World, name: &str) -> f64 {
        w.state()["bodies"][name]["tilt_deg"].as_f64().unwrap()
    }

    fn body(w: &World, name: &str) -> usize {
        w.scene()["bodies"].as_array().unwrap().iter().position(|b| b["name"] == name).unwrap()
    }

    /// Body @i's place, out of the poses a page gets.
    fn at(w: &World, i: usize) -> [f32; 3] {
        let p = w.poses();
        [0, 1, 2].map(|k| f32::from_le_bytes(p[8 + 28 * i + 4 * k..][..4].try_into().unwrap()))
    }

    fn servo(w: &World, i: usize) -> [f32; 3] {
        let p = w.poses();
        let from = 8 + 28 * w.count(BODY) as usize + 12 * i;
        [0, 1, 2].map(|k| f32::from_le_bytes(p[from + 4 * k..][..4].try_into().unwrap()))
    }

    fn run(w: &mut World, from_ms: u64, ms: u64) {
        for t in (from_ms..=from_ms + ms).step_by(5) {
            w.run_to(t * MS);
        }
    }

    /// Two smart servos of one bus, each with an arm 10 cm long that points
    /// away from it, level: one with 200 g at its end, the other with 2 kg,
    /// more than it can hold at 5 V.
    #[test]
    fn smart_servos_lift_what_they_can_and_say_how_hard_it_is() {
        let arm = |id: &str, y: f64, kg: f64| {
            format!(
                r#"<body name="{id}-arm" pos="0 {y} .3"><joint name="{id}" axis="0 -1 0" armature="{}" frictionloss="{}" damping="{}"/>
                   <geom type="capsule" fromto="0 0 0 .1 0 0" size=".005" mass=".01"/><geom pos=".1 0 0" size=".02" mass="{kg}"/></body>"#,
                smart::ARMATURE,
                smart::RUBS,
                smart::DAMPS
            )
        };
        let xml = format!(
            r#"<mujoco><option timestep="0.0005" integrator="implicitfast"/><worldbody>{}{}</worldbody>
               <actuator><motor name="near" joint="near"/><motor name="far" joint="far"/></actuator></mujoco>"#,
            arm("near", 0.0, 0.2),
            arm("far", 0.2, 2.0)
        );
        let file = std::env::temp_dir().join(format!("kode-emu-smart-{}.xml", std::process::id()));
        std::fs::write(&file, xml).unwrap();
        let all: Vec<_> = [1, 2].map(|id| Arc::new(Mutex::new(Smart::new(id)))).into();
        let mut bus = Bus::new(all.clone());
        let smart = vec![("near".to_string(), all[0].clone()), ("far".to_string(), all[1].clone())];
        let mut w = World::open(&file, &Wired { smart, ..Wired::default() }).unwrap();
        std::fs::remove_file(&file).unwrap();
        run(&mut w, 0, 5);
        // SYNC WRITE of a goal to both: 30 degrees up, 341 steps from the middle.
        let to = (2048 + 341_u16).to_le_bytes();
        let mut p = vec![0xFF, 0xFF, 0xFE, 10, 0x83, 42, 2, 1, to[0], to[1], 2, to[0], to[1]];
        p.push(!p[2..].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert!(bus.hear(&p, 5 * MS, None).is_empty());
        run(&mut w, 5, 1500);
        let s = w.state();
        let (near, far) = (&s["servos"]["near"], &s["servos"]["far"]);
        assert!((near["angle_deg"].as_f64().unwrap() - 30.0).abs() < 4.0, "{near}");
        // What holds 200 g at 10 cm, 30 degrees up.
        assert!((near["torque_mNm"].as_f64().unwrap() - 174.0).abs() < 60.0, "{near}");
        assert!(far["angle_deg"].as_f64().unwrap() < 0.0, "{far}");
        assert!(far["so_far"]["overcome_ms"].as_f64().unwrap() > 500.0, "{far}");
        let five = &s["five_volts"];
        assert!(five["so_far"]["most_mA"].as_f64().unwrap() > 1500.0, "{five}");
        // Asked, it says where it is by the table.
        let r = bus.hear(&[0xFF, 0xFF, 1, 4, 2, 56, 2, 0xBE], w.at_ns(), None);
        let at = f64::from(u16::from_le_bytes([r[5], r[6]])) - 2048.0;
        assert!((at * 360.0 / 4096.0 - near["angle_deg"].as_f64().unwrap()).abs() < 0.2, "{r:x?}");
        // With no 5 V it is limp, and forgets where it was going.
        w.power(false);
        run(&mut w, 1505, 1500);
        let s = w.state();
        assert!(
            s["servos"]["near"]["angle_deg"].as_f64().unwrap() < 0.0 && s["servos"]["near"]["sent_deg"].is_null(),
            "{s}"
        );
    }

    #[test]
    fn a_servo_goes_where_its_pulse_says() {
        let mut w = arm();
        w.pulse("servo-shoulder", 0, 1_500_000);
        w.pulse("servo-elbow", 0, 1_500_000);
        run(&mut w, 0, 100);
        w.pulse("servo-elbow", 100 * MS, 1_750_000); // half of the way to 90 degrees
        run(&mut w, 100, 600);
        let [sent, is, _] = servo(&w, 1);
        assert!((sent.to_degrees() - 45.0).abs() < 0.1, "{sent}");
        assert!((is.to_degrees() - 45.0).abs() < 3.0, "sent to 45, it is at {}", is.to_degrees());
    }

    #[test]
    fn the_same_pulses_do_the_same_however_the_clock_comes() {
        let end = |every: u64| {
            let mut w = arm();
            w.pulse("servo-shoulder", 0, 1_500_000);
            w.pulse("servo-elbow", 0, 1_500_000);
            for t in (0..=400).step_by(every as usize) {
                w.run_to(t * MS);
            }
            w.pulse("servo-shoulder", 400 * MS, 1_900_000);
            for t in (400..=800).step_by(every as usize) {
                w.run_to(t * MS);
            }
            w.poses()
        };
        assert_eq!(end(1), end(100));
    }

    #[test]
    fn a_hand_lifts_a_cube_and_a_reset_puts_it_back() {
        let mut w = arm();
        let cube = body(&w, "cube3");
        run(&mut w, 0, 200);
        let was = at(&w, cube);
        let to = [was[0] as f64, was[1] as f64, 0.12];
        assert!(w.grab(Some(Grab { body: cube, at: [0.0; 3], to })));
        run(&mut w, 200, 1000);
        assert!((at(&w, cube)[2] - 0.12).abs() < 0.02, "{:?}", at(&w, cube));
        w.grab(None);
        run(&mut w, 1200, 1000);
        assert!(at(&w, cube)[2] < 0.06, "let go, it falls: {:?}", at(&w, cube));
        w.reset();
        let back = at(&w, cube);
        assert!((back[2] - 0.0375).abs() < 1e-3, "{back:?}");
    }

    #[test]
    fn the_line_follower_s_line_has_no_steps() {
        let w = follower();
        let scene = w.scene();
        let tape: Vec<([f64; 2], [f64; 2])> = scene["geoms"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["size"][1] == 0.0075 && g["group"] == 1)
            .map(|g| {
                let n = |k: &str, i: usize| g[k][i].as_f64().unwrap();
                let turn = 2.0 * n("quat", 3).atan2(n("quat", 0));
                let half = n("size", 0) - 0.0008;
                let end = |s: f64| [n("pos", 0) + s * half * turn.cos(), n("pos", 1) + s * half * turn.sin()];
                (end(-1.0), end(1.0))
            })
            .collect();
        assert!(tape.len() > 100, "{}", tape.len());
        for (a, b) in tape.iter().zip(tape.iter().cycle().skip(1)) {
            let gap = (a.1[0] - b.0[0]).hypot(a.1[1] - b.0[1]);
            assert!(gap < 1e-4, "{gap} m from {:?} to {:?}", a.1, b.0);
        }
    }

    #[test]
    fn a_hand_carries_a_robot_without_tipping_it() {
        let mut w = follower();
        let robot = body(&w, "robot");
        run(&mut w, 0, 300);
        let [x, y, _] = at(&w, robot).map(f64::from);
        // By a corner of the top, dragged sideways and up a little.
        let mut lean = 0.0f64;
        for (i, z) in [0.10, 0.13, 0.16, 0.16, 0.16].into_iter().enumerate() {
            let to = [x + 0.04 * i as f64, y + 0.03 * i as f64, z];
            assert!(w.grab(Some(Grab { body: robot, at: [-0.04, 0.02, 0.09], to })));
            run(&mut w, 300 + 200 * i as u64, 200);
            lean = lean.max(tilt(&w, "robot"));
        }
        assert!(at(&w, robot)[2] > 0.05, "it is lifted: {:?}", at(&w, robot));
        assert!(lean < 15.0, "it leaned {lean} degrees in the hand");
        w.grab(None);
        run(&mut w, 1300, 1000);
        assert!(tilt(&w, "robot") < 2.0, "it stands on its wheels: {}", tilt(&w, "robot"));
    }

    #[test]
    fn what_happens_is_told_and_how_near_things_come() {
        let mut w = follower();
        let mut told = vec![];
        let mut on = |w: &mut World, from: u64, for_ms: u64| {
            for ms in (from..=from + for_ms).step_by(5) {
                w.run_to(ms * MS);
                told.extend(w.news());
            }
        };
        on(&mut w, 0, 600);
        let [x, y, _] = at(&w, body(&w, "robot")).map(f64::from);
        // Clear of it; then put into the hand's way, and carried over to it.
        assert!(w.put("post", [x, y + 0.25], None, 0.5));
        assert!(!w.put("post", [f64::NAN, 0.0], None, 0.0) && !w.put("nothing", [0.0; 2], None, 0.0));
        w.watch();
        on(&mut w, 605, 400);
        assert!(told.iter().all(|t| t["is"] != "touch" || t["b"] != "post"), "{told:?}");
        let far = |w: &World| {
            let all = w.state()["nearest"].as_array().unwrap().clone();
            let it = all.iter().find(|n| n["between"] == json!(["robot", "post"])).unwrap().clone();
            (it["mm"].as_f64().unwrap(), it["closest_mm"].as_f64().unwrap())
        };
        let (now, least) = far(&w);
        assert!(now > 50.0 && (now - least).abs() < 1.0, "{now} {least}");
        let post = body(&w, "post");
        let z = at(&w, post)[2] as f64;
        let mut told = vec![];
        for i in 0..200u64 {
            let to = [x, y + 0.25 - 0.2 * (i as f64 / 100.0).min(1.0), z + 0.01];
            w.grab(Some(Grab { body: post, at: [0.0; 3], to }));
            w.run_to((1010 + 5 * i) * MS);
            told.extend(w.news());
        }
        let is = |k: &str| told.iter().find(|t| t["is"] == k);
        let touch = is("touch").expect("it knocks the robot");
        assert!(touch["speed_mm_s"].as_f64().unwrap() > 10.0, "{touch}");
        assert!(is("goes").is_some() && is("table").is_some(), "{told:?}");
        assert!(far(&w).1 < 1.0, "{:?}", far(&w));

        // The Kode Dot starts its app and counts from nothing again: what comes near is not missed.
        w.grab(None);
        assert!(w.put("post", [x, y + 0.25], None, 0.5));
        w.run_to(10 * MS);
        w.watch();
        assert!(w.put("post", [x, y + 0.15], None, 0.5));
        for ms in (10..200).step_by(5) {
            w.run_to(ms * MS);
            w.news();
        }
        assert!(far(&w).1 < least - 50.0, "{:?}", far(&w));
    }

    #[test]
    fn what_is_not_there_cannot_be_held() {
        let mut w = arm();
        let g = |body, z| Some(Grab { body, at: [0.0; 3], to: [0.0, 0.0, z] });
        assert!(!w.grab(g(0, 0.1)), "the table");
        assert!(!w.grab(g(999, 0.1)));
        assert!(!w.grab(g(1, f64::NAN)));
    }

    #[test]
    fn a_hand_beats_a_servo_and_it_goes_back_when_let_go() {
        let mut w = arm();
        w.pulse("servo-shoulder", 0, 1_500_000);
        w.pulse("servo-elbow", 0, 1_500_000);
        run(&mut w, 0, 200);
        let forearm = body(&w, "forearm");
        let [x, y, z] = at(&w, forearm).map(f64::from);
        w.grab(Some(Grab { body: forearm, at: [0.0; 3], to: [x - 0.06, y, z - 0.03] }));
        run(&mut w, 200, 600);
        assert!(servo(&w, 0)[1].to_degrees().abs() > 10.0, "{:?}", servo(&w, 0));
        w.grab(None);
        run(&mut w, 800, 800);
        assert!(servo(&w, 0)[1].to_degrees().abs() < 4.0, "{:?}", servo(&w, 0));
    }

    #[test]
    fn a_restart_brings_the_tower_back_even_from_under_the_arm() {
        let mut w = arm();
        let start = w.poses();
        // It lies down where the tower stands, as the app leaves it.
        w.pulse("servo-shoulder", 0, 1_970_000);
        w.pulse("servo-elbow", 0, 1_630_000);
        run(&mut w, 0, 1000);
        // Watched from now on it has not leaned, and it is not as the scene has it.
        w.watch();
        let arm = &w.state()["bodies"]["forearm"];
        assert_eq!(arm["tilt_deg"], 0.0, "{arm}");
        assert!(arm["design_tilt_deg"].as_f64().unwrap() > 45.0, "{arm}");
        w.restart();
        assert_eq!(w.poses()[8..], start[8..]);
        assert!(w.servos.iter().all(|s| s.pulse_ns.is_none()));
    }

    #[test]
    fn a_reset_clock_or_a_jump_does_not_run_the_physics_through_it() {
        let mut w = arm();
        run(&mut w, 0, 100);
        w.run_to(3_600_000 * MS);
        assert_eq!(w.at_ns(), 3_600_000 * MS);
        w.run_to(0);
        assert_eq!(w.at_ns(), 0);
    }

    #[test]
    fn an_eye_sees_the_floor_and_not_the_board_it_is_on() {
        // Its board, black, is a body of its own fixed to the robot, and the eye is right on its face.
        let xml = r#"<mujoco><worldbody>
          <geom type="plane" size="1 1 .1" rgba="1 1 1 1"/>
          <body name="robot" pos="0 0 .005"><freejoint/>
            <geom type="box" pos=".1 0 .01" size=".01 .01 .015" mass=".1"/>
            <geom type="box" pos="-.1 0 .01" size=".01 .01 .015" mass=".1"/>
            <body name="board"><geom type="box" pos="0 0 .001" size=".02 .02 .001" rgba="0 0 0 1" mass=".001"/></body>
            <site name="line:OUT1" quat="0 1 0 0"/>
          </body></worldbody></mujoco>"#;
        let file = std::env::temp_dir().join(format!("kode-physics-eye-{}.xml", std::process::id()));
        std::fs::write(&file, xml).unwrap();
        let eye = Eye { part: "line".into(), pin: "OUT1".into(), gpio: 16 };
        let w = World::open(&file, &Wired { eyes: vec![eye], ..Wired::default() });
        let _ = std::fs::remove_file(&file);
        let seen = w.unwrap().senses().eyes[0].1;
        assert!(seen < 1000, "white floor: {seen} mV");
    }

    #[test]
    fn a_distance_sensor_s_cone_takes_the_table_in_unless_it_looks_up() {
        // As docs/MAKING.md tells it.
        let sees = |up: f64| {
            let (c, s) = (up.to_radians().cos(), up.to_radians().sin());
            // Its z, where it looks, along x and @up degrees over it.
            let xml = format!(
                r#"<mujoco><worldbody><geom type="plane" size="2 2 .1" rgba=".8 .8 .8 1"/>
                <body name="stand" pos="0 0 .022"><geom type="sphere" size=".001" pos="0 0 .2" mass=".1"/>
                <site name="eye" xyaxes="0 1 0 {} 0 {c}"/></body></worldbody></mujoco>"#,
                -s
            );
            let file = std::env::temp_dir().join(format!("kode-physics-cone-{}-{up}.xml", std::process::id()));
            std::fs::write(&file, xml).unwrap();
            let w = World::open(&file, &Wired { rangers: vec!["eye".into()], ..Wired::default() });
            let _ = std::fs::remove_file(&file);
            w.unwrap().senses().ranges[0]
        };
        assert!(sees(0.0).is_some_and(|mm| (85..115).contains(&mm)), "level: {:?}", sees(0.0));
        assert_eq!((sees(15.0), sees(20.0)), (None, None));
    }

    #[test]
    fn a_scene_that_is_wrong_says_so() {
        let e = World::open(Path::new("/no/such/scene.xml"), &Wired::default()).err().unwrap();
        assert!(e.contains("/no/such/scene.xml"), "{e}");
    }

    #[test]
    fn the_kode_dot_is_beside_it_and_in_the_way() {
        let mut w = arm();
        let dot = w.scene()["dot"].clone();
        let (x, y) = (dot[0].as_f64().unwrap(), dot[1].as_f64().unwrap());
        assert!((0.07..0.12).contains(&x), "right of the arm, near it: {x}");
        // A cube let go over its screen rests on it.
        let cube = body(&w, "cube3");
        w.grab(Some(Grab { body: cube, at: [0.0; 3], to: [x, y, 0.05] }));
        run(&mut w, 0, 1500);
        w.grab(None);
        run(&mut w, 1500, 800);
        let z = at(&w, cube)[2];
        assert!((z - 0.029).abs() < 0.002, "{z}");
    }

    #[test]
    fn it_says_what_has_happened_in_a_person_s_units() {
        let mut w = arm();
        w.pulse("servo-shoulder", 0, 1_500_000);
        w.pulse("servo-elbow", 0, 1_500_000);
        run(&mut w, 0, 200);
        let s = w.state();
        assert_eq!(s["servos"]["servo-elbow"]["sent_deg"], 0.0);
        assert!(s["bodies"]["cube1"]["moved_mm"].as_f64().unwrap() < 1.0, "it sits down: {s}");
        let on = s["bodies"]["cube2"]["touches"].as_array().unwrap();
        assert!(on.contains(&json!("cube1")) && on.contains(&json!("cube3")), "{s}");
        assert_eq!(s["bodies"]["cube1"]["touches"][0], "table", "{s}");
        // Into the tower: it leans over and comes down.
        w.watch();
        w.pulse("servo-shoulder", 200 * MS, 1_970_000);
        w.pulse("servo-elbow", 200 * MS, 1_630_000);
        run(&mut w, 200, 1500);
        let s = w.state();
        assert!(s["bodies"]["cube3"]["moved_mm"].as_f64().unwrap() > 15.0, "{s}");
        assert_eq!(s["servos"]["servo-shoulder"]["so_far"]["sent_deg"], json!([84.6, 84.6]), "{s}");
        assert!(w.undriven().is_empty(), "{:?}", w.undriven());
    }

    #[test]
    fn a_servo_held_back_is_said_to_be_overcome() {
        let mut w = arm();
        w.pulse("servo-shoulder", 0, 1_500_000);
        w.pulse("servo-elbow", 0, 1_500_000);
        run(&mut w, 0, 200);
        assert_eq!(w.state()["servos"]["servo-shoulder"]["so_far"]["overcome_ms"], 0);
        let forearm = body(&w, "forearm");
        let [x, y, z] = at(&w, forearm).map(f64::from);
        w.grab(Some(Grab { body: forearm, at: [0.0; 3], to: [x - 0.06, y, z - 0.03] }));
        run(&mut w, 200, 600);
        let s = w.state();
        assert!(s["servos"]["servo-shoulder"]["so_far"]["overcome_ms"].as_u64().unwrap() > 100, "{s}");
    }

    #[test]
    fn a_turn_and_back_is_none() {
        let q = [0.5, 0.5, 0.5, 0.5]; // x to y to z
        assert_eq!(turn(q, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
        assert_eq!(turn(back(q), turn(q, [1.0, 2.0, 3.0])), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_scene_says_how_its_bodies_turn() {
        let w = arm();
        let scene = w.scene();
        let hinges: Vec<_> = scene["bodies"].as_array().unwrap().iter().filter(|b| !b["joint"].is_null()).collect();
        assert_eq!(hinges.len(), 2, "{hinges:?}");
        for b in hinges {
            let j = &b["joint"];
            assert_eq!(j["slides"], false);
            assert_eq!(j["axis"].as_array().unwrap().len(), 3);
            assert!(j["range"][0].as_f64().unwrap() < j["range"][1].as_f64().unwrap(), "{j}");
        }
    }

    #[test]
    fn what_stands_on_a_turntable_stays_where_it_is() {
        let dir = std::env::temp_dir().join(format!("kode-physics-turns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A figure 34 mm from the middle, @turns a minute: how far it goes in 4 s.
        let goes = |friction: f64, turns: f64| {
            let speed = turns * std::f64::consts::TAU / 60.;
            let xml = format!(
                r#"<mujoco><option timestep="0.0005" integrator="implicitfast" cone="elliptic"/>
                <default><geom friction="{friction} .005 .0001"/></default>
                <worldbody><body name="plate" pos="0 0 .03"><joint name="j" axis="0 0 1" damping="1"/>
                <geom type="cylinder" size=".1 .002" mass=".05"/></body>
                <body name="figure" pos=".034 0 .0325"><freejoint/><geom type="box" size=".008 .008 .015" pos="0 0 .015" mass=".02"/></body>
                </worldbody><actuator><velocity name="v" joint="j" kv="5" ctrlrange="{0} {1}"/></actuator>
                <keyframe><key ctrl="{0}"/></keyframe></mujoco>"#,
                speed * 1.2,
                speed * 1.2 + 1e-6,
            );
            std::fs::write(dir.join("s.xml"), xml).unwrap();
            let mut w = World::open(&dir.join("s.xml"), &Wired::default()).unwrap();
            let i = body(&w, "figure");
            let far = |w: &World| f64::from(at(w, i)[0]).hypot(f64::from(at(w, i)[1])) * 1000.;
            run(&mut w, 0, 1000);
            let from = far(&w);
            run(&mut w, 1000, 4000);
            (from, far(&w) - from)
        };
        let (from, moved) = goes(1., 37.);
        assert!((from - 34.).abs() < 0.2 && moved.abs() < 0.1, "{from} {moved}");
        // Too fast for how little it grips, it goes.
        assert!(goes(0.1, 90.).0 > 45.);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn its_meshes_come_whole() {
        let w = arm();
        let scene = w.scene();
        let mut drawn = 0;
        for (i, m) in scene["meshes"].as_array().unwrap().iter().enumerate() {
            let b = w.mesh(i).unwrap();
            let n = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
            assert_eq!(b.len(), 8 + 12 * n(0) + 12 * n(4));
            // What only touches has its points in the XML, and no file.
            drawn += usize::from(m["file"].as_str().is_some_and(|f| f.ends_with(".stl")));
        }
        assert_eq!(drawn, 3);
        assert!(w.mesh(99_999).is_none());
    }

    #[test]
    fn a_hole_that_is_closed_to_touch_is_said() {
        let dir = std::env::temp_dir().join(format!("kode-physics-sunk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A frame of four bars, 10 by 10 with 4 by 4 free, and a post of 2 in it.
        let bars = [([-5., -5.], [5., -2.]), ([-5., 2.], [5., 5.]), ([-5., -2.], [-2., 2.]), ([2., -2.], [5., 2.])];
        let boxes = |all: &[([f32; 2], [f32; 2])], z: f32| {
            let mut stl = vec![0u8; 80];
            stl.extend((12 * all.len() as u32).to_le_bytes());
            for (a, b) in all {
                let at = |k: usize| [[a[0], b[0]][k & 1], [a[1], b[1]][k >> 1 & 1], [0., z][k >> 2]];
                for [p, q, r, s] in
                    [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5usize]]
                {
                    for t in [[p, q, r], [p, r, s]] {
                        stl.extend([0; 12]);
                        t.iter().flat_map(|k| at(*k)).for_each(|v| stl.extend((v * 0.001).to_le_bytes()));
                        stl.extend([0; 2]);
                    }
                }
            }
            stl
        };
        std::fs::write(dir.join("frame.stl"), boxes(&bars, 3.)).unwrap();
        std::fs::write(dir.join("post.stl"), boxes(&[([-1., -1.], [1., 1.])], 3.)).unwrap();
        let sunk = |touches: &str, x: f64| {
            let xml = format!(
                r#"<mujoco><asset><mesh name="frame" file="frame.stl"/><mesh name="post" file="post.stl"/></asset>
                <worldbody><body name="frame"><geom type="mesh" mesh="frame" {touches}/></body>
                <body name="post" pos="{x} 0 0"><joint name="lift" type="slide" axis="0 0 1" range="0 .02"/><geom type="mesh" mesh="post"/></body>
                </worldbody></mujoco>"#
            );
            std::fs::write(dir.join("s.xml"), xml).unwrap();
            World::open(&dir.join("s.xml"), &Wired::default()).unwrap().sunk()
        };
        // Its hull fills it.
        let [s] = &sunk("", 0.)[..] else { panic!() };
        assert_eq!((s.bodies.clone(), s.joint.clone()), (["frame".to_string(), "post".into()], None));
        assert!(s.deep > 0.0029 && s.at[0].abs() < 0.0011, "{s:?}");
        // It touches with nothing; and a post that is in the frame's bar in truth is not the shapes' doing.
        assert_eq!(sunk(r#"contype="0" conaffinity="0""#, 0.), vec![]);
        assert_eq!(sunk("", 0.0035), vec![]);
        // Nor are two thin walls gone well past each other, as a lid that is turned into its box: in the
        // middle of what they share there is neither.
        std::fs::write(dir.join("post.stl"), boxes(&[([-20., -1.], [20., 1.])], 1.)).unwrap();
        std::fs::write(dir.join("frame.stl"), boxes(&[([-1., -20.], [1., 20.])], 9.)).unwrap();
        assert_eq!(sunk("", 0.), vec![]);
        // What a joint takes into a hollow that is filled is said with where the joint is.
        std::fs::write(dir.join("frame.stl"), boxes(&bars, 3.)).unwrap();
        std::fs::write(dir.join("post.stl"), boxes(&[([-1., -1.], [1., 1.])], 3.)).unwrap();
        let [s] = &sunk(r#"pos="0 0 .01""#, 0.)[..] else { panic!() };
        let j = s.joint.as_ref().unwrap();
        assert!(j.joint == "lift" && j.slides && (j.at - 0.01).abs() < 0.002, "{s:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod bench {
    //! Where the table's time goes: `cargo test --release -p kode-physics bench -- --ignored --nocapture`.
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    #[ignore]
    fn robot() {
        let n: u64 = std::env::var("MS").ok().and_then(|s| s.parse().ok()).unwrap_or(4000);
        let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/line-follower/hardware/physics/scene.xml");
        let motor = |part: &str, a| OnBridge { part: part.into(), inputs: [a, a + 1], awake: 19 };
        let eye = |i: u8| Eye { part: "line-sensor".into(), pin: format!("OUT{i}"), gpio: 15 + i };
        let wired = Wired {
            servos: vec!["servo".into()],
            motors: vec![motor("tt-motor-left", 1), motor("tt-motor-right", 3)],
            eyes: vec![eye(1), eye(2), eye(3)],
            rangers: vec!["distance-sensor".into()],
            ..Wired::default()
        };
        let mut w = World::open(&xml, &wired).unwrap();
        w.power(true);
        w.run_to(0);
        for drive in [false, true] {
            if drive {
                for (pin, high) in [(19, 1.0), (1, 0.8), (3, 0.8)] {
                    w.input(pin, None, high, 50_000);
                }
            }
            let from = w.at_ns() / 1_000_000;
            let mut spent = [Duration::ZERO; 4];
            let mut same = 0;
            let mut last = None;
            for ms in from + 1..=from + n {
                let t = Instant::now();
                w.run_to(ms * 1_000_000);
                spent[0] += t.elapsed();
                let t = Instant::now();
                w.news();
                spent[1] += t.elapsed();
                let t = Instant::now();
                let s = w.senses();
                spent[2] += t.elapsed();
                same += u32::from(last.as_ref() == Some(&s));
                last = Some(s);
                if ms % 15 == 0 {
                    let t = Instant::now();
                    w.poses();
                    w.knocks();
                    spent[3] += t.elapsed();
                }
            }
            println!(
                "drive {drive}: step, news, senses, poses, % of real time: {:?} same {same}",
                spent.map(|s| (s.as_secs_f64() * 1e5 / n as f64).round() / 1.0)
            );
            println!("{:?} {:?}", last, w.pose(1));
        }
    }

    /// A cup and what rattles in it, each of many pieces: with clear.c they go
    /// the same way, to the last bit, as when MuJoCo looks at every pair.
    #[test]
    fn what_cannot_touch_yet_is_left_out_and_nothing_changes() {
        let ring = |r: f64, n: usize, size: &str| -> String {
            (0..n)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / n as f64;
                    format!(
                        r#"<geom type="box" size="{size}" pos="{} {} 0" euler="0 0 {}"/>"#,
                        r * a.cos(),
                        r * a.sin(),
                        a.to_degrees()
                    )
                })
                .collect()
        };
        let xml = std::env::temp_dir().join(format!("kode-clear-{}.xml", std::process::id()));
        std::fs::write(
            &xml,
            format!(
                r#"<mujoco><option timestep="0.0005" integrator="implicitfast" cone="elliptic"/><worldbody>
<geom type="plane" size="1 1 .1"/>
<body name="cup" pos="0 0 .03"><freejoint/>{}<geom type="box" size=".05 .05 .002" pos="0 0 -.022"/></body>
<body name="in" pos="0 0 .04"><freejoint/>{}<geom type="box" size=".012 .003 .003"/></body>
</worldbody></mujoco>"#,
                ring(0.045, 24, ".002 .007 .02"),
                ring(0.03, 16, ".003 .006 .008"),
            ),
        )
        .unwrap();
        let open = || World::open(&xml, &Wired::default()).unwrap();
        let (mut with, mut without) = (open(), open());
        let _ = std::fs::remove_file(&xml);
        assert!(!with.clear.is_null());
        // SAFETY: it is this world's own, and it does without from here on.
        unsafe { kp_clear_free(std::mem::replace(&mut without.clear, std::ptr::null_mut())) };
        let body =
            |w: &World, name: &str| (0..w.count(BODY)).find(|i| w.name(BODY, *i).as_deref() == Some(name)).unwrap();
        let (cup, inner) = (body(&with, "cup"), body(&with, "in"));
        let (mut left_out, mut touched) = (0, 0);
        for step in 1..8000u64 {
            for w in [&mut with, &mut without] {
                // SAFETY: bodies of its own scene.
                unsafe {
                    if step % 2000 == 1 {
                        let lean = 0.4 + step as f64 / 8000.;
                        kp_put(
                            w.model,
                            w.data,
                            cup,
                            [0., 0., 0.12].as_ptr(),
                            [lean.cos(), lean.sin(), 0., 0.].as_ptr(),
                        );
                        kp_put(
                            w.model,
                            w.data,
                            inner,
                            [0., 0., 0.12].as_ptr(),
                            [lean.cos(), lean.sin(), 0., 0.].as_ptr(),
                        );
                    }
                }
                w.run_to(step * 500_000);
            }
            for b in [cup, inner] {
                assert_eq!(with.pose(b), without.pose(b), "step {step}");
            }
            // SAFETY: as in run_to().
            unsafe {
                left_out += (kp_clear(with.clear, with.model, with.data) > 0) as u32;
                kp_cleared(with.clear, with.model, with.data);
                let (mut g, mut of) = ([0; 2], [0; 2]);
                touched += (0..kp_touches(without.data)).any(|i| {
                    kp_touch(without.model, without.data, i, g.as_mut_ptr(), of.as_mut_ptr());
                    of == [cup, inner]
                }) as u32;
            }
        }
        assert!(left_out > 300 && touched > 300, "left out in {left_out} steps, touching in {touched}");
    }
}
