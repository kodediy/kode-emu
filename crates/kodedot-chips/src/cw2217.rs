//! The fuel gauge, CW2217 (CellWise), as its data sheet has it (CW2217EAAD
//! V1.0, and the BAAD's V0.1), whoever writes its registers.
//!
//! It measures the cell's voltage, and its current through 10 mohm: charging
//! is positive. The percentage, the health, the cycles and the mean current
//! come from an algorithm that needs the cell's profile, 80 bytes at 10h. The
//! Kode Dot has none, nor does kode-sdk load one, so there they say nothing:
//! FEB3h and zeros, as read on real ones.
//!
//! Its pins are what the board sets ([`Pins`]) and INT_N, which it drives, so
//! another board can wire it in its own way. On the Kode Dot its thermistor
//! pin is in the air, so it reads -40 C, and its interrupt goes nowhere.
//!
//! Where the data sheet does not say:
//! - The profile's place and the "ready" byte (A7h) are from CellWise's own
//!   driver. What the 80 bytes mean is not public: here any that are not all
//!   zero start the algorithm, whose percentage is then the cell's own.
//! - It takes 1 s to be ready, between the 900 and 1100 ms seen on real ones.
//! - With an alarm on, the hot one comes 16 s after waking, as nobody tells it
//!   the temperature (T_HOST), and the cold one at once, at -40 C. With a
//!   thermistor, both go by it, and it is one of 10 kohm and beta 3435: the
//!   other kinds are chosen in the profile.

use crate::cell::celsius;
use crate::{Chip, Ctx, Event};

const VERSION: u8 = 0xA0;
const FIRMWARE: u8 = 0x4A;
const CONFIG: usize = 0x08;
const INT_CONF: usize = 0x0A;
const SOC_ALERT: usize = 0x0B;
const TEMP_MAX: usize = 0x0C;
const TEMP_MIN: usize = 0x0D;
const T_HOST_L: usize = 0xA1;
const PROFILE: std::ops::Range<usize> = 0x10..0x60;
const NO_PROFILE: u16 = 0xFEB3;

const WAKES_US: u64 = 1_000_000;
const HOST_LATE_US: u64 = 16_000_000;
/// The mean current is over this long.
const MEAN_US: f64 = 16e6;
/// The current's step is 52.4 mV / 32768 over the shunt, in mA for 1 mohm.
const STEP_MA_MOHM: f64 = 1.6;
const INT_US: u64 = 1_000;
/// INT_N goes low again this often while what it tells of goes on.
const AGAIN_US: u64 = 1_000_000;

const SOC_INT: u8 = 1 << 2;
const HOT_INT: u8 = 1 << 1;
const COLD_INT: u8 = 1 << 0;

const GUESSED: &str =
    "a battery profile is loaded: what is in it is not known here, and its percentage is the emulated cell's own";

/// What the board puts on its pins. As it comes, the Kode Dot's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pins {
    /// The thermistor on TS, or none.
    pub ts_ohms: Option<f64>,
    /// Between CSP and CSN.
    pub shunt_mohms: f64,
}

impl Default for Pins {
    fn default() -> Self {
        Pins { ts_ohms: None, shunt_mohms: 10.0 }
    }
}

pub struct Cw2217 {
    pins: Pins,
    reg: [u8; 256],
    /// Since when it is awake.
    woke: Option<u64>,
    /// It woke with a profile in it.
    profile: bool,
    mean_ma: f64,
    /// Charged since it woke, in mAh.
    charged: f64,
    percent: Option<u8>,
    /// When it was last told the temperature.
    told: u64,
    /// INT_N is low until then, and may go low again from then.
    int_until: u64,
    again_at: u64,
    said: bool,
}

impl Default for Cw2217 {
    fn default() -> Self {
        let mut reg = [0; 256];
        reg[CONFIG] = 0xF0; // asleep
        reg[INT_CONF] = 0x40;
        reg[SOC_ALERT] = 0x14;
        reg[TEMP_MAX] = 0xAA;
        reg[TEMP_MIN] = 0x50;
        Cw2217 {
            pins: Pins::default(),
            reg,
            woke: None,
            profile: false,
            mean_ma: 0.0,
            charged: 0.0,
            percent: None,
            told: 0,
            int_until: 0,
            again_at: 0,
            said: false,
        }
    }
}

fn writable(r: usize) -> bool {
    matches!(r, CONFIG | INT_CONF..=TEMP_MIN | 0xA0..=0xA2) || PROFILE.contains(&r)
}

impl Cw2217 {
    pub(crate) fn wire(&mut self, pins: Pins) {
        self.pins = pins;
    }

    pub(crate) fn pins(&self) -> Pins {
        self.pins
    }

    /// INT_N, open drain: low for 1 ms at each alarm.
    pub(crate) fn int(&self, ctx: &Ctx) -> bool {
        ctx.cell.clock_us >= self.int_until
    }

    /// TEMP: half degrees from -40 C, which is what it reads with nothing on TS.
    fn temp(&self) -> u8 {
        self.pins.ts_ohms.map_or(0, |ohms| ((celsius(ohms) + 40.0) * 2.0).round() as u8)
    }

    fn awake_us(&self, ctx: &Ctx) -> Option<u64> {
        self.woke.map(|at| ctx.cell.clock_us - at)
    }

    fn ready(&self, ctx: &Ctx) -> bool {
        self.awake_us(ctx).is_some_and(|us| us >= WAKES_US)
    }

    fn soc(&self, ctx: &Ctx) -> u16 {
        if self.profile {
            (ctx.cell.level.max(0.0) * 256.0) as u16
        } else {
            NO_PROFILE
        }
    }

    fn live(&self, ctx: &Ctx, r: usize) -> u8 {
        let pair = |v: u16, high: usize| v.to_be_bytes()[r - high];
        let current =
            |ma: f64| (ma * self.pins.shunt_mohms / STEP_MA_MOHM).round().clamp(-32767.0, 32767.0) as i16 as u16;
        match r {
            0x00 => VERSION,
            _ if writable(r) => self.reg[r],
            _ if !self.ready(ctx) => 0,
            0x02 | 0x03 => pair((ctx.cell.mv() / 0.3125).round() as u16 & 0x3FFF, 0x02),
            0x04 | 0x05 => pair(self.soc(ctx), 0x04),
            0x06 => self.temp(),
            0x0E | 0x0F => pair(current(ctx.cell.ma), 0x0E),
            0xA7 => 0x0C,
            0xAB => FIRMWARE,
            _ if !self.profile => 0,
            0xA4 | 0xA5 => pair((self.charged / 1000.0 * 16.0) as u16, 0xA4),
            0xA6 => 100,
            0xA8 | 0xA9 => pair(current(self.mean_ma), 0xA8),
            _ => 0,
        }
    }

    /// `us` have gone by.
    pub fn step(&mut self, ctx: &mut Ctx, us: u64) {
        if !self.ready(ctx) {
            return;
        }
        self.mean_ma += (ctx.cell.ma - self.mean_ma) * (us as f64 / MEAN_US).min(1.0);
        self.charged += ctx.cell.ma.max(0.0) * us as f64 / 3.6e9;
        let now_us = ctx.cell.clock_us;
        let mut rings = if self.temp() <= self.reg[TEMP_MIN] { COLD_INT } else { 0 };
        let hot = match self.pins.ts_ohms {
            Some(_) => self.temp() >= self.reg[TEMP_MAX],
            None => self.woke.is_some_and(|at| now_us >= at.max(self.told) + HOST_LATE_US),
        };
        rings |= if hot { HOT_INT } else { 0 };
        if self.profile {
            let now = (self.soc(ctx) >> 8) as u8;
            let was = self.percent.replace(now).unwrap_or(now);
            let at = self.reg[SOC_ALERT] & 0x7F;
            // Over 100, at every change; if not, as it gets to it from either side.
            if was != now && (at > 100 || (was < at && at <= now) || (now <= at && at < was)) {
                rings |= SOC_INT;
            }
        }
        // Each alarm's switch is 4 bits over its flag.
        rings &= self.reg[INT_CONF] >> 4;
        self.reg[INT_CONF] |= rings;
        if rings & SOC_INT != 0 || rings != 0 && now_us >= self.again_at {
            (self.int_until, self.again_at) = (now_us + INT_US, now_us + AGAIN_US);
        }
    }

    fn configured(&mut self, ctx: &mut Ctx) {
        if self.reg[CONFIG] & 0xF0 != 0 {
            self.woke = None;
        } else if self.woke.is_none() {
            self.woke = Some(ctx.cell.clock_us);
            self.profile = self.reg[PROFILE].iter().any(|&b| b != 0);
            (self.mean_ma, self.charged, self.percent) = (0.0, 0.0, None);
            if self.profile && !self.said {
                self.said = true;
                ctx.events.push(Event::Odd { chip: "CW2217", what: GUESSED });
            }
        }
    }
}

impl Chip for Cw2217 {
    fn addr(&self) -> u8 {
        0x64
    }

    fn reset(&mut self, _ctx: &mut Ctx) {
        *self = Cw2217 { pins: self.pins, ..Self::default() };
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        for (i, &b) in v.iter().enumerate() {
            match reg.wrapping_add(i as u8) as usize {
                // Its flags are cleared with a 0, and not set with a 1.
                INT_CONF => self.reg[INT_CONF] = b & 0x70 | self.reg[INT_CONF] & b & 7,
                r if writable(r) => {
                    // The same low byte again is not a new temperature.
                    if r == T_HOST_L && self.reg[r] != b {
                        self.told = ctx.cell.clock_us;
                    }
                    self.reg[r] = b;
                }
                _ => {}
            }
        }
        self.configured(ctx);
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        for (i, b) in v.iter_mut().enumerate() {
            *b = self.live(ctx, reg.wrapping_add(i as u8) as usize);
        }
        true
    }
}
