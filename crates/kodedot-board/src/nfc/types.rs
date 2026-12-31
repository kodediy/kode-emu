//! Types 1 (Topaz), 3 (FeliCa Lite) and 5 (ISO 15693): the ones that are not
//! ISO 14443's, each with its own way to be found, read and written.

use super::air::{Answer, Frame, Tech, FDT_A, FDT_A_ZERO};
use super::ndef;
use super::tag::fdt;

/// A Topaz 96: fifteen blocks of eight bytes, a frame of the air for each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type1 {
    uid: [u8; 4],
    memory: Vec<u8>,
    awake: bool,
}

const TOPAZ: [u8; 2] = [0x11, 0x48];

impl Type1 {
    pub fn new(uid: &[u8], message: Option<&[u8]>) -> Option<Type1> {
        let uid: [u8; 4] = uid.try_into().ok()?;
        let mut memory = vec![0; 120];
        memory[..4].copy_from_slice(&uid);
        // Blocks 13 and up are the chip's own.
        memory[8..12].copy_from_slice(&[0xE1, 0x10, 0x0E, 0x00]);
        let area = ndef::tlv(message.unwrap_or(&[]));
        memory.get_mut(12..104)?.get_mut(..area.len())?.copy_from_slice(&area);
        memory[104..112].copy_from_slice(&[0x55, 0x55, 0xAA, 0xAA, 0x12, 0x49, 0x06, 0x00]);
        memory[112..].copy_from_slice(&[0x01, 0xE0, 0, 0, 0, 0, 0, 0]);
        Some(Type1 { uid, memory, awake: false })
    }

    pub fn reset(&mut self) {
        self.awake = false;
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        ndef::from_tlv(&self.memory[12..104]).map(<[u8]>::to_vec)
    }

    pub fn hear(&mut self, f: &Frame) -> Option<Answer> {
        if f.tech == Tech::A {
            if f.last == 7 && f.bytes.len() == 1 && matches!(f.bytes[0], 0x26 | 0x52) {
                self.awake = true;
                return Some(Answer { after: fdt(f), frame: Frame::new(Tech::A, vec![0x00, 0x0C]) });
            }
            return None;
        }
        let d = (self.awake && f.tech == Tech::Topaz).then(|| Tech::Topaz.checked(&f.bytes)).flatten()?;
        let [command, at, data, ref id @ ..] = *d else { return None };
        let after = if f.bytes.last()? & 0x80 != 0 { FDT_A } else { FDT_A_ZERO };
        let say = |b: &[u8], after| Some(Answer { after, frame: Frame::new(Tech::A, Tech::Topaz.with_crc(b)) });
        if command == 0x78 {
            return say(&[&TOPAZ[..], &self.uid].concat(), after);
        }
        if id != self.uid {
            return None;
        }
        let i = usize::from(at);
        match command {
            0x00 => say(&[&TOPAZ[..], &self.memory].concat(), after),
            0x01 if i < 120 => say(&[at, self.memory[i]], after),
            0x53 | 0x1A if (8..104).contains(&i) || (112..114).contains(&i) => {
                let locked = u16::from_le_bytes([self.memory[112], self.memory[113]]) >> (i / 8) & 1 == 1;
                if !locked || i >= 112 {
                    // One erases first; the other only sets.
                    let was = if command == 0x53 && i < 112 { 0 } else { self.memory[i] };
                    self.memory[i] = was | data;
                }
                // Some 5.2 ms with the erasing, 2.6 without.
                say(&[at, self.memory[i]], if command == 0x53 { 70_000 } else { 36_000 })
            }
            _ => None,
        }
    }
}

/// A FeliCa Lite-S in NDEF: fourteen blocks of sixteen bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type3 {
    idm: [u8; 8],
    blocks: Vec<[u8; 16]>,
}

const PMM: [u8; 8] = [0x00, 0xF1, 0x00, 0x00, 0x00, 0x01, 0x43, 0x00];

impl Type3 {
    pub fn new(idm: &[u8], message: Option<&[u8]>) -> Option<Type3> {
        let m = message.unwrap_or(&[]);
        let mut blocks = vec![[0u8; 16]; 14];
        if m.len() > 13 * 16 {
            return None;
        }
        // Version 1.0, four blocks a read, one a write, thirteen of them.
        let n = (m.len() as u32).to_be_bytes();
        let mut head = [0x10, 4, 1, 0, 13, 0, 0, 0, 0, 0, 1, n[1], n[2], n[3], 0, 0];
        let sum: u16 = head[..14].iter().map(|b| u16::from(*b)).sum();
        head[14..].copy_from_slice(&sum.to_be_bytes());
        blocks[0] = head;
        for (b, piece) in blocks[1..].iter_mut().zip(m.chunks(16)) {
            b[..piece.len()].copy_from_slice(piece);
        }
        Some(Type3 { idm: idm.try_into().ok()?, blocks })
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        let h = self.blocks[0];
        let n = u32::from_be_bytes([0, h[11], h[12], h[13]]) as usize;
        self.blocks[1..].concat().get(..n).map(<[u8]>::to_vec)
    }

    pub fn hear(&mut self, f: &Frame) -> Option<Answer> {
        let d = (f.tech == Tech::F).then(|| Tech::F.checked(&f.bytes)).flatten()?;
        let (&len, d) = d.split_first()?;
        if usize::from(len) != d.len() + 1 {
            return None;
        }
        let say = |after: u64, code: u8, body: &[u8]| {
            let all = [&[2 + body.len() as u8, code], body].concat();
            Some(Answer { after, frame: Frame::crc(Tech::F, &all).at(f.rate) })
        };
        if let [0x00, s0, s1, asks, slots] = *d {
            // It has the system of NDEF and FeliCa Lite's own.
            let is = |s: [u8; 2]| (s0 == 0xFF || s0 == s[0]) && (s1 == 0xFF || s1 == s[1]);
            let system = [[0x12, 0xFC], [0x88, 0xB4]].into_iter().find(|s| is(*s))?;
            let mut body = [self.idm, PMM].concat();
            if asks == 1 {
                body.extend(system);
            }
            // 2.417 ms to the first slot, and 1.208 to each of the next.
            let slot = self.idm.iter().fold(0u8, |a, b| a.wrapping_mul(31) ^ b) & slots;
            return say(32_768 + 16_384 * u64::from(slot), 0x01, &body);
        }
        if d.get(1..9)? != self.idm {
            return None;
        }
        let writes = d[0] == 0x08;
        if d[0] != 0x06 && !writes {
            return None;
        }
        let refused = |s1: u8, s2: u8| [&self.idm[..], &[s1, s2]].concat();
        let answers = d[0] + 1;
        let body = &d[9..];
        let (services, body) = body.split_first()?;
        let codes = body.get(..2 * usize::from(*services))?;
        // One service: read only (000B) or read and write (0009).
        let good = *services == 1 && (codes == [0x0B, 0x00] && !writes || codes == [0x09, 0x00]);
        if !good {
            return say(8_192, answers, &refused(0xFF, 0xA6));
        }
        let (count, list) = body[codes.len()..].split_first()?;
        let mut asked = vec![];
        let mut at = 0;
        for _ in 0..*count {
            let head = *list.get(at)?;
            let short = head & 0x80 != 0;
            let n = if short {
                usize::from(*list.get(at + 1)?)
            } else {
                usize::from(u16::from_le_bytes([*list.get(at + 1)?, *list.get(at + 2)?]))
            };
            at += if short { 2 } else { 3 };
            asked.push(n);
        }
        if asked.is_empty() || asked.len() > if writes { 1 } else { 4 } {
            return say(8_192, answers, &refused(0xFF, 0xA2));
        }
        if asked.iter().any(|b| *b >= self.blocks.len()) {
            return say(8_192, answers, &refused(0x01, 0xA8));
        }
        if writes {
            self.blocks[asked[0]] = list.get(at..at + 16)?.try_into().ok()?;
            return say(40_000, answers, &refused(0, 0));
        }
        let mut body = refused(0, 0);
        body.push(*count);
        body.extend(asked.iter().flat_map(|b| self.blocks[*b]));
        say(8_192, answers, &body)
    }
}

/// An ISO 15693 tag as NXP's ICODE SLIX: 28 blocks of four bytes, and NDEF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type5 {
    /// As it goes on the air, its last byte first.
    uid: [u8; 8],
    blocks: Vec<[u8; 4]>,
    locked: u32,
    afi: u8,
    dsfid: u8,
    state: State5,
    /// In an inventory of sixteen: its slot, less those that went by, and the
    /// rate it was asked to answer at.
    slot: Option<(u8, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State5 {
    Ready,
    Selected,
    Quiet,
}

impl Type5 {
    pub fn new(uid: &[u8], message: Option<&[u8]>) -> Option<Type5> {
        let mut uid: [u8; 8] = uid.try_into().ok()?;
        uid.reverse();
        let mut blocks = vec![[0u8; 4]; 28];
        // NDEF 1.0, free to read and to write, 13 * 8 bytes, several blocks a read.
        blocks[0] = [0xE1, 0x40, 0x0D, 0x01];
        let area = ndef::tlv(message.unwrap_or(&[]));
        if area.len() > 13 * 8 {
            return None;
        }
        for (b, piece) in blocks[1..].iter_mut().zip(area.chunks(4)) {
            b[..piece.len()].copy_from_slice(piece);
        }
        Some(Type5 { uid, blocks, locked: 0, afi: 0, dsfid: 0, state: State5::Ready, slot: None })
    }

    pub fn reset(&mut self) {
        (self.state, self.slot) = (State5::Ready, None);
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        ndef::from_tlv(&self.blocks[1..].concat()).map(<[u8]>::to_vec)
    }

    fn found(&mut self, rate: u8) -> Option<Answer> {
        self.slot = None;
        let frame = Frame::crc(Tech::V, &[&[0x00, self.dsfid], &self.uid[..]].concat());
        Some(Answer { after: 4352, frame: frame.at(rate) })
    }

    pub fn hear(&mut self, f: &Frame) -> Option<Answer> {
        if f.tech != Tech::V {
            return None;
        }
        if f.slot {
            // The end of a slot of the inventory: whose turn is it now?
            let (slot, rate) = self.slot?;
            self.slot = Some((slot - 1, rate));
            return if slot == 1 { self.found(rate) } else { None };
        }
        let d = Tech::V.checked(&f.bytes)?;
        let [flags, command, ref rest @ ..] = *d else { return None };
        // One subcarrier or two, as the reader asks; and the slow rate or the fast.
        let rate = u8::from(flags & 0x02 == 0);
        // t1: 320.9 us.
        let say = |after: u64, b: &[u8]| Some(Answer { after, frame: Frame::crc(Tech::V, b).at(rate) });
        if flags & 0x04 != 0 {
            let rest = if flags & 0x10 != 0 {
                let (afi, r) = rest.split_first()?;
                if *afi != 0 && *afi != self.afi {
                    return None;
                }
                r
            } else {
                rest
            };
            let (&bits, mask) = rest.split_first()?;
            if command != 0x01 || self.state == State5::Quiet || bits > 64 {
                return None;
            }
            let bit = |b: &[u8], i: usize| b.get(i / 8).map(|v| v >> (i % 8) & 1);
            if (0..usize::from(bits)).any(|i| bit(mask, i) != bit(&self.uid, i)) {
                return None;
            }
            if flags & 0x20 != 0 {
                return self.found(rate);
            }
            let slot = (0..4).fold(0, |v, i| v | bit(&self.uid, usize::from(bits) + i).unwrap_or(0) << i);
            if slot == 0 {
                return self.found(rate);
            }
            self.slot = Some((slot, rate));
            return None;
        }
        // A command for whoever has this number, the selected one, or all.
        self.slot = None;
        let (addressed, rest) = (flags & 0x20 != 0, rest);
        // NXP's own carry the maker's code first.
        let rest = if command >= 0xA0 { rest.split_first().filter(|(m, _)| **m == 0x04)?.1 } else { rest };
        let mine = addressed && rest.get(..8)? == self.uid;
        if addressed && !mine {
            if command == 0x25 && self.state == State5::Selected {
                self.state = State5::Ready;
            }
            return None;
        }
        if !addressed && (flags & 0x10 != 0 && self.state != State5::Selected || self.state == State5::Quiet) {
            return None;
        }
        let args = if addressed { &rest[8..] } else { rest };
        let options = flags & 0x40 != 0;
        const T1: u64 = 4352;
        // Writes: the rest of 4 ms.
        const WRITING: u64 = 54_000;
        let no = |code: u8| say(T1, &[0x01, code]);
        let n = self.blocks.len();
        let secure = |b: usize| (self.locked >> b & 1) as u8;
        match (command, args) {
            (0x02, []) if addressed => {
                self.state = State5::Quiet;
                None
            }
            (0x25, []) if addressed => {
                self.state = State5::Selected;
                say(T1, &[0])
            }
            (0x26, []) => {
                self.state = State5::Ready;
                say(T1, &[0])
            }
            (0x20 | 0x23, [from, more @ ..]) if more.len() == usize::from(command == 0x23) => {
                let from = usize::from(*from);
                let to = from + more.first().map_or(1, |m| usize::from(*m) + 1);
                if to > n {
                    return no(0x10);
                }
                let mut said = vec![0];
                for (b, block) in self.blocks.iter().enumerate().take(to).skip(from) {
                    if options {
                        said.push(secure(b));
                    }
                    said.extend(block);
                }
                say(T1, &said)
            }
            (0x21, [b, w, x, y, z]) => {
                let b = usize::from(*b);
                if b >= n {
                    return no(0x10);
                }
                if secure(b) != 0 {
                    return no(0x12);
                }
                self.blocks[b] = [*w, *x, *y, *z];
                say(WRITING, &[0])
            }
            (0x22, [b]) => {
                let b = usize::from(*b);
                if b >= n {
                    return no(0x10);
                }
                if secure(b) != 0 {
                    return no(0x11);
                }
                self.locked |= 1 << b;
                say(WRITING, &[0])
            }
            (0x27, [v]) => {
                self.afi = *v;
                say(WRITING, &[0])
            }
            (0x29, [v]) => {
                self.dsfid = *v;
                say(WRITING, &[0])
            }
            (0x2B, []) => {
                let mut said = vec![0, 0x0F];
                said.extend(self.uid);
                said.extend([self.dsfid, self.afi, n as u8 - 1, 3, 0x01]);
                say(T1, &said)
            }
            (0x2C, [from, more]) => {
                let (from, to) = (usize::from(*from), usize::from(*from) + usize::from(*more) + 1);
                if to > n {
                    return no(0x10);
                }
                let said: Vec<u8> = std::iter::once(0).chain((from..to).map(secure)).collect();
                say(T1, &said)
            }
            _ if addressed => no(0x01),
            _ => None,
        }
    }
}
