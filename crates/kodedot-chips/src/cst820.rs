//! The touch controller, CST820 (Hynitron, on the screen's module), whoever
//! talks to it. Its data sheet (V1.0) and the CST816D's (V1.3), which says the
//! same in more words, give its modes and times and send whoever wants its
//! registers to the maker. Those here are of the map Hynitron gives for its
//! family (CST816S register declaration), and what they do and hold, what a
//! Kode Dot's own part was seen to do (`tools/touch_bench`, a board v3.2).
//!
//! It looks at the glass every scan period, and tells its fingers, two at most,
//! by its frame (01h-0Ch) and by low pulses on INT, for what IrqCtl asks: each
//! report, a change, a gesture. Left alone with auto-sleep on it scans in low
//! power and answers nothing until a finger comes; asked for gestures alone, it
//! then wakes the host with the first one it knows. In deep sleep and in reset,
//! nothing at all. Its supply is the board's 3.3 V, always there: the
//! expander's P7 gives the panel its own, and not the touch.
//!
//! Measured:
//! - A slide is 31 pixels one way, and is told once, in one report, as the
//!   finger gets there. MotionMask's EnCon bits, which should repeat it, do not.
//! - A click is told by the report after the finger goes, however long it was
//!   there: 2.3 s were one, and no long press (0Ch) was ever told. With double
//!   clicks on, it is 330 ms later, if no other finger came: then it is double.
//! - A finger keeps its number, 0 or 1, in the top of its 05h or 0Bh, and the
//!   lower one goes first. One that leaves is told so in its place, and next
//!   time the one that stays has the first place. Two make no gesture, and the
//!   place of the second, when there is none, reads FFh.
//! - A scan is 14.7 ms and 0.64 more for each one of IrqPulseWidth, which is
//!   taken for the length of its pulse; the map says 0.1.
//! - It answers 25.6 ms after its reset, with nothing yet in its registers.
//! - AutoSleepTime at 2 is asleep after 3 s.
//! - Asleep and asked for gestures alone, it tells of the gesture that wakes it
//!   and not of where the finger is.
//!
//! Where nothing says, or two things are said:
//! - A click may move less than 15 pixels: 4 were one, and 26 were not.
//! - Its registers are taken to be there at the 100 ms that the data sheet has a
//!   program wait: they were 200 ms later.
//! - Three slides of some forty were told by nothing, for no reason found, and
//!   it stopped answering twice in four minutes and came back with its settings
//!   lost. Neither happens here.
//! - The interrupt's edge can be the rising one, by the data sheets; no register
//!   of the map chooses it.
//! - AutoReset and LongPressTime (FBh, FCh) come up at 0, off.
//! - AutoSleepTime at 0, as it comes up, is taken as the 2 s of its data sheet.
//! - 03h written to E5h is deep sleep: it is in no map, and in every driver.
//! - A touch shorter than a scan is held for one, so that a click is never lost.
//! - A pulse of INT is as short as the emulator's word of the time lets it be,
//!   about a millisecond; the expander reads it at its own length.
//! - The slide's angle (EFh, 0 as it comes up) and the low-power scan's settings
//!   (F4h-F8h) are kept and change nothing: a slide goes the way it went most. The
//!   readings of that scan (B0h-B3h, F0h-F3h) stay as they were seen at rest.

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
const REG_PULSE_WIDTH: usize = 0xED; // PULSE_US
const REG_SCAN_PERIOD: usize = 0xEE; // 10 ms, or SCAN_US at 0
const REG_LP_RAW: usize = 0xF0; // to F3h, read only
const REG_AUTO_SLEEP: usize = 0xF9; // s
const REG_IRQ_CTL: usize = 0xFA;
const REG_AUTO_RESET: usize = 0xFB; // s
const REG_LONG_PRESS: usize = 0xFC; // s
const REG_IO_CTL: usize = 0xFD;
const REG_NO_AUTO_SLEEP: usize = 0xFE;
/// What a Kode Dot's part comes up with, but for its zeros: from each register on.
const DEFAULTS: [(usize, &[u8]); 9] = [
    (0x29, &[0xFF; 11]),
    (REG_CHIP_ID, &[0xB7, 0x28, 0xC3, 0xFF]),
    (0xB0, &[0x01, 0x48, 0x01, 0x4A]),
    (0xCC, &[0x46, 0x56, 0x55, 0x54, 0x53, 0x52, 0x51, 0x10, 0x40, 0x41, 0x50, 0x17, 0x42, 0x43, 0x44, 0x45]),
    (0xEA, &[5]),
    (REG_PULSE_WIDTH, &[1]),
    (REG_LP_RAW, &[0x40, 0x40]),
    (REG_IRQ_CTL, &[EN_TOUCH | EN_CHANGE]),
    (REG_NO_AUTO_SLEEP, &[1]),
];

// IrqCtl.
const EN_TEST: u8 = 0x80;
const EN_TOUCH: u8 = 0x40;
const EN_CHANGE: u8 = 0x20;
const EN_MOTION: u8 = 0x10;
// MotionMask.
const EN_DOUBLE: u8 = 0x01;
// IOCtl.
const SOFT_RESET: u8 = 0x04;

// The gesture codes and, in the top bits of 03h, the finger's event.
const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 3;
const RIGHT: u8 = 4;
const CLICK: u8 = 5;
const DOUBLE: u8 = 0x0B;
const EV_DOWN: u8 = 0;
const EV_UP: u8 = 1;
const EV_CONTACT: u8 = 2;

const SLIDE_PX: i32 = 31;
const CLICK_PX: i32 = 15;
const DOUBLE_US: u64 = 330_000;
const SCAN_US: u64 = 14_660;
const PULSE_US: u64 = 640;
/// From its reset to its first answer, and to its registers.
const ANSWERS_US: u64 = 25_600;
const BOOT_US: u64 = 100_000;
const SECOND: u64 = 1_000_000;

const NOT_IN_MAP: &str = "a register that is not in its map was written: here it is kept and does nothing";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Its reset is held low.
    Off,
    /// Starting, since this time.
    Boot(u64),
    Dynamic,
    /// The low-power scan.
    Standby,
    Deep,
}

/// A touch the controller has reported, while it lasts.
#[derive(Clone, Copy)]
struct Contact {
    /// Where it began.
    from: (i32, i32),
    since: u64,
    /// It has moved more than a click does.
    moved: bool,
    slid: bool,
    /// There have been two fingers.
    two: bool,
    /// It woke the chip, which only tells of gestures.
    unseen: bool,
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
    /// The fingers of the last report, by their number.
    seen: [Option<(u16, u16)>; 2],
    contact: Option<Contact>,
    /// The clicks not told yet, and when they are.
    clicks: (u8, u64),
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
            mode: Mode::Boot(0),
            held: false,
            at: (0, 0),
            down: false,
            landed: false,
            second: None,
            seen: [None; 2],
            contact: None,
            clicks: (0, 0),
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
            reg[r..r + v.len()].copy_from_slice(v);
        }
        reg
    }

    /// Its reset: every register as it comes up, and a while with no answer.
    fn restart(&mut self, now: u64) {
        self.reg = Self::registers();
        self.contact = None;
        self.seen = [None; 2];
        self.clicks = (0, 0);
        self.low_until = 0;
        self.mode = if self.held { Mode::Off } else { Mode::Boot(now) };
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

    fn pulse_us(&self) -> u64 {
        self.reg[REG_PULSE_WIDTH].max(1) as u64 * PULSE_US
    }

    /// Its registers' seconds.
    fn seconds(&self, reg: usize) -> u64 {
        self.reg[reg] as u64 * SECOND
    }

    /// Time goes on: the scans that were due.
    pub fn tick(&mut self, ctx: &mut Ctx) {
        let now = ctx.now_us;
        if let Mode::Boot(since) = self.mode {
            if now >= since + BOOT_US {
                self.mode = Mode::Dynamic;
                self.next_scan = now;
                self.idle = now;
            }
        }
        if !matches!(self.mode, Mode::Dynamic | Mode::Standby) || now < self.next_scan {
            return;
        }
        let period = match self.reg[REG_SCAN_PERIOD] {
            0 => SCAN_US,
            n => n as u64 * 10_000,
        };
        self.next_scan = now + period + self.pulse_us();
        self.scan(now);
    }

    fn scan(&mut self, now: u64) {
        let touched = self.down || std::mem::take(&mut self.landed);
        self.landed = false;
        let mut woken = false;
        if self.mode == Mode::Standby {
            if !touched {
                return;
            }
            self.mode = Mode::Dynamic;
            woken = true;
        }
        // What asks for a pulse in this scan.
        let mut why = EN_TEST;
        let fingers = if touched { [Some(self.at), self.second] } else { [None; 2] };
        if touched {
            why |= EN_TOUCH;
            self.idle = now;
            self.clicks.1 = now + DOUBLE_US;
            let (x, y) = (self.at.0 as i32, self.at.1 as i32);
            let mut c = self.contact.unwrap_or(Contact {
                from: (x, y),
                since: now,
                moved: false,
                slid: false,
                two: false,
                unseen: woken && self.reg[REG_IRQ_CTL] == EN_MOTION,
            });
            c.two |= self.second.is_some();
            why |= self.gesture(c.slide((x, y)));
            self.contact = Some(c);
            if !c.unseen {
                why |= self.frame(fingers);
            }
            let over = |s: u64| s != 0 && now - c.since >= s;
            let still = !c.moved && !c.two;
            if (still && over(self.seconds(REG_AUTO_RESET))) || over(self.seconds(REG_LONG_PRESS)) {
                self.restart(now);
                return;
            }
        } else if let Some(c) = self.contact.take() {
            why |= self.gesture(None);
            why |= if c.unseen { EN_CHANGE } else { self.frame(fingers) };
            self.clicks = match self.reg[REG_MOTION_MASK] & EN_DOUBLE != 0 {
                _ if c.moved || c.two => (0, 0),
                true => (self.clicks.0 + 1, now + DOUBLE_US),
                false => (1, now),
            };
        } else if self.clicks.0 > 0 && now >= self.clicks.1 {
            why |= self.gesture(Some(if self.clicks.0 > 1 { DOUBLE } else { CLICK }));
            self.clicks.0 = 0;
        }
        if self.reg[REG_IRQ_CTL] & why & (EN_TEST | EN_TOUCH | EN_CHANGE | EN_MOTION) != 0 {
            self.low_until = now + self.pulse_us();
        }
        let sleeps_after = match self.seconds(REG_AUTO_SLEEP) {
            0 => 2 * SECOND,
            s => s + SECOND,
        };
        if !touched && self.reg[REG_NO_AUTO_SLEEP] == 0 && now - self.idle >= sleeps_after {
            self.mode = Mode::Standby;
        }
    }

    /// The gesture of this report.
    fn gesture(&mut self, code: Option<u8>) -> u8 {
        self.reg[REG_GESTURE] = code.unwrap_or(0);
        if code.is_some() {
            EN_MOTION
        } else {
            0
        }
    }

    /// The fingers of this report, by their number, against the last one's.
    fn frame(&mut self, fingers: [Option<(u16, u16)>; 2]) -> u8 {
        let was = std::mem::replace(&mut self.seen, fingers);
        let mut places = (0..2).filter_map(|n| {
            let (event, (x, y)) = match (was[n], fingers[n]) {
                (None, now) => (EV_DOWN, now?),
                (_, Some(now)) => (EV_CONTACT, now),
                (Some(last), None) => (EV_UP, last),
            };
            Some([event << 6 | (x >> 8) as u8, x as u8, (n as u8) << 4 | (y >> 8) as u8, y as u8])
        });
        if let Some(place) = places.next() {
            self.reg[REG_XH..REG_XH + 4].copy_from_slice(&place);
            self.reg[REG_SECOND..=REG_LAST].copy_from_slice(&places.next().unwrap_or([0xFF; 4]));
        }
        self.reg[REG_FINGERS] = fingers.iter().flatten().count() as u8;
        let there = |f: [Option<_>; 2]| f.map(|f| f.is_some());
        if there(was) == there(fingers) {
            0
        } else {
            EN_CHANGE
        }
    }
}

impl Contact {
    /// The slide it has just made, once.
    fn slide(&mut self, (x, y): (i32, i32)) -> Option<u8> {
        let (dx, dy) = (x - self.from.0, y - self.from.1);
        let far = dx.abs().max(dy.abs());
        self.moved |= far >= CLICK_PX;
        if self.two || self.slid || far < SLIDE_PX {
            return None;
        }
        self.slid = true;
        Some(match (dx.abs() >= dy.abs(), dx > 0, dy > 0) {
            (true, true, _) => RIGHT,
            (true, false, _) => LEFT,
            (false, _, true) => DOWN,
            (false, _, false) => UP,
        })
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
        self.awake() || matches!(self.mode, Mode::Boot(since) if ctx.now_us >= since + ANSWERS_US)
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
            *b = if self.awake() { self.reg[reg.wrapping_add(i as u8) as usize] } else { 0 };
        }
        true
    }
}
