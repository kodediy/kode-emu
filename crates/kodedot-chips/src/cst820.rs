//! The touch controller, CST820 (Hynitron, on the screen's module), whoever
//! talks to it. Its data sheet (V1.0) and the CST816D's (V1.3), which says the
//! same in more words, give its modes and times and send whoever wants its
//! registers to the maker. Those here are of the map Hynitron gives for its
//! family (CST816S register declaration), and what it comes up with, what a
//! Kode Dot's own part was seen to have (docs.kode.diy, kdrv/cst820).
//!
//! It looks at the glass every scan period, and tells its fingers, two at most,
//! by its frame (01h-0Ch) and by low pulses on INT, for what IrqCtl asks: each
//! report, a change, a gesture. Left alone with auto-sleep on it scans in low
//! power and answers nothing until a finger comes; asked for gestures alone, it
//! then wakes the host with the first one it knows. In deep sleep and in reset,
//! nothing at all. Its supply is the board's 3.3 V, always there: the
//! expander's P7 gives the panel its own, and not the touch.
//!
//! Where none of them says, or they say two things:
//! - A gesture's measures: a slide is 40 pixels, a click less than 0.3 s, a
//!   second one within 0.3 s makes it double, and a long press is 1 s. A slide
//!   is told as it happens; again every 40 pixels with its EnCon bit.
//! - The second finger. The data sheets promise "real two-point operation", and
//!   the map has one point. It is taken to be 6 bytes after the first (09h-0Ch),
//!   where the drivers that read it look for it (bb_captouch), with 2 in 02h.
//!   Two fingers make no gesture, for there is no code for one, and the one that
//!   stays goes on as the first.
//! - The interrupt's edge can be the rising one, by the data sheets; no register
//!   of the map chooses it.
//! - AutoReset and LongPressTime (FBh, FCh) come up at 0, off: the map has 10 s
//!   for the second, but this part's firmware has its own values wherever they
//!   were read, and nobody has seen it reset under a finger.
//! - AutoSleepTime at 0, as this part has it, is taken as the 2 s of its data
//!   sheet.
//! - It answers 100 ms after its reset or its supply, the least the data sheet
//!   has a program wait.
//! - 03h written to E5h is deep sleep: it is in no map, and in every driver.
//! - A touch shorter than a scan is held for one, so that a click is never lost.
//! - A pulse of INT is as short as the emulator's word of the time lets it be,
//!   about a millisecond; the expander reads it at its own length.
//! - The low-power scan's settings (F4h-F8h) are kept and change nothing, and
//!   its readings (B0h-B3h, F0h-F3h) are 0: there is no noise on this glass.

use crate::{Chip, Ctx, Event};

const REG_GESTURE: usize = 0x01;
const REG_FINGERS: usize = 0x02;
const REG_XH: usize = 0x03;
const REG_SECOND: usize = 0x09; // to 0Ch, as the first
const REG_LAST: usize = 0x0C;
const REG_CHIP_ID: usize = 0xA7;
const REG_SLEEP: usize = 0xE5;
const DEEP: u8 = 0x03;
const REG_MOTION_MASK: usize = 0xEC;
const REG_PULSE_WIDTH: usize = 0xED; // 0.1 ms
const REG_SCAN_PERIOD: usize = 0xEE; // 10 ms
const REG_SLIDE_ANGLE: usize = 0xEF; // tan x 10
const REG_LP_RAW: usize = 0xF0; // to F3h, read only
const REG_AUTO_SLEEP: usize = 0xF9; // s
const REG_IRQ_CTL: usize = 0xFA;
const REG_AUTO_RESET: usize = 0xFB; // s
const REG_LONG_PRESS: usize = 0xFC; // s
const REG_IO_CTL: usize = 0xFD;
const REG_NO_AUTO_SLEEP: usize = 0xFE;
/// What a Kode Dot's part comes up with, but for its zeros.
const DEFAULTS: [(usize, u8); 12] = [
    (REG_CHIP_ID, 0xB7),
    (REG_CHIP_ID + 1, 0x28),
    (REG_CHIP_ID + 2, 0xC3),
    (REG_PULSE_WIDTH, 1),
    (REG_SCAN_PERIOD, 1),
    (REG_SLIDE_ANGLE, 10),
    (0xF4, 5),
    (0xF5, 48),
    (0xF6, 3),
    (0xF7, 7),
    (REG_IRQ_CTL, EN_TOUCH | EN_CHANGE),
    (REG_NO_AUTO_SLEEP, 1),
];

// IrqCtl.
const EN_TEST: u8 = 0x80;
const EN_TOUCH: u8 = 0x40;
const EN_CHANGE: u8 = 0x20;
const EN_MOTION: u8 = 0x10;
const ONCE_LONG: u8 = 0x01;
// MotionMask.
const EN_DOUBLE: u8 = 0x01;
const EN_CON_UD: u8 = 0x02;
const EN_CON_LR: u8 = 0x04;
// IOCtl.
const SOFT_RESET: u8 = 0x04;

// The gesture codes and, in the top bits of 03h, the finger's event.
const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 3;
const RIGHT: u8 = 4;
const CLICK: u8 = 5;
const DOUBLE: u8 = 0x0B;
const LONG: u8 = 0x0C;
const EV_DOWN: u8 = 0;
const EV_UP: u8 = 1;
const EV_CONTACT: u8 = 2;

const SLIDE_PX: i32 = 40;
const CLICK_US: u64 = 300_000;
const LONG_US: u64 = 1_000_000;
const BOOT_US: u64 = 100_000;
const SECOND: u64 = 1_000_000;

const NOT_IN_MAP: &str = "a register that is not in its map was written: here it is kept and does nothing";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Its reset is held low.
    Off,
    /// Starting, up to this time.
    Boot(u64),
    Dynamic,
    /// The low-power scan.
    Standby,
    Deep,
}

/// A touch the controller has reported, while it lasts.
#[derive(Clone, Copy)]
struct Contact {
    since: u64,
    /// Where the slide being measured began.
    from: (i32, i32),
    gesture: u8,
    /// There have been two fingers.
    two: bool,
}

pub struct Cst820 {
    reg: [u8; 256],
    mode: Mode,
    held: bool,
    /// The glass: where the finger is or was last, whether it is there, and
    /// whether it came since the last scan.
    at: (u16, u16),
    down: bool,
    landed: bool,
    second: Option<(u16, u16)>,
    contact: Option<Contact>,
    /// A click that may be the first of two.
    click: Option<u64>,
    next_scan: u64,
    /// Since when nobody touches it.
    idle: u64,
    /// INT is low up to this time.
    low_until: u64,
    told: bool,
}

impl Default for Cst820 {
    fn default() -> Self {
        Cst820 {
            reg: Self::registers(),
            mode: Mode::Boot(BOOT_US),
            held: false,
            at: (0, 0),
            down: false,
            landed: false,
            second: None,
            contact: None,
            click: None,
            next_scan: 0,
            idle: 0,
            low_until: 0,
            told: false,
        }
    }
}

impl Cst820 {
    fn registers() -> [u8; 256] {
        let mut reg = [0; 256];
        for (r, v) in DEFAULTS {
            reg[r] = v;
        }
        reg
    }

    /// Its reset: every register as it comes up, and a while with no answer.
    fn restart(&mut self, now: u64) {
        self.reg = Self::registers();
        self.contact = None;
        self.click = None;
        self.low_until = 0;
        self.mode = if self.held { Mode::Off } else { Mode::Boot(now + BOOT_US) };
    }

    /// Its reset line, which is the screen's too.
    pub fn set_reset(&mut self, ctx: &mut Ctx, held: bool) {
        if held != self.held {
            self.held = held;
            self.restart(ctx.now_us);
        }
    }

    /// INT pulled low from outside, which resets it if IOCtl lets it.
    pub fn int_pulled(&mut self, ctx: &mut Ctx) {
        if self.awake() && self.reg[REG_IO_CTL] & SOFT_RESET != 0 {
            self.restart(ctx.now_us);
        }
    }

    pub fn set_touch(&mut self, ctx: &mut Ctx, pressed: bool, x: u16, y: u16) {
        self.set_fingers(ctx, pressed.then_some((x, y)), None);
    }

    /// The fingers on the glass. The second is one only beside the first.
    pub fn set_fingers(&mut self, ctx: &mut Ctx, first: Option<(u16, u16)>, second: Option<(u16, u16)>) {
        if let Some((x, y)) = first {
            self.at = (x & 0xFFF, y & 0xFFF);
            self.landed |= !self.down;
        }
        self.down = first.is_some();
        self.second = second.filter(|_| self.down).map(|(x, y)| (x & 0xFFF, y & 0xFFF));
        self.tick(ctx);
    }

    /// INT is asserted, low.
    pub fn irq(&self, ctx: &Ctx) -> bool {
        ctx.now_us < self.low_until
    }

    fn awake(&self) -> bool {
        self.mode == Mode::Dynamic
    }

    /// Its registers' seconds.
    fn seconds(&self, reg: usize) -> u64 {
        self.reg[reg] as u64 * SECOND
    }

    /// Time goes on: the scans that were due.
    pub fn tick(&mut self, ctx: &mut Ctx) {
        let now = ctx.now_us;
        if let Mode::Boot(until) = self.mode {
            if now >= until {
                self.mode = Mode::Dynamic;
                self.next_scan = now;
                self.idle = now;
            }
        }
        if !matches!(self.mode, Mode::Dynamic | Mode::Standby) || now < self.next_scan {
            return;
        }
        self.next_scan = now + self.reg[REG_SCAN_PERIOD].max(1) as u64 * 10_000;
        self.scan(now);
    }

    fn scan(&mut self, now: u64) {
        let touched = self.down || std::mem::take(&mut self.landed);
        self.landed = false;
        if self.mode == Mode::Standby {
            if !touched {
                return;
            }
            self.mode = Mode::Dynamic;
        }
        // What asks for a pulse in this scan.
        let mut why = EN_TEST;
        if touched {
            why |= EN_TOUCH;
            self.idle = now;
            let (x, y) = (self.at.0 as i32, self.at.1 as i32);
            let new = self.contact.is_none();
            let mut c = self.contact.unwrap_or(Contact { since: now, from: (x, y), gesture: 0, two: false });
            if new {
                why |= EN_CHANGE;
                self.reg[REG_GESTURE] = 0;
            }
            if self.second.is_some() != (self.reg[REG_FINGERS] == 2) {
                why |= EN_CHANGE;
            }
            c.two |= self.second.is_some();
            if !c.two {
                why |= self.moved(&mut c, now, (x, y));
            }
            self.contact = Some(c);
            self.frame(if new { EV_DOWN } else { EV_CONTACT });
            let held = now - c.since;
            let over = |s: u64| s != 0 && held >= s;
            if (c.gesture == 0 && over(self.seconds(REG_AUTO_RESET))) || over(self.seconds(REG_LONG_PRESS)) {
                self.restart(now);
                return;
            }
        } else if let Some(c) = self.contact.take() {
            why |= EN_CHANGE;
            self.frame(EV_UP);
            if c.gesture == 0 && !c.two && now - c.since < CLICK_US {
                let second = self.click.take().is_some();
                if second {
                    why |= self.gesture(DOUBLE);
                } else if self.reg[REG_MOTION_MASK] & EN_DOUBLE != 0 {
                    self.click = Some(now);
                } else {
                    why |= self.gesture(CLICK);
                }
            }
        }
        // No second click came in time.
        if self.contact.is_none() && self.click.is_some_and(|at| now - at >= CLICK_US) {
            self.click = None;
            why |= self.gesture(CLICK);
        }
        if self.reg[REG_IRQ_CTL] & why & (EN_TEST | EN_TOUCH | EN_CHANGE | EN_MOTION) != 0 {
            self.low_until = now + self.reg[REG_PULSE_WIDTH].max(1) as u64 * 100;
        }
        let sleeps_after = match self.seconds(REG_AUTO_SLEEP) {
            0 => 2 * SECOND,
            s => s,
        };
        if !touched && self.reg[REG_NO_AUTO_SLEEP] == 0 && now - self.idle >= sleeps_after {
            self.mode = Mode::Standby;
        }
    }

    fn gesture(&mut self, code: u8) -> u8 {
        self.reg[REG_GESTURE] = code;
        EN_MOTION
    }

    /// The gesture a finger is making, if one is due.
    fn moved(&mut self, c: &mut Contact, now: u64, (x, y): (i32, i32)) -> u8 {
        let (dx, dy) = (x - c.from.0, y - c.from.1);
        if c.gesture == LONG {
            return if self.reg[REG_IRQ_CTL] & ONCE_LONG == 0 { EN_MOTION } else { 0 };
        }
        if dx.abs().max(dy.abs()) >= SLIDE_PX {
            let across = dy.abs() * 10 <= dx.abs() * self.reg[REG_SLIDE_ANGLE] as i32;
            let (code, again) = match (across, dx > 0, dy > 0) {
                (true, true, _) => (RIGHT, EN_CON_LR),
                (true, false, _) => (LEFT, EN_CON_LR),
                (false, _, true) => (DOWN, EN_CON_UD),
                (false, _, false) => (UP, EN_CON_UD),
            };
            if c.gesture == 0 || self.reg[REG_MOTION_MASK] & again != 0 {
                *c = Contact { from: (x, y), gesture: code, ..*c };
                return self.gesture(code);
            }
        } else if c.gesture == 0 && now - c.since >= LONG_US {
            c.gesture = LONG;
            return self.gesture(LONG);
        }
        0
    }

    fn frame(&mut self, event: u8) {
        let point = |event: u8, (x, y): (u16, u16)| [event << 6 | (x >> 8) as u8, x as u8, (y >> 8) as u8, y as u8];
        let had = self.reg[REG_FINGERS] == 2;
        self.reg[REG_FINGERS] = if event == EV_UP { 0 } else { 1 + self.second.is_some() as u8 };
        self.reg[REG_XH..REG_XH + 4].copy_from_slice(&point(event, self.at));
        if let Some(at) = self.second {
            let event = if had { EV_CONTACT } else { EV_DOWN };
            self.reg[REG_SECOND..=REG_LAST].copy_from_slice(&point(event, at));
        } else if had {
            self.reg[REG_SECOND] = EV_UP << 6 | self.reg[REG_SECOND] & 0x0F;
        }
    }
}

impl Chip for Cst820 {
    fn addr(&self) -> u8 {
        0x15
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        self.restart(ctx.now_us);
    }

    fn answers(&mut self, ctx: &mut Ctx) -> bool {
        self.tick(ctx);
        self.awake()
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        for (i, &b) in v.iter().enumerate() {
            let r = reg.wrapping_add(i as u8) as usize;
            match r {
                REG_GESTURE..=REG_LAST | 0xA7..=0xA9 | 0xB0..=0xB3 | REG_LP_RAW..=0xF3 => continue, // read only
                REG_SLEEP if b == DEEP => {
                    self.mode = Mode::Deep;
                    self.contact = None;
                    self.low_until = 0;
                    return true;
                }
                REG_SLEEP | REG_MOTION_MASK..=REG_NO_AUTO_SLEEP => {}
                _ if self.told => {}
                _ => {
                    self.told = true;
                    ctx.events.push(Event::Odd { chip: "CST820", what: NOT_IN_MAP });
                }
            }
            self.reg[r] = b;
            if r == REG_NO_AUTO_SLEEP {
                self.idle = ctx.now_us;
            }
        }
        true
    }

    fn read(&mut self, _ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        for (i, b) in v.iter_mut().enumerate() {
            *b = self.reg[reg.wrapping_add(i as u8) as usize];
        }
        true
    }
}
