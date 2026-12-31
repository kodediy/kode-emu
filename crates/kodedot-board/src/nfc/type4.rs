//! Type 4 tags, over ISO 14443-A and B: the block protocol of ISO 14443-4, and
//! the NFC Forum's application with its two files.

use super::air::{Answer, Frame, Tech};
use super::tag::{answer_a, LayerA};

/// The answer to select: 256-byte frames, 106 kbit/s both ways, some 39 ms to answer.
const ATS: [u8; 5] = [0x05, 0x78, 0x80, 0x70, 0x00];
/// The most it says in a block, whatever the reader takes: its frame, less
/// the block's first byte and its CRC.
const FRAME: usize = 256 - 3;
/// Reader frames by FSDI.
const FSD: [usize; 9] = [16, 24, 32, 40, 48, 64, 96, 128, 256];
const NDEF_MOST: usize = 2048;

/// ISO 14443-4, from the card's side.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Blocks {
    number: u8,
    /// What it has said last, for a reader that did not hear it.
    last: Vec<u8>,
    /// What came in so far in a chain, and what is left to say.
    coming: Vec<u8>,
    going: Vec<u8>,
    most: usize,
}

enum Next {
    Say(Vec<u8>),
    Bye,
    Nothing,
}

impl Blocks {
    fn new(fsdi: u8) -> Blocks {
        let fsd = FSD[usize::from(fsdi).min(8)];
        Blocks { number: 1, last: vec![], coming: vec![], going: vec![], most: (fsd - 3).min(FRAME) }
    }

    /// One block; @app answers a whole command.
    fn hear(&mut self, d: &[u8], app: &mut App) -> Next {
        let Some((&pcb, inf)) = d.split_first() else { return Next::Nothing };
        match pcb >> 6 {
            // An I-block: the card's number is turned over by each.
            0 if pcb & 0x22 == 0x02 && pcb & 0x0C == 0 => {
                self.number ^= 1;
                self.coming.extend_from_slice(inf);
                if pcb & 0x10 != 0 {
                    return self.say(vec![0xA2 | self.number]);
                }
                self.going = app.command(&std::mem::take(&mut self.coming));
                self.piece()
            }
            2 if pcb & 0x26 == 0x22 && pcb & 0x08 == 0 => {
                if pcb & 1 == self.number {
                    return Next::Say(self.last.clone());
                }
                if pcb & 0x10 != 0 {
                    // A NAK of another number asks whether it is still there.
                    return Next::Say(vec![0xA2 | self.number]);
                }
                self.number ^= 1;
                if self.going.is_empty() {
                    Next::Nothing
                } else {
                    self.piece()
                }
            }
            3 if pcb & 0x37 == 0x02 => Next::Bye,
            _ => Next::Nothing,
        }
    }

    fn piece(&mut self) -> Next {
        let n = self.going.len().min(self.most);
        let rest = self.going.split_off(n);
        let piece = std::mem::replace(&mut self.going, rest);
        let chained = if self.going.is_empty() { 0 } else { 0x10 };
        self.say([&[0x02 | chained | self.number], &piece[..]].concat())
    }

    fn say(&mut self, block: Vec<u8>) -> Next {
        self.last = block;
        Next::Say(self.last.clone())
    }
}

/// The NFC Forum's application, its capability container and its message.
#[derive(Debug, Clone, PartialEq, Eq)]
struct App {
    cc: Vec<u8>,
    file: Vec<u8>,
    chosen: bool,
    /// 0, none; 1, the capability container; 2, the message.
    open: u8,
}

impl App {
    fn new(message: Option<&[u8]>) -> Option<App> {
        let m = message.unwrap_or(&[]);
        if m.len() + 2 > NDEF_MOST {
            return None;
        }
        let mut file = [&(m.len() as u16).to_be_bytes()[..], m].concat();
        file.resize(NDEF_MOST, 0);
        let size = (NDEF_MOST as u16).to_be_bytes();
        // Version 2.0, 246 bytes at a time each way, free to read and to write.
        let cc =
            vec![0, 15, 0x20, 0, 0xF6, 0, 0xF6, 0x04, 0x06, 0xE1, 0x04, size[0], size[1], 0, 0];
        Some(App { cc, file, chosen: false, open: 0 })
    }

    fn close(&mut self) {
        (self.chosen, self.open) = (false, 0);
    }

    fn message(&self) -> Option<Vec<u8>> {
        let n = usize::from(u16::from_be_bytes([self.file[0], self.file[1]]));
        self.file.get(2..2 + n).map(<[u8]>::to_vec)
    }

    fn command(&mut self, c: &[u8]) -> Vec<u8> {
        let sw = |v: u16| v.to_be_bytes().to_vec();
        let [class, ins, p1, p2, ref rest @ ..] = *c else { return sw(0x6700) };
        if class != 0 {
            return sw(0x6E00);
        }
        let data = rest.split_first().map_or(&[][..], |(n, d)| &d[..d.len().min(usize::from(*n))]);
        let at = usize::from(u16::from_be_bytes([p1, p2]));
        match ins {
            0xA4 if p1 == 4 => {
                self.close();
                self.chosen = data == [0xD2, 0x76, 0x00, 0x00, 0x85, 0x01, 0x01];
                sw(if self.chosen { 0x9000 } else { 0x6A82 })
            }
            0xA4 if p1 == 0 && self.chosen => match data {
                [0xE1, f @ (3 | 4)] => {
                    self.open = f - 2;
                    sw(0x9000)
                }
                _ => sw(0x6A82),
            },
            0xB0 if self.open > 0 => {
                let f = if self.open == 1 { &self.cc } else { &self.file };
                let n = match rest {
                    [] | [0] => 256,
                    [n, ..] => usize::from(*n),
                };
                match f.get(at..) {
                    Some(from) if at < f.len() => [&from[..n.min(from.len())], &sw(0x9000)[..]].concat(),
                    _ => sw(0x6B00),
                }
            }
            0xD6 if self.open == 2 => match self.file.get_mut(at..at + data.len()) {
                Some(to) => {
                    to.copy_from_slice(data);
                    sw(0x9000)
                }
                None => sw(0x6B00),
            },
            0xB0 | 0xD6 => sw(0x6985),
            0xA4 => sw(0x6A86),
            _ => sw(0x6D00),
        }
    }
}

/// Type 4 over ISO 14443-A, once selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type4 {
    app: App,
    blocks: Option<Blocks>,
}

impl Type4 {
    pub fn new(message: Option<&[u8]>) -> Option<Type4> {
        Some(Type4 { app: App::new(message)?, blocks: None })
    }

    pub fn reset(&mut self) {
        self.blocks = None;
        self.app.close();
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        self.app.message()
    }

    pub fn hear(&mut self, a: &mut LayerA, f: &Frame, d: &[u8]) -> Option<Answer> {
        // Some 0.3 ms of work for each block.
        let say = |b: &[u8]| answer_a(f, 32, Frame::crc(Tech::A, b));
        let Some(blocks) = &mut self.blocks else {
            return match d {
                [0xE0, param] => {
                    self.blocks = Some(Blocks::new(param >> 4));
                    say(&ATS)
                }
                _ => {
                    a.leave(false);
                    None
                }
            };
        };
        if let [pps @ 0xD0..=0xDF, 0x11, 0x00] | [pps @ 0xD0..=0xDF, 0x01] = d {
            return say(&[*pps]);
        }
        match blocks.hear(d, &mut self.app) {
            Next::Say(b) => say(&b),
            Next::Nothing => None,
            Next::Bye => {
                self.reset();
                a.leave(true);
                say(&[0xC2])
            }
        }
    }
}

/// Type 4 over ISO 14443-B, with its own way to be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type4b {
    pupi: [u8; 4],
    app: App,
    state: StateB,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StateB {
    Idle,
    /// It waits for this slot to be called.
    Slot(u8),
    Ready,
    Halt,
    Active(Blocks),
}

impl Type4b {
    pub fn new(uid: &[u8], message: Option<&[u8]>) -> Option<Type4b> {
        Some(Type4b { pupi: uid.try_into().ok()?, app: App::new(message)?, state: StateB::Idle })
    }

    pub fn reset(&mut self) {
        self.state = StateB::Idle;
        self.app.close();
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        self.app.message()
    }

    pub fn hear(&mut self, f: &Frame) -> Option<Answer> {
        let d = (f.tech == Tech::B).then(|| Tech::B.checked(&f.bytes)).flatten()?;
        // TR0 and TR1: from the end of the question to the start of the frame.
        let say = |b: &[u8]| Some(Answer { after: 2816, frame: Frame::crc(Tech::B, b) });
        if let StateB::Active(blocks) = &mut self.state {
            return match blocks.hear(d, &mut self.app) {
                Next::Say(b) => say(&b),
                Next::Nothing => None,
                Next::Bye => {
                    self.app.close();
                    self.state = StateB::Halt;
                    say(&[0xC2])
                }
            };
        }
        let p = self.pupi;
        // Its application data, and its protocol: 256-byte frames, ISO 14443-4.
        let atqb = [0x50, p[0], p[1], p[2], p[3], 0, 0, 0, 0, 0x00, 0x81, 0x71];
        match *d {
            [0x05, afi, param] => {
                let wake = param & 0x08 != 0;
                if (self.state == StateB::Halt && !wake) || afi != 0 {
                    return None;
                }
                let slots = 1u8 << (param & 7).min(4);
                // Drawn from its number: two cards seldom take the same.
                let slot = p.iter().fold(0u8, |a, b| a.wrapping_mul(31) ^ b) % slots;
                self.state = if slot == 0 { StateB::Ready } else { StateB::Slot(slot) };
                (slot == 0).then(|| say(&atqb)).flatten()
            }
            [marker] if marker & 0xF == 5 && self.state == StateB::Slot(marker >> 4) => {
                self.state = StateB::Ready;
                say(&atqb)
            }
            [0x1D, a, b, c, d, _, param2, _, ref inf @ ..] if [a, b, c, d] == p && self.state == StateB::Ready => {
                let _ = inf;
                self.state = StateB::Active(Blocks::new(param2 & 0xF));
                say(&[0x00])
            }
            [0x50, a, b, c, d] if [a, b, c, d] == p => {
                self.state = StateB::Halt;
                say(&[0x00])
            }
            _ => None,
        }
    }
}

