//! esp-emu, run as a Kode Dot: the P4, running the board's own binary, with
//! the board's chips beside it.
//!
//! The chips (the expander and its buttons, touch, LED, haptic, charger,
//! gauge, codec) and the AMOLED are esp-emu's virtual parts, answered here
//! in-process over `--cosim-tcp` by [`crate::chips`]. The microSD is
//! esp-emu's own (`--sd`), and the C5 is a second esp-emu running Kode's C5
//! firmware, bridged to the P4 over SDIO (`--hosted`, [`crate::c5`]). The
//! console is the USB-Serial/JTAG's, esp-emu's stdin and stdout, and the
//! computer on the USB port is kode-emu's ([`crate::usblink`]).

use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use kodedot_chips::{Battery, Motion, Move};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

use crate::chips;
use crate::ir::Line;
use crate::memory::Mapped;
use crate::p4::P4;

/// The esp-emu kode-emu runs: the first with MIPI-DSI, SDMMC and a C5 as
/// the ESP-Hosted slave. Kept in
/// kode-emu's tools folder, so an esp-emu on PATH (another version,
/// someone else's) is left be.
pub const ESP_EMU_VERSION: &str = "1.7.0";
const INSTALLER: &str = "https://raw.githubusercontent.com/espressif/esp-emulator/main/install.sh";
/// The Kode Dot's PSRAM: 32 MB on the board, 16 MB if esp-emu is left to its default.
const PSRAM: &str = "32M";
const CHIPS_WAIT: Duration = Duration::from_secs(15);
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How long an esp-emu that is going takes to be gone.
const GOES: Duration = Duration::from_millis(300);
const C5_WAIT: Duration = Duration::from_secs(10);
/// The P4's pin on the C5's EN (CONFIG_ESP_HOSTED_SDIO_GPIO_RESET_SLAVE).
const PIN_C5_RESET: &str = "23";
/// What the C5's esp-emu says as it throws away what was on its way to a P4
/// that starts again.
const P4_IS_BACK: &str = "host re-enumerated";

/// kode-emu's cache: what it can build or fetch again, and the notes of the
/// ones running. What cannot be had again is in [`kept`].
/// `$KODE_EMU_CACHE`, or the user's cache ([`user_cache`]).
pub fn cache_dir() -> PathBuf {
    match std::env::var_os("KODE_EMU_CACHE") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => user_cache(&home()),
    }
}

/// kode-emu's folder in the user's caches: ~/Library/Caches/kode-emu on the
/// Mac, $XDG_CACHE_HOME/kode-emu (or ~/.cache/kode-emu) elsewhere.
fn user_cache(home: &std::path::Path) -> PathBuf {
    let dir = if cfg!(target_os = "macos") {
        home.join("Library").join("Caches").join("kode-emu")
    } else {
        match std::env::var_os("XDG_CACHE_HOME").filter(|p| !p.is_empty()) {
            Some(x) => PathBuf::from(x).join("kode-emu"),
            None => home.join(".cache").join("kode-emu"),
        }
    };
    adopt_old_cache(dir)
}

/// Where @file, a path within [`cache_dir`], is kept for good, for the system
/// may empty the caches: the person's card, and a Kode Dot's memory. It is the
/// same path in ~/Library/Application Support/Kode Emu on the Mac, or in
/// $XDG_DATA_HOME/kode-emu (~/.local/share/kode-emu) elsewhere; one from
/// before, when they were in the cache, is moved there. With `$KODE_EMU_CACHE`
/// all is in that folder.
pub fn kept(file: &std::path::Path) -> PathBuf {
    let old = cache_dir().join(file);
    if std::env::var_os("KODE_EMU_CACHE").is_some_and(|p| !p.is_empty()) {
        return old;
    }
    let data = if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Kode Emu")
    } else {
        match std::env::var_os("XDG_DATA_HOME").filter(|p| !p.is_empty()) {
            Some(x) => PathBuf::from(x).join("kode-emu"),
            None => home().join(".local/share/kode-emu"),
        }
    };
    moved(old, data.join(file))
}

/// @new, with @old moved there the first time. Where it cannot be, @old: a
/// card is never left behind for an empty one.
fn moved(old: PathBuf, new: PathBuf) -> PathBuf {
    if new.exists() || !old.exists() {
        return new;
    }
    let made = new.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::rename(&old, &new));
    match made {
        Ok(()) => new,
        Err(e) => {
            eprintln!("kode-emu: {} stays where it is, and not in {}: {e}", old.display(), new.display());
            old
        }
    }
}

/// `dir`, taking over the cache kode-emu had when it was kode-sim (its
/// esp-emu, the C5's firmware, builds and the card) the first time: a
/// `kode-sim` folder beside it is moved there, if there is no `dir` yet.
fn adopt_old_cache(dir: PathBuf) -> PathBuf {
    if let Some(old) = dir.parent().map(|p| p.join("kode-sim")) {
        if !dir.exists() && old.is_dir() {
            let _ = std::fs::rename(&old, &dir);
        }
    }
    dir
}

/// Where kode-emu keeps the tools it installs (its pinned esp-emu):
/// `$KODE_EMU_TOOLS`, or the user's cache - not `$KODE_EMU_CACHE`, which
/// a test points at a scratch folder and would install esp-emu again into.
pub fn tools_dir() -> PathBuf {
    tools_dir_in(std::env::var_os("KODE_EMU_TOOLS"), &home())
}

fn tools_dir_in(tools: Option<std::ffi::OsString>, home: &std::path::Path) -> PathBuf {
    match tools {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => user_cache(home),
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// Is `exe` on PATH?
#[cfg(test)]
pub fn which(exe: &str) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file())).unwrap_or(false)
}

/// esp-emu at [`ESP_EMU_VERSION`], installed with Espressif's own installer
/// the first time, into [`tools_dir`]. `$KODE_EMU_ESP_EMU` names another
/// executable to run instead (the tests use it for a stand-in).
pub fn ensure_esp_emu() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("KODE_EMU_ESP_EMU").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    let dir = tools_dir().join(format!("esp-emu-{ESP_EMU_VERSION}"));
    let exe = dir.join("esp-emu");
    if !exe.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        let script =
            format!("curl -fsSL {INSTALLER} | sh -s -- --version {ESP_EMU_VERSION} --bin-dir '{}'", dir.display());
        let ok = std::process::Command::new("sh").args(["-c", &script]).status().map(|s| s.success());
        if !matches!(ok, Ok(true)) || !exe.exists() {
            return Err(format!("could not install esp-emu {ESP_EMU_VERSION} into {}", dir.display()));
        }
    }
    for what in ["esp-emu-", "esp-emu-parts-"] {
        forget_older(&tools_dir(), what, ESP_EMU_VERSION, &dir);
    }
    Ok(exe)
}

/// A version's numbers, to tell the older one.
pub fn version(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split('.').map_while(|p| p.parse().ok()).collect()
}

/// What is in @dir of versions before @now of what is called @what and its
/// version, gone: once @came, the folder that came with @now, has been there for
/// a day, as another kode-emu that is open may still be on the one before.
pub fn forget_older(dir: &std::path::Path, what: &str, now: &str, came: &std::path::Path) {
    const A_DAY: Duration = Duration::from_secs(24 * 3600);
    let old = |p: PathBuf| p.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > A_DAY));
    if !old(came.to_path_buf()) {
        return;
    }
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(v) =
            name.strip_prefix(what).filter(|v| v.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))
        else {
            continue;
        };
        if version(v) < version(now) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Every esp-emu this process started that has not gone yet: what
/// [`stop_all`] stops, whoever started it.
static LIVE: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Stop every esp-emu this process still has: SIGTERM, and SIGKILL for
/// one still there after 5 s. For a command stopped half-way (a signal),
/// before it exits - an esp-emu outlives the process that started it.
pub async fn stop_all() {
    let live = || LIVE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for pid in live() {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let deadline = tokio::time::Instant::now() + STOP_WAIT;
    while !live().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for pid in live() {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while !live().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // A C5 stopped this way never ran its own clean-up: its socket and its
    // run's flash, this process's alone.
    let mine = format!("ksc5-{}-", std::process::id());
    for dir in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(&mine) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// esp-emu's user-mode network, with the Mac's localhost ports forwarded to
/// the Kode Dot's (host, guest) - the only way in from the Mac. With
/// `restrict` nothing goes out but DNS.
pub fn net_arg(forwards: &[(u16, u16)], restrict: bool) -> String {
    // The subnet is said out loud: esp-emu 1.2.0 warns that its default,
    // this one, becomes 10.0.2.0/24, and the guide gives these addresses.
    let mut parts = vec!["user".to_string(), "net=192.168.4.0/24".to_string()];
    if restrict {
        parts.push("restrict=yes".into());
    }
    parts.extend(forwards.iter().map(|(h, g)| format!("hostfwd=tcp:127.0.0.1:{h}-:{g}")));
    parts.join(",")
}

/// What to run, and how.
#[derive(Clone, Debug)]
pub struct Launch {
    /// Whether a part on J3 talks I2C.
    pub i2c: bool,
    /// The parts that talk through a serial port ([`crate::parts::serial`]).
    pub serial: Vec<crate::uarts::Talks>,
    pub firmware: PathBuf,
    /// The app's ELF, for esp-emu's symbols; an image from elsewhere (a
    /// factory flash) may come without one.
    pub elf: Option<PathBuf>,
    pub forwards: Vec<(u16, u16)>,
    pub restrict: bool,
    /// The flash back into the firmware file when it stops, so what was
    /// installed is there next time - and the C5's, its vault with it.
    pub save_state: bool,
    /// The card image in the microSD slot (SDMMC slot 0); None, an empty slot.
    pub sd: Option<PathBuf>,
    /// Does the C5 come up? Without it the P4's SDIO link finds no card, as
    /// on a board whose C5 is dead.
    pub wifi: bool,
    /// Is there a phone on its Bluetooth ([`crate::ble`])? It needs Python.
    pub phone: bool,
    /// What is plugged into the expansion header J3: esp-emu's board file
    /// (`--cosim-board`), its `.wasm` parts beside it. None: nothing.
    pub board: Option<PathBuf>,
    /// The GPIOs kode-emu reads for its own parts on J3 (a LED's).
    pub outputs: Vec<u8>,
    /// What kode-emu's own sensors put on J3.
    pub sensed: crate::parts::Sensed,
    /// What is measured of the app meanwhile; it needs its ELF.
    pub measured: Measured,
}

/// What esp-emu follows of the app as it runs ([`crate::measure`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    /// Each block of memory, for [`Emu::control`]'s `heap mark` and `heap diff`.
    pub memory: bool,
    /// The processor's time, into this file as it stops.
    pub processor: Option<PathBuf>,
}

/// What the page changes on the board itself, for its chips.
#[derive(Clone, Debug)]
pub enum Input {
    /// 5 V come in by the magnetic connector, or no longer do.
    Magnet(bool),
    /// BTN_* bits.
    Buttons(u8),
    Touch {
        pressed: bool,
        x: u16,
        y: u16,
        second: Option<(u16, u16)>,
    },
    Battery(Battery),
    /// What the Mac's microphone heard: mono i16 LE at the receiver's rate.
    Mic(Vec<u8>),
    /// What the IMU and the magnetometer measure.
    Motion(Motion),
    /// Something done with the board: a knock, some steps.
    Move(Move),
    /// What is held to the 125 kHz antenna.
    Rfid(kodedot_board::rfid::Front),
    /// What is held to the NFC antenna.
    Nfc(kodedot_board::Near),
}

/// One running esp-emu: its process, its console, its control port and the
/// board's chips beside it.
pub struct Emu {
    /// Its `--cosim-tcp`: what is plugged into the USB-C joins there.
    pub cosim: String,
    pid: i32,
    control: String,
    /// The board's inputs, applied in order on a thread of their own: the
    /// chips' socket is blocking, and a page must never wait on it.
    inputs: Mutex<Option<std::sync::mpsc::Sender<Input>>>,
    /// The board's chips, for the emulated time they last heard: set once
    /// they are attached.
    clock: Arc<OnceLock<chips::Handle>>,
    /// esp-emu's exit code once it has gone and its console is drained.
    gone: watch::Receiver<Option<i32>>,
    /// esp-emu's stdin: the console's input, the USB-Serial/JTAG's.
    stdin: Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>,
    /// The C5's esp-emu, if it came up: stopped with the P4's.
    c5: Option<C5>,
    /// The infrared in front of the C5, once attached to it.
    ir: Arc<OnceLock<crate::ir::Ir>>,
    amp: Arc<Mutex<Amp>>,
    /// The P4's registers and memory: held, so that nobody else has them.
    chip: Option<crate::registers::Chip>,
    uarts: Mutex<Option<crate::uarts::Uarts>>,
    touch: Option<crate::touch_pads::Touch>,
    /// The C5's other pins, once attached.
    pins: Arc<OnceLock<crate::c5pins::Pins>>,
    /// Held for as long as the P4 runs.
    /// While there is something on J3 that a pin could reach.
    freed_i2c: Mutex<Option<crate::freed_i2c::Freed>>,
    /// The phone on the C5's Bluetooth, if Bumble is there.
    phone: Option<crate::ble::Phone>,
}

/// The speaker's amplifier, as the C5 has it.
#[derive(Default)]
struct Amp {
    on: bool,
    /// The C5's firmware has turned it on: one that does, does so as it starts.
    raised: bool,
}

/// The C5's esp-emu, and what it leaves behind.
struct C5 {
    pid: i32,
    exit: watch::Receiver<Option<i32>>,
    /// Its `--cosim-tcp`: the infrared's pins.
    cosim: String,
    /// What esp-emu leaves out of it, over its `--gdb`.
    core: Option<crate::c5core::Core>,
    /// The socket and the run's flash.
    scratch: Vec<PathBuf>,
}

/// The ends of a launched esp-emu its owner wires up once it holds the [`Emu`].
pub struct Wiring {
    /// What the board does: the LED, a buzz, the board off, the speaker,
    /// the microphone's rate.
    pub chips: mpsc::UnboundedReceiver<chips::Out>,
}

/// What esp-emu says as it goes because somebody has one of its ports.
const TAKEN: &str = "ddress already in use";

/// esp-emu on `cfg`, with the board's chips attached. Every console line
/// (stdout and stderr, in the order esp-emu wrote them) goes to `on_line`
/// from the moment it starts, from a thread of its own.
///
/// esp-emu opens its ports some time after it is given them, and any program may
/// take one meanwhile: then it goes, and it is started again with others.
pub async fn launch(cfg: &Launch, on_line: Arc<dyn Fn(String) + Send + Sync>) -> Result<(Arc<Emu>, Wiring), String> {
    for _ in 0..2 {
        let taken = Arc::new(Mutex::new(None::<String>));
        let (says, on_line) = (taken.clone(), on_line.clone());
        let heard = move |line: String| {
            if line.contains(TAKEN) {
                *says.lock().unwrap_or_else(PoisonError::into_inner) = Some(line.clone());
            }
            on_line(line);
        };
        let launched = launch_once(cfg, Arc::new(heard)).await;
        let Err(e) = &launched else { return launched };
        let taken = taken.lock().unwrap_or_else(PoisonError::into_inner).take();
        if taken.is_none() && !e.contains(TAKEN) {
            return launched;
        }
        eprintln!("kode-emu: {}; starting it again", taken.as_deref().unwrap_or(e));
    }
    launch_once(cfg, on_line).await
}

async fn launch_once(cfg: &Launch, on_line: Arc<dyn Fn(String) + Send + Sync>) -> Result<(Arc<Emu>, Wiring), String> {
    let exe = ensure_esp_emu()?;
    // Keep both ports reserved until esp-emu is ready to spawn.
    let reserve = || TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string());
    let control_socket = reserve()?;
    let cosim_socket = reserve()?;
    let registers_socket = reserve()?;
    let registers = registers_socket.local_addr().map_err(|e| e.to_string())?;
    let control = control_socket.local_addr().map_err(|e| e.to_string())?.to_string();
    let cosim = cosim_socket.local_addr().map_err(|e| e.to_string())?.to_string();
    // An esp-emu that is not there says so before the C5 is built for it.
    if !exe.is_file() {
        return Err(format!("could not start {}: there is no such file", exe.display()));
    }
    // The C5 first: the P4 connects to its socket as it boots.
    // What the board, the infrared and the Bluetooth phone do, for the bridge.
    let (ev_tx, ev_rx) = mpsc::unbounded_channel();
    // The phone first: its port is listening when the C5 boots.
    let phone = if cfg.wifi && cfg.phone { start_phone(ev_tx.clone()).await } else { None };
    let ble_port = phone.as_ref().map(|(port, _)| *port);
    let c5 = if cfg.wifi { Some(start_c5(&exe, cfg, ble_port).await?) } else { None };
    let sock = c5.as_ref().map(|c| c.scratch[0].clone());
    // The infrared, in front of the C5 from its start: what an app sends
    // comes back as frames, and a remote's can be played into it.
    let ir: Arc<OnceLock<crate::ir::Ir>> = Arc::new(OnceLock::new());
    let clock: Arc<OnceLock<chips::Handle>> = Arc::new(OnceLock::new());
    // The C5 turns the speaker's amplifier on; with no C5, it is on.
    let amp = Arc::new(Mutex::new(Amp { on: c5.is_none(), raised: false }));
    if let Some(c5) = &c5 {
        let (cosim, core, ir, tx) = (c5.cosim.clone(), c5.core.clone(), ir.clone(), ev_tx.clone());
        let (amp, board, awaken, header) = (amp.clone(), clock.clone(), clock.clone(), ev_tx.clone());
        tokio::task::spawn_blocking(move || {
            let sink: crate::ir::Sink = Arc::new(move |frame| {
                let _ = tx.send(chips::Out::Ir(frame));
            });
            let turn = Arc::new(move |on| {
                let mut amp = amp.lock().unwrap_or_else(PoisonError::into_inner);
                *amp = Amp { on, raised: amp.raised || on };
                if let Some(b) = board.get() {
                    b.set_amp(on);
                }
            });
            let turned = turn.clone();
            let lines = move |line, high| match line {
                Line::Amp => turned(high),
                Line::Header => {
                    let _ = header.send(chips::Out::HeaderSupply(high));
                }
                Line::Wake => {
                    let _ = awaken.get().map(|b| b.set_c5_wake(high));
                }
            };
            match crate::ir::Ir::attach(&cosim, core, sink, Box::new(lines)) {
                Ok(i) => drop(ir.set(i)),
                Err(_) => turn(true), // nobody to say how the amplifier is
            }
        });
    }
    let (out_r, out_w) = io::pipe().map_err(|e| e.to_string())?;
    let out_w2 = out_w.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&exe);
    cmd.args(["--chip", "esp32p4"]).arg("--firmware").arg(&cfg.firmware);
    if let Some(elf) = &cfg.elf {
        cmd.arg("--elf").arg(elf);
        if cfg.measured.memory {
            cmd.arg("--heap-trace");
        }
        if let Some(file) = &cfg.measured.processor {
            cmd.arg("--trace").arg(file);
        }
    }
    cmd.args(["--psram-size", PSRAM])
        .args(["--control-tcp", &control])
        .args(["--cosim-tcp", &cosim])
        // Open to the network and for one at a time, as the C5's.
        .args(["--gdb", &registers.port().to_string()])
        // The computer on the USB-C port is kode-emu's (usblink): esp-emu's
        // own host stays off it, so the device is enumerated once.
        .args(["--usb-host", "cosim"])
        // Whichever the firmware has: the USB-Serial/JTAG of kodeOS and its apps,
        // or ESP-IDF's own default, UART0 with it as a second. Asked for
        // "usb-jtag" alone, esp-emu 1.7.0 prints each letter of those twice.
        .args(["--console", "auto"]);
    if let Some(sd) = &cfg.sd {
        cmd.arg("--sd").arg(format!("{},{}", sd.display(), CARD_WAYS[0].1));
    }
    if let Some(board) = &cfg.board {
        cmd.arg("--cosim-board").arg(board);
    }
    if let Some(sock) = &sock {
        cmd.arg("--hosted").arg(format!("bridge:host:{}", sock.display()));
        cmd.args(["--hosted-reset-gpio", PIN_C5_RESET]);
    }
    if cfg.save_state {
        cmd.arg("--save-state");
    }
    // One pipe for both, merged: a crash's last
    // lines come out in the order they were written.
    cmd.stdin(Stdio::piped()).stdout(out_w).stderr(out_w2).kill_on_drop(true);
    sleep_to_the_microsecond(&mut cmd);
    drop((control_socket, cosim_socket, registers_socket));
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(c5) = c5 {
                c5.stop().await;
            }
            return Err(format!("could not start {}: {e}", exe.display()));
        }
    };
    drop(cmd); // our copies of the pipe's write end, or its reader never sees EOF
    let pid = child.id().unwrap_or(0) as i32;
    LIVE.lock().unwrap_or_else(PoisonError::into_inner).push(pid);
    let stdin = child.stdin.take().map(|mut w| {
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        // Whole: esp-emu holds what the RX FIFO has no room for and hands it
        // over as the firmware reads, as a host's NAKed OUT packets wait
        // (esp-emulator#86, 1.4.0).
        tokio::spawn(async move {
            while let Some(b) = rx.recv().await {
                if w.write_all(&b).await.is_err() || w.flush().await.is_err() {
                    return;
                }
            }
            drop(w);
        });
        tx
    });

    let (sleep, sleeps) = crate::sleep::Sleep::new();
    let sleep_heard = sleep.clone();
    let says = on_line.clone();
    let (drained_tx, mut drained_rx) = watch::channel(false);
    std::thread::spawn(move || {
        let mut r = BufReader::new(out_r);
        let mut raw = Vec::new();
        while matches!(r.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
            let line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            if sleep_heard.heard(&line) {
                on_line(line);
            }
            raw.clear();
        }
        sleep_heard.gone();
        let _ = drained_tx.send(true);
    });
    let (exit_tx, exit_rx) = watch::channel(None::<i32>);
    tokio::spawn(async move {
        let rc = match child.wait().await {
            Ok(s) => s.code().unwrap_or_else(|| -s.signal().unwrap_or(0)),
            Err(_) => -1,
        };
        LIVE.lock().unwrap_or_else(PoisonError::into_inner).retain(|p| *p != pid);
        let _ = exit_tx.send(Some(rc));
    });
    // Until it is handed over, a launch dropped half-way (a Ctrl-C during
    // the boot) must not leave esp-emu behind.
    let mut unlaunched = Unlaunched { pid, exit: exit_rx.clone() };
    let (gone_tx, gone) = watch::channel(None::<i32>);
    {
        let mut exit_rx = exit_rx.clone();
        tokio::spawn(async move {
            let rc = exit_rx.wait_for(|r| r.is_some()).await.ok().and_then(|r| *r).unwrap_or(-1);
            let _ = drained_rx.wait_for(|d| *d).await;
            let _ = gone_tx.send(Some(rc));
        });
    }

    let pins = Arc::new(OnceLock::new());
    if let Some(c5) = c5.as_ref().filter(|c| c.core.is_some()) {
        let (c5, p4, card, pins) = (c5.cosim.clone(), cosim.clone(), cfg.sd.is_some(), pins.clone());
        tokio::task::spawn_blocking(move || match crate::c5pins::Pins::attach(&c5, &p4, card) {
            Ok(p) => drop(pins.set(p)),
            Err(e) => eprintln!("kode-emu: the C5's pins are loose: {e}"),
        });
    }
    let mut emu_stub = Emu {
        pid,
        cosim: cosim.clone(),
        control: control.clone(),
        inputs: Mutex::new(None),
        clock: clock.clone(),
        gone,
        stdin: Mutex::new(stdin),
        c5,
        ir,
        amp: amp.clone(),
        chip: None,
        uarts: Mutex::new(None),
        touch: None,
        pins,
        freed_i2c: Mutex::default(),
        phone: phone.map(|(_, p)| p),
    };
    let fail = |emu: Emu, e: String| async move {
        emu.stop().await;
        Err(e)
    };

    // The chips register, then reset the chip: esp-emu does not wait for
    // its devices, and the firmware has to find them from its first
    // instruction. The boot before that one is a board with nothing on its
    // bus. The co-simulation socket is what says esp-emu is up: the chips'
    // connect waits for it.
    let link_tx = ev_tx.clone();
    let sink: chips::Sink = Box::new(move |o| {
        let _ = ev_tx.send(o);
    });
    let (outputs, sensed) = (cfg.outputs.clone(), cfg.sensed.clone());
    let attach = tokio::task::spawn_blocking(move || {
        let chips = chips::Chips::attach(&cosim, sink, &outputs, &sensed)?;
        Ok::<_, std::io::Error>((chips, crate::pace::hold(&cosim)?))
    });
    let (attached, clock) = match tokio::time::timeout(CHIPS_WAIT, attach).await {
        Ok(Ok(Ok(c))) => c,
        Ok(Ok(Err(_))) if exit_rx.borrow().is_some() => {
            let rc = exit_rx.borrow().unwrap_or(-1);
            return fail(emu_stub, format!("esp-emu exited with {rc} as it started")).await;
        }
        Ok(Ok(Err(e))) => return fail(emu_stub, chips_failed(&e.to_string())).await,
        Ok(Err(e)) => return fail(emu_stub, chips_failed(&e.to_string())).await,
        Err(_) => return fail(emu_stub, chips_failed("no answer")).await,
    };
    {
        // …and as the C5 has had it since before there was a board to tell.
        let amp = amp.lock().unwrap_or_else(PoisonError::into_inner);
        attached.board().set_amp(amp.on);
        let _ = emu_stub.clock.set(attached.board());
    }
    let board = attached.board();
    // The P4's registers, for whoever does what esp-emu does not.
    let chip = crate::registers::Chip::connect(registers).ok();
    if chip.is_none() && tokio::time::timeout(GOES, exit_rx.clone().wait_for(|r| r.is_some())).await.is_ok() {
        return fail(emu_stub, "esp-emu exited as it started".into()).await;
    }
    if let Some(chip) = chip.clone() {
        let (flash, control) = (cfg.firmware.clone(), control.clone());
        let read = Box::new(move |len| read_flash(&control, len));
        let (board, calls) = (board.clone(), sleep.clone());
        let watched = tokio::task::spawn_blocking(move || {
            let pads = crate::pads::Pads::new(chip.clone(), board.clone())?;
            pads.watch(&chip)?;
            let missing = crate::missing::Missing::new(says.clone());
            let lp = crate::lp_core::LpCore::new(chip.clone(), board, says, Box::new(move || calls.called()))?;
            sleeps.watch(chip, &flash, read, (lp, pads, missing))
        })
        .await;
        if let Err(e) = watched.map_err(io::Error::other).and_then(|w| w) {
            return fail(emu_stub, format!("esp-emu's debugger did not answer: {e}")).await;
        }
    }
    let touch = chip.clone().and_then(|chip| crate::touch_pads::Touch::serve(chip).ok());
    // Without it the panel's reads get zeros, and the app is told.
    let link = Box::new(move |o| {
        let _ = link_tx.send(o);
    });
    if let Some(p4) = chip.clone().and_then(|chip| P4::serve(chip, board.clone(), link).ok()) {
        board.set_p4(p4);
    }
    let told = board.clone();
    std::thread::spawn(move || {
        let _ = attached.run(); // until esp-emu goes
        told.over();
    });
    if let Some(sd) = &cfg.sd {
        // `--sd` takes one way to the card: the other goes in here.
        let spi = format!("sd insert {},{}", sd.display(), CARD_WAYS[1].1);
        if let Err(e) = emu_stub.control(&spi, Duration::from_secs(5)).await {
            return fail(emu_stub, format!("esp-emu did not take the microSD card on SPI: {e}")).await;
        }
    }
    if let Err(e) = emu_stub.reset().await {
        return fail(emu_stub, format!("esp-emu did not reset with the chips attached: {e}")).await;
    }
    clock.go();
    let (in_tx, in_rx) = std::sync::mpsc::channel::<Input>();
    std::thread::spawn(move || {
        for i in in_rx {
            let _ = match i {
                Input::Buttons(m) => board.set_buttons(m),
                Input::Touch { pressed, x, y, second } => board.set_fingers(pressed.then_some((x, y)), second),
                Input::Battery(b) => {
                    sleep.cable(b.usb);
                    board.set_battery(b)
                }
                Input::Magnet(on) => board.set_magnet(on),
                Input::Mic(pcm) => {
                    board.heard(&pcm);
                    Ok(())
                }
                Input::Motion(m) => board.set_motion(m),
                Input::Move(m) => board.make(m),
                Input::Rfid(card) => {
                    board.set_rfid(card);
                    Ok(())
                }
                Input::Nfc(tag) => {
                    board.set_nfc(tag);
                    Ok(())
                }
            };
        }
    });
    (emu_stub.chip, emu_stub.touch) = (chip, touch);
    if let Err(e) = emu_stub.set_j3(cfg.i2c, &cfg.serial) {
        eprintln!("kode-emu: what talks through a serial port reaches UART0 and UART1 only: {e}");
    }
    *emu_stub.inputs.lock().unwrap_or_else(PoisonError::into_inner) = Some(in_tx);
    unlaunched.pid = 0;
    Ok((Arc::new(emu_stub), Wiring { chips: ev_rx }))
}

/// The first @len bytes of the flash, as it now is.
fn read_flash(control: &str, len: usize) -> io::Result<Mapped> {
    use std::io::{BufRead, Write};
    let port = control.rsplit(':').next().unwrap_or_default();
    let to = std::env::temp_dir().join(format!("kode-emu-flash-{port}.bin"));
    let mut s = std::net::TcpStream::connect(control)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    writeln!(s, "read-region 0 0x{len:x} {}", to.display())?;
    let mut said = String::new();
    std::io::BufReader::new(s).read_line(&mut said)?;
    let flash = if said.starts_with("ok") { Mapped::open(&to) } else { Err(io::Error::other(said)) };
    let _ = std::fs::remove_file(&to);
    flash
}

/// An esp-emu started but not yet handed over: dropped, it is stopped.
struct Unlaunched {
    pid: i32,
    exit: watch::Receiver<Option<i32>>,
}

impl Drop for Unlaunched {
    fn drop(&mut self) {
        if self.pid > 0 && self.exit.borrow().is_none() {
            unsafe { libc::kill(self.pid, libc::SIGTERM) };
        }
    }
}

/// esp-emu sleeps from one emulated event to the next, and Linux adds 50 us to
/// each sleep unless told not to: with two motors at 20 kHz that is a robot
/// fifteen times slower than its own clock.
fn sleep_to_the_microsecond(cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    // SAFETY: prctl is async-signal-safe and touches only the child.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_TIMERSLACK, 1 as libc::c_ulong);
            Ok(())
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

/// The two ways an app can reach the card in the Kode Dot's slot, by the same
/// pins: SDMMC slot 0, with four data lines or one, and SPI, with the card's D3
/// (GPIO42) as its chip select. To esp-emu they are two cards; here, both with
/// the one image: an app uses one at a time, and finds what it wrote by the other.
const CARD_WAYS: [(&str, &str); 2] = [("slot", "slot=0"), ("cs", "cs=42")];

/// Where the C5's socket and run flash go: short, as a Unix socket's path
/// must be (104 bytes on the Mac), and this run's alone.
fn c5_scratch(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let file = format!("ksc5-{}-{n}-{name}", std::process::id());
    let p = std::env::temp_dir().join(&file);
    if p.as_os_str().len() < 100 {
        p
    } else {
        PathBuf::from("/tmp").join(file)
    }
}

/// The C5's esp-emu, listening on its SDIO socket: Kode's C5 firmware, the
/// network behind it (esp-emu's open soft AP, [`crate::c5::SSID`], NAT'd
/// through the Mac, with the forwards), its console into the cache's c5.log.
/// The Bluetooth phone, reached on a port of its own: None, and the C5
/// keeps esp-emu's own controller, when Bumble is not there and will not
/// install.
async fn start_phone(ev_tx: mpsc::UnboundedSender<chips::Out>) -> Option<(u16, crate::ble::Phone)> {
    let started = tokio::task::spawn_blocking(move || -> Result<(u16, crate::ble::Phone), String> {
        crate::ble::ensure()?;
        let sink: crate::ble::Sink = Arc::new(move |ev| {
            let _ = ev_tx.send(chips::Out::Ble(ev));
        });
        crate::ble::Phone::new(sink).map_err(|e| e.to_string())
    })
    .await;
    match started {
        Ok(Ok(p)) => Some(p),
        Ok(Err(e)) => {
            eprintln!("kode-emu: no Bluetooth phone: {e}");
            None
        }
        Err(e) => {
            eprintln!("kode-emu: no Bluetooth phone: {e}");
            None
        }
    }
}

async fn start_c5(exe: &std::path::Path, cfg: &Launch, ble_port: Option<u16>) -> Result<C5, String> {
    let img = tokio::task::spawn_blocking(crate::c5::ensure).await.map_err(|e| e.to_string())?.map_err(|e| e.0)?;
    let sock = c5_scratch("h.sock");
    let _ = std::fs::remove_file(&sock);
    let run = c5_scratch("flash.bin");
    let kept = cfg.save_state.then(|| kept(std::path::Path::new("c5/flash.bin")));
    let flash = crate::c5::flash_for(&img, kept.as_deref(), &run).map_err(|e| format!("the C5's flash: {e}"))?;
    let log_path = crate::journal::folder().join("c5.log");
    let _ = std::fs::create_dir_all(crate::journal::folder());
    let log = std::fs::File::create(&log_path).map_err(|e| format!("{}: {e}", log_path.display()))?;
    let mut log2 = log.try_clone().map_err(|e| e.to_string())?;
    let (says, said) = io::pipe().map_err(|e| e.to_string())?;
    let cosim_socket = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let cosim = cosim_socket.local_addr().map_err(|e| e.to_string())?.to_string();
    let gdb_socket = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let gdb = gdb_socket.local_addr().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.args(["--chip", "esp32c5"]).arg("--firmware").arg(&flash).arg("--elf").arg(&img.elf);
    cmd.args(["--cosim-tcp", &cosim]);
    // esp-emu takes no address for it, and it is open to the network. It serves
    // one at a time, though: kode-emu is on it at once, and stays.
    // It stands still until then.
    cmd.args(["--gdb", &gdb.port().to_string(), "--gdb-halt"]);
    cmd.arg("--hosted").arg(format!("bridge:slave:{}", sock.display()));
    cmd.args(["--net", &net_arg(&cfg.forwards, cfg.restrict)]);
    cmd.args(["--wifi-ssid", crate::c5::SSID, "--wifi-password", ""]);
    if let Some(port) = ble_port {
        // Its Bluetooth controller is the phone's virtual link.
        cmd.args(["--ble-hci", &format!("tcp:127.0.0.1:{port}")]);
    }
    if kept.is_some() {
        cmd.arg("--save-state");
    }
    cmd.stdin(Stdio::null()).stdout(log).stderr(said).kill_on_drop(true);
    drop((cosim_socket, gdb_socket));
    let mut child = cmd.spawn().map_err(|e| format!("could not start the C5's {}: {e}", exe.display()))?;
    let pid = child.id().unwrap_or(0) as i32;
    LIVE.lock().unwrap_or_else(PoisonError::into_inner).push(pid);
    let (exit_tx, exit) = watch::channel(None::<i32>);
    tokio::spawn(async move {
        let rc = match child.wait().await {
            Ok(s) => s.code().unwrap_or_else(|| -s.signal().unwrap_or(0)),
            Err(_) => -1,
        };
        LIVE.lock().unwrap_or_else(PoisonError::into_inner).retain(|p| *p != pid);
        let _ = exit_tx.send(Some(rc));
    });
    // What esp-emu itself says goes to the log too, and tells when the P4 has started again.
    let core = Arc::new(OnceLock::<crate::c5core::Core>::new());
    let told = core.clone();
    std::thread::spawn(move || {
        let (mut r, mut line) = (BufReader::new(says), Vec::new());
        while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            if String::from_utf8_lossy(&line).contains(P4_IS_BACK) {
                let _ = told.get().map(|core| core.p4_is_back());
            }
            let _ = log2.write_all(&line);
            line.clear();
        }
    });
    let mut scratch = vec![sock.clone()];
    if kept.is_none() {
        scratch.push(run);
    }
    let mut c5 = C5 { pid, exit, cosim, core: None, scratch };
    let deadline = tokio::time::Instant::now() + C5_WAIT;
    while !sock.exists() {
        let exited = *c5.exit.borrow();
        if let Some(rc) = exited {
            c5.stop().await;
            let log = std::fs::read(&log_path).unwrap_or_default();
            let log = String::from_utf8_lossy(&log);
            let last = log.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("it says nothing");
            return Err(format!(
                "the C5's esp-emu exited with {rc} as it started ({last}): see {}",
                log_path.display()
            ));
        }
        if tokio::time::Instant::now() > deadline {
            c5.stop().await;
            return Err(format!("the C5's esp-emu never opened its SDIO socket: see {}", log_path.display()));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (at, elf) = (c5.cosim.clone(), img.elf);
    let attached = tokio::task::spawn_blocking(move || crate::c5core::Core::attach(gdb, &at, &elf)).await;
    match attached.map_err(|e| e.to_string())? {
        Ok(it) => {
            let _ = core.set(it.clone());
            c5.core = Some(it);
        }
        // It stands still, and nobody else can let it go.
        Err(e) => {
            c5.stop().await;
            return Err(format!("the C5's esp-emu did not start: {e}; see {}", log_path.display()));
        }
    }
    Ok(c5)
}

impl C5 {
    async fn stop(&self) {
        let mut exit = self.exit.clone();
        let running = exit.borrow().is_none();
        if running && self.pid > 0 {
            unsafe { libc::kill(self.pid, libc::SIGTERM) };
            if tokio::time::timeout(STOP_WAIT, exit.wait_for(|r| r.is_some())).await.is_err() {
                unsafe { libc::kill(self.pid, libc::SIGKILL) };
                let _ = exit.wait_for(|r| r.is_some()).await;
            }
        }
        for p in &self.scratch {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn chips_failed(why: &str) -> String {
    format!("the board's chips did not attach to esp-emu (is it {ESP_EMU_VERSION} or newer?): {why}")
}

impl Emu {
    /// The board beside it, once it is attached.
    pub fn board(&self) -> Option<&chips::Handle> {
        self.clock.get()
    }

    /// Is there a C5 beside the P4?
    pub fn has_c5(&self) -> bool {
        self.c5.is_some()
    }

    /// The P4 holds the C5 in reset, which turns the amplifier off, or lets it
    /// start. esp-emu's C5 goes on through it all and raises its pin no more, so
    /// the amplifier is left here as its firmware leaves it on starting.
    pub fn c5_held(&self, held: bool) {
        let amp = self.amp.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(b) = self.board() {
            b.set_amp(!held && amp.raised);
        }
    }

    /// A change to the board's own inputs, for its chips.
    pub fn input(&self, i: Input) {
        if let Some(tx) = &*self.inputs.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = tx.send(i);
        }
    }

    /// Console input, any bytes: esp-emu's stdin, the USB-Serial/JTAG's
    /// receive side, as the board's USB-C takes it from a computer.
    pub fn console_bytes(&self, data: &[u8]) {
        if let Some(tx) = &*self.stdin.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = tx.send(data.to_vec());
        }
    }

    /// A chip reset, as the board's EN line gives one: the firmware boots
    /// again from flash as it now is, apps installed since included.
    pub async fn reset(&self) -> io::Result<()> {
        let _ = self.clock.get().map(|b| b.between(crate::pads::Between::powered));
        self.control("reset", Duration::from_secs(5)).await.map(|_| ())
    }

    /// The microSD card with this image goes into the slot while it runs, or
    /// with None comes out.
    pub async fn put_card(&self, image: Option<&std::path::Path>) -> io::Result<()> {
        for (way, at) in CARD_WAYS {
            let cmd = match image {
                Some(image) => format!("sd insert {},{at}", image.display()),
                None => format!("sd eject {way}"),
            };
            self.control(&cmd, Duration::from_secs(5)).await?;
        }
        if let Some(pins) = self.pins.get() {
            pins.set_card(image.is_some());
        }
        Ok(())
    }

    /// A transfer for the USB host's port ([`crate::usblink`]), once the
    /// chips are attached.
    pub fn usb_transfer(&self, t: &cosim::UsbTransfer) {
        if let Some(c) = self.clock.get() {
            let _ = c.usb_transfer(t);
        }
    }

    /// The emulated time, in ns since the chip's last reset, as the board's
    /// chips last heard it; 0 before they are attached.
    /// Which of its two USB connectors the P4's USB-OTG is on: the magnetic
    /// one, unless the app has moved it to the USB-C. None, nobody can tell.
    /// It stops the chip for a moment.
    pub fn otg_on(&self) -> Option<crate::usbc::Place> {
        // LP_SYS.usb_ctrl: sw_hw_usb_phy_sel, and sw_usb_phy_sel, which it rules by.
        const USB_CTRL: u32 = 0x5011_0100;
        let [ctrl] = self.chip.as_ref()?.read([USB_CTRL]).ok()?;
        Some(if ctrl & 3 == 3 { crate::usbc::Place::UsbC } else { crate::usbc::Place::Magnet })
    }

    /// The pads of J3 that have a finger on them now, by their channels.
    pub fn fingers(&self, channels: u32) {
        if let Some(pads) = &self.touch {
            pads.fingers(channels);
        }
    }

    /// On J3 there is a part that talks I2C, or none (@any), now, and the parts that talk
    /// through a serial port are these ([`crate::parts::serial`]).
    pub fn set_j3(&self, any: bool, parts: &[crate::uarts::Talks]) -> io::Result<()> {
        let mut freed = self.freed_i2c.lock().unwrap_or_else(PoisonError::into_inner);
        match self.chip.as_ref().filter(|_| any) {
            Some(chip) if freed.is_none() => *freed = Some(crate::freed_i2c::Freed::serve(chip.clone())?),
            Some(_) => {}
            None => *freed = None,
        }
        drop(freed);
        let mut uarts = self.uarts.lock().unwrap_or_else(PoisonError::into_inner);
        *uarts = None;
        if let Some(chip) = self.chip.as_ref().filter(|_| !parts.is_empty()) {
            let clock = self.clock.clone();
            let scene = clock.clone();
            let now = Box::new(move || clock.get().map_or(0, chips::Handle::now_ns));
            let goes_to = Arc::new(move |ns| scene.get().into_iter().for_each(|c| c.clock(ns)));
            *uarts = Some(crate::uarts::Uarts::serve(&self.cosim, chip.clone(), parts, now, goes_to)?);
        }
        Ok(())
    }

    /// One of the page's commands to the Bluetooth phone.
    pub fn ble_command(&self, c: &serde_json::Value) -> Result<(), String> {
        match &self.phone {
            Some(p) => {
                p.command(c);
                Ok(())
            }
            None => Err("there is no Bluetooth phone: Bumble is not installed, or there is no C5 (--no-wifi)".into()),
        }
    }

    /// Somebody so many metres in front of the Kode Dot sends these signals.
    pub fn ir_play(&self, signals: Vec<crate::ir::Signal>, metres: f64) -> Result<(), String> {
        match self.ir.get() {
            Some(ir) => {
                ir.play(signals, metres);
                Ok(())
            }
            None => Err("the infrared is on the C5, and there is no C5 (--no-wifi), or it is not up yet".into()),
        }
    }

    pub fn now_ns(&self) -> u64 {
        self.clock.get().map_or(0, |c| c.now_ns())
    }

    /// One command on esp-emu's `--control-tcp` and its answer (`ok` or a
    /// value); an `err: ...` answer is an error. Its flash commands
    /// (`read-region`, `write-region`, `erase-region`) act on the flash
    /// the running firmware sees, which the image file is not.
    pub async fn control(&self, cmd: &str, wait: Duration) -> io::Result<String> {
        let s = TcpStream::connect(&self.control).await?;
        let (r, mut w) = s.into_split();
        let mut r = tokio::io::BufReader::new(r);
        w.write_all(format!("{cmd}\n").as_bytes()).await?;
        let mut answer = String::new();
        let n = tokio::time::timeout(wait, r.read_line(&mut answer))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, format!("esp-emu did not answer {cmd:?}")))??;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("esp-emu closed its control port at {cmd:?}"),
            ));
        }
        let answer = answer.trim().to_string();
        if answer.starts_with("err") {
            let word = cmd.split_whitespace().next().unwrap_or("");
            return Err(io::Error::other(format!("esp-emu refused {word}: {answer}")));
        }
        Ok(answer)
    }

    /// The exit code, once esp-emu has gone and its console is drained.
    pub async fn wait(&self) -> i32 {
        let mut gone = self.gone.clone();
        let rc = gone.wait_for(|r| r.is_some()).await.ok().and_then(|r| *r);
        rc.unwrap_or(-1)
    }

    pub fn has_gone(&self) -> bool {
        self.gone.borrow().is_some()
    }

    /// Stop it: SIGTERM, and SIGKILL if it is still there after 5 s.
    /// Returns once it has gone and its console is drained.
    pub async fn stop(&self) {
        self.inputs.lock().unwrap_or_else(PoisonError::into_inner).take();
        if !self.has_gone() && self.pid > 0 {
            unsafe { libc::kill(self.pid, libc::SIGTERM) };
            if tokio::time::timeout(STOP_WAIT, self.wait()).await.is_err() {
                unsafe { libc::kill(self.pid, libc::SIGKILL) };
            }
        }
        self.wait().await;
        if let Some(c5) = &self.c5 {
            c5.stop().await;
        }
        // Now, and not once nobody looks at this any more: kode-emu may be about to start itself again.
        if let Some(phone) = &self.phone {
            phone.over();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Emu whose control port is `control` and nothing else.
    fn on_control(control: String) -> Emu {
        let (_tx, gone) = watch::channel(None);
        Emu {
            pid: 0,
            cosim: String::new(),
            control,
            inputs: Mutex::new(None),
            clock: Arc::new(OnceLock::new()),
            gone,
            stdin: Mutex::new(None),
            c5: None,
            ir: Arc::new(OnceLock::new()),
            amp: Arc::default(),
            chip: None,
            uarts: Mutex::new(None),
            touch: None,
            pins: Arc::new(OnceLock::new()),
            freed_i2c: Mutex::default(),
            phone: None,
        }
    }

    #[test]
    fn the_cache_kode_sim_made_is_taken_over_once() {
        let caches = std::env::temp_dir().join(format!("kode-emu-test-{}-adopt", std::process::id()));
        let _ = std::fs::remove_dir_all(&caches);
        std::fs::create_dir_all(caches.join("kode-sim").join("esp-emu-1.3.0")).unwrap();
        std::fs::write(caches.join("kode-sim").join("esp-emu-1.3.0").join("esp-emu"), b"x").unwrap();
        let new = adopt_old_cache(caches.join("kode-emu"));
        assert_eq!(new, caches.join("kode-emu"));
        assert!(new.join("esp-emu-1.3.0").join("esp-emu").is_file(), "the old cache moved over");
        assert!(!caches.join("kode-sim").exists());
        // Once there is a kode-emu cache, an old one is left alone.
        std::fs::create_dir_all(caches.join("kode-sim")).unwrap();
        adopt_old_cache(caches.join("kode-emu"));
        assert!(caches.join("kode-sim").exists());
        let _ = std::fs::remove_dir_all(&caches);
    }

    #[test]
    fn what_is_kept_is_moved_once_and_never_lost() {
        let root = std::env::temp_dir().join(format!("kode-emu-test-{}-kept", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("caches/sd/card.img"), root.join("support/sd/card.img"));
        assert_eq!(moved(old.clone(), new.clone()), new, "a first run: nothing to move");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"mine").unwrap();
        assert_eq!(moved(old.clone(), new.clone()), new);
        assert_eq!((std::fs::read(&new).unwrap().as_slice(), old.exists()), (b"mine".as_slice(), false));
        std::fs::write(&old, b"another").unwrap();
        assert_eq!(moved(old.clone(), new.clone()), new);
        assert_eq!(std::fs::read(&new).unwrap(), b"mine", "the one kept is not written over");
        std::fs::write(root.join("a-file"), b"").unwrap();
        assert_eq!(moved(old.clone(), root.join("a-file/card.img")), old, "it cannot be moved: the old one goes on");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A control port that answers every command with `answer`.
    async fn answering(answer: &'static str) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let (r, mut w) = s.into_split();
                let mut r = tokio::io::BufReader::new(r);
                let mut line = String::new();
                while r.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let _ = w.write_all(format!("{answer}\n").as_bytes()).await;
                    line.clear();
                }
            }
        });
        addr
    }

    #[test]
    fn the_pinned_esp_emu_stays_put_whatever_the_cache() {
        let home = std::path::Path::new("/h");
        assert_eq!(tools_dir_in(Some("/t".into()), home), PathBuf::from("/t"));
        if cfg!(target_os = "macos") {
            assert_eq!(tools_dir_in(None, home), PathBuf::from("/h/Library/Caches/kode-emu"));
            assert_eq!(tools_dir_in(Some("".into()), home), PathBuf::from("/h/Library/Caches/kode-emu"));
        }
    }

    #[test]
    fn an_emulator_without_its_chips_yet_is_at_time_zero() {
        assert_eq!(on_control(String::new()).now_ns(), 0);
    }

    #[tokio::test]
    async fn a_reset_esp_emu_refuses_is_an_error() {
        let emu = on_control(answering("err: not now").await);
        let e = emu.reset().await.unwrap_err();
        assert!(e.to_string().contains("not now"), "{e}");
        let emu = on_control(answering("ok").await);
        emu.reset().await.unwrap();
    }

    #[test]
    fn older_versions_go_once_the_new_one_has_settled() {
        let t = crate::build::tests::Tmp::new("older");
        let all = ["esp-emu-1.6.0", "esp-emu-1.7.0", "esp-emu-1.10.0", "esp-emu-parts-1.6.0", "sd"];
        all.iter().for_each(|d| std::fs::create_dir_all(t.0.join(d)).unwrap());
        let came = t.0.join("esp-emu-1.7.0");
        let there = || all.iter().filter(|d| t.0.join(d).is_dir()).copied().collect::<Vec<_>>();
        forget_older(&t.0, "esp-emu-", "1.7.0", &came);
        assert_eq!(there(), all, "the new one came just now");
        let days_ago = std::time::SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
        std::fs::File::open(t.0.join("esp-emu-1.7.0")).unwrap().set_modified(days_ago).unwrap();
        forget_older(&t.0, "esp-emu-", "1.7.0", &came);
        assert_eq!(there(), &all[1..]);
        // Its parts are written to at each start: their own age says nothing.
        std::fs::create_dir_all(t.0.join("esp-emu-parts-1.7.0")).unwrap();
        forget_older(&t.0, "esp-emu-parts-", "1.7.0", &came);
        assert_eq!(there(), ["esp-emu-1.7.0", "esp-emu-1.10.0", "sd"]);
    }

    #[test]
    fn the_net_forwards_the_mac_s_ports_into_the_kode_dot() {
        // The subnet is named: esp-emu 1.2.0 says its default will move.
        assert_eq!(net_arg(&[], false), "user,net=192.168.4.0/24");
        assert_eq!(
            net_arg(&[(25565, 25565), (8080, 80)], false),
            "user,net=192.168.4.0/24,hostfwd=tcp:127.0.0.1:25565-:25565,hostfwd=tcp:127.0.0.1:8080-:80"
        );
        assert_eq!(net_arg(&[(1, 2)], true), "user,net=192.168.4.0/24,restrict=yes,hostfwd=tcp:127.0.0.1:1-:2");
    }
}
