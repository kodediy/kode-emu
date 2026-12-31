//! Atmel's ATA5577C (T5577), the card that cloners write: its two pages of
//! blocks, the gaps in the field that it takes orders by, its password, its
//! locks, and what its configuration makes it say. Times are in periods of
//! the carrier, which is its only clock.
//!
//! Not here: its sequence terminator, and its analog settings (block 3 of
//! page 1), which are kept and change nothing.

use super::code::{bits_of, Emitter, Modulation};

/// From the field's coming to its first bit.
const WAKES: u32 = 375;
/// Programming a block.
const PROGRAMS: u32 = 700;

/// As it leaves the factory: its own traceability code, at RF/32, Manchester.
const FACTORY: u32 = 0x0008_8040;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct T5577 {
    pub pages: [[u32; 8]; 2],
    /// Blocks that cannot be written any more, a bit each, page 1's from 8 on.
    locked: u16,
    says: Emitter,
    /// It says nothing for so long: it wakes, or writes.
    quiet: u32,
    /// The order that is coming in, and the periods since its last gap.
    order: Option<Vec<bool>>,
    since: u32,
    in_gap: u32,
    /// Asleep until it hears its password.
    asks: bool,
    /// Counts what has been written, for whoever wants to tell.
    pub writes: u32,
}

impl T5577 {
    pub fn new(blocks: &[u32]) -> T5577 {
        let mut page0 = [0; 8];
        page0[0] = FACTORY;
        page0.iter_mut().zip(blocks).for_each(|(b, v)| *b = *v);
        let mut t = T5577 {
            pages: [page0, [0, 0xE015_0A48, 0x5B34_1C2D, 0, 0, 0, 0, 0]],
            locked: 0,
            says: Emitter::new(vec![], 64, Modulation::Direct),
            quiet: 0,
            order: None,
            since: 0,
            in_gap: 0,
            asks: false,
            writes: 0,
        };
        t.wake();
        t
    }

    fn config(&self) -> u32 {
        self.pages[0][0]
    }

    /// The bits @from to @to of the configuration, counted from 1, the highest.
    fn field(&self, from: u32, to: u32) -> u32 {
        self.config() >> (32 - to) & ((1 << (to - from + 1)) - 1)
    }

    fn extended(&self) -> bool {
        matches!(self.field(1, 4), 6 | 9) && self.field(15, 15) == 1
    }

    fn with_password(&self) -> bool {
        self.field(28, 28) == 1
    }

    /// The field came, or it was told to start over.
    pub fn wake(&mut self) {
        (self.order, self.since, self.in_gap) = (None, 0, 0);
        self.quiet = WAKES + if self.field(32, 32) == 1 { 8192 } else { 0 };
        self.asks = self.field(23, 23) == 1 && self.with_password();
        self.regular(0);
    }

    /// So long without a field that it has nothing left.
    pub fn is_out(&self) -> bool {
        self.in_gap > 250
    }

    /// What it says by itself, if it is a card that is known.
    pub fn said(&self) -> Option<super::code::Said> {
        let mut card = self.clone();
        card.wake();
        let load: Vec<bool> = (0..20_000).map(|_| card.next(true)).collect();
        super::code::read(&load.chunk_by(|a, b| a == b).map(|r| r.len() as u32).collect::<Vec<_>>())
    }

    fn regular(&mut self, page: usize) {
        let last = self.field(25, 27) as usize;
        let blocks = match (page, last) {
            (1, _) => 1..3,
            (_, 0) => 0..1,
            _ => 1..last + 1,
        };
        let bits = bits_of(self.pages[page][blocks].iter().copied());
        self.say(bits);
    }

    fn say(&mut self, mut bits: Vec<bool>) {
        let rate = if self.extended() {
            2 * self.field(9, 14) + 2
        } else {
            [8, 16, 32, 40, 50, 64, 100, 128][self.field(12, 14) as usize]
        };
        if self.extended() && self.field(31, 31) == 1 {
            bits.iter_mut().for_each(|b| *b ^= true);
        }
        let carrier = [2, 4, 8, 8][self.field(21, 22) as usize];
        let modulation = match self.field(16, 20) {
            m @ 1..=3 => Modulation::Psk { kind: m as u8, carrier },
            4 => Modulation::Fsk { one: 8, zero: 5 },
            5 => Modulation::Fsk { one: 8, zero: 10 },
            6 => Modulation::Fsk { one: 5, zero: 8 },
            7 => Modulation::Fsk { one: 10, zero: 8 },
            8 => Modulation::Manchester,
            16 => Modulation::Biphase { ones: false },
            24 => Modulation::Biphase { ones: true },
            _ => Modulation::Direct,
        };
        self.says = Emitter::new(bits, rate, modulation);
    }

    /// One period of the carrier's time, with field or without: whether it
    /// loads the antenna.
    pub fn next(&mut self, field: bool) -> bool {
        if !field {
            if self.in_gap == 0 && self.order.is_some() {
                self.bit(self.since);
            }
            self.in_gap += 1;
            return false;
        }
        let gap = std::mem::take(&mut self.in_gap);
        if gap > 0 {
            // From eight periods on it is one; the first opens an order.
            if gap >= 8 && self.quiet == 0 && self.order.is_none() {
                self.order = Some(vec![]);
            }
            self.since = 0;
        }
        self.since = self.since.saturating_add(1);
        if self.quiet > 0 {
            self.quiet -= 1;
            return false;
        }
        if self.order.is_some() {
            if self.since > 64 {
                let order = self.order.take().expect("just looked at");
                self.obey(&order);
            }
            return false;
        }
        !self.asks && self.says.next()
    }

    /// So long without a gap was a bit.
    fn bit(&mut self, periods: u32) {
        let n = if self.extended() && self.field(30, 30) == 1 { 2 * periods } else { periods };
        let Some(order) = &mut self.order else { return };
        match n {
            // What the ends of a gap take in the antenna moves it a little.
            14..=36 => order.push(false),
            44..=68 => order.push(true),
            // Not one: it goes back to what it was saying.
            _ => {
                self.order = None;
                self.regular(0);
            }
        }
    }

    fn obey(&mut self, order: &[bool]) {
        let number = |b: &[bool]| b.iter().fold(0u32, |v, b| v << 1 | u32::from(*b));
        self.regular(0);
        let (&[a, page], rest) = (order.first_chunk::<2>().unwrap_or(&[true, false]), order.get(2..).unwrap_or(&[]));
        if !a {
            // 00: it starts over. 01 is the maker's own.
            if !page {
                self.wake();
            }
            return;
        }
        let page = usize::from(page);
        let secret = self.with_password();
        let known = |s: &T5577, b: &[bool]| number(b) == s.pages[0][7];
        let rest = match (secret, rest.len()) {
            (_, 0) => {
                self.regular(page);
                return;
            }
            (true, 32 | 36 | 68) if known(self, &rest[..32]) => &rest[32..],
            (true, _) => return,
            (false, 68) => &rest[32..],
            (false, 32) => return,
            _ => rest,
        };
        match rest.len() {
            0 => self.asks = false,
            // One block, over and over.
            4 => {
                let block = number(&rest[1..]) as usize;
                self.asks = false;
                self.say(bits_of([self.pages[page][block]]));
            }
            36 => {
                let (lock, data, block) = (rest[0], number(&rest[1..33]), number(&rest[33..]) as usize);
                let bit = 1u16 << (8 * page + block);
                if self.locked & bit == 0 && !(page == 1 && (block == 0 || block > 3)) {
                    // Writing block 0 of page 1 writes page 0's: it is the same.
                    self.pages[page][block] = data;
                    self.locked |= if lock { bit } else { 0 };
                    self.writes += 1;
                }
                self.quiet = PROGRAMS;
                self.say(bits_of([self.pages[page][block]]));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::code::{em4100, read, Said};
    use super::*;

    /// An order as data sheets draw it: a gap, and one after each bit.
    fn order(t: &mut T5577, bits: &[bool]) {
        let mut go = |field, n| (0..n).for_each(|_| _ = t.next(field));
        go(true, 400);
        go(false, 30);
        for b in bits {
            go(true, if *b { 56 } else { 24 });
            go(false, 18);
        }
        go(true, 900);
    }

    fn write(t: &mut T5577, block: u32, data: u32) {
        let mut o = vec![true, false, false];
        o.extend(bits_of([data]));
        o.extend((0..3).rev().map(|i| block >> i & 1 == 1));
        order(t, &o);
    }

    fn says(t: &mut T5577) -> Option<Said> {
        order(t, &[false, false]);
        let load: Vec<bool> = (0..10_000).map(|_| t.next(true)).collect();
        read(&load.chunk_by(|a, b| a == b).map(|r| r.len() as u32).collect::<Vec<_>>())
    }

    #[test]
    fn it_is_written_block_by_block_and_then_is_that_card() {
        let mut t = T5577::new(&[]);
        assert_eq!(says(&mut t), None);
        let id = [1, 2, 3, 4, 5];
        let words: Vec<u32> = em4100(id).chunks(32).map(|w| w.iter().fold(0, |v, b| v << 1 | u32::from(*b))).collect();
        write(&mut t, 0, 0x0014_8040);
        write(&mut t, 1, words[0]);
        write(&mut t, 2, words[1]);
        assert_eq!((t.pages[0][0], t.writes), (0x0014_8040, 3));
        assert_eq!(says(&mut t), Some(Said::Em4100(id)));
    }

    #[test]
    fn with_a_password_it_takes_no_order_without_it() {
        let mut t = T5577::new(&[0x0014_8050, 1, 2, 0, 0, 0, 0, 0xCAFE_F00D]);
        write(&mut t, 1, 0xFFFF_FFFF);
        assert_eq!(t.pages[0][1], 1);
        let mut o = vec![true, false];
        o.extend(bits_of([0xCAFE_F00D]));
        o.push(true); // and locked
        o.extend(bits_of([7]));
        o.extend([false, false, true]);
        order(&mut t, &o);
        assert_eq!(t.pages[0][1], 7);
        let at = o.len() - 4;
        o[at] = true;
        order(&mut t, &o);
        assert_eq!(t.pages[0][1], 7, "locked for good");
    }
}
