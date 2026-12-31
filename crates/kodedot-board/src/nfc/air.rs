//! What crosses the air at 13.56 MHz between a reader and a card: frames, as
//! bytes with their parity where they have one, the CRCs, and how long each
//! takes. Times are in periods of the carrier (1/fc, some 74 ns).

/// ISO/IEC 14443-3 CRC_A (CRC-16/ISO-IEC-14443-3-A), sent low byte first.
pub fn crc_a(data: &[u8]) -> u16 {
    crc_reflected(0x6363, data)
}

/// ISO/IEC 14443-3 CRC_B, and ISO/IEC 15693's: sent low byte first.
pub fn crc_b(data: &[u8]) -> u16 {
    !crc_reflected(0xFFFF, data)
}

/// JIS X 6319-4 (FeliCa), sent high byte first.
pub fn crc_f(data: &[u8]) -> u16 {
    data.iter().fold(0, |crc, b| {
        (0..8).fold(crc ^ (u16::from(*b) << 8), |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 })
    })
}

fn crc_reflected(start: u16, data: &[u8]) -> u16 {
    data.iter().fold(start, |crc, b| {
        let mut b = b ^ (crc as u8);
        b ^= b << 4;
        (crc >> 8) ^ (u16::from(b) << 8) ^ (u16::from(b) << 3) ^ (u16::from(b) >> 4)
    })
}

/// How a frame is on the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tech {
    /// ISO 14443-A.
    A,
    /// ISO 14443-A as Type 1 (Topaz) tags take it: a frame for each byte.
    Topaz,
    /// ISO 14443-B.
    B,
    /// JIS X 6319-4, FeliCa.
    F,
    /// ISO 15693.
    V,
}

impl Tech {
    /// @data with the CRC that its frames end in.
    pub fn with_crc(self, data: &[u8]) -> Vec<u8> {
        let crc = match self {
            Tech::A => crc_a(data).to_le_bytes(),
            Tech::B | Tech::V | Tech::Topaz => crc_b(data).to_le_bytes(),
            Tech::F => crc_f(data).to_be_bytes(),
        };
        [data, &crc].concat()
    }

    /// The data of a frame that ends in its right CRC.
    pub fn checked(self, frame: &[u8]) -> Option<&[u8]> {
        let data = &frame[..frame.len().checked_sub(2)?];
        (self.with_crc(data) == frame).then_some(data)
    }
}

/// The parity bit that makes the ones of a byte and itself odd.
pub fn odd(b: u8) -> bool {
    b.count_ones().is_multiple_of(2)
}

/// One frame. Bits go lowest first in each byte, as they do on the air.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub tech: Tech,
    /// 0: 106 kbit/s, 1: 212, 2: 424, 3: 848. ISO 15693 has its own two: 0,
    /// high; 1, low, four times slower.
    pub rate: u8,
    pub bytes: Vec<u8>,
    /// ISO 14443-A: the parity bit that goes after each whole byte.
    pub parity: Vec<bool>,
    /// The first bit there is of the first byte: an answer to an
    /// anticollision frame begins in the middle of one.
    pub first: u8,
    /// How many bits the last byte has, when it is not whole; else 0.
    pub last: u8,
    /// ISO 15693's end of frame alone: the next slot of an inventory.
    pub slot: bool,
}

impl Frame {
    /// Whole bytes at the lowest rate, with their right parity.
    pub fn new(tech: Tech, bytes: Vec<u8>) -> Frame {
        let parity = if tech == Tech::A { bytes.iter().map(|b| odd(*b)).collect() } else { vec![] };
        Frame { tech, rate: 0, bytes, parity, first: 0, last: 0, slot: false }
    }

    /// Whole bytes with the CRC of their kind.
    pub fn crc(tech: Tech, data: &[u8]) -> Frame {
        Frame::new(tech, tech.with_crc(data))
    }

    /// @bits bits of ISO 14443-A in one byte: a REQA, an ACK.
    pub fn short(bits: u8, value: u8) -> Frame {
        Frame { last: bits, parity: vec![], ..Frame::new(Tech::A, vec![value]) }
    }

    pub fn at(self, rate: u8) -> Frame {
        Frame { rate, ..self }
    }

    /// Whether every whole byte has its right parity.
    pub fn parity_holds(&self) -> bool {
        self.tech != Tech::A
            || self.bytes.iter().zip(&self.parity).skip(usize::from(self.first > 0)).all(|(b, p)| odd(*b) == *p)
    }

    /// Its data bits, parity not counted.
    pub fn bits(&self) -> usize {
        let short = if self.last > 0 { 8 - usize::from(self.last) } else { 0 };
        (self.bytes.len() * 8).saturating_sub(short + usize::from(self.first))
    }

    /// A bit's time.
    fn etu(&self) -> u64 {
        match self.tech {
            Tech::A | Tech::B | Tech::Topaz | Tech::F => 128 >> self.rate.min(3),
            Tech::V => 512 << (2 * self.rate.min(1)),
        }
    }

    /// From the start of the frame to the start of its first byte.
    pub fn head(&self) -> u64 {
        self.etu()
            * match self.tech {
                Tech::A | Tech::Topaz => 1,
                Tech::B => 13,
                Tech::F => 64,
                Tech::V => 4,
            }
    }

    /// One byte of it.
    pub fn byte(&self) -> u64 {
        self.etu()
            * match self.tech {
                Tech::A => 9,
                Tech::B | Tech::Topaz => 10,
                Tech::F | Tech::V => 8,
            }
    }

    /// The whole of it.
    pub fn time(&self) -> u64 {
        let tail = match self.tech {
            Tech::A | Tech::Topaz => 1,
            Tech::B => 12,
            Tech::F => 0,
            Tech::V => 4,
        };
        let body = if self.last > 0 { self.bits() as u64 * self.etu() } else { self.bytes.len() as u64 * self.byte() };
        self.head() + body + tail * self.etu()
    }
}

/// What a card says, and how long after the reader's frame ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub after: u64,
    pub frame: Frame,
}

/// The frame delay of ISO 14443-A: 9 * 128 + 84, or + 20 after a last bit of 0.
pub const FDT_A: u64 = 1236;
pub const FDT_A_ZERO: u64 = 1172;

/// Answers on their way to the reader, in order: those that overlap are one,
/// with the first bit that collides (counted from the frame's start).
pub fn heard_together(mut answers: Vec<Answer>) -> Vec<(Answer, Option<usize>)> {
    answers.sort_by_key(|a| a.after);
    let mut out: Vec<(Answer, Option<usize>)> = vec![];
    for other in answers {
        let Some((one, clash)) = out.last_mut().filter(|(o, _)| other.after < o.after + o.frame.time()) else {
            out.push((other, None));
            continue;
        };
        let (a, b) = (&one.frame, &other.frame);
        let same = a.first == b.first && one.after == other.after;
        let bits = a.bytes.len().max(b.bytes.len()) * 8;
        let bit = |f: &Frame, i: usize| f.bytes.get(i / 8).map(|v| v >> (i % 8) & 1);
        let at = (usize::from(a.first)..bits).find(|i| !same || bit(a, *i) != bit(b, *i));
        *clash = match (*clash, at) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_crc_is_its_standard_s() {
        assert_eq!(crc_a(&[0x50, 0x00]), 0xCD57, "HLTA goes as 50 00 57 CD");
        assert_eq!(crc_b(b"123456789"), 0x906E, "CRC-16/IBM-SDLC's check");
        assert_eq!(crc_f(b"123456789"), 0x31C3, "CRC-16/XMODEM's check");
        let f = Frame::crc(Tech::F, &[6, 0, 0xFF, 0xFF, 1, 0]);
        assert_eq!(Tech::F.checked(&f.bytes), Some(&[6, 0, 0xFF, 0xFF, 1, 0][..]));
        assert_eq!(Tech::F.checked(&[1]), None);
    }

    #[test]
    fn two_cards_at_once_collide_where_they_first_differ() {
        let say = |b: Vec<u8>| Answer { after: 1172, frame: Frame::new(Tech::A, b) };
        assert_eq!(heard_together(vec![say(vec![4, 0]), say(vec![4, 0])]), [(say(vec![4, 0]), None)]);
        assert_eq!(heard_together(vec![say(vec![4, 1]), say(vec![4, 4])])[0].1, Some(8));
        let late = Answer { after: 9000, ..say(vec![4, 0]) };
        assert_eq!(heard_together(vec![late, say(vec![4, 1])]).len(), 2, "one after the other: both are heard");
    }

    #[test]
    fn a_frame_takes_its_time() {
        assert_eq!(Frame::short(7, 0x26).time(), 9 * 128);
        assert_eq!(Frame::new(Tech::A, vec![4, 0]).time(), 20 * 128);
        assert_eq!(Frame::new(Tech::A, vec![4, 0]).at(1).time(), 20 * 64);
    }
}
