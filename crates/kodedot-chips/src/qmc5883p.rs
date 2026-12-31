//! The magnetometer, QMC5883P (U5), as its data sheet has it (QST,
//! QST-PD-B002-22 revision E): every register and mode, whoever writes them,
//! and not only what kode-sdk's kdrv_qmc5883p does with it. It is not the
//! QMC5883L: neither its address nor its registers are.
//!
//! What it measures is [`Motion`](crate::Motion)'s field and that of the board's
//! own magnets, on its own axes: its x looks to the glass's bottom and its y to
//! its right, as kode-sdk's board map has it. In the range that CTRL2 chose: counts clipped to 16 bits, and OVFL past
//! 30 000 of them. Normal mode measures at CTRL1's rate, continuous mode as
//! fast as it can, single mode once. The data stays until the next.
//!
//! Where the data sheet does not say:
//! - OSR2 is the mean of the last measurements, as a real one's noise shows.
//! - The first measurement is one period after the mode is set.
//! - Continuous mode goes at 1500 Hz, the most its table gives, whatever OSR1.
//! - The self-test's data comes 4 ms after it is asked for (it says to wait
//!   5), and moves each axis by 1.5 G: it gives no figure.
//! - A mode that measures starts with nothing ready: what the one before left
//!   (the self-test's data) is not told as new.
//! - What the bits of register 29h do. Every example of it writes 06h there,
//!   and the axes here are those; without it, that is told.
//! - Its other registers: they read 0 and take nothing.
//!
//! The magnets (the speaker's and the back connector's) and the noise are those
//! of a real Kode Dot (tools/motion_bench); another one has others. The iron
//! round it bent the field by less than 2 %, and the vibration motor did not
//! move it: neither is here.
//!
//! It has no offset that set and reset would take away. Of its pins, only the
//! bus does anything a program sees: it has no interrupt and one address.

use std::collections::VecDeque;

use crate::noise::Noise;
use crate::{Chip, Ctx, Event};

const CHIP_ID: u8 = 0x00;
const X_LSB: u8 = 0x01;
const Z_MSB: u8 = 0x06;
const STATUS: u8 = 0x09;
const CTRL1: u8 = 0x0A;
const CTRL2: u8 = 0x0B;
const SIGN: u8 = 0x29;

const DRDY: u8 = 0x01;
const OVFL: u8 = 0x02;
const MODE: u8 = 0x03;
const SUSPEND: u8 = 0;
const NORMAL: u8 = 1;
const SINGLE: u8 = 2;
const CONTINUOUS: u8 = 3;
const SELF_TEST: u8 = 0x40;
const SOFT_RESET: u8 = 0x80;
const OVER: i64 = 30_000;
const FASTEST_HZ: u64 = 1500;
const SELF_TEST_US: u64 = 4_000;
/// What the magnets of the board add, milligauss.
/// The same board has read another amount too: see tools/motion_bench.
const MAGNETS_MG: [f64; 3] = [385.0, -385.0, -224.0];
/// Its noise at the most of OSR1, milligauss, rms, and what each step less multiplies it by.
const NOISE_MG: [f64; 3] = [4.3, 4.0, 6.8];
const NOISIER: f64 = 1.3;
/// What the self-test adds, milligauss: the data sheet's arithmetic subtracts X the other way round.
const STIMULUS_MG: [i32; 3] = [-1500, 1500, 1500];

const ODD_MODE: &str =
    "its mode was changed from one that measures to another: its data sheet asks for suspend (CTRL1 at 0) in between";
const ODD_SELF_TEST: &str =
    "a self-test was asked for outside continuous mode, the only one that has it: nothing happens";
const ODD_SIGN: &str = "it measures without 06h in register 29h, which every example of its data sheet writes first: the signs of the axes may be others";

pub struct Qmc5883p {
    ctrl1: u8,
    ctrl2: u8,
    sign: u8,
    status: u8,
    data: [i16; 3],
    /// The last eight measured, for OSR2.
    last: VecDeque<[f64; 3]>,
    /// When the mode was set, and the measurements since.
    began: u64,
    n: u64,
    /// When the self-test's data comes.
    test_at: Option<u64>,
    noise: Noise,
    said: Vec<&'static str>,
}

impl Default for Qmc5883p {
    fn default() -> Self {
        Qmc5883p {
            ctrl1: 0,
            ctrl2: 0,
            sign: 0,
            status: 0,
            data: [0; 3],
            last: VecDeque::new(),
            began: 0,
            n: 0,
            test_at: None,
            noise: Noise::new(0x5883),
            said: vec![],
        }
    }
}

impl Qmc5883p {
    fn mode(&self) -> u8 {
        self.ctrl1 & MODE
    }

    fn rate_hz(&self) -> u64 {
        match self.mode() {
            NORMAL => [10, 50, 100, 200][((self.ctrl1 >> 2) & 3) as usize],
            _ => FASTEST_HZ,
        }
    }

    /// Counts a gauss: +-30, +-12, +-8, +-2 G.
    fn lsb_per_g(&self) -> i64 {
        [1000, 2500, 3750, 15000][((self.ctrl2 >> 2) & 3) as usize]
    }

    /// OSR2: how many of its last measurements each one is the mean of.
    fn averaged(&self) -> u64 {
        1 << (self.ctrl1 >> 6)
    }

    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "QMC5883P", what });
        }
    }

    fn measure(&mut self, ctx: &Ctx, add: [i32; 3]) {
        let n = self.noise.three();
        let noisier = NOISIER.powi(((self.ctrl1 >> 4) & 3) as i32);
        let own = [0, 1, 2].map(|i| if ctx.perfect { 0.0 } else { MAGNETS_MG[i] + n[i] * NOISE_MG[i] * noisier });
        let [x, y, z] = ctx.motion.mag_mg;
        let field = [-y, x, z];
        self.last.push_front([0, 1, 2].map(|i| (field[i] + add[i]) as f64 + own[i]));
        self.last.truncate(self.averaged() as usize);
        let v = [0, 1, 2].map(|i| {
            let mg = self.last.iter().map(|v| v[i]).sum::<f64>() / self.last.len() as f64;
            (mg * self.lsb_per_g() as f64 / 1000.0).round() as i64
        });
        self.data = v.map(|v| v.clamp(i16::MIN as i64, i16::MAX as i64) as i16);
        self.status |= DRDY;
        if v.iter().any(|v| v.abs() > OVER) {
            self.status |= OVFL;
        }
    }

    /// Time goes on: the last measurement until now. The field changes only
    /// when it is told, so those before it were the same.
    pub fn run(&mut self, ctx: &mut Ctx) {
        if let Some(at) = self.test_at {
            if at <= ctx.now_us {
                self.measure(ctx, STIMULUS_MG);
                self.test_at = None;
                self.ctrl2 &= !SELF_TEST;
                self.ctrl1 &= !MODE;
            }
            return;
        }
        if self.mode() == SUSPEND {
            return;
        }
        let n = ctx.now_us.saturating_sub(self.began) * self.rate_hz() / 1_000_000;
        if n > self.n {
            for _ in 0..(n - self.n).min(self.averaged()) {
                self.measure(ctx, [0; 3]);
            }
            self.n = n;
            if self.mode() == SINGLE {
                self.ctrl1 &= !MODE;
            }
        }
    }

    fn one(&mut self, reg: u8) -> u8 {
        match reg {
            CHIP_ID => 0x80,
            X_LSB..=Z_MSB => {
                let i = (reg - X_LSB) as usize;
                self.data[i / 2].to_le_bytes()[i % 2]
            }
            STATUS => std::mem::take(&mut self.status),
            CTRL1 => self.ctrl1,
            CTRL2 => self.ctrl2,
            SIGN => self.sign,
            _ => 0,
        }
    }

    fn put(&mut self, ctx: &mut Ctx, reg: u8, v: u8) {
        match reg {
            CTRL1 => {
                let was = std::mem::replace(&mut self.ctrl1, v);
                let (from, to) = (was & MODE, v & MODE);
                if from != SUSPEND && to != SUSPEND && from != to {
                    self.odd(ctx, ODD_MODE);
                }
                if to != SUSPEND && self.sign != 0x06 {
                    self.odd(ctx, ODD_SIGN);
                }
                if to != CONTINUOUS {
                    self.test_at = None;
                    self.ctrl2 &= !SELF_TEST;
                }
                // The same again leaves it measuring as it was; a single one is another.
                if was != v || to == SINGLE {
                    self.began = ctx.now_us;
                    self.n = 0;
                    self.last.clear();
                }
                if to != SUSPEND && from != to {
                    self.status = 0;
                }
            }
            CTRL2 if v & SOFT_RESET != 0 => {
                *self = Qmc5883p { said: std::mem::take(&mut self.said), ..Self::default() };
            }
            CTRL2 => {
                self.ctrl2 = v;
                self.test_at = None;
                if v & SELF_TEST != 0 {
                    if self.mode() == CONTINUOUS {
                        self.test_at = Some(ctx.now_us + SELF_TEST_US);
                    } else {
                        self.ctrl2 &= !SELF_TEST;
                        self.odd(ctx, ODD_SELF_TEST);
                    }
                }
            }
            SIGN => self.sign = v,
            _ => {}
        }
    }
}

impl Chip for Qmc5883p {
    fn addr(&self) -> u8 {
        0x2C
    }

    fn reset(&mut self, _ctx: &mut Ctx) {
        *self = Self::default();
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        self.run(ctx);
        for (i, &b) in v.iter().enumerate() {
            self.put(ctx, reg.wrapping_add(i as u8), b);
        }
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        self.run(ctx);
        for (i, b) in v.iter_mut().enumerate() {
            *b = self.one(reg.wrapping_add(i as u8));
        }
        true
    }
}
