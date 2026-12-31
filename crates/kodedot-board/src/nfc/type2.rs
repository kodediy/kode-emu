//! Type 2 tags: NXP's NTAG213, 215 and 216, with their counter, password,
//! locks and the mirror of their number and counter in their text, and the
//! MIFARE Ultralight they come from.

use super::air::{Answer, Frame, Tech};
use super::ndef;
use super::tag::{answer_a, LayerA, ACK};

/// Why it says no.
const NAK_ARGUMENT: u8 = 0x0;
const NAK_CRC: u8 = 0x1;
const NAK_AUTH: u8 = 0x4;
/// 4.1 ms to write a page, in bits of time.
const WRITING: u64 = 434;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Type2 {
    pages: Vec<[u8; 4]>,
    /// The size in GET_VERSION; 0, an Ultralight, which has no such command.
    size: u8,
    /// COMPATIBILITY_WRITE waits for its sixteen bytes, for this page.
    writes: Option<u8>,
    authentic: bool,
    counted: bool,
    reads: u32,
    wrong: u8,
}

impl Type2 {
    pub fn new(kind: &str, uid: &[u8], message: Option<&[u8]>) -> Option<Type2> {
        let (pages, size, cc) = match kind {
            "ultralight" => (16, 0, 0x06),
            "ntag215" => (135, 0x11, 0x3E),
            "ntag216" => (231, 0x13, 0x6D),
            _ => (45, 0x0F, 0x12),
        };
        let mut p = vec![[0u8; 4]; pages];
        // Pages 0 to 2: the number and its checks.
        if let [a, b, c, d, e, f, g] = *uid {
            p[0] = [a, b, c, 0x88 ^ a ^ b ^ c];
            p[1] = [d, e, f, g];
            p[2] = [d ^ e ^ f ^ g, 0x48, 0, 0];
        } else {
            p[0].copy_from_slice(&uid[..4]);
        }
        p[3] = [0xE1, 0x10, cc, 0x00];
        if size > 0 {
            // As it leaves the factory: nothing asks for the password.
            p[pages - 5] = [0, 0, 0, 0xBD];
            p[pages - 4] = [4, 0, 0, 0xFF];
            p[pages - 3] = [0, 5, 0, 0];
            p[pages - 2] = [0xFF; 4];
        }
        let area = ndef::tlv(message.unwrap_or(&[]));
        if area.len() > usize::from(cc) * 8 {
            return None;
        }
        for (page, four) in p[4..].iter_mut().zip(area.chunks(4)) {
            page[..four.len()].copy_from_slice(four);
        }
        Some(Type2 { pages: p, size, writes: None, authentic: false, counted: false, reads: 0, wrong: 0 })
    }

    pub fn reset(&mut self) {
        (self.writes, self.authentic, self.counted) = (None, false, false);
    }

    pub fn message(&self) -> Option<Vec<u8>> {
        let to = 4 + usize::from(self.pages[3][2]) * 2;
        ndef::from_tlv(&self.pages[4..to.min(self.pages.len())].concat()).map(<[u8]>::to_vec)
    }

    /// Four configuration bytes: 0, AUTH0's page; 1, ACCESS'; 2, the password; 3, PACK.
    fn config(&self, n: usize) -> [u8; 4] {
        if self.size == 0 {
            // AUTH0 beyond the last page.
            return if n == 0 { [0xFF; 4] } else { [0; 4] };
        }
        self.pages[self.pages.len() - 4 + n]
    }

    fn no(&mut self, a: &mut LayerA, f: &Frame, why: u8) -> Option<Answer> {
        self.reset();
        a.leave(false);
        answer_a(f, 0, Frame::short(4, why))
    }

    pub fn broken(&mut self, a: &mut LayerA, f: &Frame) -> Option<Answer> {
        self.no(a, f, NAK_CRC)
    }

    /// Whether @page cannot be read without the password.
    fn hidden(&self, page: usize) -> bool {
        !self.authentic && self.config(1)[0] & 0x80 != 0 && page >= usize::from(self.config(0)[3])
    }

    /// A page as it reads: neither the password nor its answer do.
    fn page(&self, n: usize) -> [u8; 4] {
        if self.size > 0 && n + 2 >= self.pages.len() {
            return [0; 4];
        }
        let mut page = self.pages[n];
        if let Some((from, text)) = self.mirror() {
            for (i, b) in page.iter_mut().enumerate() {
                if let Some(c) = (4 * n + i).checked_sub(from).and_then(|k| text.as_bytes().get(k)) {
                    *b = *c;
                }
            }
        }
        page
    }

    /// The number, the counter or both, in hex, that it reads as from a byte
    /// of its memory on, if it is told to.
    fn mirror(&self) -> Option<(usize, String)> {
        let [conf, _, page, _] = self.config(0);
        let what = conf >> 6;
        if self.size == 0 || what == 0 || page < 4 {
            return None;
        }
        let access = self.config(1)[0];
        // The counter, if it counts, and is not kept behind the password.
        let counts = access & 0x10 != 0 && (access & 0x08 == 0 || self.authentic);
        let uid: String = [&self.pages[0][..3], &self.pages[1]].concat().iter().map(|b| format!("{b:02X}")).collect();
        let text = match (what, counts) {
            (1, _) | (3, false) => uid,
            (2, true) => format!("{:06X}", self.reads),
            (3, true) => format!("{uid}x{:06X}", self.reads),
            _ => return None,
        };
        let from = 4 * usize::from(page) + usize::from(conf >> 4 & 3);
        // It has to fit in the user's memory.
        (from + text.len() <= 4 * (self.pages.len() - 5)).then_some((from, text))
    }

    fn locked(&self, page: usize) -> bool {
        let last = self.pages.len();
        if page < 16 {
            return u16::from_le_bytes([self.pages[2][2], self.pages[2][3]]) >> page & 1 == 1;
        }
        if self.size == 0 {
            return false;
        }
        if page >= last - 4 {
            // The configuration, locked for good by its own bit.
            return page < last - 2 && self.config(1)[0] & 0x40 != 0;
        }
        // The dynamic locks: two pages a bit in the NTAG213, sixteen in the others.
        let each = if last == 45 { 2 } else { 16 };
        let locks = self.pages[last - 5];
        page < last - 5 && u16::from_le_bytes([locks[0], locks[1]]) >> ((page - 16) / each) & 1 == 1
    }

    fn write(&mut self, page: usize, four: [u8; 4]) -> Result<(), u8> {
        if page < 2 || page >= self.pages.len() {
            return Err(NAK_ARGUMENT);
        }
        if !self.authentic && page >= usize::from(self.config(0)[3]) {
            return Err(NAK_AUTH);
        }
        if self.locked(page) {
            return Err(NAK_ARGUMENT);
        }
        let dynamic = self.size > 0 && page == self.pages.len() - 5;
        let p = &mut self.pages[page];
        match page {
            // What is set there never clears.
            2 => (p[2], p[3]) = (p[2] | four[2], p[3] | four[3]),
            3 => (0..4).for_each(|i| p[i] |= four[i]),
            _ if dynamic => (0..3).for_each(|i| p[i] |= four[i]),
            _ => *p = four,
        }
        Ok(())
    }

    pub fn hear(&mut self, a: &mut LayerA, f: &Frame, d: &[u8]) -> Option<Answer> {
        let say = |bytes: &[u8]| answer_a(f, 0, Frame::crc(Tech::A, bytes));
        if let Some(page) = self.writes.take() {
            return match d {
                [w, x, y, z, ..] if d.len() == 16 => match self.write(usize::from(page), [*w, *x, *y, *z]) {
                    Ok(()) => answer_a(f, WRITING, Frame::short(4, ACK)),
                    Err(why) => self.no(a, f, why),
                },
                _ => self.no(a, f, NAK_ARGUMENT),
            };
        }
        let n = self.pages.len();
        let more = self.size > 0;
        match *d {
            [0x30, from] => {
                let from = usize::from(from);
                if from >= n {
                    return self.no(a, f, NAK_ARGUMENT);
                }
                if self.hidden(from) {
                    return self.no(a, f, NAK_AUTH);
                }
                // Past the last page, or the first one hidden, it begins again.
                let end = (from..from + 4).find(|p| *p >= n || self.hidden(*p)).unwrap_or(from + 4);
                self.count();
                let page = |i| if from + i < end { from + i } else { from + i - end };
                say(&(0..4).flat_map(|i| self.page(page(i))).collect::<Vec<_>>())
            }
            [0xA2, page, w, x, y, z] => match self.write(usize::from(page), [w, x, y, z]) {
                Ok(()) => answer_a(f, WRITING, Frame::short(4, ACK)),
                Err(why) => self.no(a, f, why),
            },
            [0xA0, page] => {
                self.writes = Some(page);
                answer_a(f, 0, Frame::short(4, ACK))
            }
            [0x3A, from, to] if more => {
                let (from, to) = (usize::from(from), usize::from(to));
                if from > to || to >= n {
                    return self.no(a, f, NAK_ARGUMENT);
                }
                if self.hidden(to) {
                    return self.no(a, f, NAK_AUTH);
                }
                self.count();
                say(&(from..=to).flat_map(|p| self.page(p)).collect::<Vec<_>>())
            }
            [0x60] if more => say(&[0x00, 0x04, 0x04, 0x02, 0x01, 0x00, self.size, 0x03]),
            [0x3C, 0x00] if more => say(&[0; 32]),
            [0x39, 0x02] if more && self.config(1)[0] & 0x10 != 0 => {
                if self.config(1)[0] & 0x08 != 0 && !self.authentic {
                    return self.no(a, f, NAK_AUTH);
                }
                say(&self.reads.to_le_bytes()[..3])
            }
            [0x1B, w, x, y, z] if more => {
                let most = self.config(1)[0] & 7;
                if (most > 0 && self.wrong >= most) || self.config(2) != [w, x, y, z] {
                    self.wrong = self.wrong.saturating_add(1).min(7);
                    return self.no(a, f, NAK_AUTH);
                }
                (self.wrong, self.authentic) = (0, true);
                say(&self.config(3)[..2])
            }
            _ => self.no(a, f, NAK_ARGUMENT),
        }
    }

    /// Its counter goes up with the first read since the field came.
    fn count(&mut self) {
        if !self.counted && self.config(1)[0] & 0x10 != 0 {
            self.reads = (self.reads + 1).min(0xFF_FFFF);
            self.counted = true;
        }
    }
}
