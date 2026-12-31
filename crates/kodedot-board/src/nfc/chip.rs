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
//! - What it measures (amplitude, phase, supplies) are figures of an antenna
//!   in tune with nothing near, and of a card near it. The matching network
//!   and the settings of the driver and of the receiver do not change them,
//!   nor whether a card is heard: the registers keep what they are given.
//! - Transparent mode, the BPSK stream and the active peer to peer mode are
//!   not here. An app that gets there is told ([`St25r3916::take_odd`]). Nor
//!   are the test registers: what is written there does nothing.
//! - Commands given while the oscillator is not running do nothing.

use std::collections::VecDeque;

use super::air::{heard_together, Answer, Frame, Tech};
use super::phone::{Act, Phone, Reading, Timed};
use super::tag::{from_air, to_air, Heard, LayerA, Tag};

/// The reader's chip select, a GPIO the driver drives by hand.
pub const PIN_CS: u8 = 28;
pub const PIN_CLK: u8 = 30;
pub const PIN_MOSI: u8 = 31;
pub const PIN_MISO: u8 = 32;

// Registers (space A).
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
const PASSIVE_TARGET: usize = 0x08;
const NO_AUTO_F: u8 = 0x04;
const NO_AUTO_A: u8 = 0x01;
const STREAM: usize = 0x09;
const AUX: usize = 0x0A;
const NO_CRC_RX: u8 = 0x80;
const MASK_RX_TIMER: usize = 0x0F;
const NO_RESPONSE_TIMER: usize = 0x10;
const TIMER_CONTROL: usize = 0x12;
/// The no-response timer ends by itself, whatever comes.
const NRT_EMV: u8 = 0x02;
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
const REGULATOR: usize = 0x2C;
const RSSI: usize = 0x2D;
const AUX_DISPLAY: usize = 0x31;
const WAKE_UP: usize = 0x32;
/// Amplitude's four registers, and then phase's.
const AMPLITUDE: usize = 0x33;
const PHASE: usize = 0x37;
const IC_IDENTITY: usize = 0x3F;
/// ST25R3916B, as the board's reads (type 0x30, revision 1).
const IDENTITY: u8 = 0x31;
/// Space B: what the regulators were adjusted to.
const B_REGULATOR: usize = 0x2C;
/// Space B: how long its field is on before it says so.
const B_GUARD: usize = 0x15;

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

/// What the A/D says of the antenna: with nothing near, and with a card.
const AMPLITUDES: (u8, u8) = (140, 118);
const PHASES: (u8, u8) = (128, 139);
/// The board's 3.3 V, at 23.4 mV a step.
const VDD: u8 = 0x8C;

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

/// What one access is, from its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Nothing clocked yet, or a command that another may follow.
    Start,
    Write {
        addr: usize,
        space_b: bool,
    },
    Read {
        addr: usize,
        space_b: bool,
    },
    /// 0xFB: the next byte is a space-B register's address.
    SpaceB,
    /// 0xFC: a test register; the next byte is its address, then data.
    Test,
    TestData,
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
    Phone(Act),
    Raise(Irq),
}

/// The ST25R3916B and what is in front of its antenna.
#[derive(Debug, Clone)]
pub struct St25r3916 {
    now: u64,
    regs: [u8; 64],
    regs_b: [u8; 64],
    /// Pending interrupts, 0x1A..0x1D.
    irq: [u8; 4],
    fifo: VecDeque<u8>,
    /// Its status besides the count: underflow, overflow, the last byte's bits.
    fifo_flags: u8,
    pt: [u8; PT_LEN],
    access: Access,
    /// When the oscillator is stable; None, it is off.
    osc: Option<u64>,
    /// The command that is at work, until then.
    busy: Option<(u64, u8)>,
    field: Field,
    sending: Option<Sending>,
    /// What is on its way to the antenna, and when it starts.
    air: VecDeque<(u64, Frame, Option<usize>)>,
    coming: Option<Coming>,
    /// The receiver hears nothing: masked by command, or its wait is over.
    deaf: bool,
    mask_rx: Option<u64>,
    no_response: Option<u64>,
    general: Option<u64>,
    ppon2: Option<u64>,
    wake_up: Option<u64>,
    /// Amplitude's and phase's averages, with the bits below their point.
    averages: [Option<u16>; 2],
    /// The card it plays.
    played: Option<LayerA>,
    slot: usize,
    /// The bytes of the question before it is answered, for the collision register.
    asked: usize,
    tags: Vec<Tag>,
    phone: Option<Phone>,
    later: VecDeque<(u64, Later)>,
    /// The phone's field.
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
            irq: [0; 4],
            fifo: VecDeque::new(),
            fifo_flags: 0,
            pt: [0; PT_LEN],
            access: Access::Start,
            osc: None,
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
            averages: [None; 2],
            played: None,
            slot: 0,
            asked: 0,
            tags: vec![],
            phone: None,
            later: VecDeque::new(),
            outside: false,
            readings: vec![],
            odd: vec![],
            said: vec![],
        };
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
        if there != self.phone.is_some() {
            self.phone = there.then(|| Phone::new(self.now));
            self.later.clear();
            if !there {
                self.outside(false);
            }
        }
    }

    /// What the phone has read since the last call.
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
            self.phone.as_ref().map(Phone::next),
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
            self.raise(I_OSC);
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
            self.mask_rx = None;
        } else if due(self.later.front().map(|a| a.0)) {
            match self.later.pop_front().expect("due").1 {
                Later::Raise(irq) => self.raise(irq),
                Later::Phone(Act::Field(on)) => self.outside(on),
                Later::Phone(Act::Read(r)) => self.readings.push(r),
                Later::Phone(Act::Send(f)) => self.asked_by_phone(f),
            }
        } else if due(self.air.front().map(|a| a.0)) {
            let (_, frame, clash) = self.air.pop_front().expect("due");
            self.arrives(frame, clash);
        } else if due(self.no_response) {
            self.no_response = None;
            self.deaf |= self.coming.is_none();
            self.raise(I_NRE);
        } else if due(self.general) {
            self.general = None;
            self.raise(I_GPE);
        } else if due(self.ppon2) {
            self.ppon2 = None;
            self.raise(I_PPON2);
        } else if due(self.wake_up) {
            self.wakes();
        } else if let Field::Avoiding { until, guard } = self.field {
            if until <= at {
                self.field = Field::Guard(at + guard);
                self.regs[OP_CONTROL] |= OP_TX_EN;
                self.raise(I_APON);
            } else {
                self.phone_goes_on(at);
            }
        } else if matches!(self.field, Field::Guard(t) if t <= at) {
            self.field = Field::On;
            self.raise(I_CAT);
        } else {
            self.phone_goes_on(at);
        }
        true
    }

    fn phone_goes_on(&mut self, at: u64) {
        let Some(phone) = &mut self.phone else { return };
        let acts = phone.due(at);
        self.acts(acts);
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

    /// The chip select moved: low begins an access, high ends it.
    pub fn select(&mut self, _selected: bool) {
        self.access = Access::Start;
    }

    /// One SPI transfer inside an access: what the chip puts on MISO.
    pub fn transfer(&mut self, tx: &[u8]) -> Vec<u8> {
        tx.iter().map(|b| self.byte(*b)).collect()
    }

    fn byte(&mut self, b: u8) -> u8 {
        match self.access {
            Access::Start => {
                self.access = match b {
                    0x00..=0x3F => Access::Write { addr: usize::from(b & 0x3F), space_b: false },
                    0x40..=0x7F => Access::Read { addr: usize::from(b & 0x3F), space_b: false },
                    0x80 => Access::FifoLoad,
                    0x9F => Access::FifoRead,
                    0xA0 => Access::PtLoad(PT_A),
                    0xA8 => Access::PtLoad(PT_F),
                    0xAC => Access::PtLoad(PT_TSN),
                    0xBF => Access::PtRead(None),
                    0xFB => Access::SpaceB,
                    // Nothing is said of it: ST's own driver, in kode-sdk and
                    // in kodeOS, writes there whenever it starts.
                    0xFC => Access::Test,
                    0xC0..=0xFA => {
                        self.command(b);
                        Access::Start
                    }
                    _ => Access::Start,
                };
                0
            }
            Access::SpaceB => {
                let addr = usize::from(b & 0x3F);
                self.access = if b & 0x40 != 0 {
                    Access::Read { addr, space_b: true }
                } else {
                    Access::Write { addr, space_b: true }
                };
                0
            }
            Access::Test => {
                self.access = Access::TestData;
                0
            }
            Access::TestData => 0,
            Access::Write { addr, space_b } => {
                self.write(addr, space_b, b);
                self.access = Access::Write { addr: (addr + 1) & 0x3F, space_b };
                0
            }
            Access::Read { addr, space_b } => {
                self.access = Access::Read { addr: (addr + 1) & 0x3F, space_b };
                self.read(addr, space_b)
            }
            // The FIFO has no clock of its own in power-down.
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
        self.irq = [0; 4];
        self.stop();
        (self.busy, self.general, self.ppon2, self.no_response) = (None, None, None, None);
        self.wake_up = None;
        self.averages = [None; 2];
        self.played = None;
    }

    /// `en` is off: the oscillator stops, and all that goes by it.
    fn power_down(&mut self) {
        self.osc = None;
        self.regs[AUX_DISPLAY] = 0;
        self.busy = None;
        self.stop();
        self.no_response = None;
        self.field_off();
        (self.general, self.ppon2) = (None, None);
    }

    /// The frames under way, the FIFO and the timers that stop with them.
    fn stop(&mut self) {
        (self.sending, self.coming, self.mask_rx) = (None, None, None);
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
        if self.field != Field::Off {
            self.field = Field::Off;
            self.air.clear();
            self.tags.iter_mut().for_each(Tag::unpowered);
        }
        self.regs[OP_CONTROL] &= !OP_TX_EN;
    }

    fn write(&mut self, addr: usize, space_b: bool, v: u8) {
        if space_b {
            // The last ones are results.
            if !matches!(addr, B_REGULATOR | 0x39..) {
                self.regs_b[addr] = v;
            }
            return;
        }
        let was = self.regs[addr];
        match addr {
            IRQ..=COLLISION | TARGET_STATE | NFCIP_RATE | AD_RESULT | RSSI | 0x2E | AUX_DISPLAY | IC_IDENTITY => return,
            // Without its clock it does not take a mode.
            MODE if !self.osc_ok() => return,
            _ if addr == AMPLITUDE + 3 || addr == PHASE + 3 => return,
            _ => self.regs[addr] = v,
        }
        match addr {
            OP_CONTROL => self.operates(was, v),
            MODE | PASSIVE_TARGET => {
                if addr == MODE && v != was {
                    let om = v >> 3 & 0xF;
                    if v & MODE_TARG == 0 && om == 0xF {
                        self.odd("the BPSK stream mode is not modelled: nothing answers in it");
                    } else if om == 0 && v & MODE_TARG == 0 && v & 3 != 0 || v & MODE_TARG != 0 && om == 7 {
                        self.odd("the active peer to peer mode is not modelled: no peer answers");
                    }
                }
                self.play();
            }
            AUX => self.play(),
            WAKE_UP => self.sets_out(),
            _ => {}
        }
    }

    fn operates(&mut self, was: u8, v: u8) {
        if v & OP_EN != 0 && was & OP_EN == 0 {
            self.osc = Some(self.now + OSC_START);
        } else if v & OP_EN == 0 && was & OP_EN != 0 {
            self.power_down();
        }
        if v & OP_TX_EN != 0 && was & OP_TX_EN == 0 && self.field == Field::Off {
            self.field = Field::On;
        } else if v & OP_TX_EN == 0 && was & OP_TX_EN != 0 {
            self.field_off();
        }
        if v & OP_RX_EN == 0 {
            self.coming = None;
        }
        if v & OP_EN_FD != 0 && was & OP_EN_FD == 0 && self.outside {
            self.raise(I_EON);
        }
        if (v ^ was) & OP_WU != 0 {
            self.averages = [None; 2];
            self.sets_out();
        }
        // The other's field shows as long as it is looked for.
        self.play();
    }

    fn read(&mut self, addr: usize, space_b: bool) -> u8 {
        if space_b {
            return self.regs_b[addr];
        }
        match addr {
            IRQ..=0x1D => std::mem::take(&mut self.irq[addr - IRQ]),
            FIFO_STATUS1 => self.fifo.len() as u8,
            FIFO_STATUS2 => ((self.fifo.len() >> 8) as u8 * 0x40) | self.fifo_flags,
            TARGET_STATE => self.played.as_ref().map_or(0, LayerA::code),
            NFCIP_RATE => {
                let on = [self.mask_rx, self.no_response, self.general, self.ppon2];
                self.regs[NFCIP_RATE] & 0xF0 | (0..4).fold(0, |v, i| v | u8::from(on[i].is_some()) << i)
            }
            AUX_DISPLAY => {
                let op = self.regs[OP_CONTROL];
                let other = self.outside && op & OP_EN_FD != 0;
                let receives = op & OP_RX_EN != 0 && self.osc_ok();
                let tx = matches!(self.field, Field::On | Field::Guard(_));
                self.regs[AUX_DISPLAY] & 0x10
                    | u8::from(other) << 6
                    | u8::from(tx) << 5
                    | u8::from(receives) << 3
                    | u8::from(self.coming.is_some()) << 2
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
                let bits = usize::from(u16::from_be_bytes([self.regs[NUM_TX], self.regs[NUM_TX + 1]]));
                self.send(bits, c == 0xC4);
            }
            // REQA and WUPA: seven bits of the chip's own, in no FIFO.
            0xC6 | 0xC7 => {
                self.begin();
                let f = Frame::short(7, if c == 0xC6 { 0x26 } else { 0x52 });
                let at = self.now + f.time();
                self.sending = Some(Sending { bits: 7, gone: f.bytes, crc: false, at, byte: 0, tail: 0, ending: true });
            }
            0xC8 | 0xC9 => {
                if self.outside {
                    self.raise(I_CAC);
                    return;
                }
                let n = u64::from(self.regs[AUX] & 3) * T_RFW;
                let wait = if c == 0xC8 { T_IDT } else { T_ADT };
                let guard = T_GUARD + 2048 * u64::from(self.regs_b[B_GUARD]);
                self.field = Field::Avoiding { until: self.now + wait + n, guard };
            }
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
                self.deaf = true;
                self.coming = None;
            }
            0xD1 => (self.deaf, self.mask_rx) = (false, None),
            0xD2 | 0xD5 => {}
            0xDA => self.regs[RSSI] = 0,
            0xDB => {
                self.sending = None;
                self.clear_fifo();
            }
            0xDC => self.odd("the transparent mode is not modelled: nothing goes out nor comes in through it"),
            0xE0 => self.start_general(),
            0xE1 => self.sets_out(),
            0xE2 => self.start_mask(),
            0xE3 => self.start_no_response(),
            0xE4 => self.ppon2 = Some(self.now + 64 * u64::from(self.regs[PPON2])).filter(|t| *t > self.now),
            0xE8 => self.no_response = None,
            // The levels are set by hand: there is nothing to adjust.
            0xD6 if self.regs[REGULATOR] & 0x80 != 0 => {}
            0xD3 | 0xD6 | 0xD8 | 0xD9 | 0xDF | 0xEA => {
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
            0xDF => {
                // The regulators' outputs are what they were adjusted to.
                let n = u32::from(self.regs_b[B_REGULATOR] >> 4);
                let regulated = ((2_400 + n.saturating_sub(5) * 100) * 10 / 234) as u8;
                self.regs[AD_RESULT] = if self.regs[REGULATOR] & 7 == 0 { VDD } else { regulated };
            }
            0xD6 => {
                // From 3.3 V, the most that leaves it the drop it needs: 3.0 V.
                self.regs_b[B_REGULATOR] = 11 << 4;
            }
            _ => {}
        }
        self.raise(I_DCT);
    }

    /// Amplitude (0) or phase (1), by the A/D.
    fn measure(&self, which: usize) -> u8 {
        let (alone, near) = [AMPLITUDES, PHASES][which];
        if self.outside {
            // Another's field is in the antenna.
            return [200, 90][which];
        }
        // It turns the field on for it, if it was off.
        if self.tags.is_empty() && self.phone.is_none() {
            alone
        } else {
            near
        }
    }

    // ---- The wake-up mode ----

    /// Its timer starts, if it is in it.
    fn sets_out(&mut self) {
        let waking = self.regs[OP_CONTROL] & (OP_WU | OP_EN) == OP_WU;
        self.wake_up = waking.then(|| self.now + self.wake_up_period());
    }

    fn wake_up_period(&self) -> u64 {
        let v = self.regs[WAKE_UP];
        let step = if v & 0x80 != 0 { 10 } else { 100 };
        step * u64::from((v >> 4 & 7) + 1) * 13_560
    }

    fn wakes(&mut self) {
        self.wake_up = Some(self.now + self.wake_up_period());
        let v = self.regs[WAKE_UP];
        if v & 0x08 != 0 {
            self.raise(I_WT);
        }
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

    /// What it speaks now: None, a stream with no coding of its own.
    fn tech(&self) -> Option<Tech> {
        let v = self.regs[MODE];
        let om = v >> 3 & 0xF;
        Some(if v & MODE_TARG != 0 {
            match om {
                2 => Tech::B,
                4 => Tech::F,
                _ if om & 8 != 0 && self.regs[NFCIP_RATE] >> 4 & 3 > 0 => Tech::F,
                _ => Tech::A,
            }
        } else {
            match om {
                2 => Tech::B,
                3 => Tech::F,
                4 => Tech::Topaz,
                0xE | 0xF => return None,
                0 if self.regs[BIT_RATE] >> 4 & 3 > 0 => Tech::F,
                _ => Tech::A,
            }
        })
    }

    fn begin(&mut self) {
        (self.coming, self.no_response, self.mask_rx) = (None, None, None);
        self.air.clear();
        self.deaf = false;
    }

    fn send(&mut self, bits: usize, crc: bool) {
        self.begin();
        let rate = if self.regs[MODE] & MODE_TARG != 0 && self.regs[MODE] & 0x40 != 0 {
            self.regs[NFCIP_RATE] >> 4 & 3
        } else {
            self.regs[BIT_RATE] >> 4 & 3
        };
        // What the bytes of the FIFO last, and what goes around them.
        let (byte, head, tail) = match self.tech() {
            // A stream has as many carrier periods a bit as it is told.
            None => (8 * (128 >> (self.regs[STREAM] & 7).min(3)), 0, 0),
            Some(t) => {
                let f = Frame::new(t, vec![0]).at(rate);
                let raw = t == Tech::A && self.regs[ISO14443A] & NO_TX_PAR != 0;
                let byte = if raw { f.byte() / 9 * 8 } else { f.byte() };
                let crc = if crc { 2 * f.byte() } else { 0 };
                let len = if crc > 0 && t == Tech::F { f.byte() } else { 0 };
                (byte, f.head() + len, f.time() - f.head() - f.byte() + crc)
            }
        };
        self.sending = Some(Sending { bits, gone: vec![], crc, at: self.now + head, byte, tail, ending: false });
        if bits == 0 {
            let s = self.sending.as_mut().expect("just put");
            (s.ending, s.at) = (true, s.at + s.tail);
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
        let targ = self.regs[MODE] & MODE_TARG != 0;
        if !targ {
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
        let frame = match self.tech() {
            None => {
                let slow = self.regs[STREAM] & 7 != 0;
                match from_stream(&gone).filter(|_| !slow) {
                    Some(f) => f,
                    None => {
                        self.odd("a stream that is not ISO 15693's was sent: no card here takes it");
                        return;
                    }
                }
            }
            Some(t) => {
                let rate =
                    if t == Tech::F && targ { self.regs[NFCIP_RATE] >> 4 & 3 } else { self.regs[BIT_RATE] >> 4 & 3 };
                if t == Tech::A && self.regs[ISO14443A] & NO_TX_PAR != 0 {
                    // The FIFO has every bit of it, parity and all.
                    let bits: Vec<bool> =
                        (0..s.bits.min(gone.len() * 8)).map(|i| gone[i / 8] >> (i % 8) & 1 == 1).collect();
                    from_air(&bits).at(rate)
                } else {
                    if t == Tech::F && s.crc {
                        // The chip puts the length of the frame before it, as it does the CRC after.
                        gone.insert(0, gone.len() as u8 + 1);
                    }
                    let mut f = Frame::new(t, if s.crc { t.with_crc(&gone) } else { gone }).at(rate);
                    f.last = if s.crc { 0 } else { last };
                    f
                }
            }
        };
        if targ {
            // It answers in another's field, by loading it.
            if self.outside {
                if let Some(p) = &mut self.phone {
                    let acts = p.hear(self.now, &frame);
                    self.acts(acts);
                }
            }
            return;
        }
        if !matches!(self.field, Field::On | Field::Guard(_)) {
            return;
        }
        let answers = self.tags.iter_mut().filter_map(|t| t.hear(&frame)).collect();
        for (Answer { after, frame }, clash) in heard_together(answers) {
            self.air.push_back((self.now + after, frame, clash));
        }
    }

    // ---- Receiving ----

    fn hears(&self) -> bool {
        self.osc_ok() && self.regs[OP_CONTROL] & OP_RX_EN != 0 && !self.deaf && self.mask_rx.is_none()
    }

    /// A frame reaches the antenna now.
    fn arrives(&mut self, f: Frame, clash: Option<usize>) {
        if self.sending.is_some() || !self.hears() {
            return;
        }
        let targ = self.regs[MODE] & MODE_TARG != 0;
        let raw = self.regs[ISO14443A] & NO_RX_PAR != 0 && f.tech == Tech::A;
        let checks = self.regs[AUX] & NO_CRC_RX == 0;
        let mut errors = [0; 4];
        let mut fail = |(reg, bit): Irq| errors[reg] |= bit;
        let mut last = f.last;
        let mut bytes = f.bytes.clone();
        if f.tech == Tech::V {
            if targ || self.tech().is_some() || self.regs[MODE] >> 3 & 0xF != 0xE {
                return;
            }
            let Some(stream) = to_stream(&f, self.regs[STREAM]) else {
                self.odd(
                    "ISO 15693 answers are heard with a subcarrier of 424 kHz (scf = 01): this stream has another",
                );
                return;
            };
            (bytes, last) = stream;
        } else {
            let mine = self.tech();
            let same = mine == Some(f.tech) || mine == Some(Tech::Topaz) && f.tech == Tech::A;
            let rate = if targ { f.rate } else { self.regs[BIT_RATE] & 3 };
            if !same || rate != f.rate {
                return;
            }
            let crc = if mine == Some(Tech::Topaz) { Tech::Topaz } else { f.tech };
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
            if clash.is_none() && checks && (last > 0 || crc.checked(&bytes).is_none()) {
                fail(I_CRC);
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
        self.regs[RSSI] = 0x99;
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
        self.fifo_flags = self.fifo_flags & 0x30 | c.last << 1;
        (0..4).for_each(|i| self.irq[i] |= c.errors[i]);
        self.raise(I_RXE);
        self.general_at(1);
    }

    // ---- The card it plays ----

    /// The phone's field comes or goes.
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
        // It detects the rate of what comes: nothing during the guard time.
        if on && self.regs[MODE] & (MODE_TARG | 0x40) == MODE_TARG | 0x40 {
            self.start_mask();
        }
        self.played = None;
        self.play();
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

    /// What the phone will do.
    fn acts(&mut self, acts: Vec<Timed>) {
        acts.into_iter().for_each(|(at, act)| self.later(at, Later::Phone(act)));
    }

    fn later(&mut self, at: u64, what: Later) {
        let after = self.later.iter().position(|(t, _)| *t > at).unwrap_or(self.later.len());
        self.later.insert(after, (at, what));
    }

    /// A question of the phone's: the chip answers it, or hands it to the app.
    fn asked_by_phone(&mut self, f: Frame) {
        let mode = self.regs[MODE];
        if mode & MODE_TARG == 0 || !self.hears() {
            return;
        }
        let om = mode >> 3 & 0xF;
        if om & 8 != 0 {
            // It finds out the rate: 106 kbit/s is ISO 14443-A, the others FeliCa's.
            let takes = if f.tech == Tech::F { om & 4 != 0 } else { om & 1 != 0 };
            if !takes {
                return;
            }
            self.regs[NFCIP_RATE] = f.rate << 4;
            self.raise(I_NFCT);
        }
        if f.tech == Tech::A && self.regs[PASSIVE_TARGET] & NO_AUTO_A == 0 {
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
                self.answers_phone(&f, answer);
                return;
            }
        }
        if f.tech == Tech::F && self.regs[PASSIVE_TARGET] & NO_AUTO_F == 0 {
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
                    self.answers_phone(&f, Some(answer));
                    return;
                }
            }
        }
        self.arrives(f, None);
    }

    fn answers_phone(&mut self, asked: &Frame, answer: Option<Answer>) {
        let Some(Answer { after, frame }) = answer else { return };
        let ends = self.now + asked.time() + after + frame.time();
        if let Some(p) = &mut self.phone {
            let acts = p.hear(ends, &frame);
            self.acts(acts);
        }
    }
}

/// ISO 15693 as the driver codes it, a bit for each 9.44 us: one pulse of
/// four in each pair of bits, or one of 256 for a byte.
fn from_stream(s: &[u8]) -> Option<Frame> {
    if s == [0x04] {
        let mut eof = Frame::new(Tech::V, vec![]);
        eof.slot = true;
        return Some(eof);
    }
    let (sof, body) = s.split_first()?;
    let bytes = match sof {
        0x21 => {
            let (eof, body) = body.split_last()?;
            if *eof != 0x04 || body.len() % 4 != 0 {
                return None;
            }
            let pair = |b: u8| [0x02, 0x08, 0x20, 0x80].iter().position(|p| *p == b);
            body.chunks(4)
                .map(|four| four.iter().enumerate().try_fold(0u8, |v, (i, b)| Some(v | (pair(*b)? as u8) << (2 * i))))
                .collect::<Option<Vec<u8>>>()?
        }
        0x81 => {
            let (eof, body) = body.split_last()?;
            if *eof != 0x04 || body.len() % 64 != 0 {
                return None;
            }
            body.chunks(64)
                .map(|c| {
                    let at = c.iter().position(|b| *b != 0)?;
                    Some(((at * 8 + c[at].trailing_zeros() as usize) / 2) as u8)
                })
                .collect::<Option<Vec<u8>>>()?
        }
        _ => return None,
    };
    Some(Frame::new(Tech::V, bytes))
}

/// An answer of ISO 15693 as the receiver reports it: a bit for each so many
/// pulses of the subcarrier, one when it was there. None: with another
/// subcarrier than the card's.
fn to_stream(f: &Frame, stream: u8) -> Option<(Vec<u8>, u8)> {
    if stream >> 5 & 3 != 1 {
        return None;
    }
    // Half a bit is eight pulses of fc/32, or thirty-two at the slow rate.
    let pulses = 1usize << (stream >> 3 & 3);
    let times = (if f.rate == 0 { 8 } else { 32 }) / pulses;
    let mut halves = vec![true, true, true, false, true];
    for i in 0..f.bytes.len() * 8 {
        let one = f.bytes[i / 8] >> (i % 8) & 1 == 1;
        halves.extend([!one, one]);
    }
    halves.extend([true, false, true, true, true, false, false, false]);
    let bits: Vec<bool> = halves.iter().flat_map(|h| std::iter::repeat_n(*h, times)).collect();
    let bytes = bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i)).collect();
    // A stream is taken in whole bytes, the last one's rest with no pulses.
    Some((bytes, 0))
}
