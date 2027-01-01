//! The Kode Dot's board inside a browser tab: kodedot-board's [`Dot`], the
//! one kode-emu runs over its socket, answering esp-emu's WebAssembly build
//! at once through a page's byte queues. Plain `extern "C"` calls, no
//! bindings generator: the page reads and writes this module's memory.
//!
//! Two sides, each a byte queue:
//! - the emulator's: co-simulation frames in ([`kd_frame`]), its messages out
//!   ([`kd_out_ptr`], `[len u32][message]...`);
//! - the page's: kode-emu's page frames in ([`kd_page_in`]) and out
//!   ([`kd_page_ptr`], whole frames back to back), the same frames kode-emu's
//!   bridge sends its page, made by the same [`kodedot_board::page`].
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosim::{decode, Payload};
use kodedot_board::near::Held;
use kodedot_board::page;
use kodedot_board::panel::{H, W};
use kodedot_board::{proto, Dot, Out};
use kodedot_chips::Event;
use kodedot_usb::usbhost::{self, Cmd as UsbCmd, Machine, UsbHost};
use kodedot_usb::usblink::{Do, Link};

/// The page's clock, in microseconds, as [`kd_tick`] last gave it: the USB
/// host's time (std's clocks do not run in a tab).
static NOW_US: AtomicU64 = AtomicU64::new(0);

/// The frames for the page, each its type and payload, as the USB host leaves them.
type Frames = Arc<Mutex<Vec<(u8, Vec<u8>)>>>;

/// The computer on the USB cable ([`kodedot_usb`]), the one kode-emu runs on
/// a thread, stepped here: its frames and snapshots wait in queues its
/// closures fill, for [`State::drain`] to carry.
struct Usb {
    host: UsbHost,
    machine: Machine,
    link: Link,
    frames: Frames,
    snapshots: Arc<Mutex<Vec<String>>>,
}

impl Usb {
    fn new() -> Usb {
        let frames: Frames = Arc::default();
        let snapshots: Arc<Mutex<Vec<String>>> = Arc::default();
        let (f, j) = (frames.clone(), snapshots.clone());
        let wire: usbhost::Wire =
            Arc::new(move |t, p| f.lock().unwrap_or_else(PoisonError::into_inner).push((t, p.to_vec())));
        let emit: usbhost::Emit =
            Arc::new(move |v| j.lock().unwrap_or_else(PoisonError::into_inner).push(v.to_string()));
        let clock: usbhost::Clock = Arc::new(|| Duration::from_micros(NOW_US.load(Ordering::Relaxed)));
        let (host, machine) = UsbHost::machine(wire, emit, clock);
        Usb { host, machine, link: Link::new(), frames, snapshots }
    }
}

struct State {
    dot: Dot,
    /// What is at the antennas.
    held: Held,
    usb: Usb,
    /// The page's JSON messages, each a line: the USB host's snapshots.
    json: Vec<u8>,
    input: Vec<u8>,
    out: Vec<u8>,
    page: Vec<u8>,
    /// Pins the page's own parts read (a LED's): `[pin u8][level u8][period u64][high u64]` each.
    pins: Vec<u8>,
    registered: u8,
    mic_on: bool,
    mic_rate: u32,
    resets: u32,
    power_off: bool,
    power_cycle: bool,
}

thread_local! {
    static ST: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(s.borrow_mut().as_mut().expect("kd_new first")))
}

impl State {
    fn send_page(&mut self, t: u8, p: &[u8]) {
        self.page.extend_from_slice(&proto::encode(t, p));
    }

    /// The computer's microphone on, at the receiver's rate, or off, as
    /// kode-emu's bridge tells its pages.
    fn set_mic(&mut self, on: bool) {
        self.mic_on = on;
        if on {
            let p = page::mic_start(self.mic_rate);
            self.send_page(proto::MIC_START, &p);
        } else {
            self.send_page(proto::MIC_STOP, &[]);
        }
    }

    /// What the link says to do: transfers for the emulator, frames for the host.
    fn usb_do(&mut self, todo: Vec<Do>) {
        for d in todo {
            match d {
                Do::Transfer(t) => self.dot.usb_transfer(&t),
                Do::Host(t, p) => self.usb.host.firmware_said(t, &p),
            }
        }
    }

    /// Step the USB host until it waits on something that is not here yet.
    fn step_usb(&mut self) {
        for _ in 0..64 {
            let _ = self.usb.machine.poll();
            let frames = std::mem::take(&mut *self.usb.frames.lock().unwrap_or_else(PoisonError::into_inner));
            for j in std::mem::take(&mut *self.usb.snapshots.lock().unwrap_or_else(PoisonError::into_inner)) {
                self.json.extend_from_slice(j.as_bytes());
                self.json.push(b'\n');
            }
            if frames.is_empty() {
                break;
            }
            for (t, p) in frames {
                let todo = self.usb.link.host_said(t, &p);
                self.usb_do(todo);
            }
        }
    }

    /// What the board has for the emulator, framed for it; what it did, for
    /// the page.
    fn drain(&mut self) {
        self.drain_board();
        self.step_usb();
        self.drain_board();
    }

    fn drain_board(&mut self) {
        for msg in self.dot.take_sends() {
            self.out.extend_from_slice(&(msg.len() as u32).to_le_bytes());
            self.out.extend_from_slice(&msg);
        }
        for o in self.dot.take_outs() {
            if let Some((t, p)) = page::to_page(&o) {
                if t == proto::POWER_OFF {
                    self.power_off = true;
                }
                self.send_page(t, &p);
                continue;
            }
            match o {
                Out::MicRate(rate) => {
                    let changed = self.mic_rate != rate;
                    self.mic_rate = rate;
                    if changed && self.mic_on {
                        self.set_mic(true);
                    }
                }
                // There is none in the web tab.
                Out::C5Held(_) => {}
                // As kode-emu's bridge: the glass dark until the firmware
                // draws again. The LED's driver does not hear of it.
                Out::Reset => {
                    self.resets += 1;
                    self.usb.host.rebooted();
                    let mut p = Vec::with_capacity(8 + W * H * 3);
                    for v in [0u16, 0, W as u16, H as u16] {
                        p.extend_from_slice(&v.to_le_bytes());
                    }
                    p.resize(8 + W * H * 3, 0);
                    self.send_page(proto::FB_RECT, &p);
                    self.send_page(proto::PANEL, &[0, 0]);
                }
                Out::Usb(p) => {
                    let todo = self.usb.link.emu_said(&p);
                    self.usb_do(todo);
                }
                Out::Pin { pin, level } => self.pin(pin, Some(level), None),
                Out::FiveVolts(_) => {}
                Out::Chip(Event::Battery(b)) => {
                    let line = serde_json::json!({"battery": {"percent": b.percent, "usb": b.usb}});
                    self.json.extend_from_slice(format!("{line}\n").as_bytes());
                }
                Out::Chip(Event::PowerCycle) => self.power_cycle = true,
                Out::Pwm { pin, period_ns, high_ns, .. } => self.pin(pin, None, Some((period_ns, high_ns))),
                o => {
                    if let Some((what, line)) = self.held.heard(&o) {
                        let said = self.held.said(what);
                        self.say(&said);
                        self.say(&serde_json::json!({"console": format!("[kode-emu] {line}")}));
                    }
                }
            }
        }
    }

    fn pin(&mut self, pin: u8, level: Option<bool>, pwm: Option<(u64, u64)>) {
        self.pins.push(pin);
        self.pins.push(match level {
            Some(true) => 1,
            Some(false) => 0,
            None => 2,
        });
        let (period, high) = pwm.unwrap_or((u64::MAX, 0));
        self.pins.extend_from_slice(&period.to_le_bytes());
        self.pins.extend_from_slice(&high.to_le_bytes());
    }

    fn say(&mut self, j: &serde_json::Value) {
        self.json.extend_from_slice(j.to_string().as_bytes());
        self.json.push(b'\n');
    }

    fn text(&self, len: usize) -> String {
        String::from_utf8_lossy(&self.input[..len.min(self.input.len())]).into_owned()
    }
}

/// Start the board, with `outputs` (a bit per P4 pin, low 32 and high 32)
/// the pins the page's own parts read: their levels and PWM come out of
/// [`kd_pins_ptr`]. Its registration and first pin drives are queued.
#[no_mangle]
pub extern "C" fn kd_new(outputs_lo: u32, outputs_hi: u32) {
    let mask = ((outputs_hi as u64) << 32) | outputs_lo as u64;
    let outputs: Vec<u8> = (0..64).filter(|p| mask & (1u64 << p) != 0).collect();
    let mut dot = Dot::new(&outputs);
    dot.start("kodedot");
    let mut st = State {
        dot,
        held: Held::default(),
        usb: Usb::new(),
        json: Vec::new(),
        input: Vec::new(),
        out: Vec::new(),
        page: Vec::new(),
        pins: Vec::new(),
        registered: 0,
        mic_on: false,
        mic_rate: 16000,
        resets: 0,
        power_off: false,
        power_cycle: false,
    };
    st.drain();
    ST.with(|s| *s.borrow_mut() = Some(st));
}

/// A buffer of `len` bytes for the next thing handed in.
#[no_mangle]
pub extern "C" fn kd_input(len: usize) -> *mut u8 {
    with(|s| {
        s.input.resize(len, 0);
        s.input.as_mut_ptr()
    })
}

/// One frame from the emulator, in the input buffer: [topic_len u16][topic][message].
#[no_mangle]
pub extern "C" fn kd_frame() {
    with(|s| {
        let f = std::mem::take(&mut s.input);
        if f.len() >= 2 {
            let n = u16::from_le_bytes([f[0], f[1]]) as usize;
            if let Some(m) = f.get(2 + n..).and_then(decode) {
                match m.payload {
                    Payload::Registered { accepted, ref chip, .. } => {
                        s.registered = if accepted && chip == "esp32p4" { 1 } else { 2 };
                    }
                    _ => s.dot.handle(m),
                }
            }
        }
        s.input = f;
        s.drain();
    })
}

/// One of the page's frames (kode-emu's page protocol, header and all), in
/// the input buffer: the board's inputs, as kode-emu's bridge takes them.
/// A PICTURE is the page's to hand a camera part; it is not taken here.
#[no_mangle]
pub extern "C" fn kd_page_in(len: usize) {
    with(|s| {
        let f = std::mem::take(&mut s.input);
        if len >= proto::HEADER && len <= f.len() && &f[..2] == proto::MAGIC {
            let n = u32::from_le_bytes([f[3], f[4], f[5], f[6]]) as usize;
            if let Some(p) = f.get(proto::HEADER..proto::HEADER + n) {
                if let Some(i) = page::input_of(f[2], p) {
                    s.dot.apply(i);
                }
            }
        }
        s.input = f;
        s.drain();
    })
}

/// What the board sends the emulator: [len u32][message]..., valid until kd_out_clear.
#[no_mangle]
pub extern "C" fn kd_out_ptr() -> *const u8 {
    with(|s| s.out.as_ptr())
}
#[no_mangle]
pub extern "C" fn kd_out_len() -> usize {
    with(|s| s.out.len())
}
#[no_mangle]
pub extern "C" fn kd_out_clear() {
    with(|s| s.out.clear())
}

/// What the page is sent: kode-emu's page frames, back to back, valid until kd_page_clear.
#[no_mangle]
pub extern "C" fn kd_page_ptr() -> *const u8 {
    with(|s| s.page.as_ptr())
}
#[no_mangle]
pub extern "C" fn kd_page_len() -> usize {
    with(|s| s.page.len())
}
#[no_mangle]
pub extern "C" fn kd_page_clear() {
    with(|s| s.page.clear())
}

/// The page's parts' pins since the last ask: `[pin][level: 0, 1, 2 none][period u64][high u64]`,
/// a period of u64::MAX for none; valid until kd_pins_clear.
#[no_mangle]
pub extern "C" fn kd_pins_ptr() -> *const u8 {
    with(|s| s.pins.as_ptr())
}
#[no_mangle]
pub extern "C" fn kd_pins_len() -> usize {
    with(|s| s.pins.len())
}
#[no_mangle]
pub extern "C" fn kd_pins_clear() {
    with(|s| s.pins.clear())
}

/// 0 waiting, 1 accepted, 2 refused.
#[no_mangle]
pub extern "C" fn kd_registered() -> u32 {
    with(|s| s.registered as u32)
}
/// How many times the chip has reset since kd_new.
#[no_mangle]
pub extern "C" fn kd_resets() -> u32 {
    with(|s| s.resets)
}
/// Whether the board switched itself off (the BATFET opened on battery), once.
#[no_mangle]
pub extern "C" fn kd_power_off() -> u32 {
    with(|s| std::mem::replace(&mut s.power_off, false) as u32)
}

/// Whether the board lost its power for a moment (the bottom button, 16 s), once.
#[no_mangle]
pub extern "C" fn kd_power_cycle() -> u32 {
    with(|s| std::mem::replace(&mut s.power_cycle, false) as u32)
}

/// The computer's microphone on or off.
#[no_mangle]
pub extern "C" fn kd_mic(on: u32) {
    with(|s| s.set_mic(on != 0))
}

/// What is held to the antennas, as [`kodedot_board::near`] says it: `{"nfc":
/// ..}` or `{"rfid": ..}`, `len` bytes of the input buffer. The page is told
/// what is there, or what is wrong with it, by its JSON messages.
#[no_mangle]
pub extern "C" fn kd_hold(len: usize) {
    with(|s| {
        let j: serde_json::Value = serde_json::from_str(&s.text(len)).unwrap_or_default();
        for what in ["nfc", "rfid"] {
            let Some(it) = j.get(what) else { continue };
            match s.held.hold(what, it) {
                Ok(()) if what == "nfc" => s.dot.set_nfc(s.held.nfc.0.clone()),
                Ok(()) => s.dot.set_rfid(s.held.rfid.0.clone()),
                Err(e) => {
                    s.say(&serde_json::json!({"console": format!("[kode-emu] {}: {e}", what.to_uppercase())}));
                    continue;
                }
            }
            let said = s.held.said(what);
            s.say(&said);
        }
    })
}

/// The page's clock: `now_ms` (performance.now()) for the USB host's waits,
/// `wall_s` (Date.now() / 1000) for the dates on the files it writes. Steps
/// the host, whose deadlines pass with no event.
#[no_mangle]
pub extern "C" fn kd_tick(now_ms: f64, wall_s: f64) {
    NOW_US.store((now_ms * 1000.0) as u64, Ordering::Relaxed);
    usbhost::set_wall_secs(wall_s as u64);
    with(|s| s.drain());
}

/// A `{"usb": {...}}` command of the page's (the input buffer, `len` bytes
/// of JSON's `usb` value): the cable, the disk's files, the keyboard's layout.
#[no_mangle]
pub extern "C" fn kd_usb(len: usize) -> u32 {
    with(|s| {
        let cmd = serde_json::from_str::<serde_json::Value>(&s.text(len)).ok().and_then(|j| UsbCmd::from_json(&j));
        match cmd {
            Some(c) => {
                s.usb.host.command(c);
                s.drain();
                1
            }
            None => 0,
        }
    })
}

/// Console input through the device's USB serial port, as kode-emu sends it
/// when one is open (kodeOS's dock console): 1 when taken, 0 when there is
/// none and the page should use the USB-Serial/JTAG.
#[no_mangle]
pub extern "C" fn kd_usb_console(len: usize) -> u32 {
    with(|s| {
        let data = s.input[..len.min(s.input.len())].to_vec();
        let taken = s.usb.host.console(data);
        s.drain();
        taken as u32
    })
}

/// The page's JSON messages since the last ask, one a line; valid until kd_json_clear.
#[no_mangle]
pub extern "C" fn kd_json_ptr() -> *const u8 {
    with(|s| s.json.as_ptr())
}
#[no_mangle]
pub extern "C" fn kd_json_len() -> usize {
    with(|s| s.json.len())
}
#[no_mangle]
pub extern "C" fn kd_json_clear() {
    with(|s| s.json.clear())
}
