//! The Kode Dot's 125 kHz front end, as the circuit it is, and what is in
//! front of it: a card, another reader's field, or any load at all.
//!
//! It has no chip. The app drives a half bridge (GPIO47) that feeds a tuned
//! antenna; whatever is in front loads that antenna; a peak detector follows
//! the voltage on it, and an amplifier hands the changes to the converter on
//! GPIO54. A transistor (GPIO45, which its pull-up turns on) empties the
//! detector and so loads the antenna: off to read, and moved to be a card. A
//! comparator (GPIO46) squares the field a reader makes. So any program that
//! moves those pins gets what the pins would give, whichever cards it knows.
//!
//! [`Circuit`] steps once a period of the carrier; [`Rfid`] keeps what it
//! gives queued on the converter's pad a little ahead of the chip's clock, and
//! goes back when a pin moves, to do again what it had taken for granted.
//!
//! The antenna is as Kode measured its final one: what it is tuned to, its Q,
//! the voltage it reaches and how much a card held to it takes away. A card is
//! always that near. Not here: GPIO46 with the Dot's own carrier on,
//! which would be a quarter of a million edges a second for nobody.

pub mod code;
mod t5577;

use std::collections::VecDeque;

use code::{Emitter, Modulation, Said};
use cosim::{analog_drive, analog_wave, pulse_drive};
pub use t5577::T5577;

/// The half bridge's input: the carrier.
pub const PIN_CARRIER: u8 = 47;
/// The amplifier's output, into ADC2.
pub const PIN_ENVELOPE: u8 = 54;
/// The transistor that loads the antenna; high, or let go, it does.
pub const PIN_PULL: u8 = 45;
/// A reader's field, squared.
pub const PIN_FIELD: u8 = 46;

/// What the antenna is tuned to, in kHz, and how sharply.
const TUNED_KHZ: f64 = 129.6;
const Q: f64 = 3.8;
/// The peak at the detector with the carrier in tune, in volts, and with a
/// reader's field instead.
const PEAK: f64 = 11.3;
const INDUCED: f64 = 4.2;
/// How much of it a card's load takes away. A pet's chip has a far smaller
/// coil: how much smaller its share is, is assumed.
const LOADS: f64 = 0.11;
const CHIP_LOADS: f64 = 0.04;
/// How much the Dot's own transistor does.
const PULLS: f64 = 0.3;
/// A card has its clock from this share of the peak on.
const WAKES: f64 = 0.25;
/// The time constants, in ns: the detector's, let to discharge and through
/// the transistor; the filter's after it; the coupling's.
const HOLDS: f64 = 1_551_000.0;
const EMPTIES: f64 = 1_550.0;
const FILTERS: f64 = 5_100.0;
const COUPLES: f64 = 100_000_000.0;
/// How far the amplifier's input goes from its middle before it clamps.
const CLAMPS: f64 = 1.95;
/// The amplifier, with its middle and its top, and the divider after it.
const GAIN: f64 = 570.0;
const MIDDLE: f64 = 1.65;
const TOP: f64 = 3.3;
const DIVIDES: f64 = 0.377;

/// The bridge has stopped, with no edge for so long; and what is told of the
/// pins comes no later than this.
const SILENT_NS: u64 = 25_000;
const TOLD_NS: u64 = 2_500_000;

/// The clock while nothing drives the antenna.
const IDLE_NS: u64 = 8_000;
/// Slower or faster than this on the bridge does not get into the antenna.
const CARRIERS_NS: std::ops::RangeInclusive<u64> = 3_000..=20_000;

/// What is in front of the antenna.
#[derive(Debug, Clone, Default)]
pub enum Front {
    #[default]
    Nothing,
    /// A card that only says what it is.
    Card(Emitter),
    /// One that can be written.
    Blank(Box<T5577>),
    /// Any load, on and off for so many us each, over and over.
    Load(Vec<u32>),
    /// A reader's field, in kHz.
    Reader(f64),
}

impl Front {
    pub fn em4100(id: [u8; 5]) -> Front {
        Front::Card(Emitter::new(code::em4100(id), 64, Modulation::Manchester))
    }

    /// HID Prox, by the 44 bits readers tell of.
    pub fn hid(raw: u64) -> Front {
        Front::Card(Emitter::new(code::hid(raw), 50, Modulation::Fsk { one: 10, zero: 8 }))
    }

    pub fn fdx_b(country: u16, animal: u64) -> Front {
        Front::Card(Emitter::new(code::fdx_b(country, animal), 32, Modulation::Biphase { ones: false }))
    }
}

#[derive(Debug, Clone)]
struct Circuit {
    front: Front,
    /// The bridge's period, and how much of its first harmonic is there.
    carrier: Option<(u64, f64)>,
    pull: bool,
    /// Where the played load is: which width, and how much of it is gone.
    played: (usize, u64),
    awake: bool,
    /// On the antenna, on the detector, after the filter, on the coupling.
    coil: f64,
    peak: f64,
    filtered: f64,
    coupled: f64,
}

impl Circuit {
    /// One period of the carrier: how long it is, and the voltage it leaves
    /// at the converter, in mV.
    fn step(&mut self) -> (u64, u32) {
        let (ns, drive) = match (&self.front, self.carrier) {
            (_, Some((ns, share))) => {
                let f = 1.0e6 / ns as f64 / TUNED_KHZ;
                (ns, PEAK * share / (1.0 + (Q * (f - 1.0 / f)).powi(2)).sqrt())
            }
            (Front::Reader(khz), None) => ((1.0e6 / khz) as u64, INDUCED),
            _ => (IDLE_NS, 0.0),
        };
        let field = self.coil > WAKES * PEAK;
        let loaded = match &mut self.front {
            Front::Card(card) => {
                if field && !self.awake {
                    card.restart();
                }
                field && card.step()
            }
            Front::Blank(card) => {
                // It keeps its charge for some time; past it, it starts over.
                let load = card.next(field);
                if card.is_out() {
                    card.wake();
                }
                load
            }
            Front::Load(widths) if !widths.is_empty() => {
                self.played.1 += ns;
                let width = u64::from(widths[self.played.0].max(1)) * 1000;
                if self.played.1 >= width {
                    self.played = ((self.played.0 + 1) % widths.len(), self.played.1 - width);
                }
                self.played.0.is_multiple_of(2)
            }
            _ => false,
        };
        self.awake = field;
        let loads = if matches!(&self.front, Front::Card(c) if matches!(c.modulation, Modulation::Biphase { .. })) {
            CHIP_LOADS
        } else {
            LOADS
        };
        let left = 1.0 - if loaded { loads } else { 0.0 } - if self.pull { PULLS } else { 0.0 };
        let t = ns as f64;
        // The antenna takes Q / pi periods to follow.
        self.coil += (drive * left - self.coil) * (1.0 - (-t * std::f64::consts::PI * TUNED_KHZ / Q / 1.0e6).exp());
        let empties = if self.pull { EMPTIES } else { HOLDS };
        let held = self.peak * (-t / empties).exp();
        self.peak = if self.pull { held } else { held.max(self.coil) };
        self.filtered += (self.peak - self.filtered) * (1.0 - (-t / FILTERS).exp());
        self.coupled += (self.filtered - self.coupled) * (t / COUPLES);
        self.coupled = self.coupled.clamp(self.filtered - CLAMPS, self.filtered + CLAMPS);
        (ns, self.volts())
    }

    fn volts(&self) -> u32 {
        let v = (MIDDLE + GAIN * (self.filtered - self.coupled)).clamp(0.0, TOP);
        (v * DIVIDES * 1000.0).round() as u32
    }

    /// Nothing moves in it, nor will until a pin does.
    fn still(&self) -> bool {
        let steady = matches!(self.front, Front::Nothing | Front::Reader(_)) || self.carrier.is_none();
        // Less than a tenth of a millivolt at the converter.
        steady && (self.filtered - self.coupled).abs() < 4.0e-7 && (self.peak - self.filtered).abs() < 1.0e-3
    }
}

/// How far ahead of the chip's clock the pad is set, and a piece of it.
const AHEAD_NS: u64 = 20_000_000;
const PIECE_NS: u64 = 2_000_000;
/// The same for the edges of a reader's field.
const EDGES_AHEAD_NS: u64 = 6_000_000;

/// What the chip plays on the transistor's pin by itself, from its memory.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub bits: Vec<bool>,
    /// Each bit's time. None: a period of the field in front, whose own
    /// carrier is the clock.
    pub bit_ns: Option<f64>,
    /// Over and over, or once.
    pub looped: bool,
}

/// The circuit against the chip's clock.
#[derive(Debug)]
pub struct Rfid {
    /// The circuit at the start of each piece queued, and at the end of them.
    known: VecDeque<(u64, Circuit)>,
    /// The voltage the pad was last left at.
    set: Option<u32>,
    edges_to: u64,
    /// The bridge's last edge.
    edge: u64,
    /// When a pin last moved.
    moved: u64,
    /// What the reader in front has heard: since when the antenna is as it
    /// is, and the runs before it, in ns.
    since: u64,
    runs: Vec<u32>,
    told: Option<Said>,
    said: Vec<Said>,
    /// A written card's count, and when it was written.
    writes: (u32, u64),
    written: bool,
    /// What the chip plays on the transistor's pin, since when, and how many
    /// bits have gone.
    playing: Option<(Played, u64, u64)>,
    /// Where the program itself has that pin.
    pin: bool,
}

impl Default for Rfid {
    fn default() -> Rfid {
        let rest = Circuit {
            front: Front::Nothing,
            carrier: None,
            pull: true,
            played: (0, 0),
            awake: false,
            coil: 0.0,
            peak: 0.0,
            filtered: 0.0,
            coupled: 0.0,
        };
        Rfid {
            known: VecDeque::from([(0, rest)]),
            set: None,
            edges_to: 0,
            edge: 0,
            moved: 0,
            since: 0,
            runs: vec![],
            told: None,
            said: vec![],
            writes: (0, 0),
            written: false,
            playing: None,
            pin: true,
        }
    }
}

impl Rfid {
    /// Back, or on, to @ns: what was queued from there on is to be done again.
    fn at(&mut self, ns: u64) -> &mut Circuit {
        (self.set, self.moved) = (None, ns);
        while self.known.len() > 1 && self.known.back().is_some_and(|(t, _)| *t > ns) {
            self.known.pop_back();
        }
        let (t, c) = self.known.back_mut().expect("never empty");
        while *t < ns && !c.still() {
            *t += c.step().0;
        }
        *t = (*t).max(ns);
        c
    }

    /// Something in front of the antenna, or nothing.
    pub fn put(&mut self, now: u64, front: Front) {
        self.writes = (0, 0);
        self.written = false;
        // What edges are already sent play out first.
        (self.told, self.since, self.edges_to) = (None, now, self.edges_to.max(now));
        self.runs.clear();
        let c = self.at(now);
        c.front = front;
        (c.awake, c.played) = (false, (0, 0));
    }

    /// The bridge's pin, as it moved from @now on: whatever moves it, a PWM or
    /// the program itself. Told every ms or so, after the fact.
    pub fn bridge(&mut self, now: u64, first: bool, widths_ns: &[u32]) {
        let mut t = now;
        if t > self.edge + SILENT_NS {
            self.stop();
        }
        let mut high = first;
        for run in widths_ns.split_inclusive(|w| u64::from(*w) > SILENT_NS) {
            let gap = run.last().is_some_and(|w| u64::from(*w) > SILENT_NS);
            let n = (run.len() - usize::from(gap)) & !1;
            if n > 0 {
                let sum = |from: usize| run[from..n].iter().step_by(2).map(|w| u64::from(*w)).sum::<u64>();
                let (ups, downs) = if high { (sum(0), sum(1)) } else { (sum(1), sum(0)) };
                self.carrier(t, (ups + downs) * 2 / n as u64, ups * 2 / n as u64);
            }
            let long: u64 = run.iter().map(|w| u64::from(*w)).sum();
            t += long;
            self.edge = t;
            high ^= run.len() % 2 != 0;
            if gap {
                self.edge -= run.last().map_or(0, |w| u64::from(*w));
                self.stop();
                self.edge = t;
            }
        }
        self.edge = t;
    }

    /// No edge since the last: the carrier went no further.
    fn stop(&mut self) {
        if let Some((_, Circuit { carrier: Some((period, _)), .. })) = self.known.back() {
            let end = self.edge + period / 2;
            self.at(end).carrier = None;
        }
    }

    /// A square wave on the bridge from @at on.
    fn carrier(&mut self, at: u64, period: u64, high: u64) {
        let on = CARRIERS_NS.contains(&period) && high > 0 && high < period;
        // A pulse's first harmonic, against a square wave's.
        let share = (std::f64::consts::PI * high as f64 / period.max(1) as f64).sin();
        let carrier = on.then_some((period, share));
        let was = self.known.back().and_then(|(_, c)| c.carrier);
        // The edges are told to the 62.5 ns.
        let same = |(p, s): (u64, f64)| on && p.abs_diff(period) * 50 < period && (s - share).abs() < 0.03;
        if was != carrier && !was.is_some_and(same) {
            self.at(at).carrier = carrier;
        }
    }

    /// The transistor's pin, as the program moved it from @now on.
    pub fn pull(&mut self, now: u64, first: bool, widths_ns: &[u32]) {
        self.pin = first == widths_ns.len().is_multiple_of(2);
        if self.playing.is_none() {
            self.pulled(now, first, widths_ns);
        }
    }

    /// What the chip plays on that pin from now on; None, the pin is the
    /// program's again.
    pub fn play(&mut self, now: u64, played: Option<Played>) {
        let played = played.filter(|p| !p.bits.is_empty());
        if self.playing.as_ref().map(|(p, ..)| p) == played.as_ref() {
            return;
        }
        self.sound(now);
        self.playing = played.map(|p| (p, now, 0));
        if self.playing.is_none() {
            self.pulled(now, self.pin, &[]);
        }
    }

    /// Is there a reader in front?
    pub fn is_read(&self) -> bool {
        matches!(self.known.back(), Some((_, Circuit { front: Front::Reader(_), .. })))
    }

    /// What is played, up to @now.
    fn sound(&mut self, now: u64) {
        let field = match self.known.back() {
            Some((_, Circuit { front: Front::Reader(khz), .. })) => Some(1.0e6 / khz),
            _ => None,
        };
        let Some((p, since, gone)) = &mut self.playing else {
            return;
        };
        // With no field there is no clock.
        let Some(ns) = p.bit_ns.or(field) else {
            return;
        };
        let time = |i: u64| *since + (i as f64 * ns) as u64;
        let all = p.bits.len() as u64;
        let end = (((now.saturating_sub(*since)) as f64 / ns) as u64).min(if p.looped { u64::MAX } else { all });
        if end <= *gone {
            return;
        }
        let level = |i: u64| p.bits[(i % all) as usize];
        let (start, first) = (time(*gone), level(*gone));
        let (mut from, mut widths) = (start, vec![]);
        for i in *gone + 1..end {
            if level(i) != level(i - 1) {
                widths.push((time(i) - from) as u32);
                from = time(i);
            }
        }
        *gone = end;
        self.pulled(start, first, &widths);
    }

    fn pulled(&mut self, now: u64, first: bool, widths_ns: &[u32]) {
        let (mut t, mut level) = (now, first);
        for i in 0..=widths_ns.len() {
            if self.known.back().is_some_and(|(_, c)| c.pull != level) {
                self.at(t).pull = level;
                self.runs.push(t.saturating_sub(self.since).min(u64::from(u32::MAX)) as u32);
                self.since = t;
            }
            t += u64::from(widths_ns.get(i).copied().unwrap_or(0));
            level = !level;
        }
        self.listen();
    }

    /// The reader in front: what it makes of the Dot's pulls.
    fn listen(&mut self) {
        let Some((_, Circuit { front: Front::Reader(khz), .. })) = self.known.back() else {
            self.runs.clear();
            return;
        };
        let period = 1.0e6 / khz;
        // Some 200 bits of the longest there are.
        const ENOUGH: u64 = 110_000_000;
        if self.runs.iter().map(|r| u64::from(*r)).sum::<u64>() < ENOUGH && self.runs.len() < 4096 {
            return;
        }
        let periods: Vec<u32> = self.runs.drain(..).map(|ns| (ns as f64 / period).round() as u32).collect();
        // A long silence is where a card came, not a part of what it says.
        let heard = periods.split(|p| *p > 200).filter_map(code::read).next_back();
        if heard.is_some() && heard != self.told {
            self.told = heard.clone();
            self.said.extend(heard);
        }
    }

    /// What the reader in front has read of the Dot, each once.
    pub fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }

    /// The card in front, once the app has written it and left it alone.
    pub fn take_written(&mut self) -> Option<T5577> {
        if !std::mem::take(&mut self.written) {
            return None;
        }
        match &self.known.front()?.1.front {
            Front::Blank(card) => Some((**card).clone()),
            _ => None,
        }
    }

    /// The chip started over: its pins are let go, and what was queued on
    /// them is gone.
    pub fn reset(&mut self, now: u64) {
        let (_, mut c) = self.known.pop_front().expect("never empty");
        (c.carrier, c.pull) = (None, true);
        (self.playing, self.pin) = (None, true);
        self.known = VecDeque::from([(now, c)]);
        (self.set, self.edges_to, self.since, self.edge) = (None, now, now, now);
        self.runs.clear();
    }

    /// The chip's clock is at @now: what to send so its pins read what the
    /// circuit gives.
    pub fn tick(&mut self, now: u64) -> Vec<Vec<u8>> {
        self.sound(now);
        if now > self.edge + TOLD_NS {
            self.stop();
        }
        // The pins are heard of some time later.
        while self.known.len() > 1 && self.known[1].0 + TOLD_NS <= now {
            self.known.pop_front();
        }
        if let Front::Blank(card) = &self.known[0].1.front {
            const SETTLES_NS: u64 = 50_000_000;
            if card.writes != self.writes.0 {
                self.writes = (card.writes, now);
            } else if self.writes.1 != 0 && now > self.writes.1 + SETTLES_NS {
                self.writes.1 = 0;
                self.written = true;
            }
        }
        let mut out = vec![];
        // Little by little while a pin moves, since each move undoes it.
        let (t, last) = self.known.back().expect("never empty");
        // The pad keeps 4096 voltages, and those gone by until the converter
        // hands over what it has read, which takes it some ms.
        let ahead = last.carrier.map_or(AHEAD_NS, |(ns, _)| AHEAD_NS.min(2500 * ns));
        let mut t = (*t).max(now);
        let to = if now < self.moved + PIECE_NS { t + PIECE_NS } else { now + ahead };
        while t < to.min(now + ahead) {
            t = (t + PIECE_NS).min(now + ahead);
            self.queue(now, t, &mut out);
        }
        if let Front::Reader(khz) = self.known[0].1.front {
            let half = 500_000.0 / khz;
            // A waveform that starts late stays late.
            if self.edges_to < now {
                self.edges_to = now + 1_000_000;
            }
            while self.edges_to < now + EDGES_AHEAD_NS {
                let widths: Vec<u32> =
                    (1..=500).map(|i| ((f64::from(i) * half) as u32) - (f64::from(i - 1) * half) as u32).collect();
                out.push(pulse_drive(self.edges_to, PIN_FIELD, false, &widths));
                self.edges_to += widths.iter().map(|w| u64::from(*w)).sum::<u64>();
            }
        }
        out
    }

    fn queue(&mut self, now: u64, to: u64, out: &mut Vec<Vec<u8>>) {
        let (mut t, mut c) = self.known.back().expect("never empty").clone();
        if c.still() {
            t = t.max(now);
            self.known.back_mut().expect("never empty").0 = t;
            let mv = c.volts();
            if self.set != Some(mv) {
                self.set = Some(mv);
                out.push(analog_drive(t, PIN_ENVELOPE, mv));
            }
            return;
        }
        if t >= to {
            return;
        }
        let (from, mut period, mut wave) = (t, IDLE_NS, vec![]);
        while t < to {
            // The voltage from here on is the one the last period left.
            wave.push(c.volts());
            period = c.step().0;
            t += period;
        }
        // Only where it changes: it is mostly at one end or the other.
        let mut i = 0;
        while let Some(next) = wave[i..].iter().position(|mv| self.set != Some(*mv)) {
            const STILL: usize = 6;
            i += next;
            let same = |w: &[u32]| w.iter().all(|mv| *mv == w[0]);
            let n = wave[i..].windows(STILL).position(same).map_or(wave.len() - i, |n| n + 1);
            out.push(analog_wave(from + i as u64 * period, PIN_ENVELOPE, period, &wave[i..i + n]));
            i += n;
            self.set = Some(wave[i - 1]);
        }
        self.known.push_back((t, c));
    }
}

#[cfg(test)]
mod tests;
