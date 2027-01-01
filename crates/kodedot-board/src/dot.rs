//! The Kode Dot's board on esp-emu's co-simulation bus, whatever carries the
//! bus: a socket (kode-emu, `--cosim-tcp`) or a page's byte queues (the
//! WebAssembly build). One device that answers the board's I2C addresses,
//! drives the pins they drive on the P4 (the expander's INT, TOP, the NFC
//! reader's IRQ), is the NFC reader on its SPI and the 125 kHz front end, the
//! ES8311's audio side on the I2S data pads, the AMOLED on the MIPI-DSI link
//! and the computer on the USB-C port, so unchanged firmware finds the board
//! it was built for.
//!
//! [`Dot`] holds no socket and no thread: what it has for the emulator piles
//! up in [`Dot::take_sends`], and what someone outside sees or hears in
//! [`Dot::take_outs`]. Whoever carries the bus drains both after each call.

use std::collections::BTreeMap;

use cosim::{en_drive, gpio_drive, i2c_reply, i2s_in, pulse_drive, register, Claim, Message, Payload};
use kodedot_chips::{
    Battery, Board, Chip, Event, Motion, Move, Power, BTN_BOT, BTN_LEFT, PIN_BUTTON_TOP, PIN_IOEXP_INT,
};

use crate::audio::{Codec, Levels};
use crate::nfc::{self, Reading, St25r3916, Tag};
use crate::panel::{Panel, Shown};
use crate::rfid::{self, code::Said, Front, Rfid, T5577};
use crate::tof::{self, Vl53l1x};

/// The board's I2C pads (kbsp_pins.h).
pub const SDA: u8 = 4;
pub const SCL: u8 = 5;
/// The ST25R3916B's IRQ, driven by the reader's model.
pub const PIN_NFC_IRQ: u8 = 29;
/// From the C5, which raises it to wake the P4.
pub const PIN_C5_WAKE: u8 = 2;
/// To the C5's EN, active low.
pub const PIN_C5_RESET: u8 = 23;
/// The ES8311's I2S data pads (kbsp_pins.h), from the P4's end: DSDIN, the
/// one the P4 sends on, and ASDOUT, the one it reads.
pub const PIN_I2S_DOUT: u8 = 38;
pub const PIN_I2S_DIN: u8 = 33;
/// The reset of the screen's panel and of its touch, active low (kbsp_pins.h).
pub const PIN_SCREEN_RESET: u8 = 7;
/// The USB-C port's controller, as esp-emu numbers the P4's USB-OTG ports:
/// 0 high speed, 1 full speed. kode-sdk's TinyUSB runs on the full-speed one
/// (TINYUSB_PORT_FULL_SPEED_0).
pub const USB_PORT: u8 = 1;

/// Back and Left held this long pull the P4's EN low (U12), whatever it runs.
/// A codec set up a register at a time is taken as set after this long.
const CODEC_SETTLES_US: u64 = 20_000;
const RESTART_US: u64 = 1_000_000;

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
    /// The P4 holds the C5 in reset, and the C5 lets go of its pins; or no
    /// longer does, and it starts.
    C5Held(bool),
    /// The USB host's port: a UsbLink or a UsbResult.
    Usb(Payload),
    /// One of the pins the caller reads for its own parts (a LED's): its level.
    Pin { pin: u8, level: bool },
    /// …or the PWM on it; a period of 0, none.
    Pwm { pin: u8, at_ns: u64, period_ns: u64, high_ns: u64 },
    /// J3 has its 5 V, or no longer has them.
    FiveVolts(bool),
    /// The app wrote the NFC tag in front, by its place among them.
    NfcWritten { at: usize, tag: Tag },
    /// The phone in front has read the Dot as a tag.
    NfcRead(Reading),
    /// The app wrote the 125 kHz card in front.
    RfidWritten(Box<T5577>),
    /// The 125 kHz reader in front has read the Dot as a card.
    RfidRead(Said),
}

/// What is held to the NFC antenna.
#[derive(Clone, Debug, Default)]
pub enum Near {
    #[default]
    Nothing,
    Tags(Vec<Tag>),
    /// A phone, which reads whatever the Dot says it is.
    Phone,
    /// Another device of NFCIP-1's active mode, that says a text: it calls the
    /// Dot, at 106, 212 or 424 kbit/s (0, 1, 2), or waits for the Dot to.
    Peer {
        text: String,
        starts: bool,
        rate: u8,
    },
}

pub struct Dot {
    board: Board,
    now_ns: u64,
    codec: Codec,
    /// When the codec's serial port was last written to, until it is seen to.
    codec_set_us: Option<u64>,
    panel: Panel,
    rfid: Rfid,
    nfc: Nfc,
    /// The pins the caller's own parts read, as a mask.
    outs: u64,
    /// The pins the caller's own sensors put a voltage on ([`Dot::plug`]).
    analog: Vec<u8>,
    /// …and what each gives, in mV; with no 3.3 V on J3, none does.
    gives: BTreeMap<u8, u32>,
    header_supply: bool,
    /// The distance sensor on J3, by its SCL and SDA.
    tof: Option<((u8, u8), Vl53l1x)>,
    five_volts: bool,
    /// Since when Back and Left are held together, and whether they hold the
    /// P4 in reset by now.
    both: Option<u64>,
    en_low: bool,
    /// The P4 holds the C5 in reset.
    c5_held: bool,
    sends: Vec<Vec<u8>>,
    seen: Vec<Out>,
}

impl Dot {
    /// The board, with `outputs` the P4 pins whose levels and PWM the caller
    /// wants as [`Out::Pin`] and [`Out::Pwm`] (its own parts on J3).
    pub fn new(outputs: &[u8]) -> Dot {
        Dot {
            board: Board::new(),
            now_ns: 0,
            codec: Codec::new(),
            codec_set_us: None,
            panel: Panel::default(),
            rfid: Rfid::default(),
            nfc: Nfc::default(),
            outs: outputs.iter().fold(0, |m, p| m | (1u64 << p)),
            analog: vec![],
            gives: BTreeMap::new(),
            header_supply: true,
            tof: None,
            five_volts: true,
            both: None,
            en_low: false,
            c5_held: false,
            sends: vec![],
            seen: vec![],
        }
    }

    /// The caller's own sensors on J3, before it registers: the pins that get
    /// a voltage ([`Dot::set_analog`]), and a distance sensor's SCL and SDA.
    pub fn plug(&mut self, analog: &[u8], ranger: Option<(u8, u8)>) {
        self.analog = analog.to_vec();
        self.tof = ranger.map(|on| (on, Vl53l1x::default()));
    }

    /// What a sensor of [`Dot::plug`] gives, in mV.
    pub fn set_analog(&mut self, pin: u8, mv: u32) {
        self.gives.insert(pin, mv);
        if self.header_supply {
            self.sends.push(cosim::analog_drive(self.now_ns, pin, mv));
        }
    }

    /// 5 V come in by the magnetic connector, or no longer do.
    pub fn set_magnet(&mut self, on: bool) {
        self.board.set_magnet(on);
        self.flush();
    }

    /// J3's 3.3 V, which feed the sensors of [`Dot::plug`]: without them they
    /// give nothing, and with them again they start from the beginning.
    pub fn set_header_supply(&mut self, on: bool) {
        if std::mem::replace(&mut self.header_supply, on) == on {
            return;
        }
        for pin in &self.analog {
            // One that has seen nothing yet gives nothing when it is back either.
            let mv = if on { self.gives.get(pin).copied() } else { Some(0) };
            self.sends.extend(mv.map(|mv| cosim::analog_drive(self.now_ns, *pin, mv)));
        }
        if let Some((_, t)) = &mut self.tof {
            let sees = t.sees;
            *t = Vl53l1x::default();
            t.sees = sees;
        }
    }

    /// What the distance sensor has in front, in mm.
    pub fn set_range(&mut self, mm: Option<u16>) {
        if let Some((_, t)) = &mut self.tof {
            t.sees = mm;
        }
    }

    /// What the board claims when it registers.
    pub fn claims(&mut self) -> Vec<Claim> {
        let mut claims = vec![Claim::Gpio {
            // The NFC reader's MISO too: in its transparent mode it is what
            // the antenna hears, and MOSI, below, its field.
            drive: (1 << PIN_IOEXP_INT)
                | (1 << PIN_C5_WAKE)
                | (1 << PIN_BUTTON_TOP)
                | (1 << PIN_NFC_IRQ)
                | (1 << rfid::PIN_FIELD)
                | (1 << nfc::PIN_MISO),
            // The NFC reader's chip select: where each of its accesses begins and
            // ends; and the resets of the screen and of the C5.
            watch: (1 << nfc::PIN_CS) | (1 << PIN_SCREEN_RESET) | (1 << PIN_C5_RESET),
            // In runs, the 125 kHz front end's: its carrier, and what loads its
            // antenna when the Dot is a card.
            edge: (1 << rfid::PIN_CARRIER) | (1 << rfid::PIN_PULL) | (1 << nfc::PIN_MOSI),
            // Of a pin in `pwm` a level that is set is told too, and no edges of its
            // PWM: a motor's are 40 000 a second, braked as well.
            pwm: self.outs,
        }];
        // The NFC reader on its SPI, its chip select a GPIO the driver drives.
        claims.push(Claim::Spi { cs: nfc::PIN_CS, clk: nfc::PIN_CLK, mosi: nfc::PIN_MOSI, miso: nfc::PIN_MISO });
        // Its demodulated envelope, what a card in the field makes of it.
        claims.push(Claim::Analog { pin: rfid::PIN_ENVELOPE });
        claims.extend(self.board.addrs().into_iter().map(|addr| Claim::I2c { addr, scl: SCL, sda: SDA }));
        claims.extend(self.analog.iter().map(|pin| Claim::Analog { pin: *pin }));
        claims.extend(self.tof.iter().map(|((scl, sda), _)| Claim::I2c { addr: tof::ADDR, scl: *scl, sda: *sda }));
        claims.push(Claim::I2s { dout: Some(PIN_I2S_DOUT), din: Some(PIN_I2S_DIN) });
        claims.push(Claim::Dsi { vc: 0 });
        claims.push(Claim::En);
        // The computer on the Kode Dot's USB-C port: the P4's full-speed
        // USB-OTG, its port 1 (esp-emu's own host is off it).
        claims.push(Claim::UsbHost { port: USB_PORT });
        claims
    }

    /// Register as the board, and drive its pins at rest: what goes to the
    /// emulator first.
    pub fn start(&mut self, name: &str) {
        let claims = self.claims();
        self.sends.push(register(name, &claims));
        self.sends.push(gpio_drive(0, PIN_NFC_IRQ, false));
        self.sends.push(gpio_drive(0, PIN_C5_WAKE, false));
        self.sends.push(gpio_drive(0, PIN_BUTTON_TOP, true));
        self.sends.push(gpio_drive(0, rfid::PIN_FIELD, true));
        self.seen.push(Out::FiveVolts(self.five_volts));
        self.flush();
    }

    /// What the board has for the emulator, oldest first.
    pub fn take_sends(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sends)
    }

    /// What someone outside the board sees or hears, oldest first.
    pub fn take_outs(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.seen)
    }

    /// The emulated time, in ns since the chip's reset, as of the last
    /// message from the emulator.
    pub fn now_ns(&self) -> u64 {
        self.now_ns
    }

    /// What the chips raised: each pin they drive to the emulator, and every
    /// event outside.
    fn flush(&mut self) {
        for e in self.board.take_events() {
            match e {
                Event::Pin { pin, level } => self.sends.push(gpio_drive(self.now_ns, pin, level)),
                e => self.seen.push(Out::Chip(e)),
            }
        }
        self.panel.set_power(self.board.screen_power());
        self.seen.extend(self.panel.take_odd().into_iter().map(Out::Chip));
        self.seen.extend(self.panel.take_shown().into_iter().map(Out::Screen));
        if self.board.five_volts() != self.five_volts {
            self.five_volts = !self.five_volts;
            self.seen.push(Out::FiveVolts(self.five_volts));
        }
    }

    /// Whether the P4 can be handed what the panel answers to its reads.
    pub fn panel_answers(&mut self, yes: bool) {
        self.panel.answers = yes;
    }

    /// Four bytes of it.
    pub fn panel_word(&mut self, command: u8, first: bool) -> u32 {
        self.panel.read_word(command, first)
    }

    fn set_c5_held(&mut self, held: bool) {
        if std::mem::replace(&mut self.c5_held, held) != held {
            self.seen.push(Out::C5Held(held));
        }
    }

    fn set_screen_reset(&mut self, held: bool) {
        self.board.set_screen_reset(held);
        self.panel.set_reset(held, self.board.now_us());
    }

    /// One message from the emulator.
    pub fn handle(&mut self, m: Message) {
        let now = m.sim_time_ns;
        self.now_ns = now;
        self.board.set_now_us(now / 1000);
        self.panel.tick(self.board.now_us());
        if !self.en_low && self.both.is_some_and(|since| self.board.now_us() - since >= RESTART_US) {
            self.en_low = true;
            self.sends.push(en_drive(now, false));
        }
        let before = self.board.before_us() * 1000;
        self.nfc.advance(now, before);
        match m.payload {
            Payload::I2c(t) if t.addr == tof::ADDR && self.tof.is_some() => {
                let on = self.header_supply;
                let read = self
                    .tof
                    .as_mut()
                    .filter(|_| on)
                    .map(|(_, s)| s.i2c(before + now, &t.write, t.read_len, t.continues));
                self.sends.push(i2c_reply(t.id, read.as_deref()));
            }
            Payload::I2c(t) => {
                // The codec's clocks and its serial port.
                if t.addr == self.board.es8311.addr() && t.write.len() > 1 && t.write[0] <= 0x0A {
                    self.codec_set_us = Some(self.board.now_us());
                }
                let answer = self.i2c(t.addr, &t.write, t.read_len, t.continues);
                self.sends.push(i2c_reply(t.id, answer.as_deref()));
            }
            // The board did not reset, nor do its chips; the codec's
            // queues belong to the old timeline.
            // The panel did not reset either, unless its line went with the
            // P4's pins: it keeps its picture, and whether it is lit, as
            // kodeOS's restart relies on.
            Payload::ChipReset { pin_levels } => {
                self.codec.reset(&mut self.board.es8311, now);
                self.panel.link_reset();
                self.set_screen_reset(pin_levels >> PIN_SCREEN_RESET & 1 == 0);
                self.set_c5_held(pin_levels >> PIN_C5_RESET & 1 == 0);
                self.rfid.reset(now);
                self.seen.push(Out::Reset);
                // It lets go of its pads, and what is on them has nothing.
                for pin in (0..64).filter(|p| self.outs >> p & 1 != 0) {
                    self.seen.push(Out::Pwm { pin, at_ns: now, period_ns: 0, high_ns: 0 });
                    self.seen.push(Out::Pin { pin, level: false });
                }
            }
            Payload::Dsi(e) => self.panel.event(e, self.board.now_us()),
            Payload::Level { pin: PIN_SCREEN_RESET, level } => self.set_screen_reset(!level),
            Payload::Level { pin: PIN_C5_RESET, level } => self.set_c5_held(!level),
            p @ (Payload::UsbLink { .. } | Payload::UsbResult { .. }) => self.seen.push(Out::Usb(p)),
            Payload::Level { pin: nfc::PIN_CS, level } => {
                self.nfc.chip.select(!level);
                self.nfc.touched = true;
            }
            Payload::GpioEdges { pin: nfc::PIN_MOSI, first_level, widths_ns } => {
                self.nfc.mosi(now, first_level, &widths_ns);
            }
            Payload::Spi(r) => {
                let mut answer = self.nfc.chip.transfer(&r.tx);
                self.nfc.touched = true;
                if r.rx_len > 0 {
                    answer.resize(r.rx_len, 0);
                    self.sends.push(cosim::spi_reply(r.id, &answer));
                }
            }
            Payload::GpioEdges { pin: rfid::PIN_CARRIER, first_level, widths_ns } => {
                self.rfid.bridge(now, first_level, &widths_ns);
            }
            Payload::GpioEdges { pin: rfid::PIN_PULL, first_level, widths_ns } => {
                self.rfid.pull(now, first_level, &widths_ns);
            }
            Payload::Level { pin, level } if pin < 64 && self.outs & (1 << pin) != 0 => {
                self.seen.push(Out::Pin { pin, level });
            }
            Payload::GpioEdges { pin, first_level, widths_ns } if pin < 64 && self.outs & (1 << pin) != 0 => {
                self.seen.push(Out::Pin { pin, level: first_level ^ (widths_ns.len() % 2 != 0) });
            }
            Payload::PwmState { pin, period_ns, high_ns } if pin < 64 && self.outs & (1 << pin) != 0 => {
                self.seen.push(Out::Pwm { pin, at_ns: now, period_ns, high_ns });
            }
            Payload::I2sFormat(f) => {
                if let Some(rate) = self.codec.format(&mut self.board.es8311, f, now) {
                    self.seen.push(Out::MicRate(rate));
                }
            }
            Payload::I2sOut(pcm) => {
                if pcm.iter().any(|&b| b != 0) {
                    self.odd_sound(true);
                }
                for p in self.codec.played(&mut self.board.es8311, &pcm, now) {
                    self.seen.push(Out::Sound(p));
                }
            }
            _ => {}
        }
        self.flush();
        if self.codec_set_us.is_some_and(|at| self.board.now_us() > at + CODEC_SETTLES_US) {
            self.codec_set_us = None;
            self.codec.set_up();
        }
        self.codec.set_supply(self.board.sys_v());
        // Every message moves emulated time on: the receiver is kept fed,
        // and so is the 125 kHz envelope.
        if let Some(pcm) = self.codec.supply(&mut self.board.es8311, now) {
            self.sends.push(i2s_in(&pcm));
            self.odd_sound(false);
        }
        self.seen.extend(self.codec.take_looped().into_iter().map(Out::Sound));
        self.seen.extend(self.codec.levels(&self.board.es8311, now).map(Out::Levels));
        let envelope = self.rfid.tick(now);
        self.sends.extend(envelope);
        self.seen.extend(self.rfid.take_said().into_iter().map(Out::RfidRead));
        self.seen.extend(self.rfid.take_written().map(|c| Out::RfidWritten(Box::new(c))));
        self.nfc.tick(now, &mut self.sends, &mut self.seen);
    }

    /// Sound goes through the codec, out or in: what is odd in how it is set.
    fn odd_sound(&mut self, out: bool) {
        let es = &mut self.board.es8311;
        if let Some(what) = es.odd(self.now_ns / 1000, out).or_else(|| self.codec.odd(es)) {
            self.seen.push(Out::Chip(Event::Odd { chip: "ES8311", what }));
        }
    }

    /// Whether the P4's side of the codec's wires has to be read again, for
    /// [`Dot::set_wires`]: asked once each time.
    pub fn asks_wires(&mut self) -> bool {
        self.codec.asks()
    }

    /// The P4's side of the codec's wires, as its registers have it now.
    pub fn set_wires(&mut self, wires: Option<crate::wires::Wires>) {
        self.codec.wired(&mut self.board.es8311, wires);
    }

    /// The speaker's amplifier, which the C5 turns on and off.
    pub fn set_amp(&mut self, on: bool) {
        self.codec.set_amp(on, self.now_ns);
    }

    /// A transfer with one of the board's chips, by whoever has its bus: what
    /// was read, or None when nobody answers.
    pub fn i2c(&mut self, addr: u8, write: &[u8], read: usize, more: bool) -> Option<Vec<u8>> {
        self.board.i2c(addr, write, read, more)
    }

    /// The C5's line to wake the P4.
    pub fn set_c5_wake(&mut self, high: bool) {
        self.sends.push(gpio_drive(self.now_ns, PIN_C5_WAKE, high));
    }

    /// Back and Left hold the P4 without its EN: nothing of it is left.
    pub fn en_low(&self) -> bool {
        self.en_low
    }

    // ---- From outside the bus: the page's buttons, finger, battery, motion ----

    pub fn set_buttons(&mut self, mask: u8) {
        self.board.set_buttons(mask);
        if mask & BTN_BOT == 0 || mask & BTN_LEFT == 0 {
            self.both = None;
            if std::mem::take(&mut self.en_low) {
                self.sends.push(en_drive(self.now_ns, true));
            }
        } else if self.both.is_none() {
            self.both = Some(self.board.now_us());
        }
        self.flush();
    }

    pub fn set_fingers(&mut self, first: Option<(u16, u16)>, second: Option<(u16, u16)>) {
        self.board.set_fingers(first, second);
        self.flush();
    }

    pub fn set_battery(&mut self, battery: Battery) {
        self.board.set_battery(battery);
        self.flush();
    }

    /// What J3 takes from its 5 V, in mA.
    pub fn set_five_volts_ma(&mut self, ma: f64) {
        self.board.set_five_volts_ma(ma);
    }

    pub fn power(&self) -> Power {
        self.board.power()
    }

    /// What the motion sensors measure.
    pub fn set_motion(&mut self, motion: Motion) {
        self.board.set_motion(motion);
        self.flush();
    }

    /// Something done with the board, for the motion sensor.
    pub fn make(&mut self, m: Move) {
        self.board.make(m);
        self.flush();
    }

    /// What is held to the NFC antenna.
    pub fn set_nfc(&mut self, near: Near) {
        let phone = matches!(near, Near::Phone);
        let peer =
            if let Near::Peer { text, starts, rate } = &near { Some((text.clone(), *starts, *rate)) } else { None };
        let tags = if let Near::Tags(tags) = near { tags } else { vec![] };
        self.nfc.said = tags.iter().map(Tag::says).collect();
        self.nfc.chip.set_tags(tags);
        match peer {
            Some((text, starts, rate)) => self.nfc.chip.set_peer(&text, starts, rate),
            None => self.nfc.chip.set_phone(phone),
        }
        self.nfc.touched = true;
    }

    /// What is held to the 125 kHz antenna.
    pub fn set_rfid(&mut self, front: Front) {
        self.rfid.put(self.now_ns, front);
    }

    /// What the P4 plays by itself on the pin that loads that antenna.
    pub fn play_rfid(&mut self, played: Option<rfid::Played>) {
        self.rfid.play(self.now_ns, played);
    }

    /// Is a 125 kHz reader held to it?
    pub fn rfid_is_read(&self) -> bool {
        self.rfid.is_read()
    }

    /// What a microphone outside heard: mono i16 samples at the rate of
    /// [`Out::MicRate`].
    pub fn heard(&mut self, samples: &[i16]) {
        self.codec.heard(samples);
    }

    /// One of a page's inputs ([`crate::page::input_of`]).
    pub fn apply(&mut self, input: crate::page::Input) {
        use crate::page::Input;
        match input {
            Input::Buttons(m) => self.set_buttons(m),
            Input::Touch { pressed, x, y, second } => self.set_fingers(pressed.then_some((x, y)), second),
            Input::Battery(b) => self.set_battery(b),
            Input::Motion(m) => self.set_motion(m),
            Input::Move(m) => self.make(m),
            Input::Mic(pcm) => {
                let s: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                self.heard(&s);
            }
        }
    }

    /// A transfer for the USB host's port, started now.
    pub fn usb_transfer(&mut self, t: &cosim::UsbTransfer) {
        self.sends.push(cosim::usb_transfer(self.now_ns, t));
    }
}

/// The NFC reader against the emulator's clock: its interrupt rises when it
/// says, and not when the firmware next talks to it.
#[derive(Default)]
struct Nfc {
    chip: St25r3916,
    /// Its line as last driven.
    irq: bool,
    /// When the line was told to rise by itself.
    rises: Option<u64>,
    /// Rises told of that will not be: at each, the line is put right.
    wrong: Vec<u64>,
    /// Something was done to it since it was last asked what comes next.
    touched: bool,
    asked: u64,
    /// What each tag in front was last known to say, and said when last
    /// looked at.
    said: Vec<Option<String>>,
    seen: Vec<Option<String>>,
    looked: u64,
    /// What its time has over the emulated one ([`Board::before_us`]): the reader does not reset with the P4.
    before: u64,
}

impl Nfc {
    /// How far ahead the chip is asked for its next interrupt, and how soon
    /// before the end of that it is asked again.
    const AHEAD_NS: u64 = 20_000_000;
    const AGAIN_NS: u64 = 10_000_000;

    /// It is @now for the P4, which has reset since the last call if @before is another.
    fn advance(&mut self, now: u64, before: u64) {
        if before != self.before {
            self.before = before;
            // What the line was told is of the P4's time before: it is told anew.
            self.rises = None;
            self.wrong = vec![before + now];
            self.touched = true;
        }
        self.chip.advance(before + now);
    }

    /// MOSI in the transparent mode: from @now on, so long at each level.
    fn mosi(&mut self, now: u64, first: bool, widths_ns: &[u32]) {
        let (mut t, mut level) = (self.before + now, first);
        self.chip.mosi(t, level);
        for w in widths_ns {
            t += u64::from(*w);
            level = !level;
            self.chip.mosi(t, level);
        }
        self.touched = true;
    }

    /// What MISO does in the transparent mode, as waveforms: one that gets to
    /// the P4 late starts late, and its cycles keep their length.
    fn miso_plays(&mut self, sends: &mut Vec<Vec<u8>>) {
        let edges = self.chip.take_miso();
        for run in edges.chunks(400) {
            let (from, first) = run[0];
            let widths: Vec<u32> = run.windows(2).map(|w| (w[1].0 - w[0].0).try_into().unwrap_or(u32::MAX)).collect();
            sends.push(pulse_drive(from.saturating_sub(self.before), nfc::PIN_MISO, first, &widths));
        }
    }

    fn tick(&mut self, now: u64, sends: &mut Vec<Vec<u8>>, seen: &mut Vec<Out>) {
        let (before, now) = (self.before, self.before + now);
        self.miso_plays(sends);
        let mut put_right = false;
        self.wrong.retain(|t| {
            put_right |= *t <= now;
            *t > now
        });
        if self.rises.is_some_and(|t| t <= now) {
            (self.rises, self.irq, self.touched) = (None, true, true);
        }
        let line = self.chip.irq_line();
        if line != self.irq || put_right {
            self.irq = line;
            sends.push(gpio_drive(now - before, PIN_NFC_IRQ, line));
        }
        if self.touched || (self.rises.is_none() && now >= self.asked + Self::AGAIN_NS) {
            (self.touched, self.asked) = (false, now);
            let next = if line { None } else { self.chip.next_irq(Self::AHEAD_NS) };
            if next != self.rises {
                self.wrong.extend(self.rises.take());
                self.rises = next;
                sends.extend(next.map(|t| gpio_drive(t.saturating_sub(before), PIN_NFC_IRQ, true)));
            }
        }
        for what in self.chip.take_odd() {
            seen.push(Out::Chip(Event::Odd { chip: "ST25R3916B", what }));
        }
        seen.extend(self.chip.take_readings().into_iter().map(Out::NfcRead));
        // What an app wrote, once it has been still for a moment.
        const LOOKS_NS: u64 = 50_000_000;
        if !self.said.is_empty() && now >= self.looked + LOOKS_NS {
            self.looked = now;
            let says: Vec<_> = self.chip.tags().iter().map(Tag::says).collect();
            for (at, now_says) in says.iter().enumerate() {
                if self.seen.get(at) == Some(now_says) && self.said[at] != *now_says {
                    self.said[at].clone_from(now_says);
                    seen.push(Out::NfcWritten { at, tag: self.chip.tags()[at].clone() });
                }
            }
            self.seen = says;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(t: u64, payload: Payload) -> Message {
        Message { sim_time_ns: t, payload }
    }

    #[test]
    fn it_registers_as_the_whole_board_and_drives_its_pins_at_rest() {
        let mut d = Dot::new(&[]);
        d.start("kodedot");
        let sends = d.take_sends();
        assert_eq!(sends[0], register("kodedot", &Dot::new(&[]).claims()));
        assert!(sends.contains(&gpio_drive(0, PIN_NFC_IRQ, false)));
        assert!(sends.contains(&gpio_drive(0, PIN_BUTTON_TOP, true)));
    }

    #[test]
    fn it_keeps_the_emulated_time_its_messages_carry() {
        let mut d = Dot::new(&[]);
        d.handle(msg(1_000_000_000, Payload::Level { pin: 35, level: true }));
        assert_eq!(d.now_ns(), 1_000_000_000);
    }

    #[test]
    fn the_c5_held_in_reset_is_told_and_so_is_its_start() {
        let mut d = Dot::new(&[]);
        let mut told = |p| {
            d.handle(msg(1, p));
            d.take_outs().into_iter().find_map(|o| if let Out::C5Held(held) = o { Some(held) } else { None })
        };
        let reset = |level| Payload::Level { pin: PIN_C5_RESET, level };
        assert_eq!(told(reset(true)), None, "it was going");
        assert_eq!(told(reset(false)), Some(true));
        assert_eq!(told(reset(true)), Some(false));
        assert_eq!(told(Payload::ChipReset { pin_levels: u64::MAX }), None, "the C5 goes on");
        assert_eq!(told(reset(false)), Some(true));
        assert_eq!(told(Payload::ChipReset { pin_levels: u64::MAX }), Some(false), "the P4 lets go of its pin");
    }

    #[test]
    fn a_bus_transaction_is_answered_and_a_reset_is_told() {
        let mut d = Dot::new(&[]);
        let addr = Dot::new(&[]).board.addrs()[0];
        d.handle(msg(
            5,
            Payload::I2c(cosim::I2cRequest { id: 7, bus: 0, addr, write: vec![0], read_len: 1, continues: false }),
        ));
        let expected = Board::new().i2c(addr, &[0], 1, false);
        assert!(d.take_sends().contains(&i2c_reply(7, expected.as_deref())));
        d.handle(msg(6, Payload::ChipReset { pin_levels: 0 }));
        assert!(d.take_outs().contains(&Out::Reset));
    }

    #[test]
    fn j3_s_sensors_go_with_its_3_3_v() {
        let mut d = Dot::new(&[]);
        d.plug(&[16], Some((8, 9)));
        d.set_analog(16, 1200);
        let id = |d: &mut Dot| {
            let ask = cosim::I2cRequest {
                id: 7,
                bus: 0,
                addr: tof::ADDR,
                write: vec![1, 0x0F],
                read_len: 2,
                continues: false,
            };
            d.handle(msg(5, Payload::I2c(ask)));
            d.take_sends()
        };
        let there = id(&mut d);
        d.set_header_supply(false);
        d.set_analog(16, 900);
        assert_eq!(d.take_sends(), [cosim::analog_drive(5, 16, 0)]);
        assert_eq!(id(&mut d), [i2c_reply(7, None)]);
        d.set_header_supply(true);
        assert_eq!(d.take_sends(), [cosim::analog_drive(5, 16, 900)], "what it sees now");
        assert!(there.contains(&id(&mut d)[0]), "and the laser answers as at first");
    }

    #[test]
    fn the_nfc_reader_goes_on_when_the_p4_restarts() {
        // Its oscillator is turned on, and the line rises when it is steady.
        let starts = |d: &mut Dot, ms: u64| {
            let at = ms * 1_000_000;
            // As it is when new, off, its interrupts read, and on.
            for tx in [&[0xC1][..], &[0x02, 0], &[0x40 | 0x1A, 0, 0, 0, 0], &[0x02, 0x80]] {
                let spi = cosim::SpiRequest { id: 1, bus: 2, cs_slot: 0, tx: tx.to_vec(), rx_len: 0, pin_levels: 0 };
                d.handle(msg(at, Payload::Level { pin: nfc::PIN_CS, level: false }));
                d.handle(msg(at, Payload::Spi(spi)));
                d.handle(msg(at, Payload::Level { pin: nfc::PIN_CS, level: true }));
            }
            d.take_sends();
            d.nfc.rises
        };
        let mut d = Dot::new(&[]);
        let first = starts(&mut d, 5_000).expect("it rises by itself") - 5_000_000_000;
        d.handle(msg(6_000_000_000, Payload::Clock));
        d.handle(msg(0, Payload::ChipReset { pin_levels: !0 }));
        let again = starts(&mut d, 100).expect("it does after a restart, too") - d.nfc.before - 100_000_000;
        assert!((1..20_000_000).contains(&first) && first.abs_diff(again) < 1_000, "{first} {again}");
    }

    #[test]
    fn a_pin_of_the_caller_s_parts_is_handed_out_and_others_are_not() {
        let mut d = Dot::new(&[11]);
        d.handle(msg(1, Payload::Level { pin: 11, level: true }));
        d.handle(msg(2, Payload::Level { pin: 12, level: true }));
        assert_eq!(d.take_outs(), vec![Out::Pin { pin: 11, level: true }]);
    }

    #[test]
    fn back_and_left_held_for_a_second_restart_the_p4() {
        let mut d = Dot::new(&[]);
        let mut at = |ms: u64, mask: Option<u8>| {
            d.handle(msg(ms * 1_000_000, Payload::Clock));
            if let Some(m) = mask {
                d.set_buttons(m);
            }
            let sends = d.take_sends();
            let ns = ms * 1_000_000;
            [sends.contains(&en_drive(ns, false)), sends.contains(&en_drive(ns, true))]
        };
        assert_eq!(at(1, Some(BTN_BOT | BTN_LEFT)), [false, false]);
        assert_eq!(at(900, Some(BTN_LEFT)), [false, false]);
        assert_eq!(at(1100, Some(BTN_BOT | BTN_LEFT)), [false, false]);
        assert_eq!(at(2099, None), [false, false]);
        assert_eq!(at(2100, None), [true, false]);
        assert_eq!(at(2101, Some(BTN_BOT)), [false, true]);
    }

    #[test]
    fn the_screen_has_its_supply_from_the_expander_and_its_reset_from_gpio7() {
        let mut d = Dot::new(&[]);
        let write = |d: &mut Dot, t: u64, addr: u8, write: Vec<u8>| {
            d.handle(msg(
                t,
                Payload::I2c(cosim::I2cRequest { id: t, bus: 0, addr, write, read_len: 0, continues: false }),
            ))
        };
        let dcs = |d: &mut Dot, ms: u64, data: &[u8]| {
            let dt = if data.len() > 1 { 0x15 } else { 0x05 };
            d.handle(msg(ms * 1_000_000, Payload::Dsi(cosim::Dsi::Command { dt, data: data.to_vec() })));
        };
        let lit = |d: &mut Dot| {
            d.take_outs().into_iter().rev().find_map(|o| match o {
                Out::Screen(Shown::Panel(p)) => Some(p),
                _ => None,
            })
        };
        write(&mut d, 1, 0x20, vec![0x03, 0x7F]); // P7 an output, high
        dcs(&mut d, 150, &[0x11]);
        dcs(&mut d, 210, &[0x51, 0xFF]);
        dcs(&mut d, 211, &[0x29]);
        assert_eq!(lit(&mut d), Some([1, 100]));
        // The P4 restarts: the panel stays as it was.
        d.handle(msg(0, Payload::ChipReset { pin_levels: !0 }));
        d.handle(msg(1_000_000, Payload::Clock));
        assert_eq!(lit(&mut d), None);
        d.handle(msg(2_000_000, Payload::Level { pin: PIN_SCREEN_RESET, level: false }));
        d.handle(msg(3_000_000, Payload::Clock));
        assert_eq!(lit(&mut d), Some([0, 0]));
        assert_eq!(d.board.i2c(0x15, &[], 0, false), None, "the touch is in reset too");
    }
}
