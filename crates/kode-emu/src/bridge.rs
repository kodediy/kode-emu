//! One running Kode Dot, served to any number of pages.
//!
//! The bridge owns esp-emu: it starts it, reads its console,
//! and keeps what a page needs to draw the device from scratch - the
//! screen, the panel, the LED, the battery and the power state - so that a
//! page that connects late, or reloads, is sent all of it at once.
//!
//! Page to bridge: binary KD frames for the Kode Dot's chips (TOUCH,
//! BUTTONS, BATTERY, and PCM_IN for the codec's microphone), and JSON
//! `{"console_in": line}`, `{"power": "on"|"reset"|"again"}`
//! (`again`: the last app put in starts over, and the table with it), `{"sd": bool}`,
//! `{"mic": bool}` (the Mac's microphone on or off, for every page),
//! `{"ir": {"nec": {"addr": n, "cmd": n}}}` or `{"ir": {"signal": "raw 38000 9000 4500 ..."}}`
//! (a remote pointed at the Kode Dot, from so many `"metres"`),
//! `{"rfid": {"em4100": "0102030405" | null}}` (a 125 kHz card held to it, or taken away;
//! the other kinds of both antennas are in [`kodedot_board::near`]),
//! `{"nfc": {"uid": "04A1B2C3D4E5F6", "text": "..."} | null}` (an NFC tag held to it, or taken away),
//! `{"usb_c": {"plug": "keyboard" | "mouse" | "drive" | "serial", "own_power": bool} | null}`
//! (what is plugged into the USB-C for an app that is the USB host, or taken
//! out) and a hand on it, `{"usb_c": {"type": "..."}}` ([`crate::usbc`]),
//! `{"magnet": ...}`, the same on the magnetic connector, and on either `"computer"` or `"charger"`,
//! `{"fingers": ["IO8", ...]}` (the pins of J3 with a finger on them now, of those that feel one),
//! `{"ble": {"cmd": "scan" | "connect" | ...}}` (the Bluetooth phone, [`crate::ble`]),
//! `{"j3": [{"name", "kind", "pins": {PIN: position}}]}` (what is plugged into
//! the expansion header, [`crate::parts`]) and `{"part": {"name", "input"}}`
//! (a person's hand on one of those parts), and `{"turned": bool}` (the module on it the other way round).
//! BOT and PAD_LEFT held together for [`RESET_HOLD`] reset the chip, as the
//! board's reset circuit does.
//!
//! Bridge to page: the firmware's frames as they come - the chips' LED,
//! HAPTIC and POWER_OFF, the speaker's PCM_OUT, MIC_START and MIC_STOP among
//! them - and JSON `{"console": line}`,
//! `{"state": ..., "detail": ..., "crash": ...}`, `{"crash": {...}}` (crash.rs), `{"battery": {...}}`, `{"sd": bool}`,
//! `{"ir": {"sent": {...}}}` (what an app sent through the infrared),
//! `{"ir": {"came": {"heard": true} | {"wrong": "..."}}}` (what came of a remote's),
//! `{"usb_c": {"plug", "own_power", "in_use"} | null}`, and `{"magnet": ...}`,
//! `{"j3_catalogue": {...}}`, `{"j3": [...]}`, `{"part_state": {NAME: {...}}}`
//! and `{"part_render": {"name", "hex"}}` (what J3's parts show and draw).
//!
//! Every method is short and never waits on a page: the state sits behind
//! one mutex held for a few copies at a time, and each page has a queue of
//! its own (see [`Page`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use kodedot_board::audio::Levels;
use kodedot_chips::{Battery, Event, Motion};

use crate::chips::Out;
use crate::memory::{give_back, Mapped};
use kodedot_board::near::Held;
use kodedot_board::page::{from_page_len, picture_of};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::crash::Crash;
use crate::emu::{self, Emu, Input, Launch, Measured};
use crate::install::{self, InstallError};
use crate::installed::{self, Places, Request};
use crate::proto;
use crate::sdcard::Card;
use crate::serial::Serial;
use crate::usbc::{Place, What};
use crate::usbhost::{Cmd as UsbCmd, UsbHost};

pub const W: usize = 410;
pub const H: usize = 502;
/// The last console lines kept for a crash report.
const CRASH_LINES: usize = 40;
/// BOT + PAD_LEFT: ~1 s resets the P4 (kode-sdk's kqp_config.h).
pub const RESET_HOLD: Duration = Duration::from_secs(1);
const RESET_COMBO: u8 = kodedot_chips::BTN_BOT | kodedot_chips::BTN_LEFT;
/// Console lines a page that connects late is sent.
const CONSOLE_KEPT: usize = 500;
/// Screen and sound waiting for one page before it skips them: some 20
/// whole screens.
const MEDIA_BYTES: usize = 12 << 20;
/// Everything else waiting for one page - the console, mostly - before
/// it is let go: tens of thousands of lines, far more than a page that is
/// only slow ever has waiting.
const BACKLOG_BYTES: usize = 4 << 20;
/// A page that takes nothing from its queue for this long, with messages
/// waiting, is let go: a dead connection, or a tab that will never read.
const STUCK: Duration = Duration::from_secs(120);

/// The frames a page that falls behind may lose: it is sent the whole
/// picture again once it catches up, and a lost sound is a moment's gap.
fn droppable(m: &Msg) -> bool {
    matches!(m, Msg::Bin(b) if b.len() > 2 && (b[2] == proto::FB_RECT || b[2] == proto::PCM_OUT || b[2] == proto::POSES))
}

/// One message to a page.
#[derive(Clone, Debug)]
pub enum Msg {
    Text(String),
    Bin(Bytes),
}

impl Msg {
    fn len(&self) -> usize {
        match self {
            Msg::Text(t) => t.len(),
            Msg::Bin(b) => b.len(),
        }
    }
}

/// How much may wait for one page.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Bytes of screen and sound, past which they are skipped.
    pub media: usize,
    /// Bytes of everything else, past which the page is let go.
    pub backlog: usize,
    /// How long it may take nothing while something waits.
    pub stuck: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { media: MEDIA_BYTES, backlog: BACKLOG_BYTES, stuck: STUCK }
    }
}

/// What waits for one page, shared by the bridge's end and the page's.
struct Waiting {
    limits: Limits,
    media: AtomicUsize,
    backlog: AtomicUsize,
    depth: AtomicUsize,
    /// It skipped frames, and is owed the whole picture once caught up.
    behind: AtomicBool,
    /// When the queue last moved: something taken, or the first thing
    /// put in an empty one.
    moved: Mutex<Instant>,
    /// Set once the page is let go: its connection is closed, and the page
    /// reconnects to the whole picture.
    gone: tokio::sync::watch::Sender<bool>,
}

/// One connected page and the messages waiting for it.
///
/// Nothing the bridge does waits on a page: a message goes into the page's
/// queue and its own task sends it. A page that falls behind - a hidden
/// tab, a dead connection - loses screen and sound frames rather than
/// stalling the UART, which would stall the firmware behind it; when it
/// catches up it is sent the whole picture again, so what it shows is
/// never left half-drawn. Everything else (the state, the console, the
/// panel, the LED, the microphone) is always queued - up to [`Limits`]:
/// a page with more than that waiting, or that has taken nothing for too
/// long, is let go, and reconnects to the whole picture.
#[derive(Clone)]
pub struct Page {
    tx: mpsc::UnboundedSender<Msg>,
    w: Arc<Waiting>,
}

/// The receiving end a page's task sends from.
pub struct PageQueue {
    rx: mpsc::UnboundedReceiver<Msg>,
    w: Arc<Waiting>,
    gone: tokio::sync::watch::Receiver<bool>,
}

impl Page {
    pub fn new() -> (Page, PageQueue) {
        Page::with_limits(Limits::default())
    }

    pub fn with_limits(limits: Limits) -> (Page, PageQueue) {
        let (tx, rx) = mpsc::unbounded_channel();
        let w = Arc::new(Waiting {
            limits,
            media: AtomicUsize::new(0),
            backlog: AtomicUsize::new(0),
            depth: AtomicUsize::new(0),
            behind: AtomicBool::new(false),
            moved: Mutex::new(Instant::now()),
            gone: tokio::sync::watch::Sender::new(false),
        });
        let gone = w.gone.subscribe();
        (Page { tx, w: w.clone() }, PageQueue { rx, w, gone })
    }

    /// True once the page has been let go: its connection should close.
    pub fn let_go(&self) -> tokio::sync::watch::Receiver<bool> {
        self.w.gone.subscribe()
    }

    fn drop_page(&self) {
        self.w.gone.send_replace(true);
    }

    pub fn put(&self, m: Msg) {
        let w = &self.w;
        if *w.gone.borrow() {
            return;
        }
        let moved = || w.moved.lock().unwrap_or_else(PoisonError::into_inner);
        if w.depth.load(Ordering::SeqCst) > 0 && moved().elapsed() > w.limits.stuck {
            return self.drop_page();
        }
        let n = m.len();
        let media = droppable(&m);
        let (count, limit) = if media { (&w.media, w.limits.media) } else { (&w.backlog, w.limits.backlog) };
        if count.load(Ordering::SeqCst) + n > limit {
            if media {
                w.behind.store(true, Ordering::SeqCst);
            } else {
                self.drop_page();
            }
            return;
        }
        count.fetch_add(n, Ordering::SeqCst);
        if w.depth.fetch_add(1, Ordering::SeqCst) == 0 {
            *moved() = Instant::now();
        }
        if self.tx.send(m).is_err() {
            count.fetch_sub(n, Ordering::SeqCst);
            w.depth.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl PageQueue {
    /// The next message, and whether the page has just caught up after
    /// falling behind (so it is owed the whole picture once this is sent);
    /// None once the page is let go.
    pub async fn next(&mut self) -> Option<(Msg, bool)> {
        let m = tokio::select! {
            biased;
            _ = self.gone.wait_for(|g| *g) => return None,
            m = self.rx.recv() => m?,
        };
        let w = &self.w;
        let count = if droppable(&m) { &w.media } else { &w.backlog };
        count.fetch_sub(m.len(), Ordering::SeqCst);
        *w.moved.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        let caught_up = w.depth.fetch_sub(1, Ordering::SeqCst) == 1 && w.behind.swap(false, Ordering::SeqCst);
        Some((m, caught_up))
    }
}

/// How this Kode Dot is run.
#[derive(Clone, Debug)]
pub struct Config {
    pub launch: Launch,
    pub http_port: u16,
    /// The card image, if there is a card.
    pub sd: Option<PathBuf>,
    /// Is it in the slot (the page's "SD insertada")?
    pub sd_in: bool,
    /// The project it runs, when it runs one: its files and Run, for a page.
    pub project: Option<crate::project::Project>,
    /// The kode-sdk a project is built against again (None, the pinned one).
    pub sdk: Option<PathBuf>,
    /// What J3 starts with (a project's bench.json).
    pub j3: Vec<crate::parts::Plugged>,
    /// What its servos move: a MuJoCo scene.
    pub table: Option<PathBuf>,
    /// What was opened, as [`crate::open::Opened::about`] says it.
    pub about: Option<Value>,
    /// A project's app: installed into the kodeOS it boots, at every boot.
    pub app: Option<PathBuf>,
    /// What happens, kept: [`crate::journal`].
    pub journal: Arc<crate::journal::Journal>,
}

/// How [`State::wrong`] says that the app is not in.
const NOT_IN: &str = "the app did not install: ";
/// How [`Bridge::how`] says that a project has no app to put in.
pub const NO_APP: &str = "the app is not compiled yet";
/// Why nothing can be measured of an app.
pub const NO_ELF: &str = "nothing can be measured of this app: its .elf, which is left beside its .bin as it is compiled with ESP-IDF, is not there or is of another build (Kode's cloud does not give it)";
/// How often what the app saves is looked at: under 2 ms each time.
const SAVED_EVERY: Duration = Duration::from_secs(2);
/// How often J3's parts are asked what they show.
/// How often what is in the USB connectors is looked at.
const PORTS_POLL: Duration = Duration::from_millis(100);
const PART_POLL: Duration = Duration::from_millis(200);
/// How long esp-emu has to answer a `part` command.
const PART_WAIT: Duration = Duration::from_secs(2);

/// A 125 kHz card's ID, as people write it.
fn j3_json(parts: &[crate::parts::Plugged]) -> Value {
    Value::Array(parts.iter().map(crate::parts::Plugged::json).collect())
}

/// @more's own, in @to too.
pub fn all_of(to: &mut Value, more: Value) {
    if let (Value::Object(to), Value::Object(more)) = (to, more) {
        to.extend(more);
    }
}

/// The battery as the pages hear it.
fn battery_json(b: &Battery) -> Value {
    json!({"percent": b.percent, "usb": b.usb, "temp_c": b.temp_c})
}

/// The Kode Dot's LED: the current through each of its dies, in microamperes.
#[derive(Default)]
struct Light {
    ua: [u16; 3],
    /// The most that a die of it takes, or its fade is on its way to; and the
    /// most that has lasted since the Kode Dot was turned on.
    going: u16,
    most: u16,
    /// Since when it is so, while that is not told.
    since: Option<u64>,
    told: [u16; 3],
}

impl Light {
    /// Less than this and it was only on its way: a colour is several writes.
    const SETTLES_MS: u64 = 5;

    /// It is so from now on; and how it was, if it lasted, for the journal.
    fn now(&mut self, ua: [u16; 3], most: u16, ms: u64) -> Option<Value> {
        let was = self.settled(ms);
        (self.ua, self.going, self.since) = (ua, most, Some(ms));
        was
    }

    fn settled(&mut self, ms: u64) -> Option<Value> {
        let since = self.since.filter(|s| ms.saturating_sub(*s) >= Light::SETTLES_MS)?;
        self.since = None;
        self.most = self.most.max(self.going);
        if self.ua == self.told {
            return None;
        }
        self.told = self.ua;
        let mut said = self.dies();
        said["is"] = json!("led");
        said["ms"] = json!(since);
        Some(said)
    }

    fn dies(&self) -> Value {
        let ma = |ua: u16| ua as f64 / 1000.0;
        json!({"red_mA": ma(self.ua[0]), "green_mA": ma(self.ua[1]), "blue_mA": ma(self.ua[2])})
    }

    fn figures(&self) -> Value {
        let mut all = self.dies();
        all["on"] = json!(self.ua != [0; 3]);
        all["most_mA"] = json!(self.most as f64 / 1000.0);
        all
    }
}

/// The Kode Dot's vibration motor, each of its figures rms.
#[derive(Default)]
struct Shake {
    mv: u16,
    ma: u16,
    mg: u16,
    /// For how long it is being driven, 0 when it is not.
    ms: u16,
    /// The most since the Kode Dot was turned on, and how many times it was driven.
    most: (u16, u16),
    buzzes: u32,
    /// The most of this time.
    peak: (u16, u16),
}

impl Shake {
    /// It is so now, at @at; and how it was driven, once that is over, for the journal.
    fn now(&mut self, (mv, ma, mg, ms): (u16, u16, u16, u16), at: u64) -> Option<Value> {
        // It may be over and driven again before anyone is told.
        let over = (self.ms > 0 && ms < self.ms).then(|| {
            let (v, g) = self.peak;
            json!({"is": "haptic", "ms": at, "lasted_ms": self.ms, "most_V": of_1000(v), "most_g": of_1000(g)})
        });
        if ms > 0 && (self.ms == 0 || over.is_some()) {
            self.buzzes += 1;
            self.peak = (0, 0);
        }
        (self.mv, self.ma, self.mg, self.ms) = (mv, ma, mg, ms);
        for most in [&mut self.peak, &mut self.most] {
            *most = (most.0.max(mv), most.1.max(mg));
        }
        over
    }

    fn figures(&self) -> Value {
        json!({"on": self.ms > 0, "V": of_1000(self.mv), "mA": self.ma, "vibration_g": of_1000(self.mg),
               "most_V": of_1000(self.most.0), "most_g": of_1000(self.most.1), "buzzes": self.buzzes})
    }
}

fn of_1000(v: u16) -> f64 {
    v as f64 / 1000.0
}

/// The Kode Dot's speaker, microphone, infrared and antennas, in figures.
#[derive(Default)]
struct Loud {
    now: Levels,
    /// The most power that the speaker took since the Kode Dot was turned on.
    most_mw: f64,
    /// What the journal was told last.
    told: Levels,
}

impl Loud {
    /// The journal is told of what changes by this much, not of each word.
    const CHANGE_DB: f64 = 3.0;

    /// They are so from now on; and what to tell the journal, if it is news.
    fn now(&mut self, now: Levels, ms: u64) -> Option<Value> {
        self.most_mw = self.most_mw.max(now.speaker_mw);
        self.now = now;
        let near = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < Loud::CHANGE_DB,
            (a, b) => a.is_none() && b.is_none(),
        };
        let t = self.told;
        if near(t.speaker_db, now.speaker_db)
            && t.amp_off == now.amp_off
            && t.listens == now.listens
            && near(t.mic_db, now.mic_db)
        {
            return None;
        }
        self.told = now;
        Some(json!({"is": "sound", "ms": ms, "speaker": self.speaker(), "microphone": self.microphone()}))
    }

    fn speaker(&self) -> Value {
        json!({"on": self.now.speaker_db.is_some(), "amplifier": !self.now.amp_off, "level_dB": self.now.speaker_db.map(tenths),
               "mW": tenths(self.now.speaker_mw), "most_mW": tenths(self.most_mw)})
    }

    fn microphone(&self) -> Value {
        json!({"on": self.now.listens, "level_dB": self.now.mic_db.map(tenths)})
    }
}

fn tenths(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

struct State {
    state: String,
    detail: String,
    fb: Vec<u8>,
    panel: Option<Vec<u8>>,
    led: Option<Vec<u8>>,
    /// How the LED is, in figures, and has been.
    light: Light,
    shake: Shake,
    /// …and its speaker and its microphone.
    loud: Loud,
    /// How many times the app has sent by infrared since it was turned on, and the last one.
    ir: (u32, Option<crate::ir::Sent>),
    /// What a data sheet warns of in how the app uses its chip.
    odd: Vec<String>,
    /// The Mac's microphone (MIC_START's rate and channels), while a page
    /// has it on: a page that joins then is told, or it never sends it.
    mic: Option<Vec<u8>>,
    /// The rate the firmware's receiver last asked for.
    mic_rate: u32,
    battery: Battery,
    /// What the page last said the motion sensors measure: a new board is told it at boot.
    motion: Motion,
    /// What is held to the two antennas: a new board is told it at boot.
    held: Held,
    /// What is in the USB-C and on the magnetic connector, by [`Place`]: a new
    /// board boots with it.
    ports: [Port; 2],
    pages: HashMap<u64, Page>,
    recent: VecDeque<String>,
    join: AutoJoin,
    emu: Option<Arc<Emu>>,
    powering_off: bool,
    reset_combo: Option<JoinHandle<()>>,
    sd_in: bool,
    card: Option<Card>,
    /// The computer on the USB cable: its last snapshot, for a page that joins late.
    usb: Option<Value>,
    /// What is plugged into J3: the Kode Dot boots with it.
    j3: Vec<crate::parts::Plugged>,
    /// What J3's parts last showed, for a page that joins late.
    part_state: serde_json::Map<String, Value>,
    /// What a hand left each part's sliders at, by part and quantity: a part
    /// that gets its supply back is put back there.
    part_set: BTreeMap<(String, String), String>,
    /// Whether the C5 has J3's 3.3 V on.
    header_supply: bool,
    /// kode-emu's own parts' pins: each level, and the PWM on it.
    outputs: HashMap<u8, Output>,
    /// The app that is running, by its name; None, kodeOS or nothing yet.
    app: Option<String>,
    /// Why the app crashed, until somebody starts it again.
    crash: Option<Crash>,
    /// It booted straight into the app, with no kodeOS before it.
    straight: bool,
    /// Why what the servos move is not on the table, or the app not in it.
    wrong: Vec<String>,
}

/// One of the two USB connectors, and what is in it.
#[derive(Default)]
struct Port {
    /// What was plugged in, and what it is doing, for the pages.
    thing: Option<(crate::usbc::Thing, crate::usbc::Shown)>,
    /// …in the running board's USB-OTG: None while it is off or does not reach it.
    live: Option<crate::usbc::Plugged>,
    /// Why it is not there, as last said.
    why: Option<String>,
    /// esp-emu did not take it: not asked again.
    refused: bool,
}

impl Port {
    fn shown(&mut self) -> Option<&mut crate::usbc::Shown> {
        self.thing.as_mut().map(|(_, s)| s)
    }

    fn json(&self) -> Value {
        json!(self.thing.as_ref().map(|(_, s)| s.json()))
    }
}

/// One pin kode-emu reads for its own parts: what the firmware drives on it.
#[derive(Clone, Copy, Debug, Default)]
struct Output {
    level: bool,
    /// The PWM's period and high time, in ns; a period of 0, none.
    pwm: (u64, u64),
}

impl Output {
    /// How much of the time it is high, 0 to 1 (how bright a LED on it is):
    /// the PWM's duty, else its level.
    fn brightness(&self) -> f64 {
        let (period, high) = self.pwm;
        if period > 0 {
            (high as f64 / period as f64).clamp(0.0, 1.0)
        } else if self.level {
            1.0
        } else {
            0.0
        }
    }
}

impl State {
    fn broadcast(&self, m: Msg) {
        for p in self.pages.values() {
            p.put(m.clone());
        }
    }

    fn broadcast_json(&self, j: Value) {
        self.broadcast(Msg::Text(j.to_string()));
    }

    /// A pin kode-emu reads changed: the LEDs on it show it.
    fn output_heard(&mut self, pin: u8, level: Option<bool>, pwm: Option<(u64, u64)>) {
        let out = self.outputs.entry(pin).or_default();
        if let Some(l) = level {
            out.level = l;
        }
        if let Some(p) = pwm {
            out.pwm = p;
        }
        let b = out.brightness();
        let shown = json!({"on": (b > 0.0).to_string(), "brightness": format!("{b:.2}")});
        let leds: Vec<String> = self
            .j3
            .iter()
            .filter(|p| p.kind.id == "led" && p.gpios().any(|g| g == pin))
            .map(|p| p.name.clone())
            .collect();
        for name in leds {
            if self.part_state.get(&name) != Some(&shown) {
                self.part_state.insert(name.clone(), shown.clone());
                self.broadcast_json(json!({"part_state": {name: shown.clone()}}));
            }
        }
    }

    /// The servos on @pin.
    fn servos_on(&self, pin: u8) -> impl Iterator<Item = &crate::parts::Plugged> {
        self.j3.iter().filter(move |p| crate::parts::is_servo(p) && p.gpios().any(|g| g == pin))
    }

    /// The Mac's microphone on, at the receiver's rate, or off: every page
    /// is told, so the one with the microphone opens or shuts it and the
    /// rest show it.
    fn set_mic(&mut self, on: bool) {
        if on {
            let mut p = self.mic_rate.to_le_bytes().to_vec();
            p.push(1);
            self.broadcast(Msg::Bin(proto::encode(proto::MIC_START, &p).into()));
            self.mic = Some(p);
        } else {
            self.mic = None;
            self.broadcast(Msg::Bin(proto::encode(proto::MIC_STOP, &[]).into()));
        }
    }

    fn running_emu(&self) -> Option<&Arc<Emu>> {
        self.emu.as_ref().filter(|_| self.state == "running")
    }

    fn screen(&self) -> Msg {
        let mut p = Vec::with_capacity(8 + self.fb.len());
        for v in [0u16, 0, W as u16, H as u16] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(&self.fb);
        Msg::Bin(proto::encode(proto::FB_RECT, &p).into())
    }

    /// What a page draws the device from: the screen, the panel, the LED.
    fn picture(&self) -> Vec<Msg> {
        let mut out = vec![self.screen()];
        if let Some(p) = &self.panel {
            out.push(Msg::Bin(proto::encode(proto::PANEL, p).into()));
        }
        if let Some(l) = &self.led {
            out.push(Msg::Bin(proto::encode(proto::LED, l).into()));
        }
        out
    }

    /// The screen black and the panel unlit, on the pages already here too:
    /// a board coming up.
    fn dark(&mut self) {
        self.fb.fill(0);
        self.panel = Some(vec![0; 2]);
        self.broadcast(self.screen());
        self.broadcast(Msg::Bin(proto::encode(proto::PANEL, &[0; 2]).into()));
    }

    /// The Kode Dot's infrared, in figures: how many times it has sent, and
    /// the last one.
    fn ir_figures(&self) -> Value {
        let (times, last) = &self.ir;
        let mut all = json!({"sent": times});
        if let Some(last) = last {
            all["said"] = json!(last.said());
            all["carrier_kHz"] = json!(last.carrier_hz as f64 / 1000.0);
            all["marks"] = json!(last.symbols.len());
            all["lasts_ms"] = json!(last.lasts_us() as f64 / 1000.0);
        }
        all
    }

    /// The Kode Dot's LED, battery, vibration motor, speaker, microphone, infrared and antennas, in figures.
    fn dot_figures(&self) -> Value {
        json!({
            "led": self.light.figures(), "battery": self.battery_figures(), "haptic": self.shake.figures(),
            "speaker": self.loud.speaker(), "microphone": self.loud.microphone(), "ir": self.ir_figures(),
            "nfc": self.held.figures("nfc"), "rfid": self.held.figures("rfid"),
        })
    }

    fn battery_figures(&self) -> Value {
        let mut all = battery_json(&self.battery);
        if let Some(p) = self.running_emu().and_then(|e| e.board()).map(|b| b.power()) {
            all["mV"] = json!(p.cell_mv.round());
            all["mA"] = json!(p.cell_ma.round());
            all["charging"] = json!(p.charging);
            all["five_volts"] = json!(p.five_volts);
            all["usb_mA"] = json!(p.usb_ma.round());
        }
        all
    }

    fn port(&mut self, at: Place) -> &mut Port {
        &mut self.ports[at as usize]
    }

    /// What is in the USB-C or on the magnetic connector, to every page.
    fn say_port(&mut self, at: Place) {
        let shown = self.port(at).json();
        self.broadcast_json(json!({ at.key(): shown }));
    }

    /// Whatever is there, out, and the 5 V it gave.
    fn port_out(&mut self, at: Place) {
        let port = std::mem::take(self.port(at));
        if let Some((thing, _)) = &port.thing {
            self.say_port(at);
            if thing.what.feeds() {
                self.set_fed(at, false);
            }
        }
    }

    /// 5 V come in by @at, or no longer do.
    fn set_fed(&mut self, at: Place, on: bool) {
        match at {
            Place::Magnet => {
                if let Some(emu) = &self.emu {
                    emu.input(Input::Magnet(on));
                }
            }
            Place::UsbC if self.battery.usb != on => {
                self.battery.usb = on;
                let b = self.battery;
                self.broadcast_json(json!({"battery": battery_json(&b)}));
                if let Some(emu) = &self.emu {
                    emu.input(Input::Battery(b));
                }
            }
            Place::UsbC => {}
        }
    }

    fn send_battery(&self) {
        if let Some(emu) = &self.emu {
            emu.input(Input::Battery(self.battery));
            let dock = &self.ports[Place::Magnet as usize].thing;
            emu.input(Input::Magnet(dock.as_ref().is_some_and(|(t, _)| t.what.feeds())));
            emu.input(Input::Motion(self.motion));
            emu.input(Input::Rfid(self.held.rfid.0.clone()));
            emu.input(Input::Nfc(self.held.nfc.0.clone()));
        }
    }

    fn apply(&mut self, p: &[u8]) {
        if p.len() < 8 {
            return;
        }
        let v = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]) as usize;
        let (x, y, w, h) = (v(0), v(2), v(4), v(6));
        if x + w > W || y + h > H || p.len() < 8 + w * h * 3 {
            return;
        }
        let body = &p[8..];
        for row in 0..h {
            let dst = ((y + row) * W + x) * 3;
            self.fb[dst..dst + w * 3].copy_from_slice(&body[row * w * 3..(row + 1) * w * 3]);
        }
    }
}

/// Is this the radio saying its C5 came up with no network in its vault
/// (kode-sdk's AO_Radio: "kaos.radio C5: KODE services v3, 0 networks, ...")?
fn first_join(line: &str) -> bool {
    line.contains("kaos.radio C5: KODE services") && line.contains(" 0 networks,")
}

/// An app with a network begins (kode-sdk's AO_Net). Its console takes a join
/// from here on, and brings the radio up for it.
fn net_began(line: &str) -> bool {
    line.contains("kaos.net network services up")
}

/// kodeOS started looking for a network it knows, with WiFi up.
fn search_began(line: &str) -> bool {
    line.contains("kaos.radio looking for a network we know")
}

/// kodeOS's search is over (joined, or none it knows would let it on).
fn search_ended(line: &str) -> bool {
    line.contains("kaos.radio none of the ") || line.contains("kaos.radio joined ")
}

/// How long after kode-emu's join a search of kodeOS is still the round it
/// had under way at its boot, in the console's milliseconds.
const BOOT_ROUND: u64 = 5000;

/// The time a console line of kodeOS says (`!I 4022 kaos.radio ...`).
fn said_at(line: &str) -> Option<u64> {
    line.strip_prefix('!')?.split(' ').nth(1)?.parse().ok()
}

/// When to join the simulator's network for a C5 that knows none: on its
/// word, unless a transfer is under way on the console (a `>|ready` and no
/// `>ok` or `>err` yet), whose raw bytes the join's line would land in, or
/// kodeOS is searching for a network it knows, which refuses a join as
/// busy; then once that is over. In about one boot in 200 kodeOS's own round
/// starts right after the join, with the network already saved, and drops
/// the link to try it again in vain (#47): then it is joined once more, when
/// the round is over.
///
/// While kodeOS installs a project's app it waits for that app: the install is
/// kept for the next times, with WiFi off as on a new board. With it on, the
/// app would search before anything else, and find nothing for a whole sweep.
/// The app is joined as it begins: with WiFi off its radio stays down, and
/// says nothing of its C5.
#[derive(Default)]
struct AutoJoin {
    /// A project's app is on its way in.
    waiting: bool,
    /// A project's app is what runs.
    app: bool,
    raw: bool,
    /// kodeOS is searching for a network it knows: a join now is refused
    /// as busy.
    searching: bool,
    owed: bool,
    /// kode-emu asked for a join, and has not seen how kodeOS took it.
    asked: bool,
    asked_before: bool,
    /// When kodeOS said that join was made.
    joined_at: Option<u64>,
    /// The search under way began on top of that join.
    raced: bool,
}

impl AutoJoin {
    /// After a chip reset: a transfer or a search under way died with it.
    fn rebooted(&self) -> AutoJoin {
        AutoJoin { waiting: self.waiting, app: self.app, ..AutoJoin::default() }
    }

    /// What runs said its name: an app's, or kodeOS's.
    fn runs(&mut self, app: bool) {
        self.app = app && (self.waiting || self.app);
        self.waiting &= !app;
    }

    /// Is it time to join, now that the console said `line`?
    fn heard(&mut self, line: &str) -> bool {
        if search_began(line) {
            self.searching = true;
            // Only the first search after the join: a later one is the person's.
            self.raced = matches!((self.joined_at.take(), said_at(line)),
                (Some(j), Some(now)) if now.saturating_sub(j) <= BOOT_ROUND);
        } else if self.searching && search_ended(line) {
            self.searching = false;
            self.owed |= std::mem::take(&mut self.raced) && !line.contains("kaos.radio joined ");
            return self.due();
        } else if self.asked && line.contains("kaos.radio joined ") {
            self.asked = false;
            self.joined_at = said_at(line);
        } else if self.asked && line.starts_with(">err ") && line.contains("msg=dropped") {
            // The app asked for WiFi itself at that moment (kode_net does), and
            // its round took the join's place: the last one asked for stays.
            (self.asked, self.owed) = (false, true);
        }
        if line.starts_with(">|ready") {
            self.raw = true;
        } else if self.raw && (line.starts_with(">ok") || line.starts_with(">err")) {
            self.raw = false;
            return self.due();
        }
        if first_join(line) && !self.asked_before || self.app && net_began(line) {
            self.owed = true;
        }
        self.due()
    }

    /// Join now if it is owed and nothing is in the way.
    fn due(&mut self) -> bool {
        if self.owed && !self.raw && !self.searching && !self.waiting {
            self.owed = false;
            // The second join is the last: it is not watched for another race.
            self.asked = !std::mem::replace(&mut self.asked_before, true);
            return true;
        }
        false
    }
}

/// What the terminal does with each console line.
pub type OnLine = Box<dyn Fn(&str) + Send>;

pub struct Bridge {
    pub cfg: Config,
    st: Mutex<State>,
    /// One boot at a time: two pages pressing at once, or a press while a
    /// boot is under way, must not start a second emulator.
    powering: tokio::sync::Mutex<()>,
    /// Who waits for console lines (an install's answers), and for the
    /// phone's events; whether the phone is connected and paired.
    line_watch: Mutex<Vec<mpsc::UnboundedSender<String>>>,
    /// Where a project's app and its views meet.
    pub room: std::sync::OnceLock<Arc<crate::room::Room>>,
    ble_watch: Mutex<Vec<mpsc::UnboundedSender<Value>>>,
    phone_link: Mutex<(bool, bool)>,
    /// One change of what the board is built with (the card, J3) at a time:
    /// each restarts the Kode Dot, and a second must not land in the first's.
    rebuilding: tokio::sync::Mutex<()>,
    /// Whether esp-emu has the parts that live off J3's 3.3 V plugged in;
    /// held while parts go in and out.
    j3_fed: tokio::sync::Mutex<bool>,
    wiring_usb: tokio::sync::Mutex<()>,
    /// The connector where the computer that [`UsbHost`] is is plugged in, if a
    /// message put it in one; the page's own cable is in neither.
    cabled: Mutex<Option<Place>>,
    /// The firmware it boots, and the ELF esp-emu reads backtraces with:
    /// a project's app's, which Run replaces (esp-emu takes it at its next
    /// launch, and uses it only while that app runs).
    firmware: Mutex<(PathBuf, Option<PathBuf>)>,
    /// A project's app, as Run last built it: installed into kodeOS at every
    /// boot, as esp-emu starts each time from the factory kodeOS.
    app: Mutex<Option<PathBuf>>,
    /// The last app put in through the mailbox, for [`Bridge::again`].
    put_in: Mutex<Option<Vec<u8>>>,
    /// Who waits for a page to say how it is, by the number it was asked with.
    looks: Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Bytes>>>,
    /// The AIs that are connected, by their `kode-emu mcp`'s process: when each last said so, and what it said.
    ais: Mutex<HashMap<u64, (std::time::Instant, Value)>>,
    /// The browser with no window that draws the 3D table when no page does.
    eyes: tokio::sync::Mutex<Option<tokio::process::Child>>,
    /// Set as [`Bridge::close`] begins: a boot under way gives up, and no
    /// other starts.
    closing: tokio::sync::watch::Sender<bool>,
    /// One install at a time, held by the work itself (not by the request
    /// that asked for it, which may go before the work does).
    installing: Arc<tokio::sync::Mutex<()>>,
    /// What the next boot measures of the app; None, what was asked for from the start.
    measured: Mutex<Option<Measured>>,
    /// esp-emu's last table of who has memory, as it comes.
    heap: Mutex<Vec<String>>,
    /// What was kept last of what the app saves.
    saving: tokio::sync::Mutex<installed::Pieces>,
    /// The app has something saved, that could be forgotten.
    pub has_saved: AtomicBool,
    serial: Mutex<Option<Arc<Serial>>>,
    /// What the servos move, laid with the first boot.
    table: std::sync::OnceLock<crate::table::Table>,
    /// Something else to run instead, for whoever runs this.
    next: tokio::sync::watch::Sender<Option<Arc<crate::open::Opened>>>,
    /// Compiling in Kode's cloud, and the account it is done in.
    pub cloud: Arc<crate::cloud::Desk>,
    /// This run's own number: a page that finds another one starts again.
    pub run: u64,
    /// The computer at the other end of the USB cable, started with the first boot.
    usb: std::sync::OnceLock<UsbHost>,
    /// The USB host's frames, as esp-emu's transfers on the USB-C port.
    usb_link: Mutex<crate::usblink::Link>,
    next_id: AtomicU64,
    /// A picture on its way to a camera part: those that come meanwhile are
    /// dropped, as a webcam's frames are when the reader is slower.
    picturing: Arc<AtomicBool>,
    /// How many pages have ever joined.
    joined: AtomicU64,
    /// What has crossed UART1 from the firmware, before the decoder: the
    /// simulator's bottleneck (api/stats).

    /// The buttons that are down, and whether a finger is, as the journal last said.
    pressed: std::sync::atomic::AtomicU8,
    finger: AtomicBool,

    /// Each console line, for the terminal.
    on_line: Mutex<Option<OnLine>>,
    /// Each change of state, with its detail.
    on_state: Mutex<Option<mpsc::UnboundedSender<(String, String)>>>,
}

impl Bridge {
    pub fn new(cfg: Config) -> Arc<Bridge> {
        let sd_in = cfg.sd_in && cfg.sd.is_some();
        let project = cfg.about.as_ref().map(|about| json!([about["title"], about["path"]]));
        cfg.journal.put(json!({"is": "begins", "ms": 0, "version": env!("CARGO_PKG_VERSION"), "project": project}));
        // What is not said in the window is here, and an AI is told it.
        for note in cfg.about.iter().flat_map(|a| ["notes", "details"].map(|k| a[k].as_array())).flatten().flatten() {
            cfg.journal.put(json!({"is": "note", "ms": 0, "text": crate::agent::plain(note)}));
        }
        let firmware = Mutex::new((cfg.launch.firmware.clone(), cfg.launch.elf.clone()));
        let j3 = cfg.j3.clone();
        let app = Mutex::new(cfg.app.clone());
        Arc::new(Bridge {
            put_in: Mutex::new(None),
            looks: Mutex::new(HashMap::new()),
            ais: Mutex::new(HashMap::new()),
            eyes: tokio::sync::Mutex::new(None),
            firmware,
            app,
            cfg,
            st: Mutex::new(State {
                state: "off".into(),
                detail: String::new(),
                crash: None,
                straight: false,
                fb: vec![0; W * H * 3],
                panel: None,
                led: None,
                light: Light::default(),
                shake: Shake::default(),
                loud: Loud::default(),
                ir: (0, None),
                odd: vec![],
                mic: None,
                mic_rate: 48000,
                battery: Battery::default(),
                motion: Motion::default(),
                held: Held::default(),
                ports: Default::default(),
                pages: HashMap::new(),
                recent: VecDeque::new(),
                join: AutoJoin::default(),
                emu: None,
                powering_off: false,
                reset_combo: None,
                sd_in,
                card: None,
                usb: None,
                j3,
                part_state: serde_json::Map::new(),
                part_set: BTreeMap::new(),
                header_supply: true,
                outputs: HashMap::new(),
                app: None,
                wrong: vec![],
            }),
            powering: tokio::sync::Mutex::new(()),
            rebuilding: tokio::sync::Mutex::new(()),
            j3_fed: tokio::sync::Mutex::new(true),
            wiring_usb: tokio::sync::Mutex::new(()),
            cabled: Mutex::new(None),
            line_watch: Mutex::new(vec![]),
            room: Default::default(),
            ble_watch: Mutex::new(vec![]),
            phone_link: Mutex::new((false, false)),
            closing: tokio::sync::watch::Sender::new(false),
            installing: Arc::new(tokio::sync::Mutex::new(())),
            measured: Mutex::new(None),
            heap: Mutex::new(vec![]),
            saving: Default::default(),
            has_saved: AtomicBool::new(false),
            serial: Mutex::new(None),
            table: std::sync::OnceLock::new(),
            next: tokio::sync::watch::Sender::new(None),
            cloud: Arc::default(),
            run: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64),
            usb: std::sync::OnceLock::new(),
            usb_link: Mutex::new(crate::usblink::Link::new()),
            next_id: AtomicU64::new(1),
            picturing: Arc::new(AtomicBool::new(false)),
            joined: AtomicU64::new(0),
            pressed: Default::default(),
            finger: Default::default(),
            on_line: Mutex::new(None),
            on_state: Mutex::new(None),
        })
    }

    /// @what, that `is` something, happens now: for the journal.
    pub fn note(&self, is: &str, mut what: Value) {
        what["is"] = json!(is);
        what["ms"] = json!(self.sim_ms());
        self.cfg.journal.put(what);
    }

    /// The Kode Dot's time.
    fn sim_ms(&self) -> u64 {
        self.sim_time_ns().unwrap_or(0) / 1_000_000
    }

    /// How the battery is; with the Kode Dot on, how its current goes too.
    pub fn battery(&self) -> Value {
        self.lock().battery_figures()
    }

    /// The Kode Dot's time, or when it stopped, in ns.
    pub fn last_ns(&self) -> Option<u64> {
        self.lock().emu.as_ref().map(|e| e.now_ns())
    }

    /// What the Kode Dot itself has, in figures: see [`State::dot_figures`].
    pub fn dot_figures(&self) -> Value {
        self.lock().dot_figures()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the servos move, if the project has it.
    pub fn table(&self) -> Option<&crate::table::Table> {
        self.table.get()
    }

    /// The table laid, once: a scene that is wrong is said, and the Kode Dot
    /// runs without it.
    fn lay_table(self: &Arc<Self>) {
        let Some(xml) = self.cfg.table.as_ref().filter(|_| self.table.get().is_none()) else { return };
        let wired = crate::parts::wired(&self.cfg.j3);
        let pages = Arc::downgrade(self);
        let said = move |poses: Vec<u8>| {
            if let Some(me) = pages.upgrade() {
                me.lock().broadcast(Msg::Bin(proto::encode(proto::POSES, &poses).into()));
            }
        };
        let feels = Arc::downgrade(self);
        let senses = move |s: &kode_physics::Senses| {
            let clock = feels.upgrade().and_then(|me| me.lock().running_emu().and_then(|e| e.board().cloned()));
            clock.is_some_and(|c| c.set_senses(s).is_ok())
        };
        let journal = self.cfg.journal.clone();
        match crate::table::Table::open(xml, &wired, said, senses, move |what| journal.put(what)) {
            Ok(t) => {
                drop(self.table.set(t));
                kode_physics::forget_files();
            }
            Err(e) => {
                self.lock().wrong.push(format!("the table is empty, as its scene does not load: {e}"));
                self.line(&format!("[kode-emu] the table: {e}"));
            }
        }
    }

    /// Pin @pin changed, at the emulated time @at_ns if it is known: the
    /// motors on the table that hear it.
    fn motor_input(&self, pin: u8, at_ns: Option<u64>) {
        let Some(t) = self.table() else { return };
        let (hears, out) = {
            let st = self.lock();
            let hears = crate::parts::wired(&st.j3).motors.iter().any(|m| m.awake == pin || m.inputs.contains(&pin));
            (hears, st.outputs.get(&pin).copied().unwrap_or_default())
        };
        if hears {
            t.input(pin, at_ns, out.brightness(), out.pwm.0);
        }
    }

    /// Run @what instead of this: see [`crate::run::run`].
    pub fn open(&self, what: crate::open::Opened) {
        self.next.send_replace(Some(Arc::new(what)));
    }

    /// What to run instead, once there is something.
    pub async fn next(&self) -> Arc<crate::open::Opened> {
        let mut next = self.next.subscribe();
        loop {
            if let Some(o) = next.borrow_and_update().clone() {
                return o;
            }
            if next.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    pub fn on_line(&self, f: OnLine) {
        *self.on_line.lock().unwrap_or_else(PoisonError::into_inner) = Some(f);
    }

    pub fn on_state(&self, tx: mpsc::UnboundedSender<(String, String)>) {
        *self.on_state.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    }

    pub fn serial_path(&self) -> Option<String> {
        self.serial.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|s| s.path.clone())
    }

    // ---- the emulator ---------------------------------------------------

    /// Boot, unless it is running already.
    pub async fn power_on(self: &Arc<Self>) -> Result<(), String> {
        self.lay_table();
        let _one = self.powering.lock().await;
        if *self.closing.borrow() {
            return Err("kode-emu is stopping".into());
        }
        if self.lock().state == "running" {
            return Ok(());
        }
        let old = self.lock().emu.take();
        if let Some(old) = old {
            old.stop().await;
        }
        self.boot().await
    }

    async fn boot(self: &Arc<Self>) -> Result<(), String> {
        {
            let mut st = self.lock();
            st.fb.fill(0);
            st.panel = None;
            st.led = None;
            st.light = Light::default();
            st.shake = Shake::default();
            st.loud = Loud::default();
            st.ir = (0, None);
            st.odd.clear();
            st.mic = None;
            st.powering_off = false;
            st.app = None;
            st.crash = None;
            st.recent.clear();
            let app = self.app.lock().unwrap_or_else(PoisonError::into_inner).is_some();
            // A flash of its own (`--save-state`) is not kept as an install.
            st.join = AutoJoin { waiting: app && !self.cfg.launch.save_state, ..AutoJoin::default() };
        }
        // The card in the slot at power-on; later, set_card_in.
        let mut launch = self.cfg.launch.clone();
        (launch.firmware, launch.elf) = self.firmware.lock().unwrap_or_else(PoisonError::into_inner).clone();
        launch.elf = self.elf().await;
        if let Some(m) = self.measured.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            launch.measured = m;
        }
        launch.sd = self.cfg.sd.clone().filter(|_| self.lock().sd_in);
        let kept = self.kept_install(&launch).await;
        let installed = kept.is_some();
        self.lock().straight = installed;
        // What the app saved the last time, back in its flash.
        let flash = self.with_saved(kept, &launch.firmware).await;
        if let Some(flash) = &flash {
            launch.firmware = flash.0.join("flash.bin");
        }
        // J3 as it is at power-on; later, set_j3 plugs parts in and out.
        let j3 = {
            let mut st = self.lock();
            // The C5 starts with J3's 3.3 V on.
            st.header_supply = true;
            st.j3.clone()
        };
        *self.j3_fed.lock().await = true;
        launch.outputs = crate::parts::heard(&j3);
        launch.sensed = crate::parts::sensed(&j3);
        launch.i2c = crate::parts::on_i2c(&j3);
        launch.serial = crate::parts::serial(&j3);
        // The 5 V go and come back with the Kode Dot.
        for on in [false, true] {
            j3.iter().filter_map(|p| p.smart.as_ref()).for_each(|s| s.power(on));
        }
        {
            // A new boot: nothing drives the LEDs' pins yet.
            let mut st = self.lock();
            st.outputs.clear();
            for pin in &launch.outputs {
                st.output_heard(*pin, Some(false), Some((0, 0)));
            }
        }
        // Each launch has a phone of its own, not yet connected to anything.
        *self.phone_link.lock().unwrap_or_else(PoisonError::into_inner) = (false, false);
        launch.board = match tokio::task::spawn_blocking(move || crate::parts::write_board(&j3)).await {
            Ok(Ok(board)) => Some(board),
            Ok(Err(e)) => {
                self.line(&format!("[kode-emu] J3: {e}; the Kode Dot boots with nothing plugged in"));
                None
            }
            Err(e) => return Err(e.to_string()),
        };
        // What watches the chip holds this for good.
        let heard = Arc::downgrade(self);
        // A launch given up half-way stops what it started (emu::launch).
        let mut closing = self.closing.subscribe();
        let (emu, wiring) = tokio::select! {
            launched = emu::launch(&launch, Arc::new(move |l| {
                // esp-emu tells of each piece of flash it hands over: no news to anybody.
                if l.contains("cli::run] control: read ") {
                    return;
                }
                let Some(me) = heard.upgrade() else { return };
                if crate::measure::of_heap(&l) {
                    return me.heap.lock().unwrap_or_else(PoisonError::into_inner).push(l);
                }
                me.line(&l);
            })) => launched?,
            _ = closing.wait_for(|c| *c) => return Err("kode-emu is stopping".into()),
        };
        self.lock().emu = Some(emu.clone());
        self.start_usb();
        self.spawn_chips(emu.clone(), wiring.chips);
        self.spawn_parts(emu.clone());
        let me = self.clone();
        let watched = emu.clone();
        tokio::spawn(async move {
            let rc = watched.wait().await;
            me.exited(&watched, rc);
        });
        self.set_state("running", "");
        self.lock().send_battery();
        self.spawn_ports(emu.clone());
        self.keep_saving(emu.clone());
        // What laying the table, the flash and reading its firmwares leave.
        drop(tokio::task::spawn_blocking(give_back));
        self.install_project_app(emu, flash, installed);
        Ok(())
    }

    /// The ELF of what runs: given with it, or the app's own if it is where it was built.
    async fn elf(&self) -> Option<PathBuf> {
        let given = self.firmware.lock().unwrap_or_else(PoisonError::into_inner).1.clone();
        if given.is_some() {
            return given;
        }
        let app = self.app.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        tokio::task::spawn_blocking(move || crate::crash::elf_of(&app)).await.ok()?
    }

    /// The Kode Dot turned off and on again, with @what measured of its app
    /// from its first instruction on, and all on the table back in its place.
    pub async fn measure(self: &Arc<Self>, what: Measured) -> Result<(), String> {
        let _one = self.rebuilding.lock().await;
        if self.app.lock().unwrap_or_else(PoisonError::into_inner).is_none() || self.elf().await.is_none() {
            return Err(NO_ELF.into());
        }
        self.turned(what).await;
        if let Some(t) = self.table() {
            t.asked(&json!({"reset": true}));
        }
        Ok(())
    }

    /// Off and on again, measuring @what in that boot and in no other.
    async fn turned(self: &Arc<Self>, what: Measured) {
        *self.measured.lock().unwrap_or_else(PoisonError::into_inner) = Some(what);
        let running = self.lock().running_emu().cloned();
        match running {
            Some(emu) => {
                self.lock().powering_off = true;
                self.restart(&emu).await;
            }
            None => self.power_on_from_page().await,
        }
        *self.measured.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Whether the app has run alone since the Kode Dot was turned on, and not after kodeOS.
    pub fn straight(&self) -> bool {
        self.lock().straight
    }

    /// The measuring is over: turned off, which writes what was measured, and
    /// on again as it was. One that crashed has written it, and stays so.
    pub async fn measured(self: &Arc<Self>) {
        let _one = self.rebuilding.lock().await;
        if self.is_running() {
            self.turned(Measured::default()).await;
        }
    }

    /// The memory that is counted is what the app asks for from now on.
    pub async fn memory_mark(&self) -> Result<(), String> {
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        emu.control("heap mark", PART_WAIT).await.map(drop).map_err(|e| e.to_string())
    }

    /// What it has not given back since: its bytes, its blocks, and who asked for them.
    pub async fn memory_left(&self) -> Result<(u64, u64, Vec<String>), String> {
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        let table = || self.heap.lock().unwrap_or_else(PoisonError::into_inner);
        table().clear();
        let answer = emu.control("heap diff", PART_WAIT).await.map_err(|e| e.to_string())?;
        let (bytes, blocks) = crate::measure::left(&answer).ok_or(answer)?;
        // The table comes by the console, and the answer by the control port.
        let until = std::time::Instant::now() + Duration::from_secs(1);
        while !crate::measure::whole(&table(), blocks) && std::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let places = crate::measure::places(&table());
        Ok((bytes, blocks, places))
    }

    /// A project's app into the kodeOS just booted, through its mailbox, as
    /// once it is running on the board: esp-emu starts from the factory
    /// kodeOS, so every boot (a power-on, a J3 or card change) needs it
    /// again. Booted from one where it is `installed`, that is only made sure
    /// of. `flash` is what it boots from, until it has.
    fn install_project_app(self: &Arc<Self>, emu: Arc<Emu>, flash: Option<TempDir>, installed: bool) {
        let Some(app) = self.app.lock().unwrap_or_else(PoisonError::into_inner).clone() else { return };
        let me = self.clone();
        tokio::spawn(async move {
            let one = me.installing.clone().lock_owned().await;
            let image = match std::fs::read(&app) {
                Ok(image) => image,
                Err(e) => return me.line(&format!("[kode-emu] {}: {e}", app.display())),
            };
            let _flash = flash;
            if installed {
                let on = me.app_starts(&emu, Duration::from_secs(20)).await;
                if on {
                    *me.put_in.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
                    return;
                }
                if emu.has_gone() {
                    return;
                }
                me.line("[kode-emu] the app did not start from its last install; installing it again");
                if let Some(file) = me.kept_file(&image).await {
                    let _ = std::fs::remove_file(file);
                }
            }
            // Listening before it goes in, so that nothing is missed.
            let (tx, lines) = mpsc::unbounded_channel();
            me.line_watch.lock().unwrap_or_else(PoisonError::into_inner).push(tx);
            if let Err(e) = me.install_with(one, image.clone()).await {
                {
                    let mut st = me.lock();
                    st.wrong.push(format!("{NOT_IN}{}", e.0));
                    st.join.waiting = false;
                }
                return me.line(&format!("[kode-emu] the app did not install: {}", e.0));
            }
            if let Some(file) = me.kept_file(&image).await {
                me.keep_install(&emu, lines, &image, file).await;
            }
            drop(tokio::task::spawn_blocking(give_back));
        });
    }

    /// Where the project's app, installed in the kodeOS it boots, is kept.
    /// None: a flash of its own (`--save-state`) already keeps it.
    async fn kept_file(&self, image: &[u8]) -> Option<PathBuf> {
        if self.cfg.launch.save_state {
            return None;
        }
        let kodeos = self.firmware.lock().unwrap_or_else(PoisonError::into_inner).0.clone();
        let image = image.to_vec();
        let file = tokio::task::spawn_blocking(move || {
            Some(installed::kept_at(&emu::cache_dir().join("installed"), &Mapped::open(&kodeos).ok()?, &image))
        });
        file.await.ok()?
    }

    /// The flash with the project's app already in, if that install was kept:
    /// flash.bin, in a folder for this boot alone.
    async fn kept_install(&self, launch: &Launch) -> Option<TempDir> {
        let app = self.app.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        let image = std::fs::read(app).ok()?;
        let file = self.kept_file(&image).await.filter(|f| f.exists())?;
        let kodeos = launch.firmware.clone();
        let dir = self.temp_dir("installed").ok()?;
        let laid = tokio::task::spawn_blocking(move || {
            let laid = installed::lay(&file, &Mapped::open(&kodeos).ok()?, &image, &dir.0.join("flash.bin"));
            laid.is_ok_and(|yes| yes).then_some(dir)
        });
        laid.await.ok()?
    }

    /// Where what the app saves is kept: [`crate::saved`]. None: there is no
    /// app of its own, or its whole flash is kept (`--save-state`).
    fn saved_file(&self) -> Option<PathBuf> {
        if self.cfg.launch.save_state {
            return None;
        }
        crate::saved::file(&self.app.lock().unwrap_or_else(PoisonError::into_inner).clone()?)
    }

    /// `flash`, or one of its own made from @kodeos, with what the app saved
    /// the last time in it; as it was if there is nothing.
    async fn with_saved(&self, flash: Option<TempDir>, kodeos: &std::path::Path) -> Option<TempDir> {
        let Some(file) = self.saved_file().filter(|f| f.exists()) else { return flash };
        let dir = match flash {
            Some(dir) => dir,
            None => {
                let dir = self.temp_dir("saved").ok()?;
                std::fs::copy(kodeos, dir.0.join("flash.bin")).ok()?;
                dir
            }
        };
        let (from, to) = (file.clone(), dir.0.join("flash.bin"));
        let why = match tokio::task::spawn_blocking(move || crate::saved::lay(&from, &to)).await {
            Ok(Ok(true)) => {
                self.has_saved.store(true, Ordering::Relaxed);
                return Some(dir);
            }
            Ok(Ok(false)) => "this kodeOS keeps it elsewhere".into(),
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
        };
        // Set aside, or what the app saves from now on would go over it.
        let aside = file.with_extension("saved.before");
        let _ = std::fs::rename(&file, &aside);
        self.line(&format!("[kode-emu] what the app had saved is not in ({why}): it is in {}", aside.display()));
        Some(dir)
    }

    /// What the app saves, kept every little while as @emu runs, as nobody
    /// knows how it will end.
    fn keep_saving(self: &Arc<Self>, emu: Arc<Emu>) {
        if self.saved_file().is_none() {
            return;
        }
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut said = None;
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(SAVED_EVERY) => {}
                    _ = emu.wait() => return,
                }
                let Some(me) = me.upgrade() else { return };
                let wrong = me.save(&emu).await.err();
                // It went while it was being read: what was kept before is good.
                if let Some(e) = wrong.filter(|e| said.as_ref() != Some(e) && !emu.has_gone()) {
                    eprintln!("kode-emu: what the app saves is not kept: {e}");
                    said = Some(e);
                }
            }
        });
    }

    /// What the app has saved in @emu, kept if it is not what is kept.
    async fn save(&self, emu: &Emu) -> Result<(), String> {
        let mut last = self.saving.lock().await;
        let app = self.app.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        if !app || self.cfg.launch.save_state || emu.has_gone() {
            return Ok(());
        }
        let dir = self.temp_dir("save")?;
        let mut now = vec![];
        for at in &self.places(emu, &dir).await?.saves {
            now.push((at.0, self.flash(emu, &dir, *at).await?));
        }
        if *last == now {
            return Ok(());
        }
        let file = self.saved_file().ok_or("the app cannot be read")?;
        let (what, kodeos) = (now.clone(), self.firmware.lock().unwrap_or_else(PoisonError::into_inner).0.clone());
        let done = tokio::task::spawn_blocking(move || {
            let saved = crate::saved::only_saved(what, &kodeos)?;
            match (saved.is_empty(), file.exists()) {
                (true, true) => std::fs::remove_file(&file)?,
                (true, false) => {}
                (false, _) => installed::write(&file, &saved)?,
            }
            Ok::<_, std::io::Error>(!saved.is_empty())
        });
        let has = done.await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        self.has_saved.store(has, Ordering::Relaxed);
        *last = now;
        Ok(())
    }

    /// The app as on its first day: what it saved is thrown away, and the
    /// Kode Dot starts again.
    pub async fn forget_saved(self: &Arc<Self>) -> Result<(), String> {
        let _one = self.rebuilding.lock().await;
        let file = self.saved_file().ok_or("there is no app that saves anything here")?;
        let running = self.lock().running_emu().cloned();
        {
            let mut last = self.saving.lock().await;
            if let Some(emu) = &running {
                self.lock().powering_off = true;
                emu.stop().await;
            }
            // An install made with something saved has it in as well.
            let _ = std::fs::remove_dir_all(emu::cache_dir().join("installed"));
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => last.clear(),
            }
            self.has_saved.store(false, Ordering::Relaxed);
        }
        match running {
            Some(emu) => self.restart(&emu).await,
            None => self.power_on().await?,
        }
        Ok(())
    }

    /// Part of the flash esp-emu runs.
    async fn flash(&self, emu: &Emu, dir: &TempDir, (at, len): (u32, u32)) -> Result<Vec<u8>, String> {
        let out = dir.0.join("region.bin");
        let cmd = format!("read-region 0x{at:x} 0x{len:x} {}", out.display());
        emu.control(&cmd, Duration::from_secs(30)).await.map_err(|e| format!("esp-emu's control port: {e}"))?;
        std::fs::read(&out).map_err(|e| format!("the flash esp-emu read out: {e}"))
    }

    async fn places(&self, emu: &Emu, dir: &TempDir) -> Result<Places, String> {
        let table = self.flash(emu, dir, (0x8000, 0xc00)).await?;
        Places::of(&table).ok_or_else(|| "its flash has no apps partition".into())
    }

    /// Does the bootloader go into the app within `wait`?
    async fn app_starts(&self, emu: &Emu, wait: Duration) -> bool {
        let waited = async {
            let dir = self.temp_dir("starts")?;
            let places = self.places(emu, &dir).await?;
            while !emu.has_gone() {
                let r = self.flash(emu, &dir, (places.request(), installed::REQUEST_LEN)).await?;
                if Request::read(&r, places.apps).is_some_and(|r| r.booted()) {
                    return Ok(true);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok::<_, String>(false)
        };
        tokio::time::timeout(wait, waited).await.is_ok_and(|on| on.unwrap_or(false))
    }

    /// The install kodeOS is making of `image`, kept as it ends: what is
    /// around the app as it was just before the app began, then the app.
    async fn keep_install(&self, emu: &Emu, lines: mpsc::UnboundedReceiver<String>, image: &[u8], file: PathBuf) {
        if let Err(e) = self.keep_install_in(emu, lines, image, file).await {
            eprintln!("kode-emu: this install is not kept for the next time: {e}");
        }
    }

    async fn keep_install_in(
        &self,
        emu: &Emu,
        mut lines: mpsc::UnboundedReceiver<String>,
        image: &[u8],
        file: PathBuf,
    ) -> Result<(), String> {
        let adopted = async { while lines.recv().await.is_some_and(|l| !l.contains("adopted from the mailbox")) {} };
        tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(300), adopted) => r.map_err(|_| "kodeOS did not say it took the app")?,
            _ = emu.wait() => return Ok(()),
        }
        let dir = self.temp_dir("keep")?;
        let places = self.places(emu, &dir).await?;
        let mut kept = None;
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let size = loop {
            if emu.has_gone() {
                return Ok(());
            }
            let r = self.flash(emu, &dir, (places.request(), installed::REQUEST_LEN)).await?;
            match Request::read(&r, places.apps) {
                Some(r) if r.booted() => break r.offset + r.size,
                _ if tokio::time::Instant::now() > until => return Err("the app did not start".into()),
                _ => {}
            }
            let mut around = vec![];
            for at in &places.around {
                around.push((at.0, self.flash(emu, &dir, *at).await?));
            }
            // Asked for while it was still kodeOS's, or it is not the last.
            let r = self.flash(emu, &dir, (places.request(), installed::REQUEST_LEN)).await?;
            if !Request::read(&r, places.apps).is_some_and(|r| r.booted()) {
                kept = Some(around);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let mut pieces = kept.ok_or("the app started before it could be copied")?;
        let apps = self.flash(emu, &dir, (places.apps.0, size)).await?;
        pieces
            .push(installed::apps_piece(&places, apps, image).ok_or("what kodeOS installed is not the app as built")?);
        let done = tokio::task::spawn_blocking(move || installed::keep(&file, &pieces)).await;
        done.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
    }

    /// The app `image`, already in the flash, started from the beginning:
    /// kodeOS's request to boot it given back, and a reset. False: it is not
    /// there as it was.
    async fn app_again(&self, image: &[u8]) -> Result<bool, String> {
        let _one = self.installing.clone().lock_owned().await;
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        let dir = self.temp_dir("again")?;
        let places = self.places(&emu, &dir).await?;
        let mut request = self.flash(&emu, &dir, (places.request(), installed::REQUEST_LEN)).await?;
        let Some(r) = Request::read(&request, places.apps) else { return Ok(false) };
        if self.flash(&emu, &dir, (places.apps.0 + r.offset, r.size)).await? != image {
            return Ok(false);
        }
        installed::to_boot(&mut request);
        let file = dir.0.join("request.bin");
        std::fs::write(&file, request).map_err(|e| e.to_string())?;
        let said = |e: std::io::Error| format!("esp-emu's control port: {e}");
        let write = format!("write-region 0x{:x} {}", places.request(), file.display());
        emu.control(&write, Duration::from_secs(10)).await.map_err(said)?;
        emu.reset().await.map_err(said)?;
        Ok(self.app_starts(&emu, Duration::from_secs(20)).await)
    }

    /// Whether an app is what runs, and not kodeOS.
    pub fn app_on(&self) -> bool {
        self.lock().app.is_some()
    }

    pub fn temp_dir(&self, what: &str) -> Result<TempDir, String> {
        let n = self.next_id.fetch_add(1, Ordering::SeqCst);
        TempDir::new(&format!("kode-emu-{what}-{}-{n}", std::process::id()))
    }

    /// The computer on the USB cable: once, for as long as the bridge lives.
    /// Its frames go to whichever emulator is running, and its snapshots to
    /// every page.
    fn start_usb(self: &Arc<Self>) {
        self.usb.get_or_init(|| {
            let wire_to = Arc::downgrade(self);
            let wire: crate::usbhost::Wire = Arc::new(move |t, p| {
                if let Some(me) = wire_to.upgrade() {
                    let todo = me.usb_link.lock().unwrap_or_else(PoisonError::into_inner).host_said(t, p);
                    me.usb_do(todo);
                }
            });
            let emit_to = Arc::downgrade(self);
            let emit: crate::usbhost::Emit = Arc::new(move |j| {
                if let Some(me) = emit_to.upgrade() {
                    let mut st = me.lock();
                    st.usb = Some(j.clone());
                    st.broadcast_json(j);
                }
            });
            UsbHost::start(wire, emit)
        });
    }

    /// What the USB link says to do: transfers to the running emulator,
    /// frames to the host.
    fn usb_do(&self, todo: Vec<crate::usblink::Do>) {
        for d in todo {
            match d {
                crate::usblink::Do::Transfer(t) => {
                    if let Some(emu) = self.lock().running_emu() {
                        emu.usb_transfer(&t);
                    }
                }
                crate::usblink::Do::Host(t, p) => {
                    if let Some(u) = self.usb.get() {
                        u.firmware_said(t, &p);
                    }
                }
            }
        }
    }

    /// The chips' LED, HAPTIC and POWER_OFF, and the speaker, as frames to
    /// the pages; the microphone's rate.
    fn spawn_chips(self: &Arc<Self>, emu: Arc<Emu>, mut events: mpsc::UnboundedReceiver<Out>) {
        let me = self.clone();
        tokio::spawn(async move {
            // The ends that tell are @emu's own, and this holds it: they do not close by themselves.
            let over = || async {
                emu.wait().await;
                let mut closing = me.closing.subscribe();
                let _ = tokio::time::timeout(Duration::from_secs(1), closing.wait_for(|c| *c)).await;
            };
            while let Some(o) = tokio::select! { o = events.recv() => o, _ = over() => None } {
                let current = me.lock().emu.as_ref().is_some_and(|e| Arc::ptr_eq(e, &emu));
                if !current {
                    continue;
                }
                let frame = match o {
                    Out::Chip(e @ Event::Led { ua, most_ua }) => {
                        let ms = me.sim_ms();
                        let was = me.lock().light.now(ua, most_ua, ms);
                        was.into_iter().for_each(|w| me.cfg.journal.put(w));
                        kodedot_board::page::to_page(&kodedot_board::Out::Chip(e)).expect("the page draws the LED")
                    }
                    Out::Chip(Event::Odd { chip, what }) => {
                        me.note("chip", json!({"chip": chip, "text": what}));
                        me.lock().odd.push(format!("{chip}: {what}"));
                        continue;
                    }
                    Out::Chip(e @ Event::Haptic { mv, ma, mg, ms }) => {
                        let at = me.sim_ms();
                        let was = me.lock().shake.now((mv, ma, mg, ms), at);
                        was.into_iter().for_each(|w| me.cfg.journal.put(w));
                        kodedot_board::page::to_page(&kodedot_board::Out::Chip(e)).expect("the page shakes")
                    }
                    Out::Chip(Event::Battery(b)) => {
                        let how = {
                            let mut st = me.lock();
                            st.battery.percent = b.percent;
                            st.broadcast_json(json!({"battery": battery_json(&st.battery)}));
                            st.battery_figures()
                        };
                        me.note("battery", how);
                        continue;
                    }
                    Out::Chip(Event::PowerCycle) => {
                        let me = me.clone();
                        tokio::spawn(async move { me.reset().await });
                        continue;
                    }
                    Out::Chip(Event::PowerOff) => (proto::POWER_OFF, vec![]),
                    Out::Chip(_) => continue,
                    Out::Sound(p) => (proto::PCM_OUT, p),
                    Out::Levels(l) => {
                        let ms = me.sim_ms();
                        let news = me.lock().loud.now(l, ms);
                        news.into_iter().for_each(|w| me.cfg.journal.put(w));
                        continue;
                    }
                    Out::MicRate(rate) => {
                        me.mic_rate(rate);
                        continue;
                    }
                    Out::Screen(shown) => crate::panel::frame(&shown),
                    Out::Reset => {
                        me.rebooted();
                        continue;
                    }
                    Out::Usb(p) => {
                        let todo = me.usb_link.lock().unwrap_or_else(PoisonError::into_inner).emu_said(&p);
                        me.usb_do(todo);
                        continue;
                    }
                    Out::Ir(frame) => {
                        me.ir_sent(&frame);
                        continue;
                    }
                    Out::Ble(ev) => {
                        {
                            let mut link = me.phone_link.lock().unwrap_or_else(PoisonError::into_inner);
                            match ev["ev"].as_str() {
                                Some("connected") => *link = (true, false),
                                Some("paired" | "encrypted") => link.1 = true,
                                Some("disconnected") => *link = (false, false),
                                _ => {}
                            }
                        }
                        me.ble_watch
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .retain(|w| w.send(ev.clone()).is_ok());
                        if let Some(line) = crate::ble::said(&ev) {
                            me.line(&format!("[kode-emu] {line}"));
                        }
                        me.lock().broadcast_json(json!({"ble": ev}));
                        continue;
                    }
                    Out::Pin { pin, level } => {
                        me.lock().output_heard(pin, Some(level), None);
                        me.motor_input(pin, None);
                        continue;
                    }
                    Out::Pwm { pin, at_ns, period_ns, high_ns } => {
                        let mut st = me.lock();
                        st.output_heard(pin, None, Some((period_ns, high_ns)));
                        if let Some(t) = me.table() {
                            let high_ns = if period_ns == 0 { 0 } else { high_ns };
                            st.servos_on(pin).for_each(|p| t.pulse(&p.name, at_ns, high_ns));
                        }
                        drop(st);
                        me.motor_input(pin, Some(at_ns));
                        continue;
                    }
                    Out::Near(o) => {
                        let mut st = me.lock();
                        let Some((what, line)) = st.held.heard(&o) else { continue };
                        let said = st.held.said(what);
                        st.broadcast_json(said.clone());
                        drop(st);
                        me.line(&format!("[kode-emu] {line}"));
                        me.note(what, said);
                        continue;
                    }
                    Out::FiveVolts(on) => {
                        if let Some(t) = me.table() {
                            t.power(on);
                        }
                        me.lock().j3.iter().filter_map(|p| p.smart.as_ref()).for_each(|s| s.power(on));
                        continue;
                    }
                    Out::Link(link) => {
                        if let Some((text, wrong)) = link.over() {
                            me.note("chip", json!({"chip": "CO5300", "text": text}));
                            if wrong {
                                me.lock().odd.push(format!("CO5300: {text}"));
                            }
                        }
                        continue;
                    }
                    news @ (Out::HeaderSupply(_) | Out::C5Held(_)) => {
                        let mut st = me.lock();
                        let on = match news {
                            Out::HeaderSupply(on) => on,
                            // J3 has its supply with nobody on the C5's pin, and as its firmware starts.
                            Out::C5Held(held) => match st.running_emu() {
                                Some(e) if e.has_c5() => {
                                    e.c5_held(held);
                                    true
                                }
                                _ => continue,
                            },
                            _ => continue,
                        };
                        if std::mem::replace(&mut st.header_supply, on) != on {
                            if let Some(b) = st.running_emu().and_then(|e| e.board()) {
                                let _ = b.set_header_supply(on);
                            }
                            drop(st);
                            me.line(&format!("[kode-emu] J3: its 3.3 V are {}", if on { "on" } else { "off" }));
                            let me = me.clone();
                            tokio::spawn(async move { me.feed_j3().await });
                        }
                        continue;
                    }
                    Out::Clock(ns) => {
                        let was = me.lock().light.settled(ns / 1_000_000);
                        was.into_iter().for_each(|w| me.cfg.journal.put(w));
                        if let Some(t) = me.table() {
                            t.clock(ns);
                        }
                        continue;
                    }
                };
                me.from_firmware(frame.0, frame.1);
            }
        });
    }

    /// The firmware's receiver runs at `rate`: the Mac's microphone, if a
    /// page has it on, is asked to send at it from now.
    fn mic_rate(&self, rate: u32) {
        let mut st = self.lock();
        let changed = st.mic_rate != rate;
        st.mic_rate = rate;
        if changed && st.mic.is_some() {
            st.set_mic(true);
        }
    }

    /// Why what was running crashed, by the console since it started; None, it does not say.
    fn why_crashed(&self, recent: &VecDeque<String>) -> Option<Crash> {
        let started = recent.iter().rposition(|l| crate::review::project_in(l).is_some()).unwrap_or(0);
        let lines: Vec<&str> = recent.iter().skip(started).map(String::as_str).collect();
        let own = || {
            let about = self.cfg.about.as_ref();
            let code = about.and_then(|a| a["code"].as_str()).map(PathBuf::from);
            let code = code.or_else(|| self.cfg.project.as_ref().map(|p| p.app.clone()))?;
            let of = |k: &str| {
                about.filter(|a| a["kind"] == "project").and_then(|a| a[k].as_str()).map(std::path::Path::new)
            };
            let app = of("path").zip(of("app")).and_then(|(root, app)| crate::kode_project::app_of(root, app));
            Some(crate::crash::Own::of(&code, app.as_deref()))
        };
        crate::crash::read(&lines, &own().unwrap_or_default())
    }

    /// Why the app crashed, if nobody has started it again since.
    pub fn crash(&self) -> Option<Crash> {
        self.lock().crash.clone()
    }

    /// From now on, only a new crash counts.
    pub fn crash_is_past(&self) {
        let mut st = self.lock();
        if st.crash.take().is_some() {
            st.broadcast_json(json!({"crash": null}));
        }
    }

    fn exited(&self, emu: &Arc<Emu>, rc: i32) {
        let (state, detail) = {
            let mut st = self.lock();
            if !st.emu.as_ref().is_some_and(|e| Arc::ptr_eq(e, emu)) {
                return;
            }
            st.mic = None;
            for at in Place::ALL {
                let port = st.port(at);
                (port.live, port.why, port.refused) = (None, None, false);
                port.shown().iter_mut().for_each(|s| s.in_use = false);
                st.say_port(at);
            }
            if let Some(u) = self.usb.get() {
                u.rebooted();
            }
            if st.powering_off {
                ("off", String::new())
            } else {
                let skip = st.recent.len().saturating_sub(CRASH_LINES);
                let last: Vec<&str> = st.recent.iter().skip(skip).map(String::as_str).collect();
                let last = last.join("\n");
                st.crash = self.why_crashed(&st.recent);
                let why = st.crash.as_ref().map_or(String::new(), |c| format!("{c}\n"));
                ("crashed", format!("{why}esp-emu exited with {rc}\n{last}"))
            }
        };
        self.set_state(state, &detail);
    }

    /// The chip reset, the first boot's or a later one: the screen and the
    /// panel start dark, as the board's do while it comes up - on the pages
    /// already here too - and the computer on the USB port finds the device
    /// gone. The LED stays as it is: its driver has no reset line. The Mac's microphone is the page's: it stays as it was.
    fn rebooted(&self) {
        if let Some(u) = self.usb.get() {
            u.rebooted();
        }
        let mut st = self.lock();
        st.join = st.join.rebooted();
        st.dark();
        let led = st.led.get_or_insert_with(|| vec![0; 6]).clone();
        st.broadcast(Msg::Bin(proto::encode(proto::LED, &led).into()));
        st.send_battery();
    }

    /// One frame from the board (its chips and its panel).
    pub fn from_firmware(self: &Arc<Self>, t: u8, p: Vec<u8>) {
        let mut st = self.lock();
        match t {
            proto::FB_RECT => st.apply(&p),
            proto::PANEL => st.panel = Some(p.clone()),
            proto::LED => st.led = Some(p.clone()),
            proto::POWER_OFF => {
                st.powering_off = true;
                if let Some(emu) = st.emu.clone() {
                    let me = self.clone();
                    tokio::spawn(async move {
                        let _ = me.save(&emu).await;
                        emu.stop().await;
                    });
                }
            }
            _ => {}
        }
        st.broadcast(Msg::Bin(proto::encode(t, &p).into()));
    }

    /// One console line: kept for late pages and crash reports, out of the
    /// serial port, to the terminal, to installs under way, to every page.
    pub fn line(&self, line: &str) {
        let join;
        let mut crashed = None;
        {
            let mut st = self.lock();
            if line.contains("into the mailbox") {
                st.app = None;
                if st.crash.take().is_some() {
                    st.broadcast_json(json!({"crash": null}));
                }
                st.wrong.retain(|w| !w.starts_with(NOT_IN));
            } else if let Some(name) = crate::review::project_in(line) {
                st.app = (name != crate::review::KODEOS).then_some(name);
                let app = st.app.is_some();
                st.join.runs(app);
            } else if line.trim() == "Rebooting..." && st.app.is_some() {
                // With no ELF, a crash is as on the board: the chip starts again.
                st.crash = self.why_crashed(&st.recent);
                if let Some(c) = &st.crash {
                    st.broadcast_json(json!({"crash": c.json()}));
                    crashed = Some(c.to_string());
                }
            }
            join = st.join.heard(line);
            st.recent.push_back(line.to_string());
            while st.recent.len() > CONSOLE_KEPT {
                st.recent.pop_front();
            }
            if let Some(s) = &*self.serial.lock().unwrap_or_else(PoisonError::into_inner) {
                s.write_line(line);
            }
            st.broadcast_json(json!({"console": line}));
        }
        self.note("console", json!({"text": line}));
        if let Some(why) = crashed {
            self.note("crash", json!({"why": why}));
        }
        if let Some(f) = &*self.on_line.lock().unwrap_or_else(PoisonError::into_inner) {
            f(line);
        }
        self.line_watch.lock().unwrap_or_else(PoisonError::into_inner).retain(|w| w.send(line.to_string()).is_ok());
        if join {
            // The C5's vault starts blank, as a new board's does: the person
            // joins the one network the simulator has once, as they would
            // their own. An app that asks for WiFi then gets an address, as
            // on a board that knows its network.
            self.line(&format!("[kode-emu] joining {} for you", crate::c5::SSID));
            self.console_in(&format!("wifi_join ssid=\"{}\"", crate::c5::SSID));
        }
    }

    fn set_state(&self, state: &str, detail: &str) {
        {
            let mut st = self.lock();
            st.state = state.into();
            st.detail = detail.into();
            st.broadcast_json(json!({"state": state, "detail": detail, "crash": st.crash.as_ref().map(Crash::json)}));
        }
        self.note("state", json!({"state": state, "detail": detail.lines().next()}));
        if let Some(tx) = &*self.on_state.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = tx.send((state.into(), detail.into()));
        }
    }

    // ---- the pages --------------------------------------------------------

    /// A page connecting: everything it needs to draw the device now, then
    /// whatever happens from here on. The id is for [`Bridge::leave`].
    pub fn join(&self, page: Page) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.joined.fetch_add(1, Ordering::SeqCst);
        let mut st = self.lock();
        page.put(Msg::Text(
            json!({"state": st.state, "detail": st.detail, "crash": st.crash.as_ref().map(Crash::json)}).to_string(),
        ));
        page.put(Msg::Text(json!({"battery": battery_json(&st.battery)}).to_string()));
        page.put(Msg::Text(json!({"sd": st.sd_in}).to_string()));
        page.put(Msg::Text(json!({"j3_catalogue": crate::parts::catalogue()}).to_string()));
        page.put(Msg::Text(json!({"j3": j3_json(&st.j3)}).to_string()));
        page.put(Msg::Text(st.held.said("nfc").to_string()));
        page.put(Msg::Text(st.held.said("rfid").to_string()));
        for at in Place::ALL {
            page.put(Msg::Text(json!({ at.key(): st.ports[at as usize].json() }).to_string()));
        }
        if !st.part_state.is_empty() {
            page.put(Msg::Text(json!({"part_state": st.part_state}).to_string()));
        }
        if let Some(u) = &st.usb {
            page.put(Msg::Text(u.to_string()));
        }
        for l in &st.recent {
            page.put(Msg::Text(json!({"console": l}).to_string()));
        }
        for m in st.picture() {
            page.put(m);
        }
        // Not part of the picture a page that fell behind is sent again:
        // that page never lost it, and a second MIC_START reopens its mic.
        if let Some(mic) = &st.mic {
            page.put(Msg::Bin(proto::encode(proto::MIC_START, mic).into()));
        }
        st.pages.insert(id, page);
        id
    }

    pub fn leave(&self, id: u64) {
        self.lock().pages.remove(&id);
    }

    pub fn picture(&self) -> Vec<Msg> {
        self.lock().picture()
    }

    /// Whether a request may drive this Kode Dot: browsers send Origin and
    /// ignore CORS for WebSockets, and a form may POST from any site, so
    /// without this any site open in the browser could drive the device,
    /// read it, or install an app in it.
    pub fn origin_ok(&self, origin: Option<&str>) -> bool {
        let Some(o) = origin else { return true };
        let port = self.cfg.http_port;
        o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}")
    }

    /// A frame from a page.
    pub async fn from_page(self: &Arc<Self>, t: u8, p: &[u8]) {
        let Some((lo, hi)) = from_page_len(t) else { return };
        if p.len() < lo || p.len() > hi {
            return;
        }
        if t == proto::PICTURE {
            if let Some((name, picture)) = picture_of(p) {
                self.show_picture(name, picture);
            }
            return;
        }
        // The board's own inputs, for its chips, decoded as a tab decodes them.
        let input = kodedot_board::page::input_of(t, p).map(|i| match i {
            kodedot_board::page::Input::Buttons(m) => Input::Buttons(m),
            kodedot_board::page::Input::Touch { pressed, x, y, second } => Input::Touch { pressed, x, y, second },
            kodedot_board::page::Input::Battery(b) => Input::Battery(b),
            kodedot_board::page::Input::Mic(pcm) => Input::Mic(pcm),
            kodedot_board::page::Input::Motion(m) => Input::Motion(m),
            kodedot_board::page::Input::Move(m) => Input::Move(m),
        });
        let (running, plugged) = {
            let mut st = self.lock();
            let had = st.battery.usb;
            if let Some(Input::Battery(b)) = input {
                st.battery = b;
                // A cable goes in, or out: what was in the port is out.
                if st.port(Place::UsbC).thing.as_ref().is_some_and(|(t, _)| t.what.feeds() != b.usb) {
                    *st.port(Place::UsbC) = Port::default();
                    st.say_port(Place::UsbC);
                }
                st.broadcast_json(json!({"battery": battery_json(&b)}));
            }
            if let Some(Input::Motion(m)) = input {
                st.motion = m;
            }
            (st.state == "running", st.battery.usb && !had)
        };
        if !running {
            // The bottom button is the charger's QON: pressing it powers the board on, and so does the cable.
            if plugged || matches!(input, Some(Input::Buttons(m)) if m & kodedot_chips::BTN_BOT != 0) {
                self.power_on_from_page().await;
            }
            return;
        }
        match input {
            Some(Input::Buttons(m)) => {
                self.watch_reset_combo(m);
                if self.pressed.swap(m, Ordering::SeqCst) != m {
                    self.note("buttons", json!({"down": crate::review::button_names(m)}));
                }
            }
            // Not each place of a finger that slides: where it goes down, and up.
            Some(Input::Touch { pressed, x, y, .. }) if self.finger.swap(pressed, Ordering::SeqCst) != pressed => {
                self.note("finger", json!({"down": pressed, "x": x, "y": y}));
            }
            _ => {}
        }
        let emu = self.lock().emu.clone();
        if let (Some(emu), Some(i)) = (emu, input) {
            emu.input(i);
        }
    }

    /// A boot a page asked for. If esp-emu cannot start, the page hears why
    /// as a crash it can retry, rather than losing its connection.
    async fn power_on_from_page(self: &Arc<Self>) {
        if let Err(e) = self.power_on().await {
            if *self.closing.borrow() {
                return; // given up because kode-emu is stopping: no crash
            }
            eprintln!("kode-emu: {e}");
            self.set_state("crashed", &e);
        }
    }

    fn watch_reset_combo(self: &Arc<Self>, mask: u8) {
        let held = mask & RESET_COMBO == RESET_COMBO;
        let mut st = self.lock();
        if held && st.reset_combo.is_none() {
            let me = self.clone();
            st.reset_combo = Some(tokio::spawn(async move {
                tokio::time::sleep(RESET_HOLD).await;
                me.lock().reset_combo = None;
                me.reset().await;
            }));
        } else if !held {
            if let Some(t) = st.reset_combo.take() {
                t.abort();
            }
        }
    }

    pub async fn reset(&self) {
        self.crash_is_past();
        let emu = self.lock().running_emu().cloned();
        if let Some(emu) = emu {
            if let Err(e) = emu.reset().await {
                eprintln!("kode-emu: the reset did not reach esp-emu: {e}");
            }
        }
    }

    /// The pages go to @what is over the table, "library" or "code", or back to the table.
    /// The library takes in the hand the part that @on names.
    pub fn show(&self, what: &str, on: &Value) {
        self.lock().broadcast_json(json!({"show": {what: on}}));
    }

    /// Another language has been chosen: the pages start again in it.
    pub fn speak(&self) {
        self.lock().broadcast_json(json!({"language": true}));
    }

    /// How the 3D table is, out of the page that draws it: its own figures as
    /// JSON, or a @picture of what it draws. The first page to answer; None,
    /// none did.
    pub async fn look(&self, picture: bool) -> Option<Bytes> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.looks.lock().unwrap_or_else(PoisonError::into_inner).insert(id, tx);
        // Asked again and again: a page that is still loading does not hear it, and answers as soon as it can.
        let ask = async {
            loop {
                self.lock().broadcast_json(json!({"look": {"id": id, "picture": picture}}));
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        };
        let said = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                said = rx => said,
                () = ask => unreachable!("it asks for ever"),
            }
        })
        .await;
        self.looks.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        said.ok()?.ok()
    }

    /// [`Bridge::look`]'s picture, even with no page open: a browser with no
    /// window opens it, and stays for the next one.
    pub async fn picture_of_table(self: &Arc<Self>) -> Result<Bytes, String> {
        const NONE: &str = "no page draws the 3D table, and there is no Chrome, Edge, Chromium or Brave to open one in";
        if self.page_count() > 0 {
            // One with nothing of the table in it, as when a person looks elsewhere, is none.
            if let Some(p) = self.look(true).await.filter(|p| !p.is_empty()) {
                return Ok(p);
            }
        }
        self.open_eyes().await?;
        // It loads the models first: a look asked meanwhile is asked of nobody.
        let mut why = NONE;
        for _ in 0..6 {
            match self.look(true).await {
                // From the page of before, perhaps, with the browser still loading.
                Some(p) if p.is_empty() => {
                    why = "the table was drawn empty";
                    tokio::time::sleep(Duration::from_secs(4)).await;
                }
                Some(p) => return Ok(p),
                None => {}
            }
        }
        Err(why.into())
    }

    /// The browser of [`Bridge::picture_of_table`], if it is not there yet.
    pub async fn open_eyes(&self) -> Result<(), String> {
        let mut eyes = self.eyes.lock().await;
        if eyes.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return Ok(());
        }
        *eyes = Some(crate::window::unseen(&format!("http://127.0.0.1:{}/ui/?unseen", self.cfg.http_port))?);
        Ok(())
    }

    /// Every console line from here on.
    pub fn hear(&self) -> mpsc::UnboundedReceiver<String> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.line_watch.lock().unwrap_or_else(PoisonError::into_inner).push(tx);
        rx
    }

    /// Whether it is a project whose app is not compiled yet.
    fn no_app(&self) -> bool {
        let project = self.cfg.about.as_ref().is_some_and(|a| a["kind"] == "project");
        project && self.app.lock().unwrap_or_else(PoisonError::into_inner).is_none()
    }

    /// How all of it is, to read: the Kode Dot and its app, what is on J3 and
    /// what it shows, the table ([`kode_physics::World::state`]), what is
    /// wrong, and the end of the console.
    pub async fn how(&self) -> Value {
        let mut table = match self.table() {
            Some(t) => t.state(false).await,
            None => Value::Null,
        };
        // A part by its id, as the project has it: J3 knows tt-motor as tt_motor.
        let written = |name: &str| {
            let parts = self.cfg.about.as_ref().and_then(|about| about["parts"].as_array());
            let ids = parts.into_iter().flatten().filter_map(|p| p["id"].as_str());
            ids.into_iter().find(|id| id.replace('-', "_") == name).unwrap_or(name).to_string()
        };
        let sim_ms = self.sim_ms();
        let st = self.lock();
        let mut wrong = [&st.wrong[..], &st.odd].concat();
        if self.no_app() {
            wrong.push(format!("{NO_APP}: the Kode Dot has only its own system, and nothing drives the table"));
        }
        if let Some(t) = self.table() {
            let has = |p: &str| table["servos"].get(p).is_some();
            for p in st.j3.iter().filter(|p| (crate::parts::is_servo(p) || p.smart.is_some()) && !has(&p.name)) {
                wrong.push(format!(
                    "the servo {} moves nothing: the scene has no actuator called {0} that turns a hinge",
                    p.name
                ));
            }
            for p in st.j3.iter().filter(|p| !t.drawn(&p.name)) {
                let model = crate::parts::model(p);
                wrong.push(format!(
                    "{0} is not drawn as it is: put a <site name=\"kode:{model}/{0}\"> on the body that carries it, where its shaft is",
                    p.name.replace('_', "-")
                ));
            }
            for a in t.undriven() {
                wrong.push(format!("the scene's actuator {a} is driven by no servo of the circuit"));
            }
            for (name, s) in table["servos"].as_object().into_iter().flatten() {
                if st.app.is_some() && s["sent_deg"].is_null() && s["id"].is_null() {
                    wrong.push(format!("the servo {name} has had no pulse from the app yet"));
                }
            }
        }
        if st.state == "crashed" {
            wrong.push(format!("the Kode Dot crashed: {}", st.detail.lines().next().unwrap_or("")));
        } else if let Some(c) = &st.crash {
            wrong.push(format!("the app crashed: {c}. The Kode Dot started again by itself, as a real one does"));
        }
        let parts: serde_json::Map<String, Value> = st
            .j3
            .iter()
            .map(|p| {
                let pins: serde_json::Map<String, Value> =
                    p.wires().map(|(n, g)| (n.clone(), json!(format!("IO{g}")))).collect();
                let mut shows = st.part_state.get(&p.name).map(|s| json!(s));
                // The driver's own guess at its motors, which knows no load: the table has them turn.
                let turn = table["motors"].as_object().is_some_and(|m| !m.is_empty());
                if let Some(s) = shows.as_mut().and_then(Value::as_object_mut).filter(|_| turn) {
                    s.retain(|k, _| !k.ends_with("_rpm"));
                }
                (written(&p.name), json!({"is": p.kind.id, "pins": pins, "shows": shows}))
            })
            .collect();
        for of in ["servos", "motors"] {
            if let Some(all) = table[of].as_object_mut() {
                *all = std::mem::take(all).into_iter().map(|(name, v)| (written(&name), v)).collect();
            }
        }
        let tail = st.recent.len().saturating_sub(30);
        let mut how = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "dot": st.state, "app": st.app, "sim_ms": sim_ms, "crash": st.crash.as_ref().map(Crash::json),
            "project": self.cfg.about.as_ref().map(|about| about["title"].clone()),
            "parts": parts, "table": table, "wrong": wrong,
            "console": st.recent.iter().skip(tail).collect::<Vec<_>>(),
        });
        all_of(&mut how, st.dot_figures());
        how
    }

    /// A page's answer to the look @id. False: nobody waits for it any more.
    pub fn looked(&self, id: u64, said: Bytes) -> bool {
        // Nothing to see in this one: another may have more.
        if said.is_empty() && self.page_count() > 1 {
            return true;
        }
        let waits = self.looks.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        waits.is_some_and(|tx| tx.send(said).is_ok())
    }

    /// All as it started: the last app put in, again (a reset alone goes back
    /// to kodeOS), and what is on the table back in its place.
    pub async fn again(self: &Arc<Self>) {
        self.crash_is_past();
        let image = self.put_in.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match image {
            Some(image) if self.app_again(&image).await.unwrap_or(false) => {}
            Some(image) => {
                if let Err(e) = self.install_image(image).await {
                    return self.line(&format!("[kode-emu] it did not start again: {}", e.0));
                }
            }
            None => self.reset().await,
        }
        if let Some(t) = self.table() {
            t.asked(&json!({"reset": true}));
        }
    }

    /// What an app sent through the infrared: said on the console and to
    /// every page.
    fn ir_sent(&self, sent: &crate::ir::Sent) {
        let said = sent.said();
        self.line(&format!("[kode-emu] IR out: {said}"));
        self.note("infrared", json!({"sent": said, "signal": sent.text()}));
        let mut st = self.lock();
        st.ir = (st.ir.0 + 1, Some(sent.clone()));
        st.broadcast_json(json!({"ir": {"sent": crate::ir::sent_json(sent)}}));
    }

    /// A remote pointed at the Kode Dot ([`crate::ir::asked`]): whether its
    /// receiver hears it.
    fn ir_asked(&self, ir: &Value) -> Result<bool, String> {
        let (signals, metres) = crate::ir::asked(ir)?;
        let said = signals.iter().map(|s| crate::ir::Sent::of(s).said()).collect::<Vec<_>>().join("; ");
        let heard = crate::ir::hears(&signals, metres) > 0;
        match self.lock().running_emu() {
            Some(emu) => emu.ir_play(signals, metres)?,
            None => return Err("the Kode Dot is off".into()),
        }
        let deaf = if heard { String::new() } else { format!(", which its receiver does not hear from {metres} m") };
        self.line(&format!("[kode-emu] IR in: {said}{deaf}"));
        Ok(heard)
    }

    /// Something held to one of the antennas, `nfc` or `rfid`, or taken away:
    /// every page is told.
    fn hold(&self, what: &str, j: &Value) {
        let mut st = self.lock();
        if let Err(e) = st.held.hold(what, j) {
            drop(st);
            return self.line(&format!("[kode-emu] {}: {e}", what.to_uppercase()));
        }
        if let Some(emu) = &st.emu {
            emu.input(match what {
                "nfc" => Input::Nfc(st.held.nfc.0.clone()),
                _ => Input::Rfid(st.held.rfid.0.clone()),
            });
        }
        let said = st.held.said(what);
        st.broadcast_json(said);
    }

    /// Something into the USB-C or onto the magnetic connector, out of it, or
    /// a hand on what is there.
    async fn usb_at(self: &Arc<Self>, at: Place, asked: crate::usbc::Asked) {
        use crate::usbc::{Asked, Shown};
        match asked {
            Asked::Out => self.lock().port_out(at),
            Asked::Do(act) => {
                let done = self.lock().port(at).live.as_ref().map(|p| p.act(act));
                if done.is_none() {
                    self.line(&format!("[kode-emu] {}: there is nothing in it that is on", at.name()));
                }
                return;
            }
            Asked::In(thing) => {
                let feeds = thing.what.feeds();
                let beside = at == Place::Magnet && thing.what == What::Charger;
                let off = {
                    let mut st = self.lock();
                    st.port_out(at);
                    let shown = Shown::of(&thing);
                    *st.port(at) = Port { thing: Some((thing, shown)), ..Port::default() };
                    st.say_port(at);
                    // One port: the USB-C's cable to a computer or a charger is out.
                    if feeds || at == Place::UsbC {
                        st.set_fed(at, feeds);
                    }
                    st.state == "off"
                };
                // The page's own cable is out, then: what is where is said now.
                let own = self.cabled.lock().unwrap_or_else(PoisonError::into_inner).is_none();
                if let Some(u) = self.usb.get().filter(|_| own && !beside) {
                    u.command(UsbCmd::Unplug);
                }
                if feeds && off {
                    self.power_on_from_page().await;
                }
            }
        }
        self.wire_usb().await;
    }

    /// What is in the two USB connectors reaches the P4's USB-OTG while that
    /// is on its pins and what has no supply of its own finds 5 V there:
    /// looked at as long as @emu runs.
    fn spawn_ports(self: &Arc<Self>, emu: Arc<Emu>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                if !me.lock().emu.as_ref().is_some_and(|e| Arc::ptr_eq(e, &emu)) {
                    return;
                }
                me.wire_usb().await;
                tokio::time::sleep(PORTS_POLL).await;
            }
        });
    }

    async fn wire_usb(self: &Arc<Self>) {
        let _one = self.wiring_usb.lock().await;
        let (emu, things) = {
            let st = self.lock();
            let things = st.ports.each_ref().map(|p| p.thing.as_ref().map(|(t, _)| t.clone()));
            (st.running_emu().cloned(), things)
        };
        // Only while there is something: to look stops the P4 for a millisecond.
        let otg = match &emu {
            Some(e) if things.iter().any(Option::is_some) => {
                let e = e.clone();
                tokio::task::spawn_blocking(move || e.otg_on()).await.ok().flatten()
            }
            _ => None,
        };
        let raised = emu.as_ref().and_then(|e| e.board()).is_some_and(|b| b.power().five_volts);
        let (mut gadgets, mut cable) = (vec![], None);
        for (at, thing) in Place::ALL.into_iter().zip(things) {
            let Some(thing) = thing else { continue };
            let reached = otg.is_none_or(|o| o == at);
            if thing.what == What::Computer {
                cable = reached.then_some(at);
            }
            if thing.what.feeds() {
                continue;
            }
            let name = thing.name();
            let why = if !thing.own_power && at == Place::UsbC {
                Some(format!(
                    "the {name} stays off: the Kode Dot's USB-C gives no 5 V, and it has no supply of its own"
                ))
            } else if !thing.own_power && !raised {
                Some(format!("the {name} is off: there are no 5 V there now, and it has no supply of its own"))
            } else if !reached {
                let on = if at == Place::UsbC { Place::Magnet } else { Place::UsbC };
                Some(format!("the {name} is on, and the app has its USB host on the {}'s pins", on.name()))
            } else {
                None
            };
            let mut st = self.lock();
            let port = st.port(at);
            if why.is_some() && port.live.take().is_some() {
                port.shown().iter_mut().for_each(|s| s.in_use = false);
                st.say_port(at);
            }
            let port = st.port(at);
            let new = why.is_some() && port.why != why;
            port.why.clone_from(&why);
            let there = port.live.is_some() || port.refused;
            drop(st);
            match why {
                Some(why) if new => self.line(&format!("[kode-emu] {}: {why}", at.name())),
                None if !there => gadgets.push((at, thing)),
                _ => {}
            }
        }
        let was = std::mem::replace(&mut *self.cabled.lock().unwrap_or_else(PoisonError::into_inner), cable);
        if let Some(u) = self.usb.get().filter(|_| was != cable) {
            u.command(if cable.is_some() { UsbCmd::Plug } else { UsbCmd::Unplug });
        }
        for (at, thing) in gadgets {
            if let Some(emu) = &emu {
                self.plug_in(emu, at, thing).await;
            }
        }
    }

    /// @thing, which has its supply, into the running board's port.
    async fn plug_in(self: &Arc<Self>, emu: &Arc<Emu>, at: Place, thing: crate::usbc::Thing) {
        let me = Arc::downgrade(self);
        let sink: crate::usbc::Sink = Arc::new(move |n| {
            if let Some(me) = me.upgrade() {
                me.usb_said(at, &n);
            }
        });
        let (cosim, what) = (emu.cosim.clone(), thing.what.clone());
        let done = tokio::task::spawn_blocking(move || crate::usbc::Plugged::plug(&cosim, at, &what, sink)).await;
        let done = done.unwrap_or_else(|e| Err(std::io::Error::other(e)));
        let failed = {
            let mut st = self.lock();
            // Unless it was taken out, or the board went, meanwhile.
            let same = st.emu.as_ref().is_some_and(|e| Arc::ptr_eq(e, emu));
            let port = st.port(at);
            if !same || port.thing.as_ref().is_none_or(|(t, _)| *t != thing) {
                return;
            }
            port.refused = done.is_err();
            done.map(|p| port.live = Some(p)).err()
        };
        if let Some(e) = failed {
            self.line(&format!("[kode-emu] {}: the {} did not go in: {e}", at.name(), thing.name()));
        }
    }

    /// What is in the port @at did something.
    fn usb_said(&self, at: Place, n: &kodedot_usb::gadget::News) {
        use kodedot_usb::gadget::News;
        let name = {
            let mut st = self.lock();
            let Some(shown) = st.port(at).shown() else { return };
            shown.heard(n);
            let name = shown.name;
            st.say_port(at);
            name
        };
        match n {
            News::InUse(on) => {
                let how = if *on { "in use" } else { "no longer in use" };
                self.line(&format!("[kode-emu] {}: the {name} is {how}", at.name()));
            }
            News::Serial(b) => {
                self.note("usb_serial", json!({"said": String::from_utf8_lossy(b)}));
            }
        }
    }

    /// What is plugged into J3 now. On a Kode Dot that is on, esp-emu takes
    /// the parts out and in while it runs; when it cannot (kode-emu's own
    /// parts changed, or it refuses one), the Kode Dot restarts with J3 as it
    /// now is, as one would plug a sensor in with the board off.
    async fn set_j3(self: &Arc<Self>, asked: &Value) {
        let _one = self.rebuilding.lock().await;
        let mut parts = match crate::parts::plan(asked) {
            Ok(p) => p,
            Err(e) => {
                self.line(&format!("[kode-emu] {e}"));
                return;
            }
        };
        let (old, running) = {
            let mut st = self.lock();
            if st.j3 == parts {
                return;
            }
            crate::parts::same_servos(&st.j3, &mut parts);
            let old = std::mem::replace(&mut st.j3, parts.clone());
            st.part_state.retain(|name, _| parts.iter().any(|p| &p.name == name));
            st.part_set.retain(|(name, _), _| parts.iter().any(|p| &p.name == name));
            let j = json!({"j3": j3_json(&st.j3)});
            st.broadcast_json(j);
            (old, st.running_emu().cloned())
        };
        for p in &parts {
            for (pin, g) in p.unread() {
                self.line(&format!(
                    "[kode-emu] J3: turned round, {}'s {pin} is on IO{g}, which has no analog input: Kode Emu puts nothing there",
                    p.name
                ));
            }
        }
        let Some(emu) = running else { return };
        let fed = self.j3_fed.lock().await;
        let kit = match tokio::task::spawn_blocking(crate::parts::ensure_kit).await {
            Ok(Ok(k)) => Some(k),
            _ => None,
        };
        let steps = kit.and_then(|k| {
            crate::parts::hotplug(&old, &parts, &k)?;
            let (was, is) = (crate::parts::fed(&old, *fed), crate::parts::fed(&parts, *fed));
            let mut steps = crate::parts::swaps(&was, &is, &k)?;
            if !*fed {
                steps.extend(crate::parts::grounded(&parts, true));
            }
            Some(steps)
        });
        let why = match steps {
            None => "kode-emu's own parts are wired as the board starts".to_string(),
            Some(steps) => {
                let mut failed = None;
                for step in &steps {
                    if let Err(e) = emu.control(step, PART_WAIT).await {
                        failed = Some(e.to_string());
                        break;
                    }
                }
                let (its, any, serial) = (emu.clone(), crate::parts::on_i2c(&parts), crate::parts::serial(&parts));
                let joined = tokio::task::spawn_blocking(move || its.set_j3(any, &serial)).await;
                match failed {
                    None if matches!(joined, Ok(Ok(()))) => return,
                    None => "a serial part did not join".into(),
                    Some(e) => e,
                }
            }
        };
        drop(fed);
        self.lock().powering_off = true;
        self.line(&format!("[kode-emu] J3 changed: the Kode Dot restarts with it ({why})"));
        self.restart(&emu).await;
    }

    /// J3's 3.3 V went, or came back: what lives off them goes out of esp-emu,
    /// or in again as if just plugged in, with its sliders where they were.
    async fn feed_j3(&self) {
        let mut fed = self.j3_fed.lock().await;
        let (parts, on, emu, set) = {
            let st = self.lock();
            let Some(emu) = st.running_emu().cloned() else { return };
            (st.j3.clone(), st.header_supply, emu, st.part_set.clone())
        };
        if *fed == on {
            return;
        }
        let kit = tokio::task::spawn_blocking(crate::parts::ensure_kit).await;
        let steps = kit.ok().and_then(Result::ok).and_then(|kit| {
            crate::parts::swaps(&crate::parts::fed(&parts, *fed), &crate::parts::fed(&parts, on), &kit)
        });
        let Some(mut steps) = steps else {
            return self.line("[kode-emu] J3: Kode Emu could not take their supply from its parts");
        };
        steps.extend(crate::parts::grounded(&parts, !on));
        if on {
            let back = |name: &str| parts.iter().any(|p| p.name == name && crate::parts::on_3v3(p));
            steps.extend(set.iter().filter(|((n, _), _)| back(n)).map(|((n, _), i)| format!("part {n} input {i}")));
        }
        for step in &steps {
            if let Err(e) = emu.control(step, PART_WAIT).await {
                self.line(&format!("[kode-emu] J3: {step}: {e}"));
            }
        }
        *fed = on;
        if !on {
            let mut st = self.lock();
            for p in parts.iter().filter(|p| crate::parts::on_3v3(p) && p.kind.module.is_some()) {
                st.part_state.insert(p.name.clone(), json!({}));
                st.broadcast_json(json!({"part_state": {p.name.clone(): {}}}));
                if p.kind.controls.contains(&crate::parts::Control::Screen) {
                    let dark = "00".repeat(128 * 64 / 8);
                    st.broadcast_json(json!({"part_render": {"name": p.name, "hex": dark}}));
                }
            }
        }
    }

    /// The module on J3 the other way round, or back, with all that is on it.
    async fn turn_j3(self: &Arc<Self>, turned: bool) {
        let mut j3 = j3_json(&self.lock().j3);
        for p in j3.as_array_mut().into_iter().flatten() {
            p["turned"] = json!(turned);
        }
        self.set_j3(&j3).await;
    }

    /// Run: the project's app built again, as its files now are, and the
    /// Kode Dot restarted with it (or started, if it was off). A failed build
    /// leaves the one that runs alone, and says why.
    pub async fn rebuild(self: &Arc<Self>) -> Result<(), String> {
        let _one = self.rebuilding.lock().await;
        let project = self.cfg.project.clone().ok_or("kode-emu runs no project")?;
        self.line(&format!("[kode-emu] building {} ...", project.app.display()));
        let sdk = self.cfg.sdk.clone();
        let built = tokio::task::spawn_blocking(move || crate::build::build(&project.app, sdk.as_deref()))
            .await
            .map_err(|e| e.to_string())?;
        let fw = match built {
            Ok(fw) => fw,
            Err(e) => {
                self.line(&format!("[kode-emu] the build failed: {e}"));
                return Err(e.to_string());
            }
        };
        // Into the kodeOS that runs, as an app is installed on the board:
        // kodeOS adopts it and opens it, and a reset goes back to kodeOS.
        let app = fw.app_bin.ok_or("the build made no app image")?;
        let image = std::fs::read(&app).map_err(|e| format!("{}: {e}", app.display()))?;
        *self.app.lock().unwrap_or_else(PoisonError::into_inner) = Some(app);
        self.firmware.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(fw.elf);
        self.line("[kode-emu] built: installing it into kodeOS");
        if self.lock().running_emu().is_none() {
            // Its boot installs it.
            return self.power_on().await;
        }
        self.install_image(image).await.map_err(|e| e.0)
    }

    /// An app of apps.kode.diy into this Kode Dot's kodeOS, by the road it is
    /// reached by, in the marketplace's order (crate::appinstall): the cable,
    /// else the phone, which hands kodeOS the link when it has Wi-Fi, else
    /// the bytes. What it said of the road, once kodeOS took the app.
    pub async fn install_app(self: &Arc<Self>, name: &str, url: &str) -> Result<String, String> {
        use crate::appinstall::{self as ai, Road, Said};
        let _one = self.installing.clone().lock_owned().await;
        if self.lock().running_emu().is_none() {
            return Err("the Kode Dot is off".into());
        }
        let cable = self.usb.get().is_some_and(UsbHost::serial_open);
        let phone = *self.phone_link.lock().unwrap_or_else(PoisonError::into_inner) == (true, true);
        if !cable && !phone {
            return Err("plug the cable in (Settings, Computer (USB)) or connect and pair the phone (Settings, Phone (Bluetooth))".into());
        }
        let (lines_tx, mut lines) = mpsc::unbounded_channel();
        let (ble_tx, mut ble) = mpsc::unbounded_channel();
        if phone && !cable {
            self.ble_watch.lock().unwrap_or_else(PoisonError::into_inner).push(ble_tx);
        } else {
            self.line_watch.lock().unwrap_or_else(PoisonError::into_inner).push(lines_tx);
        }
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        // The phone's console, as lines: what kodeOS notifies, put together.
        let mut heard = String::new();
        let ble_line = |ev: Value, heard: &mut String| -> Option<String> {
            if ev["ev"] == "console" {
                let bytes = (0..ev["data"].as_str()?.len() / 2)
                    .filter_map(|i| u8::from_str_radix(&ev["data"].as_str()?[2 * i..2 * i + 2], 16).ok())
                    .collect::<Vec<u8>>();
                heard.push_str(&String::from_utf8_lossy(&bytes));
            }
            let at = heard.find('\n')?;
            let line: String = heard.drain(..=at).collect();
            Some(line.trim_end().to_string())
        };
        macro_rules! next_line {
            ($wait:expr) => {
                async {
                    let deadline = tokio::time::Instant::now() + $wait;
                    loop {
                        let got = if phone && !cable {
                            if let Some(l) = ble_line(Value::Null, &mut heard) {
                                Some(l)
                            } else {
                                match tokio::time::timeout_at(deadline, ble.recv()).await {
                                    Ok(Some(ev)) => {
                                        if ev["ev"] == "error"
                                            && ev["cmd"].as_str().is_some_and(|c| c.starts_with("console"))
                                        {
                                            return Err(format!("the phone: {}", ev["what"].as_str().unwrap_or("")));
                                        }
                                        if ev["ev"] == "disconnected" {
                                            return Err("the phone was disconnected".to_string());
                                        }
                                        ble_line(ev, &mut heard)
                                    }
                                    _ => return Err("the Kode Dot did not answer".to_string()),
                                }
                            }
                        } else {
                            match tokio::time::timeout_at(deadline, lines.recv()).await {
                                Ok(Some(l)) => Some(l),
                                _ => return Err("the Kode Dot did not answer".to_string()),
                            }
                        };
                        if let Some(l) = got {
                            return Ok::<String, String>(l);
                        }
                    }
                }
            };
        }
        // Only down the road it took: bytes for the cable never go to the
        // other console when the cable comes out. False: that road is gone.
        let send = |bytes: &[u8]| -> bool {
            if phone && !cable {
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                emu.ble_command(&json!({"cmd": "console_write", "data": hex})).is_ok()
            } else {
                self.usb.get().is_some_and(|u| u.console(bytes.to_vec()))
            }
        };
        let gone =
            || if phone && !cable { "the phone went away".to_string() } else { "the cable came out".to_string() };
        let say = |s: &str| {
            self.line(&format!("[kode-emu] {name}: {s}"));
            self.lock().broadcast_json(json!({"appinstall": {"name": name, "said": s}}));
        };
        // Over the phone: its console open, and whether the Kode has Wi-Fi.
        let mut wifi = false;
        if phone && !cable {
            emu.ble_command(&json!({"cmd": "console_open"}))?;
            loop {
                let ev = tokio::time::timeout(Duration::from_secs(10), ble.recv())
                    .await
                    .map_err(|_| "the phone found no console")?;
                match ev {
                    Some(e) if e["ev"] == "console_open" => break,
                    Some(e) if e["ev"] == "error" => {
                        return Err(format!("the phone: {}", e["what"].as_str().unwrap_or("")))
                    }
                    Some(_) => {}
                    None => return Err("the phone went away".into()),
                }
            }
            if !send(b"wifi_info\n") {
                return Err(gone());
            }
            let t0 = tokio::time::Instant::now();
            while t0.elapsed() < Duration::from_secs(8) {
                let Ok(l) = next_line!(Duration::from_secs(8)).await else { break };
                if let Some(up) = ai::wifi_up(&l) {
                    wifi = up;
                    break;
                }
            }
        }
        let road = ai::road(cable, phone, wifi, url).ok_or("no road to the Kode Dot")?;
        say(&format!("installing {}", road.said()));
        if road == Road::BluetoothLink {
            if !send(format!("{}\n", ai::url_line(url).unwrap_or_default()).as_bytes()) {
                return Err(gone());
            }
            loop {
                match ai::said(&next_line!(Duration::from_secs(15)).await?) {
                    Some(Said::Ok) => break,
                    Some(Said::Err(e)) => return Err(format!("kodeOS refused it: {e}")),
                    _ => {}
                }
            }
            say("kodeOS took the link: it downloads the app over its Wi-Fi and opens it");
            return Ok("sent by Bluetooth: kodeOS is downloading it over its Wi-Fi and opens it once it has it".into());
        }
        // The bytes: the image from the CDN, then streamed in.
        let fetch = url.to_string();
        let image = tokio::task::spawn_blocking(move || {
            std::process::Command::new("curl")
                .args(["-fsSL", "--connect-timeout", "15", "--max-time", "300", &fetch])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| o.stdout)
        })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("could not download the app")?;
        if !send(format!("{}\n", ai::terminal_line(image.len(), crate::install::crc32(&image))).as_bytes()) {
            return Err(gone());
        }
        loop {
            match ai::said(&next_line!(Duration::from_secs(15)).await?) {
                Some(Said::Ready) => break,
                Some(Said::Err(e)) => return Err(format!("kodeOS refused it: {e}")),
                _ => {}
            }
        }
        let chunks: Vec<&[u8]> = image.chunks(ai::CHUNK).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            if !send(chunk) {
                return Err(gone());
            }
            self.lock().broadcast_json(
                json!({"appinstall": {"name": name, "done": i * ai::CHUNK + chunk.len(), "of": image.len()}}),
            );
            if i + 1 < chunks.len() {
                loop {
                    match ai::said(&next_line!(Duration::from_secs(30)).await?) {
                        Some(Said::Ack) => break,
                        Some(Said::Err(e)) => return Err(format!("kodeOS stopped it: {e}")),
                        _ => {}
                    }
                }
            }
        }
        loop {
            match ai::said(&next_line!(Duration::from_secs(120)).await?) {
                Some(Said::Ok) => break,
                Some(Said::Err(e)) => return Err(format!("kodeOS refused it: {e}")),
                _ => {}
            }
        }
        say("installed: kodeOS opens it");
        Ok(format!("installed {}: kodeOS opens it", road.said()))
    }

    /// A message to every page.
    /// An AI's `kode-emu mcp` (its process, @from) says that it is there, and what it does.
    pub fn ai(&self, from: u64, said: Value) {
        self.ais.lock().unwrap_or_else(PoisonError::into_inner).insert(from, (std::time::Instant::now(), said));
        self.broadcast(json!({"ais": self.ais()}));
    }

    /// The AIs that are connected: one that says nothing for a while is gone.
    pub fn ais(&self) -> Value {
        let mut ais = self.ais.lock().unwrap_or_else(PoisonError::into_inner);
        ais.retain(|_, (at, _)| at.elapsed() < crate::agent::AI_GONE);
        let mut all: Vec<(&u64, &Value)> = ais.iter().map(|(p, (_, said))| (p, said)).collect();
        all.sort_by_key(|(p, _)| **p);
        all.into_iter().map(|(_, said)| said.clone()).collect()
    }

    pub fn broadcast(&self, j: Value) {
        self.lock().broadcast_json(j);
    }

    /// A person's hand on one of J3's parts: `part NAME input KIND`.
    /// A picture for the camera part @name: written beside kode-emu's other
    /// files and shown to it on esp-emu's control port (`part NAME video
    /// FILE`), one at a time.
    fn show_picture(&self, name: &str, picture: &[u8]) {
        let is_camera =
            self.lock().j3.iter().any(|p| p.name == name && p.kind.controls.contains(&crate::parts::Control::Webcam));
        let Some(emu) = self.lock().running_emu().cloned() else { return };
        if !is_camera || self.picturing.swap(true, Ordering::AcqRel) {
            return;
        }
        let busy = self.picturing.clone();
        let dir = std::env::temp_dir();
        let path = dir.join(format!("kode-emu-{}-{name}.jpg", std::process::id()));
        let tmp = dir.join(format!("kode-emu-{}-{name}.jpg.new", std::process::id()));
        let (name, picture) = (name.to_string(), picture.to_vec());
        tokio::spawn(async move {
            // Renamed into place: esp-emu never reads half a picture.
            let written =
                tokio::fs::write(&tmp, &picture).await.is_ok() && tokio::fs::rename(&tmp, &path).await.is_ok();
            if written {
                let _ = emu.control(&format!("part {name} video {}", path.display()), PART_WAIT).await;
            }
            busy.store(false, Ordering::Release);
        });
    }

    /// The names of J3's parts.
    pub fn part_names(&self) -> Vec<String> {
        self.lock().j3.iter().map(|p| p.name.clone()).collect()
    }

    /// What the part @name shows, once it has shown something.
    pub fn part_shows(&self, name: &str) -> Option<Value> {
        self.lock().part_state.get(name).cloned()
    }

    async fn part_input(&self, name: &str, input: &str) {
        if let Err(e) = self.part_do(name, input).await {
            self.line(&format!("[kode-emu] J3: {name}: {e}"));
        }
    }

    pub async fn part_do(&self, name: &str, input: &str) -> Result<(), String> {
        let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_graphic());
        if !ok(name) || !ok(input) {
            return Err("not an interaction".into());
        }
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        // esp-emu has it with no hyphens: servo-door is servo_door.
        let name = name.replace('-', "_");
        self.note("part", json!({"part": name, "input": input}));
        let fed = self.j3_fed.lock().await;
        {
            let mut st = self.lock();
            if let Some((quantity, _)) = input.strip_prefix("set:").and_then(|s| s.split_once('=')) {
                st.part_set.insert((name.clone(), quantity.to_string()), input.to_string());
            }
            if !*fed && st.j3.iter().any(|p| p.name == name && crate::parts::on_3v3(p)) {
                return Ok(()); // it has no supply: it is there when it comes back
            }
        }
        emu.control(&format!("part {name} input {input}"), PART_WAIT).await.map(|_| ()).map_err(|e| e.to_string())
    }

    /// What J3's parts show, and what those that draw draw, to the pages,
    /// as it changes, for as long as @emu runs.
    fn spawn_parts(self: &Arc<Self>, emu: Arc<Emu>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(PART_POLL).await;
                // J3 as it is now: parts come and go while the Kode Dot runs.
                // kode-emu's own show what it reads off their pins (output_heard).
                let parts: Vec<_> = {
                    let st = me.lock();
                    if !st.emu.as_ref().is_some_and(|e| Arc::ptr_eq(e, &emu)) {
                        return;
                    }
                    let there = |p: &&crate::parts::Plugged| {
                        p.kind.module.is_some() && (st.header_supply || !crate::parts::on_3v3(p))
                    };
                    st.j3.iter().filter(there).cloned().collect()
                };
                for p in &parts {
                    if let Ok(a) = emu.control(&format!("part {} state", p.name), PART_WAIT).await {
                        let shown = json!(crate::parts::state_of(&a).unwrap_or_default());
                        let mut st = me.lock();
                        if st.part_state.get(&p.name) != Some(&shown) {
                            st.part_state.insert(p.name.clone(), shown.clone());
                            st.broadcast_json(json!({"part_state": {p.name.clone(): shown}}));
                        }
                    }
                    if p.kind.controls.contains(&crate::parts::Control::Screen) {
                        if let Ok(a) = emu.control(&format!("part {} render", p.name), PART_WAIT).await {
                            let hex = a.trim().strip_prefix("ok").unwrap_or("").trim();
                            if !hex.is_empty() {
                                me.lock().broadcast_json(json!({"part_render": {"name": p.name, "hex": hex}}));
                            }
                        }
                    }
                }
            }
        });
    }

    /// A JSON message from a page.
    pub async fn from_page_json(self: &Arc<Self>, j: &Value) {
        if let Some(asked) = j.get("j3") {
            self.set_j3(asked).await;
        }
        if let Some(turned) = j.get("turned").and_then(Value::as_bool) {
            self.turn_j3(turned).await;
        }
        if let Some(p) = j.get("part") {
            let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            self.part_input(&s("name"), &s("input")).await;
        }
        if let Some(said) = j.get("log") {
            self.cfg.journal.page_says(said.clone(), self.sim_time_ns().unwrap_or(0) / 1_000_000);
        }
        if let (Some(t), Some(asked)) = (self.table(), j.get("table")) {
            t.asked(asked);
        }
        if let Some(c) = j.get("ble") {
            let sent = match self.lock().running_emu() {
                Some(emu) => emu.ble_command(c),
                None => Err("the Kode Dot is off".into()),
            };
            if let Err(e) = sent {
                self.line(&format!("[kode-emu] BLE: {e}"));
            }
        }
        for what in ["nfc", "rfid"] {
            if let Some(held) = j.get(what) {
                self.hold(what, held);
            }
        }
        if let Some(ir) = j.get("ir") {
            let came = match self.ir_asked(ir) {
                Ok(heard) => json!({"heard": heard}),
                Err(e) => {
                    self.line(&format!("[kode-emu] IR in: {e}"));
                    json!({"wrong": e})
                }
            };
            self.lock().broadcast_json(json!({"ir": {"came": came}}));
        }
        if let Some(sd) = j.get("sd") {
            self.set_card_in(truthy(sd)).await;
        }
        if let Some(on) = j.get("mic") {
            let mut st = self.lock();
            let on = truthy(on) && st.state == "running";
            st.set_mic(on);
        }
        for at in Place::ALL {
            match j.get(at.key()).map(crate::usbc::Asked::from_json) {
                Some(Ok(asked)) => self.usb_at(at, asked).await,
                Some(Err(e)) => self.line(&format!("[kode-emu] {}: {e}", at.name())),
                None => {}
            }
        }
        if let Some(pins) = j.get("fingers") {
            match (crate::touch_pads::channels(pins), self.lock().running_emu()) {
                (Ok(channels), Some(emu)) => emu.fingers(channels),
                (Ok(_), None) => {}
                (Err(e), _) => self.line(&format!("[kode-emu] fingers: {e}")),
            }
        }
        if let Some(c) = j.get("usb").and_then(UsbCmd::from_json) {
            if matches!(c, UsbCmd::Plug) {
                // This cable reaches the USB-OTG wherever the app has it.
                *self.cabled.lock().unwrap_or_else(PoisonError::into_inner) = None;
                let mut st = self.lock();
                for at in Place::ALL {
                    if st.port(at).thing.as_ref().is_some_and(|(t, _)| t.what != What::Charger) {
                        let feeds = st.battery.usb;
                        st.port_out(at);
                        st.set_fed(Place::UsbC, feeds);
                    }
                }
            }
            if let Some(u) = self.usb.get() {
                u.command(c);
            }
        }
        if let Some(v) = j.get("console_in") {
            let line = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            self.console_in(&line);
        }
        match j.get("power").and_then(Value::as_str) {
            Some("on") => self.power_on_from_page().await,
            Some("reset") => self.reset().await,
            Some("again") => {
                // Its page can go on asking meanwhile.
                let me = self.clone();
                tokio::spawn(async move { me.again().await });
            }
            _ => {}
        }
    }

    /// The card into the slot or out of it, while the Kode Dot runs as when
    /// it is off: esp-emu's `sd insert` and `sd eject`. If it refuses, the
    /// Kode Dot restarts with the slot as it now is.
    async fn set_card_in(self: &Arc<Self>, sd_in: bool) {
        let _one = self.rebuilding.lock().await;
        let (card, running) = {
            let mut st = self.lock();
            if st.card.is_none() || st.sd_in == sd_in {
                return;
            }
            st.sd_in = sd_in;
            let j = json!({"sd": sd_in});
            st.broadcast_json(j);
            (self.cfg.sd.clone(), st.running_emu().cloned())
        };
        let Some(emu) = running else { return };
        let Err(e) = emu.put_card(card.as_deref().filter(|_| sd_in)).await else { return };
        self.lock().powering_off = true;
        self.line(&format!(
            "[kode-emu] the card {}: the Kode Dot restarts with it ({e})",
            if sd_in { "goes in" } else { "comes out" }
        ));
        self.restart(&emu).await;
    }

    /// @emu stopped and the Kode Dot booted again, with the board as it now
    /// is. Its watcher may not have heard it go yet: it is told here, or
    /// power_on would find it still running and boot nothing.
    async fn restart(self: &Arc<Self>, emu: &Arc<Emu>) {
        let _ = self.save(emu).await;
        emu.stop().await;
        self.exited(emu, 0);
        if let Err(e) = self.power_on().await {
            self.line(&format!("[kode-emu] the Kode Dot did not come back: {e}"));
        }
    }

    /// A line typed at the console (the page's, the terminal's).
    pub fn console_in(&self, line: &str) {
        let mut data = line.as_bytes().to_vec();
        data.push(b'\n');
        self.console_bytes(&data);
    }

    /// Console input, any bytes: through the device's USB serial port when
    /// it has one open (kodeOS's dock console), as a computer on its cable
    /// would type into it, else through the USB-Serial/JTAG.
    pub fn console_bytes(&self, data: &[u8]) {
        if self.usb.get().is_some_and(|u| u.console(data.to_vec())) {
            return;
        }
        if let Some(emu) = self.lock().running_emu() {
            emu.console_bytes(data);
        }
    }

    // ---- the serial port and the card ----------------------------------------

    pub fn open_serial(self: &Arc<Self>) -> std::io::Result<()> {
        let s = Arc::new(Serial::open()?);
        *self.serial.lock().unwrap_or_else(PoisonError::into_inner) = Some(s.clone());
        let flushing = s.clone();
        tokio::spawn(async move { flushing.flush().await });
        let me = self.clone();
        tokio::spawn(async move {
            while let Ok(data) = s.read().await {
                me.console_bytes(&data);
            }
        });
        Ok(())
    }

    pub fn open_card(&self) -> std::io::Result<()> {
        if let Some(path) = &self.cfg.sd {
            self.lock().card = Some(Card::open(path)?);
        }
        Ok(())
    }

    // ---- installs ------------------------------------------------------------

    /// The one install, unless one is under way (the page's upload then
    /// refuses a second): hand it to [`Bridge::install_with`] or
    /// [`Bridge::mailbox`], whose work holds it until it ends.
    pub fn try_installing(&self) -> Option<Installing> {
        self.installing.clone().try_lock_owned().ok()
    }

    /// Is it running, so an app can go in?
    /// How many pages have it open.
    pub fn page_count(&self) -> usize {
        self.lock().pages.len()
    }

    /// Whether any page ever opened it.
    pub fn ever_joined(&self) -> bool {
        self.joined.load(Ordering::SeqCst) > 0
    }

    pub fn is_running(&self) -> bool {
        self.lock().running_emu().is_some()
    }

    /// The state ("off", "running", "crashed") and its detail.
    pub fn state(&self) -> (String, String) {
        let st = self.lock();
        (st.state.clone(), st.detail.clone())
    }

    /// The console lines the serial port dropped, nobody reading it.
    pub fn serial_dropped(&self) -> u64 {
        self.serial.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |s| s.dropped())
    }

    /// The emulated time of the Kode Dot running now, in ns since its chip's
    /// last reset: what a review's holds and waits are measured in.
    pub fn sim_time_ns(&self) -> Option<u64> {
        self.lock().running_emu().map(|e| e.now_ns())
    }

    /// The screen as it is now: a byte of red, green and blue a pixel, W x H.
    pub fn framebuffer(&self) -> Vec<u8> {
        self.lock().fb.clone()
    }

    /// Install `image` in the kodeOS running here, through the mailbox:
    /// app_pending, then a reset, and kodeOS adopts it as it boots. Waits
    /// for an install under way to end first.
    pub async fn install_image(self: &Arc<Self>, image: Vec<u8>) -> Result<(), InstallError> {
        let one = self.installing.clone().lock_owned().await;
        self.install_with(one, image).await
    }

    /// [`Bridge::install_image`], and the install kept as @file once it is done.
    pub async fn install_kept(self: &Arc<Self>, image: Vec<u8>, file: PathBuf) -> Result<(), InstallError> {
        let emu = self.lock().running_emu().cloned().ok_or(InstallError("the Kode Dot is off".into()))?;
        let (tx, lines) = mpsc::unbounded_channel();
        self.line_watch.lock().unwrap_or_else(PoisonError::into_inner).push(tx);
        self.install_image(image.clone()).await?;
        let me = self.clone();
        tokio::spawn(async move { me.keep_install(&emu, lines, &image, file).await });
        Ok(())
    }

    /// [`Bridge::install_image`], holding the install `one` already. The
    /// console is not the way in: esp-emu's USB-Serial/JTAG drops what a
    /// stream sends faster than the chip takes it (esp-emulator#86).
    pub async fn install_with(self: &Arc<Self>, one: Installing, image: Vec<u8>) -> Result<(), InstallError> {
        self.mailbox(one, image).await.map(|_| ()).map_err(InstallError)
    }

    /// Put `image` in the mailbox and reset the chip, as an Arduino or
    /// esptool upload does on the board: the app goes into app_pending
    /// (found in the partition table at 0x8000) of the flash esp-emu is
    /// running, through its `--control-tcp` (`read-region`,
    /// `write-region`, `reset`), and kodeOS adopts it as it boots. Whatever
    /// is running, no console needed. The flash's offset it went to. The
    /// work goes on, holding the install `one`, if whoever awaits this goes
    /// first: a mailbox written and never reset into is no use.
    pub async fn mailbox(self: &Arc<Self>, one: Installing, image: Vec<u8>) -> Result<u32, String> {
        let emu = self.lock().running_emu().cloned().ok_or("the Kode Dot is off")?;
        let dir = self.temp_dir("mailbox")?;
        let me = self.clone();
        let work = tokio::spawn(async move {
            let _one = one;
            let at = me.to_mailbox(&emu, &image, &dir.0).await?;
            *me.put_in.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
            Ok(at)
        });
        work.await.unwrap_or_else(|e| Err(format!("the mailbox upload stopped: {e}")))
    }

    /// One command at a time, each answer checked before the next: the
    /// chip is reset only into a mailbox that took the app.
    async fn to_mailbox(&self, emu: &Emu, image: &[u8], dir: &std::path::Path) -> Result<u32, String> {
        let said = |e: std::io::Error| format!("esp-emu's control port: {e}");
        let table = dir.join("partition-table.bin");
        emu.control(&format!("read-region 0x8000 0xc00 {}", table.display()), Duration::from_secs(10))
            .await
            .map_err(said)?;
        let t = std::fs::read(&table).map_err(|e| format!("the partition table esp-emu read out: {e}"))?;
        let at = install::mailbox_slot(&t, image.len())?;
        let app = dir.join("app.bin");
        std::fs::write(&app, image).map_err(|e| format!("could not write {}: {e}", app.display()))?;
        self.line(&format!("[kode-emu] {} bytes into the mailbox (app_pending, 0x{at:x}); resetting", image.len()));
        emu.control(&format!("write-region 0x{at:x} {}", app.display()), Duration::from_secs(60))
            .await
            .map_err(said)?;
        emu.reset().await.map_err(said)?;
        Ok(at)
    }

    // ---- lifetime ----------------------------------------------------------

    /// Boot: the serial port, the card and the emulator.
    pub async fn start(self: &Arc<Self>) -> Result<(), String> {
        self.open_serial().map_err(|e| format!("could not open a serial port for the console: {e}"))?;
        self.open_card()
            .map_err(|e| format!("could not open the card image {}: {e}", self.cfg.sd.as_ref().unwrap().display()))?;
        self.power_on().await
    }

    /// Boot with no serial port: a Kode Dot nobody reaches but its owner
    /// (a review).
    pub async fn start_headless(self: &Arc<Self>) -> Result<(), String> {
        self.open_card()
            .map_err(|e| format!("could not open the card image {}: {e}", self.cfg.sd.as_ref().unwrap().display()))?;
        self.power_on().await
    }

    /// Stop it for good: a boot under way (a page's) given up and waited
    /// for, then whatever is running stopped.
    pub async fn close(&self) {
        self.closing.send_replace(true);
        let _no_boot = self.powering.lock().await;
        let emu = {
            let mut st = self.lock();
            st.pages.clear();
            st.powering_off = true;
            if let Some(t) = st.reset_combo.take() {
                t.abort();
            }
            st.emu.clone()
        };
        if let Some(emu) = emu {
            let _ = self.save(&emu).await;
            emu.stop().await;
            // What looks at it goes on, and holds all of this, for as long as it is here.
            self.lock().emu = None;
        }
        if let Some(mut eyes) = self.eyes.lock().await.take() {
            let _ = eyes.kill().await;
            let _ = std::fs::remove_dir_all(crate::window::unseen_profile());
        }
        self.serial.lock().unwrap_or_else(PoisonError::into_inner).take();
        self.lock().card = None;
    }
}

/// The one install under way: see [`Bridge::try_installing`].
pub type Installing = tokio::sync::OwnedMutexGuard<()>;

/// A folder of the system's temporary one, gone with whatever is in it once
/// this is dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    fn new(name: &str) -> Result<TempDir, String> {
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// JSON's truthiness as Python's bool() has it, for the page's switch.
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kodedot_board::page::motion_of;

    #[test]
    fn the_led_is_told_once_it_settles_and_its_most_is_what_lasted() {
        let mut led = Light::default();
        // 24 mA for a millisecond, on its way to green: neither told nor its most.
        assert_eq!(led.now([24_000, 0, 0], 24_000, 100), None);
        assert_eq!(led.now([0, 5_000, 0], 5_000, 101), None);
        assert_eq!(led.settled(103), None, "too soon");
        let said = led.settled(110).unwrap();
        assert_eq!(
            (said["ms"].as_u64(), said["green_mA"].as_f64(), said["is"].as_str()),
            (Some(101), Some(5.0), Some("led"))
        );
        assert_eq!(led.settled(200), None, "once");
        led.now([0; 3], 0, 300);
        led.settled(310);
        let how = led.figures();
        assert_eq!((how["on"].as_bool(), how["most_mA"].as_f64()), (Some(false), Some(5.0)));
    }

    #[test]
    fn the_buzzes_are_counted_and_each_is_told_once_over() {
        let mut m = Shake::default();
        assert_eq!(m.now((1500, 69, 200, 21), 100), None);
        assert_eq!(m.now((2000, 92, 400, 40), 120), None);
        let said = m.now((0, 0, 300, 0), 141).unwrap();
        assert_eq!(said, json!({"is": "haptic", "ms": 141, "lasted_ms": 40, "most_V": 2.0, "most_g": 0.4}),);
        assert_eq!(m.now((0, 0, 0, 0), 300), None);
        m.now((1000, 46, 100, 21), 400);
        assert!(m.now((1000, 46, 200, 9), 430).is_some(), "driven again at once");
        let how = m.figures();
        assert_eq!(
            (how["buzzes"].as_u64(), how["most_V"].as_f64(), how["on"].as_bool()),
            (Some(3), Some(2.0), Some(true))
        );
    }

    #[test]
    fn the_sound_is_told_as_it_changes_and_its_most_is_kept() {
        let mut loud = Loud::default();
        let at =
            |db: f64| Levels { speaker_db: Some(db), speaker_mw: 352.0 * 10f64.powf(db / 10.0), ..Default::default() };
        let said = loud.now(at(-10.0), 100).unwrap();
        assert_eq!((said["speaker"]["level_dB"].as_f64(), said["speaker"]["mW"].as_f64()), (Some(-10.0), Some(35.2)));
        assert_eq!(loud.now(at(-12.0), 200), None, "near what it was");
        assert!(loud.now(Levels::default(), 300).is_some(), "silent");
        let how = loud.speaker();
        assert_eq!(
            (how["on"].as_bool(), how["mW"].as_f64(), how["most_mW"].as_f64()),
            (Some(false), Some(0.0), Some(35.2))
        );
        assert!(loud.now(Levels { listens: true, ..Default::default() }, 400).is_some());
        assert_eq!(loud.microphone(), json!({"on": true, "level_dB": null}));
    }

    #[test]
    fn a_c5_with_an_empty_vault_is_joined_to_the_simulator_s_network() {
        let blank =
            "!N 3741 kaos.radio C5: KODE services v3, 0 networks, 0 BLE keys, identity 0x00; heap 114016 B free";
        // kodeOS with its WiFi off: nothing searches, so join at once.
        let mut j = AutoJoin::default();
        assert!(j.heard(blank));
        assert!(!j.heard("!N 3741 kaos.radio C5: KODE services v3, 1 networks, 0 BLE keys, identity 0x00"));
        assert!(!j.heard("[kode-emu] joining kode-emu for you"));
        // An app that brought WiFi up: kodeOS searches for a network it
        // knows, and a join during that is refused as busy. After it, then.
        let mut j = AutoJoin::default();
        assert!(!j.heard("!I 13456 kaos.radio looking for a network we know"));
        assert!(!j.heard(blank), "kodeOS is searching");
        assert!(j.heard("!N 25186 kaos.radio none of the 0 remembered networks in range would let us on"));
        assert!(!j.heard("!N 25186 kaos.radio none of the 0 remembered networks in range would let us on"), "once");
    }

    #[test]
    fn a_projects_app_is_joined_and_not_its_install() {
        let blank = "!N 2829 kaos.radio C5: KODE services v3, 0 networks, 0 BLE keys, identity 0x00";
        let mut j = AutoJoin { waiting: true, ..AutoJoin::default() };
        assert!(!j.heard(blank), "kodeOS, installing it");
        assert!(!j.heard("!I 661 kaos.net network services up (offline until there is an address)"));
        let mut j = j.rebooted();
        j.runs(true);
        assert!(!j.heard("!N 313 kode network 1 (Dec 29 2026 22:01:15, ESP-IDF v6.1), an app"));
        assert!(j.heard("!I 316 kaos.net network services up (offline until there is an address)"));
        assert!(!j.heard(blank), "asked for already");
        assert!(!j.heard("!N 4245 kaos.radio joined 'kode-emu' as 192.168.4.2"));
        // Started again, it is still that app; kodeOS's own boot is not.
        let mut j = j.rebooted();
        j.runs(true);
        assert!(j.heard("!I 316 kaos.net network services up (offline until there is an address)"));
        let mut j = j.rebooted();
        j.runs(false);
        assert!(!j.heard("!I 661 kaos.net network services up (offline until there is an address)"));
        // It did not go in: kodeOS stays, and gets the join it was owed.
        let mut j = AutoJoin { waiting: true, ..AutoJoin::default() };
        assert!(!j.heard(blank));
        j.waiting = false;
        assert!(j.heard("[kode-emu] the app did not install: no"));
        assert!(!j.heard("!I 9000 kode.app x"));
    }

    #[test]
    fn a_join_that_the_apps_own_asking_takes_the_place_of_is_asked_for_again() {
        let mut j = AutoJoin { app: true, ..AutoJoin::default() };
        assert!(j.heard("!I 621 kaos.net network services up (offline until there is an address)"));
        assert!(!j.heard(">|wifi=idle ssid=- ip=0.0.0.0 rssi=0 en=1"));
        assert!(j.heard(">err code=5 msg=dropped"));
        assert!(!j.heard(">err code=5 msg=dropped"), "once");
    }

    #[test]
    fn a_link_that_kodeos_s_own_round_drops_is_joined_once_more() {
        let blank = "!N 2829 kaos.radio C5: KODE services v3, 0 networks, 0 BLE keys, identity 0x00";
        let joined = "!N 4017 kaos.radio joined 'kode-emu' as 192.168.4.2";
        let round = "!I 4022 kaos.radio looking for a network we know";
        let none = "!N 10182 kaos.radio none of the 1 remembered networks in range would let us on";
        // The console of #47.
        let mut j = AutoJoin::default();
        assert!(j.heard(blank));
        for l in [
            joined,
            "!N 4019 kaos.radio 'kode-emu' saved in the C5's vault",
            round,
            "!W 5336 kdrv.wifi 'kode-emu' refused us (not found, or out of range, reason 201)",
        ] {
            assert!(!j.heard(l), "{l}");
        }
        assert!(j.heard(none), "the round is over: join again");
        for l in [
            "!N 10900 kaos.radio joined 'kode-emu' as 192.168.4.2",
            "!I 10905 kaos.radio looking for a network we know",
            "!N 16000 kaos.radio none of the 1 remembered networks in range would let us on",
        ] {
            assert!(!j.heard(l), "once: {l}");
        }
        // The round got it back on its own.
        let mut j = AutoJoin::default();
        assert!(j.heard(blank));
        assert!(!j.heard(joined) && !j.heard(round));
        assert!(!j.heard("!N 5000 kaos.radio joined 'kode-emu' as 192.168.4.2"));
        // A search much later is not that round.
        let mut j = AutoJoin::default();
        assert!(j.heard(blank));
        assert!(!j.heard(joined));
        assert!(!j.heard("!I 90000 kaos.radio looking for a network we know"));
        assert!(!j.heard(none));
    }

    #[test]
    fn the_join_waits_for_a_transfer_under_way_to_end() {
        let c5_blank = "!N 3741 kaos.radio C5: KODE services v3, 0 networks, 0 BLE keys, identity 0x00";
        let mut j = AutoJoin::default();
        assert!(j.heard(c5_blank), "nothing under way: join now");
        let mut j = AutoJoin::default();
        assert!(!j.heard(">|ready chunk=4096"));
        assert!(!j.heard(c5_blank), "a file_put's raw bytes are on the console");
        assert!(!j.heard(">|ack"));
        assert!(j.heard(">ok"), "the transfer over: join now");
        assert!(!j.heard(">ok"), "once");
        let mut j = AutoJoin::default();
        j.heard(">|ready chunk=4096");
        j.heard(c5_blank);
        assert!(j.heard(">err code=5 msg=file_put"));
    }

    /// Whatever the queue has now, and how many times it said the page
    /// was owed the picture; None if it ended (the page was let go).
    async fn take_all(q: &mut PageQueue) -> Option<(Vec<Msg>, usize)> {
        let mut got = vec![];
        let mut owed = 0;
        loop {
            match tokio::time::timeout(Duration::from_millis(50), q.next()).await {
                Ok(Some((m, caught_up))) => {
                    owed += caught_up as usize;
                    got.push(m);
                }
                Ok(None) => return None,
                Err(_) => return Some((got, owed)),
            }
        }
    }

    fn screen_of(bytes: usize) -> Msg {
        Msg::Bin(proto::encode(proto::FB_RECT, &vec![0; bytes - proto::HEADER]).into())
    }

    #[tokio::test]
    async fn a_page_that_falls_behind_loses_only_screen_and_sound_and_is_owed_the_picture() {
        // Bounded in bytes: whole screens, 617 KB each, as many as fit.
        let screen = screen_of(proto::HEADER + 8 + W * H * 3);
        let fit = MEDIA_BYTES / (proto::HEADER + 8 + W * H * 3);
        let (page, mut q) = Page::new();
        for _ in 0..fit + 10 {
            page.put(screen.clone());
        }
        page.put(Msg::Text("{\"state\":\"off\"}".into())); // never dropped
        page.put(Msg::Bin(proto::encode(proto::LED, &[1, 2, 3]).into()));
        let (got, owed) = take_all(&mut q).await.expect("the page was let go");
        assert_eq!(got.len(), fit + 2);
        assert!(matches!(&got[fit], Msg::Text(t) if t.contains("off")));
        assert_eq!(owed, 1);
    }

    #[tokio::test]
    async fn sound_counts_against_the_same_bytes_as_the_screen() {
        let limits = Limits { media: 10_000, ..Limits::default() };
        let (page, mut q) = Page::with_limits(limits);
        let sound = Msg::Bin(proto::encode(proto::PCM_OUT, &[0; 993]).into()); // 1000 bytes
        for _ in 0..15 {
            page.put(sound.clone());
        }
        let (got, owed) = take_all(&mut q).await.unwrap();
        assert_eq!((got.len(), owed), (10, 1));
    }

    #[tokio::test]
    async fn a_page_whose_console_backlog_passes_its_bound_is_let_go() {
        let limits = Limits { backlog: 10_000, ..Limits::default() };
        let (page, mut q) = Page::with_limits(limits);
        let mut kicked = page.let_go();
        for i in 0..1000 {
            page.put(Msg::Text(format!("{{\"console\": \"line {i}\"}}")));
        }
        assert!(*kicked.borrow_and_update(), "a page 1000 lines behind was kept");
        assert!(take_all(&mut q).await.is_none(), "its queue goes on");
    }

    #[tokio::test]
    async fn a_page_that_takes_nothing_for_too_long_is_let_go() {
        let limits = Limits { stuck: Duration::from_millis(100), ..Limits::default() };
        let (page, mut q) = Page::with_limits(limits);
        let kicked = page.let_go();
        page.put(Msg::Text("a".into()));
        tokio::time::sleep(Duration::from_millis(50)).await;
        page.put(Msg::Text("b".into()));
        assert!(!*kicked.borrow(), "50 ms behind is not stuck");
        let (got, _) = take_all(&mut q).await.unwrap(); // it moves: not stuck
        assert_eq!(got.len(), 2);
        tokio::time::sleep(Duration::from_millis(200)).await; // idle, nothing waiting: fine
        page.put(Msg::Text("c".into()));
        assert!(!*kicked.borrow(), "an idle page is not a stuck one");
        tokio::time::sleep(Duration::from_millis(150)).await; // "c" never taken
        page.put(Msg::Text("d".into()));
        assert!(*kicked.borrow(), "a page that took nothing for 150 ms was kept");
    }

    #[test]
    fn the_motion_frame_is_ten_little_endian_i32s() {
        let mut p = Vec::new();
        for v in [1, -2, 3, 40, -50, 60, 700, -800, 900, 215] {
            p.extend_from_slice(&i32::to_le_bytes(v));
        }
        let m = motion_of(&p);
        assert_eq!((m.accel_mg, m.gyro_mdps, m.mag_mg, m.temp_dc), ([1, -2, 3], [40, -50, 60], [700, -800, 900], 215));
    }

    #[test]
    fn only_the_page_s_own_frames_of_their_own_sizes_pass() {
        assert_eq!(from_page_len(proto::TOUCH), Some((5, 9)));
        assert_eq!(from_page_len(proto::PCM_IN), Some((2, 8185)));
        assert_eq!(from_page_len(proto::MOTION), Some((40, 40)));
        assert_eq!(from_page_len(proto::PICTURE), Some((3, proto::MAX_LEN)));
        assert_eq!(from_page_len(proto::LED), None);
        assert_eq!(from_page_len(0x84), None); // kemu's CONSOLE_IN, which a page never sent
    }

    #[test]
    fn a_picture_names_its_camera_part_and_carries_the_jpeg() {
        let mut p = vec![6];
        p.extend(b"camera");
        p.extend([0xFF, 0xD8, 1, 0xFF, 0xD9]);
        assert_eq!(picture_of(&p), Some(("camera", &[0xFF, 0xD8, 1, 0xFF, 0xD9][..])));
        assert_eq!(picture_of(&[6, b'c']), None, "a name cut short");
        assert_eq!(picture_of(&[1, b'x']), None, "no picture");
        assert_eq!(picture_of(&[3, b'a', b' ', b'b', 1]), None, "a name the control port would split");
    }
}
