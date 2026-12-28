// SPDX-License-Identifier: GPL-3.0-or-later
//! The Kode Dot's infrared, on its ESP32-C5, as an esp-emu virtual part:
//! what kode-emu's `ir.rs` is natively, for the tab.
//!
//! - **What an app sends:** kode_slave_c5 drives the emitters on IO24 with
//!   RMT, the marks on a 38 kHz carrier. The part reads IO24 as edges, turns
//!   the carrier back into marks and spaces, and keeps the last frame: its
//!   NEC address and command when it is one, in its state.
//! - **A remote pointed at it:** the TSOP75338 on IO23 is active low. The
//!   part holds IO23 high (no light) and, on the input `nec:ADDR,CMD`, plays
//!   the NEC frame into it as the TSOP gives it: low through each mark.
//!
//! The board names the pins TX (IO24) and RX (IO23).

use esp_part::prelude::*;

/// A level held longer than this is not the carrier's: a mark has ended.
const CARRIER_GAP_NS: u64 = 100_000;
/// A space longer than this ends a frame (NEC's longest is 4.5 ms; a repeat
/// comes some 40 ms after).
const FRAME_END_NS: u64 = 15_000_000;
/// The most symbols a frame holds here; past it, it is cut.
const MAX_SYMBOLS: usize = 256;

/// One mark and the space after it, in microseconds, as kode-sdk's symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub mark_us: u32,
    pub space_us: u32,
}

/// IO24's edges back into marks and spaces.
#[derive(Debug, Default)]
pub struct Receiver {
    level: bool,
    mark_from: Option<u64>,
    last_fall: u64,
    symbols: Vec<Symbol>,
}

fn us(ns: u64) -> u32 {
    u32::try_from(ns / 1000).unwrap_or(u32::MAX)
}

impl Receiver {
    /// A run of edges: `first_level` at `at_ns`, toggled after each width.
    /// The frames it finished, oldest first.
    pub fn edges(&mut self, at_ns: u64, first_level: bool, widths_ns: &[u32]) -> Vec<Vec<Symbol>> {
        let mut done = vec![];
        let (mut t, mut level) = (at_ns, first_level);
        done.extend(self.transition(t, level));
        for w in widths_ns {
            t += u64::from(*w);
            level = !level;
            done.extend(self.transition(t, level));
        }
        done
    }

    /// The emulated time went on to `now_ns`: a frame whose last mark ended
    /// long enough ago is over.
    pub fn tick(&mut self, now_ns: u64) -> Option<Vec<Symbol>> {
        match self.mark_from {
            Some(_) if !self.level && now_ns.saturating_sub(self.last_fall) > FRAME_END_NS => self.finish(0),
            _ => None,
        }
    }

    fn transition(&mut self, t: u64, level: bool) -> Option<Vec<Symbol>> {
        if level == self.level {
            return None;
        }
        self.level = level;
        if !level {
            self.last_fall = t;
            return None;
        }
        let Some(from) = self.mark_from else {
            self.mark_from = Some(t);
            return None;
        };
        let gap = t.saturating_sub(self.last_fall);
        if gap > FRAME_END_NS {
            let frame = self.finish(0);
            self.mark_from = Some(t);
            return frame;
        }
        if gap > CARRIER_GAP_NS {
            self.push(Symbol { mark_us: us(self.last_fall - from), space_us: us(gap) });
            self.mark_from = Some(t);
        }
        None
    }

    fn push(&mut self, s: Symbol) {
        if self.symbols.len() < MAX_SYMBOLS {
            self.symbols.push(s);
        }
    }

    fn finish(&mut self, space_us: u32) -> Option<Vec<Symbol>> {
        let from = self.mark_from.take()?;
        self.push(Symbol { mark_us: us(self.last_fall.saturating_sub(from)), space_us });
        Some(std::mem::take(&mut self.symbols))
    }
}

// ---- NEC, as kode-sdk's knec.c has it -----------------------------------------

const LEADER_MARK_US: u32 = 9000;
const LEADER_SPACE_US: u32 = 4500;
const BIT_MARK_US: u32 = 560;
const ZERO_SPACE_US: u32 = 560;
const ONE_SPACE_US: u32 = 1690;
/// A mark may run this long past its window (KNEC_MARK_EXCESS_US).
const MARK_EXCESS_US: u32 = 200;
const NEC_SYMBOLS: usize = 34;

fn space_ok(got: u32, nominal: u32) -> bool {
    got >= nominal - nominal / 4 && got <= nominal + nominal / 4
}

fn mark_ok(got: u32, nominal: u32) -> bool {
    got >= nominal - nominal / 4 && got <= nominal + nominal / 4 + MARK_EXCESS_US
}

/// A NEC frame's address and command, 16 bits each, LSB first; None when it
/// is not one.
pub fn nec(symbols: &[Symbol]) -> Option<(u16, u16)> {
    if symbols.len() < NEC_SYMBOLS
        || !mark_ok(symbols[0].mark_us, LEADER_MARK_US)
        || !space_ok(symbols[0].space_us, LEADER_SPACE_US)
    {
        return None;
    }
    let mut word = 0u32;
    for (bit, s) in symbols[1..=32].iter().enumerate() {
        if !mark_ok(s.mark_us, BIT_MARK_US) {
            return None;
        }
        if space_ok(s.space_us, ONE_SPACE_US) {
            word |= 1 << bit;
        } else if !space_ok(s.space_us, ZERO_SPACE_US) {
            return None;
        }
    }
    if !mark_ok(symbols[33].mark_us, BIT_MARK_US) {
        return None;
    }
    Some((word as u16, (word >> 16) as u16))
}

/// A remote's NEC frame as the TSOP gives it: low through each mark, high
/// through each space and after, in ns.
pub fn nec_waveform(addr: u16, cmd: u16) -> (bool, Vec<u32>) {
    let word = u32::from(cmd) << 16 | u32::from(addr);
    let mut us = vec![LEADER_MARK_US, LEADER_SPACE_US];
    for bit in 0..32 {
        us.push(BIT_MARK_US);
        us.push(if word >> bit & 1 == 1 { ONE_SPACE_US } else { ZERO_SPACE_US });
    }
    us.push(BIT_MARK_US);
    (false, us.into_iter().map(|u| u * 1000).collect())
}

/// What the app sent, as kode-emu says it.
pub fn describe(symbols: &[Symbol]) -> String {
    match nec(symbols) {
        Some((addr, cmd)) => format!("NEC addr=0x{addr:04x} cmd=0x{cmd:04x}"),
        None => format!("{} marks, not NEC", symbols.len()),
    }
}

/// `nec:ADDR,CMD`, each decimal or 0x hex, 16 bits.
fn parse_nec(input: &str) -> Option<(u16, u16)> {
    let (a, c) = input.strip_prefix("nec:")?.split_once(',')?;
    let num = |s: &str| {
        let s = s.trim();
        match s.strip_prefix("0x") {
            Some(h) => u16::from_str_radix(h, 16).ok(),
            None => s.parse().ok(),
        }
    };
    Some((num(a)?, num(c)?))
}

// ---- the part ---------------------------------------------------------------

#[derive(Default)]
pub struct Ir {
    tx: Option<u32>,
    rx: Option<u32>,
    receiver: Receiver,
    /// IO23 held high yet (no light), once the part runs.
    idle_driven: bool,
    /// A remote's frame to play into IO23 at the next poll.
    remote: Option<(u16, u16)>,
    /// The last frame the app sent, and how many it has sent.
    sent: Option<Vec<Symbol>>,
    sent_count: u32,
}

impl Ir {
    fn heard(&mut self, frame: Vec<Symbol>) {
        self.sent = Some(frame);
        self.sent_count += 1;
    }
}

impl Device for Ir {
    const NAME: &'static str = "kodedot-ir";
    const ON_MESSAGE: bool = true;

    fn configure(&mut self, config: &PartConfig) {
        self.tx = config.pins.get("TX").copied();
        self.rx = config.pins.get("RX").copied();
    }

    /// IO23 driven, IO24 read as edges.
    fn claims(&self) -> Vec<Claim> {
        let bit = |p: Option<u32>| p.map_or(0, |p| 1u64 << p);
        if self.tx.is_none() && self.rx.is_none() {
            return vec![];
        }
        vec![Claim {
            what: Some(claim::What::Gpio(GpioClaim {
                drive_pins: bit(self.rx),
                watch_pins: 0,
                pwm_pins: 0,
                edge_pins: bit(self.tx),
            })),
        }]
    }

    fn on_edges(&mut self, pin: u32, first_level: bool, widths_ns: &[u32], at_ns: u64) {
        if Some(pin) != self.tx {
            return;
        }
        for frame in self.receiver.edges(at_ns, first_level, widths_ns) {
            self.heard(frame);
        }
    }

    fn on_input(&mut self, name: &str) {
        if let Some(f) = parse_nec(name) {
            self.remote = Some(f);
        }
    }

    fn poll(&mut self, now_ns: u64) -> Option<EmulatorMessage> {
        if let Some(frame) = self.receiver.tick(now_ns) {
            self.heard(frame);
        }
        let rx = self.rx?;
        if !self.idle_driven {
            self.idle_driven = true;
            return Some(drive(rx, true, now_ns));
        }
        let (addr, cmd) = self.remote.take()?;
        let (first, widths) = nec_waveform(addr, cmd);
        Some(play(rx, first, &widths, now_ns))
    }

    /// The last frame the app sent: `sent` counts them, `said` says the last,
    /// `nec_addr`/`nec_cmd` when it was NEC, `symbols` its marks and spaces.
    fn state(&self) -> Option<State> {
        let mut s = State::new().set("sent", self.sent_count.to_string());
        if let Some(frame) = &self.sent {
            let (addr, cmd) = nec(frame).map_or((String::new(), String::new()), |(a, c)| (a.to_string(), c.to_string()));
            let symbols: Vec<String> = frame.iter().map(|y| format!("{}/{}", y.mark_us, y.space_us)).collect();
            s = s.set("said", describe(frame)).set("nec_addr", addr).set("nec_cmd", cmd).set("symbols", symbols.join(" "));
        }
        Some(s)
    }
}

esp_part::export_part!(Ir, buffer = 4096);

#[cfg(test)]
mod tests {
    use super::*;
    use esp_part::Payload;

    fn wired() -> Ir {
        let mut part = Ir::default();
        let mut config = PartConfig::default();
        config.pins.insert("TX".into(), 24);
        config.pins.insert("RX".into(), 23);
        part.configure(&config);
        part
    }

    /// A NEC frame as kode_slave_c5's RMT puts it on IO24: each mark a 38 kHz
    /// carrier, as one run of edges starting at `at_ns`.
    fn emitted(addr: u16, cmd: u16) -> Vec<u32> {
        let (_, demod) = nec_waveform(addr, cmd);
        let half = 13_158u32; // half a 38 kHz period, in ns
        let mut widths = vec![];
        for pair in demod.chunks(2) {
            // A mark: high and low halves; its last low runs on through the
            // space after it.
            let cycles = (pair[0] / (2 * half)).max(1);
            for c in 0..cycles {
                widths.push(half);
                if c + 1 < cycles {
                    widths.push(half);
                }
            }
            if let Some(space) = pair.get(1) {
                widths.push(half + space);
            }
        }
        widths
    }

    #[test]
    fn it_drives_the_receiver_and_reads_the_emitters_as_edges() {
        let claims = wired().claims();
        let Some(claim::What::Gpio(g)) = &claims[0].what else { panic!("{claims:?}") };
        assert_eq!((g.drive_pins, g.edge_pins), (1 << 23, 1 << 24));
        assert!(Ir::default().claims().is_empty(), "unwired, it claims nothing");
    }

    #[test]
    fn the_receiver_is_dark_until_a_remote_is_pointed_at_it() {
        let mut part = wired();
        let m = part.poll(1000).expect("IO23 driven at once");
        assert!(matches!(m.payload, Some(Payload::GpioDrive(GpioDrive { pin: 23, level: true }))), "{m:?}");
        assert!(part.poll(1000).is_none());
    }

    #[test]
    fn a_remote_s_nec_frame_is_played_into_the_receiver() {
        let mut part = wired();
        part.poll(0);
        part.on_input("nec:0x00ff,0x45");
        let m = part.poll(5000).expect("the frame");
        let Some(Payload::PulseDrive(p)) = m.payload else { panic!("{m:?}") };
        assert_eq!((p.pin, p.first_level), (23, false));
        assert_eq!(p.widths_ns, nec_waveform(0x00ff, 0x45).1);
        assert!(part.poll(5000).is_none(), "once");
        part.on_input("press");
        assert!(part.poll(6000).is_none(), "not one of its inputs");
    }

    #[test]
    fn what_the_app_sends_is_read_back_as_nec() {
        let mut part = wired();
        part.on_edges(24, true, &emitted(0x0102, 0x7f80), 1_000_000);
        part.poll(200_000_000);
        let s = part.state().unwrap();
        assert_eq!(s.get("sent"), Some("1"));
        assert_eq!(s.get("said"), Some("NEC addr=0x0102 cmd=0x7f80"));
        assert_eq!((s.get("nec_addr"), s.get("nec_cmd")), (Some("258"), Some("32640")));
    }

    #[test]
    fn a_remote_is_written_as_nec_addr_cmd() {
        assert_eq!(parse_nec("nec:0x00ff,69"), Some((0x00ff, 69)));
        assert_eq!(parse_nec("nec:1"), None);
        assert_eq!(parse_nec("nec:70000,1"), None);
    }
}
