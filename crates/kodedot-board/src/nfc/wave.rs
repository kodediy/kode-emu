//! Frames as the signal they are: when the reader lowers its field, and when
//! the card loads it. It is what an app handles when it leaves the chip's
//! framing aside, in its stream modes and in the transparent one, and codes
//! and decodes by itself. Times are in periods of the carrier.

use super::air::{Frame, Tech};
use super::tag::{from_air, to_air};

/// A signal of two levels: how long each lasts, one after another. The high
/// one is the field lowered, or loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wave {
    runs: Vec<(u64, bool)>,
}

impl Wave {
    pub fn push(&mut self, len: u64, high: bool) {
        match self.runs.last_mut() {
            _ if len == 0 => {}
            Some(last) if last.1 == high => last.0 += len,
            _ => self.runs.push((len, high)),
        }
    }

    /// Each stretch that is high: when it starts, and how long it lasts.
    pub fn highs(&self) -> Vec<(u64, u64)> {
        let mut t = 0;
        let mut out = vec![];
        for (len, high) in &self.runs {
            if *high {
                out.push((t, *len));
            }
            t += len;
        }
        out
    }

    /// Each change: when, and what it is from then on.
    pub fn edges(&self) -> Vec<(u64, bool)> {
        let mut t = 0;
        let mut out = vec![];
        for (len, high) in &self.runs {
            out.push((t, *high));
            t += len;
        }
        out.push((t, false));
        out
    }
}

/// Whether @t is in one of these stretches, which are in order.
fn high(highs: &[(u64, u64)], t: u64) -> bool {
    let after = highs.partition_point(|h| h.0 <= t);
    after > 0 && t < highs[after - 1].0 + highs[after - 1].1
}

fn bits_of(bytes: &[u8]) -> impl Iterator<Item = bool> + '_ {
    bytes.iter().flat_map(|b| (0..8).map(move |k| b >> k & 1 == 1))
}

fn bytes_of(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i)).collect()
}

/// How deep the field has to be lowered for each kind of card, in percent.
pub fn takes(tech: Tech, rate: u8, depth: u8) -> bool {
    match tech {
        // At 848 kbit/s its pauses are too short for the field to go.
        Tech::A if rate == 3 => depth >= 40,
        Tech::A | Tech::Topaz => depth >= 80,
        Tech::B | Tech::F => (5..=60).contains(&depth),
        Tech::V => depth >= 8,
    }
}

// ---- What a reader sends ----

/// A reader's frame, as the card gets it.
pub fn sent(f: &Frame) -> Wave {
    let etu = 128 >> f.rate.min(3);
    let mut w = Wave::default();
    match f.tech {
        Tech::A => miller(&mut w, &to_air(f), f.rate),
        Tech::Topaz => {
            // The first byte is seven bits, as a REQA; each goes by itself.
            for (i, b) in f.bytes.iter().enumerate() {
                let bits: Vec<bool> = bits_of(&[*b]).take(if i == 0 { 7 } else { 8 }).collect();
                miller(&mut w, &bits, 0);
            }
        }
        Tech::B => {
            w.push(10 * etu, true);
            w.push(2 * etu, false);
            for b in &f.bytes {
                w.push(etu, true);
                bits_of(&[*b]).for_each(|one| w.push(etu, !one));
                w.push(etu, false);
            }
            w.push(10 * etu, true);
        }
        Tech::F => felica(f).into_iter().for_each(|low| w.push(etu / 2, low)),
        Tech::V => {
            let mut slots = if f.slot { vec![] } else { vec![0x21] };
            for b in &f.bytes {
                slots.extend((0..4).map(|i| 0x02 << (2 * (b >> (2 * i) & 3))));
            }
            slots.push(0x04);
            bits_of(&slots).for_each(|low| w.push(128, low));
        }
    }
    w
}

/// ISO 14443-A's coding: a pause in the middle of a one, at the start of a
/// zero that does not come after a one, and at that of the frame.
fn miller(w: &mut Wave, bits: &[bool], rate: u8) {
    let etu = 128 >> rate.min(3);
    let pause = [35, 18, 9, 5][usize::from(rate.min(3))];
    let mut before = true;
    for (i, one) in std::iter::once(false).chain(bits.iter().copied()).chain([false, false]).enumerate() {
        // Its start, the bits, and the zero of its end with nothing after.
        if i == 0 || !one && !before && i < bits.len() + 2 {
            w.push(pause, true);
            w.push(etu - pause, false);
        } else if one {
            w.push(etu / 2, false);
            w.push(pause, true);
            w.push(etu / 2 - pause, false);
        } else {
            w.push(etu, false);
        }
        before = one;
    }
}

/// FeliCa's halves of bit, preamble and all: a zero is low and then high.
fn felica(f: &Frame) -> Vec<bool> {
    let bytes = [&[0; 6][..], &[0xB2, 0x4D], &f.bytes].concat();
    bytes.iter().flat_map(|b| (0..8).rev().map(move |k| b >> k & 1 == 1)).flat_map(|one| [!one, one]).collect()
}

/// The frame that a reader's signal is, for whatever card knows it: by how
/// long the first pause is, and how deep they are.
pub fn heard(w: &Wave, depth: u8) -> Option<Frame> {
    let lows = w.highs();
    let (tech, rate) = match lows.first()?.1 {
        ..=6 => (Tech::A, 3),
        7..=13 => (Tech::A, 2),
        14..=25 if depth >= 80 => (Tech::A, 1),
        14..=25 => (Tech::F, 2),
        26..=50 if depth >= 80 => (Tech::A, 0),
        26..=50 => (Tech::F, 1),
        51..=145 => (Tech::V, 0),
        146..=190 => (Tech::B, 3),
        300..=370 => (Tech::B, 2),
        600..=740 => (Tech::B, 1),
        1_200..=1_480 => (Tech::B, 0),
        _ => return None,
    };
    if !takes(tech, rate, depth) {
        return None;
    }
    match tech {
        Tech::A | Tech::Topaz => from_miller(&lows, rate),
        Tech::B => from_b(&lows, rate),
        Tech::F => from_f(&lows, rate),
        Tech::V => from_v(&lows),
    }
}

fn from_miller(lows: &[(u64, u64)], rate: u8) -> Option<Frame> {
    let half = 64 >> rate;
    let mut frames = vec![];
    let mut rest = lows;
    while let Some((start, _)) = rest.first() {
        // Which halves of a bit have a pause, from the frame's start on.
        let mut bits = vec![];
        let (mut one, mut quiet) = (false, false);
        let mut used = 1;
        for k in 1.. {
            let half_of = |i: usize| rest.get(i).map(|p| (p.0 - start + half / 2) / half);
            let next = half_of(used);
            if next == Some(2 * k) && !one || next == Some(2 * k + 1) {
                one = next == Some(2 * k + 1);
                bits.push(one);
                quiet = false;
                used += 1;
            } else if one {
                (one, quiet) = (false, true);
                bits.push(false);
            } else if quiet || bits.last() == Some(&false) || bits.is_empty() {
                // Nothing where a zero would have its pause: it has ended.
                break;
            }
        }
        // The last zero is that of the end.
        bits.pop();
        if bits.is_empty() {
            return None;
        }
        frames.push(bits);
        rest = &rest[used..];
    }
    if frames.len() > 1 {
        let whole = frames[0].len() == 7 && frames[1..].iter().all(|f| f.len() == 8);
        let bytes = frames.iter().map(|f| bytes_of(f)[0]).collect();
        return whole.then(|| Frame::new(Tech::Topaz, bytes));
    }
    Some(from_air(&frames[0]).at(rate))
}

fn from_b(lows: &[(u64, u64)], rate: u8) -> Option<Frame> {
    let etu = 128 >> rate;
    let mut bytes = vec![];
    let mut t = lows[0].0 + lows[0].1;
    loop {
        // The next character starts where the field goes down.
        let start = lows.iter().find(|l| l.0 >= t)?.0;
        let bit = |k: u64| !high(lows, start + k * etu + etu / 2);
        if (1..10).all(|k| !bit(k)) {
            break;
        }
        if !bit(9) {
            return None;
        }
        bytes.push((0..8).fold(0, |v, k| v | u8::from(bit(k + 1)) << k));
        t = start + 9 * etu + etu / 4;
    }
    (!bytes.is_empty()).then(|| Frame::new(Tech::B, bytes).at(rate))
}

fn from_f(lows: &[(u64, u64)], rate: u8) -> Option<Frame> {
    let half = 64 >> rate;
    let start = lows[0].0;
    let end = lows.last()?;
    let n = (end.0 + end.1 - start) / half + 2;
    let halves: Vec<bool> = (0..n).map(|k| high(lows, start + k * half + half / 2)).collect();
    // Which half a bit starts at, and which way round it is, its preamble says.
    for (skip, turned) in [(0, false), (1, true)] {
        let bits: Vec<bool> = halves[skip..].as_chunks::<2>().0.iter().map(|h| h[1] != turned).collect();
        let whole = |bits: &[bool]| -> Vec<u8> {
            bits.as_chunks::<8>().0.iter().map(|e| e.iter().fold(0, |v, b| v << 1 | u8::from(*b))).collect()
        };
        let Some(first) = bits.iter().position(|b| *b) else { continue };
        // It begins with a one, that of B2.
        if first < 40 || whole(&bits[first..]).get(..2) != Some(&[0xB2, 0x4D]) {
            continue;
        }
        let bytes = whole(&bits[first + 16..]);
        let len = usize::from(*bytes.first()?) + 2;
        return bytes.get(..len).map(|b| Frame::new(Tech::F, b.to_vec()).at(rate));
    }
    None
}

/// ISO 15693's pulses, in slots of 128/fc.
fn from_v(lows: &[(u64, u64)]) -> Option<Frame> {
    if lows.len() == 1 {
        return Some(Frame { slot: true, ..Frame::new(Tech::V, vec![]) });
    }
    let slots: Vec<usize> = lows.iter().map(|l| ((l.0 - lows[0].0 + 64) / 128) as usize).collect();
    let body = &slots[2..];
    let (eof, body) = body.split_last()?;
    let bytes = match slots[1] {
        5 => {
            if *eof != 8 + 8 * body.len() + 2 || body.len() % 4 != 0 {
                return None;
            }
            let pair = |(i, s): (usize, &usize)| {
                let at = s.checked_sub(8 + 8 * i).filter(|at| at % 2 == 1 && *at < 8)?;
                Some((at / 2) as u8)
            };
            let pairs = body.iter().enumerate().map(pair).collect::<Option<Vec<u8>>>()?;
            pairs.chunks(4).map(|c| c.iter().enumerate().fold(0, |v, (i, p)| v | p << (2 * i))).collect()
        }
        7 => {
            if *eof != 8 + 512 * body.len() + 2 {
                return None;
            }
            let one = |(i, s): (usize, &usize)| {
                let at = s.checked_sub(8 + 512 * i).filter(|at| at % 2 == 1 && *at < 512)?;
                Some((at / 2) as u8)
            };
            body.iter().enumerate().map(one).collect::<Option<Vec<u8>>>()?
        }
        _ => return None,
    };
    Some(Frame::new(Tech::V, bytes))
}

// ---- What a card answers ----

/// How a card loads the field for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Quiet,
    /// With a subcarrier, so many periods each cycle, that is the other way round or not.
    Sub(u64, bool),
    /// All the time.
    Full,
}

/// A card's answer, and what goes before its first bit: ISO 14443-B's
/// subcarrier alone (TR1), which is not in the frame's time.
pub fn answered(f: &Frame) -> (Vec<(u64, Load)>, u64) {
    let etu = 128 >> f.rate.min(3);
    let mut out = vec![];
    let mut before = 0;
    // Phase shifts of 848 kHz: a one is that of the start.
    let phase = |one: bool| (etu, Load::Sub(16, !one));
    match f.tech {
        Tech::A | Tech::Topaz if f.rate == 0 => {
            let bits = if f.tech == Tech::A { to_air(f) } else { bits_of(&f.bytes).collect() };
            for one in std::iter::once(true).chain(bits) {
                let halves = [(64, Load::Sub(16, false)), (64, Load::Quiet)];
                out.extend(if one { halves } else { [halves[1], halves[0]] });
            }
        }
        Tech::A | Tech::Topaz => {
            let mut bits = to_air(f);
            if let Some(b) = bits.last_mut() {
                *b = !*b;
            }
            before = 32 * 16;
            out.push((before, Load::Sub(16, false)));
            out.extend(std::iter::once(false).chain(bits).map(phase));
        }
        Tech::B => {
            before = 10 * 128;
            out.push((before, Load::Sub(16, false)));
            out.push((10 * etu, Load::Sub(16, true)));
            out.push((2 * etu, Load::Sub(16, false)));
            for b in &f.bytes {
                out.push(phase(false));
                out.extend(bits_of(&[*b]).map(phase));
                out.push(phase(true));
            }
            out.push((10 * etu, Load::Sub(16, true)));
        }
        Tech::F => {
            out.extend(felica(f).into_iter().map(|low| (etu / 2, if low { Load::Full } else { Load::Quiet })));
        }
        Tech::V => {
            let half = if f.rate == 0 { 256 } else { 1024 };
            let mut halves = vec![false, false, false, true, true, true, false, true];
            bits_of(&f.bytes).for_each(|one| halves.extend([!one, one]));
            halves.extend([true, false, true, true, true, false, false, false]);
            out.extend(halves.into_iter().map(|h| (half, if h { Load::Sub(32, false) } else { Load::Quiet })));
        }
    }
    (out, before)
}

/// The answer as a comparator sees it: every cycle of its subcarrier.
pub fn cycles(loads: &[(u64, Load)]) -> Wave {
    let mut w = Wave::default();
    for (len, load) in loads {
        match load {
            Load::Quiet => w.push(*len, false),
            Load::Full => w.push(*len, true),
            Load::Sub(period, turned) => {
                for _ in 0..len / period {
                    w.push(period / 2, !turned);
                    w.push(period / 2, *turned);
                }
            }
        }
    }
    w
}

/// The answer as the stream modes report it, a bit for each @period: whether
/// there is a subcarrier of @cycle, or, with @phase, which way round it is.
pub fn reported(loads: &[(u64, Load)], cycle: u64, period: u64, phase: bool) -> Vec<bool> {
    let mut bits = vec![];
    let (mut start, mut next) = (0, period / 2);
    for (len, load) in loads {
        while next < start + len {
            bits.push(match load {
                Load::Sub(c, turned) if *c == cycle => !(phase && *turned),
                _ => false,
            });
            next += period;
        }
        start += len;
    }
    bits
}

/// What a card's load of the field says to a reader, for the card that an
/// app plays by itself: ISO 14443-A at 106 kbit/s and FeliCa, whose bits are
/// halves with and without load.
pub fn answer_heard(w: &Wave, asked: Tech) -> Option<Frame> {
    let highs = w.highs();
    let start = highs.first()?.0;
    match asked {
        Tech::A => {
            // A half of a bit has its subcarrier or not, whatever its phase.
            let any = |k: u64| {
                let (from, to) = (start + 64 * k + 12, start + 64 * k + 52);
                highs.iter().filter(|h| h.0 >= from && h.0 < to).count() >= 2
            };
            let mut bits = vec![];
            for k in 0.. {
                match (any(2 * k), any(2 * k + 1)) {
                    (true, false) => bits.push(true),
                    (false, true) => bits.push(false),
                    (false, false) => break,
                    (true, true) => return None,
                }
            }
            (bits.first() == Some(&true) && bits.len() > 1).then(|| from_air(&bits[1..]))
        }
        Tech::F => [2, 1].into_iter().find_map(|rate| from_f(&highs, rate)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_s_signal_is_the_frame_it_was() {
        let short = Frame::short(7, 0x26);
        assert_eq!(heard(&sent(&short), 100), Some(short));
        for (tech, rates, depth) in
            [(Tech::A, 0..=3, 100), (Tech::B, 0..=3, 12), (Tech::F, 1..=2, 12), (Tech::V, 0..=0, 20)]
        {
            for rate in rates {
                for d in [&[4, 0x00, 0xFF, 0x5A][..], &[2, 0x80], &[4, 1, 0x55, 0]] {
                    let f = Frame::crc(tech, d).at(rate);
                    assert_eq!(heard(&sent(&f), depth), Some(f.clone()), "{tech:?} {rate}");
                    let other = if depth == 100 { 12 } else { 0 };
                    assert_eq!(heard(&sent(&f), other).filter(|g| *g == f && rate < 3), None, "as deep as it must");
                }
            }
        }
        let f = Frame::crc(Tech::Topaz, &[0x78, 0, 0, 1, 2, 3, 4]);
        assert_eq!(heard(&sent(&f), 100), Some(f));
        let slot = Frame { slot: true, ..Frame::new(Tech::V, vec![]) };
        assert_eq!(heard(&sent(&slot), 100), Some(slot));
    }

    #[test]
    fn a_card_s_load_is_the_answer_it_was() {
        for f in [
            Frame::new(Tech::A, vec![0x44, 0x00]),
            Frame::crc(Tech::A, &[0x20]),
            Frame::crc(Tech::F, &[4, 7, 0, 1]).at(1),
            Frame::crc(Tech::F, &[4, 7, 0, 1]).at(2),
        ] {
            let (loads, _) = answered(&f);
            assert_eq!(answer_heard(&cycles(&loads), f.tech), Some(f));
        }
    }
}
