//! What 125 kHz and 134 kHz cards say, as bits, and how those bits load the
//! antenna: the modulations there are, each a function of the carrier's
//! periods, both ways.

/// How a bit loads the antenna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modulation {
    /// The bit is the load.
    Direct,
    /// Half a bit loaded and half not: a one, loaded in its second half.
    Manchester,
    /// It changes at every bit, and in the middle of a zero (or of a one).
    Biphase { ones: bool },
    /// So many periods a cycle for a one and for a zero.
    Fsk { one: u32, zero: u32 },
    /// Cycles of so many periods, whose phase turns: 1, when the bit changes;
    /// 2, at every one; 3, when it goes from zero to one.
    Psk { kind: u8, carrier: u32 },
}

/// A card that repeats its bits for as long as there is field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emitter {
    pub bits: Vec<bool>,
    /// Periods of the carrier a bit lasts.
    pub rate: u32,
    pub modulation: Modulation,
    at: usize,
    period: u32,
    /// What it carries from a bit to the next: a level, or a phase.
    turned: bool,
}

impl Emitter {
    pub fn new(bits: Vec<bool>, rate: u32, modulation: Modulation) -> Emitter {
        Emitter { bits, rate: rate.max(2), modulation, at: 0, period: 0, turned: false }
    }

    pub fn restart(&mut self) {
        (self.at, self.period, self.turned) = (0, 0, false);
    }

    /// One period of the carrier: whether it loads the antenna in it.
    pub fn step(&mut self) -> bool {
        let Some(&bit) = self.bits.get(self.at) else { return false };
        let before = self.bits[(self.at + self.bits.len() - 1) % self.bits.len()];
        let (p, start, half) = (self.period, self.period == 0, self.period >= self.rate / 2);
        let load = match self.modulation {
            Modulation::Direct => bit,
            Modulation::Manchester => bit == half,
            Modulation::Biphase { ones } => {
                self.turned ^= start || (p == self.rate / 2 && bit == ones);
                self.turned
            }
            Modulation::Fsk { one, zero } => {
                let cycle = if bit { one } else { zero };
                p % cycle >= cycle / 2
            }
            Modulation::Psk { kind, carrier } => {
                let turns = match kind {
                    1 => bit != before,
                    2 => bit,
                    _ => bit && !before,
                };
                self.turned ^= start && turns;
                (p % carrier >= carrier / 2) ^ self.turned
            }
        };
        self.period += 1;
        if self.period == self.rate {
            self.period = 0;
            self.at = (self.at + 1) % self.bits.len();
        }
        load
    }
}

pub fn bits_of(words: impl IntoIterator<Item = u32>) -> Vec<bool> {
    words.into_iter().flat_map(|w| (0..32).rev().map(move |i| w >> i & 1 == 1)).collect()
}

fn number(bits: &[bool]) -> u64 {
    bits.iter().fold(0, |v, b| v << 1 | u64::from(*b))
}

/// The 64 bits of an EM4100 for a 5-byte ID, in the order they go: nine ones,
/// ten rows of four and their parity, the parity of each column, and a zero.
pub fn em4100(id: [u8; 5]) -> Vec<bool> {
    let mut bits = vec![true; 9];
    let mut columns = [false; 4];
    for n in id.iter().flat_map(|b| [b >> 4, b & 0x0F]) {
        let row: Vec<bool> = (0..4).rev().map(|i| n >> i & 1 == 1).collect();
        columns.iter_mut().zip(&row).for_each(|(c, b)| *c ^= b);
        bits.extend(&row);
        bits.push(n.count_ones() % 2 == 1);
    }
    bits.extend(columns);
    bits.push(false);
    bits
}

/// HID Prox: its 26 bits of format H10301, or any other's, whole as they are
/// told by readers (the 44 bits after the preamble), in 96 bits.
pub fn hid(raw: u64) -> Vec<bool> {
    let mut bits: Vec<bool> = (0..8).rev().map(|i| 0x1Du8 >> i & 1 == 1).collect();
    bits.extend((0..44).rev().flat_map(|i| if raw >> i & 1 == 1 { [true, false] } else { [false, true] }));
    bits
}

/// The 44 bits of a card of 26: its site and its number.
pub fn hid_26(site: u8, card: u16) -> u64 {
    let middle = u32::from(site) << 16 | u32::from(card);
    let even = (middle >> 12).count_ones() % 2;
    let odd = 1 - (middle & 0xFFF).count_ones() % 2;
    let whole = even << 25 | middle << 1 | odd;
    // The format's head, and the one that says where 26 bits begin.
    0x020_0000_0000 | 1 << 26 | u64::from(whole)
}

/// An animal's chip, ISO 11784 and 11785's FDX-B: 128 bits.
pub fn fdx_b(country: u16, animal: u64) -> Vec<bool> {
    let word = animal & 0x3F_FFFF_FFFF | u64::from(country & 0x3FF) << 38 | 1 << 63;
    let mut body: Vec<u8> = word.to_le_bytes().to_vec();
    body.extend(crc_kermit(&word.to_le_bytes()).to_le_bytes());
    body.extend([0; 3]);
    let mut bits = vec![false; 10];
    bits.push(true);
    for b in body {
        bits.extend((0..8).map(|i| b >> i & 1 == 1));
        bits.push(true);
    }
    bits
}

fn crc_kermit(data: &[u8]) -> u16 {
    data.iter().fold(0, |c, b| (0..8).fold(c ^ u16::from(*b), |c, _| if c & 1 != 0 { c >> 1 ^ 0x8408 } else { c >> 1 }))
}

/// What a reader makes of a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Em4100([u8; 5]),
    /// The 44 bits.
    Hid(u64),
    FdxB {
        country: u16,
        animal: u64,
    },
}

/// The signal as runs of so many periods each, one loaded and one not, over
/// and over; long enough to have a card's bits twice. Whichever starts.
pub fn read(runs: &[u32]) -> Option<Said> {
    [64, 32, 16].into_iter().find_map(|rate| manchester(runs, rate)).or_else(|| animal(runs)).or_else(|| prox(runs))
}

/// @runs in halves of a bit of @rate periods; None: they do not fit.
fn halves(runs: &[u32], rate: u32) -> Option<Vec<bool>> {
    let half = rate / 2;
    let mut out = vec![];
    // The first and the last may be cut.
    for (i, r) in runs.iter().enumerate().skip(1).take(runs.len().saturating_sub(2)) {
        let n = (r + half / 2) / half;
        if !(1..=2).contains(&n) || r.abs_diff(n * half) * 3 > half {
            return None;
        }
        out.extend(std::iter::repeat_n(i % 2 == 0, n as usize));
    }
    Some(out)
}

fn manchester(runs: &[u32], rate: u32) -> Option<Said> {
    let h = halves(runs, rate)?;
    for phase in 0..2 {
        let pairs: Vec<Option<bool>> =
            h[phase.min(h.len())..].as_chunks::<2>().0.iter().map(|p| (p[0] != p[1]).then_some(p[1])).collect();
        for piece in pairs.split(Option::is_none) {
            for turned in [false, true] {
                let bits: Vec<bool> = piece.iter().flatten().map(|b| b ^ turned).collect();
                if let Some(id) = bits.windows(64).find_map(em4100_id) {
                    return Some(Said::Em4100(id));
                }
            }
        }
    }
    None
}

fn em4100_id(w: &[bool]) -> Option<[u8; 5]> {
    if !w[..9].iter().all(|b| *b) || w[63] {
        return None;
    }
    let mut id = [0; 5];
    for (i, row) in w[9..59].chunks(5).enumerate() {
        id[i / 2] |= (number(&row[..4]) as u8) << if i % 2 == 0 { 4 } else { 0 };
    }
    (em4100(id) == w).then_some(id)
}

/// FDX-B: a change at every bit of 32 periods, and in the middle of a zero.
fn animal(runs: &[u32]) -> Option<Said> {
    let h = halves(runs, 32)?;
    for phase in 0..2 {
        let bits: Vec<bool> = h[phase.min(h.len())..].as_chunks::<2>().0.iter().map(|p| p[0] == p[1]).collect();
        for w in bits.windows(128) {
            if w[..10].iter().any(|b| *b) || !w[10] {
                continue;
            }
            let bytes: Vec<u8> = w[11..101].chunks(9).map(|n| (0..8).fold(0, |v, i| v | u8::from(n[i]) << i)).collect();
            let word = u64::from_le_bytes(bytes[..8].try_into().expect("ten of them"));
            if crc_kermit(&bytes[..8]).to_le_bytes() == bytes[8..10] {
                let (country, animal) = ((word >> 38 & 0x3FF) as u16, word & 0x3F_FFFF_FFFF);
                return Some(Said::FdxB { country, animal });
            }
        }
    }
    None
}

/// HID Prox: cycles of eight periods and of ten, 50 periods a bit.
fn prox(runs: &[u32]) -> Option<Said> {
    let cycles: Vec<u32> = runs.get(1..)?.as_chunks::<2>().0.iter().map(|c| c[0] + c[1]).collect();
    if cycles.len() < 100 || cycles.iter().any(|c| !(6..=13).contains(c)) {
        return None;
    }
    // Runs of the same cycle, in bits.
    let mut bits: Vec<bool> = vec![];
    for same in cycles.chunk_by(|a, b| (*a >= 9) == (*b >= 9)) {
        let long: u32 = same.iter().sum();
        // Eight a cycle is a zero in HID's (FSK2a), ten a one.
        bits.extend(std::iter::repeat_n(same[0] >= 9, (long + 25) as usize / 50));
    }
    for turned in [false, true] {
        let b: Vec<bool> = bits.iter().map(|b| b ^ turned).collect();
        for w in b.windows(96) {
            let raw = number(&w[8..].chunks(2).map(|p| p[0]).collect::<Vec<_>>());
            if number(&w[..8]) == 0x1D && hid(raw) == w {
                return Some(Said::Hid(raw));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(mut e: Emitter, periods: usize) -> Vec<u32> {
        let load: Vec<bool> = (0..periods).map(|_| e.step()).collect();
        load.chunk_by(|a, b| a == b).map(|r| r.len() as u32).collect()
    }

    #[test]
    fn an_em4100_has_its_header_its_parities_and_its_stop() {
        let bits = em4100([0x01, 0x02, 0x03, 0x04, 0x05]);
        assert_eq!(bits.len(), 64);
        assert!(bits[..9].iter().all(|b| *b) && !bits[63]);
        assert_eq!(&bits[14..19], &[false, false, false, true, true], "the 1 of 01, and its parity");
        assert!(bits[9..59].chunks(5).all(|row| row.iter().filter(|b| **b).count() % 2 == 0));
    }

    #[test]
    fn each_card_is_read_back_from_how_it_loads_the_antenna() {
        let id = [0xAB, 0xCD, 0xEF, 0x01, 0x23];
        for rate in [64, 32, 16] {
            let e = Emitter::new(em4100(id), rate, Modulation::Manchester);
            assert_eq!(read(&runs(e, 130 * rate as usize)), Some(Said::Em4100(id)));
        }
        let e = Emitter::new(fdx_b(724, 98_100_123_456), 32, Modulation::Biphase { ones: false });
        assert_eq!(read(&runs(e, 260 * 32)), Some(Said::FdxB { country: 724, animal: 98_100_123_456 }));
        let raw = hid_26(118, 1603);
        let e = Emitter::new(hid(raw), 50, Modulation::Fsk { one: 10, zero: 8 });
        assert_eq!(read(&runs(e, 200 * 50)), Some(Said::Hid(raw)));
        assert_eq!(read(&[3, 9, 200, 1]), None);
        assert_eq!(read(&[]), None);
    }

    #[test]
    fn a_site_and_a_number_are_the_card_that_readers_know() {
        // Printed as 118 01603: readers write it 2006EC0C86.
        assert_eq!(hid_26(118, 1603), 0x20_06EC_0C86);
    }
}
