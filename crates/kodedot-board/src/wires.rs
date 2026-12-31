//! The wires between the P4's I2S and the codec: a clock, two that say where a
//! word starts, and the data each way. esp-emu gives the samples and not the
//! wires, but the P4's registers say how it was told to put the samples there,
//! and the codec's how it reads them. When the two do not agree the sound comes
//! out as it does on the board: a bit off, in the other slot, or not at all.
//!
//! [`Wires::read`] is one look at those registers, [`REGISTERS`]. The P4 counts
//! its slots from LRCK's first edge, by the clock and not by the second edge.
//!
//! Taken as they should be: which edge of SCLK each end takes the data at (one
//! that the P4's pads turn round moves LRCK with it), and that a word cut short
//! by LRCK has zeros where the rest would be. Not here: PDM, and both ends
//! giving the clocks at a time.

use kodedot_chips::Words;

/// What [`Wires::read`] takes, address and how many: GPIO_ENABLE1; the pads'
/// GPIO_FUNCn_OUT_SEL_CFG from [`PIN_SCLK`] on; the GPIO_FUNCn_IN_SEL_CFG of
/// the units' data in, from I2S0's on; and each I2S unit from its RX_CONF to its
/// TX_TDM_CTRL.
pub const REGISTERS: [(u32, usize); 6] =
    [(0x500E_002C, 1), (0x500E_05E0, 5), (0x500E_01C8, 13), (0x500C_6020, 14), (0x500C_7020, 14), (0x500C_8020, 14)];

const PIN_ASDOUT: u32 = 33;
const PIN_SCLK: usize = 34;
const PIN_MCLK: usize = 36;
const PIN_LRCK: usize = 37;
const PIN_DSDIN: usize = 38;

/// The first of the signals that I2S0 has in the GPIO matrix, and how many each
/// unit has: O_BCK, MCLK, O_WS, SD, I_BCK, I_WS.
const SIGNALS: usize = 25;
const EACH: usize = 6;
/// The signal of a pad that no peripheral drives.
const NO_SIGNAL: usize = 256;

/// The most SCLKs in a frame: eight slots of 32.
const MOST: u32 = 512;

/// One direction of the P4's I2S.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Side {
    runs: bool,
    /// It takes the clocks from the wires.
    slave: bool,
    pdm: bool,
    /// Slots in a frame, SCLKs in a slot and bits of a sample in it.
    slots: u32,
    slot: u32,
    bits: u32,
    /// SCLKs that LRCK stays at its first level, and which it is.
    first: u32,
    high: bool,
    /// The data starts an SCLK after LRCK.
    shift: bool,
    lsb_first: bool,
    right_aligned: bool,
    /// Periods of the unit's own clock, which is MCLK, in an SCLK.
    div: u32,
}

impl Side {
    fn read(conf: u32, conf1: u32, tdm: u32) -> Side {
        let bit = |n: u32| conf >> n & 1 != 0;
        Side {
            runs: bit(2),
            slave: bit(3),
            pdm: bit(20),
            slots: (tdm >> 16 & 15) + 1,
            slot: (conf1 >> 27) + 1,
            bits: (conf1 >> 14 & 31) + 1,
            first: (conf1 & 511) + 1,
            high: bit(17),
            shift: bit(13),
            lsb_first: bit(18),
            right_aligned: !bit(15),
            div: (conf >> 21 & 63) + 1,
        }
    }

    fn frame(&self) -> u32 {
        (self.slots * self.slot).min(MOST)
    }

    /// When the bit @bit of the sample in @slot is on the wire, the highest
    /// being 0, counted from the frame's start.
    fn at(&self, slot: u32, bit: u32) -> u32 {
        let bit = if self.lsb_first { self.bits - 1 - bit } else { bit };
        let empty = if self.right_aligned { self.slot.saturating_sub(self.bits) } else { 0 };
        slot * self.slot + empty + bit + u32::from(self.shift)
    }
}

/// What the P4 has on the codec's wires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wires {
    /// Periods of MCLK in a frame: 0 when the P4 gives none, None when it does
    /// and they cannot be told.
    pub mclk: Option<u32>,
    /// The P4 gives SCLK and LRCK, and LRCK the other way round.
    pub leads: bool,
    turned: bool,
    /// What it sends gets to the codec.
    sends: bool,
    /// It reads what the codec sends.
    hears: bool,
    tx: Side,
    rx: Side,
}

/// Where each bit of a word comes from, the highest first: a word of the other
/// end's and its bit. None is a wire with nothing on it.
type Bits = Vec<Option<(usize, u32)>>;

/// How each end reads what the other one sends.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reads {
    /// The codec's left word and its right one, out of the P4's slots.
    pub codec: [Bits; 2],
    /// Each of the P4's slots, out of the codec's two words.
    pub p4: Vec<Bits>,
}

impl Wires {
    /// Out of what [`REGISTERS`] hold.
    pub fn read(blocks: &[Vec<u32>]) -> Option<Wires> {
        let [enabled, pads, ins, units @ ..] = blocks else { return None };
        let enabled = *enabled.first()?;
        // The signal that a pad gives, if any, and whether it is turned round.
        let pad = |pin: usize| {
            let v = *pads.get(pin - PIN_SCLK)?;
            let signal = (v & 511) as usize;
            // OEN_SEL has the pad's output on by GPIO_ENABLE, not by the peripheral.
            let on = v >> 10 & 1 == 0 || enabled >> (pin - 32) & 1 != 0;
            Some(if on && signal != NO_SIGNAL { Some((signal, v >> 9 & 1 != 0)) } else { None })
        };
        // A unit of the I2S, and which of its signals.
        let of = |pad: Option<(usize, bool)>| {
            let n = pad?.0.checked_sub(SIGNALS)?;
            (n < EACH * units.len()).then_some((n / EACH, n % EACH))
        };
        let [sclk, mclk, lrck, data] = [pad(PIN_SCLK)?, pad(PIN_MCLK)?, pad(PIN_LRCK)?, pad(PIN_DSDIN)?];
        let is = |pad, what: &[usize]| of(pad).filter(|(_, s)| what.contains(s)).map(|(unit, _)| unit);
        let (sends, clocks, words) = (is(data, &[3]), is(sclk, &[0, 4]), is(lrck, &[2, 5]));
        let unit = sends.or(words).or(clocks).unwrap_or(0);
        let r = units.get(unit)?;
        let side = |i: usize| Some(Side::read(*r.get(i)?, *r.get(i + 2)?, *r.get(i + 12)?));
        let (rx, tx) = (side(0)?, side(1)?);
        // SIG_IN_SEL and the pad that its data comes from.
        let hears = ins.get(unit * EACH)? & 0xBF == 0x80 | PIN_ASDOUT;
        // The one of the two that gives the clocks.
        let own = if tx.runs || !rx.runs { tx } else { rx };
        Some(Wires {
            mclk: match (mclk, is(mclk, &[1])) {
                (None, _) => Some(0),
                (_, Some(u)) if u == unit => Some(own.frame() * own.div),
                _ => None,
            },
            leads: !own.slave && clocks == Some(unit) && words == Some(unit),
            turned: lrck.is_some_and(|(_, turned)| turned),
            sends: sends.is_some(),
            hears,
            tx,
            rx,
        })
    }

    /// The SCLKs in a frame that the P4 gives.
    pub fn frame(&self) -> u32 {
        self.lead().frame()
    }

    /// PDM is on one of the wires.
    pub fn pdm(&self) -> bool {
        self.tx.runs && self.tx.pdm || self.rx.runs && self.rx.pdm
    }

    fn lead(&self) -> Side {
        if self.tx.runs || !self.rx.runs {
            self.tx
        } else {
            self.rx
        }
    }

    /// How the two ends read each other, with the codec's words as @words. The
    /// codec gives the clocks if @master, that many SCLKs in a frame. Of a wire
    /// with no clocks nothing is read.
    pub fn reads(&self, words: [Words; 2], master: Option<u32>) -> Reads {
        let slots = self.rx.slots as usize;
        let nothing = || Reads {
            codec: words.map(|w| vec![None; w.bits as usize]),
            p4: vec![vec![None; self.rx.bits as usize]; slots],
        };
        let lead = self.lead();
        // LRCK through a frame: its first level, for how long, and all of it.
        let (high, first, frame) = match master {
            _ if self.leads => (lead.high != self.turned, lead.first, lead.frame()),
            Some(n) if words[0].dsp => (true, 1, n.min(MOST)),
            Some(n) => (words[0].left_high, n.min(MOST) / 2, n.min(MOST)),
            None => return nothing(),
        };
        if first == 0 || first >= frame {
            return nothing(); // it never changes
        }
        // Where LRCK gets to that level, and how long it stays.
        let edge = |level: bool| if level == high { (0, first) } else { (first, frame - first) };
        // What is on a wire at each SCLK of the frame.
        let wire = |bits: &mut dyn Iterator<Item = (u32, usize, u32)>| {
            let mut wire: Bits = vec![None; frame as usize];
            for (at, word, bit) in bits.filter(|(at, ..)| *at < 2 * frame) {
                wire[(at % frame) as usize] = Some((word, bit));
            }
            wire
        };
        // The codec's words: where the bits of each are, those that there is room for.
        let codec = |w: Words, right: bool| {
            let (at, long) = if w.dsp { (edge(true).0, frame) } else { edge(w.left_high != right) };
            let skip = if w.dsp && right { w.bits } else { 0 };
            (0..w.bits).map(move |bit| (bit + skip < long).then_some(at + w.after + skip + bit))
        };
        let p4 = |side: Side, slot: u32, bit: u32| {
            // The one that leads starts its own frames; the other follows LRCK.
            let from = if self.leads { 0 } else { edge(side.high).0 };
            from + side.at(slot, bit)
        };
        let sent = wire(
            &mut (0..self.tx.slots)
                .filter(|_| self.sends)
                .flat_map(|s| (0..self.tx.bits).map(move |bit| (p4(self.tx, s, bit), s as usize, bit))),
        );
        let given = wire(&mut [false, true].into_iter().filter(|_| self.hears).flat_map(|right| {
            let at = codec(words[1], right).enumerate();
            at.filter_map(move |(bit, at)| Some((at?, usize::from(right), bit as u32)))
        }));
        let on = |wire: &Bits, at: u32| wire[(at % frame) as usize];
        Reads {
            codec: [false, true].map(|right| codec(words[0], right).map(|at| on(&sent, at?)).collect()),
            p4: (0..self.rx.slots)
                .map(|s| (0..self.rx.bits).map(|bit| on(&given, p4(self.rx, s, bit))).collect())
                .collect(),
        }
    }
}

/// The word that @bits make of the other end's @words, all of them fractions
/// of full scale; each of those has so many bits as @of.
pub fn word(bits: &Bits, words: &[f64], of: u32) -> f64 {
    let bit = |(word, bit): (usize, u32)| {
        let v = words.get(word).map_or(0, |v| (v * (1u64 << (of - 1)) as f64) as i64);
        // Under its last bit there is nothing.
        bit < of && v >> (of - 1 - bit) & 1 != 0
    };
    let sum = bits.iter().fold(0i64, |sum, b| sum << 1 | i64::from(b.is_some_and(bit)));
    let n = bits.len() as u32;
    (sum << (64 - n) >> (64 - n)) as f64 / (1u64 << (n - 1)) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 bits in stereo, MCLK 256 a frame, as ESP-IDF sets I2S0 for them;
    /// @shift is Philips' SCLK of delay, and @mclk has it on its pad.
    fn wires(shift: bool, mclk: bool, clocks: bool) -> Wires {
        let conf = 1 << 2 | u32::from(shift) << 13 | 1 << 15 | 7 << 21;
        let mut unit = vec![0; 14];
        (unit[0], unit[1]) = (conf | 1 << 3, conf);
        (unit[2], unit[3]) = (15 << 27 | 15 << 14 | 15, 15 << 27 | 15 << 14 | 15);
        (unit[12], unit[13]) = (1 << 16, 1 << 16);
        let off = NO_SIGNAL as u32;
        let (sclk, lrck) = if clocks { (25, 27) } else { (off, off) };
        let pads = vec![sclk, off, if mclk { 26 } else { off }, lrck, 28];
        let mut ins = vec![0; 13];
        ins[0] = 0x80 | PIN_ASDOUT;
        Wires::read(&[vec![u32::MAX], pads, ins, unit, vec![0; 14], vec![0; 14]]).unwrap()
    }

    /// The codec's words of 16 bits, I2S or left-justified.
    fn words(justified: bool) -> [Words; 2] {
        [Words { bits: 16, after: u32::from(!justified), left_high: justified, dsp: false }; 2]
    }

    #[test]
    fn two_ends_that_agree_read_what_was_sent() {
        let w = wires(true, true, true);
        assert_eq!((w.mclk, w.leads, w.frame(), w.pdm()), (Some(256), true, 32, false));
        let r = w.reads(words(false), None);
        assert_eq!(r.codec.each_ref().map(|b| word(b, &[0.25, -0.5], 16)), [0.25, -0.5]);
        assert_eq!(r.p4.iter().map(|b| word(b, &[-0.125, 0.75], 16)).collect::<Vec<_>>(), [-0.125, 0.75]);
    }

    #[test]
    fn a_format_that_is_not_the_codec_s_is_a_bit_off() {
        // As on the real one: twice as loud there, and noise at full scale here.
        let r = wires(false, true, true).reads(words(false), None);
        assert_eq!(word(&r.codec[0], &[0.125, 0.0], 16), 0.25);
        let odd = 1.0 / 32768.0;
        assert_eq!(word(&r.p4[0], &[0.25, odd], 16), -1.0 + 0.125, "its sign is the last bit of the other word");
        // Left-justified has its left word at LRCK's other level.
        let r = wires(false, true, true).reads(words(true), None);
        assert_eq!(r.codec.each_ref().map(|b| word(b, &[0.25, -0.5], 16)), [-0.5, 0.25]);
    }

    #[test]
    fn with_no_clock_nothing_is_read() {
        assert_eq!(wires(true, false, true).mclk, Some(0));
        let w = wires(true, true, false);
        assert!(!w.leads);
        assert!(w.reads(words(false), None).codec.iter().flatten().all(Option::is_none));
        // Unless the codec gives them.
        assert_eq!(word(&w.reads(words(false), Some(32)).codec[0], &[0.25, 0.0], 16), 0.25);
    }
}
