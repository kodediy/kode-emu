// SPDX-License-Identifier: GPL-3.0-or-later
//! The Kode Dot's infrared, on its ESP32-C5, as an esp-emu virtual part, for
//! the tab. How its circuit works is kodedot-board's `ir.rs`, the same that
//! kode-emu has on a computer.
//!
//! The board names the pins TX (IO24) and RX (IO23).

use std::collections::VecDeque;

use esp_part::prelude::*;
use kodedot_board::ir::{hears, Front, Sent, Signal};

#[derive(Default)]
pub struct Ir {
    tx: Option<u32>,
    rx: Option<u32>,
    front: Front,
    /// IO23 held high yet (no light), once the part runs.
    idle_driven: bool,
    to_say: VecDeque<EmulatorMessage>,
    /// The last thing the app sent, and how many it has sent.
    sent: Option<Sent>,
    sent_count: u32,
    /// What came of the last thing somebody sent to it, and how many have.
    came: String,
    came_count: u32,
}

impl Ir {
    fn sent(&mut self, sent: impl IntoIterator<Item = Sent>) {
        for s in sent {
            self.sent = Some(s);
            self.sent_count += 1;
        }
    }

    /// `METRES:SIGNALS`, as [`Signal::read`] takes them.
    fn play(&mut self, what: &str) -> Result<String, String> {
        let (metres, text) = what.split_once(':').ok_or("it is METRES:SIGNALS")?;
        let metres =
            metres.parse().ok().filter(|m| (0.05..=100.0).contains(m)).ok_or("it is from 0.05 to 100 metres away")?;
        let signals = Signal::read(text)?;
        let said = signals.iter().map(|s| Sent::of(s).said()).collect::<Vec<_>>().join("; ");
        let deaf = if hears(&signals, metres) == 0 {
            format!(", which its receiver does not hear from {metres} m")
        } else {
            String::new()
        };
        self.front.play(signals, metres);
        Ok(said + &deaf)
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
        if Some(pin) == self.tx {
            let sent = self.front.edges(at_ns, first_level, widths_ns);
            self.sent(sent);
        }
    }

    fn on_input(&mut self, name: &str) {
        if let Some(what) = name.strip_prefix("play:") {
            self.came = self.play(what).unwrap_or_else(|e| e);
            self.came_count += 1;
        }
    }

    fn poll(&mut self, now_ns: u64) -> Option<EmulatorMessage> {
        let rx = self.rx?;
        if !self.idle_driven {
            self.idle_driven = true;
            return Some(drive(rx, true, now_ns));
        }
        let (sent, pulse) = self.front.clock(now_ns);
        self.sent(sent);
        self.to_say.extend(pulse.map(|(at, first, widths)| play(rx, first, &widths, at)));
        self.to_say.pop_front()
    }

    /// The last thing the app sent: `sent` counts them, `said` says it,
    /// `nec_addr`/`nec_cmd` when it was NEC, `carrier_hz` and `symbols` its
    /// marks and spaces. `came` counts what was sent to it, `came_said` the last.
    fn state(&self) -> Option<State> {
        let mut s = State::new()
            .set("sent", self.sent_count.to_string())
            .set("came", self.came_count.to_string())
            .set("came_said", self.came.clone());
        if let Some(sent) = &self.sent {
            let (addr, cmd) =
                sent.nec().map_or((String::new(), String::new()), |(a, c)| (a.to_string(), c.to_string()));
            let symbols: Vec<String> = sent.symbols.iter().map(|y| format!("{}/{}", y.mark_us, y.space_us)).collect();
            s = s
                .set("said", sent.said())
                .set("nec_addr", addr)
                .set("nec_cmd", cmd)
                .set("carrier_hz", sent.carrier_hz.to_string())
                .set("symbols", symbols.join(" "));
        }
        Some(s)
    }
}

esp_part::export_part!(Ir, buffer = 16384);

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

    #[test]
    fn it_drives_the_receiver_and_reads_the_emitters_as_edges() {
        let mut part = wired();
        let claims = part.claims();
        let Some(claim::What::Gpio(g)) = &claims[0].what else { panic!("{claims:?}") };
        assert_eq!((g.drive_pins, g.edge_pins), (1 << 23, 1 << 24));
        assert!(Ir::default().claims().is_empty(), "unwired, it claims nothing");
        let m = part.poll(1000).expect("IO23 driven at once");
        assert!(matches!(m.payload, Some(Payload::GpioDrive(GpioDrive { pin: 23, level: true }))), "{m:?}");
        assert!(part.poll(1000).is_none());
    }

    #[test]
    fn what_is_in_front_is_heard_and_what_the_app_sends_is_said() {
        let mut part = wired();
        part.poll(0);
        part.on_input("play:1:nec 0x00ff 0x45");
        let mut changes = 0;
        for ms in 1..200 {
            while let Some(m) = part.poll(ms * 1_000_000) {
                let Some(Payload::PulseDrive(p)) = m.payload else { panic!("{m:?}") };
                assert_eq!(p.pin, 23);
                changes += 1 + p.widths_ns.len();
            }
        }
        assert_eq!(changes, 68);
        assert_eq!(part.state().unwrap().get("came_said"), Some("NEC addr=0x00ff cmd=0x0045"));
        part.on_input("play:1:hello");
        assert_eq!(part.state().unwrap().get("came"), Some("2"));

        // esp-emu gives the marks without their carrier.
        let widths: Vec<u32> = Signal::nec(0x0102, 0x7f80).us.iter().map(|us| us * 1000).collect();
        part.on_edges(24, true, &widths, 200_000_000);
        part.poll(400_000_000);
        let s = part.state().unwrap();
        assert_eq!((s.get("sent"), s.get("said")), (Some("1"), Some("NEC addr=0x0102 cmd=0x7f80")));
        assert_eq!((s.get("nec_addr"), s.get("nec_cmd")), (Some("258"), Some("32640")));
    }
}
