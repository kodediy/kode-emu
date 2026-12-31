//! The chip's pins that the Kode Dot leaves unconnected, or its other bus: a
//! board that has them asks for them here. On this one nobody does.

use super::super::wave;
use super::*;

/// What MCU_CLK gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    Low,
    Hz(u32),
}

/// What a pin gives now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// Nothing drives it.
    Open,
    Digital(bool),
    Millivolts(u32),
}

/// The chip's address on I2C.
pub const I2C_ADDR: u8 = 0x50;

/// The analog ground, and how far from it the receiver's signals go: the
/// second one is assumed.
const AGDC: u32 = 1_500;
const SWING: u32 = 200;

impl St25r3916 {
    /// MCU_CLK: the crystal's clock or a part of it; without it, the low
    /// frequency one.
    pub fn mcu_clk(&self) -> Clock {
        let v = self.regs[IO1];
        match (v >> 1 & 3, self.osc_ok()) {
            (3, _) => Clock::Low,
            (n, true) => Clock::Hz(3_390_000 << n),
            (_, false) if v & 1 == 0 => Clock::Hz(32_000),
            _ => Clock::Low,
        }
    }

    /// AAT_A and AAT_B, the voltages that tune the antenna, in mV.
    pub fn aat_mv(&self) -> [u32; 2] {
        self.tuning_mv()
    }

    /// TAD1 and TAD2: what the test register connects them to.
    pub fn tad(&self) -> [Probe; 2] {
        let on = self.regs[OP_CONTROL] & (OP_EN | OP_RX_EN) == OP_EN | OP_RX_EN && self.osc_ok();
        let shown = self.regs_test[TEST_PINS] & 0xF;
        if !on {
            return [Probe::Open; 2];
        }
        // What comes now, and how far into it.
        let coming = self.heard.as_ref().filter(|(at, f)| self.now < at + f.time()).map(|(at, f)| (f, self.now - at));
        let target = self.is_target();
        let channels = self.channels().0;
        let analog = |on: bool| Probe::Millivolts(if on { AGDC + SWING } else { AGDC });
        // The card's subcarrier in a channel, and what the correlator makes of it.
        let signal = |c: usize| channels[c] && !target && coming.is_some_and(|(f, t)| raw::loaded_at(f, t, true));
        let bits = |c: usize| channels[c] && !target && coming.is_some_and(|(f, t)| raw::loaded_at(f, t, false));
        // The reader's modulation, as a card sees it.
        let demodulated = |ook: bool| {
            target
                && coming.is_some_and(|(f, t)| {
                    (f.tech == Tech::A) == ook
                        && wave::sent(f).highs().iter().any(|(at, len)| (*at..at + len).contains(&t))
                })
        };
        let began = |c: usize| channels[c] && !target && coming.is_some();
        match shown {
            1 | 2 => {
                let c = usize::from(shown) - 1;
                [analog(signal(c)), Probe::Digital(signal(c))]
            }
            3 => [analog(signal(0)), analog(signal(1))],
            4 => [analog(bits(0)), analog(bits(1))],
            5 => [analog(demodulated(true)), Probe::Digital(demodulated(true))],
            6 => [analog(demodulated(false)), Probe::Digital(demodulated(false))],
            7 => {
                // The detectors' outputs: 2 V whole for the amplitude's, and
                // from 1/11 to 10/11 of the supply for the phase's.
                let amplitude = Probe::Millivolts(u32::from(self.measure(0)) * 2_000 / 256);
                let phase = Probe::Millivolts(self.vdd_a() * (255 + 9 * u32::from(self.measure(1))) / (11 * 255));
                match self.regs[MEASURE_DELAY] >> 6 {
                    0 => [Probe::Open; 2],
                    1 => [Probe::Open, amplitude],
                    2 => [Probe::Open, phase],
                    _ => [amplitude, phase],
                }
            }
            0xB | 0xC => {
                let c = usize::from(shown) - 0xB;
                [Probe::Digital(bits(c)), Probe::Digital(began(c))]
            }
            0xD | 0xE => [analog(bits(usize::from(shown) - 0xD)), Probe::Millivolts(AGDC + SWING / 2)],
            _ => [Probe::Open; 2],
        }
    }

    /// One transaction of its other bus, which a board chooses with I2C_EN:
    /// what the controller writes to @addr, and then what it reads. None: it
    /// does not answer. The bytes are those of SPI; read with none before,
    /// it gives 0xFF and its registers from the second on.
    pub fn i2c(&mut self, addr: u8, write: &[u8], read: usize) -> Option<Vec<u8>> {
        // In the transparent mode its lines are the antenna's: [`Self::i2c_bss`].
        if addr != I2C_ADDR || self.transparent.is_some() {
            return None;
        }
        self.access = Access::Start;
        self.transfer(write);
        let mut out = vec![];
        if write.is_empty() && read > 0 {
            self.access = Access::Read { addr: 1, bank: Bank::A };
            out.push(0xFF);
        }
        out.extend(self.transfer(&vec![0; read - out.len()]));
        // The stop: the transparent mode, if it was asked for, starts.
        self.select(false);
        Some(out)
    }

    /// On I2C, BSS tells when the transparent mode ends: low, with a clock
    /// pulse after it.
    pub fn i2c_bss(&mut self, high: bool) {
        if !high {
            self.transparent = None;
        }
    }
}
