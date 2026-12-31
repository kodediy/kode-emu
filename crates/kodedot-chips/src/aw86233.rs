//! The haptic driver, AW86233 (U7 on the antenna board), as its data sheet has
//! it (Awinic, AW8623X V1.4), whoever writes its registers, and not only the
//! RTP mode that kode-sdk plays; and behind it the motor it drives, [`Lra`].
//!
//! It plays samples sent as they sound (RTP, which has the auto dynamic sine
//! too), waves kept in its memory in a sequence with waits and loops (RAM), or
//! a wave of its own that follows the motor (CONT); and it brakes the motor
//! afterwards if it is told to. It also measures the motor's resonance and
//! resistance and its own supply. A full scale sample at a gain of 1 (128) is
//! the whole supply, and nothing gets over that: more is cut flat. A real Kode Dot
//! does so too, with the correction for the supply and without it (tools/haptic_bench).
//!
//! What comes out, every [`WINDOW_S`] while it plays or the motor rings, is
//! the voltage on the motor, its current and how much it vibrates.
//!
//! Its pins are [`Aw86233::trig`], [`Aw86233::pwm`] and [`Aw86233::intn`]. On the Kode Dot none is
//! wired, so nothing calls them but the tests, and they are there for a board that does. RSTN is tied
//! to the supply, so a restart of the Kode Dot does not stop it. Its supply
//! is the cell's voltage, so it is never under 2.7 V; nor is there a short or
//! too much heat to tell.
//!
//! Where the data sheet does not say, or says two things:
//! - GLB_STATE says it plays as soon as GO is written, though nothing comes out
//!   for the 0.4 ms it takes to start: the sheet asks for 1 ms before looking.
//! - Of its two defaults for some registers, the register list's.
//! - The FIFO is the memory under the base address, 2048 samples by default. A
//!   sample that does not fit is lost, and so is one sent while RTP is not on.
//! - With STANDBY set, GO is acknowledged and does nothing.
//! - STOP ends RTP and CONT at once, whatever STOP_MODE: only a wave of the memory has an end to wait for.
//! - The addresses of a wave are the memory's own, and its last sample is played.
//! - Both halves of an auto dynamic sine take five bytes each, with their own
//!   pitch and gain, and the gain of PLAYCFG2 is on top.
//! - An edge of CONT's wave is a quarter of a wave of EDGE_FRE.
//! - TRACK_MARGIN and WAIT_NUM change nothing.
//! - How hard it brakes: in proportion to the vibration left, BRK_GAIN and D2S_GAIN.
//!   How much was measured on a real Kode Dot, at the one pair of gains kode-sdk uses.
//! - GLB_STATE is 12 while it brakes: the sheet says 11, and the real chip reads 12.
//! - A trigger by level plays its wave again and again while it lasts, and ends with a wave,
//!   or at once with TRGx_STOP. STANDBY keeps the pins from playing too.
//! - With the same priority, TRIG1 goes before TRIG2, TRIG3 and GO, as in the defaults, and
//!   one starts again what it was itself playing.
//! - PWM for an LRA is a wave that follows the motor, as big as the duty is over one half, and
//!   against the motor under it (Figures 11 and 23); for an ERM, that same voltage held. PWMCFG's
//!   protections cut what is held, so only the ERM's. GLB_STATE has no code for it: TRIG's.
//! - The motor's voltage back is not taken off its current, which is the most it can be.

use std::collections::VecDeque;

use crate::lra::{Lra, Step, F0_HZ, OHM};
use crate::{Chip, Ctx, Event};

const RSTCFG: usize = 0x00;
const SYSST: usize = 0x01;
const SYSINT: usize = 0x02;
const SYSINTM: usize = 0x03;
const SYSST2: usize = 0x04;
const PLAYCFG2: usize = 0x07;
const PLAYCFG3: usize = 0x08;
const PLAYCFG4: usize = 0x09;
const WAVCFG1: usize = 0x0A;
const WAVCFG9: usize = 0x12;
const WAVCFG13: usize = 0x16;
const CONTCFG1: usize = 0x17;
const F_PRE: usize = 0x18;
const DRV_WIDTH: usize = 0x19;
const BRK_GAIN: usize = 0x1B;
const DRV1_LVL: usize = 0x1C; // DRV2's is next, as the times'
const DRV1_TIME: usize = 0x1E;
const BRK_TIME: usize = 0x20;
const DET_F0: usize = 0x24;
const CONT_F0: usize = 0x26;
const BASE_ADDR: usize = 0x2C;
const FIFO_HIGH: usize = 0x2E;
const FIFO_AEL: usize = 0x2F;
const FIFO_AFL: usize = 0x30;
const RTPCFG6: usize = 0x31;
const RTPDATA: usize = 0x32;
const TRGCFG1: usize = 0x33;
const TRGCFG7: usize = 0x39;
const GLBCFG4: usize = 0x3E;
const GLBRD5: usize = 0x3F;
const RAMADDR: usize = 0x40;
const RAMDATA: usize = 0x42;
const TRG_GAIN: usize = 0x43;
const SYSCTRL1: usize = 0x45;
const SYSCTRL2: usize = 0x46;
const PWMCFG1: usize = 0x4A;
const PWMCFG3: usize = 0x4C;
const VBATCTRL: usize = 0x4E;
const DETCFG1: usize = 0x4F;
const DETCFG2: usize = 0x50;
const DETRD1: usize = 0x51;
const CHIPID_H: usize = 0x57;
const TRIM_LRA: usize = 0x5A;
const CHIPID_L: usize = 0x69;

/// What a reset leaves, where it is not 0.
#[rustfmt::skip]
const DEFAULTS: [(usize, u8); 39] = [
    (SYSINTM, 0x3F), (SYSST2, 0x09), (PLAYCFG2, 0x80), (PLAYCFG3, 0x04), (WAVCFG1, 0x01), (CONTCFG1, 0x1E),
    (F_PRE, 0x8D), (DRV_WIDTH, 0x6A), (0x1A, 0x06), (BRK_GAIN, 0x08), (DRV1_LVL, 0xFF), (0x1D, 0xD0),
    (DRV1_TIME, 0x04), (0x1F, 0x06), (BRK_TIME, 0x08), (0x21, 0x11), (BASE_ADDR, 0x38), (FIFO_HIGH, 0x26),
    (TRGCFG1, 0x01), (0x34, 0x01), (0x35, 0x01), (0x36, 0x01), (0x37, 0x01), (0x38, 0x01), (TRGCFG7, 0x09), (0x3A, 0x08),
    (0x3C, 0x08), (GLBCFG4, 0x1B), (TRG_GAIN, 0x80), (SYSCTRL1, 0x73), (PWMCFG1, 0xA0), (0x4B, 0x28), (PWMCFG3, 0xBF), (0x4D, 0x32),
    (DETCFG1, 0x24), (DETCFG2, 0x04), (CHIPID_H, 0x23), (CHIPID_L, 0x30), (0x72, 0x13),
];

const RAM_BYTES: usize = 3072;
const BRK_EN: u8 = 0x04;
const TRACK_EN: u8 = 0x80;
const EN_F0_DET: u8 = 0x20;
const EN_RAMINIT: u8 = 0x04;
const STANDBY: u8 = 0x40;
const FOR_EVER: u8 = 15;

/// From GO to the first of the output (TON2).
const START_US: f64 = 400.0;
/// A measurement is there by then; the sheet waits 3 ms.
const DETECT_US: u64 = 2_000;
/// The rate CONT, the brake and the auto sine are made at here: the sheet's unit of time.
const CLOCK_HZ: f64 = 48_000.0;
/// Its output stage, both switches of it.
const BRIDGE_OHM: f64 = 0.63;

/// How often what it does is told: five turns of the motor.
const WINDOW_S: f64 = 5.0 / F0_HZ;
/// How often the accelerometer hears of it while something drives it, in microseconds.
const SHAKE_US: f64 = 250.0;
/// Under this it is still.
const STILL_G: f64 = 0.01;

const PARKED: &str = "GO was written with STANDBY set (register 0x46, bit 6): nothing plays until it is cleared";
const NOT_ON: &str = "samples were written to register 0x32 while it was not playing in RTP, and are lost: write GO first, and do not let its FIFO run dry";
const FULL: &str = "more samples were written than its FIFO has room for, and some are lost: look at FF_AFS (register 0x01, bit 3) before each burst";
const LOCKED: &str = "its memory or its measurements were used without EN_RAMINIT (register 0x45, bit 2): set it first";
const NO_WAVE: &str = "a wave was asked for that is not in its memory";
const TOO_SLOW: &str = "a PWM signal out of 24 to 250 kHz is on its PWM/TRIG1 pin, and is not played";
const STEADY: &str = "it holds the motor with a steady voltage: that only heats it, by its data sheet, since it moves with a wave at its pitch, some 240 Hz";

/// Where a wave of the memory is.
#[derive(Clone, Copy)]
enum Piece {
    Wait(u32),
    Wave { at: usize, end: usize },
}

enum Play {
    Standby,
    Rtp {
        begun: bool,
        half: Option<Half>,
    },
    /// The place in the sequence, how many times that one and all of them have
    /// been played, and what is left of it now.
    Ram {
        slot: usize,
        times: u32,
        rounds: u32,
        piece: Option<Piece>,
    },
    /// The half waves given, the steps of this one, and its sign.
    Cont {
        halves: u32,
        t: f64,
        sign: f64,
    },
    /// The pin that plays it (0 to 2), the wave's next sample and where it begins and ends.
    Trig {
        pin: usize,
        at: usize,
        start: usize,
        end: usize,
    },
    /// The steps of this half wave, its sign, and for how long it has held a voltage up.
    Pwm {
        t: f64,
        sign: f64,
        held: f64,
    },
    Brake {
        halves: u32,
        t: f64,
        volts: f64,
    },
}

/// Half a wave of the auto dynamic sine.
struct Half {
    angle: f64,
    by: f64,
    full: f64,
}

/// What a step puts out.
enum Out {
    Volts(f64),
    /// Nothing yet: it waits for its first sample.
    Waits,
    Over,
}

/// Since the last time it was told.
#[derive(Default)]
struct Window {
    s: f64,
    driven: f64,
    volts: f64,
    square: f64,
    g_square: f64,
}

pub struct Aw86233 {
    reg: [u8; 256],
    ram: Vec<u8>,
    fifo: VecDeque<u8>,
    play: Play,
    /// STOP waits for the end of the wave.
    ending: bool,
    motor: Lra,
    step: Step,
    /// Up to when it has been played, in microseconds.
    at: f64,
    window: Window,
    /// For how long it has driven since GO, in seconds.
    played: f64,
    shown: bool,
    /// When the accelerometer last heard of it.
    shaken: f64,
    /// When a measurement ends.
    detects: Option<u64>,
    /// The levels on TRIG1 to 3, and the duty of the PWM on the first.
    pins: [bool; 3],
    duty: f64,
    said: Vec<&'static str>,
}

impl Default for Aw86233 {
    fn default() -> Self {
        let mut c = Aw86233 {
            reg: [0; 256],
            ram: vec![0; RAM_BYTES],
            fifo: VecDeque::new(),
            play: Play::Standby,
            ending: false,
            motor: Lra::default(),
            step: Step::default(),
            at: 0.0,
            window: Window::default(),
            played: 0.0,
            shown: false,
            shaken: 0.0,
            detects: None,
            pins: [false; 3],
            duty: 0.0,
            said: vec![],
        };
        c.registers();
        c
    }
}

impl Aw86233 {
    /// Whether all the bytes of an access that gets to @reg are its own.
    fn stays(reg: u8) -> bool {
        matches!(reg as usize, RTPDATA | RAMDATA)
    }

    fn registers(&mut self) {
        self.reg = [0; 256];
        for (r, v) in DEFAULTS {
            self.reg[r] = v;
        }
        self.reg[SYSINT] = self.status();
    }

    fn vdd(ctx: &Ctx) -> f64 {
        ctx.cell.mv() / 1000.0
    }

    /// The output for this part of the full scale.
    fn volts(&self, ctx: &Ctx, part: f64) -> f64 {
        const VBAT_REF: [f64; 8] = [3.3, 3.6, 4.0, 4.2, 4.5, 4.8, 5.0, 5.5];
        let vdd = Self::vdd(ctx);
        let full = match self.reg[VBATCTRL] & 0x40 {
            0 => vdd,
            _ => VBAT_REF[(self.reg[DETCFG1] >> 4) as usize & 7],
        };
        (full * part.clamp(-1.0, 1.0)).clamp(-vdd, vdd)
    }

    fn sample(&self, ctx: &Ctx, byte: u8) -> f64 {
        self.volts(ctx, byte as i8 as f64 / 128.0 * self.gain())
    }

    fn gain(&self) -> f64 {
        self.reg[PLAYCFG2] as f64 / 128.0
    }

    /// How fast its clock is for what TRIM_LRA says.
    fn clock(&self) -> f64 {
        let trim = ((self.reg[TRIM_LRA] << 2) as i8 >> 2) as f64;
        1.0 + 0.0024 * trim
    }

    fn wave_hz(&self) -> f64 {
        [24_000.0, 48_000.0, 12_000.0, 12_000.0][self.reg[SYSCTRL2] as usize & 3]
    }

    fn auto_sine(&self) -> bool {
        self.reg[RTPCFG6] & 0x04 != 0
    }

    fn base(&self) -> usize {
        (self.reg[BASE_ADDR] as usize & 15) << 8 | self.reg[BASE_ADDR + 1] as usize
    }

    fn status(&self) -> u8 {
        let mark = |high: u8, low: usize| (high as usize & 15) << 8 | self.reg[low] as usize;
        let almost_empty = self.fifo.len() <= mark(self.reg[FIFO_HIGH] >> 4, FIFO_AEL);
        let almost_full = self.fifo.len() >= mark(self.reg[FIFO_HIGH], FIFO_AFL);
        (self.reg[SYSST] & 1) | (almost_empty as u8) << 4 | (almost_full as u8) << 3
    }

    fn state(&self) -> u8 {
        match self.play {
            Play::Standby => 0,
            Play::Cont { .. } => 6,
            Play::Ram { .. } => 7,
            Play::Rtp { .. } => 8,
            Play::Trig { .. } | Play::Pwm { .. } => 9,
            Play::Brake { .. } => 12,
        }
    }

    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "AW86233", what });
        }
    }

    fn go(&mut self, ctx: &mut Ctx) {
        if self.reg[SYSCTRL2] & STANDBY != 0 {
            return self.odd(ctx, PARKED);
        }
        if !self.goes_first(3) {
            return;
        }
        self.play = match self.reg[PLAYCFG3] & 3 {
            0 => Play::Ram { slot: 0, times: 0, rounds: 0, piece: None },
            1 => Play::Rtp { begun: false, half: None },
            2 => Play::Cont { halves: 0, t: 0.0, sign: 1.0 },
            _ => return,
        };
        self.begins(ctx);
    }

    fn begins(&mut self, ctx: &Ctx) {
        self.fifo.clear();
        self.ending = false;
        self.played = 0.0;
        self.reg[SYSST] &= !1;
        self.motor.ring(START_US / 1e6);
        self.at = ctx.now_us as f64 + START_US;
    }

    /// Whether what @who asks for (TRIG1 to 3, or 3 for GO) goes before what is playing.
    fn goes_first(&self, who: usize) -> bool {
        let rank = |who: usize| ((self.reg[GLBCFG4] >> (2 * who)) & 3, 3 - who);
        match self.play {
            Play::Standby | Play::Brake { .. } => true,
            Play::Trig { pin, .. } => rank(who) >= rank(pin),
            Play::Pwm { .. } => rank(who) >= rank(0),
            _ => rank(who) >= rank(3),
        }
    }

    /// TRGCFG7 and 8 for this pin: its polarity, whether it goes by level, its brake, and whether it stops at once.
    fn trigger(&self, pin: usize) -> (bool, bool, bool, bool) {
        let bits = self.reg[TRGCFG7 + pin / 2] >> [3, 0, 3][pin];
        (bits & 4 != 0, bits & 2 != 0, bits & 1 != 0, self.reg[TRGCFG7 + 1] & [4, 2, 1][pin] != 0)
    }

    fn trig1_mode(&self) -> u8 {
        self.reg[SYSCTRL1] >> 4 & 7
    }

    /// The level on TRIG@n, 1 to 3.
    pub fn trig(&mut self, ctx: &mut Ctx, n: usize, high: bool) {
        self.tick(ctx);
        let pin = n - 1;
        if std::mem::replace(&mut self.pins[pin], high) == high || (pin == 0 && self.trig1_mode() != 3) {
            return;
        }
        let (low, by_level, _, _) = self.trigger(pin);
        let wave = self.reg[TRGCFG1 + pin + if high { 0 } else { 3 }];
        if if by_level { high == low } else { wave & 0x80 == 0 } {
            return; // one that ends, or that nobody asked for
        }
        if self.reg[SYSCTRL2] & STANDBY != 0 {
            return self.odd(ctx, PARKED);
        }
        if !self.goes_first(pin) {
            return;
        }
        match self.wave(wave as usize & 0x7F) {
            Some((at, end)) => {
                self.play = Play::Trig { pin, at, start: at, end };
                self.begins(ctx);
            }
            None => self.odd(ctx, NO_WAVE),
        }
    }

    /// A PWM signal on PWM/TRIG1, of this duty (0 to 1): 0 is the pin at rest.
    pub fn pwm(&mut self, ctx: &mut Ctx, hz: f64, duty: f64) {
        self.tick(ctx);
        if self.trig1_mode() > 1 {
            return;
        }
        if duty > 0.0 && !(24_000.0..=250_000.0).contains(&hz) {
            return self.odd(ctx, TOO_SLOW);
        }
        self.duty = duty.clamp(0.0, 1.0);
        if self.duty > 0.0 && !matches!(self.play, Play::Pwm { .. }) {
            if self.reg[SYSCTRL2] & STANDBY != 0 {
                return self.odd(ctx, PARKED);
            }
            if self.goes_first(0) {
                self.play = Play::Pwm { t: 0.0, sign: 1.0, held: 0.0 };
                self.begins(ctx);
            }
        }
    }

    /// Its INTN pin, which it pulls low while SYSINT has something that SYSINTM lets out.
    pub fn intn(&self) -> bool {
        self.reg[SYSCTRL1] & 1 == 0 || (self.reg[SYSINT] & !self.reg[SYSINTM] & 0x3F) == 0
    }

    fn stop(&mut self, ctx: &mut Ctx) {
        match self.play {
            Play::Standby => {}
            Play::Ram { .. } if self.reg[PLAYCFG3] & 0x08 == 0 => self.ending = true,
            Play::Trig { pin, .. } if !self.trigger(pin).3 => self.ending = true,
            Play::Brake { .. } => self.rest(ctx),
            _ => self.finish(ctx),
        }
    }

    /// What it played is over: it brakes, or rests.
    fn finish(&mut self, ctx: &mut Ctx) {
        // To find the resonance it listens to the motor instead of braking it, and needs BRK_EN all the same.
        let finds = matches!(self.play, Play::Cont { .. }) && self.reg[CONTCFG1] & EN_F0_DET != 0;
        if finds && self.reg[PLAYCFG3] & BRK_EN != 0 && self.motor.g() > STILL_G {
            self.found(DET_F0);
        }
        let its_own = match self.play {
            Play::Trig { pin, .. } => self.trigger(pin).2,
            Play::Pwm { .. } => false, // its duty is what brakes
            _ => true,
        };
        self.fifo.clear();
        if its_own && self.reg[PLAYCFG3] & BRK_EN != 0 && self.reg[BRK_TIME] > 0 && !finds {
            self.play = Play::Brake { halves: 0, t: 0.0, volts: self.brakes(ctx) };
        } else {
            self.rest(ctx);
        }
    }

    fn rest(&mut self, ctx: &mut Ctx) {
        self.play = Play::Standby;
        self.fifo.clear();
        self.reg[SYSST] |= 1;
        self.tell(ctx);
        self.played = 0.0;
    }

    /// The motor's resonance, by its own clock, in two registers.
    fn found(&mut self, r: usize) {
        let n = (384_000.0 * self.clock() / F0_HZ).round() as u16;
        [self.reg[r], self.reg[r + 1]] = n.to_be_bytes();
    }

    fn d2s_gain(&self) -> f64 {
        [1.0, 2.0, 4.0, 5.0, 8.0, 10.0, 20.0, 40.0][self.reg[DETCFG2] as usize & 7]
    }

    /// The voltage of the next half wave of the brake.
    fn brakes(&self, ctx: &Ctx) -> f64 {
        let back = 0.041 * self.motor.g() * (self.reg[BRK_GAIN] & 15) as f64 * self.d2s_gain();
        -self.motor.bemf().signum() * back.min(Self::vdd(ctx))
    }

    /// Where wave @n of its memory begins and ends.
    fn wave(&self, n: usize) -> Option<(usize, usize)> {
        let head = self.base() + 1 + n.checked_sub(1)? * 4;
        let v = self.ram.get(head..head + 4)?;
        let (at, end) = ((v[0] as usize) << 8 | v[1] as usize, (v[2] as usize) << 8 | v[3] as usize);
        (at <= end && end < RAM_BYTES && at > 0).then_some((at, end))
    }

    /// The next piece of the sequence: None at its end.
    fn piece(&mut self, ctx: &mut Ctx, slot: &mut usize, times: &mut u32, rounds: &mut u32) -> Option<Piece> {
        let again = |code: u8, done: u32| code == FOR_EVER || done <= code as u32;
        // It comes round with nothing to play: what loops for ever would never end.
        let mut empty = false;
        loop {
            if *times > 0 {
                let two = self.reg[WAVCFG9 + *slot / 2];
                let code = if slot.is_multiple_of(2) { two >> 4 } else { two & 15 };
                if self.ending {
                    return None;
                }
                if !again(code, *times) {
                    (*slot, *times) = (*slot + 1, 0);
                }
            }
            let what = if *slot < 8 { self.reg[WAVCFG1 + *slot] } else { 0 };
            if what == 0 {
                *rounds += 1;
                if empty || !again(self.reg[WAVCFG13] & 15, *rounds) {
                    return None;
                }
                (*slot, *times, empty) = (0, 0, true);
                continue;
            }
            *times += 1;
            let n = (what & 0x7F) as usize;
            if what & 0x80 != 0 {
                let unit = [1, 8, 64, 512][(self.reg[WAVCFG13] >> 4) as usize & 3];
                if n > 0 {
                    return Some(Piece::Wait(n as u32 * unit));
                }
            } else {
                if let Some((at, end)) = self.wave(n) {
                    return Some(Piece::Wave { at, end });
                }
                self.odd(ctx, NO_WAVE);
            }
            // Nothing in it to repeat.
            (*slot, *times) = (*slot + 1, 0);
        }
    }

    /// What it puts out in the next step.
    fn next(&mut self, ctx: &mut Ctx) -> Out {
        let mut play = std::mem::replace(&mut self.play, Play::Standby);
        let out = match &mut play {
            Play::Standby => Out::Waits,
            Play::Rtp { begun, half } => self.rtp(ctx, begun, half),
            Play::Ram { slot, times, rounds, piece } => loop {
                match piece {
                    Some(Piece::Wait(n)) if *n > 0 => {
                        *n -= 1;
                        break Out::Volts(0.0);
                    }
                    Some(Piece::Wave { at, end }) if *at <= *end => {
                        *at += 1;
                        break Out::Volts(self.sample(ctx, self.ram[*at - 1]));
                    }
                    _ => {
                        *piece = self.piece(ctx, slot, times, rounds);
                        if piece.is_none() {
                            break Out::Over;
                        }
                    }
                }
            },
            Play::Trig { pin, at, start, end } => {
                let (low, by_level, _, at_once) = self.trigger(*pin);
                let lasts = by_level && self.pins[*pin] != low;
                if *at > *end && lasts && !self.ending {
                    *at = *start;
                }
                if *at > *end || (by_level && !lasts && at_once) {
                    Out::Over
                } else {
                    *at += 1;
                    Out::Volts(
                        self.volts(ctx, self.ram[*at - 1] as i8 as f64 / 128.0 * self.reg[TRG_GAIN] as f64 / 128.0),
                    )
                }
            }
            Play::Pwm { t, sign, held } => self.pulsed(ctx, t, sign, held),
            Play::Cont { halves, t, sign } => self.cont(ctx, halves, t, sign),
            Play::Brake { halves, t, volts } => {
                // Its half wave ends when the mass turns, which it looks at once the drive is off.
                if *t > 0.0 && (self.motor.bemf() * *volts >= 0.0 || *t >= CLOCK_HZ / F0_HZ) {
                    (*halves, *t, *volts) = (*halves + 1, 0.0, self.brakes(ctx));
                }
                *t += 1.0;
                match *halves < self.reg[BRK_TIME] as u32 && self.motor.g() > STILL_G {
                    true => Out::Volts(if *t <= self.reg[DRV_WIDTH] as f64 { *volts } else { 0.0 }),
                    false => Out::Over,
                }
            }
        };
        self.play = play;
        out
    }

    fn rtp(&mut self, ctx: &Ctx, begun: &mut bool, half: &mut Option<Half>) -> Out {
        if !self.auto_sine() {
            return match self.fifo.pop_front() {
                Some(b) => {
                    *begun = true;
                    Out::Volts(self.sample(ctx, b))
                }
                None if *begun => Out::Over,
                None => Out::Waits,
            };
        }
        if half.as_ref().is_none_or(|h| h.angle >= std::f64::consts::PI) {
            if self.fifo.len() < 5 {
                return if *begun { Out::Over } else { Out::Waits };
            }
            let b: Vec<f64> = self.fifo.drain(..5).map(|b| b as f64).collect();
            // The next half goes the other way, from where this one ended.
            let (angle, side) =
                half.as_ref().map_or((0.0, 1.0), |h| (h.angle - std::f64::consts::PI, -h.full.signum()));
            // Its steps are of 48 kHz, and at 96 it takes two of them here.
            let twice = if self.reg[RTPCFG6] & 0x08 != 0 { 2.0 } else { 1.0 };
            let by = (b[0] * 256.0 + b[1]).atan2(b[2] * 256.0 + b[3]) * twice;
            *half = Some(Half { angle, by, full: side * b[4] / 128.0 });
            *begun = true;
        }
        let h = half.as_mut().expect("just made");
        h.angle += h.by;
        // One that does not turn would hold the motor for ever: it lasts what the slowest does.
        if h.by <= 0.0 {
            h.angle += std::f64::consts::PI / 400.0;
        }
        Out::Volts(self.volts(ctx, h.full * h.angle.min(std::f64::consts::PI).sin() * self.gain()))
    }

    fn cont(&mut self, ctx: &Ctx, halves: &mut u32, t: &mut f64, sign: &mut f64) -> Out {
        let tracks = self.reg[DRV1_LVL] & TRACK_EN != 0;
        // F_PRE says how long half a wave is, in steps of 48 kHz, and following the motor it is only where to begin.
        let half = (if tracks { self.reg[F_PRE] } else { self.reg[DRV_WIDTH] }).max(1) as f64;
        let turned = self.motor.bemf() * *sign <= 0.0;
        if *t >= if tracks { half * 1.5 } else { half } || (tracks && *t > half / 2.0 && turned) {
            (*halves, *t, *sign) = (*halves + 1, 0.0, -*sign);
            if tracks && *halves > 1 {
                self.found(CONT_F0);
            }
        }
        let first = self.reg[DRV1_TIME] as u32;
        if *halves >= first + self.reg[DRV1_TIME + 1] as u32 {
            return Out::Over;
        }
        let level = self.reg[DRV1_LVL + (*halves >= first) as usize] & 0x7F;
        // Its edges: up from the start of the half wave, and down to its end, as long as it is expected to be.
        let edge = |t: f64| {
            const HZ: [f64; 8] = [200.0, 210.0, 260.0, 280.0, 300.0, 600.0, 700.0, 800.0];
            let code = self.reg[CONTCFG1] as usize & 15;
            let Some(hz) = code.checked_sub(8).map(|i| HZ[i]) else { return 1.0 };
            let angle = (std::f64::consts::TAU * hz * t.max(0.0) / CLOCK_HZ).min(std::f64::consts::FRAC_PI_2);
            if self.reg[CONTCFG1] & 0x10 != 0 {
                1.0 - angle.cos()
            } else {
                angle.sin()
            }
        };
        let lasts = if tracks { CLOCK_HZ / F0_HZ / 2.0 } else { half };
        let shape = edge(*t + 0.5).min(edge(lasts - *t - 0.5));
        *t += 1.0;
        Out::Volts(*sign * self.volts(ctx, shape * level as f64 / 128.0))
    }

    fn pulsed(&self, ctx: &Ctx, t: &mut f64, sign: &mut f64, held: &mut f64) -> Out {
        if self.duty == 0.0 {
            return Out::Over;
        }
        let part = 0.99 * (2.0 * self.duty - 1.0);
        if self.trig1_mode() == 1 {
            *held += 1.0;
            // The most its input and its output may be held, each if it is on, in thirds of a millisecond.
            let cut = |r: usize, over: bool, thirds: u8| {
                self.reg[r] & 0x80 != 0 && over && *held > thirds as f64 / 3000.0 * CLOCK_HZ
            };
            let level = (self.reg[PWMCFG3] & 0x7F) as f64 / 127.0;
            let input = cut(PWMCFG3, part.abs() > level, self.reg[PWMCFG3 + 1]);
            let output = cut(PWMCFG1, part.abs() > 0.98, self.reg[PWMCFG1] & 0x7F);
            return Out::Volts(if input || output { 0.0 } else { self.volts(ctx, part) });
        }
        let half = self.reg[F_PRE].max(1) as f64;
        if *t >= half * 1.5 || (*t > half / 2.0 && self.motor.bemf() * *sign <= 0.0) {
            (*t, *sign) = (0.0, -*sign);
        }
        *t += 1.0;
        let shape = (std::f64::consts::PI * *t * F0_HZ * 2.0 / CLOCK_HZ).min(std::f64::consts::PI).sin();
        Out::Volts(*sign * self.volts(ctx, part * shape))
    }

    /// All that has happened up to now.
    fn advance(&mut self, ctx: &mut Ctx) {
        let now = ctx.now_us as f64;
        if self.at > now + START_US {
            self.at = now; // the time began again: the Kode Dot restarted, and this did not
        }
        while self.at < now {
            if matches!(self.play, Play::Standby) {
                self.coast(ctx, now);
                break;
            }
            let hz = match self.play {
                Play::Rtp { .. } if !self.auto_sine() => self.wave_hz(),
                Play::Ram { .. } | Play::Trig { .. } => self.wave_hz(),
                _ => CLOCK_HZ,
            } * self.clock();
            if self.step.dt() != 1.0 / hz {
                self.step = Step::of(1.0 / hz);
            }
            if self.at + self.step.dt() * 1e6 > now {
                break;
            }
            match self.next(ctx) {
                Out::Volts(v) => {
                    self.motor.push(&self.step, v);
                    let (dt, w) = (self.step.dt(), &mut self.window);
                    self.at += dt * 1e6;
                    self.played += dt;
                    w.driven += dt;
                    w.volts += v * dt;
                    w.square += v * v * dt;
                    if self.at >= self.shaken + SHAKE_US {
                        self.shakes(ctx);
                    }
                    self.lasts(ctx, dt);
                }
                Out::Waits => {
                    self.coast(ctx, now);
                    break;
                }
                Out::Over if matches!(self.play, Play::Brake { .. }) => self.rest(ctx),
                Out::Over => self.finish(ctx),
            }
        }
        if self.detects.is_some_and(|at| ctx.now_us >= at) {
            self.detects = None;
            self.measured(ctx);
        }
    }

    /// Nothing drives it up to @now: the motor rings, until it is still.
    fn coast(&mut self, ctx: &mut Ctx, now: f64) {
        while self.at < now && (self.shown || self.motor.g() > 0.0) {
            let dt = ((now - self.at) / 1e6).min(WINDOW_S - self.window.s).max(1e-6);
            self.motor.ring(dt);
            self.at += dt * 1e6;
            self.lasts(ctx, dt);
        }
        self.at = now;
    }

    /// Tell the accelerometer how it goes.
    fn shakes(&mut self, ctx: &mut Ctx) {
        self.shaken = self.at;
        ctx.shakes.push((self.at as u64, self.motor.shake()));
    }

    fn lasts(&mut self, ctx: &mut Ctx, dt: f64) {
        let w = &mut self.window;
        w.s += dt;
        w.g_square += self.motor.g().powi(2) * dt;
        if w.s >= WINDOW_S - 1e-9 {
            self.tell(ctx);
        }
    }

    /// How it has been since the last time.
    fn tell(&mut self, ctx: &mut Ctx) {
        let w = std::mem::take(&mut self.window);
        if w.s == 0.0 {
            return;
        }
        // Less than a turn of the motor is not a wave yet.
        let volts = (w.square / w.driven.max(1.0 / F0_HZ)).sqrt();
        if w.driven > WINDOW_S * 0.99 && volts > 0.2 && (w.volts / w.driven).abs() > volts / 2.0 {
            self.odd(ctx, STEADY);
        }
        let mut g = (w.g_square / w.s).sqrt();
        if w.driven == 0.0 && self.motor.g() < STILL_G {
            self.motor.still();
            g = 0.0;
        }
        if self.shown || w.driven > 0.0 {
            self.shakes(ctx);
        }
        let on = w.driven > 0.0 || g > 0.0;
        if on || self.shown {
            self.shown = on;
            ctx.events.push(Event::Haptic {
                mv: (volts * 1000.0).round() as u16,
                ma: (volts * 1000.0 / (OHM + BRIDGE_OHM)).round() as u16,
                mg: (g * 1000.0).round() as u16,
                ms: if w.driven > 0.0 { (self.played * 1000.0).ceil().min(65535.0) as u16 } else { 0 },
            });
        }
    }

    /// The result of a measurement, 10 bits, in the registers of the mean and of the last.
    fn measured(&mut self, ctx: &Ctx) {
        let code = match (self.reg[DETCFG2] >> 3) & 15 {
            0 => Self::vdd(ctx) * 1023.0 / 6.1,
            3 => OHM * 1023.0 * self.d2s_gain() / 610.0,
            _ => 0.0, // the output's own offset: none
        };
        let [high, low] = (code.round().min(1023.0) as u16).to_be_bytes();
        self.reg[DETRD1..DETRD1 + 3].copy_from_slice(&[high << 2 | high, low, low]);
    }

    /// The memory's address, which goes on by itself.
    fn ram_at(&mut self) -> usize {
        let at = ((self.reg[RAMADDR] as usize & 15) << 8 | self.reg[RAMADDR + 1] as usize) % RAM_BYTES;
        [self.reg[RAMADDR], self.reg[RAMADDR + 1]] = (((at + 1) % RAM_BYTES) as u16).to_be_bytes();
        at
    }

    fn ram_open(&mut self, ctx: &mut Ctx) -> bool {
        let open = self.reg[SYSCTRL1] & EN_RAMINIT != 0;
        if !open {
            self.odd(ctx, LOCKED);
        }
        open
    }

    fn set(&mut self, ctx: &mut Ctx, r: usize, v: u8) {
        match r {
            RSTCFG if v == 0xAA => {
                if !matches!(self.play, Play::Standby) {
                    self.rest(ctx);
                }
                self.detects = None;
                self.registers(); // and its memory stays
            }
            RSTCFG | SYSST | SYSINT | SYSST2 | DET_F0..=0x27 | GLBRD5 | DETRD1..=0x53 | CHIPID_H | CHIPID_L => {}
            PLAYCFG4 if v & 2 != 0 => self.stop(ctx),
            PLAYCFG4 if v & 1 != 0 => self.go(ctx),
            PLAYCFG4 => {}
            RTPDATA if !matches!(self.play, Play::Rtp { .. }) => self.odd(ctx, NOT_ON),
            RTPDATA if self.fifo.len() >= self.base().min(RAM_BYTES) => self.odd(ctx, FULL),
            RTPDATA => self.fifo.push_back(v),
            RAMDATA => {
                if self.ram_open(ctx) {
                    let at = self.ram_at();
                    self.ram[at] = v;
                }
            }
            _ => {
                self.reg[r] = v;
                if r == SYSCTRL2 && v & STANDBY != 0 && !matches!(self.play, Play::Standby) {
                    self.rest(ctx);
                }
                if r == DETCFG1 && v & 3 == 1 && self.ram_open(ctx) {
                    self.detects = Some(ctx.now_us + DETECT_US);
                }
            }
        }
        // What was so at any time since it was last read.
        self.reg[SYSINT] |= self.status();
    }

    /// Time goes on.
    pub fn tick(&mut self, ctx: &mut Ctx) {
        self.advance(ctx);
        self.reg[SYSINT] |= self.status();
    }
}

impl Chip for Aw86233 {
    fn addr(&self) -> u8 {
        0x5A
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        *self = Self::default();
        self.at = ctx.now_us as f64;
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        self.tick(ctx);
        let mut r = reg;
        for &b in v {
            self.set(ctx, r as usize, b);
            r = r.wrapping_add(!Self::stays(r) as u8);
        }
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        self.tick(ctx);
        let mut r = reg;
        for b in v {
            *b = match r as usize {
                SYSST => self.status(),
                SYSINT => {
                    let now = self.status();
                    std::mem::replace(&mut self.reg[SYSINT], now)
                }
                GLBRD5 => self.state(),
                RAMDATA if self.ram_open(ctx) => {
                    let at = self.ram_at();
                    self.ram[at]
                }
                r => self.reg[r],
            };
            r = r.wrapping_add(!Self::stays(r) as u8);
        }
        true
    }

    fn after(&self, reg: u8, n: usize) -> u8 {
        (0..n).fold(reg, |r, _| r.wrapping_add(!Self::stays(r) as u8))
    }
}
