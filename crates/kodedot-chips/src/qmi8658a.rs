//! The accelerometer and gyroscope, QMI8658A (U10), as its data sheet has it
//! (QST, revisions A and D): every register, command and engine, whoever
//! writes them, and not only what kode-sdk's kdrv_qmi8658 does with it. The
//! pedometer and wake on motion are in revision A and gone from D: they work
//! here, and using them is told.
//!
//! What it feels is [`Motion`](crate::Motion) and each [`Move`] made with the
//! board, on its own axes: it sits half a turn round, its x to the glass's left
//! and its y to the bottom, as kode-sdk's board map has it. It is sampled at the rate that CTRL2 and
//! CTRL3 choose, from the moment a sensor has turned on (3 ms the
//! accelerometer, 150 ms the gyroscope, and three periods), filtered as CTRL5
//! says and clipped to its scale. The samples go to the output registers, the
//! FIFO and the engines: any, no and significant motion, tap, pedometer and
//! wake on motion. INT1 reaches the expander's P5.
//!
//! The Kode Dot leaves pins of it unconnected, and they are here for a board
//! that does not: INT2 ([`Qmi8658a::int2`]), also seen on STATUSINT; SA0, which
//! chooses the address ([`Qmi8658a::sa0`]); and CS, which makes the bus an SPI
//! ([`Qmi8658a::spi`]). Its I3C is not modelled. SDx, SCx and the two RESV do
//! nothing, by the data sheet.
//!
//! Where the data sheet does not say, or says two things:
//! - A soft reset is B0h; revision A's section 7.4 has 0Bh.
//! - STATUS0's bits fall when that sensor's data is read. Reading STATUS1
//!   lowers wake on motion, as it says, and the tap and the pedometer too; the
//!   other three follow the motion, and so does their interrupt, which its
//!   figures draw as pulses.
//! - A rate it marks N/A for the sensors that are on runs at the nearest one
//!   it has, and that is told.
//! - A filter is of one pole, at the bandwidth it gives.
//! - FIFO_DATA gives nothing until CTRL_CMD_REQ_FIFO; a burst stays on it with
//!   auto-increment on too, as the libraries that read it so expect.
//! - The tap's two thresholds are in 1/1024 of a g squared: it gives the
//!   second in g and in g squared.
//! - A FIFO reset takes 3 ms, measured by kode-sdk; the other commands, none.
//! - A pin left at high impedance reads high on the expander.
//!
//! Its noise is the data sheet's: a density by mode, over a bandwidth of 27.5 %
//! of the rate; over 1 kHz the gyroscope's grows more than that, and it does
//! not say how much. A real one's accelerometer had a third less of it
//! (tools/motion_bench), and its gyroscope as much.
//!
//! Both feel the vibration motor ([`Lra`](crate::lra::Lra)) as much as a real
//! Kode Dot's did on a table: how it is held changes that. The slower they
//! sample the less they feel it, as through three averages over a period, one
//! after another: that has the data sheet's bandwidth, and what was measured
//! at 890, 445, 224 and 112 Hz.
//!
//! The page tells how the board is some 30 times a second: between two of them
//! it moves evenly.

use std::collections::VecDeque;

use crate::lra::{Shake, F0_HZ};
use crate::noise::Noise;
use crate::{Chip, Ctx, Event, Motion, Move};

const WHO_AM_I: u8 = 0x00;
const REVISION: u8 = 0x01;
const CTRL1: u8 = 0x02;
const CTRL2: u8 = 0x03;
const CTRL3: u8 = 0x04;
const CTRL5: u8 = 0x06;
const CTRL7: u8 = 0x08;
const CTRL8: u8 = 0x09;
const CTRL9: u8 = 0x0A;
const CAL1_L: u8 = 0x0B;
const CAL4_H: u8 = 0x12;
const FIFO_WTM: u8 = 0x13;
const FIFO_CTRL: u8 = 0x14;
const FIFO_CNT: u8 = 0x15;
const FIFO_STATUS: u8 = 0x16;
const FIFO_DATA: u8 = 0x17;
const STATUSINT: u8 = 0x2D;
const STATUS0: u8 = 0x2E;
const STATUS1: u8 = 0x2F;
const TIMESTAMP_L: u8 = 0x30;
const TIMESTAMP_H: u8 = 0x32;
const TEMP_L: u8 = 0x33;
const AX_L: u8 = 0x35;
const AZ_H: u8 = 0x3A;
const GX_L: u8 = 0x3B;
const GZ_H: u8 = 0x40;
const COD_STATUS: u8 = 0x46;
const FW_L: u8 = 0x49;
const FW_H: u8 = 0x4B;
const RESET_DONE: u8 = 0x4D;
const DVX_L: u8 = 0x51;
const DVZ_H: u8 = 0x56;
const TAP_STATUS: u8 = 0x59;
const STEP_L: u8 = 0x5A;
const STEP_H: u8 = 0x5C;
const RESET: u8 = 0x60;

const C1_AUTO_INC: u8 = 0x40;
const C1_BIG_ENDIAN: u8 = 0x20;
const C1_SPI_3_WIRE: u8 = 0x80;
const C1_INT2_EN: u8 = 0x10;
const C1_INT1_EN: u8 = 0x08;
const C1_FIFO_INT1: u8 = 0x04;
const C1_SENSOR_DISABLE: u8 = 0x01;
const SELF_TEST: u8 = 0x80;
const C7_SYNC: u8 = 0x80;
const C7_DRDY_DIS: u8 = 0x20;
const C7_SNOOZE: u8 = 0x10;
const C7_G: u8 = 0x02;
const C7_A: u8 = 0x01;
const C8_HANDSHAKE: u8 = 0x80;
const C8_ON_INT1: u8 = 0x40;
const C8_PEDOMETER: u8 = 0x10;
const C8_SIGNIFICANT: u8 = 0x08;
const C8_NO: u8 = 0x04;
const C8_ANY: u8 = 0x02;
const C8_TAP: u8 = 0x01;
const S1_SIGNIFICANT: u8 = 0x80;
const S1_NO: u8 = 0x40;
const S1_ANY: u8 = 0x20;
const S1_PEDOMETER: u8 = 0x10;
const S1_WOM: u8 = 0x04;
const S1_TAP: u8 = 0x02;
const FIFO_READING: u8 = 0x80;

/// From the clock's start, and from a soft reset, to a part that is up (t0).
const CLOCK_US: u64 = 15_000;
const ACCEL_ON_US: u64 = 3_000;
const GYRO_ON_US: u64 = 150_000;
/// Periods until the first sample (t5).
const SETTLE: u64 = 3;
const ST_ACCEL_US: u64 = 25_000;
const ST_GYRO_US: u64 = 400_000;
/// What a sound part's self-test gives: 0.54 g (5.11) and 500 dps (12.4).
const ST_ACCEL: i16 = 1100;
const ST_GYRO: i16 = 8000;
const RST_FIFO_US: u64 = 3_000;
const COD_US: u64 = 1_500_000;
/// The bit of an SPI transaction's first byte that asks to read.
const SPI_READ: u8 = 0x80;
/// Samples of the two sensors this close are of one instant.
const SAME_US: u64 = 2;
/// The longest a change of [`Motion`] takes to arrive.
const GLIDE_US: u64 = 40_000;

/// The part of the rate that is its bandwidth, with no filter of CTRL5's.
const BAND: f64 = 0.275;
/// Noise densities, in mg and mdps by the root of a hertz.
const ACCEL_NOISE: f64 = 0.150;
const GYRO_NOISE: f64 = 13.0;
/// What gets to each axis of the motor's shake, by each g on its maker's jig: g and dps.
const SHAKEN: [f64; 3] = [0.20, 0.15, 0.54];
const SPUN: [f64; 3] = [5.4, 10.5, 1.2];

/// This part's firmware version and unique number; any would do.
const FIRMWARE: [u8; 3] = [0x01, 0x03, 0x0A];
const USID: [i16; 3] = [0x4B4F, 0x4445, 0x0001];

const ODD_RATE: &str = "a sensor is on at a rate its data sheet marks N/A (CTRL2, CTRL3): here it runs at the nearest it has, on a real one it may not";
const ODD_RESET: &str = "0Bh was written to RESET (60h), as section 7.4 of its data sheet's revision A says; everywhere else it is B0h, and only that resets it here";
const ODD_EARLY: &str = "it was written to within 15 ms of a soft reset, while it starts: the write is lost";
const ODD_COMMAND: &str = "CTRL9 was given a command its data sheet does not have";
const ODD_ACK: &str =
    "CTRL9 was given a command before the last one was acknowledged (write 00h to it once it is done)";
const ODD_CONFIG: &str = "an engine was configured, or a calibration asked for, with a sensor on: its data sheet asks for both off (CTRL7 at 0)";
const ODD_ENGINE: &str =
    "a motion engine was turned on (CTRL8) with no settings: it finds nothing until CTRL9 gives it both halves of them";
const ODD_GONE: &str = "the pedometer or wake on motion is in use: its data sheet had them in revision A and has them no more in D, so a real one may not do it";
const ODD_SELF_TEST: &str = "a self-test was asked for with a sensor on or the clock stopped: it does not run (CTRL7 and CTRL1's bit 0 at 0 first)";
const ODD_FIFO: &str = "FIFO_DATA was read without CTRL_CMD_REQ_FIFO (05h to CTRL9): it gives nothing";
const ODD_SYNC: &str = "SyncSample is on with the AHB clock gating on: over I2C its data sheet warns of misaligned data (CAL1_L at 1, then 12h to CTRL9)";
const ODD_SYNC_USE: &str = "SyncSample is on with the FIFO or a motion engine, which do not work with it";

/// The samples of a sensor: the @n-th is @n periods after @start.
#[derive(Clone, Copy)]
struct Beat {
    start: u64,
    n: u64,
    /// Thousandths of a hertz.
    mhz: u64,
}

impl Beat {
    fn at(&self, n: u64) -> u64 {
        self.start + n * 1_000_000_000 / self.mhz
    }

    fn next(&self) -> u64 {
        self.at(self.n)
    }

    /// Its first sample from @t on, whether or not it has been taken.
    fn from(&self, t: u64) -> u64 {
        let mut n = t.saturating_sub(self.start) * self.mhz / 1_000_000_000;
        while self.at(n) < t {
            n += 1;
        }
        self.at(n)
    }
}

/// How the board moves: from one [`Motion`] to the next, and what is done with it.
#[derive(Default)]
struct World {
    from: Motion,
    to: Motion,
    began: u64,
    lasts: u64,
    moves: Vec<(u64, Move)>,
    /// The vibration motor, from each time on.
    shakes: VecDeque<(u64, Shake)>,
}

impl World {
    fn at(&self, t: u64) -> ([f64; 3], [f64; 3]) {
        let k = if self.lasts == 0 { 1.0 } else { (t.saturating_sub(self.began) as f64 / self.lasts as f64).min(1.0) };
        let mix = |a: [i32; 3], b: [i32; 3]| [0, 1, 2].map(|i| a[i] as f64 + (b[i] as f64 - a[i] as f64) * k);
        let (mut accel, mut gyro) =
            (mix(self.from.accel_mg, self.to.accel_mg), mix(self.from.gyro_mdps, self.to.gyro_mdps));
        for (began, m) in &self.moves {
            m.add(t.saturating_sub(*began), &mut accel, &mut gyro);
        }
        (accel, gyro)
    }

    /// What the motor adds at @t, in g. The times come one after another.
    fn shake(&mut self, t: u64) -> f64 {
        while self.shakes.get(1).is_some_and(|(from, _)| *from <= t) {
            self.shakes.pop_front();
        }
        match self.shakes.front() {
            Some((from, s)) if *from <= t => s.g((t - from) as f64 / 1e6),
            _ => 0.0,
        }
    }

    fn change(&mut self, now: u64, to: Motion) {
        // As it was going, without what is being done with it: that is on its own clock.
        let moves = std::mem::take(&mut self.moves);
        let (a, g) = self.at(now);
        self.moves = moves;
        let whole = |v: [f64; 3]| v.map(|v| v.round() as i32);
        self.from = Motion { accel_mg: whole(a), gyro_mdps: whole(g), ..to };
        self.lasts = now.saturating_sub(self.began).clamp(1_000, GLIDE_US);
        self.began = now;
        self.to = to;
    }
}

/// From the board's axes to this part's.
fn mounted([x, y, z]: [f64; 3]) -> [f64; 3] {
    [-x, -y, z]
}

/// What is left of the motor's shake in a sensor that samples at @hz.
fn felt_at(hz: f64) -> f64 {
    let x = std::f64::consts::PI * F0_HZ / hz.max(1.0);
    (x.sin() / x).powi(3)
}

/// A one-pole filter an axis.
#[derive(Default)]
struct Filter(Option<[f64; 3]>);

impl Filter {
    /// @code: CTRL5's nibble, its bit 0 the enable and the next two the bandwidth.
    fn pass(&mut self, code: u8, v: [f64; 3]) -> [f64; 3] {
        if code & 1 == 0 {
            self.0 = None;
            return v;
        }
        let of_rate = [0.0266, 0.0363, 0.0539, 0.1337][((code >> 1) & 3) as usize];
        let k = 1.0 - (-std::f64::consts::TAU * of_rate).exp();
        let was = self.0.unwrap_or(v);
        let now = [0, 1, 2].map(|i| was[i] + (v[i] - was[i]) * k);
        self.0 = Some(now);
        now
    }
}

/// The settings that a CTRL9 command takes in two halves (CAL4_H at 1 and 2).
#[derive(Clone, Copy, Default)]
struct Halves {
    cal: [[u8; 8]; 2],
    given: u8,
}

impl Halves {
    fn take(&mut self, cal: [u8; 8]) {
        if let 1 | 2 = cal[7] {
            self.cal[cal[7] as usize - 1] = cal;
            self.given |= cal[7];
        }
    }

    fn whole(&self) -> bool {
        self.given == 3
    }

    fn b(&self, half: usize, i: usize) -> u8 {
        self.cal[half][i]
    }

    fn w(&self, half: usize, i: usize) -> u16 {
        u16::from_le_bytes([self.cal[half][i], self.cal[half][i + 1]])
    }
}

/// Any, no and significant motion, between one sample and the next.
#[derive(Default)]
struct Slopes {
    any: [u16; 3],
    no: [u16; 3],
    /// Samples since the any motion that a significant one began with.
    since: Option<u32>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum TapStep {
    #[default]
    Quiet,
    /// Something shakes that is no tap: until it is quiet.
    Shaken,
    /// In PeakWindow, for so many samples.
    Peak(u32),
    /// In TapWindow, which must be quiet.
    After(u32),
    /// One tap, and another may come.
    Between,
}

#[derive(Default)]
struct Taps {
    mean: Option<[f64; 3]>,
    movement: f64,
    step: TapStep,
    /// Samples since the first tap's peak.
    since: u32,
    second: bool,
    /// TAP_STATUS's axis and polarity.
    towards: u8,
}

#[derive(Default)]
struct Steps {
    n: u32,
    low: f64,
    high: f64,
    /// The middle of the last window, if it moved enough.
    middle: Option<f64>,
    peak: Option<f64>,
    since: u32,
    /// Steps in a row, those counted, and those already told.
    row: u32,
    count: u32,
    told: u32,
}

/// Wake on motion, as CTRL_CMD_WRITE_WOM_SETTING left it.
#[derive(Clone, Copy)]
struct Wom {
    mg: u8,
    int2: bool,
    rest: bool,
    level: bool,
    blank: u8,
    seen: u8,
}

pub struct Qmi8658a {
    /// SA0 is wired to ground; left alone, as on the Kode Dot, it is high.
    sa0_low: bool,
    reg: [u8; 0x80],
    world: World,
    /// Up to when it has been worked out.
    at: u64,
    clock_at: u64,
    /// A soft reset's end.
    up_at: u64,
    fresh: bool,
    drive_at: Option<u64>,
    accel: Option<Beat>,
    gyro: Option<Beat>,
    filters: [Filter; 2],
    noise: Noise,
    /// The output registers.
    a: [i16; 3],
    g: [i16; 3],
    temp: i16,
    stamp: u32,
    locked: bool,
    avail: bool,
    /// The last sample that DRDY told of, and how long until the next.
    drdy: Option<(u64, u64)>,
    /// Added to what it measures, in mg and mdps.
    offset: [[f64; 3]; 2],
    ungated: bool,
    /// The last sample, for the slopes.
    last: Option<[f64; 3]>,
    fifo: VecDeque<i16>,
    /// The low byte of the first word is out.
    half: bool,
    overflowed: bool,
    fifo_int: bool,
    done: bool,
    done_at: Option<u64>,
    /// When a calibration on demand ends, and whether the board has been still.
    cod: Option<(u64, bool)>,
    self_test: Option<(u64, bool)>,
    tested: bool,
    dv: [i16; 3],
    motion: Halves,
    slopes: Slopes,
    tap: Halves,
    taps: Taps,
    pedometer: Halves,
    steps: Steps,
    wom: Option<Wom>,
    said: Vec<&'static str>,
}

impl Default for Qmi8658a {
    fn default() -> Self {
        let mut reg = [0; 0x80];
        reg[WHO_AM_I as usize] = 0x05;
        reg[REVISION as usize] = 0x7C;
        reg[CTRL1 as usize] = C1_BIG_ENDIAN;
        Qmi8658a {
            sa0_low: false,
            reg,
            world: World::default(),
            at: 0,
            clock_at: 0,
            up_at: 0,
            fresh: true,
            drive_at: None,
            accel: None,
            gyro: None,
            filters: Default::default(),
            noise: Noise::new(0x8658),
            a: [0; 3],
            g: [0; 3],
            temp: 0,
            stamp: 0,
            locked: false,
            avail: false,
            drdy: None,
            offset: [[0.0; 3]; 2],
            ungated: false,
            last: None,
            fifo: VecDeque::new(),
            half: false,
            overflowed: false,
            fifo_int: false,
            done: false,
            done_at: None,
            cod: None,
            self_test: None,
            tested: false,
            dv: USID,
            motion: Halves::default(),
            slopes: Slopes::default(),
            tap: Halves::default(),
            taps: Taps::default(),
            pedometer: Halves::default(),
            steps: Steps::default(),
            wom: None,
            said: vec![],
        }
    }
}

impl Qmi8658a {
    fn r(&self, reg: u8) -> u8 {
        self.reg[reg as usize & 0x7F]
    }

    fn has(&self, reg: u8, bits: u8) -> bool {
        self.r(reg) & bits != 0
    }

    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "QMI8658A", what });
        }
    }

    // ---- Which sensors run, and when ----

    fn clocked(&self) -> bool {
        !self.has(CTRL1, C1_SENSOR_DISABLE)
    }

    /// The accelerometer's rate, in thousandths of a hertz, and whether the
    /// data sheet has it with the gyroscope as it is.
    fn accel_rate(&self) -> (u64, bool) {
        let code = (self.r(CTRL2) & 15) as usize;
        if self.has(CTRL7, C7_G) {
            return match code {
                0..=8 => (7_174_400 >> code, true),
                _ => (28_025, false),
            };
        }
        match code {
            0..=2 => (1_000_000, false),
            3..=8 => (1_000_000 >> (code - 3), true),
            12 => (128_000, true),
            13 => (21_000, true),
            14 => (11_000, true),
            15 => (3_000, true),
            _ => (31_250, false),
        }
    }

    fn gyro_rate(&self) -> (u64, bool) {
        match (self.r(CTRL3) & 15) as usize {
            code @ 0..=8 => (7_174_400 >> code, true),
            _ => (28_025, false),
        }
    }

    /// The accelerometer's noise density: more in its four low power rates.
    fn accel_noise(&self) -> f64 {
        match self.r(CTRL2) & 15 {
            _ if self.has(CTRL7, C7_G) => ACCEL_NOISE,
            12 => 0.125,
            13 => 0.180,
            14 => 0.285,
            15 => 0.700,
            _ => ACCEL_NOISE,
        }
    }

    /// Start, stop and pace the sensors as the registers say now.
    fn pace(&mut self, ctx: &mut Ctx) {
        let now = ctx.now_us;
        let clock = now.max(self.clock_at);
        let on = self.clocked();
        let (a, g) = (on && self.has(CTRL7, C7_A), on && self.has(CTRL7, C7_G));
        let sense = g && !self.has(CTRL7, C7_SNOOZE);
        self.drive_at = g.then(|| self.drive_at.unwrap_or(clock + GYRO_ON_US));

        // One that goes off leads the other no more.
        self.accel = self.accel.filter(|_| a);
        self.gyro = self.gyro.filter(|_| sense);

        let (rate, has) = self.accel_rate();
        let good = !a || has;
        let was = self.accel;
        self.accel = match was {
            _ if !a => None,
            Some(b) if b.mhz == rate => was,
            Some(_) => Some(Beat { start: self.with(self.gyro, now), n: 1, mhz: rate }),
            None => Some(Beat { start: self.with(self.gyro, clock + ACCEL_ON_US), n: SETTLE, mhz: rate }),
        };
        if a && was.is_none() {
            self.start_engines();
        }
        let (rate, has) = self.gyro_rate();
        let good = good && (!sense || has);
        let was = self.gyro;
        self.gyro = match was {
            _ if !sense => None,
            Some(b) if b.mhz == rate => was,
            Some(_) => Some(Beat { start: self.with(self.accel, now), n: 1, mhz: rate }),
            None => {
                Some(Beat { start: self.with(self.accel, now.max(self.drive_at.unwrap_or(now))), n: SETTLE, mhz: rate })
            }
        };
        if self.accel.is_none() && self.gyro.is_none() {
            self.drdy = None;
        }
        if !good {
            self.odd(ctx, ODD_RATE);
        }
    }

    /// @t, or the other sensor's first sample from then on: the two go together.
    fn with(&self, other: Option<Beat>, t: u64) -> u64 {
        other.map_or(t, |b| b.from(t))
    }

    fn start_engines(&mut self) {
        self.last = None;
        self.filters[0] = Filter::default();
        self.slopes = Slopes::default();
        self.taps = Taps::default();
        if let Some(w) = &mut self.wom {
            w.seen = 0;
        }
    }

    // ---- Time ----

    /// The board is moved.
    pub fn start_move(&mut self, ctx: &mut Ctx, m: Move) {
        self.run(ctx);
        self.world.moves.push((ctx.now_us, m));
        self.disturb();
    }

    fn disturb(&mut self) {
        if let Some((_, still)) = &mut self.cod {
            *still = false;
        }
    }

    /// Time goes on: every sample until now.
    pub fn run(&mut self, ctx: &mut Ctx) {
        let now = ctx.now_us;
        if ctx.motion != self.world.to {
            let then = self.at.min(now);
            self.world.change(then, ctx.motion);
            self.disturb();
        }
        if !ctx.shakes.is_empty() {
            self.world.shakes.extend(ctx.shakes.drain(..));
            self.disturb();
        }
        loop {
            let due = [self.accel, self.gyro].into_iter().flatten().map(|b| b.next()).min();
            let Some(t) = due.filter(|t| *t <= now) else { break };
            let mut took = [false; 2];
            for (beat, took) in [&mut self.accel, &mut self.gyro].into_iter().zip(&mut took) {
                if let Some(b) = beat.as_mut().filter(|b| b.next() <= t + SAME_US) {
                    b.n += 1;
                    *took = true;
                }
            }
            self.sample(t, took, ctx.perfect);
        }
        self.at = now;
        self.world.shake(now);
        self.world.moves.retain(|(began, m)| now.saturating_sub(*began) < m.lasts_us());
        if self.done_at.is_some_and(|t| t <= now) {
            self.done_at = None;
            self.done = true;
        }
        if let Some((_, still)) = self.cod.filter(|(t, _)| *t <= now) {
            self.cod = None;
            self.reg[COD_STATUS as usize] = if still { 0 } else { 0x09 };
        }
        if let Some((_, gyro)) = self.self_test.filter(|(t, _)| *t <= now) {
            self.self_test = None;
            self.tested = true;
            self.dv = [if gyro { ST_GYRO } else { ST_ACCEL }; 3];
        }
    }

    fn sample(&mut self, t: u64, [a, g]: [bool; 2], perfect: bool) {
        let noisy = if perfect { 0.0 } else { 1.0 };
        let (accel, gyro) = self.world.at(t);
        let (accel, gyro, shake) = (mounted(accel), mounted(gyro), self.world.shake(t));
        let hz = |b: Option<Beat>| b.map_or(0.0, |b| b.mhz as f64 / 1000.0);
        let clip = |v: f64, lsb: f64| (v * lsb / 1000.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        let sync = self.has(CTRL7, C7_SYNC);
        let mut felt = [0.0; 3];
        if a {
            let lsb = (16384u32 >> ((self.r(CTRL2) >> 4) & 3)) as f64;
            let most = 32768.0 * 1000.0 / lsb;
            let hz = hz(self.accel);
            let shake = shake * 1000.0 * felt_at(hz);
            let (noise, n) = (noisy * self.accel_noise() * (hz * BAND).sqrt(), self.noise.three());
            let v = [0, 1, 2].map(|i| accel[i] + shake * SHAKEN[i] + n[i] * noise + self.offset[0][i]);
            let v = v.map(|v| v.clamp(-most, most));
            felt = self.filters[0].pass(self.r(CTRL5) & 7, v);
            if !self.locked {
                self.a = felt.map(|v| clip(v, lsb));
            }
        }
        if g {
            let lsb = (2048u32 >> ((self.r(CTRL3) >> 4) & 7)) as f64;
            let most = 32768.0 * 1000.0 / lsb;
            let hz = hz(self.gyro);
            let shake = shake * 1000.0 * felt_at(hz);
            let noise = noisy * GYRO_NOISE * (hz * BAND).sqrt();
            let n = self.noise.three();
            let v =
                [0, 1, 2].map(|i| (gyro[i] + shake * SPUN[i] + n[i] * noise + self.offset[1][i]).clamp(-most, most));
            let v = self.filters[1].pass((self.r(CTRL5) >> 4) & 7, v);
            if !self.locked {
                self.g = v.map(|v| clip(v, lsb));
            }
        }
        if !self.locked {
            self.temp = (self.world.to.temp_dc * 256 / 10).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            self.reg[STATUS0 as usize] |= (a as u8) | (g as u8) << 1;
            self.avail = sync;
        }
        // One count, and one place in the FIFO, for each sample of the faster of the two.
        let mhz = [self.accel, self.gyro].into_iter().flatten().map(|b| b.mhz).max().unwrap_or(1);
        let lead = (a && self.accel.is_some_and(|b| b.mhz == mhz)) || (g && self.gyro.is_some_and(|b| b.mhz == mhz));
        if lead {
            self.stamp = (self.stamp + 1) & 0xFF_FFFF;
            self.drdy = Some((t, 1_000_000_000 / mhz));
        }
        if sync {
            return;
        }
        if lead {
            self.store();
        }
        if a {
            self.engines(felt);
        }
    }

    // ---- FIFO ----

    fn fifo_mode(&self) -> u8 {
        self.r(FIFO_CTRL) & 3
    }

    /// Words of a sample: three for each sensor that is on.
    fn per(&self) -> usize {
        match (self.has(CTRL7, C7_A), self.has(CTRL7, C7_G) && !self.has(CTRL7, C7_SNOOZE)) {
            (true, true) => 6,
            _ => 3,
        }
    }

    fn fifo_size(&self) -> usize {
        16 << ((self.r(FIFO_CTRL) >> 2) & 3)
    }

    fn fifo_level(&self) -> usize {
        self.fifo.len().div_ceil(self.per())
    }

    fn store(&mut self) {
        if !matches!(self.fifo_mode(), 1 | 2) || self.has(FIFO_CTRL, FIFO_READING) {
            return;
        }
        if self.fifo_level() >= self.fifo_size() {
            self.overflowed = true;
            if self.fifo_mode() == 1 {
                return;
            }
            let per = self.per();
            while self.fifo_level() >= self.fifo_size() {
                self.fifo.drain(..per.min(self.fifo.len()));
            }
            self.half = false;
        }
        if self.accel.is_some() {
            self.fifo.extend(self.a);
        }
        if self.gyro.is_some() {
            self.fifo.extend(self.g);
        } else if self.per() == 6 {
            self.fifo.extend([0; 3]); // still turning on
        }
        self.fifo_line();
    }

    /// Its interrupt, which holds while it is being read.
    fn fifo_line(&mut self) {
        let mark = self.r(FIFO_WTM) as usize;
        let up = self.fifo_mode() != 0 && mark > 0 && self.fifo_level() >= mark;
        self.fifo_int = up || (self.fifo_int && self.has(FIFO_CTRL, FIFO_READING));
    }

    fn fifo_empty(&mut self) {
        self.fifo.clear();
        self.half = false;
        self.overflowed = false;
        self.fifo_int = false;
    }

    fn fifo_byte(&mut self, ctx: &mut Ctx) -> u8 {
        if !self.has(FIFO_CTRL, FIFO_READING) {
            self.odd(ctx, ODD_FIFO);
            return 0;
        }
        let Some(&w) = self.fifo.front() else { return 0 };
        let b = self.word(w)[self.half as usize];
        if self.half {
            self.fifo.pop_front();
        }
        self.half = !self.half;
        b
    }

    fn fifo_status(&self) -> u8 {
        let (level, mark) = (self.fifo_level(), self.r(FIFO_WTM) as usize);
        let full = self.fifo_mode() != 0 && level >= self.fifo_size();
        (full as u8) << 7
            | ((mark > 0 && level >= mark) as u8) << 6
            | (self.overflowed as u8) << 5
            | (!self.fifo.is_empty() as u8) << 4
            | (self.fifo.len() >> 8) as u8 & 3
    }

    // ---- The engines, each with a sample of the accelerometer in mg ----

    fn engines(&mut self, mg: [f64; 3]) {
        let slope = self.last.map(|was| [0, 1, 2].map(|i| (mg[i] - was[i]).abs()));
        self.last = Some(mg);
        if let Some(slope) = slope {
            self.find_motion(slope.map(|v| v / 1000.0));
            self.wake(slope);
        }
        if self.has(CTRL8, C8_TAP) && self.tap.whole() {
            self.find_tap(mg.map(|v| v / 1000.0));
        }
        if self.has(CTRL8, C8_PEDOMETER) && self.pedometer.whole() {
            self.find_step(mg.iter().map(|v| v * v).sum::<f64>().sqrt() / 1000.0);
        }
    }

    fn status1(&mut self, bit: u8, up: bool) {
        let s = &mut self.reg[STATUS1 as usize];
        *s = if up { *s | bit } else { *s & !bit };
    }

    fn find_motion(&mut self, slope: [f64; 3]) {
        if !self.motion.whole() {
            return;
        }
        let m = self.motion;
        let mode = m.b(0, 6);
        let over = |i: usize, from: usize| slope[i] - m.b(0, from + i) as f64 / 32.0;
        for i in 0..3 {
            let count = |n: u16, is: bool| if is { n.saturating_add(1) } else { 0 };
            self.slopes.any[i] = count(self.slopes.any[i], over(i, 0) > 0.0);
            self.slopes.no[i] = count(self.slopes.no[i], over(i, 3) < 0.0);
        }
        let found = |n: [u16; 3], window: u8, axes: u8| {
            let mut of = (0..3).filter(|i| axes >> i & 1 != 0).map(|i| n[i] >= (window as u16).max(1));
            if axes & 7 == 0 {
                false
            } else if axes & 8 != 0 {
                of.all(|v| v)
            } else {
                of.any(|v| v)
            }
        };
        let any = self.has(CTRL8, C8_ANY) && found(self.slopes.any, m.b(1, 0), mode);
        let no = self.has(CTRL8, C8_NO) && found(self.slopes.no, m.b(1, 1), mode >> 4);
        let again = any && !self.has(STATUS1, S1_ANY);
        self.status1(S1_ANY, any);
        self.status1(S1_NO, no);
        let all = C8_ANY | C8_NO | C8_SIGNIFICANT;
        if self.r(CTRL8) & all != all {
            self.slopes.since = None;
            return;
        }
        let (wait, confirm) = (m.w(1, 2) as u32, m.w(1, 4) as u32);
        self.slopes.since = self.slopes.since.map(|n| n + 1).filter(|n| *n <= confirm);
        if again {
            match self.slopes.since {
                None => self.slopes.since = Some(0),
                Some(n) if n > wait => {
                    self.slopes.since = None;
                    self.status1(S1_SIGNIFICANT, true);
                }
                _ => {}
            }
        }
        if no {
            self.status1(S1_SIGNIFICANT, false);
        }
    }

    fn find_tap(&mut self, g: [f64; 3]) {
        let t = self.tap;
        let (alpha, gamma) = (t.b(1, 0) as f64 / 128.0, t.b(1, 1) as f64 / 128.0);
        let (start, quiet) = (t.w(1, 2) as f64 / 1024.0, t.w(1, 4) as f64 / 1024.0);
        let taps = &mut self.taps;
        let was = taps.mean.unwrap_or(g);
        let mean = [0, 1, 2].map(|i| was[i] + (g[i] - was[i]) * alpha);
        taps.mean = Some(mean);
        let moved = [0, 1, 2].map(|i| g[i] - mean[i]);
        let size: f64 = moved.iter().map(|v| v * v).sum();
        taps.movement += (size - taps.movement) * gamma;
        let peak = size >= start && size > 0.0;
        let calm = taps.movement < quiet;
        taps.since += 1;
        let mut found = 0;
        taps.step = match taps.step {
            TapStep::Shaken if calm && !peak => TapStep::Quiet,
            TapStep::Quiet | TapStep::Between if peak => {
                taps.second = taps.step == TapStep::Between;
                if !taps.second {
                    taps.since = 0;
                    let order = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
                    let order = order.get(t.b(0, 1) as usize & 7).unwrap_or(&order[0]);
                    let axis = order.iter().copied().reduce(|a, b| if moved[b].abs() > moved[a].abs() { b } else { a });
                    let axis = axis.unwrap_or(0);
                    taps.towards = (axis as u8 + 1) << 4 | ((moved[axis] < 0.0) as u8) << 7;
                }
                TapStep::Peak(0)
            }
            TapStep::Peak(n) if n + 1 < t.b(0, 0) as u32 => TapStep::Peak(n + 1),
            TapStep::Peak(_) if calm => TapStep::After(0),
            TapStep::Peak(_) => TapStep::Shaken,
            TapStep::After(_) if peak => TapStep::Shaken,
            TapStep::After(n) if n + 1 < t.w(0, 2) as u32 => TapStep::After(n + 1),
            TapStep::After(_) if taps.second => {
                found = 2;
                TapStep::Quiet
            }
            TapStep::After(_) => TapStep::Between,
            TapStep::Between if taps.since > t.w(0, 4) as u32 => {
                found = 1;
                TapStep::Quiet
            }
            step => step,
        };
        if found > 0 {
            self.reg[TAP_STATUS as usize] = taps.towards | found;
            self.status1(S1_TAP, true);
        }
    }

    fn find_step(&mut self, g: f64) {
        let p = self.pedometer;
        let (across, above) = (p.w(0, 2) as f64 / 1024.0, p.w(0, 4) as f64 / 1024.0);
        let s = &mut self.steps;
        (s.low, s.high) = if s.n == 0 { (g, g) } else { (s.low.min(g), s.high.max(g)) };
        s.n += 1;
        if s.n >= (p.w(0, 0) as u32).max(1) {
            let middle = (s.low + s.high) / 2.0;
            s.middle = (s.high - s.low >= across && s.high > s.low).then_some(middle);
            s.n = 0;
        }
        s.since = s.since.saturating_add(1);
        if s.since > p.w(1, 0) as u32 {
            s.row = 0;
        }
        let Some(middle) = s.middle else {
            s.peak = None;
            return;
        };
        if g > middle {
            s.peak = Some(s.peak.map_or(g, |was| was.max(g)));
            return;
        }
        // Over the middle and down again: a step, if it was high enough and not too soon.
        let stepped = s.peak.take().is_some_and(|top| top - middle >= above) && s.since >= p.b(1, 2) as u32;
        if !stepped {
            return;
        }
        s.since = 0;
        s.row += 1;
        let entry = (p.b(1, 3) as u32).max(1);
        if s.row < entry {
            return;
        }
        s.count += if s.row == entry { entry } else { 1 };
        if s.row == entry || s.count - s.told >= (p.b(1, 5) as u32).max(1) {
            s.told = s.count;
            self.status1(S1_PEDOMETER, true);
        }
    }

    fn wake(&mut self, slope_mg: [f64; 3]) {
        if self.has(CTRL7, C7_G) {
            return;
        }
        let Some(w) = &mut self.wom else { return };
        if w.seen < w.blank {
            w.seen += 1;
            return;
        }
        if slope_mg.iter().any(|v| *v > w.mg as f64) {
            w.level = !w.level;
            self.status1(S1_WOM, true);
        }
    }

    // ---- Interrupts ----

    fn line(&self, int2: bool) -> bool {
        if let Some(w) = self.wom.filter(|w| w.int2 == int2) {
            return w.level;
        }
        let sync = self.has(CTRL7, C7_SYNC);
        let found = self.r(STATUS1) & !S1_WOM != 0 && int2 != (sync || self.has(CTRL8, C8_ON_INT1));
        let fifo = self.fifo_int && int2 != self.has(CTRL1, C1_FIFO_INT1);
        if !int2 {
            return found || fifo || (self.done && !self.has(CTRL8, C8_HANDSHAKE));
        }
        let drdy = !self.has(CTRL7, C7_DRDY_DIS)
            && self.fifo_mode() == 0
            && if sync {
                self.avail
            } else {
                self.drdy.is_some_and(|(t, lasts)| (self.at - t.min(self.at)) * 2 < lasts)
            };
        found || fifo || self.tested || drdy
    }

    /// What INT1's pad drives; None while it is at high impedance.
    pub fn int1(&self) -> Option<bool> {
        self.has(CTRL1, C1_INT1_EN).then(|| self.line(false))
    }

    /// What INT2's pad drives; None while it is at high impedance.
    pub fn int2(&self) -> Option<bool> {
        self.has(CTRL1, C1_INT2_EN).then(|| self.line(true))
    }

    // ---- The other pins ----

    /// How SA0 is wired: high, or unconnected, it answers at 6Ah; low, at 6Bh.
    pub fn sa0(&mut self, high: bool) {
        self.sa0_low = !high;
    }

    /// One SPI transaction, CS low from the first byte of @sdi to its last:
    /// the read bit and the register, then the data. What it drives with each
    /// byte is given back, None at high impedance; on SDO, or on SDI's own wire
    /// when [`three_wire`](Self::three_wire) is chosen.
    pub fn spi(&mut self, ctx: &mut Ctx, sdi: &[u8]) -> Vec<Option<u8>> {
        let mut sdo = vec![None; sdi.len()];
        let Some((&first, data)) = sdi.split_first() else { return sdo };
        let reg = first & !SPI_READ;
        if first & SPI_READ == 0 {
            self.write(ctx, reg, data);
        } else {
            let mut v = vec![0; data.len()];
            self.read(ctx, reg, &mut v);
            for (out, b) in sdo[1..].iter_mut().zip(v) {
                *out = Some(b);
            }
        }
        sdo
    }

    /// Whether SPI data goes both ways on one wire (CTRL1's SIM).
    pub fn three_wire(&self) -> bool {
        self.has(CTRL1, C1_SPI_3_WIRE)
    }

    // ---- Registers ----

    fn word(&self, v: i16) -> [u8; 2] {
        if self.has(CTRL1, C1_BIG_ENDIAN) {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }

    /// An output register, the @i-th byte of these words.
    fn byte(&self, of: &[i16], i: u8) -> u8 {
        self.word(of[i as usize / 2])[i as usize % 2]
    }

    fn one(&mut self, ctx: &mut Ctx, reg: u8) -> u8 {
        match reg {
            FIFO_CNT => self.fifo.len() as u8,
            FIFO_STATUS => self.fifo_status(),
            FIFO_DATA => self.fifo_byte(ctx),
            STATUSINT => {
                let done = (self.done as u8) << 7;
                if self.has(CTRL7, C7_SYNC) {
                    self.locked |= self.avail;
                    return done | (self.locked as u8) << 1 | self.avail as u8;
                }
                done | (self.line(false) as u8) << 1 | self.line(true) as u8
            }
            STATUS1 => {
                let s = self.r(STATUS1);
                self.reg[STATUS1 as usize] &= !(S1_WOM | S1_TAP | S1_PEDOMETER);
                if let Some(w) = &mut self.wom {
                    w.level = w.rest;
                }
                s
            }
            TIMESTAMP_L..=TIMESTAMP_H => self.stamp.to_le_bytes()[(reg - TIMESTAMP_L) as usize],
            TEMP_L..AX_L => self.byte(&[self.temp], reg - TEMP_L),
            AX_L..=GZ_H => {
                let accel = reg <= AZ_H;
                let b = if accel { self.byte(&self.a, reg - AX_L) } else { self.byte(&self.g, reg - GX_L) };
                self.reg[STATUS0 as usize] &= if accel { !1 } else { !2 };
                if reg == if self.has(CTRL7, C7_G) { GZ_H } else { AZ_H } {
                    (self.locked, self.avail) = (false, false);
                }
                b
            }
            FW_L..=FW_H => FIRMWARE[(reg - FW_L) as usize],
            RESET_DONE => ((self.fresh && ctx.now_us >= self.up_at) as u8) << 7,
            DVX_L..=DVZ_H => self.byte(&self.dv, reg - DVX_L),
            STEP_L..=STEP_H => self.steps.told.to_le_bytes()[(reg - STEP_L) as usize],
            r => self.reg.get(r as usize).copied().unwrap_or(0),
        }
    }

    fn put(&mut self, ctx: &mut Ctx, reg: u8, v: u8) {
        if ctx.now_us < self.up_at {
            self.odd(ctx, ODD_EARLY);
            return;
        }
        let was = self.r(reg);
        if matches!(reg, CTRL1..=FIFO_CTRL) {
            self.reg[reg as usize] = v;
        }
        match reg {
            CTRL1 => {
                if was & !v & C1_SENSOR_DISABLE != 0 {
                    self.clock_at = ctx.now_us + CLOCK_US;
                }
                self.pace(ctx);
            }
            CTRL2 | CTRL3 => {
                self.pace(ctx);
                if v & !was & SELF_TEST != 0 {
                    if self.has(CTRL7, C7_A | C7_G) || !self.clocked() {
                        self.odd(ctx, ODD_SELF_TEST);
                    } else {
                        let gyro = reg == CTRL3;
                        let lasts = if gyro { ST_GYRO_US } else { ST_ACCEL_US };
                        self.self_test = Some((ctx.now_us.max(self.clock_at) + lasts, gyro));
                        self.tested = false;
                    }
                } else if was & !v & SELF_TEST != 0 {
                    self.self_test = None;
                    self.tested = false;
                }
            }
            CTRL7 => {
                let on = C7_A | C7_G | C7_SNOOZE;
                if (was ^ v) & on != 0 {
                    self.fifo_empty();
                }
                if v & (C7_A | C7_G) != 0 {
                    self.fresh = false;
                    if v & C7_SYNC != 0 && !self.ungated {
                        self.odd(ctx, ODD_SYNC);
                    }
                }
                self.pace(ctx);
                self.check_sync(ctx);
            }
            CTRL8 => {
                let on = v & !was;
                if on & C8_PEDOMETER != 0 {
                    self.steps = Steps::default();
                    self.odd(ctx, ODD_GONE);
                }
                if on & C8_TAP != 0 {
                    self.taps = Taps::default();
                }
                if on & (C8_ANY | C8_NO | C8_SIGNIFICANT) != 0 {
                    self.slopes = Slopes::default();
                }
                // An engine that is off holds no interrupt.
                for (engine, flag) in [
                    (C8_PEDOMETER, S1_PEDOMETER),
                    (C8_SIGNIFICANT, S1_SIGNIFICANT),
                    (C8_NO, S1_NO),
                    (C8_ANY, S1_ANY),
                    (C8_TAP, S1_TAP),
                ] {
                    if v & engine == 0 {
                        self.status1(flag, false);
                    }
                }
                if (v & C8_TAP != 0 && !self.tap.whole())
                    || (v & C8_PEDOMETER != 0 && !self.pedometer.whole())
                    || (v & (C8_ANY | C8_NO | C8_SIGNIFICANT) != 0 && !self.motion.whole())
                {
                    self.odd(ctx, ODD_ENGINE);
                }
                self.check_sync(ctx);
            }
            CTRL9 => self.command(ctx, v),
            FIFO_WTM => self.fifo_line(),
            FIFO_CTRL => {
                if v & 3 == 0 {
                    self.fifo_empty();
                }
                self.fifo_line();
                self.check_sync(ctx);
            }
            RESET if v == 0xB0 => self.soft_reset(ctx),
            RESET if v == 0x0B => self.odd(ctx, ODD_RESET),
            _ => {}
        }
    }

    fn check_sync(&mut self, ctx: &mut Ctx) {
        let engines = C8_PEDOMETER | C8_SIGNIFICANT | C8_NO | C8_ANY | C8_TAP;
        if self.has(CTRL7, C7_SYNC) && (self.fifo_mode() != 0 || self.has(CTRL8, engines)) {
            self.odd(ctx, ODD_SYNC_USE);
        }
    }

    fn soft_reset(&mut self, ctx: &Ctx) {
        let new = Self::default();
        *self = Qmi8658a {
            sa0_low: self.sa0_low,
            world: std::mem::take(&mut self.world),
            said: std::mem::take(&mut self.said),
            at: ctx.now_us,
            up_at: ctx.now_us + CLOCK_US,
            clock_at: ctx.now_us + CLOCK_US,
            ..new
        };
    }

    /// CTRL9.
    fn command(&mut self, ctx: &mut Ctx, code: u8) {
        if code == 0 {
            self.done = false;
            return;
        }
        if self.done || self.done_at.is_some() {
            self.odd(ctx, ODD_ACK);
        }
        self.fresh = false;
        let mut cal = [0; 8];
        cal.copy_from_slice(&self.reg[CAL1_L as usize..=CAL4_H as usize]);
        let w = |i: usize| i16::from_le_bytes([cal[2 * i], cal[2 * i + 1]]) as f64;
        let on = self.has(CTRL7, C7_A | C7_G);
        let mut lasts = 0;
        match code {
            0x04 => {
                self.fifo_empty();
                lasts = RST_FIFO_US;
            }
            0x05 => self.reg[FIFO_CTRL as usize] |= FIFO_READING,
            0x08 => {
                self.status1(S1_WOM, false);
                if cal[0] > 0 {
                    self.odd(ctx, ODD_GONE);
                }
                self.wom = (cal[0] > 0).then(|| {
                    let rest = cal[1] & 0x80 != 0;
                    Wom { mg: cal[0], int2: cal[1] & 0x40 != 0, rest, level: rest, blank: cal[1] & 0x3F, seen: 0 }
                });
            }
            // Signed 4.12 in g, and signed 11.5 in dps.
            0x09 => self.offset[0] = [0, 1, 2].map(|i| w(i) * 1000.0 / 4096.0),
            0x0A => self.offset[1] = [0, 1, 2].map(|i| w(i) * 1000.0 / 32.0),
            0x0C => self.tap.take(cal),
            0x0D => self.pedometer.take(cal),
            0x0E => self.motion.take(cal),
            0x0F => self.steps = Steps::default(),
            0x10 => self.dv = USID,
            0x11 | 0xAA => {} // the pull-ups, and gains that change nothing in a perfect gyroscope
            0x12 => self.ungated = cal[0] & 1 != 0,
            0xA2 if self.has(CTRL7, C7_G) => self.reg[COD_STATUS as usize] = 0x03,
            0xA2 => {
                self.cod = Some((ctx.now_us + COD_US, ctx.motion.gyro_mdps == [0; 3]));
                lasts = COD_US;
            }
            _ => self.odd(ctx, ODD_COMMAND),
        }
        if on && matches!(code, 0x08 | 0x0C..=0x0E | 0xA2 | 0xAA) {
            self.odd(ctx, ODD_CONFIG);
        }
        self.done = lasts == 0;
        self.done_at = (lasts > 0).then_some(ctx.now_us + lasts);
    }

    /// The register @n bytes on in a burst from @reg.
    fn step(&self, reg: u8, n: usize) -> u8 {
        if reg == FIFO_DATA || !self.has(CTRL1, C1_AUTO_INC) {
            return reg;
        }
        // A burst that comes to FIFO_DATA stays there.
        let to = reg as usize + n;
        if reg < FIFO_DATA && to > FIFO_DATA as usize {
            return FIFO_DATA;
        }
        to as u8
    }
}

impl Chip for Qmi8658a {
    fn addr(&self) -> u8 {
        if self.sa0_low {
            0x6B
        } else {
            0x6A
        }
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        let motion = ctx.motion;
        *self = Self { sa0_low: self.sa0_low, ..Self::default() };
        self.at = ctx.now_us;
        self.world = World { from: motion, to: motion, ..World::default() };
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        self.run(ctx);
        for (i, &b) in v.iter().enumerate() {
            let r = self.step(reg, i);
            self.put(ctx, r, b);
        }
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        self.run(ctx);
        for (i, b) in v.iter_mut().enumerate() {
            let r = self.step(reg, i);
            *b = self.one(ctx, r);
        }
        true
    }

    fn after(&self, reg: u8, n: usize) -> u8 {
        self.step(reg, n)
    }
}
