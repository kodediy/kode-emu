//! MIFARE Classic, 1K and 4K: its sectors, behind two keys each and
//! enciphered with Crypto1 on the air, and what its access bits allow.

use super::air::{odd, Answer, Frame, Tech};
use super::crypto1::{successor, Crypto1};
use super::ndef;
use super::tag::{answer_a, Heard, LayerA, ACK};

const NAK: u8 = 0x4;
const NAK_CRC: u8 = 0x5;
/// 4 ms to write a block, in bits of time.
const WRITING: u64 = 424;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    Nothing,
    /// The nonce is out: this comes back if the reader has the key.
    Proving {
        sector: usize,
        key_b: bool,
        nonce: [u8; 4],
    },
    /// The block that waits for its sixteen bytes.
    Writing(usize),
    /// The operation (its command) and the block it takes a value from.
    Counting(u8, usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Classic {
    blocks: Vec<[u8; 16]>,
    cipher: Option<Crypto1>,
    /// The sector it is open at, and whether with key B.
    open: Option<(usize, bool)>,
    doing: Doing,
    value: Option<([u8; 4], u8)>,
    nonce: [u8; 4],
}

fn sector_of(block: usize) -> usize {
    if block < 128 {
        block / 4
    } else {
        32 + (block - 128) / 16
    }
}

fn trailer_of(sector: usize) -> usize {
    if sector < 32 {
        sector * 4 + 3
    } else {
        128 + (sector - 32) * 16 + 15
    }
}

/// Its blocks before the trailer.
fn data_of(sector: usize) -> std::ops::Range<usize> {
    let end = trailer_of(sector);
    end - if sector < 32 { 3 } else { 15 }..end
}

/// The value a block keeps, if it is one: three times over, and its address four.
fn value_of(b: &[u8; 16]) -> Option<([u8; 4], u8)> {
    let v = [b[0], b[1], b[2], b[3]];
    let good = b[4..8] == v.map(|x| !x) && b[8..12] == v && b[12] == b[14] && b[13] == b[15] && b[12] == !b[13];
    good.then_some((v, b[12]))
}

impl Classic {
    pub fn new(uid: &[u8], sak: u8, message: Option<&[u8]>) -> Classic {
        let mut blocks = vec![[0u8; 16]; if sak == 0x18 { 256 } else { 64 }];
        blocks[0][..uid.len()].copy_from_slice(uid);
        if uid.len() == 4 {
            blocks[0][4] = uid.iter().fold(0, |a, b| a ^ b);
            blocks[0][5] = sak;
        }
        let trailer = |a: [u8; 6], access: [u8; 4]| {
            let mut t = [0xFF; 16];
            t[..6].copy_from_slice(&a);
            t[6..10].copy_from_slice(&access);
            t
        };
        let sectors = sector_of(blocks.len() - 1) + 1;
        for s in 0..sectors {
            blocks[trailer_of(s)] = trailer([0xFF; 6], [0xFF, 0x07, 0x80, 0x69]);
        }
        let mut card = Classic {
            blocks,
            cipher: None,
            open: None,
            doing: Doing::Nothing,
            value: None,
            nonce: [0x01, 0x20, 0x01, 0x45],
        };
        if let Some(m) = message {
            card.say(m, &trailer);
        }
        card
    }

    /// A message as the NFC Forum's application note for these cards has it:
    /// a directory in sector 0 (and 16), and the message in the ones after.
    fn say(&mut self, message: &[u8], trailer: &dyn Fn([u8; 6], [u8; 4]) -> [u8; 16]) {
        let area = ndef::tlv(message);
        let mut from = area.chunks(16).peekable();
        let sectors = sector_of(self.blocks.len() - 1) + 1;
        let mut used = vec![];
        for s in (1..sectors).filter(|s| *s != 16) {
            if from.peek().is_none() {
                break;
            }
            for b in data_of(s) {
                if let Some(piece) = from.next() {
                    self.blocks[b][..piece.len()].copy_from_slice(piece);
                }
            }
            self.blocks[trailer_of(s)] = trailer([0xD3, 0xF7, 0xD3, 0xF7, 0xD3, 0xF7], [0x7F, 0x07, 0x88, 0x40]);
            used.push(s);
        }
        let mut mad = [0u8; 31];
        mad[0] = 1;
        for s in used.iter().filter(|s| **s < 16) {
            (mad[2 * s - 1], mad[2 * s]) = (0x03, 0xE1);
        }
        let crc = mad
            .iter()
            .fold(0xC7u8, |c, b| (0..8).fold(c ^ b, |c, _| if c & 0x80 != 0 { (c << 1) ^ 0x1D } else { c << 1 }));
        self.blocks[1][0] = crc;
        self.blocks[1][1..].copy_from_slice(&mad[..15]);
        self.blocks[2].copy_from_slice(&mad[15..]);
        self.blocks[3] = trailer([0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5], [0x78, 0x77, 0x88, 0xC1]);
    }

    pub fn reset(&mut self) {
        (self.cipher, self.open, self.doing, self.value) = (None, None, Doing::Nothing, None);
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        let sectors = sector_of(self.blocks.len() - 1) + 1;
        let area: Vec<u8> = (1..sectors).filter(|s| *s != 16).flat_map(|s| self.blocks[data_of(s)].concat()).collect();
        ndef::from_tlv(&area).map(<[u8]>::to_vec)
    }

    /// The three access bits of a block, C1 the highest; None when its
    /// trailer's are not consistent, which locks the sector for good.
    fn access(&self, block: usize) -> Option<u8> {
        let s = sector_of(block);
        let end = trailer_of(s);
        let [_, _, _, _, _, _, a, b, c, ..] = self.blocks[end];
        let (c1, c2, c3) = (b >> 4, c & 0xF, c >> 4);
        if (a & 0xF, a >> 4, b & 0xF) != (!c1 & 0xF, !c2 & 0xF, !c3 & 0xF) {
            return None;
        }
        let group = if s < 32 { block + 3 - end } else { (block + 15 - end) / 5 };
        Some((c1 >> group & 1) << 2 | (c2 >> group & 1) << 1 | c3 >> group & 1)
    }

    /// Whether key B can be read: then it opens nothing.
    fn b_shows(&self, sector: usize) -> bool {
        matches!(self.access(trailer_of(sector)), Some(0..=2))
    }

    /// Whether @what (r, w, i: up, d: down and the rest) is allowed there now.
    fn may(&self, block: usize, what: u8) -> bool {
        let Some((sector, b)) = self.open else { return false };
        if block >= self.blocks.len() || sector_of(block) != sector || (b && self.b_shows(sector)) {
            return false;
        }
        let Some(bits) = self.access(block) else { return false };
        match (what, bits) {
            (_, 0) => true,
            (b'r', 3 | 5) => b,
            (b'r', 7) => false,
            (b'r', _) => true,
            (b'w', 3 | 4 | 6) => b,
            (b'i', 6) => b,
            (b'd', 1 | 6) => true,
            _ => false,
        }
    }

    fn read(&self, block: usize) -> Option<[u8; 16]> {
        let (sector, b) = self.open?;
        if block < self.blocks.len() && block == trailer_of(sector) {
            let bits = self.access(block)?;
            let mut t = self.blocks[block];
            t[..6].fill(0);
            // The access bits: with either key, but with A alone where B shows.
            if b && self.b_shows(sector) {
                return None;
            }
            if bits > 2 {
                t[10..].fill(0);
            }
            return Some(t);
        }
        self.may(block, b'r').then(|| self.blocks[block])
    }

    fn write(&mut self, block: usize, d: [u8; 16]) {
        let (sector, b) = self.open.expect("asked before it was let");
        if block != trailer_of(sector) {
            self.blocks[block] = d;
            return;
        }
        let bits = self.access(block).unwrap_or(7);
        let keys = matches!((bits, b), (0 | 1, false) | (3 | 4, true));
        let access = matches!((bits, b), (1, false) | (3 | 5, true));
        let t = &mut self.blocks[block];
        if keys {
            t[..6].copy_from_slice(&d[..6]);
            t[10..].copy_from_slice(&d[10..]);
        }
        if access {
            t[6..10].copy_from_slice(&d[6..10]);
        }
    }

    fn may_write(&self, block: usize) -> bool {
        match self.open {
            Some((sector, b)) if block < self.blocks.len() && block == trailer_of(sector) => {
                !(b && self.b_shows(sector))
                    && matches!((self.access(block), b), (Some(0 | 1), false) | (Some(3..=5), true))
            }
            _ => block != 0 && self.may(block, b'w'),
        }
    }

    /// Whole bytes, enciphered once it is open.
    fn say_bytes(&mut self, f: &Frame, bytes: &[u8]) -> Option<Answer> {
        let mut out = Frame::new(Tech::A, bytes.to_vec());
        if let Some(c) = &mut self.cipher {
            (out.bytes, out.parity) = (vec![], vec![]);
            for b in bytes {
                out.bytes.push(b ^ c.byte(0));
                out.parity.push(odd(*b) ^ c.peek());
            }
        }
        answer_a(f, 0, out)
    }

    fn say_four(&mut self, f: &Frame, work: u64, v: u8) -> Option<Answer> {
        let v = match &mut self.cipher {
            Some(c) => (0..4).fold(0, |x, i| x | u8::from((v >> i & 1 == 1) ^ c.bit(false)) << i),
            None => v,
        };
        answer_a(f, work, Frame::short(4, v))
    }

    fn no(&mut self, a: &mut LayerA, f: &Frame, why: u8) -> Option<Answer> {
        let said = self.say_four(f, 0, why);
        self.reset();
        a.leave(false);
        said
    }

    fn silent(&mut self, a: &mut LayerA) -> Option<Answer> {
        self.reset();
        a.leave(false);
        None
    }

    pub fn hear(&mut self, a: &mut LayerA, f: &Frame) -> Option<Answer> {
        if let Doing::Proving { sector, key_b, nonce } = self.doing {
            return self.prove(a, f, sector, key_b, nonce);
        }
        let Some(cipher) = &mut self.cipher else {
            return match a.hear(f) {
                Heard::Done(x) => x,
                Heard::Data(d) => match d[..] {
                    [cmd @ (0x60 | 0x61), block] => self.challenge(a, f, cmd == 0x61, block),
                    _ => self.no(a, f, NAK),
                },
                Heard::Broken => self.no(a, f, NAK_CRC),
            };
        };
        if f.last != 0 || f.tech != Tech::A {
            return self.silent(a);
        }
        let (plain, stream) = cipher.over(&f.bytes);
        let sound = plain.iter().zip(&stream).zip(&f.parity).all(|((b, s), p)| odd(*b) ^ s == *p);
        let Some(d) = Tech::A.checked(&plain).filter(|_| sound).map(<[u8]>::to_vec) else {
            return self.no(a, f, NAK_CRC);
        };
        match std::mem::replace(&mut self.doing, Doing::Nothing) {
            Doing::Writing(block) => {
                let Ok(sixteen) = <[u8; 16]>::try_from(&d[..]) else { return self.no(a, f, NAK) };
                self.write(block, sixteen);
                return self.say_four(f, WRITING, ACK);
            }
            Doing::Counting(op, block) => {
                let Ok(by) = <[u8; 4]>::try_from(&d[..]) else { return self.no(a, f, NAK) };
                let Some((v, at)) = value_of(&self.blocks[block]) else { return self.no(a, f, NAK) };
                let (v, by) = (i32::from_le_bytes(v), i32::from_le_bytes(by));
                let v = match op {
                    0xC0 => v.wrapping_sub(by),
                    0xC1 => v.wrapping_add(by),
                    _ => v,
                };
                self.value = Some((v.to_le_bytes(), at));
                // Said by saying nothing: only a no is told here.
                return None;
            }
            _ => {}
        }
        match d[..] {
            [cmd @ (0x60 | 0x61), block] => self.challenge(a, f, cmd == 0x61, block),
            [0x30, block] => match self.read(usize::from(block)) {
                Some(b) => {
                    let said = Tech::A.with_crc(&b);
                    self.say_bytes(f, &said)
                }
                None => self.no(a, f, NAK),
            },
            [0xA0, block] if self.may_write(usize::from(block)) => {
                self.doing = Doing::Writing(usize::from(block));
                self.say_four(f, 0, ACK)
            }
            [op @ (0xC0..=0xC2), block]
                if self.may(usize::from(block), if op == 0xC1 { b'i' } else { b'd' })
                    && value_of(&self.blocks[usize::from(block)]).is_some() =>
            {
                self.doing = Doing::Counting(op, usize::from(block));
                self.say_four(f, 0, ACK)
            }
            [0xB0, block] if self.may(usize::from(block), b'd') && self.value.is_some() => {
                let (v, at) = self.value.expect("just looked at");
                let mut b = [0; 16];
                b[..4].copy_from_slice(&v);
                b[4..8].copy_from_slice(&v.map(|x| !x));
                b[8..12].copy_from_slice(&v);
                b[12..].copy_from_slice(&[at, !at, at, !at]);
                self.blocks[usize::from(block)] = b;
                self.say_four(f, WRITING, ACK)
            }
            [0x50, 0x00] => {
                self.reset();
                a.leave(true);
                None
            }
            _ => self.no(a, f, NAK),
        }
    }

    /// AUTHENT: its nonce, enciphered with the new key when it was open already.
    fn challenge(&mut self, a: &mut LayerA, f: &Frame, key_b: bool, block: u8) -> Option<Answer> {
        let block = usize::from(block);
        if block >= self.blocks.len() {
            return self.no(a, f, NAK);
        }
        let sector = sector_of(block);
        let t = self.blocks[trailer_of(sector)];
        let key: [u8; 6] = if key_b { &t[10..] } else { &t[..6] }.try_into().expect("six of sixteen");
        // Its generator goes on between one card's answer and the next.
        self.nonce = successor(self.nonce, 1009);
        let nonce = self.nonce;
        let nested = self.cipher.is_some();
        let mut c = Crypto1::new(key);
        let uid = &a.uid[a.uid.len() - 4..];
        let mut out = Frame::new(Tech::A, nonce.to_vec());
        for i in 0..4 {
            let stream = c.byte(uid[i] ^ nonce[i]);
            if nested {
                out.bytes[i] ^= stream;
                out.parity[i] ^= c.peek();
            }
        }
        self.cipher = Some(c);
        (self.open, self.value) = (None, None);
        self.doing = Doing::Proving { sector, key_b, nonce };
        answer_a(f, 0, out)
    }

    fn prove(&mut self, a: &mut LayerA, f: &Frame, sector: usize, key_b: bool, nonce: [u8; 4]) -> Option<Answer> {
        self.doing = Doing::Nothing;
        let Some(c) = self.cipher.as_mut().filter(|_| f.bytes.len() == 8 && f.last == 0 && f.tech == Tech::A) else {
            return self.silent(a);
        };
        let mut sound = true;
        let mut said = [0; 4];
        for (i, b) in f.bytes.iter().enumerate() {
            let plain = if i < 4 { c.byte_of_cipher(*b) } else { b ^ c.byte(0) };
            sound &= f.parity.get(i) == Some(&(odd(plain) ^ c.peek()));
            if i >= 4 {
                said[i - 4] = plain;
            }
        }
        if said != successor(nonce, 64) {
            // With every parity right, a real one says a no that gives four
            // bits of its keystream away; else it says nothing.
            return if sound { self.no(a, f, NAK_CRC) } else { self.silent(a) };
        }
        self.open = Some((sector, key_b));
        self.say_bytes(f, &successor(nonce, 96))
    }
}
