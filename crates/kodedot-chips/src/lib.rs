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
mod bq25896;
mod cell;
mod cst820;
mod cw2217;
mod es8311;
mod ktd2026;
mod lra;
mod qmc5883p;
mod qmi8658a;
mod tca6408a;

pub use aw86233::Aw86233;
pub use board::Board;
pub use bq25896::Bq25896;
pub use cell::{Cell, CELL_OCV_MV, CELL_OCV_PCT};
pub use cst820::Cst820;
pub use cw2217::Cw2217;
pub use es8311::Es8311;
pub use ktd2026::Ktd2026;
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
    /// The codec's DAC volume and mute as a gain, 256 = 0 dB, 0 = muted,
    /// whenever it changes.
    Gain(i32),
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

/// The world as a chip sees it.
#[derive(Debug, Default)]
pub struct Ctx {
    /// The emulated time, in microseconds.
    pub now_us: u64,
    pub battery: Battery,
    pub cell: Cell,
    /// What J3 takes from its 5 V, in mA.
    pub five_volts_ma: f64,
    pub motion: Motion,
    /// What the chips raised, oldest first, for whoever drains it.
    pub events: Vec<Event>,
}

/// One chip on the bus. A false from `write` or `read` is a NACK.
pub trait Chip {
    fn addr(&self) -> u8;
    fn reset(&mut self, ctx: &mut Ctx);
    /// Whether all the bytes of an access that gets to @reg are its own: the
    /// address does not go on to the next one, as at a FIFO's.
    fn stays(&self, _reg: u8) -> bool {
        false
    }
    /// Write `v` from `reg` on.
    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool;
    /// Read `v.len()` bytes from `reg` on.
    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool;
}
