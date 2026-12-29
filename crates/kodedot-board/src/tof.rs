//! ST's VL53L1X, a laser distance sensor, on J3's I2C: the registers that its
//! own driver (ST's ULD) goes by. Its figures are the table's, at the moment
//! each measurement ends. What it leaves out: the region of interest, the
//! distance modes and the timing budget, all taken and read back but with no
//! effect; the light around it; and its interrupt's own wire.

use std::collections::BTreeMap;

pub const ADDR: u8 = 0x29;

const GPIO_CTRL: u16 = 0x0030;
const GPIO_STATUS: u16 = 0x0031;
const PERIOD: u16 = 0x006C;
const INTERRUPT_CLEAR: u16 = 0x0086;
const MODE_START: u16 = 0x0087;
const RANGE_STATUS: u16 = 0x0089;
const RANGE_MM: u16 = 0x0096;
const OSCILLATOR: u16 = 0x00DE;
const FIRMWARE: u16 = 0x00E5;
const MODEL: u16 = 0x010F;

/// Its clock's calibration, which the driver scales the period by.
const CLOCK: u16 = 700;
/// It measures no faster than this.
const FASTEST_NS: u64 = 20_000_000;

#[derive(Debug, Default)]
pub struct Vl53l1x {
    reg: BTreeMap<u16, u8>,
    pointer: u16,
    /// What is in front of it now, in mm; None, nothing in its reach.
    pub sees: Option<u16>,
    /// While it measures: when the one under way ends.
    ends: Option<u64>,
    ready: bool,
    /// What the last measurement gave.
    got: Option<u16>,
}

impl Vl53l1x {
    fn period_ns(&self) -> u64 {
        let v = (0..4).fold(0u64, |v, i| v << 8 | u64::from(self.at(PERIOD + i)));
        // As the driver writes it: the clock's calibration x ms x 1.075.
        (v * 1_000_000_000 / (u64::from(CLOCK) * 1075)).max(FASTEST_NS)
    }

    fn at(&self, r: u16) -> u8 {
        self.reg.get(&r).copied().unwrap_or(0)
    }

    fn run_to(&mut self, now: u64) {
        let Some(ends) = self.ends.filter(|e| now >= *e) else { return };
        let period = self.period_ns();
        (self.ready, self.got) = (true, self.sees);
        self.ends = Some(ends + ((now - ends) / period + 1) * period);
    }

    fn read(&self, r: u16) -> u8 {
        let mm = self.got.unwrap_or(0).to_be_bytes();
        match r {
            MODEL => 0xEA,
            0x0110 => 0xCC,
            0x0111 => 0x10,
            FIRMWARE => 0x03,
            OSCILLATOR => (CLOCK >> 8) as u8,
            0x00DF => CLOCK as u8,
            // Its line rests high unless bit 4 says it is high when it has something.
            GPIO_STATUS => u8::from(self.ready == (self.at(GPIO_CTRL) & 0x10 == 0)),
            // As the chip has them: 9 is a good one, 4 too little light back.
            RANGE_STATUS => {
                if self.got.is_some() {
                    9
                } else {
                    4
                }
            }
            RANGE_MM => mm[0],
            0x0097 => mm[1],
            _ => self.at(r),
        }
    }

    /// One transaction at the emulated time @now: a register's 16 bits, high
    /// first, what is written from it on, and @read_len bytes back.
    pub fn i2c(&mut self, now: u64, write: &[u8], read_len: usize, continues: bool) -> Vec<u8> {
        self.run_to(now);
        if let ([hi, lo, data @ ..], false) = (write, continues) {
            self.pointer = u16::from_be_bytes([*hi, *lo]);
            for v in data {
                self.reg.insert(self.pointer, *v);
                match self.pointer {
                    INTERRUPT_CLEAR if v & 1 != 0 => self.ready = false,
                    MODE_START => self.ends = (*v != 0).then(|| now + self.period_ns()),
                    _ => {}
                }
                self.pointer = self.pointer.wrapping_add(1);
            }
        }
        (0..read_len)
            .map(|_| {
                let v = self.read(self.pointer);
                self.pointer = self.pointer.wrapping_add(1);
                v
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn it_measures_at_its_period_as_the_driver_asks() {
        let mut t = Vl53l1x::default();
        assert_eq!(t.i2c(0, &[0x01, 0x0F], 2, false), [0xEA, 0xCC]);
        assert_ne!(t.i2c(0, &[0x00, 0xE5], 1, false), [0]);
        // 50 ms, and its line high when it has something.
        let clock = u16::from_be_bytes(t.i2c(0, &[0x00, 0xDE], 2, false).try_into().unwrap());
        let p = ((f64::from(clock) * 50.0 * 1.075) as u32).to_be_bytes();
        t.i2c(0, &[0x00, 0x6C, p[0], p[1], p[2], p[3]], 0, false);
        t.i2c(0, &[0x00, 0x30, 0x01], 0, false);
        t.i2c(0, &[0x00, 0x87, 0x40], 0, false);
        t.sees = Some(300);
        let ready = |t: &mut Vl53l1x, ms: u64| t.i2c(ms * MS, &[0x00, 0x31], 1, false)[0] == 1;
        assert!(!ready(&mut t, 45));
        assert!(ready(&mut t, 51));
        t.sees = Some(200); // not yet measured
        assert_eq!(t.i2c(51 * MS, &[0x00, 0x96], 2, false), [1, 44]);
        assert_eq!(t.i2c(51 * MS, &[0x00, 0x89], 1, false), [9]);
        t.i2c(52 * MS, &[0x00, 0x86, 0x01], 0, false);
        assert!(!ready(&mut t, 90));
        t.sees = None;
        assert!(ready(&mut t, 101));
        assert_eq!(t.i2c(101 * MS, &[0x00, 0x89], 1, false), [4], "nothing there");
        t.i2c(102 * MS, &[0x00, 0x87, 0x00], 0, false);
        t.i2c(102 * MS, &[0x00, 0x86, 0x01], 0, false);
        assert!(!ready(&mut t, 900), "stopped");
    }
}
