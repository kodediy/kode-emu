//! The Kode Dot's battery, which the charger and the gauge share: a lithium
//! cell of 1000 mAh (WW603048) with its thermistor and its protection board.
//!
//! What a person sets ([`Battery`]) is where it starts from. From then on it
//! charges and empties by the current through it, in the emulated time.
//!
//! What it is made of comes from kode-sdk's kbsp_cell.h: the voltage at rest
//! against the charge, and 180 mohm between the cell and what is measured. The
//! curve ends at 3.3 V, 0 %; under it a cell of this kind has next to nothing
//! left, so here it falls to 3.0 V, where its maker has it empty, within 2 %
//! more, and to 2.5 V, where its protection opens, within 1 %: a guess.
//!
//! Its maker's limits, which an app that goes over them is told of: charging,
//! 1 A, 4.2 V and from 10 to 45 C; giving, 2 A all the time.

use crate::{Battery, Ctx, Event};

/// The cell's open-circuit voltage against its charge (kbsp_cell.h).
pub const CELL_OCV_MV: [u16; 13] = [3300, 3500, 3600, 3680, 3740, 3800, 3850, 3920, 3980, 4040, 4100, 4150, 4200];
pub const CELL_OCV_PCT: [u8; 13] = [0, 5, 11, 19, 30, 42, 53, 65, 75, 84, 90, 96, 100];

const CAPACITY_MAH: f64 = 1000.0;
/// Ohms from the cell to what the chips measure (KBSP_CELL_R_INT_MOHM).
pub(crate) const R_CELL: f64 = 0.18;
/// How fast it falls under 0 %, in mV for each 1 %, down to 3.0 V and after.
const TAIL_MV: [f64; 2] = [150.0, 500.0];
/// Under this its protection opens.
pub(crate) const CUT_MV: f64 = 2500.0;
pub(crate) const MOST_IN_MA: f64 = 1000.0;
pub(crate) const MOST_OUT_MA: f64 = 2000.0;
pub(crate) const CHARGES_C: std::ops::RangeInclusive<i8> = 10..=45;
/// What the board takes with an app that does nothing: Kode's own measure of
/// it with the C5 linked and the screen off. The screen, the sound, the LED,
/// the radio at work and what hangs from J3 are not counted.
pub(crate) const BOARD_MA: f64 = 75.0;

/// The divider of the charger's TS pin (R65, R74) and the pack's thermistor,
/// 10 kohm at 25 C with a beta of 3435.
const R_ABOVE: f64 = 5230.0;
const R_BELOW: f64 = 30_100.0;

#[derive(Debug)]
pub struct Cell {
    /// Its charge, 0 to 100, and a little under when it is empty.
    pub(crate) level: f64,
    /// What goes into it, in mA; out of it, negative.
    pub(crate) ma: f64,
    /// Time since the board has been there, which a reset does not take back.
    pub(crate) clock_us: u64,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { level: Battery::default().percent as f64, ma: 0.0, clock_us: 0 }
    }
}

impl Cell {
    /// Its voltage at rest.
    pub(crate) fn ocv_mv(&self) -> f64 {
        if self.level <= 0.0 {
            return 3300.0 + self.level.max(-2.0) * TAIL_MV[0] + (self.level + 2.0).min(0.0) * TAIL_MV[1];
        }
        let i = CELL_OCV_PCT.iter().position(|&p| self.level <= p as f64).unwrap_or(CELL_OCV_PCT.len() - 1);
        let (pct, mv) = (|i: usize| CELL_OCV_PCT[i] as f64, |i: usize| CELL_OCV_MV[i] as f64);
        mv(i - 1) + (self.level - pct(i - 1)) * (mv(i) - mv(i - 1)) / (pct(i) - pct(i - 1))
    }

    /// Its voltage now, with the current through it.
    pub(crate) fn mv(&self) -> f64 {
        self.ocv_mv() + self.ma * R_CELL
    }

    fn percent(&self) -> u8 {
        self.level.round().clamp(0.0, 100.0) as u8
    }

    /// As a person sets it. The same percentage again leaves it as it was.
    pub(crate) fn set(&mut self, percent: u8) {
        if percent != self.percent() {
            self.level = percent as f64;
        }
    }
}

/// `us` go by with the current that there is.
pub(crate) fn flow(ctx: &mut Ctx, us: u64) {
    ctx.cell.clock_us += us;
    ctx.cell.level = (ctx.cell.level + ctx.cell.ma * us as f64 / 3.6e9 / CAPACITY_MAH * 100.0).min(100.0);
    let percent = ctx.cell.percent();
    if percent != ctx.battery.percent {
        ctx.battery.percent = percent;
        ctx.events.push(Event::Battery(ctx.battery));
    }
}

/// The TS pin of the charger, as a percentage of REGN, at a temperature.
pub(crate) fn ts_percent(celsius: f64) -> f64 {
    let ntc = 10_000.0 * (3435.0 * (1.0 / (celsius + 273.15) - 1.0 / 298.15)).exp();
    let below = ntc * R_BELOW / (ntc + R_BELOW);
    100.0 * below / (below + R_ABOVE)
}
