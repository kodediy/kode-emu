//! The Kode Dot's infrared, on its ESP32-C5: kode-emu is what is in front of
//! it. How its circuit works is [`kodedot_board::ir`]'s; here it is put on the
//! C5's `--cosim-tcp`: IO24's edges, which light the emitters, and IO23, the
//! receiver's output.
//!
//! esp-emu gives IO24 without the carrier that the C5's RMT puts on it: the pin
//! is high for a whole mark. The carrier is in the RMT's registers, so it is
//! read there as each frame starts, and put back.
//!
//! The speaker's amplifier and J3's 3.3 V are turned on by the C5 too, and it
//! has a line to wake the P4, so all three are watched here.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosim::{gpio_drive, pulse_drive, register, Claim, Client, Payload};
pub use kodedot_board::ir::{hears, Sent, Signal};
use kodedot_board::ir::{Front, PIN_RX, PIN_TX};
use serde_json::{json, Value};

use crate::registers::Chip;

/// The C5's IO that turns the speaker's amplifier on. Its pull-down keeps it
/// off until the C5's firmware raises it, as it starts.
const PIN_AMP: u8 = 4;
/// The C5's IO that turns J3's 3.3 V off (U18's EN). Its pull-up keeps them
/// on until the C5 drives it low, and esp-emu says high of a pin let go.
const PIN_HEADER: u8 = 5;
/// The C5's line to the P4, which wakes it (its GPIO 2).
const PIN_WAKE: u8 = 3;

/// How near and how far somebody with a remote can be, in metres, and where
/// they are unless told.
const METRES: std::ops::RangeInclusive<f64> = 0.05..=100.0;
const IN_FRONT_M: f64 = 1.0;

/// What a page or a test's step has somebody send: `{"nec": {"addr": 4, "cmd": 8}}`
/// or `{"signal": "raw 38000 9000 4500 ..."}`, and from how many `"metres"`.
pub fn asked(ir: &Value) -> Result<(Vec<Signal>, f64), String> {
    let metres = match &ir["metres"] {
        Value::Null => IN_FRONT_M,
        m => m.as_f64().filter(|m| METRES.contains(m)).ok_or("\"metres\" is a number from 0.05 to 100")?,
    };
    let signals = match (&ir["nec"], &ir["signal"]) {
        (Value::Null, Value::String(text)) => Signal::read(text)?,
        (nec @ Value::Object(_), Value::Null) => {
            let of = |k: &str| nec[k].as_u64().and_then(|v| u16::try_from(v).ok());
            match (of("addr"), of("cmd")) {
                (Some(addr), Some(cmd)) => vec![Signal::nec(addr, cmd)],
                _ => return Err("\"nec\" has an \"addr\" and a \"cmd\", 0 to 65535".into()),
            }
        }
        _ => return Err("it has a \"nec\" or a \"signal\"".into()),
    };
    Ok((signals, metres))
}

/// What the Kode Dot sent, for a page.
pub fn sent_json(sent: &Sent) -> Value {
    let nec = sent.nec().map(|(addr, cmd)| json!({"addr": addr, "cmd": cmd}));
    let symbols: Vec<_> = sent.symbols.iter().map(|s| [s.mark_us, s.space_us]).collect();
    json!({"nec": nec, "said": sent.said(), "carrier_hz": sent.carrier_hz, "symbols": symbols, "signal": sent.text()})
}

/// RMT_CH0CONF0 and RMT_CH0CARRIER_DUTY of the C5: kode_slave_c5 opens one
/// transmitter, which is channel 0.
const CARRIER: [u32; 2] = [0x6000_6010, 0x6000_6048];
/// RMT_CARRIER_EN_CH0, and the clock that the carrier is counted in.
const CARRIER_EN: u32 = 1 << 21;
const RMT_HZ: u32 = 80_000_000;

/// The carrier that those two say, in Hz: 0 for none.
fn carrier_hz([conf, duty]: [u32; 2]) -> u32 {
    let ticks = (duty >> 16) + (duty & 0xFFFF);
    if conf & CARRIER_EN == 0 || ticks == 0 {
        return 0;
    }
    (RMT_HZ + ticks / 2) / ticks
}

/// Whoever is told what the app sent.
pub type Sink = Arc<dyn Fn(Sent) + Send + Sync>;
/// The C5's lines, each time that one changes.
pub type LineSink = Box<dyn Fn(Line, bool) + Send>;

/// The C5's own lines on the board, which its infrared's connection hears too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// The speaker's amplifier.
    Amp,
    /// J3's 3.3 V.
    Header,
    /// To the P4, to wake it.
    Wake,
}

/// What is in front of the Kode Dot's infrared.
#[derive(Clone)]
pub struct Ir(Arc<Mutex<Front>>);

impl Ir {
    /// Connect to the C5's `--cosim-tcp` as its infrared front, and to its
    /// `--gdb` for its registers. What the app
    /// sends goes to `sink` from a thread of its own, and the C5's lines to `lines`.
    pub fn attach(cosim: &str, registers: SocketAddr, sink: Sink, lines: LineSink) -> io::Result<Ir> {
        let mut client = Client::connect(cosim, Duration::from_secs(10))?;
        client.send(&register(
            "kodedot-ir",
            &[Claim::Gpio {
                drive: 1 << PIN_RX,
                watch: 1 << PIN_AMP | 1 << PIN_HEADER | 1 << PIN_WAKE,
                edge: 1 << PIN_TX,
                pwm: 0,
            }],
        ))?;
        loop {
            match client.next_message()? {
                None => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the C5 left before answering")),
                Some(m) => {
                    if let Payload::Registered { accepted, chip, reason } = m.payload {
                        if !accepted {
                            return Err(io::Error::other(format!("the C5's esp-emu refused the infrared: {reason}")));
                        }
                        if chip != "esp32c5" {
                            return Err(io::Error::other(format!("the infrared is on an esp32c5, not {chip}")));
                        }
                        break;
                    }
                }
            }
        }
        client.send(&gpio_drive(0, PIN_RX, true))?;
        let front = Arc::new(Mutex::new(Front::default()));
        let ir = Ir(front.clone());
        let registers = Chip::connect(registers).ok();
        // Once a read fails they are left alone, and the connection kept: it is
        // what shuts everybody else out of them.
        let mut answers = true;
        std::thread::Builder::new().name("ir".into()).spawn(move || {
            while let Ok(Some(m)) = client.next_message() {
                let starts = |f: &Mutex<Front>| f.lock().unwrap_or_else(PoisonError::into_inner).starts(m.sim_time_ns);
                if matches!(m.payload, Payload::GpioEdges { pin: PIN_TX, .. }) && starts(&front) {
                    match registers.as_ref().filter(|_| answers).map(|r| r.read(CARRIER)) {
                        Some(Ok(said)) => {
                            front.lock().unwrap_or_else(PoisonError::into_inner).carrier(carrier_hz(said));
                        }
                        Some(Err(_)) => answers = false,
                        None => {}
                    }
                }
                match &m.payload {
                    Payload::Level { pin: PIN_AMP, level } => lines(Line::Amp, *level),
                    Payload::Level { pin: PIN_HEADER, level } => lines(Line::Header, *level),
                    Payload::Level { pin: PIN_WAKE, level } => lines(Line::Wake, *level),
                    Payload::ChipReset { .. } => {
                        lines(Line::Amp, false);
                        lines(Line::Header, true);
                        lines(Line::Wake, false);
                    }
                    _ => {}
                }
                let mut front = front.lock().unwrap_or_else(PoisonError::into_inner);
                let (sent, pulse) = match &m.payload {
                    Payload::GpioEdges { pin: PIN_TX, first_level, widths_ns } => {
                        (front.edges(m.sim_time_ns, *first_level, widths_ns), None)
                    }
                    Payload::Clock => {
                        let (sent, pulse) = front.clock(m.sim_time_ns);
                        (sent.into_iter().collect(), pulse)
                    }
                    Payload::ChipReset { .. } => {
                        *front = Front::default();
                        continue;
                    }
                    _ => continue,
                };
                drop(front);
                sent.into_iter().for_each(|s| sink(s));
                if let Some((at, first, widths)) = pulse {
                    if client.send(&pulse_drive(at, PIN_RX, first, &widths)).is_err() {
                        return;
                    }
                }
            }
        })?;
        Ok(ir)
    }

    /// Somebody so far in front of the Kode Dot sends these, now.
    pub fn play(&self, signals: Vec<Signal>, metres: f64) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).play(signals, metres);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_carrier_is_the_one_that_the_rmt_has() {
        assert_eq!(carrier_hz([0x0072_5050, 0x041c_041d]), 38_005);
        assert_eq!(carrier_hz([0x0072_5050, 0x03e8_03e8]), 40_000);
        assert_eq!(carrier_hz([0x0052_5050, 0x041c_041d]), 0, "off");
    }

    #[test]
    fn somebody_sends_a_key_or_any_signal_from_where_they_are() {
        let read = |v: Value| asked(&v);
        assert_eq!(read(json!({"nec": {"addr": 4, "cmd": 8}})), Ok((vec![Signal::nec(4, 8)], 1.0)));
        let sony = Signal { carrier_hz: 40_000, us: vec![2400, 600, 1200] };
        assert_eq!(read(json!({"signal": "raw 40000 2400 600 1200", "metres": 3})), Ok((vec![sony], 3.0)));
        for no in [
            json!({}),
            json!({"nec": {"addr": 70000, "cmd": 1}}),
            json!({"signal": "hello"}),
            json!({"signal": "500", "metres": 0}),
            json!({"nec": {"addr": 1, "cmd": 1}, "signal": "500"}),
        ] {
            assert!(read(no.clone()).is_err(), "{no}");
        }
    }
}
