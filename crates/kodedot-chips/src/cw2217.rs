//! The fuel gauge, CW2217 (CellWise), as its data sheet has it (CW2217EAAD
//! V1.0, and the BAAD's V0.1), whoever writes its registers.
//!
//! It measures the cell's voltage, and its current through 10 mohm: charging
//! is positive. The percentage, the health, the cycles and the mean current
//! come from an algorithm that needs the cell's profile, 80 bytes at 10h. The
//! Kode Dot has none, nor does kode-sdk load one, so there they say nothing:
//! FEB3h and zeros, as read on real ones.
//!
//! How the Kode Dot wires it: its thermistor pin is in the air, so it reads
//! -40 C, and its interrupt goes nowhere.
//!
//! Where the data sheet does not say:
//! - The profile's place and the "ready" byte (A7h) are from CellWise's own
//!   driver. What the 80 bytes mean is not public: here any that are not all
//!   zero start the algorithm, whose percentage is then the cell's own.
//! - It takes 1 s to be ready, between the 900 and 1100 ms seen on real ones.
//! - With an alarm on, the hot one comes 16 s after waking, as nobody tells it
//!   the temperature, and the cold one at once, at -40 C.

use crate::{Chip, Ctx, Event};

const VERSION: u8 = 0xA0;
const FIRMWARE: u8 = 0x4A;
const CONFIG: usize = 0x08;
const INT_CONF: usize = 0x0A;
const SOC_ALERT: usize = 0x0B;
const TEMP_MIN: usize = 0x0D;
const PROFILE: std::ops::Range<usize> = 0x10..0x60;
const NO_PROFILE: u16 = 0xFEB3;

const WAKES_US: u64 = 1_000_000;
const HOST_LATE_US: u64 = 16_000_000;
/// The mean current is over this long.
const MEAN_US: f64 = 16e6;
/// 52.4 mV / 32768 over 10 mohm, in mA.
const STEP_MA: f64 = 0.16;

const SOC_INT: u8 = 1 << 2;
const HOT_INT: u8 = 1 << 1;
const COLD_INT: u8 = 1 << 0;

const GUESSED: &str =
    "a battery profile is loaded: what is in it is not known here, and its percentage is the emulated cell's own";

pub struct Cw2217 {
    reg: [u8; 256],
    /// Since when it is awake.
    woke: Option<u64>,
    /// It woke with a profile in it.
    profile: bool,
    mean_ma: f64,
    /// Charged since it woke, in mAh.
    charged: f64,
    percent: Option<u8>,
    said: bool,
}

impl Default for Cw2217 {
    fn default() -> Self {
        let mut reg = [0; 256];
        reg[CONFIG] = 0xF0; // asleep
        reg[INT_CONF] = 0x40;
        reg[SOC_ALERT] = 0x14;
        reg[0x0C] = 0xAA;
        reg[TEMP_MIN] = 0x50;
        Cw2217 { reg, woke: None, profile: false, mean_ma: 0.0, charged: 0.0, percent: None, said: false }
    }
}

fn writable(r: usize) -> bool {
    matches!(r, CONFIG | INT_CONF..=TEMP_MIN | 0xA0..=0xA2) || PROFILE.contains(&r)
}

impl Cw2217 {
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
        let current = |ma: f64| (ma / STEP_MA).round() as i16 as u16;
        match r {
            0x00 => VERSION,
            _ if writable(r) => self.reg[r],
            _ if !self.ready(ctx) => 0,
            0x02 | 0x03 => pair((ctx.cell.mv() / 0.3125).round() as u16 & 0x3FFF, 0x02),
            0x04 | 0x05 => pair(self.soc(ctx), 0x04),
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
        let mut rings = COLD_INT; // -40 C is under any TEMP_MIN
        if self.awake_us(ctx).is_some_and(|awake| awake >= HOST_LATE_US) {
            rings |= HOT_INT;
        }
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
        self.reg[INT_CONF] |= rings & (self.reg[INT_CONF] >> 4);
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
        *self = Self::default();
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        for (i, &b) in v.iter().enumerate() {
            match reg.wrapping_add(i as u8) as usize {
                // Its flags are cleared with a 0, and not set with a 1.
                INT_CONF => self.reg[INT_CONF] = b & 0x70 | self.reg[INT_CONF] & b & 7,
                r if writable(r) => self.reg[r] = b,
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
