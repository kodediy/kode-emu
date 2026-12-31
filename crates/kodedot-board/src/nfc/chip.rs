//! The Kode Dot's NFC chip, an ST25R3916B on SPI, by its data sheet (ST,
//! DS13541 revision 11) and not by what one library does with it: its two
//! spaces of registers, its direct commands, its FIFO of 512 bytes, its five
//! timers, its interrupts, its field and the detector of another's, the
//! wake-up mode, and the card it plays by itself out of its own memory.
//!
//! It keeps time: an oscillator takes its while to start, a frame lasts what
//! its bits last on the air, a card answers when its standard says. All of
//! it is counted in periods of the 13.56 MHz carrier. Nothing runs between
//! one message and the next: [`St25r3916::advance`] works out what happened,
//! and [`St25r3916::next_irq`] when the IRQ line will rise by itself.
//!
//! Where the data sheet does not say, or this does not follow it:
//!
//! - What it measures follows its settings: the supply, the regulators, the
//!   driver's resistance, the antenna's tuning. How strongly the antenna loads
//!   it, the shape of its tuning curve and how much a card changes both are
//!   assumed ([`analog`]).
//! - What is near is always well heard: the receiver's gain and filters change
//!   the level it tells, and not whether a frame gets through.
//! - The polarities and the pace that the sheet leaves out of the transparent
//!   and stream modes are assumed too ([`raw`]).
//! - Of the test registers the sheet explains what is done with the few it
//!   names; the others keep what is written, and nothing follows.
//! - Its pins are all here ([`pins`]), those the Kode Dot leaves in the air
//!   included: [`St25r3916`] has them for a board that does not.
//! - Commands given while the oscillator is not running do nothing.

use std::collections::VecDeque;

use super::air::{heard_together, Answer, Frame, Tech};
use super::peer::Peer;
use super::phone::{Act, Phone, Reading, Timed};
use super::tag::{from_air, to_air, Heard, LayerA, Tag};
use super::wave;

mod analog;
mod pins;
mod raw;

pub use pins::{Clock, Probe, I2C_ADDR};
use raw::Transparent;

/// The reader's chip select, a GPIO the driver drives by hand.
pub const PIN_CS: u8 = 28;
pub const PIN_CLK: u8 = 30;
pub const PIN_MOSI: u8 = 31;
pub const PIN_MISO: u8 = 32;

// Registers (space A).
const IO1: usize = 0x00;
const IO2: usize = 0x01;
const OP_CONTROL: usize = 0x02;
const OP_EN: u8 = 0x80;
const OP_RX_EN: u8 = 0x40;
const OP_TX_EN: u8 = 0x08;
const OP_WU: u8 = 0x04;
const OP_EN_FD: u8 = 0x03;
const MODE: usize = 0x03;
const MODE_TARG: u8 = 0x80;
const BIT_RATE: usize = 0x04;
const ISO14443A: usize = 0x05;
const NO_TX_PAR: u8 = 0x80;
const NO_RX_PAR: u8 = 0x40;
const ANTCL: u8 = 0x01;
const NFC_F0: u8 = 0x20;
const B_SETTINGS: usize = 0x06;
const F_SETTINGS: usize = 0x07;
const PASSIVE_TARGET: usize = 0x08;
const NO_AP2P: u8 = 0x08;
const NO_AUTO_F: u8 = 0x04;
const NO_AUTO_A: u8 = 0x01;
const STREAM: usize = 0x09;
const AUX: usize = 0x0A;
const NO_CRC_RX: u8 = 0x80;
const RX_CONF1: usize = 0x0B;
const RX_CONF2: usize = 0x0C;
const RX_CONF3: usize = 0x0D;
const RX_CONF4: usize = 0x0E;
const MASK_RX_TIMER: usize = 0x0F;
const NO_RESPONSE_TIMER: usize = 0x10;
const TIMER_CONTROL: usize = 0x12;
/// The no-response timer ends by itself, whatever comes.
const NRT_EMV: u8 = 0x02;
/// In the active mode, it starts when the other's field comes, and not when
/// its own goes.
const NRT_NFC: u8 = 0x04;
const GPT: usize = 0x13;
const PPON2: usize = 0x15;
const IRQ_MASK: usize = 0x16; // ..0x19
const IRQ: usize = 0x1A; // ..0x1D, read to clear
const FIFO_STATUS1: usize = 0x1E;
const FIFO_STATUS2: usize = 0x1F;
const COLLISION: usize = 0x20;
const TARGET_STATE: usize = 0x21;
const NUM_TX: usize = 0x22;
const NFCIP_RATE: usize = 0x24;
const AD_RESULT: usize = 0x25;
const ANT_TUNE: usize = 0x26; // A, and B after it
const TX_DRIVER: usize = 0x28;
const PT_MOD: usize = 0x29;
const REGULATOR: usize = 0x2C;
const RSSI: usize = 0x2D;
const GAIN: usize = 0x2E;
const AUX_DISPLAY: usize = 0x31;
const WAKE_UP: usize = 0x32;
/// Amplitude's four registers, and then phase's.
const AMPLITUDE: usize = 0x33;
const PHASE: usize = 0x37;
const MEASURE_DELAY: usize = 0x3B;
const IC_IDENTITY: usize = 0x3F;
/// ST25R3916B, as the board's reads (type 0x30, revision 1).
const IDENTITY: u8 = 0x31;
/// Space B: what the regulators were adjusted to.
const B_REGULATOR: usize = 0x2C;
/// Space B: how long its field is on before it says so.
const B_GUARD: usize = 0x15;
const B_EMD: usize = 0x05;
const B_SUBCARRIER_START: usize = 0x06;
const B_CORRELATOR: usize = 0x0C;
const B_AUX_MOD: usize = 0x28;
const B_TIMING: usize = 0x29;
const B_RES_AM: usize = 0x2A;
const B_TIMING_DISPLAY: usize = 0x2B;
const B_RC: usize = 0x39;
/// A test register: what the pins TAD1 and TAD2 show.
const TEST_PINS: usize = 0x01;

/// Registers as they are after the power comes or "set default", in each
/// space; the others, 0.
const DEFAULTS: [(usize, u8); 11] = [
    (MODE, 0x08),
    (0x0C, 0x2D),
    (0x0D, 0xD8),
    (MASK_RX_TIMER, 0x0C),
    (PPON2, 0x80),
    (0x26, 0x80),
    (0x27, 0x80),
    (0x28, 0x70),
    (0x29, 0x60),
    (0x2A, 0x33),
    (0x2B, 0x22),
];
const DEFAULTS_B: [(usize, u8); 5] = [(0x0B, 0x0C), (0x0C, 0x93), (B_GUARD, 0x33), (0x28, 0x10), (0x29, 0x7C)];

type Irq = (usize, u8);
const I_OSC: Irq = (0, 0x80);
const I_WL: Irq = (0, 0x40);
const I_RXS: Irq = (0, 0x20);
const I_RXE: Irq = (0, 0x10);
const I_TXE: Irq = (0, 0x08);
const I_COL: Irq = (0, 0x04);
const I_RX_REST: Irq = (0, 0x02);
const I_DCT: Irq = (1, 0x80);
const I_NRE: Irq = (1, 0x40);
const I_GPE: Irq = (1, 0x20);
const I_EON: Irq = (1, 0x10);
const I_EOF: Irq = (1, 0x08);
const I_CAC: Irq = (1, 0x04);
const I_CAT: Irq = (1, 0x02);
const I_NFCT: Irq = (1, 0x01);
const I_CRC: Irq = (2, 0x80);
const I_PAR: Irq = (2, 0x40);
const I_ERR2: Irq = (2, 0x20);
const I_WT: Irq = (2, 0x08);
const I_WAM: Irq = (2, 0x04);
const I_WPH: Irq = (2, 0x02);
const I_PPON2: Irq = (3, 0x80);
const I_SL_WL: Irq = (3, 0x40);
const I_APON: Irq = (3, 0x20);
const I_RXE_PTA: Irq = (3, 0x10);
const I_WU_F: Irq = (3, 0x08);
const I_WU_A_X: Irq = (3, 0x02);
const I_WU_A: Irq = (3, 0x01);

const FIFO_MAX: usize = 512;
/// The FIFO asks to be filled under this, and to be emptied over the other.
const FIFO_LOW: usize = 200;
const FIFO_HIGH: usize = 300;

/// The oscillator is stable some 0.7 ms after `en`.
const OSC_START: u64 = 9_500;
/// One conversion of the A/D, and what goes with it.
const MEASURE: u64 = 340;
const ADJUST: u64 = 68_000;
/// The initial RF collision avoidance: 4096/fc of listening, 512/fc for each
/// of `nfc_n`; and then the guard, 75 us of field and what its register adds.
const T_IDT: u64 = 4096;
const T_RFW: u64 = 512;
const T_GUARD: u64 = 1017;
/// The response one's: 768/fc.
const T_ADT: u64 = 768;

/// In power-down, how long another's field keeps it awake: 10 ms.
const T_TEMPORARY: u64 = 135_600;

/// PT memory: ISO 14443-A's identity, FeliCa's, and the slots it answers in.
const PT_A: usize = 0;
const PT_F: usize = 15;
const PT_TSN: usize = 36;
const PT_LEN: usize = 48;

/// 1/fc is 25000/339 ns.
fn periods(ns: u64) -> u64 {
    ns / 25_000 * 339 + ns % 25_000 * 339 / 25_000
}

fn nanoseconds(fc: u64) -> u64 {
    fc / 339 * 25_000 + (fc % 339 * 25_000).div_ceil(339)
}

/// The registers that an address is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bank {
    A,
    B,
    Test,
}

/// What one access is, from its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Nothing clocked yet, or a command that another may follow.
    Start,
    Write {
        addr: usize,
        bank: Bank,
    },
    Read {
        addr: usize,
        bank: Bank,
    },
    /// 0xFB: the next byte is a space-B register's address.
    SpaceB,
    /// 0xFC: the next byte is a test register's address.
    Test,
    FifoLoad,
    FifoRead,
    PtLoad(usize),
    /// The first byte of a read is not one of the memory's yet.
    PtRead(Option<usize>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Off,
    /// Listening for another's, until then; its guard time after.
    Avoiding {
        until: u64,
        guard: u64,
    },
    Guard(u64),
    On,
}

/// What the chip's mode makes of its FIFO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Speaks {
    Frames(Tech),
    /// The stream modes, with no coding of its own: a subcarrier's pulses, or
    /// its phase.
    Pulses,
    Phases,
    Nothing,
}

/// A frame that it is sending: bytes leave the FIFO as they go.
#[derive(Debug, Clone)]
struct Sending {
    /// Every bit there is to send, and the bytes that have gone.
    bits: usize,
    gone: Vec<u8>,
    crc: bool,
    /// When the next byte leaves the FIFO, how long one lasts, and what comes
    /// after the last.
    at: u64,
    byte: u64,
    tail: u64,
    ending: bool,
}

/// What reaches its antenna from the cards.
#[derive(Debug, Clone)]
enum OnAir {
    /// A frame, and its first bit that collides.
    Frame(Frame, Option<usize>),
    /// Bits as a stream mode reports them, each so long.
    Stream(Vec<bool>, u64),
}

/// Who is there with a field of their own.
#[derive(Debug, Clone)]
enum Other {
    Phone(Phone),
    Peer(Peer),
}

impl Other {
    fn next(&self) -> Option<u64> {
        match self {
            Other::Phone(p) => Some(p.next()),
            Other::Peer(p) => p.next(),
        }
    }

    fn due(&mut self, now: u64) -> Vec<Timed> {
        match self {
            Other::Phone(p) => p.due(now),
            Other::Peer(p) => p.due(now),
        }
    }

    fn hear(&mut self, now: u64, f: &Frame) -> Vec<Timed> {
        match self {
            Other::Phone(p) => p.hear(now, f),
            Other::Peer(p) => p.hear(now, f),
        }
    }
}

/// A frame that is coming in.
#[derive(Debug, Clone)]
struct Coming {
    bytes: Vec<u8>,
    taken: usize,
    at: u64,
    byte: u64,
    ends: u64,
    /// How many bits the last byte has.
    last: u8,
    errors: [u8; 4],
    /// It waits for the first bit that collides to be told.
    clash: Option<(u64, u8)>,
}

/// What is already settled, for when its time comes.
#[derive(Debug, Clone)]
enum Later {
    Other(Act),
    Raise(Irq),
    /// MOSI, while the transparent mode has it.
    Mosi(bool),
}

/// The ST25R3916B and what is in front of its antenna.
#[derive(Debug, Clone)]
pub struct St25r3916 {
    now: u64,
    regs: [u8; 64],
    regs_b: [u8; 64],
    regs_test: [u8; 64],
    /// Pending interrupts, 0x1A..0x1D.
    irq: [u8; 4],
    fifo: VecDeque<u8>,
    /// Its status besides the count: underflow, overflow, the last byte's bits.
    fifo_flags: u8,
    pt: [u8; PT_LEN],
    access: Access,
    /// When the oscillator is stable; None, it is off.
    osc: Option<u64>,
    /// It has been started since the power came.
    was_on: bool,
    /// Another's field woke it in power-down, until then.
    temporary: Option<u64>,
    /// The command that is at work, until then.
    busy: Option<(u64, u8)>,
    field: Field,
    sending: Option<Sending>,
    /// What is on its way to the antenna, and when it starts.
    air: VecDeque<(u64, OnAir)>,
    coming: Option<Coming>,
    /// The receiver hears nothing: masked by command, or its wait is over.
    deaf: bool,
    mask_rx: Option<u64>,
    no_response: Option<u64>,
    general: Option<u64>,
    ppon2: Option<u64>,
    wake_up: Option<u64>,
    /// The wake-up mode's measure, put off until then.
    measures: Option<u64>,
    /// When the mask of the receiver last ended.
    unmasked: u64,
    /// The general purpose timer is to turn its field off.
    field_ends: bool,
    /// The end of what it sent has been read: PPON2 can start.
    told: bool,
    /// Something was received, and its own field may come on for it.
    received: bool,
    /// It asked with REQA or WUPA: the answer has no CRC.
    no_crc: bool,
    /// Change AM modulation state.
    modulated: bool,
    /// The gain reduction each receiver starts from.
    gain: [u8; 2],
    transparent: Option<Transparent>,
    /// The transparent mode begins when the chip select goes up.
    entering: bool,
    /// MISO's changes in it.
    miso: Vec<(u64, bool)>,
    /// The last question of another's: when it ended, its kind, and the delay
    /// that an answer to it has.
    question: Option<(u64, Tech, u64)>,
    /// The last frame heard, and the last with which it loaded another's
    /// field: when each began.
    heard: Option<(u64, Frame)>,
    loaded: Option<(u64, Frame)>,
    /// Amplitude's and phase's averages, with the bits below their point.
    averages: [Option<u16>; 2],
    /// The card it plays.
    played: Option<LayerA>,
    slot: usize,
    /// The bytes of the question before it is answered, for the collision register.
    asked: usize,
    tags: Vec<Tag>,
    other: Option<Other>,
    later: VecDeque<(u64, Later)>,
    /// The other's field.
    outside: bool,
    readings: Vec<Reading>,
    odd: Vec<&'static str>,
    said: Vec<&'static str>,
}

impl Default for St25r3916 {
    fn default() -> St25r3916 {
        let mut chip = St25r3916 {
            now: 0,
            regs: [0; 64],
            regs_b: [0; 64],
            regs_test: [0; 64],
            irq: [0; 4],
            fifo: VecDeque::new(),
            fifo_flags: 0,
            pt: [0; PT_LEN],
            access: Access::Start,
            osc: None,
            was_on: false,
            temporary: None,
            busy: None,
            field: Field::Off,
            sending: None,
            air: VecDeque::new(),
            coming: None,
            deaf: false,
            mask_rx: None,
            no_response: None,
            general: None,
            ppon2: None,
            wake_up: None,
            measures: None,
            unmasked: 0,
            field_ends: false,
            told: false,
            received: false,
            no_crc: false,
            modulated: false,
            gain: [0; 2],
            transparent: None,
            entering: false,
            miso: vec![],
            question: None,
            heard: None,
            loaded: None,
            averages: [None; 2],
            played: None,
            slot: 0,
            asked: 0,
            tags: vec![],
            other: None,
            later: VecDeque::new(),
            outside: false,
            readings: vec![],
            odd: vec![],
            said: vec![],
        };
        chip.regs_test[TEST_PINS] = 0x40;
        chip.set_default();
        chip
    }
}

impl St25r3916 {
    // ---- What is held to the antenna ----

    /// The tags held to the antenna, all of them at once.
    pub fn set_tags(&mut self, tags: Vec<Tag>) {
        self.tags = tags;
        self.air.clear();
    }

    /// A tag held to the antenna, or none.
    pub fn set_tag(&mut self, tag: Option<Tag>) {
        self.set_tags(tag.into_iter().collect());
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// A phone held to the Kode Dot, that reads the card it plays; or taken away.
    pub fn set_phone(&mut self, there: bool) {
        self.set_other(there.then(|| Other::Phone(Phone::new(self.now))));
    }

    /// Another device of NFCIP-1's active mode, that says @text: it calls the
    /// Kode Dot, at @rate (0, 106 kbit/s; 1, 212; 2, 424), or waits for it to.
    pub fn set_peer(&mut self, text: &str, starts: bool, rate: u8) {
        self.set_other(Some(Other::Peer(Peer::new(self.now, text, starts, rate))));
    }

    fn set_other(&mut self, other: Option<Other>) {
        if self.other.is_none() && other.is_none() {
            return;
        }
        self.other = other;
        self.later.clear();
        self.outside(false);
    }

    /// What the phone, or the other device, has read since the last call.
    pub fn take_readings(&mut self) -> Vec<Reading> {
        std::mem::take(&mut self.readings)
    }

    /// What the app asked for that is not here, each said once.
    pub fn take_odd(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.odd)
    }

    fn odd(&mut self, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            self.odd.push(what);
        }
    }

    // ---- Time ----

    /// It is @now_ns: whatever was to happen by then has happened.
    pub fn advance(&mut self, now_ns: u64) {
        let now = periods(now_ns);
        while self.happens(now) {}
        self.now = self.now.max(now);
    }

    /// When the IRQ line will go high if nothing is asked of the chip until
    /// then, within @ahead_ns; None: it is high already, or it will not.
    pub fn next_irq(&self, ahead_ns: u64) -> Option<u64> {
        if self.irq_line() || self.next().is_none() {
            return None;
        }
        let until = self.now + periods(ahead_ns);
        let mut later = self.clone();
        // A frame of 512 bytes is the longest that can go by unaided.
        for _ in 0..2_000 {
            if !later.happens(until) {
                return None;
            }
            if later.irq_line() {
                return Some(nanoseconds(later.now));
            }
        }
        None
    }

    /// When the next thing happens.
    fn next(&self) -> Option<u64> {
        let field = match self.field {
            Field::Avoiding { until, .. } | Field::Guard(until) => Some(until),
            _ => None,
        };
        let coming = self.coming.as_ref().map(|c| {
            let byte = if c.taken < c.bytes.len() { c.at } else { c.ends };
            c.clash.map_or(byte, |(at, _)| at.min(byte))
        });
        [
            self.osc.filter(|_| !self.osc_ok()),
            self.busy.map(|b| b.0),
            field,
            self.sending.as_ref().map(|s| s.at),
            self.air.front().map(|a| a.0),
            self.later.front().map(|a| a.0),
            coming,
            self.mask_rx,
            self.no_response,
            self.general,
            self.ppon2,
            self.wake_up,
            self.measures,
            self.temporary,
            self.transparent.as_ref().and_then(Transparent::next),
            self.other.as_ref().and_then(Other::next),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The next thing, if it happens by @until.
    fn happens(&mut self, until: u64) -> bool {
        let Some(at) = self.next().filter(|at| *at <= until) else { return false };
        self.now = self.now.max(at);
        let due = |t: Option<u64>| t.is_some_and(|t| t <= at);
        if !self.osc_ok() && due(self.osc) {
            self.regs[AUX_DISPLAY] |= 0x10;
            if self.regs[OP_CONTROL] & OP_EN != 0 {
                self.raise(I_OSC);
            }
        } else if due(self.temporary) {
            // Nobody confirmed it: back to power-down.
            self.power_down();
        } else if self.transparent.as_ref().is_some_and(|t| t.next().is_some_and(|t| t <= at)) {
            self.transparent_due();
        } else if due(self.busy.map(|b| b.0)) {
            let (_, command) = self.busy.take().expect("due");
            self.finish(command);
        } else if self.sending.as_ref().is_some_and(|s| s.at <= at) {
            self.send_on();
        } else if self.coming.as_ref().is_some_and(|c| c.clash.is_some_and(|(t, _)| t <= at)) {
            let c = self.coming.as_mut().expect("due");
            let (_, reg) = c.clash.take().expect("due");
            self.regs[COLLISION] = reg;
            self.raise(I_COL);
        } else if self.coming.as_ref().is_some_and(|c| (if c.taken < c.bytes.len() { c.at } else { c.ends }) <= at) {
            self.take_in();
        } else if due(self.mask_rx) {
            (self.mask_rx, self.unmasked) = (None, at);
        } else if due(self.later.front().map(|a| a.0)) {
            match self.later.pop_front().expect("due").1 {
                Later::Raise(irq) => self.raise(irq),
                Later::Other(Act::Field(on)) => self.outside(on),
                Later::Other(Act::Read(r)) => self.readings.push(r),
                Later::Other(Act::Send(f)) => self.asked_by_other(f),
                Later::Mosi(level) => self.mosi_is(level),
            }
        } else if due(self.air.front().map(|a| a.0)) {
            match self.air.pop_front().expect("due").1 {
                OnAir::Frame(frame, clash) => self.arrives(frame, clash),
                OnAir::Stream(bits, each) => self.streams(&bits, each),
            }
        } else if due(self.no_response) {
            self.no_response = None;
            self.deaf |= self.coming.is_none();
            self.no_crc = false;
            self.raise(I_NRE);
        } else if due(self.general) {
            self.general = None;
            self.raise(I_GPE);
            if std::mem::take(&mut self.field_ends) {
                self.turn_ends();
            }
        } else if due(self.ppon2) {
            self.ppon2 = None;
            self.raise(I_PPON2);
        } else if due(self.measures) {
            self.measures = None;
            self.compares();
        } else if due(self.wake_up) {
            self.wakes();
        } else if let Field::Avoiding { until, guard } = self.field {
            if until <= at {
                self.field = Field::Guard(at + guard);
                self.regs[OP_CONTROL] |= OP_TX_EN;
                self.raise(I_APON);
                self.shows_field(true);
            } else {
                self.other_goes_on(at);
            }
        } else if matches!(self.field, Field::Guard(t) if t <= at) {
            self.field = Field::On;
            self.raise(I_CAT);
        } else {
            self.other_goes_on(at);
        }
        true
    }

    fn other_goes_on(&mut self, at: u64) {
        let Some(other) = &mut self.other else { return };
        let acts = other.due(at);
        self.acts(acts);
    }

    /// The other device sees its field come or go.
    fn shows_field(&mut self, on: bool) {
        if let Some(Other::Peer(p)) = &mut self.other {
            let acts = p.field(self.now, on);
            self.acts(acts);
        }
    }

    /// Of NFCIP-1's active mode: what it had to say has gone, and its field
    /// goes after it, for the other's to come.
    fn turn_ends(&mut self) {
        self.field_off();
        if self.told {
            self.start_ppon2();
        }
        if self.regs[TIMER_CONTROL] & NRT_NFC == 0 {
            self.start_no_response();
        }
    }

    /// Whether the IRQ line is high: an interrupt pending that is not masked.
    pub fn irq_line(&self) -> bool {
        (0..4).any(|i| self.irq[i] & !self.regs[IRQ_MASK + i] != 0)
    }

    fn raise(&mut self, (reg, bit): Irq) {
        self.irq[reg] |= bit;
    }

    fn osc_ok(&self) -> bool {
        self.regs[AUX_DISPLAY] & 0x10 != 0
    }

    // ---- SPI ----

    /// The chip select moved: low begins an access, high ends it, and the
    /// transparent mode is between the one that asks for it and the next.
    pub fn select(&mut self, selected: bool) {
        self.access = Access::Start;
        self.transparent = (std::mem::take(&mut self.entering) && !selected).then(Transparent::default);
    }

    /// One SPI transfer inside an access: what the chip puts on MISO.
    pub fn transfer(&mut self, tx: &[u8]) -> Vec<u8> {
        tx.iter().map(|b| self.byte(*b)).collect()
    }

    fn byte(&mut self, b: u8) -> u8 {
        match self.access {
            Access::Start => {
                self.access = match b {
                    0x00..=0x3F => Access::Write { addr: usize::from(b & 0x3F), bank: Bank::A },
                    0x40..=0x7F => Access::Read { addr: usize::from(b & 0x3F), bank: Bank::A },
                    0x80 => Access::FifoLoad,
                    0x9F => Access::FifoRead,
                    0xA0 => Access::PtLoad(PT_A),
                    0xA8 => Access::PtLoad(PT_F),
                    0xAC => Access::PtLoad(PT_TSN),
                    0xBF => Access::PtRead(None),
                    0xFB => Access::SpaceB,
                    0xFC => Access::Test,
                    0xC0..=0xFA => {
                        self.command(b);
                        Access::Start
                    }
                    _ => Access::Start,
                };
                0
            }
            Access::SpaceB | Access::Test => {
                let addr = usize::from(b & 0x3F);
                let bank = if self.access == Access::Test { Bank::Test } else { Bank::B };
                self.access = if b & 0x40 != 0 { Access::Read { addr, bank } } else { Access::Write { addr, bank } };
                0
            }
            Access::Write { addr, bank } => {
                self.write(addr, bank, b);
                self.access = Access::Write { addr: (addr + 1) & 0x3F, bank };
                0
            }
            Access::Read { addr, bank } => {
                self.access = Access::Read { addr: (addr + 1) & 0x3F, bank };
                self.read(addr, bank)
            }
            // The FIFO and the memory go by the oscillator.
            Access::FifoLoad | Access::FifoRead | Access::PtLoad(_) | Access::PtRead(_) if !self.osc_ok() => 0,
            Access::FifoLoad => {
                if self.fifo.len() < FIFO_MAX {
                    self.fifo.push_back(b);
                } else {
                    self.fifo_flags |= 0x10;
                }
                0
            }
            Access::FifoRead => self.fifo.pop_front().unwrap_or_else(|| {
                self.fifo_flags |= 0x20;
                0
            }),
            Access::PtLoad(at) => {
                if let Some(p) = self.pt.get_mut(at) {
                    *p = b;
                }
                if at == PT_TSN {
                    self.slot = 0;
                }
                self.access = Access::PtLoad(at + 1);
                self.play();
                0
            }
            Access::PtRead(at) => {
                self.access = Access::PtRead(Some(at.map_or(0, |a| a + 1)));
                at.and_then(|a| self.pt.get(a)).copied().unwrap_or(0)
            }
        }
    }

    fn set_default(&mut self) {
        // The operation control goes back only when the power does.
        let (op, aux) = (self.regs[OP_CONTROL], self.regs[AUX_DISPLAY]);
        self.regs = [0; 64];
        self.regs_b = [0; 64];
        DEFAULTS.iter().for_each(|(r, v)| self.regs[*r] = *v);
        DEFAULTS_B.iter().for_each(|(r, v)| self.regs_b[*r] = *v);
        (self.regs[OP_CONTROL], self.regs[AUX_DISPLAY]) = (op, aux);
        self.stop();
        (self.busy, self.no_response, self.wake_up) = (None, None, None);
        (self.modulated, self.gain) = (false, [0; 2]);
        self.averages = [None; 2];
        self.played = None;
    }

    /// `en` is off: the oscillator stops, and all that goes by it.
    fn power_down(&mut self) {
        (self.osc, self.temporary) = (None, None);
        self.regs[AUX_DISPLAY] = 0;
        self.busy = None;
        let irq = self.irq;
        self.stop();
        // What it was to tell, it still tells.
        self.irq = irq;
        self.no_response = None;
        self.field_off();
    }

    /// "Stop all activities": what is under way, the FIFO, the timers and the
    /// interrupts. A field that is on stays so.
    fn stop(&mut self) {
        (self.sending, self.coming, self.mask_rx) = (None, None, None);
        (self.general, self.ppon2, self.measures) = (None, None, None);
        (self.field_ends, self.received, self.question) = (false, false, None);
        if let Field::Avoiding { .. } = self.field {
            self.field = Field::Off;
        }
        self.irq = [0; 4];
        if self.regs[TIMER_CONTROL] & NRT_EMV == 0 {
            self.no_response = None;
        }
        self.air.clear();
        self.clear_fifo();
        self.deaf = false;
    }

    fn clear_fifo(&mut self) {
        self.fifo.clear();
        self.fifo_flags = 0;
        self.regs[COLLISION] = 0;
    }

    fn field_off(&mut self) {
        let was = std::mem::replace(&mut self.field, Field::Off);
        if was != Field::Off {
            self.air.clear();
            self.tags.iter_mut().for_each(Tag::unpowered);
        }
        self.regs[OP_CONTROL] &= !OP_TX_EN;
        (self.modulated, self.field_ends) = (false, false);
        if matches!(was, Field::On | Field::Guard(_)) {
            self.shows_field(false);
        }
    }

    /// Whether there is a field of its own: it is on, and its driver drives.
    fn radiates(&self) -> bool {
        matches!(self.field, Field::On | Field::Guard(_)) && self.drives()
    }

    /// One of the two modes of NFCIP-1's active communication.
    fn active(&self) -> bool {
        matches!(self.regs[MODE] >> 3, 0x00 | 0x17)
    }

    fn is_target(&self) -> bool {
        self.regs[MODE] & MODE_TARG != 0
    }

    fn write(&mut self, addr: usize, bank: Bank, v: u8) {
        match bank {
            Bank::A => {}
            // The last ones are results.
            Bank::B if matches!(addr, B_REGULATOR | B_TIMING_DISPLAY | B_RC..) => return,
            Bank::B => {
                self.regs_b[addr] = v;
                return;
            }
            Bank::Test => {
                self.regs_test[addr] = v;
                return;
            }
        }
        let was = self.regs[addr];
        match addr {
            IRQ..=COLLISION | TARGET_STATE | NFCIP_RATE | AD_RESULT | RSSI | GAIN | AUX_DISPLAY | IC_IDENTITY => return,
            // Without its clock it does not take a mode.
            MODE if !self.osc_ok() => return,
            _ if addr == AMPLITUDE + 2 || addr == AMPLITUDE + 3 || addr == PHASE + 2 || addr == PHASE + 3 => return,
            _ => self.regs[addr] = v,
        }
        match addr {
            OP_CONTROL => self.operates(was, v),
            MODE | PASSIVE_TARGET | AUX => self.play(),
            WAKE_UP if self.regs[OP_CONTROL] & (OP_WU | OP_EN) == OP_WU => self.sets_out(),
            _ => {}
        }
        // With its driver off, what it powered has no power.
        if matches!(addr, MODE | TX_DRIVER | PT_MOD) && !self.drives() {
            self.tags.iter_mut().for_each(Tag::unpowered);
        }
    }

    fn operates(&mut self, was: u8, v: u8) {
        if v & OP_EN != 0 && was & OP_EN == 0 {
            self.was_on = true;
            // Another's field may have woken it already.
            if self.temporary.take().is_none() {
                self.osc = Some(self.now + OSC_START);
            } else if self.osc_ok() {
                self.raise(I_OSC);
            }
        } else if v & OP_EN == 0 && was & OP_EN != 0 {
            self.power_down();
        }
        if v & OP_TX_EN != 0 && was & OP_TX_EN == 0 && self.field == Field::Off {
            self.field = Field::On;
            self.shows_field(true);
        } else if v & OP_TX_EN == 0 && was & OP_TX_EN != 0 {
            self.field_off();
        }
        if v & OP_RX_EN == 0 {
            self.coming = None;
        }
        if v & OP_EN_FD != 0 && was & OP_EN_FD == 0 && self.outside {
            self.raise(I_EON);
            self.wakes_for_field();
        }
        if (v ^ was) & OP_WU != 0 {
            (self.averages, self.wake_up, self.measures) = ([None; 2], None, None);
            if self.waking() {
                self.sets_out();
            }
        }
        // The other's field shows as long as it is looked for.
        self.play();
    }

    fn read(&mut self, addr: usize, bank: Bank) -> u8 {
        match bank {
            Bank::A => {}
            Bank::B => return self.regs_b[addr],
            Bank::Test => return self.regs_test[addr],
        }
        match addr {
            IRQ..=0x1D => {
                let was = std::mem::take(&mut self.irq[addr - IRQ]);
                self.told |= addr == IRQ && was & I_TXE.1 != 0;
                was
            }
            FIFO_STATUS1 => self.fifo.len() as u8,
            FIFO_STATUS2 => ((self.fifo.len() >> 8) as u8 * 0x40) | self.fifo_flags,
            TARGET_STATE => self.played.as_ref().map_or(0, LayerA::code),
            NFCIP_RATE => {
                let on = [self.mask_rx, self.no_response, self.general, self.ppon2];
                self.regs[NFCIP_RATE] & 0xF0 | (0..4).fold(0, |v, i| v | u8::from(on[i].is_some()) << i)
            }
            AUX_DISPLAY => {
                let detects = self.regs[OP_CONTROL] & OP_EN_FD;
                // By itself, it looks for a peer but while it avoids one.
                let avoids = detects == 1 || detects == 3 && matches!(self.field, Field::Avoiding { .. });
                let tx = matches!(self.field, Field::On | Field::Guard(_));
                self.regs[AUX_DISPLAY] & 0x10
                    | (self.channels().1 as u8) << 7
                    | u8::from(self.outside && detects != 0) << 6
                    | u8::from(tx) << 5
                    | u8::from(self.hears()) << 3
                    | u8::from(self.coming.is_some()) << 2
                    | u8::from(detects != 0 && !avoids) << 1
                    | u8::from(avoids)
            }
            IC_IDENTITY => IDENTITY,
            _ => self.regs[addr],
        }
    }

    // ---- Direct commands ----

    fn command(&mut self, c: u8) {
        if c == 0xC0 || c == 0xC1 {
            self.set_default();
            return;
        }
        if !self.osc_ok() && !matches!(c, 0xD0 | 0xD1 | 0xD3 | 0xD9 | 0xE1) {
            return;
        }
        match c {
            0xC2 | 0xC3 => self.stop(),
            0xC4 | 0xC5 => {
                self.no_crc &= c == 0xC5;
                let bits = usize::from(u16::from_be_bytes([self.regs[NUM_TX], self.regs[NUM_TX + 1]]));
                self.send(bits, c == 0xC4);
            }
            // REQA and WUPA: seven bits of the chip's own, in no FIFO.
            0xC6 | 0xC7 => {
                if !matches!(self.speaks(), Speaks::Frames(Tech::A | Tech::Topaz)) {
                    return;
                }
                self.begin();
                self.no_crc = true;
                let f = Frame::short(7, if c == 0xC6 { 0x26 } else { 0x52 });
                let at = self.now + f.time();
                self.sending = Some(Sending { bits: 7, gone: f.bytes, crc: false, at, byte: 0, tail: 0, ending: true });
            }
            0xC8 | 0xC9 => self.avoids(c == 0xC8),
            0xCD => {
                self.played = None;
                self.play();
            }
            0xCE => {
                self.play();
                if let Some(p) = &mut self.played {
                    p.leave(true);
                }
            }
            0xD0 => {
                (self.deaf, self.no_crc) = (true, false);
                self.coming = None;
            }
            0xD1 => {
                (self.deaf, self.mask_rx, self.question) = (false, None, None);
                self.unmasked = self.now;
            }
            0xD2 => self.modulated = !self.modulated && self.regs[OP_CONTROL] & OP_TX_EN != 0,
            0xD5 => {
                let v = self.regs[RX_CONF4];
                (self.gain, self.regs[GAIN]) = ([v >> 4, v & 0xF], v);
            }
            0xD8 => {
                let v = self.regs_b[B_TIMING];
                // Left to find its own, it is the nominal one.
                self.regs_b[B_TIMING_DISPLAY] = v & 0xF0 | if v & 8 != 0 { v & 7 } else { 2 };
            }
            0xDA => self.regs[RSSI] = 0,
            0xDB => {
                self.sending = None;
                self.clear_fifo();
            }
            0xDC => self.entering = true,
            0xE0 => self.start_general(),
            // In the wake-up mode it already runs by itself.
            0xE1 if self.waking() => {}
            0xE1 => self.sets_out(),
            0xE2 => self.start_mask(),
            0xE3 => self.start_no_response(),
            0xE4 => self.start_ppon2(),
            0xE8 => self.no_response = None,
            // The levels are set by hand: there is nothing to adjust.
            0xD6 if self.regs[REGULATOR] & 0x80 != 0 => {}
            0xD3 | 0xD6 | 0xD9 | 0xDF | 0xEA => {
                let takes = if c == 0xD6 { ADJUST } else { MEASURE };
                self.busy = Some((self.now + takes, c));
            }
            _ => self.odd("a direct command that its data sheet does not have: it does nothing"),
        }
    }

    /// A measure or an adjustment is over.
    fn finish(&mut self, command: u8) {
        match command {
            0xD3 => self.regs[AD_RESULT] = self.measure(0),
            0xD9 => self.regs[AD_RESULT] = self.measure(1),
            0xDF => self.regs[AD_RESULT] = self.supply(),
            0xD6 => self.adjust(),
            // In the middle of its eight steps.
            0xEA => self.regs_b[B_RC] = 3,
            _ => {}
        }
        self.raise(I_DCT);
    }

    /// "NFC field on": unless there is another's, its own comes after a while
    /// listening.
    fn avoids(&mut self, initial: bool) {
        if self.outside {
            self.raise(I_CAC);
            return;
        }
        let n = u64::from(self.regs[AUX] & 3) * T_RFW;
        let wait = if initial { T_IDT } else { T_ADT };
        let guard = T_GUARD + 2048 * u64::from(self.regs_b[B_GUARD]);
        self.field = Field::Avoiding { until: self.now + wait + n, guard };
    }

    // ---- The wake-up mode ----

    fn waking(&self) -> bool {
        self.regs[OP_CONTROL] & (OP_WU | OP_EN) == OP_WU
    }

    /// Its timer starts.
    fn sets_out(&mut self) {
        (self.wake_up, self.measures) = (Some(self.now + self.wake_up_period()), None);
    }

    fn wake_up_period(&self) -> u64 {
        let v = self.regs[WAKE_UP];
        let step = if v & 0x80 != 0 { 10 } else { 100 };
        step * u64::from((v >> 4 & 7) + 1) * 13_560
    }

    /// Its timer is over: once by command, over and over in the mode.
    fn wakes(&mut self) {
        self.wake_up = None;
        if self.regs[WAKE_UP] & 0x08 != 0 {
            self.raise(I_WT);
        }
        if self.waking() {
            self.sets_out();
            match self.measure_delay() {
                0 => self.compares(),
                tenths => self.measures = Some(self.now + tenths * 1_356),
            }
        }
    }

    /// What it measures against what it was, or should be.
    fn compares(&mut self) {
        let v = self.regs[WAKE_UP];
        for (which, bit, irq) in [(0, 0x04, I_WAM), (1, 0x02, I_WPH)] {
            if v & bit == 0 {
                continue;
            }
            let base = [AMPLITUDE, PHASE][which];
            let conf = self.regs[base];
            let m = self.measure(which);
            self.regs[base + 3] = m;
            let by_itself = conf & 0x01 != 0;
            let fixed = u16::from(self.regs[base + 1]) << 2;
            let reference = if by_itself {
                match self.averages[which] {
                    Some(a) => a,
                    None => {
                        // The first measure is only what the next compare with.
                        self.averages[which] = Some(u16::from(m) << 2);
                        self.regs[base + 2] = m;
                        continue;
                    }
                }
            } else {
                fixed
            };
            let near = u16::from(m) << 2;
            let differs = near.abs_diff(reference) > u16::from(conf >> 4) << 2;
            if differs {
                self.raise(irq);
            }
            if by_itself && (!differs || conf & 0x08 != 0) {
                let weight = 4 << (conf >> 1 & 3);
                let new = i32::from(reference) - (i32::from(reference) - i32::from(near)) / weight;
                self.averages[which] = Some(new as u16);
                self.regs[base + 2] = (new >> 2) as u8;
            }
        }
    }

    // ---- Timers ----

    fn start_ppon2(&mut self) {
        self.ppon2 = Some(self.now + 64 * u64::from(self.regs[PPON2])).filter(|t| *t > self.now);
    }

    fn start_mask(&mut self) {
        let step = if self.regs[TIMER_CONTROL] & 0x08 != 0 { 512 } else { 64 };
        // It never masks less than four steps.
        let n = u64::from(self.regs[MASK_RX_TIMER]).max(4);
        self.mask_rx = Some(self.now + n * step);
    }

    fn start_no_response(&mut self) {
        let step = if self.regs[TIMER_CONTROL] & 0x01 != 0 { 4096 } else { 64 };
        let n = u64::from(u16::from_be_bytes([self.regs[NO_RESPONSE_TIMER], self.regs[NO_RESPONSE_TIMER + 1]]));
        self.no_response = (n > 0).then(|| self.now + n * step);
    }

    fn start_general(&mut self) {
        let n = u64::from(u16::from_be_bytes([self.regs[GPT], self.regs[GPT + 1]]));
        self.general = (n > 0).then(|| self.now + n * 8);
    }

    /// The general purpose timer starts by itself at one of these.
    fn general_at(&mut self, what: u8) {
        if self.regs[TIMER_CONTROL] >> 5 == what {
            self.start_general();
        }
    }

    // ---- Sending ----

    /// What it speaks now. A mode or a rate that it does not have is nothing.
    fn speaks(&self) -> Speaks {
        let v = self.regs[MODE];
        let om = v >> 3 & 0xF;
        let rates = self.regs[BIT_RATE];
        let by_rate = |rate: u8| if rate > 0 { Tech::F } else { Tech::A };
        Speaks::Frames(if v & MODE_TARG != 0 {
            match om {
                1 => Tech::A,
                4 => Tech::F,
                7 => by_rate(rates >> 4 & 3),
                8.. => by_rate(self.regs[NFCIP_RATE] >> 4 & 3),
                _ => return Speaks::Nothing,
            }
        } else {
            match om {
                _ if rates & 0xCC != 0 => return Speaks::Nothing,
                0 => by_rate(rates >> 4 & 3),
                1 => Tech::A,
                2 => Tech::B,
                3 => Tech::F,
                4 => Tech::Topaz,
                0xE => return Speaks::Pulses,
                0xF => return Speaks::Phases,
                _ => return Speaks::Nothing,
            }
        })
    }

    /// What it understands: in the active mode, each way has its rate.
    fn understands(&self) -> Speaks {
        match self.speaks() {
            Speaks::Frames(_) if self.active() => {
                Speaks::Frames(if self.regs[BIT_RATE] & 3 > 0 { Tech::F } else { Tech::A })
            }
            as_it_speaks => as_it_speaks,
        }
    }

    fn begin(&mut self) {
        (self.coming, self.no_response, self.mask_rx) = (None, None, None);
        self.air.clear();
        self.deaf = false;
    }

    fn send(&mut self, bits: usize, crc: bool) {
        if self.speaks() == Speaks::Nothing {
            return;
        }
        self.begin();
        (self.told, self.received) = (false, false);
        let rate = if self.is_target() && self.regs[MODE] & 0x40 != 0 {
            self.regs[NFCIP_RATE] >> 4 & 3
        } else {
            self.regs[BIT_RATE] >> 4 & 3
        };
        // What the bytes of the FIFO last, and what goes around them.
        let (byte, head, tail) = match self.speaks() {
            Speaks::Frames(t) => {
                let f = Frame::new(t, vec![0]).at(rate);
                let etu = 128 >> rate;
                let raw = t == Tech::A && self.regs[ISO14443A] & NO_TX_PAR != 0;
                let crc_time = if crc { 2 * f.byte() } else { 0 };
                let before = match t {
                    Tech::F if crc => 1,
                    Tech::A if self.adds_f0(crc) => 2,
                    _ => 0,
                };
                // What its settings add to what ISO 14443-B and FeliCa ask for.
                let (b, bit) = (self.regs[B_SETTINGS], |v: u8, n: u8| u64::from(v >> n & 1));
                let (head, more, tail) = match t {
                    Tech::B => ((bit(b, 4) + bit(b, 3)) * etu, u64::from(b >> 5) * etu, bit(b, 2) * etu),
                    Tech::F => (u64::from(self.regs[F_SETTINGS] & 3) * 16 * etu, 0, 0),
                    _ => (0, 0, 0),
                };
                let own = f.time() - f.head() - f.byte();
                let byte = if raw { f.byte() / 9 * 8 } else { f.byte() + more };
                (byte, f.head() + before * f.byte() + head, own + crc_time + tail)
            }
            // A stream has as many carrier periods a bit as it is told.
            _ => (8 * (128 >> (self.regs[STREAM] & 3)), 0, 0),
        };
        let at = self.answer_at() + head;
        self.sending = Some(Sending { bits, gone: vec![], crc, at, byte, tail, ending: false });
        if bits == 0 {
            let s = self.sending.as_mut().expect("just put");
            (s.ending, s.at) = (true, s.at + s.tail);
        }
    }

    /// NFCIP-1's start byte and length, before a frame at 106 kbit/s.
    fn adds_f0(&self, crc: bool) -> bool {
        crc && self.regs[ISO14443A] & NFC_F0 != 0
    }

    /// When a frame can start: at once, but for the answer of a card of ISO
    /// 14443-A, which goes by its reader's bits.
    fn answer_at(&self) -> u64 {
        match self.question {
            Some((ended, Tech::A, delay)) if self.is_target() && !self.active() => {
                let first = ended + delay;
                first + self.now.saturating_sub(first).div_ceil(128) * 128
            }
            _ => self.now,
        }
    }

    /// The next byte leaves the FIFO, or the frame has ended.
    fn send_on(&mut self) {
        let Some(mut s) = self.sending.take() else { return };
        if s.ending {
            self.sent(s);
            return;
        }
        match self.fifo.pop_front() {
            Some(b) => {
                s.gone.push(b);
                if self.fifo.len() == FIFO_LOW - 1 {
                    self.raise(I_WL);
                }
            }
            None => {
                // Nobody filled it in time: the frame is cut there.
                self.fifo_flags |= 0x20;
                s.bits = s.gone.len() * 8;
            }
        }
        let left = s.bits.saturating_sub(s.gone.len() * 8);
        if left == 0 {
            // Its last byte may not be a whole one.
            let short = match s.bits % 8 {
                0 => 8,
                n => n as u64,
            };
            (s.ending, s.at) = (true, s.at + s.byte * short / 8 + s.tail);
        } else {
            s.at += s.byte;
        }
        self.sending = Some(s);
    }

    /// The frame is out: who hears it?
    fn sent(&mut self, s: Sending) {
        self.raise(I_TXE);
        let targ = self.is_target();
        if self.active() {
            // Its field ends when the general purpose timer does.
            self.field_ends = self.regs[TIMER_CONTROL] >> 5 == 3;
        } else if !targ {
            self.start_mask();
            self.start_no_response();
        }
        self.general_at(3);
        self.asked = s.bits;
        let last = (s.bits % 8) as u8;
        let mut gone = s.gone;
        if last > 0 {
            if let Some(b) = gone.last_mut() {
                *b &= (1 << last) - 1;
            }
        }
        let frame = match self.speaks() {
            Speaks::Nothing => return,
            Speaks::Frames(t) => {
                let rate =
                    if t == Tech::F && targ && !self.active() { self.regs[NFCIP_RATE] } else { self.regs[BIT_RATE] };
                let rate = rate >> 4 & 3;
                if t == Tech::A && self.regs[ISO14443A] & NO_TX_PAR != 0 {
                    // The FIFO has every bit of it, parity and all.
                    let bits: Vec<bool> =
                        (0..s.bits.min(gone.len() * 8)).map(|i| gone[i / 8] >> (i % 8) & 1 == 1).collect();
                    from_air(&bits).at(rate)
                } else {
                    let f0 = t == Tech::A && self.adds_f0(s.crc);
                    if f0 || t == Tech::F && s.crc {
                        // The chip puts the length of the frame before it, as it does the CRC after.
                        gone.insert(0, gone.len() as u8 + 1);
                    }
                    if f0 {
                        gone.insert(0, 0xF0);
                    }
                    let mut f = Frame::new(t, if s.crc { t.with_crc(&gone) } else { gone }).at(rate);
                    f.last = if s.crc { 0 } else { last };
                    f
                }
            }
            _ => match self.streamed(&gone, s.bits) {
                Some(f) => f,
                None => return,
            },
        };
        if targ && !self.active() {
            // It answers in another's field, by loading it.
            self.loads_with(self.now, frame);
        } else if self.radiates() && wave::takes(frame.tech, frame.rate, self.depth()) {
            self.asks(self.now, &frame);
        }
    }

    /// A frame of its own ended at @end, with its field on: what answers it.
    fn asks(&mut self, end: u64, frame: &Frame) {
        if let Some(Other::Peer(p)) = self.other.as_mut() {
            let acts = p.hear(end, frame);
            self.acts(acts);
        }
        let answers: Vec<Answer> = self.tags.iter_mut().filter_map(|t| t.hear(frame)).collect();
        if self.transparent.is_some() {
            self.loads_miso(end, &answers);
            return;
        }
        match self.speaks() {
            Speaks::Frames(_) => {
                for (Answer { after, frame }, clash) in heard_together(answers) {
                    self.air.push_back((end + after, OnAir::Frame(frame, clash)));
                }
            }
            _ => self.air.extend(self.to_stream(end, &answers)),
        }
    }

    /// As a card, it loads the other's field with @frame, which ends at @end.
    fn loads_with(&mut self, end: u64, frame: Frame) {
        self.question = None;
        self.loaded = Some((end - frame.time().min(end), frame.clone()));
        if self.outside && self.loads() {
            if let Some(p) = &mut self.other {
                let acts = p.hear(end, &frame);
                self.acts(acts);
            }
        }
    }

    // ---- Receiving ----

    fn hears(&self) -> bool {
        let on = self.regs[OP_CONTROL] & OP_RX_EN != 0 || self.temporary.is_some();
        // With `lf_en`, what the receiver has at its input is another band.
        self.osc_ok() && on && !self.deaf && self.mask_rx.is_none() && self.regs[RX_CONF3] & 0x02 == 0
    }

    /// A frame reaches the antenna now.
    fn arrives(&mut self, f: Frame, clash: Option<usize>) {
        if self.sending.is_some() || !self.hears() {
            return;
        }
        let targ = self.is_target();
        let raw = self.regs[ISO14443A] & NO_RX_PAR != 0 && f.tech == Tech::A && !targ;
        let checks = self.regs[AUX] & NO_CRC_RX == 0 && !self.no_crc;
        let mut errors = [0; 4];
        let mut fail = |(reg, bit): Irq| errors[reg] |= bit;
        let mut last = f.last;
        let mut bytes = f.bytes.clone();
        // While it finds out the rate, what comes says what it is.
        let detects = targ && self.regs[MODE] & 0x40 != 0;
        let mine = if detects { Speaks::Frames(f.tech) } else { self.understands() };
        let same = mine == Speaks::Frames(f.tech) || mine == Speaks::Frames(Tech::Topaz) && f.tech == Tech::A;
        let passive = targ && !self.active();
        let rate = if passive { f.rate } else { self.regs[BIT_RATE] & 3 };
        if !same || rate != f.rate {
            return;
        }
        {
            let crc = if mine == Speaks::Frames(Tech::Topaz) { Tech::Topaz } else { f.tech };
            if raw {
                let bits = to_air(&f);
                last = (bits.len() % 8) as u8;
                bytes =
                    bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i)).collect();
            } else if f.first > 0 && self.regs[ISO14443A] & ANTCL == 0 {
                // Without anticollision they land from the first bit on.
                let bits: Vec<bool> =
                    (usize::from(f.first)..bytes.len() * 8).map(|i| bytes[i / 8] >> (i % 8) & 1 == 1).collect();
                last = (bits.len() % 8) as u8;
                bytes =
                    bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i)).collect();
            }
            if clash.is_none() && !raw && !f.parity_holds() {
                fail(I_PAR);
            }
            if clash.is_none() && checks && !raw && (last > 0 || crc.checked(&bytes).is_none()) {
                fail(I_CRC);
            }
            // Its start byte is not for the app.
            if f.tech == Tech::A && self.regs[ISO14443A] & NFC_F0 != 0 && bytes.first() == Some(&0xF0) {
                bytes.remove(0);
            }
            if f.tech == Tech::B && f.rate == 0 && !targ {
                // Its subcarrier comes before it, and is seen after some pulses.
                let seen = (self.now + self.pulses_to_see(0) * 16).saturating_sub(10 * 128);
                if seen < self.unmasked + 32 * u64::from(self.regs_b[B_SUBCARRIER_START] & 0x1F) {
                    fail(I_ERR2);
                }
            }
        }
        let clash = clash.map(|i| {
            // From the start of the frame, with what was sent of it.
            let at = self.asked / 8 * 8 + i;
            for (k, b) in bytes.iter_mut().enumerate() {
                let good = i.saturating_sub(k * 8).min(8);
                *b &= ((1u16 << good) - 1) as u8;
            }
            let reg = ((at / 8).min(15) as u8) << 4 | ((at % 8) as u8) << 1;
            (self.now + f.head() + (i as u64 + i as u64 / 8) * f.byte() / 9, reg)
        });
        let n = bytes.len().max(1) as u64;
        let byte = (f.time() - f.head()) / n;
        self.coming = Some(Coming {
            bytes,
            taken: 0,
            at: self.now + f.head() + byte,
            byte,
            ends: self.now + f.time(),
            last,
            errors,
            clash,
        });
        self.starts_coming(Some(f));
    }

    /// The start of what it receives.
    fn starts_coming(&mut self, f: Option<Frame>) {
        self.heard = f.map(|f| (self.now, f));
        self.listens();
        // Its FIFO begins anew.
        self.fifo.clear();
        self.fifo_flags = 0;
        // With nrt_emv it goes on by itself; else an answer stops it.
        if self.regs[TIMER_CONTROL] & NRT_EMV == 0 {
            self.no_response = None;
        }
        self.raise(I_RXS);
        self.general_at(2);
    }

    /// One more byte of what comes, or its end.
    fn take_in(&mut self) {
        let Some(c) = &mut self.coming else { return };
        if c.taken < c.bytes.len() {
            let b = c.bytes[c.taken];
            c.taken += 1;
            c.at += c.byte;
            if c.taken == c.bytes.len() {
                c.at = c.ends;
            }
            if self.fifo.len() < FIFO_MAX {
                self.fifo.push_back(b);
                if self.fifo.len() == FIFO_HIGH + 1 {
                    self.raise(I_WL);
                }
            } else {
                self.fifo_flags |= 0x10;
            }
            return;
        }
        let c = self.coming.take().expect("just looked at");
        // EMVCo's: what is broken and short is taken as noise of a card.
        let emd = self.regs_b[B_EMD];
        if emd & 0x80 != 0
            && self.regs[TIMER_CONTROL] & NRT_EMV != 0
            && c.errors != [0; 4]
            && c.bytes.len() < usize::from(emd & 0xF)
        {
            self.clear_fifo();
            self.raise(I_RX_REST);
            return;
        }
        self.received = true;
        self.fifo_flags = self.fifo_flags & 0x30 | c.last << 1;
        (0..4).for_each(|i| self.irq[i] |= c.errors[i]);
        self.raise(I_RXE);
        self.general_at(1);
    }

    // ---- The card it plays ----

    /// The other's field comes or goes.
    fn outside(&mut self, on: bool) {
        if on == self.outside {
            return;
        }
        self.outside = on;
        self.coming = None;
        self.air.clear();
        if self.regs[OP_CONTROL] & OP_EN_FD != 0 {
            self.raise(if on { I_EON } else { I_EOF });
        }
        if on {
            self.wakes_for_field();
            // Nothing is heard during the guard time.
            if self.is_target() || self.active() {
                self.start_mask();
            }
            if self.active() {
                self.ppon2 = None;
                if self.regs[TIMER_CONTROL] & NRT_NFC != 0 {
                    self.start_no_response();
                }
            }
            if let Field::Avoiding { .. } = self.field {
                self.field = Field::Off;
                self.raise(I_CAC);
            }
        } else if self.active() || self.is_target() && self.regs[MODE] & 0x40 != 0 {
            // Its turn comes by itself, after any reception or always.
            let after = std::mem::take(&mut self.received);
            match self.regs[MODE] & 3 {
                1 if after => self.avoids(false),
                2 => self.avoids(false),
                _ => {}
            }
        }
        self.played = None;
        self.play();
    }

    /// In power-down, another's field starts its oscillator and its receiver
    /// for a while: the app has to confirm it.
    fn wakes_for_field(&mut self) {
        let off = self.regs[OP_CONTROL] & (OP_EN | OP_RX_EN | OP_TX_EN | OP_WU) == 0;
        if off && self.is_target() && self.regs[OP_CONTROL] & OP_EN_FD != 0 && self.osc.is_none() {
            (self.osc, self.temporary) = (Some(self.now + OSC_START), Some(self.now + T_TEMPORARY));
        }
    }

    /// The identity it answers with by itself, when it is set to and there is a field.
    fn play(&mut self) {
        let mode = self.regs[MODE];
        let om = mode >> 3 & 0xF;
        let a = mode & MODE_TARG != 0 && (om == 1 || om & 9 == 9);
        if !a || !self.outside || self.regs[PASSIVE_TARGET] & NO_AUTO_A != 0 {
            // A card that was chosen stays so while the app answers for it.
            if mode & MODE_TARG == 0 || !self.outside {
                self.played = None;
            }
            return;
        }
        if self.played.is_none() {
            let double = self.regs[AUX] >> 4 & 3 == 1;
            let uid = self.pt[PT_A..PT_A + if double { 7 } else { 4 }].to_vec();
            let p = &self.pt[PT_A..];
            let (on, sak) = if double { (p[12], p[13]) } else { (0x04, p[12]) };
            self.played = Some(LayerA::played(uid, [p[10], p[11]], on, sak));
        }
    }

    /// What the other will do.
    fn acts(&mut self, acts: Vec<Timed>) {
        acts.into_iter().for_each(|(at, act)| self.later(at, Later::Other(act)));
    }

    fn later(&mut self, at: u64, what: Later) {
        let after = self.later.iter().position(|(t, _)| *t > at).unwrap_or(self.later.len());
        self.later.insert(after, (at, what));
    }

    /// What the other says: the chip answers it, or hands it to the app.
    fn asked_by_other(&mut self, f: Frame) {
        if self.transparent.is_some() {
            self.question = Some((self.now + f.time(), f.tech, 0));
            self.field_miso(&f);
            return;
        }
        let mode = self.regs[MODE];
        if self.active() {
            self.arrives(f, None);
            return;
        }
        if mode & MODE_TARG == 0 || !self.hears() {
            return;
        }
        let om = mode >> 3 & 0xF;
        // A frame of NFCIP-1's active mode is not one for a card.
        let active = matches!(self.other, Some(Other::Peer(_)));
        if active && self.regs[PASSIVE_TARGET] & NO_AP2P != 0 {
            return;
        }
        let shortens = u64::from(self.regs[PASSIVE_TARGET] >> 4);
        self.question = Some((self.now + f.time(), f.tech, super::tag::fdt(&f) - shortens));
        if om & 8 != 0 {
            // It finds out the rate: 106 kbit/s is ISO 14443-A, the others FeliCa's.
            let takes = if f.tech == Tech::F { om & 4 != 0 } else { om & 1 != 0 };
            if !takes {
                return;
            }
            self.regs[NFCIP_RATE] = f.rate << 4;
            self.raise(I_NFCT);
        }
        if f.tech == Tech::A && !active && self.regs[PASSIVE_TARGET] & NO_AUTO_A == 0 {
            let slept = self.played.as_ref().map_or(0, LayerA::code) & 8 != 0;
            if let Some(p) = self.played.as_mut().filter(|p| p.code() & 7 != 5) {
                let Heard::Done(answer) = p.hear(&f) else { return };
                let chosen = p.code() & 7 == 5;
                // It says so once it has the whole question.
                let ends = self.now + f.time();
                self.later(ends, Later::Raise(I_RXE_PTA));
                if chosen {
                    self.later(ends, Later::Raise(if slept { I_WU_A_X } else { I_WU_A }));
                }
                self.answers_other(&f, answer);
                return;
            }
        }
        if f.tech == Tech::F && !active && self.regs[PASSIVE_TARGET] & NO_AUTO_F == 0 {
            if let Some([6, 0, s0, s1, asks, slots]) = Tech::F.checked(&f.bytes) {
                let is = |s: u8, mine: u8| s == 0xFF || s == mine;
                if is(*s0, self.pt[PT_F]) && is(*s1, self.pt[PT_F + 1]) {
                    let pt = &self.pt[PT_F + 2..PT_F + 21];
                    let n = if *asks == 0 { 17 } else { 19 };
                    let said = [&[n as u8 + 1], &pt[..n]].concat();
                    // The slots of its list, one after another.
                    // Of each, as many of its first bits as slots there are.
                    let four = self.pt[PT_TSN + self.slot / 2] >> (4 * (self.slot % 2)) & 0xF;
                    let slot = four >> (slots & 0xF).leading_zeros().saturating_sub(4);
                    self.slot = (self.slot + 1) % 24;
                    if self.slot == 20 {
                        self.raise(I_SL_WL);
                    }
                    let after = 32_768 + 16_384 * u64::from(slot);
                    let answer = Answer { after, frame: Frame::crc(Tech::F, &said).at(f.rate) };
                    self.later(self.now + f.time(), Later::Raise(I_WU_F));
                    self.answers_other(&f, Some(answer));
                    return;
                }
            }
        }
        self.arrives(f, None);
    }

    fn answers_other(&mut self, asked: &Frame, answer: Option<Answer>) {
        let Some(Answer { after, frame }) = answer else { return };
        let shortens = if frame.tech == Tech::A { u64::from(self.regs[PASSIVE_TARGET] >> 4) } else { 0 };
        let ends = self.now + asked.time() + after - shortens + frame.time();
        self.loads_with(ends, frame);
    }
}
