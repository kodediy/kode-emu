//! A phone for the Kode Dot's Bluetooth.
//!
//! The Kode Dot's Bluetooth controller is its C5's; esp-emu hands the C5's
//! HCI to an outside controller with `--ble-hci tcp:...`. kode-emu's is
//! Google Bumble's virtual controller, in a Python process of its own
//! (`ble_phone.py`, built into this binary), with a second controller and a
//! host on the same virtual link that are the phone: it scans, connects,
//! discovers the GATT database, reads, writes and subscribes, as the page
//! asks, in JSON lines.
//!
//! That process runs only while it is used: kode-emu itself listens to the
//! C5, keeps what it commands, and says it again to the next process.
//!
//! Bumble is installed once, the first time a Kode Dot with its C5 runs,
//! into a venv in kode-emu's tools folder, from PyPI, with the Python
//! ESP-IDF brings. Without it the C5 keeps esp-emu's own controller: it
//! advertises, and nothing connects.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{json, Value};

/// The Bumble kode-emu's phone is written for.
const BUMBLE: &str = "bumble==0.0.236";
const SCRIPT: &str = include_str!("ble_phone.py");
/// How long the phone has to say it is ready: Bumble's imports, once cached.
const READY_WAIT: Duration = Duration::from_secs(30);

/// Where kode-emu keeps Bumble.
fn dir() -> PathBuf {
    crate::emu::tools_dir().join("bumble")
}

fn python() -> PathBuf {
    dir().join("venv").join("bin").join("python")
}

/// Whether Bumble is there.
fn installed() -> bool {
    Command::new(python())
        .args(["-c", "import bumble"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The Python a venv is made from: ESP-IDF's, which every kode-emu has.
fn base_python() -> Option<PathBuf> {
    let pythons = crate::emu::home().join(".espressif/tools/python");
    let idf = crate::build::v6_1_in(&pythons, "", "").map(|v| v.join("venv/bin/python"));
    idf.filter(|p| p.is_file()).or_else(|| Some(PathBuf::from("python3")))
}

/// Bumble, installed if it is not: Ok when the phone can run.
pub fn ensure() -> Result<(), String> {
    if installed() {
        return Ok(());
    }
    let base = base_python().ok_or("no Python to make Bumble's venv with")?;
    eprintln!("kode-emu: installing Bumble ({BUMBLE}) for the Bluetooth phone, once ...");
    let venv = dir().join("venv");
    let _ = std::fs::remove_dir_all(&venv);
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let log = std::fs::File::create(dir().join("install.log")).map_err(|e| e.to_string())?;
    let run = |cmd: &mut Command| -> Result<(), String> {
        let out = log.try_clone().map_err(|e| e.to_string())?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        match cmd.stdout(out).stderr(err).status() {
            Ok(s) if s.success() => Ok(()),
            _ => Err(format!("Bumble did not install: see {}", dir().join("install.log").display())),
        }
    };
    run(Command::new(&base).args(["-m", "venv"]).arg(&venv))?;
    run(Command::new(python()).args(["-m", "pip", "install", "-q", "--disable-pip-version-check", BUMBLE]))?;
    if installed() {
        Ok(())
    } else {
        Err(format!("Bumble did not install: see {}", dir().join("install.log").display()))
    }
}

/// Where the phone's events go.
pub type Sink = Arc<dyn Fn(Value) + Send + Sync>;

/// How long the phone stays with nobody using it.
const IDLE: Duration = Duration::from_secs(20);
/// The first command of whoever starts to use a controller: it is as new.
const HCI_RESET: [u8; 4] = [1, 3, 0x0c, 0];
/// What is kept of the C5's commands to a controller, at most: kodeOS's are some 30.
const MOST_SAID: usize = 500;

/// The phone. Its Python takes some 40 MB, and most apps never use Bluetooth:
/// it is there from the first command of the C5 to its controller, or
/// from the first thing that the page asks of it, and goes when nobody has
/// used it for a while. The C5's commands since it last reset its controller
/// are kept, and said again to the next one, which is then where the one before was.
pub struct Phone {
    todo: mpsc::Sender<Do>,
    runs: Arc<Mutex<Runs>>,
    port: u16,
}

enum Do {
    /// One of the page's commands.
    Page(Value),
    /// The C5's esp-emu has come: where its controller's answers go.
    C5(TcpStream),
    /// A packet of the C5's to its controller.
    Hci(Vec<u8>),
}

enum Runs {
    No,
    Yes(Child),
    /// Whoever had it let it go: it starts no more.
    Over,
}

impl Phone {
    /// A phone that will say what it does to @sink, and the port where the
    /// C5 finds its controller, from now on.
    pub fn new(sink: Sink) -> io::Result<(u16, Phone)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let (todo, asked) = mpsc::channel();
        let runs = Arc::new(Mutex::new(Runs::No));
        let (c5, until) = (todo.clone(), runs.clone());
        std::thread::Builder::new().name("ble-c5".into()).spawn(move || {
            for stream in listener.incoming() {
                if matches!(*lock(&until), Runs::Over) {
                    return;
                }
                let _ = stream.and_then(|s| hears(s, &c5));
            }
        })?;
        let owner = Owner { sink, runs: runs.clone(), c5: None, said: vec![], used: Arc::default(), scans: false };
        std::thread::Builder::new().name("ble-phone".into()).spawn(move || owner.serve(&asked))?;
        Ok((port, Phone { todo, runs, port }))
    }

    /// One of the page's commands (`{"cmd": "scan", ...}`), to the phone.
    pub fn command(&self, c: &Value) {
        let _ = self.todo.send(Do::Page(c.clone()));
    }
}

/// All that the C5 says by @c5, until it goes.
fn hears(c5: TcpStream, to: &mpsc::Sender<Do>) -> io::Result<()> {
    c5.set_nodelay(true)?;
    let gone = |_| io::Error::other("nobody listens");
    to.send(Do::C5(c5.try_clone()?)).map_err(gone)?;
    let mut c5 = BufReader::new(c5);
    loop {
        to.send(Do::Hci(packet(&mut c5)?)).map_err(gone)?;
    }
}

/// The next HCI packet of a serial line (H4), whole: its kind, its header and its data.
fn packet(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut p = vec![0];
    from.read_exact(&mut p)?;
    // Commands, ACL data, SCO data, events, ISO data.
    let header = match p[0] {
        1 | 3 => 3,
        2 | 5 => 4,
        4 => 2,
        kind => return Err(io::Error::other(format!("HCI has no packets of kind {kind}"))),
    };
    p.resize(1 + header, 0);
    from.read_exact(&mut p[1..])?;
    let len = match p[0] {
        2 | 5 => usize::from(u16::from_le_bytes([p[3], p[4]]) & if p[0] == 5 { 0x3fff } else { 0xffff }),
        _ => usize::from(p[header]),
    };
    p.resize(1 + header + len, 0);
    from.read_exact(&mut p[1 + header..])?;
    Ok(p)
}

/// Whoever has the phone on, and lets it go.
struct Owner {
    sink: Sink,
    runs: Arc<Mutex<Runs>>,
    c5: Option<TcpStream>,
    /// The C5's commands since its last reset of the controller, that one first.
    said: Vec<Vec<u8>>,
    /// The phone has been connected to something: it has a bond to keep.
    used: Arc<AtomicBool>,
    scans: bool,
}

impl Owner {
    fn serve(mut self, asked: &mpsc::Receiver<Do>) {
        let mut on: Option<(ChildStdin, TcpStream)> = None;
        loop {
            let what = match asked.recv_timeout(IDLE) {
                Ok(Do::C5(c5)) => {
                    // Another one, and its controller with it.
                    (self.c5, on) = (Some(c5), None);
                    self.said.clear();
                    self.stop();
                    continue;
                }
                Ok(what) => what,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if on.is_some() && self.may_go() {
                        on = None;
                        self.stop();
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            if on.is_none() {
                match self.start() {
                    Ok(it) => on = Some(it),
                    Err(_) if matches!(*lock(&self.runs), Runs::Over) => return,
                    Err(e) => {
                        self.stop();
                        (self.sink)(json!({"ev": "error", "what": e.to_string()}));
                    }
                }
            }
            match what {
                Do::Page(c) => {
                    if c["cmd"] == "scan" {
                        self.scans = c["on"] != false;
                    }
                    if let Some((page, _)) = &mut on {
                        let _ = writeln!(page, "{c}").and_then(|()| page.flush());
                    }
                }
                Do::Hci(p) => {
                    if let Some((_, hci)) = &mut on {
                        let _ = hci.write_all(&p);
                    }
                    self.keep(p);
                }
                Do::C5(_) => {}
            }
        }
    }

    /// Would another phone, told what this one was, be as this one?
    fn may_go(&self) -> bool {
        !self.scans && !self.used.load(Ordering::Relaxed) && self.said.len() < MOST_SAID
    }

    fn keep(&mut self, p: Vec<u8>) {
        if p == HCI_RESET {
            self.said.clear();
        }
        if p[0] == 1 && self.said.len() < MOST_SAID {
            self.said.push(p);
        }
    }

    fn stop(&self) {
        let mut runs = lock(&self.runs);
        if let Runs::Yes(child) = &mut *runs {
            end(child);
            *runs = Runs::No;
        }
    }

    /// The phone, on, and its controller as the C5 left the one before.
    fn start(&self) -> io::Result<(ChildStdin, TcpStream)> {
        let used = self.used.clone();
        let sink = self.sink.clone();
        let (page, port) = start(
            &self.runs,
            Arc::new(move |ev| {
                if ev["ev"] == "connected" {
                    used.store(true, Ordering::Relaxed);
                }
                sink(ev);
            }),
        )?;
        let mut hci = TcpStream::connect(("127.0.0.1", port))?;
        hci.set_nodelay(true)?;
        let mut answers = BufReader::new(hci.try_clone()?);
        // One at a time, as the C5 said them. It has had its answers.
        hci.set_read_timeout(Some(Duration::from_secs(5)))?;
        for p in &self.said {
            hci.write_all(p)?;
            // Command Complete, or Command Status.
            while !matches!(packet(&mut answers)?[..], [4, 0x0e | 0x0f, ..]) {}
        }
        hci.set_read_timeout(None)?;
        if let Some(mut c5) = self.c5.as_ref().map(TcpStream::try_clone).transpose()? {
            std::thread::Builder::new().name("ble-hci".into()).spawn(move || {
                let _ = io::copy(&mut answers, &mut c5);
            })?;
        }
        Ok((page, hci))
    }
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Its Python, started, with its controller on a port of its own: ready.
fn start(runs: &Mutex<Runs>, sink: Sink) -> io::Result<(ChildStdin, u16)> {
    let script = dir().join("ble_phone.py");
    std::fs::write(&script, SCRIPT)?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let (stdin, stdout) = {
        let mut runs = lock(runs);
        if matches!(*runs, Runs::Over) {
            return Err(io::Error::other("there is no Kode Dot any more"));
        }
        let mut child = Command::new(python())
            .arg(&script)
            .arg(port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(dir().join("phone.log"))?)
            .spawn()?;
        let pipes = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
        *runs = Runs::Yes(child);
        pipes
    };
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::Builder::new().name("ble-says".into()).spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
            if ev["ev"] == "ready" {
                let _ = ready_tx.send(());
            } else {
                sink(ev);
            }
        }
    })?;
    if ready_rx.recv_timeout(READY_WAIT).is_err() {
        return Err(io::Error::other(format!(
            "the Bluetooth phone did not start: see {}",
            dir().join("phone.log").display()
        )));
    }
    Ok((stdin, port))
}

fn lock(runs: &Mutex<Runs>) -> std::sync::MutexGuard<'_, Runs> {
    runs.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Phone {
    /// It goes, and starts no more.
    pub fn over(&self) {
        match std::mem::replace(&mut *lock(&self.runs), Runs::Over) {
            Runs::Over => return,
            Runs::Yes(mut child) => end(&mut child),
            Runs::No => {}
        }
        // So that whoever waits for the C5 sees that it is over.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.over();
    }
}

/// A console line for the events a person wants to see; None for the rest.
pub fn said(ev: &Value) -> Option<String> {
    let s = |k: &str| ev[k].as_str().unwrap_or("").to_string();
    Some(match ev["ev"].as_str()? {
        "adv" => format!("BLE: the phone sees {} {:?}", s("address"), s("name")),
        "connected" => format!("BLE: the phone connected to {}", s("address")),
        "disconnected" => "BLE: the phone disconnected".to_string(),
        "gatt" => format!("BLE: {} services", ev["services"].as_array().map_or(0, Vec::len)),
        "passkey_request" => "BLE: the phone asks for the code on the Kode Dot's screen".to_string(),
        "paired" => "BLE: the phone paired".to_string(),
        "mtu" => {
            let mtu = ev["value"].as_u64().unwrap_or(23);
            format!("BLE: MTU {mtu}, so a notify carries up to {} bytes", mtu.saturating_sub(3))
        }
        "error" => format!("BLE: {}", s("what")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_hears_what_a_person_wants_to_see() {
        assert_eq!(
            said(&json!({"ev": "adv", "address": "00:11:22:33:44:55/P", "name": "Kode BLE demo"})).unwrap(),
            "BLE: the phone sees 00:11:22:33:44:55/P \"Kode BLE demo\""
        );
        assert_eq!(said(&json!({"ev": "gatt", "services": [1, 2, 3]})).unwrap(), "BLE: 3 services");
        assert_eq!(
            said(&json!({"ev": "mtu", "value": 517})).unwrap(),
            "BLE: MTU 517, so a notify carries up to 514 bytes"
        );
        assert!(said(&json!({"ev": "notify", "handle": 3, "data": "01"})).is_none(), "a stream: the page's");
    }

    #[test]
    fn an_hci_packet_is_read_whole_and_no_further() {
        let line = [&HCI_RESET[..], &[2, 1, 0, 2, 0, 7, 8], &[4, 0x0e, 4, 1, 3, 0x0c, 0], &[9]].concat();
        let mut from = &line[..];
        assert_eq!(packet(&mut from).unwrap(), HCI_RESET);
        assert_eq!(packet(&mut from).unwrap(), [2, 1, 0, 2, 0, 7, 8]);
        assert_eq!(packet(&mut from).unwrap(), [4, 0x0e, 4, 1, 3, 0x0c, 0]);
        assert!(packet(&mut from).is_err());
    }

    #[test]
    fn the_phone_s_script_is_in_the_binary() {
        assert!(SCRIPT.contains("tcp-server:127.0.0.1:"));
        assert!(BUMBLE.starts_with("bumble=="));
    }
}
