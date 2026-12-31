//! The cards and tags that can be held to the antenna, each as its own data
//! sheet has it: what it answers, what it keeps when it is written, and what
//! it refuses. All of them take part in their standard's anticollision, so
//! several can be held at once.

use super::air::{odd, Answer, Frame, Tech, FDT_A, FDT_A_ZERO};
use super::classic::Classic;
use super::ndef;
use super::type2::Type2;
use super::type4::{Type4, Type4b};
use super::types::{Type1, Type3, Type5};

/// The kinds there are, by the name a project or a page gives them.
pub const KINDS: [&str; 11] = [
    "ntag213",
    "ntag215",
    "ntag216",
    "ultralight",
    "classic1k",
    "classic4k",
    "type4a",
    "type4b",
    "felica",
    "iso15693",
    "topaz",
];

/// Where a card is in ISO 14443-3A's activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// In anticollision, at this cascade level.
    Ready(usize),
    Active,
    Halt,
}

/// What ISO 14443-3A makes of a frame.
pub(super) enum Heard {
    /// It was its own: this is the answer, if there is one.
    Done(Option<Answer>),
    /// For the card once selected: the frame's bytes, its CRC away.
    Data(Vec<u8>),
    /// The same, with a CRC or a parity that is wrong.
    Broken,
}

/// The part that every ISO 14443-A card shares: its number and how it is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LayerA {
    pub uid: Vec<u8>,
    atqa: [u8; 2],
    sak: u8,
    /// The SAK of a cascade level that is not the last.
    on: u8,
    state: State,
    /// It was halted before: what it does not follow sends it back there.
    slept: bool,
}

/// The delay of an answer to ISO 14443-A's @asked, by its last bit.
pub(super) fn fdt(asked: &Frame) -> u64 {
    let last = if asked.last > 0 {
        asked.bytes.last().is_some_and(|b| b >> (asked.last - 1) & 1 == 1)
    } else {
        asked.parity.last().copied().unwrap_or(false)
    };
    if last {
        FDT_A
    } else {
        FDT_A_ZERO
    }
}

/// An answer to @asked after its frame delay and @work more bits of time.
pub(super) fn answer_a(asked: &Frame, work: u64, frame: Frame) -> Option<Answer> {
    Some(Answer { after: fdt(asked) + work * 128, frame })
}

/// The four bits that Types 1 and 2 and MIFARE say yes or no with.
pub(super) const ACK: u8 = 0xA;

impl LayerA {
    pub fn new(uid: Vec<u8>, atqa: u8, sak: u8) -> LayerA {
        // The size of the number is in the ATQA.
        let size = [0x00, 0x40, 0x80][(uid.len() - 4) / 3];
        LayerA { uid, atqa: [atqa & 0x3F | size, 0], sak, on: 0x04, state: State::Idle, slept: false }
    }

    /// The one that the reader's chip itself plays, from its memory.
    pub fn played(uid: Vec<u8>, atqa: [u8; 2], on: u8, sak: u8) -> LayerA {
        LayerA { uid, atqa, sak, on, state: State::Idle, slept: false }
    }

    /// Its state, as the chip's register says it.
    pub fn code(&self) -> u8 {
        let state = match self.state {
            State::Idle => 1,
            State::Ready(n) => 2 + n.min(1) as u8,
            State::Active => 5,
            State::Halt => return 9,
        };
        if self.slept {
            state | 8
        } else {
            state
        }
    }

    pub fn reset(&mut self) {
        (self.state, self.slept) = (State::Idle, false);
    }

    /// It is not selected any more: asleep, or as if it had just arrived.
    pub fn leave(&mut self, asleep: bool) {
        self.slept |= asleep;
        self.state = if self.slept { State::Halt } else { State::Idle };
    }

    /// The four bytes of a cascade level and their check, and whether it is the last.
    fn level(&self, n: usize) -> ([u8; 5], bool) {
        let last = self.uid.len() == 4 + 3 * n;
        let mut cl = [0x88, 0, 0, 0, 0];
        if last {
            cl[..4].copy_from_slice(&self.uid[3 * n..3 * n + 4]);
        } else {
            cl[1..4].copy_from_slice(&self.uid[3 * n..3 * n + 3]);
        }
        cl[4] = cl[..4].iter().fold(0, |a, b| a ^ b);
        (cl, last)
    }

    pub fn hear(&mut self, f: &Frame) -> Heard {
        let quiet = Heard::Done(None);
        if f.tech != Tech::A {
            return quiet;
        }
        if f.last == 7 && f.bytes.len() == 1 {
            let wake = f.bytes[0] == 0x52;
            return match (self.state, f.bytes[0]) {
                (State::Idle, 0x26 | 0x52) => self.woken(f),
                (State::Halt, 0x52) if wake => self.woken(f),
                (State::Ready(_) | State::Active, _) => {
                    self.leave(false);
                    quiet
                }
                _ => quiet,
            };
        }
        match self.state {
            State::Idle | State::Halt => quiet,
            State::Ready(n) => self.collide(n, f),
            State::Active => match Tech::A.checked(&f.bytes) {
                Some([0x50, 0x00]) if f.last == 0 && f.parity_holds() => {
                    self.leave(true);
                    quiet
                }
                Some(d) if f.last == 0 && f.parity_holds() => Heard::Data(d.to_vec()),
                _ => Heard::Broken,
            },
        }
    }

    fn woken(&mut self, f: &Frame) -> Heard {
        self.state = State::Ready(0);
        Heard::Done(answer_a(f, 0, Frame::new(Tech::A, self.atqa.to_vec())))
    }

    /// ANTICOLLISION and SELECT.
    fn collide(&mut self, n: usize, f: &Frame) -> Heard {
        let (cl, last) = self.level(n);
        let nvb = f.bytes.get(1).copied().unwrap_or(0);
        if f.bytes[0] == 0x93 + 2 * n as u8 && nvb == 0x70 {
            if Tech::A.checked(&f.bytes).is_some_and(|d| d[2..] == cl) {
                self.state = if last { State::Active } else { State::Ready(n + 1) };
                let sak = if last { self.sak } else { self.on };
                return Heard::Done(answer_a(f, 0, Frame::crc(Tech::A, &[sak])));
            }
        } else if f.bytes[0] == 0x93 + 2 * n as u8 && (0x20..0x70).contains(&nvb) {
            // It says so many bits of the number; whoever has them goes on.
            let (bytes, bits) = (usize::from(nvb >> 4) - 2, nvb & 7);
            let said = &f.bytes[2..];
            let whole = said.len() >= bytes + usize::from(bits > 0) && said[..bytes] == cl[..bytes];
            let mask = (1u8 << bits) - 1;
            if whole && (bits == 0 || (said[bytes] ^ cl[bytes]) & mask == 0) {
                let mut rest = Frame::new(Tech::A, cl[bytes..].to_vec());
                rest.first = bits;
                return Heard::Done(answer_a(f, 0, rest));
            }
        }
        self.leave(false);
        Heard::Done(None)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Body {
    Two(LayerA, Type2),
    Classic(LayerA, Classic),
    FourA(LayerA, Type4),
    FourB(Type4b),
    One(Type1),
    Three(Type3),
    Five(Type5),
}

/// A card or a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub kind: &'static str,
    pub uid: Vec<u8>,
    body: Body,
}

impl Tag {
    /// An NTAG213 with this UID (4 or 7 bytes) that says `text`.
    pub fn new(uid: Vec<u8>, text: Option<&str>) -> Option<Tag> {
        Tag::of("ntag213", uid, text).ok()
    }

    /// One of [`KINDS`], with this number, that says @says, text or a link.
    pub fn of(kind: &str, uid: Vec<u8>, says: Option<&str>) -> Result<Tag, String> {
        let kind = *KINDS.iter().find(|k| **k == kind).ok_or(format!("a tag is one of {}", KINDS.join(", ")))?;
        let sizes: &[usize] = match kind {
            "type4a" => &[4, 7, 10],
            "type4b" | "topaz" => &[4],
            "felica" | "iso15693" => &[8],
            _ => &[4, 7],
        };
        if !sizes.contains(&uid.len()) {
            let sizes: Vec<_> = sizes.iter().map(usize::to_string).collect();
            return Err(format!("the UID of a tag of kind {kind} is {} bytes, in hex", sizes.join(" or ")));
        }
        let message = says.map(ndef::message);
        let m = message.as_deref();
        let a = |atqa, sak| LayerA::new(uid.clone(), atqa, sak);
        let body = match kind {
            "classic1k" => Some(Body::Classic(a(0x04, 0x08), Classic::new(&uid, 0x08, m))),
            "classic4k" => Some(Body::Classic(a(0x02, 0x18), Classic::new(&uid, 0x18, m))),
            "type4a" => Type4::new(m).map(|t| Body::FourA(a(0x04, 0x20), t)),
            "type4b" => Type4b::new(&uid, m).map(Body::FourB),
            "felica" => Type3::new(&uid, m).map(Body::Three),
            "iso15693" => Type5::new(&uid, m).map(Body::Five),
            "topaz" => Type1::new(&uid, m).map(Body::One),
            _ => Type2::new(kind, &uid, m).map(|t| Body::Two(a(0x04, 0x00), t)),
        };
        let body = body.ok_or(format!("that is more than a tag of kind {kind} can say"))?;
        Ok(Tag { kind, uid, body })
    }

    /// The field is gone: whatever it was doing, it forgets.
    pub fn unpowered(&mut self) {
        match &mut self.body {
            Body::Two(a, t) => (a.reset(), t.reset()).1,
            Body::Classic(a, t) => (a.reset(), t.reset()).1,
            Body::FourA(a, t) => (a.reset(), t.reset()).1,
            Body::FourB(t) => t.reset(),
            Body::One(t) => t.reset(),
            Body::Three(_) => {}
            Body::Five(t) => t.reset(),
        }
    }

    /// A reader's frame, and what it answers.
    pub fn hear(&mut self, f: &Frame) -> Option<Answer> {
        if f.bytes.is_empty() && !f.slot {
            return None;
        }
        match &mut self.body {
            Body::Two(a, t) => match a.hear(f) {
                Heard::Done(x) => x,
                Heard::Data(d) => t.hear(a, f, &d),
                Heard::Broken => t.broken(a, f),
            },
            Body::Classic(a, t) => t.hear(a, f),
            Body::FourA(a, t) => match a.hear(f) {
                Heard::Done(x) => {
                    t.reset();
                    x
                }
                Heard::Data(d) => t.hear(a, f, &d),
                Heard::Broken => None,
            },
            Body::FourB(t) => t.hear(f),
            Body::One(t) => t.hear(f),
            Body::Three(t) => t.hear(f),
            Body::Five(t) => t.hear(f),
        }
    }

    /// What it says now, text or a link: an app may have written it.
    pub fn says(&self) -> Option<String> {
        let m = match &self.body {
            Body::Two(_, t) => t.message(),
            Body::Classic(_, t) => t.message(),
            Body::FourA(_, t) => t.message(),
            Body::FourB(t) => t.message(),
            Body::One(t) => t.message(),
            Body::Three(t) => t.message(),
            Body::Five(t) => t.message(),
        };
        m.and_then(|m| ndef::says(&m))
    }
}

/// Raw bits of ISO 14443-A as they are on the air, parity among them, as a
/// frame: eight bits and their parity, over and over.
pub(super) fn from_air(bits: &[bool]) -> Frame {
    let mut f = Frame::new(Tech::A, vec![]);
    for nine in bits.chunks(9) {
        f.bytes.push(nine.iter().take(8).enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i));
        match nine.get(8) {
            Some(p) => f.parity.push(*p),
            None => f.last = (nine.len() % 8) as u8,
        }
        if nine.len() == 8 {
            // A whole byte whose parity was not sent: none is taken as wrong.
            let b = *f.bytes.last().expect("just put");
            f.parity.push(!odd(b));
        }
    }
    f
}

/// The other way round.
pub(super) fn to_air(f: &Frame) -> Vec<bool> {
    let mut bits = vec![];
    for (i, b) in f.bytes.iter().enumerate() {
        let end = i + 1 == f.bytes.len();
        let from = if i == 0 { f.first } else { 0 };
        let to = if end && f.last > 0 { f.last } else { 8 };
        bits.extend((from..to).map(|k| b >> k & 1 == 1));
        if to == 8 {
            bits.push(f.parity.get(i).copied().unwrap_or_else(|| odd(*b)));
        }
    }
    bits
}
