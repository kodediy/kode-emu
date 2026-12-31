//! What the chip's analog part does with its settings: the supplies it makes,
//! how hard it drives the antenna, how deep it modulates, what it measures,
//! and how much gain it needs for a card. Tables are the data sheet's; the
//! antenna is one figure, assumed, in tune at the voltages that ST's driver
//! gives this board's.

use super::*;

/// Millivolts: the board's supply, the same at VDD and at VDD_TX.
const VDD: u32 = 3_280;
/// What a regulator keeps for itself when it is asked for more than there is.
const DROP: u32 = 80;
/// What "adjust regulators" leaves between the supply and what it sets.
const ADJUST_DROP: u32 = 250;

/// RFO's resistance by `d_res`, over that of the driver whole; the last, none.
const D_RES: [f32; 16] = [
    1.0,
    1.19,
    1.40,
    1.61,
    1.79,
    2.02,
    2.49,
    2.94,
    3.41,
    4.06,
    5.95,
    8.26,
    17.1,
    36.6,
    51.2,
    f32::INFINITY,
];
/// How deep `am_mod` is, in percent.
const AM_MOD: [u8; 16] = [0, 8, 10, 11, 12, 13, 14, 15, 20, 25, 30, 40, 50, 60, 70, 82];
/// The antenna as the driver sees it, over the driver's 2 ohms: assumed.
const ANTENNA: f32 = 10.0;
/// What the A/D says of the antenna's amplitude at 3.0 V, with nothing near.
const AMPLITUDE_AT_3V: f32 = 140.0;
/// Of it, how much is left with a card near; and what its phase is, in degrees.
const NEAR: f32 = 0.843;
const PHASES: (f32, f32) = (90.0, 83.5);
/// The tuning pins' codes at which the antenna is in tune.
const IN_TUNE: (u8, u8) = (0xC5, 0xE3);

/// RFO's resistance while a resistive modulation is on, by `md_res`: a driver
/// of 256 parts, and how many are left.
fn md_res(code: u8) -> f32 {
    let left = match u16::from(code & 0x7F) {
        c @ 0..=36 => 255 - 4 * c,
        c @ 37..=56 => 183 - 2 * c,
        c => 127 - c,
    };
    256.0 / f32::from(left)
}

impl St25r3916 {
    fn three_volts(&self) -> bool {
        self.regs[IO2] & 0x80 != 0
    }

    /// The four bits that say VDD_RF's voltage: set by hand, or adjusted.
    fn regulated(&self) -> u8 {
        if self.regs[REGULATOR] & 0x80 != 0 {
            self.regs[REGULATOR] >> 3 & 0xF
        } else {
            self.regs_b[B_REGULATOR] >> 4
        }
    }

    fn millivolts(&self, code: u8) -> u32 {
        if self.three_volts() {
            2_400 + 100 * u32::from(code.saturating_sub(5))
        } else {
            3_600 + 100 * u32::from(code)
        }
    }

    /// VDD_RF, in mV: no more than the supply lets it.
    fn vdd_rf(&self) -> u32 {
        self.millivolts(self.regulated()).min(VDD - DROP)
    }

    /// VDD_A, which with the supply set to 3.3 V is as VDD_RF.
    pub(super) fn vdd_a(&self) -> u32 {
        match (self.osc.is_some(), self.three_volts()) {
            (false, _) => 2_200,
            (true, true) => self.vdd_rf(),
            (true, false) => 3_400.min(VDD - DROP),
        }
    }

    /// "Adjust regulators": the most that leaves the supply its drop.
    pub(super) fn adjust(&mut self) {
        let code = (0..16).rev().find(|c| self.millivolts(*c) <= VDD - ADJUST_DROP).unwrap_or(0);
        self.regs_b[B_REGULATOR] = code << 4;
    }

    /// "Measure power supply", at 23.4 mV a step.
    pub(super) fn supply(&self) -> u8 {
        let mv = match self.regs[REGULATOR] & 7 {
            0 | 5 => VDD,
            1 | 2 => self.vdd_a(),
            3 => self.vdd_rf(),
            4 => (self.vdd_rf() as f32 * low_over_high(self.am_depth())) as u32,
            _ => 0,
        };
        (mv * 10 / 234) as u8
    }

    /// How deep its AM is, in percent, by the regulator (its own or the wave
    /// shaping's) or by the driver's resistance.
    fn am_depth(&self) -> u8 {
        let aux = self.regs_b[B_AUX_MOD];
        if aux & 0x84 != 0x80 {
            return AM_MOD[usize::from(self.regs[TX_DRIVER] >> 4)];
        }
        if aux & 0x08 != 0 {
            let through = |r: f32| ANTENNA / (ANTENNA + r);
            let (high, low) = (through(D_RES[self.d_res()]), through(md_res(self.regs_b[B_RES_AM])));
            return ((high - low).max(0.0) / (high + low) * 100.0) as u8;
        }
        0
    }

    /// How much lower the field is while it is modulated, in percent.
    pub(super) fn depth(&self) -> u8 {
        if self.regs[MODE] & 0x04 == 0 {
            100
        } else {
            self.am_depth()
        }
    }

    fn d_res(&self) -> usize {
        usize::from(self.regs[TX_DRIVER] & 0xF)
    }

    /// Whether the driver, turned on, makes a field at all.
    pub(super) fn drives(&self) -> bool {
        if self.regs[MODE] & MODE_TARG != 0 && !self.active() {
            return self.regs[PT_MOD] & 0xF != 0xF;
        }
        self.d_res() != 15
    }

    /// Whether it loads another's field with its own driver.
    pub(super) fn loads(&self) -> bool {
        let r = self.regs[PT_MOD];
        self.regs_b[B_AUX_MOD] & 0x10 != 0 && r >> 4 != r & 0xF
    }

    /// How far from its tune the antenna is, in half widths of its resonance:
    /// assumed, one for every 1.5 V that the two pins are away.
    fn detuned(&self) -> f32 {
        let [a, b] = self.tuning_mv();
        let at = |code: u8| (0.044 + 0.868 * f32::from(code) / 255.0) * self.vdd_a() as f32;
        ((a as f32 - at(IN_TUNE.0)) + (b as f32 - at(IN_TUNE.1))) / 3_000.0
    }

    /// AAT_A and AAT_B, in mV.
    pub(super) fn tuning_mv(&self) -> [u32; 2] {
        let en = self.regs[OP_CONTROL] & OP_EN != 0;
        if self.regs[IO2] & 0x20 == 0 || !en && !self.was_on {
            return [0, 0];
        }
        if !en {
            return [1_900; 2];
        }
        [0, 1].map(|i| ((0.044 + 0.868 * f32::from(self.regs[ANT_TUNE + i]) / 255.0) * self.vdd_a() as f32) as u32)
    }

    /// Amplitude (0) or phase (1), by the A/D.
    pub(super) fn measure(&self, which: usize) -> u8 {
        if self.outside {
            // Another's field is in the antenna.
            return [200, 90][which];
        }
        let near = !self.tags.is_empty() || self.other.is_some();
        let x = self.detuned();
        if which == 1 {
            let phase = if near { PHASES.1 } else { PHASES.0 } + x.atan().to_degrees();
            let phase = if self.regs[AUX] & 0x08 != 0 { (phase - 90.0).abs() } else { phase };
            return (255.0 * (1.0 - (phase - 17.0) / 146.0)).round().clamp(0.0, 255.0) as u8;
        }
        // It turns the field on for it, if it was off.
        let through = |r: f32| ANTENNA / (ANTENNA + r);
        let mut v = AMPLITUDE_AT_3V * self.vdd_rf() as f32 / 3_000.0;
        v *= through(D_RES[self.d_res()]) / through(1.0) / (1.0 + x * x).sqrt();
        if near {
            v *= NEAR;
        }
        if self.regs[IO1] & 0x80 != 0 {
            v /= 2.0;
        }
        if self.modulated {
            v *= low_over_high(self.depth());
        }
        v.round().min(255.0) as u8
    }

    /// Which of the two receivers are on, AM and PM, and the one it listens to.
    pub(super) fn channels(&self) -> ([bool; 2], usize) {
        let op = self.regs[OP_CONTROL];
        let chosen = usize::from(self.regs[RX_CONF1] >> 7);
        if op & 0x20 != 0 {
            return ([chosen == 0, chosen == 1], chosen);
        }
        ([true, true], if op & 0x10 != 0 { chosen } else { 0 })
    }

    /// A card is heard: how strong it is in each receiver, and what is left of
    /// their gain, by its control.
    pub(super) fn listens(&mut self) {
        let (on, _) = self.channels();
        let (conf2, first) = (self.regs[RX_CONF2], self.regs[RX_CONF3]);
        let mut rssi = 0;
        let mut gains = 0;
        for (i, on) in on.iter().enumerate() {
            let mut left = self.gain[i];
            if *on {
                rssi |= RSSI_NEAR << (4 * (1 - i));
                if conf2 & 0x08 != 0 {
                    // In dB over the digitizer's smallest window, which the
                    // signal is let be 3 or 6 times over.
                    let rg1 = first >> (5 - 3 * i) & 7;
                    let one = if rg1 == 7 { 25.5 } else { 20.0 - 2.5 * f32::from(rg1) };
                    let ratio = if conf2 & 1 != 0 { 15.6 } else { 9.5 };
                    let over = SIGNAL_DB + one + 23.0 - ratio;
                    left = left.max((over / 3.0).ceil().clamp(0.0, 10.0) as u8);
                }
            }
            gains |= left << (4 * (1 - i));
        }
        (self.regs[RSSI], self.regs[GAIN]) = (rssi, gains);
    }

    /// The registers that say how far the measure of the wake-up mode is put
    /// off, in tenths of a millisecond.
    pub(super) fn measure_delay(&self) -> u64 {
        let n = usize::from(self.regs[MEASURE_DELAY] & 0xF);
        let v = self.regs[WAKE_UP];
        if n == 0 {
            return 0;
        }
        // The table goes by some 0.6 ms a step, twice that from the tenth on,
        // less in the short waits by what these leave.
        let step = |n: usize| if n <= 10 { 6 * n } else { 60 + 12 * (n - 10) };
        let wait = u64::from(v >> 4 & 7) + 1;
        let (more, less) = if v & 0x80 != 0 { (1, 2 * (wait - 1)) } else { (3, 0) };
        (step(n) as u64 + more).saturating_sub(less)
    }
}

/// What a card near gives at RFI, over 262 mVrms: the ninth step; and the
/// same over 33 mV, the smallest window, in dB.
const RSSI_NEAR: u8 = 9;
const SIGNAL_DB: f32 = 21.0;

/// The low level over the high one, for a modulation so deep.
fn low_over_high(depth: u8) -> f32 {
    let m = f32::from(depth) / 100.0;
    (1.0 - m) / (1.0 + m)
}
