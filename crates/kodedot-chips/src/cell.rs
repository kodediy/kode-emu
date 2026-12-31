//! The Kode Dot's battery, which the charger and the gauge share: a lithium
//! cell of 1000 mAh (WW603048) with its thermistor and its protection board.
//!
//! What a person sets ([`Battery`]) is where it starts from. From then on it
//! charges and empties by the current through it, in the emulated time.
//!
//! Its figures are its data sheet's: the 1000 mAh from full to 3.0 V, its
//! limits and its protection. Of its resistance the data sheet only says that
//! it is 170 mohm at the most: here it is the 130 measured on a real one,
//! in 67 steps between charging at 0.7 A and giving 3.9 A. An app that goes over a limit is told: charging, 1 A,
//! 4.2 V and from 10 to 45 C; giving, 2 A all the time, 3 A in peaks and from
//! -10 to 55 C.
//!
//! The data sheet has no curve of the voltage against the charge, so that is
//! kode-sdk's (kbsp_cell.h). It ends at 3.3 V, 0 %; under it a cell of this kind
//! has next to nothing left, so here it falls to 3.0 V within 2 % more, and to
//! 2.5 V, where its protection opens, within 1 %. Over 4.2 V it goes up 10 mV
//! for each 1 %. Those three slopes are a guess.

use crate::{Battery, Ctx, Event};

/// The cell's open-circuit voltage against its charge (kbsp_cell.h).
pub const CELL_OCV_MV: [u16; 13] = [3300, 3500, 3600, 3680, 3740, 3800, 3850, 3920, 3980, 4040, 4100, 4150, 4200];
pub const CELL_OCV_PCT: [u8; 13] = [0, 5, 11, 19, 30, 42, 53, 65, 75, 84, 90, 96, 100];

const CAPACITY_MAH: f64 = 1000.0;
/// What 1 % is: those 1000 mAh are from 4.2 V to 3.0 V, 2 % under kode-sdk's 0 %.
const MAH: f64 = CAPACITY_MAH / 102.0;
/// The pack's ohms, as measured, a second or two after a step (112 to 145), up to the gauge (its VCELL pin is on the battery's side of R75).
const R_PACK: f64 = 0.13;
/// R75, the gauge's shunt, which is before the charger.
const R_SHUNT: f64 = 0.01;
/// From the cell to the charger.
pub(crate) const R_CHARGER: f64 = R_PACK + R_SHUNT;
/// How fast it falls under 0 %, in mV for each 1 %, down to 3.0 V and after.
const TAIL_MV: [f64; 2] = [150.0, 500.0];
const OVER_MV: f64 = 10.0;
/// Its protection: gives no more from the first on, until it is charged to the second...
const EMPTY_MV: [f64; 2] = [2500.0, 3000.0];
/// ...and takes no more from the first on, until it is back at the second.
const FULL_MV: [f64; 2] = [4280.0, 4080.0];
pub(crate) const MOST_IN_MA: f64 = 1000.0;
pub(crate) const MOST_OUT_MA: f64 = 2000.0;
pub(crate) const PEAK_OUT_MA: f64 = 3000.0;
pub(crate) const CHARGES_C: std::ops::RangeInclusive<i8> = 10..=45;
pub(crate) const GIVES_C: std::ops::RangeInclusive<i8> = -10..=55;
/// What the board takes doing nothing: about what a real one took (31 Dec 2026)
/// with kodeOS 0.1.6 and WiFi joined, 96 mA with the screen off and 108 left as
/// it was. With no kodeOS and the C5 idle it was 61. The screen, the sound, the
/// LED, the radio at work and what hangs from J3 are not counted.
pub(crate) const BOARD_MA: f64 = 100.0;

/// The divider of the charger's TS pin (R65, R74) and the pack's thermistor,
/// 10 kohm at 25 C with a beta of 3435.
const R_ABOVE: f64 = 5230.0;
const R_BELOW: f64 = 30_100.0;

#[derive(Debug)]
pub struct Cell {
    /// Its charge, 0 to 100, a little under when it is empty and over when it is overcharged.
    pub(crate) level: f64,
    /// What goes into it, in mA; out of it, negative.
    pub(crate) ma: f64,
    /// Time since the board has been there, which a reset does not take back.
    pub(crate) clock_us: u64,
    /// Its protection has cut: it gives nothing, or takes nothing.
    pub(crate) empty: bool,
    pub(crate) overfull: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { level: Battery::default().percent as f64, ma: 0.0, clock_us: 0, empty: false, overfull: false }
    }
}

impl Cell {
    /// Its voltage at rest.
    pub(crate) fn ocv_mv(&self) -> f64 {
        if self.level <= 0.0 {
            return 3300.0 + self.level.max(-2.0) * TAIL_MV[0] + (self.level + 2.0).min(0.0) * TAIL_MV[1];
        }
        if self.level > 100.0 {
            return 4200.0 + (self.level - 100.0) * OVER_MV;
        }
        let i = CELL_OCV_PCT.iter().position(|&p| self.level <= p as f64).unwrap_or(CELL_OCV_PCT.len() - 1);
        let (pct, mv) = (|i: usize| CELL_OCV_PCT[i] as f64, |i: usize| CELL_OCV_MV[i] as f64);
        mv(i - 1) + (self.level - pct(i - 1)) * (mv(i) - mv(i - 1)) / (pct(i) - pct(i - 1))
    }

    /// The pack's voltage now, with the current through it: what the gauge measures.
    pub(crate) fn mv(&self) -> f64 {
        self.ocv_mv() + self.ma * R_PACK
    }

    /// The same at the charger.
    pub(crate) fn charger_mv(&self) -> f64 {
        self.ocv_mv() + self.ma * R_CHARGER
    }

    fn protect(&mut self) {
        let mv = self.ocv_mv();
        self.empty = mv <= EMPTY_MV[0] || self.empty && mv < EMPTY_MV[1];
        self.overfull = mv >= FULL_MV[0] || self.overfull && mv > FULL_MV[1];
    }

    fn percent(&self) -> u8 {
        self.level.round().clamp(0.0, 100.0) as u8
    }

    /// As a person sets it. The same percentage again leaves it as it was.
    pub(crate) fn set(&mut self, percent: u8) {
        if percent != self.percent() {
            self.level = percent as f64;
            (self.empty, self.overfull) = (false, false);
        }
    }
}

/// `us` go by with the current that there is.
pub(crate) fn flow(ctx: &mut Ctx, us: u64) {
    ctx.cell.clock_us += us;
    ctx.cell.level += ctx.cell.ma * us as f64 / 3.6e9 / MAH;
    ctx.cell.protect();
    let percent = ctx.cell.percent();
    if percent != ctx.battery.percent {
        ctx.battery.percent = percent;
        ctx.events.push(Event::Battery(ctx.battery));
    }
}

/// The pack's thermistor at a temperature...
pub(crate) fn ntc_ohms(celsius: f64) -> f64 {
    10_000.0 * (3435.0 * (1.0 / (celsius + 273.15) - 1.0 / 298.15)).exp()
}

/// ...and the temperature by it.
pub(crate) fn celsius(ntc_ohms: f64) -> f64 {
    1.0 / ((ntc_ohms / 10_000.0).ln() / 3435.0 + 1.0 / 298.15) - 273.15
}

/// The TS pin of the charger, as a percentage of REGN, at a temperature.
pub(crate) fn ts_percent(celsius: f64) -> f64 {
    let ntc = ntc_ohms(celsius);
    let below = ntc * R_BELOW / (ntc + R_BELOW);
    100.0 * below / (below + R_ABOVE)
}
