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
mod bottom;
pub mod bq25896;
mod cell;
mod cst820;
pub mod cw2217;
mod es8311;
mod ktd2026;
mod lra;
mod noise;
mod ns4150b;
mod qmc5883p;
mod qmi8658a;
mod tca6408a;
mod zts6211e;

pub use aw86233::Aw86233;
pub use board::Board;
pub use bq25896::Bq25896;
pub use cell::{Cell, CELL_OCV_MV, CELL_OCV_PCT};
pub use cst820::Cst820;
pub use cw2217::Cw2217;
pub use es8311::{coefficient, Es8311, Input, Words};
pub use ktd2026::Ktd2026;
pub use ns4150b::Ns4150b;
pub use qmc5883p::Qmc5883p;
pub use qmi8658a::Qmi8658a;
pub use tca6408a::Tca6408a;
pub use zts6211e::zts6211e;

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

/// What a chip makes happen outside the bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The LED's light, whenever it changes: the current through its red,
    /// green and blue die, in microamperes, and the most that one of those
    /// lit reaches (a fade is on its way to it).
    Led { ua: [u16; 3], most_ua: u16 },
    /// A chip used in a way its data sheet warns of, said once.
    Odd { chip: &'static str, what: &'static str },
    /// How the vibration motor has been in the last moment, while it is driven
    /// or rings: the voltage on it (mV) and its current (mA), both rms, how
    /// much it vibrates (thousandths of g, rms, on its maker's 100 g jig), and
    /// for how long it has been driven since it was told to play, 0 once it is not.
    Haptic { mv: u16, ma: u16, mg: u16, ms: u16 },
    /// A pin a chip drives on the P4, such as the expander's INT.
    Pin { pin: u8, level: bool },
    /// The BATFET opened on battery, or the cell ran flat: the board is off.
    PowerOff,
    /// The bottom button, held 16 s with no cable, took the power away for a
    /// moment: the board starts again.
    PowerCycle,
    /// The battery's percentage has changed by itself.
    Battery(Battery),
}

/// The battery the charger and the gauge share, as a person sets it. The
/// percentage goes on from there by itself: see [`cell`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub usb: bool,
    /// The cell's temperature.
    pub temp_c: i8,
}

impl Default for Battery {
    fn default() -> Self {
        Battery { percent: 80, usb: true, temp_c: 25 }
    }
}

/// How the power goes, for whoever shows it or tests it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Power {
    pub battery: Battery,
    /// The cell's voltage, and the current into it; out of it, negative.
    pub cell_mv: f64,
    pub cell_ma: f64,
    pub charging: bool,
    /// J3's 5 V are there: from the cable, or made from the cell.
    pub five_volts: bool,
    /// All that is taken from the USB cable: by the charger, and by J3's 5 V,
    /// which hang from the cable itself. 0 without it.
    pub usb_ma: f64,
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
    /// Shaken from side to side in the hand, for so many tenths of a second.
    Shake { tenths: u8 },
}

const KNOCK_US: u64 = 6_000;
const KNOCK_EVERY_US: u64 = 250_000;
const KNOCK_MG: f64 = 3_000.0;
const STEP_US: u64 = 500_000;
const STEP_MG: f64 = 350.0;
/// A hand goes some 13 mm to each side, six times a second, and turns the
/// wrist with it: 2 g along its side, some of it along the others.
const SHAKE_EVERY_US: u64 = 160_000;
const SHAKE_MG: [f64; 3] = [2_000.0, 700.0, 500.0];
const SHAKE_MDPS: [f64; 3] = [60_000.0, 90_000.0, 250_000.0];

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
    /// knocks on it; 1, any, and the steps; 2, any, and the tenths of a second
    /// it is shaken.
    pub fn of(b: &[u8]) -> Option<Move> {
        match *b {
            [0, side, times] => {
                let (_, axis, back) = *SIDES.get(side as usize)?;
                Some(Move::Knock { axis, back, times })
            }
            [1, _, steps] => Some(Move::Walk { steps }),
            [2, _, tenths] => Some(Move::Shake { tenths }),
            _ => None,
        }
    }

    fn lasts_us(&self) -> u64 {
        match self {
            Move::Knock { times, .. } => *times as u64 * KNOCK_EVERY_US,
            Move::Walk { steps } => *steps as u64 * STEP_US,
            Move::Shake { tenths } => *tenths as u64 * 100_000,
        }
    }

    /// Its part in @accel, in mg, and in @gyro, in mdps, this long after it began.
    fn add(&self, us: u64, accel: &mut [f64; 3], gyro: &mut [f64; 3]) {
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
            Move::Shake { .. } => {
                // It is pushed hardest at each end, and turns fastest half-way.
                let (push, turn) = (std::f64::consts::TAU * us as f64 / SHAKE_EVERY_US as f64).sin_cos();
                for i in 0..3 {
                    accel[i] += SHAKE_MG[i] * push;
                    gyro[i] += SHAKE_MDPS[i] * turn;
                }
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
    pub cell: Cell,
    /// The magnetic connector has 5 V from outside: a dock's.
    pub magnet: bool,
    /// What J3 takes from its 5 V, in mA.
    pub five_volts_ma: f64,
    /// What is taken from the board's own supply (SYS), over what the board
    /// takes by itself, in mA.
    pub system_ma: f64,
    pub motion: Motion,
    /// The motion sensors read what is there and nothing else: no noise, and no
    /// magnets on the board. For the tests of everything else they do.
    pub perfect: bool,
    /// How the vibration motor shakes, whenever it changes, for the accelerometer
    /// to take: from when, and [`lra::Shake`].
    pub shakes: Vec<(u64, lra::Shake)>,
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
    /// The register where a read that goes on starts, @n bytes after @reg:
    /// a FIFO's address does not go on to the next one.
    fn after(&self, reg: u8, n: usize) -> u8 {
        reg.wrapping_add(n as u8)
    }

    /// Whether it acknowledges its address now.
    fn answers(&mut self, _ctx: &mut Ctx) -> bool {
        true
    }
}
