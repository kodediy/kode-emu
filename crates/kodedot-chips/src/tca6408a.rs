//! The expander, TCA6408A (U24), as its data sheet has it (Texas Instruments,
//! SCPS192E): its four registers, its interrupt and its pins as they are wired
//! on the board, whoever talks to it.
//!
//! P0-P4 are the five buttons, to ground and pulled up; P5 the IMU's INT1; P6
//! the touch controller's INT, pulled up on its module; P7 the enable of the
//! screen's supply, pulled down. INT (a P4 pin, active low) is held while an
//! input is not as it was last read from the input port, and let go by reading
//! that port or by the input going back. RESET is tied high on the Kode Dot,
//! and ADDR low: the P4's reset leaves it as it was, only power brings its
//! defaults back, and it answers at 0x20.
//!
//! Where the data sheet does not say, or says two things:
//! - The command byte has two bits that count, B1 and B0, and the rest are 0 in
//!   its table: here the rest are not looked at, and it is told.
//! - Nothing steps the register on: each byte more, read or written, is for the
//!   same one, as in its figure 8-8.
//! - The inversion is for "pins defined as inputs": an output reads as it is.
//! - What an inversion turns does not raise INT: that is for "any rising or
//!   falling edge of the port inputs".
//! - A pin driven high into a pressed button reads low: the button is metal to
//!   ground, and the pin gives 10 mA.
//! - INT comes 4 us after its input at most, which is less than what the P4's
//!   pins are told in; here it comes at once.

use crate::{Chip, Ctx, Event, BTN_BOT, BTN_DOWN, BTN_LEFT, BTN_RIGHT, BTN_UP, PIN_IOEXP_INT};

const REG_INPUT: u8 = 0;
const REG_OUTPUT: u8 = 1;
const REG_POLARITY: u8 = 2;
/// Which expander pin each button is on (kbsp_pins.h, KBSP_IOEXP_BIT_*).
const BUTTON_BITS: [(u8, u8); 5] = [(BTN_BOT, 0), (BTN_UP, 1), (BTN_LEFT, 2), (BTN_DOWN, 3), (BTN_RIGHT, 4)];
const BIT_IMU_INT1: u8 = 5;
const BUTTONS: u8 = 0x1F;
const BIT_TP_INT: u8 = 6;
const BIT_DSP_PWR: u8 = 7;
/// What the pins read with nothing driving them: P7's pull-down.
const AT_REST: u8 = !(1 << BIT_DSP_PWR);

const COMMAND: &str = "its command byte has bits 7 to 2 set, which the data sheet keeps at 0";

pub struct Tca6408a {
    out: u8,
    pol: u8,
    cfg: u8,
    /// What the board puts on the pins, 1 = high.
    pins: u8,
    /// The pins as the input port was last read.
    seen: u8,
    /// INT as last told, high at rest.
    int: Option<bool>,
    /// RESET is held low: its registers stay as they come up and it answers nobody.
    held: bool,
    /// ADDR is high.
    addr: bool,
    said: Vec<&'static str>,
}

impl Default for Tca6408a {
    fn default() -> Self {
        Tca6408a {
            out: 0xFF,
            pol: 0x00,
            cfg: 0xFF,
            pins: AT_REST,
            seen: AT_REST,
            int: None,
            held: false,
            addr: false,
            said: vec![],
        }
    }
}

impl Tca6408a {
    /// The levels on the pins, whoever drives them.
    fn levels(&self) -> u8 {
        let pressed = !self.pins & BUTTONS;
        (self.pins & self.cfg) | (self.out & !self.cfg & !pressed)
    }

    fn update_int(&mut self, ctx: &mut Ctx) {
        // An output cannot raise it.
        let level = self.held || (self.levels() ^ self.seen) & self.cfg == 0;
        if self.int != Some(level) {
            self.int = Some(level);
            ctx.events.push(Event::Pin { pin: PIN_IOEXP_INT, level });
        }
    }

    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "TCA6408A", what });
        }
    }

    fn register(&mut self, ctx: &mut Ctx, command: u8) -> u8 {
        if command > 3 {
            self.odd(ctx, COMMAND);
        }
        command & 3
    }

    /// Its RESET pin, held low or not. The Kode Dot has it pulled up.
    pub fn set_reset(&mut self, ctx: &mut Ctx, held: bool) {
        self.held = held;
        self.reset(ctx);
    }

    /// Its ADDR pin, which says which of its two addresses it has. The Kode
    /// Dot has it to ground.
    pub fn set_addr(&mut self, high: bool) {
        self.addr = high;
    }

    /// A pin that something on the board drives.
    pub fn drive(&mut self, ctx: &mut Ctx, bit: u8, level: bool) {
        self.pins = self.pins & !(1 << bit) | (level as u8) << bit;
        self.update_int(ctx);
    }

    /// The contact of an expander button, a `BTN_*`, closed or open.
    pub fn set_button(&mut self, ctx: &mut Ctx, button: u8, closed: bool) {
        if let Some((_, bit)) = BUTTON_BITS.iter().find(|(b, _)| *b == button) {
            self.drive(ctx, *bit, !closed);
        }
    }

    /// The touch controller's INT line, which reaches the P4 through P6.
    pub fn set_touch_irq(&mut self, ctx: &mut Ctx, asserted: bool) {
        self.drive(ctx, BIT_TP_INT, !asserted);
    }

    /// The P4 holds the touch controller's INT low with P6.
    pub fn pulls_touch_irq(&self) -> bool {
        !(self.cfg | self.out) >> BIT_TP_INT & 1 != 0
    }

    /// The panel has its supply: P7 is driven high.
    pub fn screen_power(&self) -> bool {
        self.levels() >> BIT_DSP_PWR != 0
    }

    /// The motion sensor's INT1, on P5; at high impedance it reads high here.
    pub fn set_imu_int(&mut self, ctx: &mut Ctx, level: Option<bool>) {
        let pins = self.pins & !(1 << BIT_IMU_INT1) | (level.unwrap_or(true) as u8) << BIT_IMU_INT1;
        if pins != self.pins {
            self.pins = pins;
            self.update_int(ctx);
        }
    }
}

impl Chip for Tca6408a {
    fn addr(&self) -> u8 {
        0x20 | self.addr as u8
    }

    fn answers(&mut self, _ctx: &mut Ctx) -> bool {
        !self.held
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        // What the board puts on the pins is not the chip's to forget.
        let (held, addr, int) = (self.held, self.addr, self.int);
        *self = Tca6408a { pins: self.pins, seen: self.pins, held, addr, int, ..Self::default() };
        self.update_int(ctx);
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        let reg = self.register(ctx, reg);
        for &b in v {
            match reg {
                REG_INPUT => {} // "writes to this register have no effect"
                REG_OUTPUT => self.out = b,
                REG_POLARITY => self.pol = b,
                _ => self.cfg = b,
            }
        }
        self.update_int(ctx);
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        let reg = self.register(ctx, reg);
        if reg == REG_INPUT && !v.is_empty() {
            self.seen = self.levels();
        }
        v.fill(match reg {
            REG_INPUT => self.seen ^ (self.pol & self.cfg),
            REG_OUTPUT => self.out,
            REG_POLARITY => self.pol,
            _ => self.cfg,
        });
        self.update_int(ctx);
        true
    }

    /// The control register keeps the last command.
    fn after(&self, reg: u8, _len: usize) -> u8 {
        reg
    }
}
