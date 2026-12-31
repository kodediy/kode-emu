//! The chip with its framing aside. In the stream modes the FIFO is the
//! modulation, bit by bit, and what the receiver finds. In the transparent
//! mode MOSI is the modulation and MISO what the receiver finds, as they are.
//!
//! What the data sheet does not say, and is taken so: that MISO is high while
//! the subcarrier's cycle, or the reader's modulation, is; that a bit of the
//! BPSK stream is a one while the phase is that of the start, and lasts as
//! many pulses as the other stream's.

use super::super::wave::{self, Load, Wave};
use super::*;

/// MOSI and what it has modulated so far.
#[derive(Debug, Clone, Default)]
pub(super) struct Transparent {
    level: bool,
    /// When it last changed, and when what is in @wave began.
    changed: u64,
    began: u64,
    wave: Wave,
    /// When to see what it was.
    due: Option<u64>,
}

/// After so long with no change, what was going out is not going on.
const FORGETS: u64 = 70_000;

impl Transparent {
    pub fn next(&self) -> Option<u64> {
        self.due
    }
}

/// Cards that answer at once, as one signal: when each of its stretches with
/// load starts, and how long it lasts.
fn together(all: impl Iterator<Item = (u64, Wave)>) -> Vec<(u64, u64)> {
    let mut highs: Vec<(u64, u64)> =
        all.flat_map(|(at, w)| w.highs().into_iter().map(move |(t, len)| (at + t, len))).collect();
    highs.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for (t, len) in highs {
        match out.last_mut() {
            Some(last) if t <= last.0 + last.1 => last.1 = last.1.max(t + len - last.0),
            _ => out.push((t, len)),
        }
    }
    out
}

impl St25r3916 {
    /// MOSI's changes while the transparent mode is on, each at its time in
    /// ns; one that is yet to come is kept.
    pub fn mosi(&mut self, at_ns: u64, level: bool) {
        self.later(periods(at_ns).max(self.now), Later::Mosi(level));
    }

    /// What MISO does in the transparent mode, each change at its time in ns,
    /// since the last call.
    pub fn take_miso(&mut self) -> Vec<(u64, bool)> {
        std::mem::take(&mut self.miso).into_iter().map(|(t, on)| (nanoseconds(t), on)).collect()
    }

    pub(super) fn mosi_is(&mut self, level: bool) {
        let now = self.now;
        // As a card, its answers are of cycles; as a reader, of whole bits.
        let target = self.is_target() && !self.active();
        let Some(t) = &mut self.transparent else { return };
        if level == t.level {
            return;
        }
        if level && t.wave == Wave::default() {
            t.began = now;
        } else {
            t.wave.push(now - t.changed, t.level);
        }
        (t.level, t.changed) = (level, now);
        // ISO 15693's pulses can be the furthest apart.
        let long = t.wave.highs().first().is_some_and(|h| (51..=145).contains(&h.1));
        let wait = if target {
            300
        } else if long {
            1_200
        } else {
            512
        };
        t.due = (!level).then_some(now + wait);
    }

    /// MOSI has been quiet for a while: if a frame has ended, it is heard.
    pub(super) fn transparent_due(&mut self) {
        let target = self.is_target() && !self.active();
        let (depth, asked, now) = (self.depth(), self.question, self.now);
        let Some(t) = &mut self.transparent else { return };
        let frame = if target {
            asked.and_then(|(_, tech, _)| wave::answer_heard(&t.wave, tech))
        } else {
            wave::heard(&t.wave, depth)
        };
        let began = t.began;
        if frame.is_none() && now < t.changed + FORGETS {
            t.due = Some(t.changed + FORGETS);
            return;
        }
        (t.wave, t.due) = (Wave::default(), None);
        let Some(f) = frame else { return };
        let end = began + f.time();
        if target {
            self.loads_with(end, f);
        } else if self.radiates() {
            self.asks(end, &f);
        }
    }

    /// The cards' answers on MISO.
    pub(super) fn loads_miso(&mut self, end: u64, answers: &[Answer]) {
        if answers.is_empty() || !self.hears() {
            return;
        }
        self.listens();
        let highs = together(answers.iter().map(|a| {
            let (loads, before) = wave::answered(&a.frame);
            ((end + a.after).saturating_sub(before), wave::cycles(&loads))
        }));
        self.miso.extend(highs.into_iter().flat_map(|(t, len)| [(t, true), (t + len, false)]));
    }

    /// The other's field on MISO, as a card has it.
    pub(super) fn field_miso(&mut self, f: &Frame) {
        if self.hears() && self.is_target() {
            let now = self.now;
            self.miso.extend(
                wave::sent(f).highs().into_iter().flat_map(|(t, len)| [(now + t, true), (now + t + len, false)]),
            );
        }
    }

    /// The frame that a stream is, if a card would know it.
    pub(super) fn streamed(&self, bytes: &[u8], bits: usize) -> Option<Frame> {
        let stx = self.regs[STREAM] & 7;
        if stx > 3 {
            return None;
        }
        let each = 128 >> stx;
        // ISO 15693's pulses can be told to be shorter.
        let p_len = u64::from(self.regs[ISO14443A] >> 1 & 0xF);
        let low = if stx == 0 && self.speaks() == Speaks::Pulses && p_len >= 10 { 8 * p_len } else { each };
        let mut w = Wave::default();
        for i in 0..bits.min(bytes.len() * 8) {
            let one = bytes[i / 8] >> (i % 8) & 1 == 1;
            w.push(low, one);
            w.push(each - low, false);
        }
        wave::heard(&w, self.depth())
    }

    /// The cards' answers as the stream modes report them.
    pub(super) fn to_stream(&self, end: u64, answers: &[Answer]) -> Option<(u64, OnAir)> {
        let v = self.regs[STREAM];
        let phases = self.speaks() == Speaks::Phases;
        let cycle = match (phases, v >> 5 & 3) {
            (false, 1) => 32,
            (true, 0) => 16,
            _ => return None,
        };
        let each = cycle << (v >> 3 & 3);
        let all: Vec<(u64, Vec<bool>)> = answers
            .iter()
            .map(|a| {
                let (loads, before) = wave::answered(&a.frame);
                let skips = if phases { self.pulses_to_see(a.frame.rate) * 16 } else { 0 };
                let mut bits = wave::reported(&loads, cycle, each, phases);
                bits.drain(..((skips / each) as usize).min(bits.len()));
                ((end + a.after).saturating_sub(before) + skips, bits)
            })
            .collect();
        let start = all.iter().map(|a| a.0).min()?;
        let mut bits: Vec<bool> = vec![];
        for (at, said) in all {
            let from = ((at - start) / each) as usize;
            bits.resize(bits.len().max(from + said.len()), false);
            said.iter().enumerate().for_each(|(i, b)| bits[from + i] |= b);
        }
        // It begins where there is something.
        let quiet = bits.iter().position(|b| *b)?;
        bits.drain(..quiet);
        Some((start + quiet as u64 * each, OnAir::Stream(bits, each)))
    }

    /// How many pulses of a card's phase it takes to see that there is one.
    pub(super) fn pulses_to_see(&self, rate: u8) -> u64 {
        match (rate, self.regs_b[B_CORRELATOR] & 8 != 0) {
            (0, true) => 33,
            (0, false) | (_, true) => 17,
            _ => 9,
        }
    }

    /// A stream begins to come in, in whole bytes: the last one's rest is
    /// with nothing.
    pub(super) fn streams(&mut self, bits: &[bool], each: u64) {
        if self.sending.is_some() || !self.hears() {
            return;
        }
        let bytes: Vec<u8> =
            bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, b)| v | u8::from(*b) << i)).collect();
        let byte = 8 * each;
        self.coming = Some(Coming {
            taken: 0,
            at: self.now + byte,
            byte,
            ends: self.now + byte * bytes.len() as u64,
            bytes,
            last: 0,
            errors: [0; 4],
            clash: None,
        });
        self.starts_coming(None);
    }

    /// What it loads the other's field with, at the pin for a transistor
    /// outside, if it is told to: when it starts, and each change after.
    pub fn ext_lm(&self) -> Option<(u64, Vec<(u64, bool)>)> {
        let aux = self.regs_b[B_AUX_MOD];
        let (start, f) = self.loaded.as_ref().filter(|_| aux & 0x20 != 0)?;
        let turned = aux & 0x40 != 0;
        let (loads, before) = wave::answered(f);
        let edges = wave::cycles(&loads).edges();
        let start = start.saturating_sub(before);
        Some((nanoseconds(start), edges.into_iter().map(|(t, on)| (nanoseconds(t), on != turned)).collect()))
    }
}

/// Whether there is load at @t of an answer, at all or at its cycles.
pub(super) fn loaded_at(f: &Frame, t: u64, cycles: bool) -> bool {
    let (loads, _) = wave::answered(f);
    let mut end = 0;
    for (len, load) in loads {
        if t < end + len {
            return match load {
                Load::Quiet => false,
                Load::Full => true,
                Load::Sub(period, turned) => !cycles || ((t - end) % period < period / 2) != turned,
            };
        }
        end += len;
    }
    false
}
