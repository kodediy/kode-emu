//! The sound of the board, on esp-emu's I2S: the ES8311 with its speaker and
//! its microphone.
//!
//! The chip's I2S unit runs its stock driver in esp-emu; this is what is at
//! the other end of its data pads. What the chip sends ([`Codec::played`])
//! goes through the codec ([`Es8311::dac`]), the board's output filter and the
//! amplifier to the speaker, whose resonance shapes what the page plays. What it reads
//! ([`Codec::supply`]) is what the codec makes ([`Es8311::adc`]) of what the
//! board's microphone hears, three things summed:
//!
//!  - the Mac's microphone, when the page has it on ([`Codec::heard`]);
//!  - the board's own speaker through the case, [`COUPLE`] of what it played
//!    [`ECHO_NS`] before, as measured on a real one;
//!  - the microphone's own noise, by its data sheet.
//!
//! The parts are the models of [`kodedot_chips`], wired here as on the board:
//! the amplifier, [`Ns4150b`], fed by VSYS and turned on by the C5
//! ([`Codec::set_amp`]), and the microphone, [`zts6211e`], analog.
//!
//! The receiver is fed [`LEAD_NS`] ahead of emulated time, at every message
//! from esp-emu (its heartbeat comes every emulated millisecond). The lead is
//! small on purpose: kdrv_es8311 stops and starts the receiver with every
//! sound, esp-emu then drops what was queued and does not say so, and a small
//! lead is little to lose. The speaker is heard [`ECHO_NS`] late, the least
//! that lets its samples be in (esp-emu hands them over a DMA buffer, 5 ms,
//! at a time) when the microphone's are made, LEAD_NS ahead. So are the P4's own
//! samples where the codec sends them back (ADCDAT_SEL).
//!
//! How the P4 puts the samples on the wires is not in those messages:
//! [`Codec::wired`] has it, read from the P4's registers each time that
//! [`Codec::asks`] for it. Until then, and where nobody can read them (a
//! browser's tab), the two ends are taken to agree.

use std::collections::VecDeque;

use cosim::I2sFormat;
use kodedot_chips::{zts6211e, Es8311, Input, Ns4150b, Words};

use crate::filter::{Curve, Shape};
use crate::wires::{word, Reads, Wires};

/// How far ahead of emulated time the receiver is fed.
pub const LEAD_NS: u64 = 5_000_000;
/// How late the microphone hears the speaker: the lead and a DMA buffer of 5
/// ms. With a longer one it is later ([`Codec::echo_ns`]).
pub const ECHO_NS: u64 = LEAD_NS + 6_000_000;
/// The output filter's corner, between the codec and the amplifier: "near 390
/// Hz" (ktone.h). A first-order one, as a capacitor in series makes.
const OUT_HZ: f64 = 390.0;
/// The codec's full scale between OUTP and OUTN: 1.9 Vrms, measured by Kode.
const OUT_V: f64 = 2.687;
/// The resistors before the amplifier, which set its gain, and the speaker.
const AMP_IN_OHM: f64 = 270_000.0;
const SPEAKER_OHM: f64 = 8.0;
/// The speaker at the codec's full scale: 2.85 V of a sine, measured by Kode.
const FULL_V: f64 = OUT_V * 286.0 / 270.0;
/// VSYS until the board says another.
const SUPPLY_V: f64 = 3.7;
/// The speaker by its data sheet, within 1 dB from 200 Hz to 20 kHz: at 1.3 kHz
/// it resonates, and under it the sound falls 12 dB an octave, so a 440 Hz note
/// is faint and a bass is not there. The last is the Kode Dot's case, measured
/// on a real one with a Mac's microphone 10 cm from it: up to 11 kHz it leaves
/// the speaker as it is, within some 4 dB, and past 12 it takes 15 off.
const SPEAKER: [Shape; 5] = [
    Shape::HighPass { hz: 1308.0, q: 2.494 },
    Shape::Peak { hz: 150.0, q: 0.481, db: -4.18 },
    Shape::Above { hz: 6088.0, q: 0.8, db: 9.94 },
    Shape::Peak { hz: 9700.0, q: 8.0, db: -6.76 },
    Shape::Above { hz: 13_407.0, q: 1.0, db: -25.0 },
];
/// What that gives at 3 kHz, a part of 1: 0 dB in the data sheet's drawing.
const SPEAKER_BY: f64 = 0.7345;
/// The page's full scale is the loudest the speaker goes, near 1.4 kHz.
const PAGE: f64 = 0.5477;
/// What the speaker takes of a sine at full scale, where the output filter lets
/// it all through. No app gets a louder one: it stays about the 0.5 W that the
/// speaker is tested with.
const FULL_MW: f64 = 1000.0 * FULL_V * FULL_V / 2.0 / SPEAKER_OHM;
/// The Mac's microphone at full scale is a sound of 102 dB SPL, a guess: with
/// the 30 dB of gain that Espressif's driver sets, it is the ADC's full scale.
/// In sounds of 94 dB SPL, as [`zts6211e`] takes them.
const MIC: f64 = 2.511_9;
/// What of the speaker's full scale the board's microphone hears, in the same
/// measure, and how the way there changes it. Measured on a real Kode Dot on a
/// table: some 109 dB SPL from 1 to 4 kHz, and a hole at 5.7. The real one has
/// narrower holes too, that go with what is about it.
const COUPLE: f64 = 5.13;
const WAY: [Shape; 3] = [
    Shape::Peak { hz: 3793.0, q: 3.04, db: 12.55 },
    Shape::Peak { hz: 5653.0, q: 9.42, db: -45.0 },
    Shape::Above { hz: 10_670.0, q: 0.7, db: -15.0 },
];
/// The microphone by its data sheet: flat, and 3 dB more at 10 kHz as it nears
/// its own resonance.
const EAR: [Shape; 1] = [Shape::Peak { hz: 19_385.0, q: 1.376, db: 30.0 }];
/// The peak of the ADC's full scale, a sine of 1 Vrms.
const ADC_V: f64 = std::f64::consts::SQRT_2;
/// Under this the capacitors before the codec's input let little through. A
/// round figure: under what the speaker and most sounds have.
const MIC_HZ: f64 = 20.0;
/// The ADC's noise, 100 dB under full scale, as a part of that peak.
const ADC_NOISE: f64 = 7.1e-6;
/// Samples of the speaker per PCM_OUT frame, and the fewest of a loopback's.
const CHUNK: usize = 1024;
const LEAST: usize = 240;
/// Further behind than this and the receiver is fed from now, not from where
/// it was: a jump of the clock is not a backlog to make up.
const BEHIND_NS: u64 = 200_000_000;
/// A silence between two pieces of sound that the P4 sends is its I2S stopped.
const STOPPED_NS: u64 = 200_000;
/// Slots in a frame, at most.
const SLOTS: usize = 16;
/// How long each of the [`Levels`] is taken over.
const LEVELS_NS: u64 = 100_000_000;

/// A sample's index at `rate`, counted from emulated time 0.
fn index(ns: u64, rate: u32) -> u64 {
    (ns as u128 * rate as u128 / 1_000_000_000) as u64
}

/// How loud it has been, over a tenth of a second. The levels are in dB under
/// a sine at full scale; None is silence.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    /// The amplifier is off.
    pub amp_off: bool,
    pub speaker_db: Option<f64>,
    /// The power that the speaker takes.
    pub speaker_mw: f64,
    /// The microphone is on: the codec's ADC runs.
    pub listens: bool,
    /// What the P4 reads of it.
    pub mic_db: Option<f64>,
}

/// One sample that went out, kept for the microphone.
#[derive(Clone, Copy)]
struct Past {
    at: u64,
    heard: f32,
    /// What the codec took of the P4, left and right.
    sent: [f32; 2],
}

/// What the codec has its serial port set for: its words, and the bits of a
/// frame if it is the one that gives the clocks.
type Port = ([Words; 2], Option<u32>);

const NEVER: Past = Past { at: u64::MAX, heard: 0.0, sent: [0.0; 2] };

pub struct Codec {
    /// The P4's side of the wires, and how each end reads the other with the
    /// codec's side as it was.
    wires: Option<Wires>,
    reads: Option<(Port, Reads)>,
    asks: bool,
    /// When the last of what the P4 sent was over.
    sent_ns: u64,
    /// [`ECHO_NS`], or what the P4's DMA buffers need.
    echo_ns: u64,
    said: [bool; 2],
    tx: Option<I2sFormat>,
    /// The receive format and the emulated time it was fed from.
    rx: Option<(I2sFormat, u64)>,
    /// Frames fed to the receiver since then.
    fed: u64,
    /// What went out, by sample index at the transmit rate. Half a second.
    past: Vec<Past>,
    /// The Mac's microphone, mono, at the receive rate.
    mic: VecDeque<i16>,
    /// The output filter's last sample in and out.
    filter: [f64; 2],
    amp: Ns4150b,
    /// VSYS, which feeds it.
    supply_v: f64,
    /// What the capacitors after the microphone hold.
    held: f64,
    speaks: Curve<5>,
    /// The way from the speaker to the microphone, and the microphone itself.
    way: Curve<3>,
    hears: Curve<1>,
    /// The ADC played by the DAC, on its way to the page.
    looped: Vec<i16>,
    noise: u32,
    /// Since when the levels are taken, the squares so far and the last ones.
    levels_ns: u64,
    speaker: f64,
    listened: f64,
    levels: Levels,
}

impl Default for Codec {
    fn default() -> Self {
        Self::new()
    }
}

impl Codec {
    pub fn new() -> Codec {
        Codec {
            wires: None,
            reads: None,
            asks: false,
            sent_ns: 0,
            echo_ns: ECHO_NS,
            said: [false; 2],
            tx: None,
            rx: None,
            fed: 0,
            past: vec![],
            mic: VecDeque::new(),
            filter: [0.0; 2],
            amp: Ns4150b::new(AMP_IN_OHM, SPEAKER_OHM),
            supply_v: SUPPLY_V,
            held: 0.0,
            speaks: Curve::new(SPEAKER),
            way: Curve::new(WAY),
            hears: Curve::new(EAR),
            looped: vec![],
            noise: 0x2545_F491,
            levels_ns: 0,
            speaker: 0.0,
            listened: 0.0,
            levels: Levels::default(),
        }
    }

    /// A format the chip programmed. The receiver's rate, when it is the
    /// receive format and new: what the Mac's microphone should send at.
    pub fn format(&mut self, es: &mut Es8311, f: I2sFormat, now_ns: u64) -> Option<u32> {
        self.wired(es, None);
        es.frames(f.rate_hz, f.bits * f.channels);
        self.asks = true;
        if !f.receive {
            if self.tx != Some(f) {
                self.echo_ns = ECHO_NS;
                self.past = vec![NEVER; (f.rate_hz / 2).max(1) as usize];
            }
            self.tx = Some(f);
            return None;
        }
        if self.rx.is_some_and(|(r, _)| r == f) {
            return None;
        }
        self.rx = Some((f, now_ns));
        self.fed = 0;
        self.mic.clear();
        Some(f.rate_hz)
    }

    /// The P4's side of the wires may be another: whether to look at it again,
    /// asked once each time.
    pub fn asks(&mut self) -> bool {
        std::mem::take(&mut self.asks)
    }

    /// The codec's serial port or its clocks were set, and so may the P4's.
    pub fn set_up(&mut self) {
        self.asks = self.tx.is_some() || self.rx.is_some();
    }

    /// What the P4 has on the wires. None: nobody knows.
    pub fn wired(&mut self, es: &mut Es8311, wires: Option<Wires>) {
        es.mclk(wires.and_then(|w| w.mclk));
        if let (Some(w), Some(f)) = (wires, self.tx.or(self.rx.map(|(f, _)| f))) {
            es.frames(f.rate_hz, if w.leads { w.frame() } else { f.bits * f.channels });
        }
        (self.wires, self.reads) = (wires, None);
    }

    /// How each end reads the other, as they are set now; and whether there
    /// are clocks at all.
    fn agree(&mut self, es: &Es8311) -> bool {
        let Some(wires) = &self.wires else { return true };
        // Its SCLKs in a frame are the same whatever its MCLK.
        let master = es.clocks(12_288_000).map(|(sclk, lrck)| (sclk / lrck).round() as u32);
        let port = (es.words(), master);
        if self.reads.as_ref().is_none_or(|(p, _)| *p != port) {
            self.reads = Some((port, wires.reads(port.0, master)));
        }
        wires.leads || master.is_some()
    }

    /// What of the wires is not emulated, once each.
    pub fn odd(&mut self, es: &Es8311) -> Option<&'static str> {
        let wires = self.wires?;
        let all = [
            (wires.pdm(), "the P4 has its I2S in PDM, which the codec does not read: how that sounds is not emulated"),
            (
                wires.leads && es.clocks(12_288_000).is_some(),
                "it is the master of the I2S (register 0, bit 6), and so is the P4: how two at once sound is not emulated",
            ),
        ];
        let i = all.iter().zip(self.said).position(|((is, _), said)| *is && !said)?;
        self.said[i] = true;
        Some(all[i].1)
    }

    /// The amplifier's enable. On from the start, for a board with no C5.
    pub fn set_amp(&mut self, on: bool, now_ns: u64) {
        self.amp.ctrl(on, now_ns);
    }

    /// What VSYS gives now.
    pub fn set_supply(&mut self, volts: f64) {
        self.supply_v = volts;
    }

    /// The codec's output, through the board's filter to the speaker: its sound.
    fn speak(&mut self, v: f64, rate: u32, now_ns: u64) -> f64 {
        let w = (std::f64::consts::PI * OUT_HZ / rate as f64).tan();
        let out = (v - self.filter[0] + (1.0 - w) * self.filter[1]) / (1.0 + w);
        self.filter = [v, out];
        let out = self.amp.out(out * OUT_V, self.supply_v, now_ns) / FULL_V;
        self.speaker += out * out / rate as f64;
        self.speaks.pass(out * SPEAKER_BY, rate)
    }

    /// What the chip played, its last sample clocked out at `now_ns`: PCM_OUT
    /// payloads for the page (rate u32, one channel), none for silence.
    pub fn played(&mut self, es: &mut Es8311, pcm: &[u8], now_ns: u64) -> Vec<Vec<u8>> {
        let Some(f) = self.tx else { return vec![] };
        let width = (f.bits / 8) as usize;
        let slots = f.channels as usize;
        if width == 0 || slots == 0 || f.rate_hz == 0 {
            return vec![];
        }
        let long_ns = (pcm.len() / (width * slots)) as u64 * 1_000_000_000 / f.rate_hz as u64;
        self.asks |= now_ns.saturating_sub(long_ns) > self.sent_ns + STOPPED_NS;
        self.sent_ns = now_ns;
        // No later than what is kept of what went out.
        self.echo_ns = self.echo_ns.max(long_ns + ECHO_NS - 5_000_000).min(400_000_000);
        let clocked = self.agree(es);
        let end = index(now_ns, f.rate_hz);
        let first = end.saturating_sub((pcm.len() / (width * slots)) as u64);
        let n = self.past.len() as u64;
        // With no receiver the DAC still plays the ADC, if it is told to.
        let (looped, alone) = (es.loops(), self.rx.is_none());
        let mut out = Vec::with_capacity(pcm.len() / (width * slots));
        for (i, frame) in pcm.chunks_exact(width * slots).enumerate() {
            let slot = |k: usize| sample(&frame[k * width..(k + 1) * width]);
            let sent = match &self.reads {
                Some((_, reads)) => {
                    let mut all = [0.0; SLOTS];
                    all.iter_mut().take(slots).enumerate().for_each(|(k, v)| *v = slot(k));
                    reads.codec.each_ref().map(|bits| word(bits, &all, f.bits))
                }
                // LRCK is low for the first half of the slots, however many.
                None => [slot(0), slot(slots / 2)],
            };
            let v = match (looped, alone) {
                _ if !clocked => 0.0,
                (false, _) if self.reads.is_some() => es.takes(sent[0], sent[1]),
                (false, _) => es.dac(sent[0], sent[1]),
                (true, true) => {
                    let heard = self.hears(es, 0.0, f.rate_hz);
                    es.convert(heard)
                }
                (true, false) => 0.0,
            };
            let mut heard = 0.0;
            if !looped || alone {
                heard = self.speak(v, f.rate_hz, now_ns);
                out.push(pcm16(heard));
            }
            let at = first + i as u64;
            self.past[(at % n) as usize] = Past { at, heard: heard as f32, sent: sent.map(|v| v as f32) };
        }
        frames(&out, f.rate_hz)
    }

    /// What the Mac's microphone heard, mono at the receive rate.
    pub fn heard(&mut self, mono: &[i16]) {
        let Some((f, _)) = self.rx else { return };
        self.mic.extend(mono);
        // Half a second at most: older sound is latency, as a board's RX DMA
        // would have dropped it.
        let keep = f.rate_hz as usize / 2;
        if self.mic.len() > keep {
            self.mic.drain(..self.mic.len() - keep);
        }
    }

    /// One sample of the ADC, with @sound at the microphone, at @rate.
    fn hears(&mut self, es: &mut Es8311, sound: f64, rate: u32) -> f64 {
        let sound = self.hears.pass(sound, rate);
        let v = zts6211e(sound, self.noise());
        self.held += (v - self.held) * std::f64::consts::TAU * MIC_HZ / rate as f64;
        let adc = self.noise() * ADC_NOISE;
        es.adc(Input::Analog((v - self.held) / ADC_V), adc)
    }

    /// The receiver's samples up to [`LEAD_NS`] past `now_ns`, in its
    /// format, or None when it has had them already (or has no format yet).
    pub fn supply(&mut self, es: &mut Es8311, now_ns: u64) -> Option<Vec<u8>> {
        let (f, since) = self.rx?;
        if now_ns < since || f.rate_hz == 0 || f.channels == 0 {
            return None;
        }
        let at = |ns: u64| index(ns, f.rate_hz);
        let due = at(now_ns - since + LEAD_NS);
        if due.saturating_sub(self.fed) > at(LEAD_NS + BEHIND_NS) {
            self.fed = due - at(LEAD_NS);
        }
        if due <= self.fed {
            return None;
        }
        // The index of what went out for the receiver's first new sample,
        // echo_ns earlier; only when both run at one rate.
        let from = self
            .tx
            .filter(|t| t.rate_hz == f.rate_hz && !self.past.is_empty())
            .map(|_| (at(since) + self.fed) as i64 - at(self.echo_ns) as i64);
        let n = (due - self.fed) as usize;
        self.fed = due;
        let width = (f.bits / 8) as usize;
        let clocked = self.agree(es);
        let looped = es.loops() && clocked;
        let mut out = Vec::with_capacity(n * width * f.channels as usize);
        for k in 0..n {
            let past = from
                .and_then(|e| u64::try_from(e + k as i64).ok())
                .map(|i| (i, self.past[(i % self.past.len() as u64) as usize]))
                .filter(|(i, p)| p.at == *i)
                .map_or(NEVER, |(_, p)| p);
            let mac = self.mic.pop_front().unwrap_or(0) as f64 / 32768.0;
            let own = self.way.pass(past.heard as f64 * COUPLE, f.rate_hz);
            let v = if clocked { self.hears(es, mac * MIC + own, f.rate_hz) } else { 0.0 };
            self.listened += v * v / f.rate_hz as f64;
            if looped {
                let played = es.convert(v);
                let heard = self.speak(played, f.rate_hz, now_ns);
                self.looped.push(pcm16(heard));
            }
            let sent = past.sent.map(|v| v as f64);
            if let Some(((words, _), reads)) = &self.reads {
                let two = es.gives(v, sent[0], sent[1]);
                for c in 0..f.channels as usize {
                    put(&mut out, reads.p4.get(c).map_or(0.0, |bits| word(bits, &two, words[1].bits)), width);
                }
                continue;
            }
            let two = es.slots(v, sent[0], sent[1]);
            for c in 0..f.channels {
                // The first slot of each half; the others are empty.
                let half = (f.channels / 2).max(1);
                put(&mut out, if c % half == 0 { two[(c / half) as usize & 1] } else { 0.0 }, width);
            }
        }
        Some(out)
    }

    /// The ADC as the speaker plays it (ADC2DAC_SEL): PCM_OUT payloads.
    pub fn take_looped(&mut self) -> Vec<Vec<u8>> {
        match self.rx {
            Some((f, _)) if self.looped.len() >= LEAST => frames(&std::mem::take(&mut self.looped), f.rate_hz),
            _ => vec![],
        }
    }

    /// The levels of the last tenth of a second, once it is over and if they
    /// are others.
    pub fn levels(&mut self, es: &Es8311, now_ns: u64) -> Option<Levels> {
        let gone = now_ns.saturating_sub(self.levels_ns);
        if gone < LEVELS_NS {
            return None;
        }
        // Of a sine at full scale the mean square is a half.
        let mean = |sum: f64| 2.0 * sum / (gone as f64 / 1e9);
        let db = |mean: f64| (mean > 1e-10).then(|| 10.0 * mean.log10());
        let (speaker, mic) = (mean(self.speaker), mean(self.listened));
        let now = Levels {
            amp_off: !self.amp.is_on(),
            speaker_db: db(speaker),
            speaker_mw: if db(speaker).is_some() { speaker * FULL_MW } else { 0.0 },
            listens: self.rx.is_some() && es.listens(),
            mic_db: db(mic),
        };
        (self.levels_ns, self.speaker, self.listened) = (now_ns, 0.0, 0.0);
        (now != self.levels).then(|| {
            self.levels = now;
            now
        })
    }

    /// The chip reset at `now_ns`: a new timeline, and nothing queued.
    pub fn reset(&mut self, es: &mut Es8311, now_ns: u64) {
        self.wired(es, None);
        self.sent_ns = now_ns;
        if let Some((_, since)) = &mut self.rx {
            *since = now_ns;
        }
        self.fed = 0;
        self.mic.clear();
        self.past.fill(NEVER);
        self.amp.restart();
        (self.levels_ns, self.speaker, self.listened) = (now_ns, 0.0, 0.0);
    }

    /// Noise of an rms of 1: the sum of twelve even ones is near a bell.
    fn noise(&mut self) -> f64 {
        let mut sum = 0.0;
        for _ in 0..3 {
            let x = &mut self.noise; // xorshift32
            *x ^= *x << 13;
            *x ^= *x >> 17;
            *x ^= *x << 5;
            sum += x.to_le_bytes().iter().map(|b| *b as f64 / 256.0).sum::<f64>();
        }
        sum - 6.0
    }
}

/// PCM_OUT payloads of @pcm, but for the silent ones.
fn frames(pcm: &[i16], rate: u32) -> Vec<Vec<u8>> {
    pcm.chunks(CHUNK)
        .filter(|c| c.iter().any(|&v| v != 0))
        .map(|c| {
            let mut p = Vec::with_capacity(5 + c.len() * 2);
            p.extend_from_slice(&rate.to_le_bytes());
            p.push(1);
            for v in c {
                p.extend_from_slice(&v.to_le_bytes());
            }
            p
        })
        .collect()
}

fn pcm16(v: f64) -> i16 {
    (v * PAGE * 32768.0).round() as i16 // which stops at its ends
}

/// The sample of a little-endian container, as a fraction of full scale.
fn sample(b: &[u8]) -> f64 {
    let v = b.iter().rev().fold(0i64, |v, b| v << 8 | *b as i64);
    let bits = 8 * b.len() as u32;
    let v = v << (64 - bits) >> (64 - bits);
    v as f64 / (1u64 << (bits - 1)) as f64
}

/// One sample in a container `width` bytes wide, little-endian.
fn put(out: &mut Vec<u8>, v: f64, width: usize) {
    if width > 0 {
        let one = (1u64 << (8 * width - 1)) as f64;
        let v = (v * one).floor().clamp(-one, one - 1.0) as i64;
        out.extend_from_slice(&v.to_le_bytes()[..width]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kodedot_chips::{Chip, Ctx};

    const TX: I2sFormat = I2sFormat { receive: false, rate_hz: 48000, channels: 2, bits: 16 };
    const RX: I2sFormat = I2sFormat { receive: true, rate_hz: 48000, channels: 2, bits: 16 };
    /// Frames in a millisecond at 48 kHz.
    const MS: usize = 48;

    /// The codec up as Espressif's driver leaves it, and then @more. The
    /// start of the ADC is over.
    fn up(more: &[(u8, u8)]) -> (Codec, Es8311) {
        let mut es = Es8311::default();
        let mut ctx = Ctx::default();
        let start = [
            (0x44, 0x08),
            (0x01, 0x3F),
            (0x09, 0x0C),
            (0x0A, 0x0C),
            (0x00, 0x80),
            (0x17, 0xBF),
            (0x0E, 0x02),
            (0x12, 0x00),
            (0x14, 0x1A),
            (0x0D, 0x01),
            (0x1B, 0x0A),
            (0x1C, 0x6A),
            (0x32, 0xBF),
        ];
        for (r, v) in start.iter().chain(more) {
            es.write(&mut ctx, *r, &[*v]);
        }
        es.frames(48000, 32);
        for _ in 0..48000 {
            es.adc(Input::Analog(0.0), 0.0);
        }
        (Codec::new(), es)
    }

    fn stereo(frames: &[(i16, i16)]) -> Vec<u8> {
        frames.iter().flat_map(|(l, r)| [l.to_le_bytes(), r.to_le_bytes()].concat()).collect()
    }

    fn tone(hz: f64, peak: f64, n: usize) -> Vec<(i16, i16)> {
        let at = |i: usize| (peak * (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin()) as i16;
        (0..n).map(|i| (at(i), 0)).collect()
    }

    fn samples(p: &[u8]) -> Vec<i16> {
        p.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
    }

    fn left(p: &[u8]) -> Vec<i16> {
        samples(p).into_iter().step_by(2).collect()
    }

    fn rms(s: &[i16]) -> f64 {
        (s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
    }

    /// What the page gets of a second of a tone at half of full scale.
    fn rms_of(hz: f64, more: &[(u8, u8)]) -> f64 {
        let (mut c, mut es) = up(more);
        c.format(&mut es, TX, 0);
        let out = c.played(&mut es, &stereo(&tone(hz, 16384.0, 48000)), 1_000_000_000);
        rms(&out.iter().flat_map(|p| samples(&p[5..])).collect::<Vec<_>>())
    }

    #[test]
    fn the_speaker_plays_the_left_slot_through_the_output_filter() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, TX, 0);
        let out = c.played(&mut es, &stereo(&[(1000, -7), (-2000, 7)]), 0);
        assert_eq!(out.len(), 1);
        assert_eq!(&out[0][..5], &[0x80, 0xbb, 0, 0, 1], "48000 Hz, one channel");
        assert_eq!(samples(&out[0][5..]).len(), 2);
        let full = PAGE * 16384.0 / 2f64.sqrt();
        let db = |hz: f64| 20.0 * (rms_of(hz, &[]) / full).log10();
        // The filter, the speaker by its data sheet and the case.
        assert!(db(100.0) < -50.0, "a bass is not there");
        for (hz, is) in [(440.0, -24.9), (1300.0, 4.6), (3000.0, -0.7), (8000.0, 5.0), (14_000.0, -6.8)] {
            assert!((db(hz) - is).abs() < 0.5, "{hz} Hz: {}", db(hz));
        }
    }

    #[test]
    fn silence_and_a_muted_dac_send_nothing_and_nothing_before_the_format() {
        let (mut c, mut es) = up(&[]);
        assert!(c.played(&mut es, &stereo(&[(1000, 0)]), 0).is_empty(), "no format yet");
        c.format(&mut es, TX, 0);
        assert!(c.played(&mut es, &stereo(&[(0, 5); 240]), 0).is_empty(), "the left slot silent");
        let (mut c, mut es) = up(&[(0x31, 0x60)]);
        c.format(&mut es, TX, 0);
        assert!(c.played(&mut es, &stereo(&[(1000, 0)]), 0).is_empty(), "muted");
    }

    #[test]
    fn containers_of_any_width_are_read_and_written() {
        for (v, bytes) in
            [(0.5, vec![0x40]), (-0.5, vec![0, 0xC0]), (0.25, vec![0, 0, 0x20]), (-1.0, vec![0, 0, 0, 0x80])]
        {
            assert_eq!(sample(&bytes), v);
            let mut out = vec![];
            put(&mut out, v, bytes.len());
            assert_eq!(out, bytes);
        }
    }

    #[test]
    fn the_speaker_goes_out_in_frames_of_a_thousand_samples() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, TX, 0);
        let out = c.played(&mut es, &stereo(&tone(1000.0, 9000.0, 2500)), 1_000_000_000);
        assert_eq!(out.iter().map(|p| (p.len() - 5) / 2).collect::<Vec<_>>(), vec![1024, 1024, 452]);
    }

    #[test]
    fn the_receiver_is_fed_ahead_of_emulated_time_once_and_no_more() {
        let (mut c, mut es) = up(&[]);
        assert_eq!(c.supply(&mut es, 1_000_000), None, "no receive format yet");
        assert_eq!(c.format(&mut es, RX, 1_000_000), Some(48000));
        assert_eq!(c.supply(&mut es, 1_000_000).unwrap().len(), 5 * MS * 4, "5 ms of stereo 16-bit");
        assert_eq!(c.supply(&mut es, 1_000_000), None, "already fed");
        assert_eq!(c.supply(&mut es, 2_000_000).unwrap().len(), MS * 4, "a millisecond more");
        assert_eq!(c.format(&mut es, RX, 20_000_000), None, "the same format again is not news");
    }

    #[test]
    fn a_quiet_desk_is_the_microphone_s_noise_in_both_slots() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, RX, 0);
        let s: Vec<i16> =
            (0..100).filter_map(|ms| c.supply(&mut es, ms * 1_000_000)).flat_map(|p| samples(&p)).collect();
        let l: Vec<i16> = s.iter().step_by(2).copied().collect();
        // -103 dBV and 30 dB of gain: 5 LSB.
        assert!((4.0..7.0).contains(&rms(&l)), "{}", rms(&l));
        assert_eq!(l, s.iter().skip(1).step_by(2).copied().collect::<Vec<_>>(), "ADC + ADC, as it comes");
    }

    #[test]
    fn the_microphone_hears_the_mac_at_the_gain_that_is_set() {
        let peak = |more: &[(u8, u8)]| {
            let (mut c, mut es) = up(more);
            c.format(&mut es, RX, 0);
            c.heard(&tone(1000.0, 10_000.0, 5 * MS).iter().map(|t| t.0).collect::<Vec<_>>());
            left(&c.supply(&mut es, 0).unwrap()).into_iter().max().unwrap() as f64
        };
        assert!((peak(&[]) / 10_000.0 - 1.0).abs() < 0.05, "{}", peak(&[]));
        assert!((peak(&[(0x14, 0x18)]) / 5_012.0 - 1.0).abs() < 0.05, "6 dB less of PGA");
        assert!(peak(&[(0x14, 0x0A)]) < 10.0, "no input selected");
        assert_eq!(peak(&[(0x0E, 0x6A)]), 0.0, "an ADC that is off");
    }

    #[test]
    fn the_microphone_hears_the_speaker_echo_ns_after_it_played() {
        // The speaker plays a loud tone from 100 ms to 105 ms; the receiver,
        // fed from 0, hears it from 111 ms to 116 ms.
        let (mut c, mut es) = up(&[(0x14, 0x14), (0x16, 0x00)]);
        c.format(&mut es, TX, 0);
        c.format(&mut es, RX, 0);
        let mut heard = vec![];
        for ms in 0..=130u64 {
            if ms == 105 {
                c.played(&mut es, &stereo(&tone(4000.0, 25_600.0, 5 * MS)), 105_000_000);
            }
            if let Some(p) = c.supply(&mut es, ms * 1_000_000) {
                heard.extend(left(&p));
            }
        }
        let most = *heard.iter().max().unwrap();
        let loud: Vec<usize> = (0..heard.len()).filter(|&i| heard[i].abs() > most / 3).collect();
        let (first, last) = (loud[0], loud[loud.len() - 1]);
        assert!((111 * MS..111 * MS + 24).contains(&first), "{first}");
        assert!((116 * MS - 12..117 * MS + 24).contains(&last), "{last}");
        // On the real one, set the same, 660.
        assert!((560..780).contains(&most), "{most}");
    }

    #[test]
    fn the_microphone_hears_the_speaker_whole_with_long_dma_buffers() {
        let (mut c, mut es) = up(&[]);
        let slow = |f: I2sFormat| I2sFormat { rate_hz: 16_000, ..f };
        c.format(&mut es, slow(TX), 0);
        c.format(&mut es, slow(RX), 0);
        // 240 frames, 15 ms, as each is over.
        let sound = stereo(&tone(6000.0, 3000.0, 240));
        let mut heard = vec![];
        for ms in 0..=300u64 {
            if ms > 0 && ms.is_multiple_of(15) {
                c.played(&mut es, &sound, ms * 1_000_000);
            }
            heard.extend(c.supply(&mut es, ms * 1_000_000).map_or(vec![], |p| left(&p)));
        }
        let loud = heard[100 * 16..].iter().max().unwrap() / 2;
        assert!(heard[100 * 16..].chunks(16).all(|ms| ms.iter().any(|v| *v > loud)), "a hole");
    }

    #[test]
    fn what_the_p4_sends_comes_back_beside_the_adc_if_asked_for() {
        // ADCDAT_SEL 5, "ADC + DACR": Espressif's driver sets it for an echo canceller.
        let (mut c, mut es) = up(&[(0x44, 0x58)]);
        c.format(&mut es, TX, 0);
        c.format(&mut es, RX, 0);
        c.supply(&mut es, 0);
        c.played(&mut es, &stereo(&[(0, 1234); 5 * MS]), 5_000_000);
        let s = samples(&c.supply(&mut es, 10_000_000).unwrap());
        assert!(s.iter().skip(1).step_by(2).any(|&v| v == 1234));
        assert!(s.iter().step_by(2).all(|&v| v.abs() < 100));
    }

    #[test]
    fn the_adc_goes_to_the_speaker_if_asked_for() {
        let (mut c, mut es) = up(&[(0x44, 0x88)]);
        c.format(&mut es, RX, 0);
        c.heard(&tone(2000.0, 10_000.0, 10 * MS).iter().map(|t| t.0).collect::<Vec<_>>());
        c.supply(&mut es, 0);
        c.supply(&mut es, 5_000_000);
        let out = c.take_looped();
        let s = samples(&out[0][5..]);
        assert_eq!(s.len(), 10 * MS);
        // 2 kHz is near the speaker's resonance.
        assert!((rms(&s) / (7071.0 * PAGE * 1.14) - 1.0).abs() < 0.1, "{}", rms(&s));
    }

    #[test]
    fn with_the_amplifier_off_nothing_is_heard() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, TX, 0);
        let second = |c: &mut Codec, es: &mut Es8311, at_ms: u64| {
            c.played(es, &stereo(&tone(4000.0, 25_600.0, 5 * MS)), at_ms * 1_000_000).len()
        };
        assert_eq!(second(&mut c, &mut es, 100), 1, "on, if nobody turns it off");
        c.set_amp(false, 100_000_000);
        for at in [105, 110, 115] {
            second(&mut c, &mut es, at); // the speaker comes to rest
        }
        assert_eq!(second(&mut c, &mut es, 195), 0);
        assert!(c.levels(&es, 200_000_000).unwrap().amp_off);
        c.set_amp(true, 200_000_000);
        assert_eq!(second(&mut c, &mut es, 371), 0, "it takes 172 ms to wake up");
        assert_eq!(second(&mut c, &mut es, 378), 1);
    }

    #[test]
    fn a_square_is_cut_at_what_feeds_the_amplifier() {
        // The filter makes its steps twice as tall: 4.8 V, and VSYS has less.
        let mw = |supply: f64| {
            let (mut c, mut es) = up(&[]);
            c.format(&mut es, TX, 0);
            c.set_supply(supply);
            let square = |i: usize| (if (i / 40).is_multiple_of(2) { 32767 } else { -32767 }, 0);
            c.played(&mut es, &stereo(&(0..100 * MS).map(square).collect::<Vec<_>>()), 100_000_000);
            c.levels(&es, 100_000_000).unwrap().speaker_mw
        };
        assert!(mw(3.5) < mw(5.5) * 0.99, "{} {}", mw(3.5), mw(5.5));
    }

    #[test]
    fn the_levels_are_said_as_they_change() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, TX, 0);
        assert_eq!(c.levels(&es, 50_000_000), None, "too soon");
        c.played(&mut es, &stereo(&tone(4000.0, 32767.0, 100 * MS)), 100_000_000);
        let now = c.levels(&es, 100_000_000).unwrap();
        assert!((now.speaker_mw - 501.0).abs() < 8.0, "{now:?}");
        assert!(now.speaker_db.unwrap().abs() < 0.2 && !now.listens, "{now:?}");
        assert_eq!(c.levels(&es, 200_000_000), Some(Levels::default()));
        assert_eq!(c.levels(&es, 300_000_000), None, "still silent");
    }

    #[test]
    fn a_clock_that_jumps_is_not_a_backlog() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, RX, 0);
        c.supply(&mut es, 0);
        assert_eq!(c.supply(&mut es, 10_000_000_000).unwrap().len(), 5 * MS * 4, "5 ms from now, not ten seconds");
    }

    #[test]
    fn a_reset_starts_a_new_timeline_with_nothing_queued() {
        let (mut c, mut es) = up(&[]);
        c.format(&mut es, TX, 0);
        c.format(&mut es, RX, 5_000_000_000);
        c.heard(&[10_000; 100]);
        c.played(&mut es, &stereo(&tone(4000.0, 25_600.0, 1000)), 5_020_000_000);
        c.reset(&mut es, 0);
        let l = left(&c.supply(&mut es, 0).unwrap());
        assert_eq!(l.len(), 5 * MS);
        assert!(l.iter().all(|v| v.abs() <= 40));
    }
}
