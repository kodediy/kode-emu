//! The Kode Dot's infrared as its circuit works, whatever the protocol: light,
//! on and off in time.
//!
//! - **Out.** IO24 of the ESP32-C5 opens a transistor (Q3) that lights two
//!   SFH 4045N. [`Seen`] is somebody who watches that light: its marks and
//!   spaces, and the carrier that is in the marks. That a frame is NEC is only
//!   how it is said to a person.
//! - **In.** [`Receiver`] is the TSOP75338 (U9) on IO23, by its data sheet
//!   (Vishay 82495, revision 2.4): a filter around 38 kHz, a comparator that
//!   follows the strength of the light, and an output that is low while there is
//!   a signal. It is given light and knows of no protocol.
//! - **In front.** [`Signal`] is any light: a key of a known remote, what was
//!   recorded from a real one, or numbers that somebody made up.
//! - [`Air`] is where they meet: the receiver has the light of whoever is in
//!   front and, off whatever is near, the Kode Dot's own.
//!
//! What the data sheet does not say, and is chosen here:
//! - Its curves are pictures: the filter is the simplest one with the bandwidth
//!   of its table, a tenth of the carrier.
//! - How fast it gets used to a strong light: [`FORGETS`].
//! - It stifles "continuous signals", with no time given: [`STIFLES_NS`].
//! - It asks for a gap of nine times a burst of over 35 cycles, which the start
//!   of a NEC frame does not have, and does not say what happens without it.
//!   Here nothing does: such frames are heard, as the Kode Dot hears them.
//!
//! What was measured on a Kode Dot (tools/ir_bench), and is here:
//! - Its output only changes at its own pace of 38 kHz, and is some 12 us late
//!   to go high: a mark is 11 to 38 us longer than it was, as kode-sdk found.
//!   [`FOLLOWS`] and [`RISES_NS`] come from there.
//! - Its own light comes back weak from a table with nothing near: [`ECHO`].
//!   Marks of 2 cycles are not heard, of 3 they are; and a NEC frame comes back
//!   from 30 to 46 kHz, and not at 28 nor from 50. Here, from 33 to 43, and
//!   broken at 46: that is what is left between the two.
//! - A television's remote is heard whole from near, from some 4 m and with a
//!   strong light on the receiver, with the same times: no lamp is modelled.

use std::collections::VecDeque;
use std::f64::consts::PI;

/// The C5's IO the emitters are on, lit while it is high.
pub const PIN_TX: u8 = 24;
/// The C5's IO the receiver is on, low while it has a signal.
pub const PIN_RX: u8 = 23;

// ---- the receiver ----------------------------------------------------------

/// The carrier it is made for, and a cycle of it.
const F0: f64 = 38_000.0;
const CYCLE_NS: f64 = 1e9 / F0;
/// Its bandwidth is a tenth of the carrier (3 dB).
const Q: f64 = 10.0;
/// The weakest light it hears, in mW/m2 (Ee min, typical), and how far that is
/// from the data sheet's own emitter, in metres.
const WEAKEST: f64 = 0.12;
const REACH_M: f64 = 24.0;
/// It has a signal while there is this much of the strongest it had lately,
/// and this much of the weakest light: with that one its marks are still as
/// long as the data sheet has them.
const FOLLOWS: f64 = 0.73;
const LEAST: f64 = 0.62 * WEAKEST;
/// It forgets how strong that was in some ten cycles.
const FORGETS: f64 = 10.0;
/// What lasts less than this is a spike, and not a signal.
const SPIKE_NS: u64 = (2.5 * CYCLE_NS) as u64;
/// How much later its output comes, besides what the filter takes to ring: in
/// all, the data sheet says 4 to 10 cycles.
const DELAY_NS: u64 = (4.0 * CYCLE_NS) as u64;
/// A signal that goes on for this long is a lamp's, not a remote's.
const STIFLES_NS: u64 = 30_000_000;
/// Its output goes low at once, and high through a resistor.
const RISES_NS: u64 = 12_000;
/// The Kode Dot's own light, off what is near, in mW/m2.
const ECHO: f64 = 0.35;

/// When its output can change, from @at on: at its own pace.
fn paced(at: u64) -> u64 {
    ((at as f64 / CYCLE_NS).ceil() * CYCLE_NS) as u64
}

/// The light of a remote so many metres away, in mW/m2.
fn at_metres(m: f64) -> f64 {
    WEAKEST * (REACH_M / m).powi(2)
}

/// The TSOP75338. Its filter rings at 38 kHz, and each time that the light goes
/// on or off gives it a push: pushes at its own pace add up.
#[derive(Debug, Clone, Default)]
pub struct Receiver {
    at: u64,
    ring: (f64, f64),
    /// The strongest lately.
    strongest: f64,
    /// There is enough of a signal since then.
    since: Option<u64>,
    low: bool,
    stifled: bool,
    /// When its output last went high.
    rose: u64,
}

impl Receiver {
    fn rises(&mut self, at: u64, out: &mut Vec<(u64, bool)>) {
        self.rose = paced(at + DELAY_NS) + RISES_NS;
        out.push((self.rose, true));
    }

    /// The light changes by @by mW/m2 at @at. Its output's changes until then
    /// go to @out: when, and to which level.
    pub fn light(&mut self, at: u64, by: f64, out: &mut Vec<(u64, bool)>) {
        self.until(at, out);
        self.ring.0 += by * PI / (2.0 * Q);
        let now = self.ring.0.hypot(self.ring.1);
        self.strongest = self.strongest.max(now);
        if self.since.is_none() && now >= LEAST.max(FOLLOWS * self.strongest) {
            self.since = Some(at);
        }
    }

    /// The light stays as it is until @to.
    pub fn until(&mut self, to: u64, out: &mut Vec<(u64, bool)>) {
        let fades = PI / Q; // for each cycle
        if let Some(since) = self.since {
            let now = self.ring.0.hypot(self.ring.1);
            let weakest = (now / LEAST).ln() / fades;
            let follows = (now / (FOLLOWS * self.strongest)).ln() / (fades - 1.0 / FORGETS);
            let ends = self.at + (weakest.min(follows).max(0.0) * CYCLE_NS) as u64;
            let last = ends.min(to);
            if !self.low && !self.stifled && since + SPIKE_NS <= last {
                self.low = true;
                out.push((paced((since + DELAY_NS).max(self.rose + 1)), false));
            }
            if self.low && since + STIFLES_NS <= last {
                (self.low, self.stifled) = (false, true);
                self.rises(since + STIFLES_NS, out);
            }
            if ends <= to {
                if self.low {
                    self.rises(ends, out);
                }
                (self.since, self.low, self.stifled) = (None, false, false);
            }
        }
        let cycles = to.saturating_sub(self.at) as f64 / CYCLE_NS;
        let (sin, cos) = (2.0 * PI * cycles.fract()).sin_cos();
        let left = (-fades * cycles).exp();
        self.ring = (left * (self.ring.0 * cos - self.ring.1 * sin), left * (self.ring.0 * sin + self.ring.1 * cos));
        self.strongest *= (-cycles / FORGETS).exp();
        self.at = self.at.max(to);
    }
}

// ---- what is in front --------------------------------------------------------

/// The longest a mark or a space is, how many there are and the carriers, in
/// what somebody gives.
const LONGEST_US: u32 = 1_000_000;
const MOST: usize = 4096;
const MOST_BLINKS: f64 = 2e6;
const CARRIERS: std::ops::RangeInclusive<u32> = 1_000..=2_000_000;
/// Between two signals of one text (KODE_IR_FILE_GAP_MS).
const BETWEEN_US: u64 = 100_000;

/// Light on and off, in microseconds, on first. While it is on it blinks at
/// the carrier, or not at all if that is 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub carrier_hz: u32,
    pub us: Vec<u32>,
}

impl Signal {
    /// A NEC frame, 16 bits of address and 16 of command, as kode-sdk's knec.c.
    pub fn nec(addr: u16, cmd: u16) -> Signal {
        let word = u32::from(cmd) << 16 | u32::from(addr);
        let mut us = vec![LEADER_MARK_US, LEADER_SPACE_US];
        for bit in 0..32 {
            us.extend([BIT_MARK_US, if word >> bit & 1 == 1 { ONE_SPACE_US } else { ZERO_SPACE_US }]);
        }
        us.push(BIT_MARK_US);
        Signal { carrier_hz: F0 as u32, us }
    }

    /// The signals of a text, which is one of:
    /// - what the Kode Dot writes of a remote it has learned (kode-sdk's
    ///   `kode_ir_capture_stop`): `nec 0x00FF 0x40BF`, `raw 38000` and its
    ///   microseconds;
    /// - a Pronto code, as the collections of remotes have them: `0000 006D ...`;
    /// - only the microseconds, on and off, at 38 kHz.
    pub fn read(text: &str) -> Result<Vec<Signal>, String> {
        let lines = text.lines().map(|l| l.split('#').next().unwrap_or(""));
        let words: Vec<&str> = lines.flat_map(|l| l.split([' ', '\t', ',', ';'])).filter(|w| !w.is_empty()).collect();
        let first = *words.first().ok_or("there is no signal in it")?;
        let mut all = vec![];
        if first.len() == 4 && first.starts_with('0') && words.len() >= 4 {
            all.push(Signal::pronto(&words)?);
        } else {
            let mut left = &words[..];
            while let Some(word) = left.first() {
                let kind = word.to_ascii_lowercase();
                let named = kind == "nec" || kind == "raw";
                let rest = &left[usize::from(named)..];
                let ends =
                    rest.iter().position(|w| w.starts_with(|c: char| c.is_ascii_alphabetic())).unwrap_or(rest.len());
                let numbers = rest[..ends].iter().map(|w| number(w)).collect::<Result<Vec<u32>, _>>()?;
                left = &rest[ends..];
                all.push(match (kind.as_str(), &numbers[..]) {
                    ("nec", &[addr, cmd]) if addr <= 0xFFFF && cmd <= 0xFFFF => Signal::nec(addr as u16, cmd as u16),
                    ("nec", _) => return Err("\"nec\" is followed by an address and a command, 0 to 0xFFFF".into()),
                    ("raw", [carrier_hz, us @ ..]) => Signal { carrier_hz: *carrier_hz, us: us.to_vec() },
                    ("raw", []) => return Err("\"raw\" is followed by its carrier, in Hz, and its microseconds".into()),
                    (_, []) => return Err(format!("{word:?} is not \"nec\", \"raw\" or a number of microseconds")),
                    (_, us) => Signal { carrier_hz: F0 as u32, us: us.to_vec() },
                });
            }
        }
        if all.iter().map(|s| s.us.len()).sum::<usize>() > MOST {
            return Err(format!("it is over {MOST} marks and spaces long"));
        }
        for s in &all {
            if s.carrier_hz != 0 && !CARRIERS.contains(&s.carrier_hz) {
                return Err(format!(
                    "the carrier is from {} to {} Hz, or 0 for none",
                    CARRIERS.start(),
                    CARRIERS.end()
                ));
            }
            if s.us.is_empty() || s.us.iter().any(|us| !(1..=LONGEST_US).contains(us)) {
                return Err(format!("a signal is made of marks and spaces of 1 to {LONGEST_US} microseconds"));
            }
        }
        // On and off so many times: a whole second of the fastest carrier.
        let blinks = |s: &Signal| s.lasts_ns() as f64 / 1e9 * f64::from(s.carrier_hz);
        if all.iter().map(blinks).sum::<f64>() > MOST_BLINKS {
            return Err("it is too long for its carrier".into());
        }
        Ok(all)
    }

    /// A learned Pronto code (0000): its carrier, how many pairs go once and
    /// how many while the key is held, and the pairs, in cycles.
    fn pronto(words: &[&str]) -> Result<Signal, String> {
        let not = |w: &str| format!("{w:?} is not a word of a Pronto code, which has four hexadecimal digits");
        let hex = |w: &&str| match u16::from_str_radix(w, 16) {
            Ok(n) if w.len() == 4 => Ok(n),
            _ => Err(not(w)),
        };
        let code = words.iter().map(hex).collect::<Result<Vec<u16>, _>>()?;
        let [kind, clock, once, held, ref pairs @ ..] = code[..] else {
            return Err("a Pronto code has four words before its pairs".into());
        };
        if kind != 0 || clock == 0 {
            return Err(
                "of the Pronto codes, only the learned ones are known: they start with 0000 and their clock".into()
            );
        }
        let (once, held) = (2 * once as usize, 2 * held as usize);
        if once + held == 0 || pairs.len() != once + held {
            return Err(format!(
                "this Pronto code says it has {} words after the fourth, and has {}",
                once + held,
                pairs.len()
            ));
        }
        let cycle_us = f64::from(clock) * 0.241246;
        let played = if once > 0 { &pairs[..once] } else { pairs };
        let us = played.iter().map(|n| (f64::from(*n) * cycle_us).round() as u32).collect();
        Ok(Signal { carrier_hz: (1e6 / cycle_us).round() as u32, us })
    }

    /// Each time that its light goes on (true) or off, from @from.
    fn changes(self, from: u64) -> impl Iterator<Item = (u64, bool)> + Send {
        let mut at = from;
        let cycle = if self.carrier_hz == 0 { None } else { Some(1e9 / f64::from(self.carrier_hz)) };
        self.us.into_iter().enumerate().flat_map(move |(i, us)| {
            let (start, ns) = (at, u64::from(us) * 1000);
            at += ns;
            let (every, blinks) = match cycle {
                _ if i % 2 == 1 => (0.0, 0),
                Some(c) => (c, ((ns as f64 / c).round() as u64).max(1)),
                None => (2.0 * ns as f64, 1),
            };
            (0..2 * blinks).map(move |n| (start + (n as f64 * every / 2.0) as u64, n % 2 == 0))
        })
    }

    fn lasts_ns(&self) -> u64 {
        self.us.iter().map(|us| u64::from(*us) * 1000).sum()
    }
}

fn number(word: &str) -> Result<u32, String> {
    let n = match word.strip_prefix("0x").or(word.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        // A recording may say which are spaces with a minus.
        None => word.trim_start_matches(['+', '-']).parse(),
    };
    n.map_err(|_| format!("{word:?} is not a number"))
}

/// How many marks the receiver gets out of these signals, from so many metres.
pub fn hears(signals: &[Signal], metres: f64) -> usize {
    let (mut air, mut out) = (Air::default(), vec![]);
    let ends = air.play(signals.to_vec(), metres);
    air.until(ends + BETWEEN_US * 1000, &mut out);
    out.iter().filter(|(_, high)| !high).count()
}

// ---- where they meet ---------------------------------------------------------

type Changes = Box<dyn Iterator<Item = (u64, bool)> + Send>;

/// The light in front of the receiver, and the receiver.
#[derive(Default)]
pub struct Air {
    receiver: Receiver,
    now: u64,
    /// The Kode Dot's own light: IO24's changes not yet at the receiver, the
    /// carrier that is on it, and since when it is high and how many times the
    /// light has changed since.
    io24: VecDeque<(u64, bool)>,
    carrier_hz: u32,
    high: Option<(u64, u64)>,
    lit: bool,
    /// Whoever is in front: their light, how strong it is, and when it ends.
    front: VecDeque<(std::iter::Peekable<Changes>, f64)>,
    ends: u64,
}

impl Air {
    /// Somebody @metres away sends these, from now on or once what is being
    /// sent has ended. When they will have ended.
    pub fn play(&mut self, signals: Vec<Signal>, metres: f64) -> u64 {
        for s in signals {
            let from = if self.ends > self.now { self.ends + BETWEEN_US * 1000 } else { self.now };
            self.ends = from + s.lasts_ns();
            let changes: Changes = Box::new(s.changes(from));
            self.front.push_back((changes.peekable(), at_metres(metres)));
        }
        self.ends
    }

    /// IO24 goes high or low, and with it the Kode Dot's emitters.
    pub fn io24(&mut self, at: u64, high: bool) {
        self.io24.push_back((at, high));
    }

    /// The next change of the Kode Dot's own light.
    fn own(&self) -> Option<(u64, bool)> {
        let change = self.io24.front().copied();
        let blinks = self.high.filter(|_| self.carrier_hz > 0).map(|(since, times)| {
            let half = 5e8 / f64::from(self.carrier_hz);
            (since + (times as f64 * half) as u64, times % 2 == 0)
        });
        match (change, blinks) {
            (Some(c), Some(b)) => Some(if c.0 <= b.0 { c } else { b }),
            (c, b) => c.or(b),
        }
    }

    /// It happens; whether the light is another now.
    fn own_done(&mut self, change: (u64, bool)) -> bool {
        if self.io24.front() == Some(&change) {
            self.io24.pop_front();
            match (change.1, self.high) {
                (true, None) => self.high = Some((change.0, 1)),
                (false, _) => self.high = None,
                _ => return false,
            }
        } else if let Some((_, times)) = &mut self.high {
            *times += 1;
        }
        std::mem::replace(&mut self.lit, change.1) != change.1
    }

    /// All the light until @to is known: the changes of the receiver's output
    /// go to @out. A time before the last one is a chip that started again.
    pub fn until(&mut self, to: u64, out: &mut Vec<(u64, bool)>) {
        if to < self.now {
            let receiver = Receiver { at: to, ..Default::default() };
            *self = Air { now: to, receiver, carrier_hz: self.carrier_hz, ..Default::default() };
            return;
        }
        loop {
            while self.front.front_mut().is_some_and(|(light, _)| light.peek().is_none()) {
                self.front.pop_front();
            }
            let change = self.own();
            let own = change.map_or(u64::MAX, |c| c.0);
            let front = self.front.front_mut().and_then(|(light, _)| light.peek()).map_or(u64::MAX, |c| c.0);
            if own.min(front) > to {
                break;
            }
            let ((at, on), strong) = if own <= front {
                let change = change.expect("peeked");
                if !self.own_done(change) {
                    continue;
                }
                (change, ECHO)
            } else {
                let (light, strong) = &mut self.front[0];
                (light.next().expect("peeked"), *strong)
            };
            self.receiver.light(at, if on { strong } else { -strong }, out);
        }
        self.receiver.until(to, out);
        self.now = to;
    }
}

// ---- the C5's pins -------------------------------------------------------------

/// How much later than the light the receiver's output is played: what the
/// emitters do is told up to 1 ms after, their carrier takes some 30 to read,
/// and a pin is driven ahead of time. kode-sdk does not listen until 120 ms
/// after it has sent.
const LATER_NS: u64 = 50_000_000;
const TOLD_NS: u64 = 2_000_000;

/// The infrared on the C5's pins: what IO24 does goes in, and what IO23 has to
/// do and what was sent come out.
pub struct Front {
    air: Air,
    seen: Seen,
}

impl Default for Front {
    fn default() -> Self {
        let mut front = Front { air: Air::default(), seen: Seen::default() };
        front.carrier(F0 as u32);
        front
    }
}

/// A waveform for IO23: from when, its first level, and how long each lasts.
pub type Pulse = (u64, bool, Vec<u32>);

impl Front {
    /// The carrier that is on IO24 while it is high, for who gives its edges
    /// without it: 0 for none, 38 kHz until it is said.
    pub fn carrier(&mut self, hz: u32) {
        (self.air.carrier_hz, self.seen.carrier_hz) = (hz, hz);
    }

    /// Whether what IO24 does at @at is the start of something.
    pub fn starts(&self, at: u64) -> bool {
        self.seen.mark.is_none() || (!self.seen.lit && at.saturating_sub(self.seen.changed) > FRAME_END_NS)
    }

    /// A run of IO24's edges: @first_level at @at, toggled after each width.
    pub fn edges(&mut self, at: u64, first_level: bool, widths_ns: &[u32]) -> Vec<Sent> {
        let (mut t, mut level, mut sent) = (at, first_level, vec![]);
        for w in std::iter::once(&0).chain(widths_ns) {
            t += u64::from(*w);
            self.air.io24(t, level);
            sent.extend(self.seen.change(t, level));
            level = !level;
        }
        sent
    }

    /// The C5's time is @now: what was sent, if that has ended, and what goes
    /// into IO23.
    pub fn clock(&mut self, now: u64) -> (Option<Sent>, Option<Pulse>) {
        if now < self.seen.changed {
            self.seen = Seen { carrier_hz: self.seen.carrier_hz, ..Default::default() };
        }
        let mut out = vec![];
        self.air.until(now.saturating_sub(TOLD_NS), &mut out);
        let pulse = out.first().map(|(at, level)| {
            let widths = out.windows(2).map(|w| u32::try_from(w[1].0 - w[0].0).unwrap_or(u32::MAX)).collect();
            (at + LATER_NS, *level, widths)
        });
        (self.seen.quiet(now), pulse)
    }

    /// Somebody @metres in front of the Kode Dot sends these.
    pub fn play(&mut self, signals: Vec<Signal>, metres: f64) {
        self.air.play(signals, metres);
    }
}

// ---- who sees the Kode Dot's light -----------------------------------------------

/// A level held longer than this is not the carrier's.
const CARRIER_GAP_NS: u64 = 100_000;
/// Darkness longer than this ends what was sent.
const FRAME_END_NS: u64 = 15_000_000;

/// One mark and the space after it, in microseconds, as kode-sdk's symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub mark_us: u32,
    pub space_us: u32,
}

/// What the Kode Dot sent, up to a silence.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sent {
    pub symbols: Vec<Symbol>,
    /// 0 if its light did not blink.
    pub carrier_hz: u32,
}

/// Somebody who watches the emitters.
#[derive(Debug, Default)]
struct Seen {
    lit: bool,
    changed: u64,
    /// The mark being seen: since when, when its light last went on, and how
    /// many times it has.
    mark: Option<(u64, u64, u64)>,
    sent: Sent,
    /// How many cycles were seen of the carrier, and in how long.
    cycles: (u64, u64),
    /// The carrier if none is seen.
    carrier_hz: u32,
}

fn us(ns: u64) -> u32 {
    u32::try_from((ns + 500) / 1000).unwrap_or(u32::MAX)
}

impl Seen {
    fn change(&mut self, at: u64, on: bool) -> Option<Sent> {
        if on == self.lit {
            return None;
        }
        let dark = at.saturating_sub(self.changed);
        self.lit = on;
        if !on {
            self.changed = at;
            return None;
        }
        let mut sent = None;
        if let Some((_, last, times)) = &mut self.mark {
            if dark <= CARRIER_GAP_NS {
                (*last, *times) = (at, *times + 1);
                return None;
            }
            self.space(us(dark));
            if dark > FRAME_END_NS {
                sent = self.end();
            }
        }
        self.mark = Some((at, at, 1));
        sent
    }

    /// The mark has ended, and @space_us of darkness follow.
    fn space(&mut self, space_us: u32) {
        let Some((from, last, times)) = self.mark.take() else { return };
        self.cycles = (self.cycles.0 + times - 1, self.cycles.1 + last - from);
        if self.sent.symbols.len() < MOST {
            self.sent.symbols.push(Symbol { mark_us: us(self.changed - from), space_us });
        }
    }

    fn end(&mut self) -> Option<Sent> {
        let mut sent = std::mem::take(&mut self.sent);
        let (cycles, ns) = std::mem::take(&mut self.cycles);
        sent.symbols.last_mut()?.space_us = 0;
        sent.carrier_hz = (cycles * 1_000_000_000).checked_div(ns).map_or(self.carrier_hz, |hz| hz as u32);
        Some(sent)
    }

    fn quiet(&mut self, now: u64) -> Option<Sent> {
        if self.lit || self.mark.is_none() || now.saturating_sub(self.changed) <= FRAME_END_NS {
            return None;
        }
        self.space(0);
        self.end()
    }
}

// ---- NEC, as kode-sdk's knec.c has it, only to say it ------------------------------

const LEADER_MARK_US: u32 = 9000;
const LEADER_SPACE_US: u32 = 4500;
const BIT_MARK_US: u32 = 560;
const ZERO_SPACE_US: u32 = 560;
const ONE_SPACE_US: u32 = 1690;

impl Sent {
    /// Its address and command if it is a NEC frame, 16 bits each.
    pub fn nec(&self) -> Option<(u16, u16)> {
        let near = |got: u32, nominal: u32| got.abs_diff(nominal) <= nominal / 4;
        let [leader, bits @ .., last] = &self.symbols[..] else { return None };
        let marks = bits.iter().chain([last]).all(|s| near(s.mark_us, BIT_MARK_US));
        if bits.len() != 32
            || !marks
            || !near(leader.mark_us, LEADER_MARK_US)
            || !near(leader.space_us, LEADER_SPACE_US)
        {
            return None;
        }
        let mut word = 0u32;
        for (n, s) in bits.iter().enumerate() {
            match s.space_us {
                one if near(one, ONE_SPACE_US) => word |= 1 << n,
                zero if near(zero, ZERO_SPACE_US) => {}
                _ => return None,
            }
        }
        Some((word as u16, (word >> 16) as u16))
    }

    pub fn lasts_us(&self) -> u64 {
        self.symbols.iter().map(|s| u64::from(s.mark_us) + u64::from(s.space_us)).sum()
    }

    /// To a person: `NEC addr=0x0004 cmd=0x0008`, or how it is.
    pub fn said(&self) -> String {
        let at = match self.carrier_hz {
            0 => "with no carrier".into(),
            hz => format!("at {:.1} kHz", f64::from(hz) / 1000.0),
        };
        match self.nec() {
            Some((addr, cmd)) if (f64::from(self.carrier_hz) - F0).abs() < F0 / 20.0 => {
                format!("NEC addr=0x{addr:04x} cmd=0x{cmd:04x}")
            }
            Some((addr, cmd)) => format!("NEC addr=0x{addr:04x} cmd=0x{cmd:04x} {at}"),
            None => format!("{} marks in {:.1} ms, {at}", self.symbols.len(), self.lasts_us() as f64 / 1000.0),
        }
    }

    /// What a signal is, for whoever sees it.
    pub fn of(signal: &Signal) -> Sent {
        let pair = |c: &[u32]| Symbol { mark_us: c[0], space_us: c.get(1).copied().unwrap_or(0) };
        Sent { symbols: signal.us.chunks(2).map(pair).collect(), carrier_hz: signal.carrier_hz }
    }

    /// As a text that [`Signal::read`] takes.
    pub fn text(&self) -> String {
        let us = self.symbols.iter().flat_map(|s| [s.mark_us, s.space_us]).filter(|us| *us > 0);
        format!("raw {}{}", self.carrier_hz, us.map(|us| format!(" {us}")).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_000_000;

    /// The widths of the marks that the receiver gives, in microseconds.
    fn marks(signals: Vec<Signal>, metres: f64) -> Vec<f64> {
        let (mut air, mut out) = (Air::default(), vec![]);
        air.until(START, &mut out);
        let ends = air.play(signals, metres);
        air.until(ends + 200_000_000, &mut out);
        assert!(out.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 != w[1].1), "{out:?}");
        assert!(out.last().is_none_or(|l| l.1), "it rests high");
        out.chunks(2).map(|c| (c[1].0 - c[0].0) as f64 / 1000.0).collect()
    }

    fn bursts(carrier_hz: u32, cycles: u32, gap_cycles: u32, times: usize) -> Signal {
        let us = |cycles: u32| (f64::from(cycles) * 1e6 / f64::from(carrier_hz)).round() as u32;
        let mut all = [us(cycles), us(gap_cycles)].repeat(times);
        all.pop();
        Signal { carrier_hz, us: all }
    }

    #[test]
    fn a_mark_is_as_long_as_the_data_sheet_says_near_and_far() {
        let cycle = CYCLE_NS / 1000.0;
        for metres in [0.1, 1.0, 5.0, 12.0, 20.0, REACH_M] {
            for (cycles, gap) in [(6, 10), (10, 10), (21, 21), (35, 40), (342, 171)] {
                // The weakest light it hears is not measured with bursts so short.
                if metres == REACH_M && cycles < 10 {
                    continue;
                }
                let got = marks(vec![bursts(38_000, cycles, gap, 8)], metres);
                assert_eq!(got.len(), 8, "{cycles} cycles from {metres} m: {got:?}");
                for w in &got {
                    let more = w / cycle - f64::from(cycles);
                    assert!((-3.0..3.5).contains(&more), "{cycles} cycles from {metres} m come out {more:.1} longer");
                }
            }
        }
    }

    #[test]
    fn it_does_not_hear_what_is_too_far_and_hears_a_shifted_carrier_from_less_far() {
        let heard = |hz: u32, m: f64| marks(vec![bursts(hz, 30, 30, 5)], m).len() == 5;
        let reach = |hz: u32| (1..400).map(|m| f64::from(m) / 10.0).take_while(|m| heard(hz, *m)).last().unwrap();
        let most = reach(38_000);
        assert!((REACH_M..REACH_M * 1.45).contains(&most), "{most} m");
        // 3 dB less at the edges of its bandwidth: 0.84 of the way.
        for hz in [36_100, 39_900] {
            assert!((reach(hz) / most - 0.84).abs() < 0.04, "{hz} Hz: {} of {most} m", reach(hz));
        }
        assert!(heard(56_000, 1.0) && !heard(56_000, 15.0));
    }

    /// What comes out of the front for IO24 as these changes, told in runs as
    /// esp-emu does: what was sent, and the changes of IO23.
    fn front(carrier_hz: u32, changes: impl Iterator<Item = (u64, bool)>) -> (Vec<Sent>, Vec<u64>) {
        let mut front = Front::default();
        front.carrier(carrier_hz);
        assert!(front.starts(START));
        let (mut sent, mut out) = (vec![], vec![]);
        let changes: Vec<_> = changes.collect();
        for run in changes.chunks(77) {
            let widths: Vec<u32> = run.windows(2).map(|w| (w[1].0 - w[0].0) as u32).collect();
            sent.extend(front.edges(run[0].0, run[0].1, &widths));
            out.extend(front.clock(run.last().unwrap().0).1);
        }
        assert!(!front.starts(changes.last().unwrap().0 + 1));
        let (one, pulse) = front.clock(changes.last().unwrap().0 + 50_000_000);
        sent.extend(one);
        out.extend(pulse);
        let mut all = vec![];
        for (at, _, widths) in out {
            all.push(at);
            all.extend(widths.iter().scan(at, |t, w| {
                *t += u64::from(*w);
                Some(*t)
            }));
        }
        (sent, all)
    }

    #[test]
    fn the_kode_dot_s_own_light_comes_back_a_little_longer_as_kode_sdk_measured() {
        // With the carrier on the pin, and as esp-emu has it: high for a whole mark.
        let marks = Signal { carrier_hz: 0, ..Signal::nec(4, 8) };
        for signal in [Signal::nec(4, 8), marks] {
            let blinks = if signal.carrier_hz == 0 { 38_000 } else { 0 };
            let (sent, out) = front(blinks, signal.clone().changes(START));
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0].said(), "NEC addr=0x0004 cmd=0x0008");
            assert!(sent[0].carrier_hz.abs_diff(38_000) < 50, "{}", sent[0].carrier_hz);
            assert_eq!(out.len(), 68);
            for (got, us) in out.chunks(2).zip(signal.us.iter().step_by(2)) {
                let more = (got[1] - got[0]) as f64 / 1000.0 - f64::from(*us);
                assert!((-20.0..=60.0).contains(&more), "{more} us more");
            }
        }
        // Light that stays on for each mark is seen, and the receiver has no signal.
        let (sent, out) = front(0, Signal { carrier_hz: 0, ..Signal::nec(4, 8) }.changes(START));
        assert_eq!((sent[0].said().as_str(), out.len()), ("NEC addr=0x0004 cmd=0x0008 with no carrier", 0));
    }

    #[test]
    fn its_own_light_comes_back_as_on_a_real_kode_dot() {
        let own = |s: Signal| -> Vec<f64> {
            let (_, out) = front(0, s.changes(START));
            out.chunks(2).map(|c| (c[1] - c[0]) as f64 / 1000.0).collect()
        };
        // Eight marks of so many cycles, 1 ms apart, and how long they came out, in us.
        let real = [(4, 142.0), (5, 143.0), (6, 182.0), (7, 198.0), (8, 223.0), (9, 249.0), (10, 276.0)];
        let long = [(11, 302.0), (12, 347.0), (19, 536.0), (26, 698.0), (33, 882.0), (40, 1066.0)];
        for (cycles, us) in real.into_iter().chain(long) {
            let got = own(bursts(38_000, cycles, 38, 8));
            let mean = got.iter().sum::<f64>() / 8.0;
            assert!(got.len() == 8 && (mean - us).abs() < 27.0, "{cycles} cycles, {us} us: {got:?}");
        }
        assert!(own(bursts(38_000, 2, 38, 8)).is_empty());
        assert_eq!(own(bursts(38_000, 3, 38, 8)).len(), 8);
        for (hz, whole) in [(28_000, false), (33_000, true), (43_000, true), (50_000, false), (70_000, false)] {
            let got = own(Signal { carrier_hz: hz, ..Signal::nec(0xFF, 0xBA45) });
            assert_eq!(got.len() == 34, whole, "{hz} Hz: {got:?}");
        }
    }

    #[test]
    fn light_that_does_not_blink_a_spike_and_a_lamp_are_not_signals() {
        assert!(marks(vec![Signal { carrier_hz: 0, us: vec![9000, 4500, 560] }], 1.0).is_empty());
        assert!(marks(vec![bursts(38_000, 1, 40, 5)], 1.0).is_empty());
        // One that goes on and on is stifled; what comes after is heard.
        let lamp = Signal { carrier_hz: 38_000, us: vec![500_000, 20_000, 560] };
        let got = marks(vec![lamp], 1.0);
        assert_eq!(got.len(), 2);
        assert!((got[0] - 30_000.0).abs() < 40.0 && (got[1] - 560.0).abs() < 60.0, "{got:?}");
    }

    #[test]
    fn two_lights_at_once_spoil_each_other() {
        let (mut air, mut out) = (Air::default(), vec![]);
        for (at, on) in Signal::nec(4, 8).changes(0) {
            air.io24(at, on);
        }
        air.play(vec![Signal::nec(0xFFFF, 0)], 14.0); // as strong as its own
        air.until(300_000_000, &mut out);
        assert_ne!(out.len(), 68);
    }

    #[test]
    fn a_signal_is_read_as_the_kode_dot_writes_it_as_pronto_or_as_numbers() {
        let file = "# kode ir capture v1\n\nnec 0x0012 0x0034\n\nraw 40000\n2400 600 1200 600\n1200\n";
        let sony = Signal { carrier_hz: 40_000, us: vec![2400, 600, 1200, 600, 1200] };
        assert_eq!(Signal::read(file), Ok(vec![Signal::nec(0x12, 0x34), sony]));
        assert_eq!(Signal::read("900, -450, 560"), Ok(vec![Signal { carrier_hz: 38_000, us: vec![900, 450, 560] }]));
        let pronto = Signal::read("0000 006D 0002 0000 0156 00AB 0016 0600").unwrap();
        assert_eq!(pronto[0].carrier_hz, 38_029);
        assert_eq!(pronto[0].us, [8993, 4497, 579, 40_390]);
        for no in [
            "",
            "sony 1 2",
            "nec 1",
            "nec 70000 1",
            "raw",
            "raw 38000",
            "raw 10 500",
            "0 5",
            "0000 006D 0002 0000 0156",
            "raw 38000 99999999",
            "5000 006D 1 zz",
        ] {
            assert!(Signal::read(no).is_err(), "{no:?}");
        }
    }

    #[test]
    fn what_was_sent_is_said_whatever_it_is_and_can_be_sent_back() {
        let see = |s: &Signal| {
            let mut seen = Seen::default();
            let early: Vec<Sent> = s.clone().changes(START).filter_map(|(at, on)| seen.change(at, on)).collect();
            assert!(early.is_empty() && seen.quiet(START).is_none());
            let sent = seen.quiet(START + 1_000_000_000).unwrap();
            assert!(seen.quiet(START + 2_000_000_000).is_none(), "once");
            sent
        };
        let sony = Signal { carrier_hz: 40_000, us: vec![2400, 600, 1200, 600, 600] };
        let sent = see(&sony);
        assert_eq!(sent.said(), "3 marks in 5.4 ms, at 40.0 kHz");
        let back = Signal::read(&sent.text()).unwrap();
        assert!(back[0].us.iter().zip(&sony.us).all(|(a, b)| a.abs_diff(*b) < 20), "{back:?}");
        assert_eq!(see(&Signal { carrier_hz: 0, us: vec![500] }).said(), "1 marks in 0.5 ms, with no carrier");
        let nec56 = Signal { carrier_hz: 56_000, ..Signal::nec(1, 2) };
        assert_eq!(see(&nec56).said(), "NEC addr=0x0001 cmd=0x0002 at 56.0 kHz");
    }

    #[test]
    fn a_chip_that_starts_again_starts_the_air_again() {
        let mut front = Front::default();
        front.clock(500_000_000);
        front.play(vec![Signal::nec(1, 2)], 1.0);
        assert!(front.clock(510_000_000).1.is_some());
        assert_eq!(front.clock(1_000_000), (None, None));
        assert_eq!(front.clock(400_000_000), (None, None));
    }
}
