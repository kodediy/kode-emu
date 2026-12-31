//! The Kode Dot's I2C chips, made virtual behind unchanged drivers.
//!
//! Each chip is a register file plus the least behaviour its kode-sdk driver
//! relies on - the identity it checks, the status it polls, what it does on
//! a write. Chips are plain logic: they reach the outside only through a
//! [`Ctx`] - the time, the battery they share, and the [`Event`]s they raise
//! (the LED's light, a buzz, a pin they drive, the board switching off).
//!
//! [`Board`] puts the nine on one bus, as esp-emu's I2C transactions reach
//! them, and takes what a page changes: buttons, a finger, the battery.

mod aw86233;
mod board;
mod cst820;
mod es8311;
mod ktd2026;
mod power;
mod qmc5883p;
mod qmi8658a;
mod tca6408a;

pub use aw86233::Aw86233;
pub use board::Board;
pub use cst820::Cst820;
pub use es8311::Es8311;
pub use ktd2026::Ktd2026;
pub use power::{Bq25896, Cw2217};
pub use qmc5883p::Qmc5883p;
pub use qmi8658a::Qmi8658a;
pub use tca6408a::Tca6408a;

/// The P4 pin the expander's INT reaches, active low (kbsp_pins.h).
pub const PIN_IOEXP_INT: u8 = 6;
/// The sixth button, on a P4 pin of its own, active low.
pub const PIN_BUTTON_TOP: u8 = 35;

/// Buttons as the page sends them (BUTTONS frames).
pub const BTN_TOP: u8 = 1 << 0;
pub const BTN_BOT: u8 = 1 << 1;
pub const BTN_LEFT: u8 = 1 << 2;
pub const BTN_RIGHT: u8 = 1 << 3;
pub const BTN_UP: u8 = 1 << 4;
pub const BTN_DOWN: u8 = 1 << 5;

/// The cell's open-circuit voltage against its charge (kbsp_cell.h).
pub const CELL_OCV_MV: [u16; 13] = [3300, 3500, 3600, 3680, 3740, 3800, 3850, 3920, 3980, 4040, 4100, 4150, 4200];
pub const CELL_OCV_PCT: [u8; 13] = [0, 5, 11, 19, 30, 42, 53, 65, 75, 84, 90, 96, 100];

/// What a chip makes happen outside the bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The LED's light, whenever it changes: the current through its red,
    /// green and blue die, in microamperes, and the most that one of those
    /// lit reaches (a fade is on its way to it).
    Led { ua: [u16; 3], most_ua: u16 },
    /// A chip used in a way its data sheet warns of, said once.
    Odd { chip: &'static str, what: &'static str },
    /// How hard the motor is driven (0-100) and for how long it has samples.
    Haptic { strength: u8, ms: u16 },
    /// A pin a chip drives on the P4, such as the expander's INT.
    Pin { pin: u8, level: bool },
    /// The BATFET opened on battery: the board is off.
    PowerOff,
    /// The codec's DAC volume and mute as a gain, 256 = 0 dB, 0 = muted,
    /// whenever it changes.
    Gain(i32),
}

/// The battery the charger and the gauge share, as the page sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub usb: bool,
}

impl Default for Battery {
    fn default() -> Self {
        Battery { percent: 80, usb: true }
    }
}

impl Battery {
    /// The cell's voltage for this percentage, on the board's own curve, at
    /// the middle of the voltages that read as it: kodeOS shows what the
    /// slider says once its smoothing has caught up.
    pub fn mv(&self) -> u32 {
        let pct = self.percent.min(100) as u32;
        if pct <= CELL_OCV_PCT[0] as u32 {
            return CELL_OCV_MV[0] as u32;
        }
        for i in 1..CELL_OCV_PCT.len() {
            if pct <= CELL_OCV_PCT[i] as u32 {
                let span = (CELL_OCV_MV[i] - CELL_OCV_MV[i - 1]) as u32;
                let rise = (CELL_OCV_PCT[i] - CELL_OCV_PCT[i - 1]) as u32;
                return CELL_OCV_MV[i - 1] as u32 + ((pct - CELL_OCV_PCT[i - 1] as u32) * span + rise / 2) / rise;
            }
        }
        CELL_OCV_MV[CELL_OCV_MV.len() - 1] as u32
    }
}

/// What the motion sensors measure, in the board's own axes (x right, y toward the
/// top, z out of the glass), as the page sets it. At rest face up the
/// accelerometer reads +1 g on z: it measures the push that holds it up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// Acceleration, milli-g.
    pub accel_mg: [i32; 3],
    /// Rotation, milli-degrees per second.
    pub gyro_mdps: [i32; 3],
    /// The magnetic field, milligauss.
    pub mag_mg: [i32; 3],
    /// The die's temperature, tenths of a degree.
    pub temp_dc: i32,
}

impl Default for Motion {
    /// Flat on a desk, face up, its top toward north, in a field like Valencia's
    /// (25 uT horizontal, 38 uT down).
    fn default() -> Self {
        Motion { accel_mg: [0, 0, 1000], gyro_mdps: [0; 3], mag_mg: [0, 250, -380], temp_dc: 300 }
    }
}

/// Something done with the board, that its accelerometer feels on top of
/// [`Motion`]: too quick, or too long, to be told as one pose after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Knocks, a quarter of a second apart, that push it along an axis (0 x,
    /// 1 y, 2 z), one way or the other: on its left side it goes to the
    /// right, on its glass, back.
    Knock { axis: u8, back: bool, times: u8 },
    /// So many steps with it in the hand, two a second.
    Walk { steps: u8 },
}

const KNOCK_US: u64 = 6_000;
const KNOCK_EVERY_US: u64 = 250_000;
const KNOCK_MG: f64 = 3_000.0;
const STEP_US: u64 = 500_000;
const STEP_MG: f64 = 350.0;

/// The sides of the Kode Dot that a knock may come on, as a person names
/// them, and the way each pushes it.
pub const SIDES: [(&str, u8, bool); 6] = [
    ("glass", 2, true),
    ("back", 2, false),
    ("left", 0, false),
    ("right", 0, true),
    ("top", 1, true),
    ("bottom", 1, false),
];

impl Move {
    /// A frame's [what, of what, how many]: 0, a side of [`SIDES`] and the
    /// knocks on it; 1, any, and the steps.
    pub fn of(b: &[u8]) -> Option<Move> {
        match *b {
            [0, side, times] => {
                let (_, axis, back) = *SIDES.get(side as usize)?;
                Some(Move::Knock { axis, back, times })
            }
            [1, _, steps] => Some(Move::Walk { steps }),
            _ => None,
        }
    }

    fn lasts_us(&self) -> u64 {
        match self {
            Move::Knock { times, .. } => *times as u64 * KNOCK_EVERY_US,
            Move::Walk { steps } => *steps as u64 * STEP_US,
        }
    }

    /// Its part in @accel, in mg, this long after it began.
    fn add(&self, us: u64, accel: &mut [f64; 3]) {
        if us >= self.lasts_us() {
            return;
        }
        match self {
            Move::Knock { axis, back, .. } => {
                let us = us % KNOCK_EVERY_US;
                if us >= KNOCK_US {
                    return;
                }
                let push = KNOCK_MG * (std::f64::consts::PI * us as f64 / KNOCK_US as f64).sin();
                accel[(*axis as usize).min(2)] += if *back { -push } else { push };
            }
            Move::Walk { .. } => {
                // Up and down, whichever way it is held.
                let bob = STEP_MG * (std::f64::consts::TAU * us as f64 / STEP_US as f64).sin();
                let g = accel.iter().map(|v| v * v).sum::<f64>().sqrt().max(1.0);
                *accel = accel.map(|v| v * (1.0 + bob / g));
            }
        }
    }
}

/// The world as a chip sees it.
#[derive(Debug, Default)]
pub struct Ctx {
    /// The emulated time, in microseconds.
    pub now_us: u64,
    pub battery: Battery,
    pub motion: Motion,
    /// What the chips raised, oldest first, for whoever drains it.
    pub events: Vec<Event>,
}

/// One chip on the bus. A false from `write` or `read` is a NACK.
pub trait Chip {
    fn addr(&self) -> u8;
    fn reset(&mut self, ctx: &mut Ctx);
    /// Write `v` from `reg` on.
    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool;
    /// Read `v.len()` bytes from `reg` on.
    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool;
    /// The register where a read that goes on starts, @n bytes after @reg.
    fn after(&self, reg: u8, n: usize) -> u8 {
        reg.wrapping_add(n as u8)
    }
}
