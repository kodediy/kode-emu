//! A smart servo (Feetech's STS3215-C001: 7.4 V, geared 1 to 345), one of
//! several on a serial bus of one wire: what it answers, what it remembers,
//! and what its motor does with the 5 V it gets.
//!
//! Its registers, its packets and its figures at 6 and 7.4 V are those of the
//! maker's memory table, protocol manual and data sheet. At 5 V the maker says
//! nothing: that is worked out here from a coil and its back EMF fitted to
//! both voltages. How stiffly it holds, what turns inside it and how it rubs
//! are those of the SO-101 arm's model (TheRobotStudio, Apache-2.0).
//!
//! What it does not do: its D and I gains are kept and not used; it does not
//! warm up (it says 25 degrees always); and which way its position grows, seen
//! from its horn, has not been checked on a real one: here, as the joint's
//! angle does.
//!
//! Choices, where nothing is said: writing a goal turns its torque on, as the
//! maker's own examples need; a packet whose checksum is wrong is not
//! answered; what overloads it is its current, near what it takes held still,
//! so that turning fast is not an overload; and two servos of one ID talk at
//! once, and each bit either of them pulls down is down.

use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

use crate::lock;

/// J3's 5 V.
const VOLTS: f64 = 5.0;
/// The coil, ohms; N m per ampere and volts per rad/s, all at the horn.
const OHMS: f64 = 2.96;
const KT: f64 = 0.785;
const KE: f64 = 1.277;
/// Its electronics alone, amperes: the data sheet's.
const IDLE_A: f64 = 0.006;
/// What turns with the horn (kg m²), and what rubs: N m, and N m per rad/s.
/// A scene has them on the joint.
pub const ARMATURE: f64 = 0.028;
pub const RUBS: f64 = 0.052;
pub const DAMPS: f64 = 0.012;
/// How much of its pulse each radian it is off gives, at its P of 32.
const STIFF: f64 = 5.31;
const STEPS: f64 = 4096.0;
const STEP: f64 = TAU / STEPS;
/// The registers count current in 6.5 mA.
const MILLI: f64 = 6.5;
/// The most it is stepped at once on its own.
const MOST_NS: u64 = 1_000_000;

/// The registers this goes by, and how many of them there are.
const LEN: usize = 71;
/// From here on, what is lost without power.
const SRAM: usize = 40;
const ID: usize = 5;
const BAUD: usize = 6;
const ANSWERS: usize = 8;
const LEAST: usize = 9;
const MOST: usize = 11;
const LEAST_VOLTS: usize = 15;
const MOST_TORQUE: usize = 16;
const UNLOADS: usize = 19;
const P: usize = 21;
const STARTS: usize = 24;
const DEAD: usize = 26;
const MOST_CURRENT: usize = 28;
const OFFSET: usize = 31;
const MODE: usize = 33;
const HOLDS: usize = 34;
const OVERLOAD_TIME: usize = 35;
const OVERLOAD: usize = 36;
const CURRENT_TIME: usize = 38;
const TORQUE: usize = 40;
const ACCEL: usize = 41;
const GOAL: usize = 42;
const PULSE: usize = 44;
const SPEED: usize = 46;
const LIMIT: usize = 48;
const LOCK: usize = 55;
const IS_AT: usize = 56;
const LOW_VOLTS: u8 = 1 << 0;
const HIGH_CURRENT: u8 = 1 << 3;
const OVERLOADED: u8 = 1 << 5;

/// By register 6.
const BAUDS: [u32; 8] = [1_000_000, 500_000, 250_000, 128_000, 115_200, 76_800, 57_600, 38_400];

/// As it comes from the factory: (register, its bytes).
const FACTORY: &[(usize, &[u8])] = &[
    (0, &[3, 10, 0, 9, 3]),
    (ID, &[1]),
    (BAUD, &[0, 0, 1]),
    (MOST, &4095u16.to_le_bytes()),
    (13, &[70, 80, 40]),
    (MOST_TORQUE, &1000u16.to_le_bytes()),
    (18, &[12, 44, 47, 32, 32, 0, 16, 0, 1, 1]),
    (MOST_CURRENT, &511u16.to_le_bytes()),
    (30, &[1]),
    (HOLDS, &[20, 200, 80, 10, 200, 10]),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Does {
    amps: f64,
    supply: f64,
    /// Of the 5 V, and which way: -1 to 1.
    duty: f64,
}

/// One servo.
#[derive(Clone, Debug)]
pub struct Smart {
    mem: [u8; LEN],
    /// What it keeps without power.
    kept: [u8; SRAM],
    /// A write that waits for the ACTION packet.
    waits: Option<(usize, Vec<u8>)>,
    powered: bool,
    /// Where its horn is and how fast it turns (rad, rad/s).
    angle: f64,
    speed: f64,
    /// Where it is sent, and what it asks of itself on its way there.
    goal: Option<f64>,
    way: f64,
    way_speed: f64,
    does: Does,
    overloaded_ns: u64,
    high_current_ns: u64,
    /// A scene moves its horn; else nothing is on it, and it does itself.
    on_table: bool,
    /// The emulated time it is at: its scene's, if it is in one.
    at_ns: Option<u64>,
}

impl Smart {
    /// As it comes, but with this ID.
    pub fn new(id: u8) -> Smart {
        let mut mem = [0; LEN];
        for (at, bytes) in FACTORY {
            mem[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        mem[ID] = id;
        let mut s = Smart {
            mem,
            kept: [0; SRAM],
            waits: None,
            powered: true,
            angle: 0.0,
            speed: 0.0,
            goal: None,
            way: 0.0,
            way_speed: 0.0,
            does: Does::default(),
            overloaded_ns: 0,
            high_current_ns: 0,
            on_table: false,
            at_ns: None,
        };
        s.kept.copy_from_slice(&s.mem[..SRAM]);
        s.starts();
        s
    }

    /// What it does when its power comes.
    fn starts(&mut self) {
        self.mem[SRAM..].fill(0);
        self.mem[..SRAM].copy_from_slice(&self.kept);
        self.mem.copy_within(MOST_TORQUE..MOST_TORQUE + 2, LIMIT);
        self.mem[LOCK] = 1;
        (self.waits, self.goal, self.does) = (None, None, Does::default());
        (self.overloaded_ns, self.high_current_ns) = (0, 0);
        self.says();
    }

    /// Whether it has its 5 V.
    pub fn power(&mut self, on: bool) {
        if on && !self.powered {
            self.starts();
        }
        if !on {
            (self.does, self.goal) = (Does::default(), None);
        }
        self.powered = on;
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.mem[at], self.mem[at + 1]])
    }

    /// A number whose sign is its bit @sign.
    fn signed(&self, at: usize, sign: u32) -> f64 {
        let v = self.word(at);
        let size = f64::from(v & ((1 << sign) - 1));
        if v >> sign & 1 == 1 {
            -size
        } else {
            size
        }
    }

    fn put(&mut self, at: usize, v: f64, sign: u32) {
        let size = (v.abs().round() as u32).min((1 << sign) - 1) as u16;
        let v = size | if v < 0.0 && size > 0 { 1 << sign } else { 0 };
        self.mem[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn turns_freely(&self) -> bool {
        self.word(LEAST) == 0 && self.word(MOST) == 0
    }

    /// Position 2048 is the joint's 0.
    fn position(&self) -> f64 {
        let p = (self.angle / STEP).round() + STEPS / 2.0 - self.signed(OFFSET, 11);
        if self.turns_freely() || self.mem[MODE] == 3 {
            p
        } else {
            p.rem_euclid(STEPS)
        }
    }

    /// Its registers from @at on, 0 where there are none.
    fn read(&self, at: usize, n: usize) -> Vec<u8> {
        (at..at + n).map(|i| self.mem.get(i).copied().unwrap_or(0)).collect()
    }

    fn write(&mut self, at: usize, bytes: &[u8]) {
        let written = at..at + bytes.len();
        for (i, b) in written.clone().zip(bytes) {
            // Its versions, and what it says of itself, are not to be written.
            if (ID..IS_AT).contains(&i) {
                self.mem[i] = *b;
            }
        }
        // Locked, what is written to what it keeps is gone without power.
        if self.mem[LOCK] == 0 && at < SRAM {
            let to = written.end.min(SRAM);
            self.kept[at.max(ID).min(to)..to].copy_from_slice(&self.mem[at.max(ID).min(to)..to]);
        }
        if written.contains(&TORQUE) {
            match self.mem[TORQUE] {
                // Where it is now is its middle from here on.
                128 => {
                    let raw = (self.angle / STEP).round().rem_euclid(STEPS);
                    let off = if raw >= STEPS / 2.0 { raw - STEPS } else { raw };
                    self.put(OFFSET, off, 11);
                    self.kept[OFFSET..OFFSET + 2].copy_from_slice(&self.mem[OFFSET..OFFSET + 2]);
                    self.mem[TORQUE] = 0;
                    self.goal = None;
                }
                1 => {
                    self.goal = matches!(self.mem[MODE], 0 | 3).then_some(self.angle);
                    self.fresh();
                }
                _ => self.goal = None,
            }
        }
        if written.contains(&GOAL) || written.contains(&(GOAL + 1)) {
            let was_off = self.mem[TORQUE] != 1;
            let v = self.signed(GOAL, 15);
            match self.mem[MODE] {
                0 => {
                    let v = if self.turns_freely() {
                        v
                    } else {
                        v.min(f64::from(self.word(MOST))).max(f64::from(self.word(LEAST)))
                    };
                    self.goal = Some((v - STEPS / 2.0 + self.signed(OFFSET, 11)) * STEP);
                }
                3 => self.goal = Some(self.goal.unwrap_or(self.angle) + v * STEP),
                _ => {}
            }
            self.mem[TORQUE] = 1;
            if was_off {
                (self.way, self.way_speed) = (self.angle, self.speed);
            }
            self.fresh_limits();
        }
    }

    /// From where it is, as if it had not been sent anywhere before.
    fn fresh(&mut self) {
        (self.way, self.way_speed) = (self.angle, 0.0);
        self.fresh_limits();
    }

    fn fresh_limits(&mut self) {
        (self.overloaded_ns, self.high_current_ns) = (0, 0);
        self.mem[65] &= !(OVERLOADED | HIGH_CURRENT);
    }

    /// Its own idea of where it should be by now, @dt seconds later.
    fn goes_on(&mut self, goal: f64, dt: f64) {
        let or = |v: f64, most: f64| if v == 0.0 { most } else { v.min(most) };
        // As fast as it can, or slower if asked to.
        let fast = or(self.signed(SPEED, 15).abs() * STEP, VOLTS / KE);
        let grows = or(f64::from(self.mem[ACCEL]) * 100.0 * STEP, 254.0 * 100.0 * STEP);
        let left = goal - self.way;
        let can = fast.min((2.0 * grows * left.abs()).sqrt());
        let to = can * left.signum();
        self.way_speed += (to - self.way_speed).clamp(-grows * dt, grows * dt);
        let next = self.way + self.way_speed * dt;
        if (goal - next) * left <= 0.0 {
            (self.way, self.way_speed) = (goal, 0.0);
        } else {
            // It does not run ahead of a horn that is held.
            let lead = 0.6;
            self.way = next.clamp(self.angle - lead, self.angle + lead);
        }
    }

    /// The torque it gives for the next @ns, its horn at @angle and turning at
    /// @speed (N m, rad, rad/s).
    pub fn step(&mut self, angle: f64, speed: f64, ns: u64) -> f64 {
        (self.angle, self.speed) = (angle, speed);
        if !self.powered {
            return 0.0;
        }
        let dt = ns as f64 / 1e9;
        let on = self.mem[TORQUE] == 1 && self.mem[65] & HIGH_CURRENT == 0;
        let duty = match (self.mem[MODE], self.goal) {
            _ if !on => 0.0,
            (0 | 3, Some(goal)) => {
                self.goes_on(goal, dt);
                let off = self.way - angle;
                let dead = f64::from(self.mem[if off > 0.0 { DEAD } else { DEAD + 1 }]) * STEP;
                if off.abs() <= dead {
                    0.0
                } else {
                    let least = f64::from(self.mem[STARTS]) / 1000.0;
                    STIFF * f64::from(self.mem[P]) / 32.0 * off + least * off.signum() + KE * self.way_speed / VOLTS
                }
            }
            (1, _) => {
                let to = self.signed(SPEED, 15) * STEP;
                let grows = f64::from(self.mem[ACCEL]) * 100.0 * STEP * dt;
                self.way_speed =
                    if grows == 0.0 { to } else { self.way_speed + (to - self.way_speed).clamp(-grows, grows) };
                if self.way_speed == 0.0 {
                    0.0
                } else {
                    KE * self.way_speed / VOLTS + 0.5 * (self.way_speed - speed)
                }
            }
            (2, _) => self.signed(PULSE, 10) / 1000.0,
            _ => 0.0,
        };
        let tripped = self.mem[65] & OVERLOADED != 0;
        let most = f64::from(self.word(LIMIT).min(1000)) / 1000.0;
        let most = if tripped { most.min(f64::from(self.mem[HOLDS]) / 100.0) } else { most };
        let duty = duty.clamp(-most, most);
        // On, a coil that is not driven is shorted; its torque off, nothing runs through it. Its
        // torque switch at 2 shorts it too: damped.
        let amps = if on || self.mem[TORQUE] == 2 { (VOLTS * duty - KE * speed) / OHMS } else { 0.0 };
        self.does = Does { amps, supply: IDLE_A + (amps * duty).max(0.0), duty };

        let stall = amps.abs() * OHMS / VOLTS;
        let over = stall * 100.0 > f64::from(self.mem[OVERLOAD]) && self.mem[UNLOADS] & OVERLOADED != 0;
        self.overloaded_ns = if over { self.overloaded_ns + ns } else { 0 };
        if self.overloaded_ns > u64::from(self.mem[OVERLOAD_TIME]) * 10_000_000 && over {
            self.mem[65] |= OVERLOADED;
        }
        let over =
            amps.abs() * 1000.0 / MILLI > f64::from(self.word(MOST_CURRENT)) && self.mem[UNLOADS] & HIGH_CURRENT != 0;
        self.high_current_ns = if over { self.high_current_ns + ns } else { 0 };
        if self.high_current_ns > u64::from(self.mem[CURRENT_TIME]) * 10_000_000 && over {
            self.mem[65] |= HIGH_CURRENT;
        }
        self.says();
        KT * amps
    }

    /// What it says of itself, in its registers.
    fn says(&mut self) {
        let p = self.position();
        self.put(IS_AT, p, 15);
        self.put(58, self.speed / STEP, 15);
        self.put(60, self.does.duty * 1000.0, 10);
        self.mem[62] = (VOLTS * 10.0) as u8;
        self.mem[63] = 25;
        let low = self.mem[62] < self.mem[LEAST_VOLTS];
        self.mem[65] = self.mem[65] & !LOW_VOLTS | if low { LOW_VOLTS } else { 0 };
        let going = self.goal.is_some_and(|g| (g - self.way).abs() > STEP) || self.speed.abs() > 20.0 * STEP;
        self.mem[66] = u8::from(going);
        self.mem.copy_within(GOAL..GOAL + 2, 67);
        self.put(69, self.does.amps * 1000.0 / MILLI, 15);
    }

    /// On to the emulated time @ns, if no scene moves it: with nothing on its horn.
    fn run_to(&mut self, ns: u64) {
        if self.on_table {
            return;
        }
        let was = self.at_ns.replace(ns);
        let Some(mut left) = was.and_then(|w| ns.checked_sub(w)).filter(|l| *l <= 60_000_000_000) else { return };
        while left > 0 {
            let now = left.min(MOST_NS);
            let dt = now as f64 / 1e9;
            let (a, w) = (self.angle, self.speed);
            let t = self.step(a, w, now);
            // Rubbing stops it and does not turn it back; it is stepped as it slows, not before.
            let push = t - DAMPS * w;
            let brakes = KT * KE / OHMS;
            let w = if w == 0.0 && push.abs() <= RUBS {
                0.0
            } else {
                let way = if w == 0.0 { push.signum() } else { w.signum() };
                let next = w + (push - RUBS * way) / (ARMATURE / dt + brakes);
                if w != 0.0 && next * w < 0.0 && push.abs() <= RUBS {
                    0.0
                } else {
                    next
                }
            };
            (self.angle, self.speed) = (a + w * dt, w);
            left -= now;
        }
        self.says();
    }

    /// Its scene is at the emulated time @ns.
    pub(crate) fn scene_at(&mut self, ns: u64) {
        self.at_ns = Some(ns);
    }

    /// A scene moves its horn from now on.
    pub(crate) fn on_table(&mut self) {
        self.on_table = true;
    }

    /// Where it is sent, if it is sent to a place and its torque is on.
    pub fn sent(&self) -> Option<f64> {
        self.goal.filter(|_| self.mem[TORQUE] == 1)
    }

    /// What it takes from the 5 V, in amperes.
    pub fn supply(&self) -> f64 {
        self.does.supply
    }

    /// Its coil's current, in amperes, its sign which way it pushes.
    pub fn amps(&self) -> f64 {
        self.does.amps
    }

    pub fn torque(&self) -> f64 {
        KT * self.does.amps
    }

    /// The most torque it has as it is set now, held still.
    pub fn most(&self) -> f64 {
        KT * VOLTS / OHMS * f64::from(self.word(LIMIT).min(1000)) / 1000.0
    }

    /// It gave up pushing: it was held for too long.
    pub fn overloaded(&self) -> bool {
        self.mem[65] & (OVERLOADED | HIGH_CURRENT) != 0
    }

    pub fn id(&self) -> u8 {
        self.mem[ID]
    }

    fn baud(&self) -> u32 {
        BAUDS.get(usize::from(self.mem[BAUD])).copied().unwrap_or(BAUDS[0])
    }

    /// One packet, to it or to all; what it answers, but for what makes it a packet.
    fn told(&mut self, say: u8, params: &[u8], alone: bool) -> Option<Vec<u8>> {
        let writes = |s: &mut Smart| {
            if let [at, bytes @ ..] = params {
                s.write(usize::from(*at), bytes);
            }
        };
        match say {
            1 => return Some(vec![]),
            2 => return params.get(..2).filter(|_| alone).map(|p| self.read(p[0].into(), p[1].into())),
            3 => writes(self),
            4 => self.waits = params.split_first().map(|(at, b)| (usize::from(*at), b.to_vec())),
            5 => {
                if let Some((at, bytes)) = self.waits.take() {
                    self.write(at, &bytes);
                }
            }
            // As from the factory, but for its ID.
            6 => {
                let new = Smart::new(self.mem[ID]);
                (self.mem, self.kept) = (new.mem, new.kept);
                self.goal = None;
            }
            // Its turns are counted again from here.
            0x0A => self.angle = if self.on_table { self.angle } else { self.angle.rem_euclid(TAU) },
            _ => return None,
        }
        (alone && self.mem[ANSWERS] != 0).then(Vec::new)
    }
}

/// One wire with servos on it.
#[derive(Debug, Default)]
pub struct Bus {
    servos: Vec<Arc<Mutex<Smart>>>,
    /// A packet that has not come whole.
    part: Vec<u8>,
    at_ns: u64,
}

/// What is left of a packet is forgotten after so long.
const FORGETS_NS: u64 = 20_000_000;

impl Bus {
    pub fn new(servos: Vec<Arc<Mutex<Smart>>>) -> Bus {
        Bus { servos, ..Bus::default() }
    }

    /// How far its servos' scene is from getting to the emulated time @ns, in ns:
    /// what they are told before that happens too early.
    pub fn behind(&self, ns: u64) -> u64 {
        let of = |s: &Arc<Mutex<Smart>>| Some(lock(s)).filter(|s| s.on_table).and_then(|s| s.at_ns);
        self.servos.iter().filter_map(of).map(|at| ns.saturating_sub(at)).max().unwrap_or(0)
    }

    /// @bytes on the wire, by the emulated time @ns, at @baud (None, any
    /// servo's own): what the servos say to them, in the order they say it.
    pub fn hear(&mut self, bytes: &[u8], ns: u64, baud: Option<u32>) -> Vec<u8> {
        if ns > self.at_ns + FORGETS_NS || ns < self.at_ns {
            self.part.clear();
        }
        self.at_ns = ns;
        self.part.extend_from_slice(bytes);
        for s in &self.servos {
            lock(s).run_to(ns);
        }
        let mut said = vec![];
        while let Some(from) = self.part.windows(2).position(|w| w == [0xFF, 0xFF]) {
            self.part.drain(..from);
            let [_, _, id, len, ..] = self.part[..] else { return said };
            // A third FF: the packet starts one byte later. A length no packet has: not one.
            if id == 0xFF || len < 2 {
                self.part.drain(..1);
                continue;
            }
            let whole = usize::from(len) + 4;
            if self.part.len() < whole {
                return said;
            }
            if check(&self.part[2..whole - 1]) != self.part[whole - 1] {
                self.part.drain(..2);
                continue;
            }
            let packet: Vec<u8> = self.part.drain(..whole).collect();
            said.extend(self.told(id, packet[4], &packet[5..whole - 1], baud));
        }
        // The first half of a start may be all there is.
        let keep = usize::from(self.part.last() == Some(&0xFF));
        self.part.drain(..self.part.len() - keep);
        said
    }

    fn told(&self, id: u8, say: u8, params: &[u8], baud: Option<u32>) -> Vec<u8> {
        let hears =
            || self.servos.iter().map(|s| lock(s)).filter(|s| s.powered && baud.is_none_or(|b| near(b, s.baud())));
        match (say, params) {
            // SYNC READ: each one asked answers, in the order asked.
            (0x82, [at, n, ids @ ..]) => ids
                .iter()
                .flat_map(|id| {
                    together(hears().filter(|s| s.id() == *id).map(|s| packet(&s, &s.read((*at).into(), (*n).into()))))
                })
                .collect(),
            // SYNC WRITE: nobody answers.
            (0x83, [at, n, rest @ ..]) => {
                for one in rest.chunks_exact(usize::from(*n) + 1) {
                    hears().filter(|s| s.id() == one[0]).for_each(|mut s| s.write((*at).into(), &one[1..]));
                }
                vec![]
            }
            (0x82 | 0x83, _) => vec![],
            _ => {
                let all = id == 0xFE;
                let to = hears().filter(|s| all || s.id() == id);
                together(to.filter_map(|mut s| {
                    let was = s.id();
                    let answer = s.told(say, params, !all)?;
                    // One told to be another answers as who it was asked as.
                    let now = std::mem::replace(&mut s.mem[ID], was);
                    let said = packet(&s, &answer);
                    s.mem[ID] = now;
                    Some(said)
                }))
            }
        }
    }
}

/// A receiver reads what is sent up to some 4 % off its own speed.
fn near(a: u32, b: u32) -> bool {
    a.abs_diff(b) * 25 <= b
}

fn check(bytes: &[u8]) -> u8 {
    !bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

fn packet(s: &Smart, params: &[u8]) -> Vec<u8> {
    let mut p = vec![0xFF, 0xFF, s.id(), params.len() as u8 + 2, s.mem[65]];
    p.extend_from_slice(params);
    p.push(check(&p[2..]));
    p
}

/// What is said at once on one wire: who pulls it down wins.
fn together(all: impl Iterator<Item = Vec<u8>>) -> Vec<u8> {
    all.reduce(|mut a, b| {
        a.resize(a.len().max(b.len()), 0xFF);
        a.iter_mut().zip(b).for_each(|(a, b)| *a &= b);
        a
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn bus(ids: &[u8]) -> (Bus, Vec<Arc<Mutex<Smart>>>) {
        let all: Vec<_> = ids.iter().map(|id| Arc::new(Mutex::new(Smart::new(*id)))).collect();
        (Bus::new(all.clone()), all)
    }

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// A packet of the bytes after its length.
    fn send(id: u8, rest: &[u8]) -> Vec<u8> {
        let mut p = vec![0xFF, 0xFF, id, rest.len() as u8 + 1];
        p.extend_from_slice(rest);
        p.push(check(&p[2..]));
        p
    }

    fn word(bus: &mut Bus, id: u8, at: u8, ns: u64) -> u16 {
        let r = bus.hear(&send(id, &[2, at, 2]), ns, None);
        assert_eq!(r.len(), 8, "{r:x?}");
        u16::from_le_bytes([r[5], r[6]])
    }

    #[test]
    fn it_answers_the_manual_s_own_packets() {
        let (mut b, all) = bus(&[1]);
        assert_eq!(b.hear(&hex("FF FF 01 02 01 FB"), 0, None), hex("FF FF 01 02 00 FC"));
        // At 1304, as there: it is read back.
        lock(&all[0]).angle = (1304.0 - 2048.0) * STEP;
        lock(&all[0]).says();
        assert_eq!(b.hear(&hex("FF FF 01 04 02 38 02 BE"), 0, None), hex("FF FF 01 04 00 18 05 DD"));
        assert_eq!(b.hear(&hex("FF FF 01 09 03 2A 00 08 00 00 E8 03 D5"), 0, None), hex("FF FF 01 02 00 FC"));
        assert_eq!(lock(&all[0]).word(SPEED), 1000);
        assert_eq!(b.hear(&hex("FF FF FE 06 82 38 08 01 02 36"), 0, None).len(), 14, "only 1 is there");
        // Cut anywhere, and after noise.
        let p = hex("00 FF FF FF 01 02 01 FB");
        for cut in 0..p.len() {
            assert_eq!(b.hear(&p[..cut], 0, None), [0u8; 0]);
            assert_eq!(b.hear(&p[cut..], 0, None), hex("FF FF 01 02 00 FC"), "{cut}");
        }
        assert_eq!(b.hear(&hex("FF FF 01 02 01 FA"), 0, None), [0u8; 0], "a wrong checksum");
        assert_eq!(b.hear(&hex("FF FF 01 02"), 0, None), [0u8; 0]);
        assert_eq!(b.hear(&hex("FF FF 01 02 01 FB"), 100 * MS, None).len(), 6, "half a packet is forgotten");
    }

    #[test]
    fn several_on_one_wire_go_each_to_its_place() {
        let (mut b, all) = bus(&[1, 2, 3, 4]);
        let p = hex("FF FF FE 20 83 2A 06 01 00 08 00 00 E8 03 02 00 08 00 00 E8 03 03 00 08 00 00 E8 03 04 00 08 00 00 E8 03 58");
        assert_eq!(b.hear(&p, 0, None), [0u8; 0], "nobody answers a SYNC WRITE");
        assert!(all.iter().all(|s| lock(s).sent() == Some(0.0)));
        // REG WRITE waits for the ACTION.
        for id in 1..=4u8 {
            let to = 2048 + 200 * u16::from(id);
            let [lo, hi] = to.to_le_bytes();
            assert_eq!(b.hear(&send(id, &[4, 42, lo, hi]), 0, None).len(), 6);
        }
        assert!(all.iter().all(|s| lock(s).sent() == Some(0.0)));
        assert_eq!(b.hear(&hex("FF FF FE 02 05 FA"), 0, None), [0u8; 0]);
        b.hear(&[], 1500 * MS, None);
        let r = b.hear(&send(0xFE, &[0x82, 56, 2, 4, 2]), 1500 * MS, None);
        assert_eq!((r[2], r[10]), (4, 2), "in the order asked: {r:x?}");
        for (id, at) in [(4, 5), (2, 13)] {
            let p = i32::from(u16::from_le_bytes([r[at], r[at + 1]]));
            assert!((p - (2048 + 200 * id)).abs() < 12, "{id}: {p}");
        }
    }

    #[test]
    fn two_of_one_id_are_a_mess_and_one_alone_takes_another() {
        let (mut b, all) = bus(&[1, 1]);
        lock(&all[1]).angle = 1.0;
        lock(&all[1]).says();
        let r = b.hear(&send(1, &[2, 56, 2]), 0, None);
        assert_ne!(check(&r[2..r.len() - 1]), r[r.len() - 1], "{r:x?}");
        let (mut b, all) = bus(&[1]);
        // Unlocked, it keeps it; the maker's own example.
        b.hear(&send(1, &[3, 55, 0]), 0, None);
        assert_eq!(b.hear(&hex("FF FF FE 04 03 05 01 F4"), 0, None), [0u8; 0]);
        assert_eq!(b.hear(&send(1, &[3, 5, 7]), 0, None)[2], 1);
        lock(&all[0]).power(false);
        assert_eq!(b.hear(&send(7, &[1]), 0, None), [0u8; 0], "without its 5 V");
        lock(&all[0]).power(true);
        assert_eq!(b.hear(&send(7, &[1]), 0, None).len(), 6);
        // Locked again, only until its power goes.
        b.hear(&send(7, &[3, 5, 9]), 0, None);
        assert_eq!(b.hear(&send(9, &[1]), 0, None).len(), 6);
        lock(&all[0]).power(false);
        lock(&all[0]).power(true);
        assert_eq!(b.hear(&send(7, &[1]), 0, None).len(), 6);
    }

    #[test]
    fn at_another_speed_it_hears_nothing() {
        let (mut b, _) = bus(&[1]);
        assert_eq!(b.hear(&send(1, &[1]), 0, Some(115_200)), [0u8; 0]);
        assert_eq!(b.hear(&send(1, &[1]), 0, Some(1_002_000)).len(), 6);
        b.hear(&send(1, &[3, 6, 4]), 0, Some(1_000_000));
        assert_eq!(b.hear(&send(1, &[1]), 0, Some(1_000_000)), [0u8; 0]);
        assert_eq!(b.hear(&send(1, &[1]), 0, Some(115_200)).len(), 6);
    }

    #[test]
    fn it_goes_as_fast_as_it_can_or_as_it_is_told() {
        // To 90 degrees on: the time until it is there.
        let takes = |speed: u16, accel: u8| {
            let (mut b, _) = bus(&[1]);
            let [lo, hi] = speed.to_le_bytes();
            b.hear(&send(1, &[3, 41, accel, 0, 12, 0, 0, lo, hi]), 0, None);
            (1..400).find(|i| {
                let p = i32::from(word(&mut b, 1, 56, i * 10 * MS));
                (p - 3072).abs() < 15
            })
        };
        let fast = takes(0, 0).unwrap() * 10;
        // Some 35 rpm at 5 V: 90 degrees in 0.43 s, and what it takes to start and stop.
        assert!((420..750).contains(&fast), "{fast} ms");
        let slow = takes(500, 50).unwrap() * 10;
        assert!((2000..2350).contains(&slow), "1024 steps at 500 a second: {slow} ms");
    }

    #[test]
    fn it_turns_on_and_on_as_a_wheel_as_fast_as_the_data_sheet_would_say() {
        let (mut b, all) = bus(&[1]);
        b.hear(&send(1, &[3, 33, 2]), 0, None);
        b.hear(&send(1, &[3, 40, 1]), 0, None);
        b.hear(&send(1, &[3, 44, 0xE8, 3]), 0, None);
        b.hear(&[], 2000 * MS, None);
        let rpm = lock(&all[0]).speed * 60.0 / TAU;
        assert!((33.0..37.0).contains(&rpm), "{rpm}");
        assert!((lock(&all[0]).supply() - 0.09).abs() < 0.04, "{}", lock(&all[0]).supply());
        b.hear(&send(1, &[3, 33, 1]), 2000 * MS, None);
        b.hear(&send(1, &[3, 46, 0xE8, 0x83]), 2000 * MS, None);
        b.hear(&[], 3000 * MS, None);
        let v = word(&mut b, 1, 58, 3000 * MS);
        assert_eq!(v >> 15, 1, "backwards");
        assert!((i32::from(v & 0x7FFF) - 1000).abs() < 80, "{}", v & 0x7FFF);
    }

    #[test]
    fn held_still_it_pushes_for_two_seconds_and_lets_go() {
        let mut s = Smart::new(1);
        s.write(GOAL, &3000u16.to_le_bytes());
        let mut hold = |ms: u64| (0..ms).map(|_| s.step(0.0, 0.0, MS)).fold(0.0, |_, t| t);
        let most = hold(1500);
        // 13.5 kg cm, from 16.5 at 6 V and 19.5 at 7.4.
        assert!((1.25..1.40).contains(&most), "{most} N m");
        let after = hold(1000);
        assert!((after - most / 5.0).abs() < 0.02, "20 % of it: {after}");
        assert!(s.overloaded());
        s.write(GOAL, &3000u16.to_le_bytes());
        assert!(!s.overloaded());
        // Asked for less, it keeps to it, and to what the Kode Dot gives.
        s.write(LIMIT, &770u16.to_le_bytes());
        (0..5000).for_each(|_| {
            s.step(0.0, 0.0, MS);
        });
        assert!(!s.overloaded() && (0.9..1.05).contains(&s.supply()), "{}", s.supply());
    }

    #[test]
    fn where_it_is_can_be_made_its_middle() {
        let (mut b, all) = bus(&[1]);
        lock(&all[0]).angle = -0.7;
        b.hear(&send(1, &[3, 40, 128]), 0, None);
        b.hear(&[], MS, None);
        assert_eq!(word(&mut b, 1, 56, MS), 2048);
        b.hear(&send(1, &[3, 42, 0, 8]), MS, None);
        assert!((lock(&all[0]).sent().unwrap() + 0.7).abs() < 2.0 * STEP);
    }
}
