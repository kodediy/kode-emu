//! The Kode Dot's chips beside an esp-emu, over `--cosim-tcp`. The board
//! itself, what it claims and how it answers, is kodedot-board's
//! [`Dot`](kodedot_board::Dot), the same one a browser tab runs; this module
//! carries it over the socket: a thread answering the bus, and [`Handle`]s
//! changing it from outside.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use cosim::{Client, Message, Payload};
use kodedot_board::audio::Levels;
use kodedot_board::wires::Wires;
use kodedot_board::Dot;
use kodedot_chips::{Battery, Event, Motion, Move, Power};

use crate::pads::Between;
use crate::parts::Sensed;

use crate::p4::P4;
use crate::panel::Shown;
use crate::reads::Link;

/// What the board does that someone outside it sees or hears.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// A chip's doing: the LED, a buzz, the board off.
    Chip(Event),
    /// The speaker: a PCM_OUT payload (rate u32, one channel, i16 samples).
    Sound(Vec<u8>),
    /// How loud the speaker and the microphone are, each time it changes.
    Levels(Levels),
    /// The microphone's rate, once the firmware started the receiver at it.
    MicRate(u32),
    /// What the panel shows: a band of the picture, or its state.
    Screen(Shown),
    /// The chip reset: the firmware boots again.
    Reset,
    /// The P4 holds the C5 in reset, if there is one, or lets it start.
    C5Held(bool),
    /// The USB host's port: a UsbLink or a UsbResult, for [`crate::usblink`].
    Usb(cosim::Payload),
    /// What the app sent through the infrared (the C5's, [`crate::ir`]).
    Ir(crate::ir::Sent),
    /// Something the Bluetooth phone did or heard ([`crate::ble`]).
    Ble(serde_json::Value),
    /// One of the pins kode-emu reads for its own parts (a LED's): its level.
    Pin { pin: u8, level: bool },
    /// …or the PWM on it; a period of 0, none.
    /// `at_ns` is the emulated time it changed at.
    Pwm { pin: u8, at_ns: u64, period_ns: u64, high_ns: u64 },
    /// J3 has its 5 V, or no longer has them.
    FiveVolts(bool),
    /// …and its 3.3 V, which the C5 turns off.
    HeaderSupply(bool),
    /// The app read or wrote with one of the antennas: for [`kodedot_board::near::Held::heard`].
    Near(kodedot_board::Out),
    /// The emulated time went on to this many ns, said every [`CLOCK_NS`]
    /// after everything that happened before it: what a physics engine
    /// outside may run up to.
    Clock(u64),
    /// The screen's video starts, over a link that goes like this.
    Link(Link),
}

impl From<kodedot_board::Out> for Out {
    fn from(o: kodedot_board::Out) -> Out {
        use kodedot_board::Out as B;
        match o {
            B::Chip(e) => Out::Chip(e),
            B::Sound(p) => Out::Sound(p),
            B::Levels(l) => Out::Levels(l),
            B::MicRate(r) => Out::MicRate(r),
            B::Screen(s) => Out::Screen(s),
            B::Reset => Out::Reset,
            B::C5Held(held) => Out::C5Held(held),
            B::Usb(p) => Out::Usb(p),
            B::Pin { pin, level } => Out::Pin { pin, level },
            B::FiveVolts(on) => Out::FiveVolts(on),
            B::Pwm { pin, at_ns, period_ns, high_ns } => Out::Pwm { pin, at_ns, period_ns, high_ns },
            o @ (B::NfcWritten { .. } | B::NfcRead(_) | B::RfidWritten(_) | B::RfidRead(_)) => Out::Near(o),
        }
    }
}

/// How often, in emulated time, [`Out::Clock`] is said.
const CLOCK_NS: u64 = 5_000_000;

/// What happens outside the bus, for whoever shows it (a page, a log).
pub type Sink = Box<dyn FnMut(Out) + Send>;

/// The board and the ends of its socket, shared by the thread answering
/// the bus and the [`Handle`]s changing it from outside.
struct Shared {
    dot: Mutex<Dot>,
    /// Between the P4's pads and it.
    between: Mutex<Between>,
    sender: cosim::client::Sender,
    /// The emulated time of the last message, readable without the board's lock.
    now_ns: AtomicU64,
    sink: Mutex<Sink>,
    /// Who does what the board needs of the P4.
    p4: OnceLock<P4>,
}

impl Shared {
    fn dot(&self) -> MutexGuard<'_, Dot> {
        self.dot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn between(&self) -> MutexGuard<'_, Between> {
        self.between.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the board has for the emulator, sent; what it did, to the sink.
    fn flush(&self, dot: &mut Dot) -> io::Result<()> {
        for msg in dot.take_sends() {
            self.sender.send(&msg)?;
        }
        let outs = dot.take_outs();
        if !outs.is_empty() {
            let mut sink = self.sink.lock().unwrap_or_else(PoisonError::into_inner);
            for o in outs {
                sink(o.into());
            }
        }
        Ok(())
    }

    /// Change the board from outside the bus, and send what that made it do.
    fn with(&self, f: impl FnOnce(&mut Dot)) -> io::Result<()> {
        let mut dot = self.dot();
        f(&mut dot);
        self.flush(&mut dot)
    }
}

pub struct Chips {
    shared: Arc<Shared>,
    client: Client,
}

impl Chips {
    /// Connect to the emulator's `--cosim-tcp` and register as the board.
    /// esp-emu does not wait for its devices: whoever attaches them resets
    /// the chip once this returns, so the firmware finds them from its
    /// first instruction.
    pub fn attach(cosim: &str, sink: Sink, outputs: &[u8], sensed: &Sensed) -> io::Result<Chips> {
        let mut client = Client::connect(cosim, Duration::from_secs(10))?;
        let mut dot = Dot::new(outputs);
        dot.plug(&sensed.analog, sensed.ranger);
        dot.start("kodedot");
        // The registration, then the pins at rest, as a board's own come up.
        for msg in dot.take_sends() {
            client.send(&msg)?;
        }
        loop {
            match client.next_message()? {
                None => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the emulator left before answering")),
                Some(m) => {
                    if let Payload::Registered { accepted, chip, reason } = m.payload {
                        if !accepted {
                            return Err(io::Error::other(format!("esp-emu refused the board: {reason}")));
                        }
                        if chip != "esp32p4" {
                            return Err(io::Error::other(format!("the Kode Dot is an esp32p4, not {chip}")));
                        }
                        break;
                    }
                }
            }
        }
        let shared = Arc::new(Shared {
            dot: Mutex::new(dot),
            between: Mutex::default(),
            sender: client.sender(),
            now_ns: AtomicU64::new(0),
            sink: Mutex::new(sink),
            p4: OnceLock::new(),
        });
        shared.flush(&mut shared.dot())?;
        Ok(Chips { shared, client })
    }

    /// The board, to press buttons and set the battery from elsewhere.
    pub fn board(&self) -> Handle {
        Handle { shared: self.shared.clone() }
    }

    /// Answer the bus until the emulator goes.
    pub fn run(mut self) -> io::Result<()> {
        let mut said = 0;
        // The first word on the board's bus since the P4 restarted is an app's.
        let mut started = false;
        while let Some(m) = self.client.next_message()? {
            let now = m.sim_time_ns;
            self.shared.now_ns.store(now, Ordering::SeqCst);
            if let Some(p4) = self.shared.p4.get() {
                match &m.payload {
                    Payload::ChipReset { .. } => {
                        started = false;
                        p4.restarts();
                    }
                    Payload::I2c(_) if !started => {
                        started = true;
                        p4.starts();
                    }
                    Payload::Dsi(cosim::Dsi::Format { streaming: true, .. }) => p4.streams(),
                    _ => {}
                }
            }
            let mut dot = self.shared.dot();
            let mut between = self.shared.between();
            for payload in between.passes(m.payload) {
                dot.handle(Message { sim_time_ns: now, payload });
            }
            if dot.en_low() {
                let _ = between.powered();
            }
            drop(between);
            self.shared.flush(&mut dot)?;
            if let Some(p4) = self.shared.p4.get().filter(|_| dot.asks_wires()) {
                p4.sounds();
            }
            // Going back is a reset: the time counts from 0 again.
            if now < said || now - said >= CLOCK_NS {
                said = now;
                (self.shared.sink.lock().unwrap_or_else(PoisonError::into_inner))(Out::Clock(now));
            }
        }
        Ok(())
    }
}

/// Changes from outside the bus: the page's buttons, finger, battery and motion.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
}

impl Handle {
    /// A transfer for the USB host's port, started now.
    pub fn usb_transfer(&self, t: &cosim::UsbTransfer) -> io::Result<()> {
        self.shared.with(|d| d.usb_transfer(t))
    }

    pub fn set_buttons(&self, mask: u8) -> io::Result<()> {
        self.shared.with(|d| d.set_buttons(mask))
    }

    pub fn set_fingers(&self, first: Option<(u16, u16)>, second: Option<(u16, u16)>) -> io::Result<()> {
        self.shared.with(|d| d.set_fingers(first, second))
    }

    pub fn set_battery(&self, battery: Battery) -> io::Result<()> {
        self.shared.with(|d| d.set_battery(battery))
    }

    /// What kode-emu's own sensors on J3 see now.
    pub fn set_senses(&self, s: &kode_physics::Senses) -> io::Result<()> {
        self.shared.with(|d| {
            s.eyes.iter().for_each(|(pin, mv)| d.set_analog(*pin, *mv));
            d.set_range(s.ranges.first().copied().flatten());
            d.set_five_volts_ma(s.five_volts_ma as f64);
        })
    }

    /// How the power goes, now.
    pub fn power(&self) -> Power {
        self.shared.dot().power()
    }

    /// What is held to the NFC antenna.
    pub fn set_nfc(&self, near: kodedot_board::Near) {
        self.shared.dot().set_nfc(near);
    }

    /// What is held to the 125 kHz antenna.
    pub fn set_rfid(&self, front: kodedot_board::rfid::Front) {
        self.shared.dot().set_rfid(front);
    }

    /// From now on @p4 does what the board needs of the P4.
    pub fn set_p4(&self, p4: P4) {
        let _ = self.shared.p4.set(p4);
    }

    /// Its esp-emu has gone: nothing more is done of the P4.
    pub fn over(&self) {
        if let Some(p4) = self.shared.p4.get() {
            p4.over();
        }
    }

    /// Whether the app that runs can be given them.
    pub fn panel_answers(&self, yes: bool) {
        self.shared.dot().panel_answers(yes);
    }

    /// Four bytes of what the panel answers to a read.
    pub fn panel_word(&self, command: u8, first: bool) -> u32 {
        self.shared.dot().panel_word(command, first)
    }

    /// How the P4 has the codec's wires, now.
    pub fn set_wires(&self, wires: Option<Wires>) {
        self.shared.dot().set_wires(wires);
    }

    /// What the P4 plays by itself on the pin that loads that antenna.
    pub fn play_rfid(&self, played: Option<kodedot_board::rfid::Played>) -> io::Result<()> {
        self.shared.with(|d| d.play_rfid(played))
    }

    /// Is a 125 kHz reader held to it?
    pub fn rfid_is_read(&self) -> bool {
        self.shared.dot().rfid_is_read()
    }

    /// The P4 does something to its pads that esp-emu does not: @what of it the
    /// board sees.
    pub fn between(&self, what: impl FnOnce(&mut Between) -> Vec<Payload>) {
        let _ = self.shared.with(|d| {
            for payload in what(&mut self.shared.between()) {
                d.handle(Message { sim_time_ns: d.now_ns(), payload });
            }
        });
    }

    /// The speaker's amplifier, which the C5 turns on and off.
    pub fn set_amp(&self, on: bool) {
        self.shared.dot().set_amp(on);
    }

    /// 5 V come in by the magnetic connector, or no longer do.
    pub fn set_magnet(&self, on: bool) -> io::Result<()> {
        self.shared.with(|d| d.set_magnet(on))
    }

    /// J3's 3.3 V, for kode-emu's own sensors on it.
    pub fn set_header_supply(&self, on: bool) -> io::Result<()> {
        self.shared.with(|d| d.set_header_supply(on))
    }

    /// The line that the C5 raises to wake the P4.
    pub fn set_c5_wake(&self, high: bool) -> io::Result<()> {
        self.shared.with(|d| d.set_c5_wake(high))
    }

    /// A transfer on the board's bus by the P4's LP I2C: what was read, or None
    /// when nobody answers.
    pub fn i2c(&self, addr: u8, write: &[u8], read: usize, more: bool) -> Option<Vec<u8>> {
        let mut answer = None;
        let _ = self.shared.with(|d| answer = d.i2c(addr, write, read, more));
        answer
    }

    /// What the motion sensors measure.
    pub fn set_motion(&self, motion: Motion) -> io::Result<()> {
        self.shared.with(|d| d.set_motion(motion))
    }

    /// Something done with the board.
    pub fn make(&self, m: Move) -> io::Result<()> {
        self.shared.with(|d| d.make(m))
    }

    /// What the Mac's microphone heard: mono i16 samples, little-endian, at
    /// the rate of [`Out::MicRate`].
    pub fn heard(&self, pcm: &[u8]) {
        let s: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        self.shared.dot().heard(&s);
    }

    /// The emulated time, in ns since the chip's reset, as of the last
    /// message from the emulator: what a review's holds and waits count in.
    pub fn now_ns(&self) -> u64 {
        self.shared.now_ns.load(Ordering::SeqCst)
    }

    /// The scene goes on to the emulated time @ns, for who cannot wait for the next [`Out::Clock`].
    pub fn clock(&self, ns: u64) {
        (self.shared.sink.lock().unwrap_or_else(PoisonError::into_inner))(Out::Clock(ns));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// An emulator's frame: length, topic, message.
    fn from_emulator(msg: &[u8]) -> Vec<u8> {
        let topic = b"@tcp:1";
        let mut f = ((2 + topic.len() + msg.len()) as u32).to_le_bytes().to_vec();
        f.extend_from_slice(&(topic.len() as u16).to_le_bytes());
        f.extend_from_slice(topic);
        f.extend_from_slice(msg);
        f
    }

    #[test]
    fn the_board_keeps_the_emulated_time_its_messages_carry() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let emulator = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // register_ack{proto 1, chip "esp32p4", accepted}
            s.write_all(&from_emulator(&[
                0x2a, 0x0d, 0x08, 0x01, 0x12, 0x07, b'e', b's', b'p', b'3', b'2', b'p', b'4', 0x28, 0x01,
            ]))
            .unwrap();
            // sim_time 1_000_000_000 (varint), gpio_level{pin 35, level 1}
            s.write_all(&from_emulator(&[0x08, 0x80, 0x94, 0xeb, 0xdc, 0x03, 0x1a, 0x04, 0x08, 0x23, 0x10, 0x01]))
                .unwrap();
            // What the board sent (its claims, its pins), read before it
            // goes: a socket closed on unread bytes is reset, not ended.
            s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
            let mut sent = [0u8; 4096];
            while matches!(std::io::Read::read(&mut s, &mut sent), Ok(n) if n > 0) {}
        });
        let chips = Chips::attach(&addr, Box::new(|_| {}), &[], &Sensed::default()).unwrap();
        let clock = chips.board();
        assert_eq!(clock.now_ns(), 0);
        chips.run().unwrap();
        assert_eq!(clock.now_ns(), 1_000_000_000);
        emulator.join().unwrap();
    }
}
