//! The codec, ES8311, as its data sheet (Everest, ES8311, revision 10) and
//! its user guide (revision 1.11) have it: every register that does something
//! to the sound, whoever writes it, and not only what kode-sdk's driver does.
//!
//! Sound goes through here a sample at a time. [`Es8311::dac`] takes what the
//! P4 sends and gives the voltage between OUTP and OUTN; [`Es8311::adc`] takes
//! the voltage between MIC1P and MIC1N and gives what the converter makes of
//! it; [`Es8311::slots`] puts that in the two slots that the P4 reads. All of
//! them are fractions of full scale, 1 Vrms of a sine for the ADC.
//!
//! What a board chooses is here too, and the Kode Dot leaves some of it unused:
//! - CE is the address's last bit ([`Es8311::with_ce`]); the board has it low.
//! - MIC1P takes the data of a digital microphone ([`Input::Digital`]), its clock
//!   on SCLK; the board's is analog.
//! - It gives the I2S its clocks as the master ([`Es8311::clocks`]).
//! - OUTP and OUTN are the same with opposite signs: a board that takes one of
//!   them alone gets half. HPSW (0x13, bit 4) is for a headphone of 16 or 32 ohm
//!   there, and does nothing to a light load such as an amplifier's input.
//!
//! Where the data sheet does not say, or says two things:
//! - The equalizers' coefficients: neither paper gives their format, only a
//!   tool that Everest sends. It is six powers of two with their signs
//!   ([`coefficient`]): the sheet of an older codec of theirs, ES8388, writes
//!   the value of zero in fields of 5 bits, and others who measured the filters
//!   of an ES8311 (autana) and who publish what Everest gave them (Firia Labs)
//!   have the same. The filters add their feedback, and are taken to be before
//!   the volume: the ADC's after the high-pass one, the DAC's first of all.
//! - PDN_VREF (0x0D, bit 2) is "1, enable" in its text. Every driver runs the
//!   chip with it at 0 and sleeps with it at 1, as its name says: so here.
//! - A high-pass stage's coefficient n is a pole at 2^-n. With kode-sdk's 0x0A
//!   the start of a recording dies away as Kode measured on its board.
//! - The ADC's input is at a rail for [`START_MS`] once it is powered: in Kode's
//!   measurement a recording starts at -12 dBFS, and is quiet 0.1 s later.
//! - The amplitude goes with the fourth power of ADC_OSR, which is the order
//!   that fits the ADC_SCALE in the guide's table of clocks.
//! - The gain of the ALC and the DRC takes one step of 0.25 dB a window, or a
//!   step of the ramp if that is slower, by the peak of the window.
//! - The noise gate of the automute looks at the sound before the volume.
//! - FLAG_CSM reads 7 with the state machine on, 0 with it off.
//!
//! Not modelled, as nothing says what they do to the sound: DAC_OFFSET (0x33),
//! the times of the power-up sequence (0x0B, 0x0C), the bias settings (0x10,
//! 0x11) and the loss of the low-power modes (0x0F).

use crate::{Chip, Ctx};

const REG_RESET: usize = 0x00;
const REG_CLK_ON: usize = 0x01;
const REG_CLK_PRE: usize = 0x02;
const REG_ADC_OSR: usize = 0x03;
const REG_CLK_DIV: usize = 0x05;
const REG_CLK_BCLK: usize = 0x06;
const REG_TRISTATE: usize = 0x07;
const REG_CLK_LRCK: usize = 0x08;
const REG_SDP_IN: usize = 0x09;
const REG_SDP_OUT: usize = 0x0A;
const REG_POWER: usize = 0x0D;
const REG_ADC_POWER: usize = 0x0E;
const REG_DAC_POWER: usize = 0x12;
const REG_MIC: usize = 0x14;
const REG_ADC_RAMP: usize = 0x15;
const REG_ADC_SCALE: usize = 0x16;
const REG_ADC_VOL: usize = 0x17;
const REG_ALC: usize = 0x18;
const REG_ALC_LEVEL: usize = 0x19;
const REG_AUTOMUTE: usize = 0x1A;
const REG_HPF1: usize = 0x1B;
const REG_HPF2: usize = 0x1C;
const REG_DAC_MUTE: usize = 0x31;
const REG_DAC_VOL: usize = 0x32;
const REG_DRC: usize = 0x34;
const REG_DRC_LEVEL: usize = 0x35;
const REG_DAC_RAMP: usize = 0x37;
const REG_ROUTE: usize = 0x44;
const REG_INI: usize = 0xFA;
const REG_FLAGS: usize = 0xFC;
const REG_ID1: usize = 0xFD;

/// What is not 0 after a reset of the registers.
const DEFAULTS: [(usize, u8); 18] = [
    (REG_RESET, 0x1F),
    (REG_CLK_ON, 0x03),
    (REG_ADC_OSR, 0x10),
    (0x04, 0x10),
    (0x06, 0x03),
    (0x08, 0xFF),
    (0x0C, 0x20),
    (REG_POWER, 0xFC),
    (REG_ADC_POWER, 0x6A),
    (0x10, 0x13),
    (0x11, 0x7C),
    (REG_DAC_POWER, 0x02),
    (0x13, 0x40),
    (REG_MIC, 0x10),
    (REG_ADC_SCALE, 0x04),
    (REG_HPF1, 0x0C),
    (REG_HPF2, 0x4C),
    (REG_DAC_RAMP, 0x08),
];

/// The targets of the ALC and the DRC, dBFS.
const LEVELS_DB: [f64; 16] =
    [-30.1, -24.1, -20.6, -18.1, -16.1, -14.5, -13.2, -12.0, -11.0, -10.1, -9.3, -8.5, -7.8, -7.2, -6.6, -6.0];
/// The noise gates of the automute, dBFS.
const GATES_DB: [f64; 16] =
    [-96.0, -90.0, -84.0, -78.0, -72.0, -66.0, -60.0, -54.0, -51.0, -48.0, -45.0, -42.0, -39.0, -36.0, -33.0, -30.0];
/// The volumes' bottom, and their steps from there.
const BOTTOM_DB: f64 = -95.5;
const STEP_DB: f64 = 0.25;

/// What DIV_BCLK divides by from 20 on; under it, by one more than it says.
const BCLK_BY: [u8; 12] = [22, 24, 25, 30, 32, 33, 34, 36, 44, 48, 66, 72];

/// How long the ADC's input takes to come off its rail.
const START_MS: u32 = 36;
/// The registers have to be so for this long before anything is said of them:
/// a chip half set up is not set up wrong.
const SETTLES_US: u64 = 100_000;

/// The MCLK that a P4 gives, in times the sample rate (i2s_mclk_multiple_t).
const MCLKS: [u32; 9] = [128, 192, 256, 384, 512, 576, 768, 1024, 1152];

/// The equalizers' coefficients, where each starts in the registers: B0, B1, B2,
/// A1, A2 of the ADC's, and B0, B1, A1 of the DAC's.
const ADC_EQ: [usize; 5] = [0x1D, 0x29, 0x2D, 0x21, 0x25];
const DAC_EQ: [usize; 3] = [0x38, 0x3C, 0x40];

/// A coefficient of an equalizer: 30 bits, six fields of 5. Each is a power of
/// two, 2^-n with n in its lower 4 bits, and the fifth is its sign. So 0 is
/// written as pairs that cancel out, and a word of zeros is 6.
pub fn coefficient(word: u32) -> f64 {
    let field = |i: u32| {
        let f = word >> (5 * i) & 31;
        let v = 1.0 / (1u32 << (f & 15)) as f64;
        if f & 16 != 0 {
            -v
        } else {
            v
        }
    };
    (0..6).map(field).sum()
}

/// One of the equalizers: a filter of the second order.
#[derive(Default)]
struct Equalizer {
    /// B0, B1, B2, A1, A2.
    by: [f64; 5],
    /// The last two in, and the last two out.
    x: [f64; 2],
    y: [f64; 2],
}

impl Equalizer {
    fn pass(&mut self, v: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = self.by;
        // It holds no more than full scale: a filter that grows ends up there.
        let out = (b0 * v + b1 * self.x[0] + b2 * self.x[1] + a1 * self.y[0] + a2 * self.y[1]).clamp(-1.0, 1.0);
        self.x = [v, self.x[0]];
        self.y = [out, self.y[0]];
        out
    }

    fn forget(&mut self) {
        (self.x, self.y) = ([0.0; 2], [0.0; 2]);
    }
}

fn times(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// @v in a word of @bits, what does not fit cut off.
fn word(v: f64, bits: u32) -> f64 {
    let one = (1u64 << (bits - 1)) as f64;
    (v * one).floor().clamp(-one, one - 1.0) / one
}

/// A volume that is set, or that the ALC or the DRC moves, and its soft ramp.
struct Gain {
    db: f64,
    by: f64,
    /// Samples since its last step.
    since: u32,
    /// The window it looks at the sound in: its peak and how much is gone.
    peak: f64,
    seen: u32,
}

impl Default for Gain {
    fn default() -> Self {
        Gain { db: BOTTOM_DB, by: times(BOTTOM_DB), since: 0, peak: 0.0, seen: 0 }
    }
}

impl Gain {
    fn set(&mut self, db: f64) {
        if db != self.db {
            self.db = db;
            self.by = times(db);
        }
    }

    /// One sample through it. @volume is the register, @ramp the code of the
    /// soft ramp, @auto the register of the ALC or DRC, @levels its targets.
    fn pass(&mut self, v: f64, volume: u8, ramp: u8, auto: u8, levels: u8) -> f64 {
        let top = BOTTOM_DB + volume as f64 * 0.5;
        let every = if ramp == 0 { 1 } else { 2u32 << ramp };
        self.since = self.since.saturating_add(1);
        if auto & 0x80 != 0 {
            self.peak = self.peak.max(v.abs());
            self.seen += 1;
            if self.seen >= (2 << (auto & 15)) && self.since >= every {
                let level = 20.0 * (self.peak * self.by).max(1e-9).log10();
                (self.peak, self.seen, self.since) = (0.0, 0, 0);
                if level > LEVELS_DB[(levels >> 4) as usize] {
                    self.set((self.db - STEP_DB).max(BOTTOM_DB));
                } else if level < LEVELS_DB[(levels & 15) as usize] {
                    self.set(self.db + STEP_DB);
                }
            }
            // The volume is the most it may reach.
            self.set(self.db.min(top));
        } else if ramp == 0 {
            self.set(top);
        } else if self.since >= every {
            self.since = 0;
            self.set(self.db + (top - self.db).clamp(-STEP_DB, STEP_DB));
        }
        (v * self.by).clamp(-1.0, 1.0)
    }
}

/// What a board has at MIC1P and MIC1N.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// A voltage between them.
    Analog(f64),
    /// The data of one or two digital microphones on MIC1P: what is there at
    /// each rising edge of their clock, and at each falling one.
    Digital([f64; 2]),
}

/// Where the words are in a frame of the serial port, by its registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    pub bits: u32,
    /// Bits after LRCK's edge until a word starts.
    pub after: u32,
    /// LRCK's level for the left one. The DSP formats start both at one rise.
    pub left_high: bool,
    pub dsp: bool,
}

/// What the P4's side of the serial port is like.
#[derive(Clone, Copy, PartialEq)]
struct Frame {
    rate: u32,
    /// Bits of a whole frame, all its slots.
    bits: u32,
}

pub struct Es8311 {
    /// CE's level.
    ce: bool,
    reg: [u8; 256],
    frame: Option<Frame>,
    /// The periods of MCLK in a frame, if that is known.
    mclk: Option<u32>,
    dac_eq: Equalizer,
    adc_eq: Equalizer,
    dac: Gain,
    adc: Gain,
    /// The DC that each stage of the high-pass filter takes off.
    offset: [f64; 2],
    /// Samples of the ADC left at the rail, and whether it was powered.
    start: u32,
    powered: bool,
    /// Samples in a row under the noise gate.
    under: u32,
    automuted: bool,
    /// When it was last written to, and what it was said to do oddly.
    written_us: u64,
    said: Vec<&'static str>,
}

fn defaults() -> [u8; 256] {
    let mut reg = [0; 256];
    for (r, v) in DEFAULTS {
        reg[r] = v;
    }
    [reg[REG_ID1], reg[REG_ID1 + 1]] = [0x83, 0x11];
    reg
}

impl Default for Es8311 {
    fn default() -> Self {
        Es8311 {
            ce: false,
            reg: defaults(),
            frame: None,
            mclk: None,
            dac_eq: Equalizer::default(),
            adc_eq: Equalizer::default(),
            dac: Gain::default(),
            adc: Gain::default(),
            offset: [0.0; 2],
            start: 0,
            powered: false,
            under: 0,
            automuted: false,
            written_us: 0,
            said: vec![],
        }
    }
}

impl Es8311 {
    /// One with CE at @ce.
    pub fn with_ce(ce: bool) -> Self {
        Es8311 { ce, ..Self::default() }
    }

    fn has(&self, reg: usize, bits: u8) -> bool {
        self.reg[reg] & bits != 0
    }

    /// The digital side runs but for what @resets holds: the state machine is
    /// on, and so are its clocks (@clocks of register 1).
    fn runs(&self, resets: u8, clocks: u8) -> bool {
        let on = self.reg[REG_CLK_ON];
        // The master clock is the bit clock, or it comes in on MCLK's pin.
        let master = on & 0x80 != 0 || on & 0x20 != 0 && self.mclk != Some(0);
        self.has(REG_RESET, 0x80) && !self.has(REG_RESET, 0x18 | resets) && master && on & clocks == clocks
    }

    fn dac_runs(&self) -> bool {
        self.runs(0x01, 0x15)
    }

    fn adc_runs(&self) -> bool {
        self.runs(0x02, 0x1A)
    }

    /// Its references are up but for what @off powers down (register 0x0D).
    fn biased(&self, off: u8) -> bool {
        !self.has(REG_POWER, 0xC4 | off) && self.has(REG_POWER, 0x03)
    }

    fn dac_powered(&self) -> bool {
        self.biased(0x08) && !self.has(REG_DAC_POWER, 0x02)
    }

    fn adc_powered(&self) -> bool {
        self.biased(0x30) && !self.has(REG_ADC_POWER, 0x70)
    }

    /// The DAC gives a voltage, whatever it is.
    pub fn plays(&self) -> bool {
        self.dac_runs() && self.dac_powered() && !self.has(REG_DAC_MUTE, 0x60)
    }

    /// The ADC gives samples of its input.
    pub fn listens(&self) -> bool {
        self.adc_runs() && self.adc_powered()
    }

    /// The DAC plays the ADC, and not what the P4 sends (ADC2DAC_SEL).
    pub fn loops(&self) -> bool {
        self.has(REG_ROUTE, 0x80)
    }

    /// What it gives on SCLK and LRCK as the master of the I2S, in Hz, with
    /// @mclk_hz at its MCLK. None when it leaves them to the other end.
    pub fn clocks(&self, mclk_hz: u32) -> Option<(f64, f64)> {
        let [on, pre, by] = [self.reg[REG_CLK_ON], self.reg[REG_CLK_PRE], self.reg[REG_CLK_BCLK] & 31];
        // The master block out of reset, and MCLK in: SCLK cannot be its own source.
        let master = self.has(REG_RESET, 0x40) && self.runs(0x04, 0x10) && on & 0xA0 == 0x20;
        let lrck = (self.reg[REG_TRISTATE] as u32 & 15) << 8 | self.reg[REG_CLK_LRCK] as u32;
        if !master || self.has(REG_TRISTATE, 0x20) || lrck == 0 {
            return None;
        }
        let own = mclk_hz as f64 * (1 << ((pre >> 3) & 3)) as f64 / ((pre >> 5) + 1) as f64;
        let by = if by < 20 { by + 1 } else { BCLK_BY[by as usize - 20] };
        Some((own / by as f64, own / (lrck + 1) as f64))
    }

    /// As the master it gives the P4 the rate it was set for, and room for its bits.
    /// With an MCLK that is not known, any that the P4 can give will do.
    fn leads(&self) -> bool {
        self.frame.is_none_or(|f| {
            let is = |(sclk, lrck): (f64, f64)| (lrck - f.rate as f64).abs() < 1.0 && sclk >= (f.rate * f.bits) as f64;
            self.mclks().any(|m| self.clocks(f.rate * m).is_some_and(is))
        })
    }

    /// The MCLKs that there may be, in times the sample rate.
    fn mclks(&self) -> impl Iterator<Item = u32> {
        let known = self.mclk;
        MCLKS.into_iter().filter(move |_| known.is_none()).chain(known)
    }

    /// The gain between MIC1 and the ADC (its PGA), if they are joined: it is
    /// the only pair the chip's package has.
    fn pga(&self) -> f64 {
        if self.has(REG_MIC, 0x10) {
            times(3.0 * (self.reg[REG_MIC] & 15).min(10) as f64)
        } else {
            0.0
        }
    }

    fn word_bits(&self, reg: usize) -> u32 {
        [24, 20, 18, 16, 32, 24, 24, 24][(self.reg[reg] as usize >> 2) & 7]
    }

    /// What its pin MCLK has, in periods a frame: 0 for nothing, and None when
    /// that is not known.
    pub fn mclk(&mut self, a_frame: Option<u32>) {
        self.mclk = a_frame;
    }

    /// The words that it reads from the P4, and the ones that it sends.
    pub fn words(&self) -> [Words; 2] {
        [REG_SDP_IN, REG_SDP_OUT].map(|reg| {
            let (format, lrp) = (self.reg[reg] & 3, self.has(reg, 0x20));
            // The guide has no format 2: here as 0, I2S.
            let dsp = format == 3;
            Words {
                bits: self.word_bits(reg),
                after: match format {
                    1 => 0,
                    3 => u32::from(!lrp),
                    _ => 1,
                },
                left_high: dsp || (format == 1) != lrp,
                dsp,
            }
        })
    }

    /// The serial port's frames: @rate of them a second, of @bits.
    pub fn frames(&mut self, rate: u32, bits: u32) {
        self.frame = Some(Frame { rate, bits });
    }

    /// One frame that the P4 sends: what comes out between OUTP and OUTN.
    pub fn dac(&mut self, left: f64, right: f64) -> f64 {
        let serial = self.reg[REG_SDP_IN];
        // LRCK the other way round (not in the DSP modes).
        if serial & 0x20 != 0 && serial & 3 != 3 {
            self.takes(right, left)
        } else {
            self.takes(left, right)
        }
    }

    /// [`Es8311::dac`] of what it takes for the left word and for the right one.
    pub fn takes(&mut self, left: f64, right: f64) -> f64 {
        let serial = self.reg[REG_SDP_IN];
        // SDP_IN_SEL.
        let v = if serial & 0x40 != 0 { 0.0 } else { [left, right][usize::from(serial >> 7)] };
        self.convert(word(v, self.word_bits(REG_SDP_IN)))
    }

    /// One sample through the DAC: [`Es8311::dac`]'s, or the ADC's own.
    pub fn convert(&mut self, v: f64) -> f64 {
        if !self.dac_runs() {
            return 0.0;
        }
        let [volume, ramp, auto, levels] =
            [self.reg[REG_DAC_VOL], self.reg[REG_DAC_RAMP] >> 4, self.reg[REG_DRC], self.reg[REG_DRC_LEVEL]];
        let v = if self.has(REG_DAC_RAMP, 0x08) { v } else { self.dac_eq.pass(v) };
        let v = self.dac.pass(v, volume, ramp, auto, levels);
        match (self.plays(), self.has(REG_DAC_MUTE, 0x10)) {
            (false, _) => 0.0,
            (true, false) => v,
            (true, true) => -v,
        }
    }

    /// One sample of what is at MIC1P and MIC1N, and @noise, the converter's
    /// own: what the ADC makes of it.
    pub fn adc(&mut self, mic: Input, noise: f64) -> f64 {
        if !self.listens() {
            self.powered &= self.adc_powered();
            return 0.0;
        }
        if !self.powered {
            self.powered = true;
            self.start = self.frame.map_or(0, |f| f.rate / 1000 * START_MS);
        }
        let starts = self.start > 0;
        self.start = self.start.saturating_sub(1);
        // With DMIC_ON the converter is left out, and DMIC_SENSE says which edge
        // it reads. An analog microphone gives no data, nor a digital one a voltage.
        let mut v = match (self.has(REG_MIC, 0x40), mic) {
            (true, Input::Digital(edges)) => edges[usize::from(self.has(REG_ADC_RAMP, 0x01))],
            (true, Input::Analog(_)) => 0.0,
            (false, _) if starts => 1.0,
            (false, Input::Analog(v)) => (v * self.pga() + noise).clamp(-1.0, 1.0),
            (false, Input::Digital(_)) => noise,
        };
        let osr = (self.reg[REG_ADC_OSR] & 0x3F) as f64 / 16.0;
        let scale = times(6.0 * ((self.reg[REG_ADC_SCALE] & 7) as f64 - 4.0));
        v = (v * osr.powi(4) * scale).clamp(-1.0, 1.0);
        if self.has(REG_ADC_SCALE, 0x10) {
            v = -v;
        }
        let dynamic = self.has(REG_HPF2, 0x20);
        if !dynamic && self.has(REG_ADC_SCALE, 0x08) {
            self.offset = [0.0; 2];
        }
        for (i, reg) in [REG_HPF1, REG_HPF2].into_iter().enumerate() {
            if dynamic {
                self.offset[i] += (v - self.offset[i]) / (1u64 << (self.reg[reg] & 31).max(1)) as f64;
            }
            v -= self.offset[i];
        }
        if !self.has(REG_HPF2, 0x40) {
            v = self.adc_eq.pass(v);
        }
        let gate = self.reg[REG_AUTOMUTE];
        if v.abs() >= times(GATES_DB[(gate & 15) as usize]) {
            self.under = 0;
        } else {
            self.under = self.under.saturating_add(1);
        }
        self.automuted = self.has(REG_ALC, 0x40) && self.under >= 2048 * ((gate >> 4) as u32 + 1);
        let [volume, ramp, auto, levels] =
            [self.reg[REG_ADC_VOL], self.reg[REG_ADC_RAMP] >> 4, self.reg[REG_ALC], self.reg[REG_ALC_LEVEL]];
        let v = self.adc.pass(v, volume, ramp, auto, levels);
        if self.automuted {
            v * times(-4.0 * (self.reg[REG_HPF1] >> 5) as f64)
        } else {
            v
        }
    }

    /// The frame that the P4 reads, left and right: the ADC's sample, or what
    /// it sent itself (@left, @right), as ADCDAT_SEL has them.
    pub fn slots(&self, adc: f64, left: f64, right: f64) -> [f64; 2] {
        let serial = self.reg[REG_SDP_OUT];
        let [l, r] = self.gives(adc, left, right);
        if serial & 0x20 != 0 && serial & 3 != 3 {
            [r, l]
        } else {
            [l, r]
        }
    }

    /// [`Es8311::slots`], as the left word and the right one.
    pub fn gives(&self, adc: f64, left: f64, right: f64) -> [f64; 2] {
        let serial = self.reg[REG_SDP_OUT];
        if serial & 0x40 != 0 || self.has(REG_TRISTATE, 0x10) || !self.runs(0, 0x10) {
            return [0.0; 2];
        }
        let two = match (self.reg[REG_ROUTE] >> 4) & 7 {
            0 => [adc, adc],
            1 => [adc, 0.0],
            2 => [0.0, adc],
            4 => [left, adc],
            5 => [adc, right],
            6 => [left, right],
            _ => [0.0; 2],
        };
        two.map(|v| word(v, self.word_bits(REG_SDP_OUT)))
    }

    /// A clock for the DAC, or for the ADC, that its data sheet takes.
    fn clocked(&self, adc: bool) -> bool {
        let Some(f) = self.frame else { return true };
        let [pre, div] = [self.reg[REG_CLK_PRE], self.reg[REG_CLK_DIV]];
        let double = adc && self.has(REG_ADC_OSR, 0x40);
        let div = if adc { div >> 4 } else { div & 15 } as u32 + 1;
        let (least, step) = match (adc, double) {
            (_, true) => (128, 8),
            (true, false) if self.has(REG_HPF2, 0x40) => (240, 16),
            _ => (256, 16),
        };
        let good = |master: u32| {
            let (up, down) = (master << ((pre >> 3) & 3), ((pre >> 5) as u32 + 1) * div);
            up % down == 0 && up / down >= least && (up / down) % step == 0
        };
        if self.has(REG_CLK_ON, 0x80) {
            good(f.bits)
        } else {
            self.mclks().any(good)
        }
    }

    /// Sound goes through it at @now_us, @out to its DAC or in from its ADC:
    /// what of how it is set is not emulated, once each.
    pub fn odd(&mut self, now_us: u64, out: bool) -> Option<&'static str> {
        // The P4 restarted, and its time with it: what it wrote before is settled.
        if now_us < self.written_us {
            self.written_us = 0;
        }
        if now_us - self.written_us < SETTLES_US {
            return None;
        }
        let all = [
            (
                self.has(REG_RESET, 0x40) && !self.leads(),
                "it is the master of the I2S (register 0, bit 6), and the clocks it gives (registers 0x01, 0x02 and 0x06 to 0x08) are not the ones that the P4 was set for: how that sounds is not emulated",
            ),
            (
                !out && self.reg[REG_ADC_OSR] & 0x3F < 15,
                "its ADC_OSR (register 3) is under 15, which the data sheet does not allow: how that sounds is not emulated",
            ),
            (
                if out { self.dac_runs() && !self.clocked(false) } else { self.adc_runs() && !self.clocked(true) },
                "its clock dividers (registers 0x01, 0x02 and 0x05) give a clock that the data sheet does not allow for this sample rate: how that sounds is not emulated",
            ),
        ];
        let (_, what) = all.into_iter().find(|(is, what)| *is && !self.said.contains(what))?;
        self.said.push(what);
        Some(what)
    }

    /// What a write made of the volumes and the filters.
    fn settle(&mut self) {
        let by = |at: usize| coefficient(self.reg[at..at + 4].iter().fold(0, |word, b| word << 8 | *b as u32));
        self.adc_eq.by = ADC_EQ.map(by);
        let [b0, b1, a1] = DAC_EQ.map(by);
        self.dac_eq.by = [b0, b1, 0.0, a1, 0.0];
        // RAM_CLR empties them, as a reset does.
        if self.has(REG_RESET, 0x11) || self.has(REG_DAC_MUTE, 0x08) {
            self.dac_eq.forget();
        }
        if self.has(REG_RESET, 0x12) || self.has(REG_ADC_SCALE, 0x08) {
            self.adc_eq.forget();
        }
        // A block held in reset forgets; and with no ramp a volume is at once.
        if self.has(REG_RESET, 0x11) {
            self.dac = Gain::default();
        } else if self.dac_runs() && self.reg[REG_DAC_RAMP] >> 4 == 0 && !self.has(REG_DRC, 0x80) {
            self.dac.set(BOTTOM_DB + self.reg[REG_DAC_VOL] as f64 * 0.5);
        }
        if self.has(REG_RESET, 0x12) {
            self.adc = Gain::default();
            (self.offset, self.under, self.automuted) = ([0.0; 2], 0, false);
        } else if self.adc_runs() && self.reg[REG_ADC_RAMP] >> 4 == 0 && !self.has(REG_ALC, 0x80) {
            self.adc.set(BOTTOM_DB + self.reg[REG_ADC_VOL] as f64 * 0.5);
        }
        self.powered &= self.adc_powered();
    }
}

impl Chip for Es8311 {
    fn addr(&self) -> u8 {
        0x18 | u8::from(self.ce)
    }

    fn reset(&mut self, _ctx: &mut Ctx) {
        *self = Self::with_ce(self.ce);
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        for (i, &b) in v.iter().enumerate() {
            match reg.wrapping_add(i as u8) as usize {
                REG_FLAGS.. => {} // read-only
                REG_INI => {
                    if b & 1 != 0 {
                        self.reg = defaults();
                    }
                    self.reg[REG_INI] = b;
                }
                r if r <= 0x45 => self.reg[r] = b,
                _ => {}
            }
            self.settle();
        }
        self.written_us = ctx.now_us;
        true
    }

    fn read(&mut self, _ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        for (i, b) in v.iter_mut().enumerate() {
            let r = reg.wrapping_add(i as u8) as usize;
            *b = self.reg[r];
            if r == REG_FLAGS {
                *b = if self.has(REG_RESET, 0x80) { 0x70 } else { 0 } | u8::from(self.automuted) << 1;
            }
        }
        true
    }
}
