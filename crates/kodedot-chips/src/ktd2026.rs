//! The status LED's driver, KTD2026 (U8), as its data sheet has it (Kinetic,
//! KTD2026/KTD2027 revision 04h): every register and mode, whoever writes
//! them, and not only what kode-sdk's kdrv_led does with it.
//!
//! OUT1 is the green die of the LED (D13), OUT2 the blue, OUT3 the red. A
//! channel is off, on, or on one of two flash timers, which blink and fade by
//! themselves; lit, it takes 0.125 mA x (ISET + 1), 24 mA at most. What comes
//! out is each die's current, in microamperes: at once when it is steady, and
//! [`EVERY_US`] apart, each time the mean since the last, while the chip
//! blinks or fades alone.
//!
//! Where the data sheet does not say, or says two things:
//! - The currents come up at 10 mA (4Fh), as its register map and Linux's
//!   driver have it; its table of currents calls 00h the default.
//! - The period of Reg1 is its table's, (n + 2) x 128 ms and 128 ms for 0.
//! - The flash begins when a channel first goes on a timer, when its period is
//!   written, and at a reset.
//! - A one shot counts its on time against the period its code would have.
//! - Enable control 00 and 10 put the chip in shutdown "when SCL goes low". It
//!   takes 600 us to shut down, and a clock is never low for so long, so the
//!   traffic of the bus does not darken it here. It is told all the same: a
//!   board may do otherwise, and 11 (18h) is always on.
//! - Asleep, it takes a command at once, as the Kode Dot's does with kdrv_led;
//!   the data sheet asks for 400 us of waking first.

use crate::{Chip, Ctx, Event};

const REG_EN_RST: usize = 0x00;
const REG_PERIOD: usize = 0x01;
const REG_ON_TIME: usize = 0x02; // of timer 1; timer 2's is next
const REG_LED_EN: usize = 0x04;
const REG_RAMP: usize = 0x05;
const REG_ISET1: usize = 0x06;
const REG_COUNT: usize = 0x0A;
/// After a complete reset.
const DEFAULTS: [u8; REG_COUNT] = [0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x4F, 0x4F, 0x4F, 0x4F];

const STEP_UA: u32 = 125;
/// The most a channel takes, whatever its code.
const MOST_UA: u32 = 24_000;
/// The sinks of the red, the green and the blue die.
const DIES: [usize; 3] = [2, 0, 1];
/// Shutdown comes this long after what calls for it (tSHDN).
const SHUTDOWN_US: u64 = 600;
const ONE_SHOT: u64 = 127;

/// How often its light is told while it changes by itself, and how many
/// moments of that time are looked at.
const EVERY_US: u64 = 16_000;
const LOOKS: u64 = 16;

/// Channel modes (Reg4).
const ON: u8 = 1;

const RESERVED: &str = "register 0 has its bit 7 set, which the data sheet keeps at 0 (factory test)";
const NOT_ALWAYS_ON: &str = "it is lit with an enable control (register 0, bits 4:3) that lets the bus's traffic shut it down, by its data sheet: write 0x18 there, always on";
const ONCE: &str =
    "it flashes once (register 1 at 127): the data sheet does not say how long that is, so here it is a guess";

pub struct Ktd2026 {
    reg: [u8; REG_COUNT],
    /// When the flash timers began.
    began: u64,
    /// The light and the most it reaches, as last told.
    shown: ([u16; 3], u16),
    /// Up to when the light has been told, while it changes by itself.
    told_at: u64,
    /// The bus's traffic keeps it awake from here to there (enable control 01),
    /// and for how much of the time since `told_at` it did before.
    awake: (u64, u64),
    awake_us: u64,
    /// What it was said to do oddly.
    said: Vec<&'static str>,
}

impl Default for Ktd2026 {
    fn default() -> Self {
        Ktd2026 { reg: DEFAULTS, began: 0, shown: ([0; 3], 0), told_at: 0, awake: (0, 0), awake_us: 0, said: vec![] }
    }
}

impl Ktd2026 {
    fn mode(&self, out: usize) -> u8 {
        (self.reg[REG_LED_EN] >> (2 * out)) & 3
    }

    /// What a channel takes when it is fully on.
    fn set_ua(&self, out: usize) -> u32 {
        (STEP_UA * (self.reg[REG_ISET1 + out] as u32 + 1)).min(MOST_UA)
    }

    fn lit(&self) -> bool {
        DIES.iter().any(|&out| self.mode(out) != 0)
    }

    fn flashing(&self) -> bool {
        DIES.iter().any(|&out| self.mode(out) > ON)
    }

    /// Enable control 01: on only while SDA toggles.
    fn on_traffic(&self) -> bool {
        (self.reg[REG_EN_RST] >> 3) & 3 == 1
    }

    /// Its light changes with nobody writing to it.
    fn by_itself(&self) -> bool {
        self.lit() && (self.flashing() || self.on_traffic())
    }

    fn period_us(&self) -> u64 {
        match (self.reg[REG_PERIOD] & 0x7F) as u64 {
            0 => 128_000,
            n => (n + 2) * 128_000,
        }
    }

    /// How long a ramp of this code (Reg5) lasts, at the scale of Reg0.
    fn ramp_us(&self, code: u8) -> u64 {
        let us = match code {
            0 => return 2_000,
            n => n as u64 * 128_000,
        };
        match (self.reg[REG_EN_RST] >> 5) & 3 {
            0 => us,
            1 => us * 2,
            2 => us * 4,
            _ => us / 8,
        }
    }

    /// How far on a channel of timer 0 or 1 is at `now`, 0 to 1.
    fn flash(&self, timer: usize, now: u64) -> f64 {
        let (period, mut at) = (self.period_us(), now.saturating_sub(self.began));
        if (self.reg[REG_PERIOD] & 0x7F) as u64 != ONE_SHOT {
            at %= period;
        } else if at >= period {
            return 0.0;
        }
        let on = |timer: usize| period * self.reg[REG_ON_TIME + timer] as u64 / 256;
        let (rise, fall) = (self.ramp_us(self.reg[REG_RAMP] & 15), self.ramp_us(self.reg[REG_RAMP] >> 4));
        // Timer 1 is always in slot 1; timer 2, in the slot of Reg0, with timer 1's on time in the odd ones (figure 3).
        let slot = if timer == 0 { 0 } else { self.reg[REG_EN_RST] & 3 };
        let (from, lasts) = match slot {
            0 => (0, on(0)),
            1 => (on(0) + fall, on(1)),
            2 => (on(0) + on(1) + 2 * fall, on(0)),
            _ => (2 * on(0) + on(1) + 3 * fall, on(1)),
        };
        if at < from || lasts == 0 {
            return 0.0;
        }
        let at = at - from;
        let linear = self.reg[REG_PERIOD] & 0x80 != 0;
        // The other shape, "logarithmic-like S".
        let ramp = |us: u64, of: u64| {
            let x = (us as f64 / of as f64).min(1.0);
            if linear {
                x
            } else {
                x * x * (3.0 - 2.0 * x)
            }
        };
        if at < lasts {
            ramp(at, rise)
        } else {
            // From where the rise got to, if the on time was shorter than it.
            ramp(lasts, rise) * (1.0 - ramp(at - lasts, fall))
        }
    }

    /// The dies' currents at `now`, awake.
    fn ua(&self, now: u64) -> [f64; 3] {
        DIES.map(|out| {
            self.set_ua(out) as f64
                * match self.mode(out) {
                    0 => 0.0,
                    ON => 1.0,
                    m => self.flash(m as usize - 2, now),
                }
        })
    }

    fn tell(&mut self, ctx: &mut Ctx, ua: [f64; 3]) {
        let most = DIES.iter().filter(|&&out| self.mode(out) != 0).map(|&out| self.set_ua(out)).max().unwrap_or(0);
        let ua = ua.map(|v| v.round() as u16);
        // Asleep it has reached nothing.
        let most = if ua == [0; 3] { 0 } else { most as u16 };
        if (ua, most) != self.shown {
            self.shown = (ua, most);
            ctx.events.push(Event::Led { ua, most_ua: most });
        }
    }

    /// What a write made of its light.
    fn show(&mut self, ctx: &mut Ctx) {
        self.told_at = ctx.now_us;
        self.awake_us = 0;
        self.awake.0 = ctx.now_us.min(self.awake.1);
        if !self.by_itself() {
            self.tell(ctx, self.ua(ctx.now_us));
        }
    }

    /// Something went over the bus it is on, for it or for another chip.
    pub fn traffic(&mut self, ctx: &mut Ctx) {
        self.count_awake(ctx.now_us);
        self.awake = (ctx.now_us, ctx.now_us + SHUTDOWN_US);
    }

    fn count_awake(&mut self, now: u64) {
        let to = now.min(self.awake.1);
        self.awake_us += to.saturating_sub(self.awake.0);
        self.awake.0 = self.awake.0.max(to);
    }

    /// Time goes on: its light, if it changes by itself.
    pub fn tick(&mut self, ctx: &mut Ctx) {
        let gone = ctx.now_us.saturating_sub(self.told_at);
        if !self.by_itself() || gone < EVERY_US {
            return;
        }
        // After a long silence, how it has been of late.
        let over = gone.min(EVERY_US * 2);
        let mut ua = [0.0; 3];
        for i in 0..LOOKS {
            let at = self.ua(ctx.now_us - over * (2 * i + 1) / (2 * LOOKS));
            for (sum, v) in ua.iter_mut().zip(at) {
                *sum += v / LOOKS as f64;
            }
        }
        if self.on_traffic() {
            self.count_awake(ctx.now_us);
            let awake = (self.awake_us as f64 / gone as f64).min(1.0);
            ua = ua.map(|v| v * awake);
            self.awake_us = 0;
        }
        self.told_at = ctx.now_us;
        self.tell(ctx, ua);
    }

    /// What its data sheet warns of, said once.
    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "KTD2026", what });
        }
    }

    fn set(&mut self, ctx: &mut Ctx, reg: usize, v: u8) -> bool {
        let flashed = self.flashing();
        if reg != REG_EN_RST {
            self.reg[reg] = v;
        } else {
            let mut kept = v;
            let code = v & 7;
            if matches!(code, 5 | 7) {
                self.reg = DEFAULTS;
            } else {
                if code >= 4 {
                    kept &= !7; // "bit cleared"
                }
                self.reg[REG_EN_RST] = kept;
            }
            if code >= 6 {
                self.began = ctx.now_us;
            }
            if v & 0x80 != 0 {
                self.odd(ctx, RESERVED);
            }
            // The chip resets on the byte and does not acknowledge it.
            if matches!(code, 5 | 7) {
                return false;
            }
        }
        if reg == REG_PERIOD || (self.flashing() && !flashed) {
            self.began = ctx.now_us;
        }
        true
    }
}

impl Chip for Ktd2026 {
    fn addr(&self) -> u8 {
        0x30
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        *self = Self::default();
        self.began = ctx.now_us;
        self.told_at = ctx.now_us;
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        let mut taken = true;
        for (i, &b) in v.iter().enumerate() {
            let r = reg as usize + i;
            taken = r < REG_COUNT && self.set(ctx, r, b);
            if !taken {
                break;
            }
        }
        if self.lit() {
            if matches!((self.reg[REG_EN_RST] >> 3) & 3, 0 | 2) {
                self.odd(ctx, NOT_ALWAYS_ON);
            }
            if self.flashing() && (self.reg[REG_PERIOD] & 0x7F) as u64 == ONE_SHOT {
                self.odd(ctx, ONCE);
            }
        }
        self.show(ctx);
        taken
    }

    fn read(&mut self, _ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        for (i, b) in v.iter_mut().enumerate() {
            *b = self.reg.get(reg as usize + i).copied().unwrap_or(0);
        }
        true
    }
}
