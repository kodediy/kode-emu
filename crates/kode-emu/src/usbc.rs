//! What is plugged into the Kode Dot's USB-C when the app is the USB host: a
//! keyboard, a mouse, a USB drive or a serial port ([`kodedot_usb::gadget`]),
//! each on a connection of its own to esp-emu's co-simulation. It is in the
//! port while that connection lasts, so it goes in and out as the app runs.
//!
//! The port gives no 5 V: what has no supply of its own stays off, as on the
//! board. And it is one port: with something in it, the cable to a computer
//! or a charger is out.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosim::{register, Claim, Client, Payload};
use kodedot_board::dot::USB_PORT;
use kodedot_usb::gadget::{Act, Blocks, Gadget, Kind, News, BLOCK};
use serde_json::{json, Value};

/// A USB drive's size: sparse, so it takes what is written on it.
const DRIVE_BYTES: u64 = 1 << 30;
/// Where its one partition starts, as drives come formatted.
const FIRST_LBA: u32 = 2048;
/// The last of what an app wrote to the serial port, for a page.
const SERIAL_KEPT: usize = 4000;

/// The Kode Dot's two USB connectors. The P4's USB-OTG is on the pins of one
/// of them, the app says which, and its USB-Serial/JTAG on the other's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// GPIO24 and GPIO25.
    UsbC,
    /// The four pads on its back: 5 V, GPIO26, GPIO27 and ground.
    Magnet,
}

impl Place {
    pub const ALL: [Place; 2] = [Place::UsbC, Place::Magnet];

    /// Its name in a message.
    pub fn key(self) -> &'static str {
        match self {
            Place::UsbC => "usb_c",
            Place::Magnet => "magnet",
        }
    }

    /// …and to a person.
    pub fn name(self) -> &'static str {
        match self {
            Place::UsbC => "USB-C",
            Place::Magnet => "magnetic connector",
        }
    }
}

/// What a page, a test or an AI asks for with `{"usb_c": ...}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Take out what is in.
    Out,
    In(Thing),
    /// A hand on what is in.
    Do(Act),
}

/// What to plug in.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub what: What,
    /// It has its own supply: without one it stays off.
    pub own_power: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Keyboard,
    Mouse,
    /// A drive, and text files to put on it first.
    Drive(Vec<(String, String)>),
    Serial {
        echo: bool,
    },
    /// A cable to a computer, which gives 5 V too.
    Computer,
    /// 5 V, and nobody on the data.
    Charger,
}

impl What {
    /// It gives the Kode Dot 5 V.
    pub fn feeds(&self) -> bool {
        matches!(self, What::Computer | What::Charger)
    }
}

impl Asked {
    pub fn from_json(j: &Value) -> Result<Asked, String> {
        if j.is_null() {
            return Ok(Asked::Out);
        }
        let flag = |k: &str| match &j[k] {
            Value::Null => Ok(false),
            Value::Bool(b) => Ok(*b),
            v => Err(format!("{k} is true or false, not {v}")),
        };
        if let Some(what) = j.get("plug") {
            let what = match what.as_str() {
                Some("keyboard") => What::Keyboard,
                Some("mouse") => What::Mouse,
                Some("drive") => What::Drive(files(&j["files"])?),
                Some("serial") => What::Serial { echo: flag("echo")? },
                Some("computer") => What::Computer,
                Some("charger") => What::Charger,
                _ => {
                    return Err(format!(
                        "nothing called {what} to plug in: keyboard, mouse, drive, serial, computer or charger"
                    ))
                }
            };
            let own_power = flag("own_power")? || what.feeds();
            return Ok(Asked::In(Thing { what, own_power }));
        }
        let text = |k: &str| j.get(k).and_then(Value::as_str).map(str::to_string);
        if let Some(t) = text("type") {
            return Ok(Asked::Do(Act::Type(t)));
        }
        if let Some(t) = text("send") {
            return Ok(Asked::Do(Act::Send(t.into_bytes())));
        }
        let number = |v: &Value| v.as_i64().map_or(0, |n| n.clamp(-10_000, 10_000) as i32);
        if ["move", "wheel", "buttons"].iter().any(|k| j.get(k).is_some()) {
            let buttons = (number(&j["buttons"]) & 7) as u8;
            let act =
                Act::Mouse { buttons, x: number(&j["move"][0]), y: number(&j["move"][1]), wheel: number(&j["wheel"]) };
            return Ok(Asked::Do(act));
        }
        Err(format!("not known: {j}"))
    }
}

fn files(j: &Value) -> Result<Vec<(String, String)>, String> {
    let Some(all) = j.as_object() else {
        return if j.is_null() { Ok(vec![]) } else { Err("files is {\"name.txt\": \"what it says\"}".into()) };
    };
    all.iter()
        .map(|(name, says)| match says.as_str() {
            Some(s) if !name.is_empty() && !name.contains(['/', '\\']) => Ok((name.clone(), s.to_string())),
            _ => Err(format!("{name:?}: a file on the drive has a plain name, and text")),
        })
        .collect()
}

impl Thing {
    pub fn name(&self) -> &'static str {
        match self.what {
            What::Keyboard => "keyboard",
            What::Mouse => "mouse",
            What::Drive(_) => "drive",
            What::Serial { .. } => "serial port",
            What::Computer => "computer",
            What::Charger => "charger",
        }
    }
}

/// What a page is told of the port, and a late one too.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: &'static str,
    pub own_power: bool,
    /// The app's USB host has found it and set it up.
    pub in_use: bool,
    /// The last the app wrote to the serial port.
    pub serial: String,
}

impl Shown {
    pub fn of(t: &Thing) -> Shown {
        Shown { name: t.name(), own_power: t.own_power, in_use: false, serial: String::new() }
    }

    pub fn json(&self) -> Value {
        let plug = self.name.trim_end_matches(" port");
        if matches!(plug, "computer" | "charger") {
            return json!({ "plug": plug });
        }
        let mut j = json!({"plug": plug, "own_power": self.own_power, "in_use": self.in_use});
        if plug == "serial" {
            j["said"] = json!(self.serial);
        }
        j
    }

    /// Something it did.
    pub fn heard(&mut self, n: &News) {
        match n {
            News::InUse(on) => self.in_use = *on,
            News::Serial(bytes) => {
                self.serial.push_str(&String::from_utf8_lossy(bytes));
                if self.serial.len() > SERIAL_KEPT {
                    let from = self.serial.len() - SERIAL_KEPT;
                    let from = (from..self.serial.len()).find(|i| self.serial.is_char_boundary(*i)).unwrap_or(0);
                    self.serial.drain(..from);
                }
            }
        }
    }
}

pub type Sink = Arc<dyn Fn(News) + Send + Sync>;

/// Something in the port of a running esp-emu; dropped, it is pulled out.
pub struct Plugged {
    gadget: Arc<Mutex<Gadget>>,
    sender: cosim::client::Sender,
}

impl Plugged {
    /// Into the port of the esp-emu at @cosim. It returns once it is in; what
    /// it does goes to @sink.
    pub fn plug(cosim: &str, place: Place, what: &What, sink: Sink) -> io::Result<Plugged> {
        let kind = match what {
            What::Keyboard => Kind::Keyboard,
            What::Mouse => Kind::Mouse,
            What::Drive(files) => {
                let mut d = Drive::open(&crate::emu::kept(Path::new("usb/drive.img")))?;
                d.put(files)?;
                Kind::Disk(Box::new(d))
            }
            What::Serial { echo } => Kind::Serial { echo: *echo },
            What::Computer | What::Charger => return Err(io::Error::other("not a USB device")),
        };
        let mut client = Client::connect(cosim, Duration::from_secs(5))?;
        client.send(&register(
            &format!("kodedot-{}", place.key().replace('_', "-")),
            &[Claim::UsbDevice { port: USB_PORT }],
        ))?;
        loop {
            match client.next_message()? {
                None => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the emulator left before answering")),
                Some(m) => match m.payload {
                    Payload::Registered { accepted: true, .. } => break,
                    Payload::Registered { reason, .. } => {
                        return Err(io::Error::other(format!("esp-emu refused it: {reason}")));
                    }
                    _ => {}
                },
            }
        }
        let gadget = Arc::new(Mutex::new(Gadget::new(kind)));
        let sender = client.sender();
        let (g, s) = (gadget.clone(), sender.clone());
        std::thread::Builder::new().name("usb-c".into()).spawn(move || {
            while let Ok(Some(m)) = client.next_message() {
                // Sent under the lock, so that a hand on it does not get ahead.
                let mut g = g.lock().unwrap_or_else(PoisonError::into_inner);
                if g.said(&m).iter().any(|a| s.send(a).is_err()) {
                    break;
                }
                let news = g.news();
                drop(g);
                news.into_iter().for_each(|n| sink(n));
            }
        })?;
        Ok(Plugged { gadget, sender })
    }

    pub fn act(&self, a: Act) {
        let mut g = self.gadget.lock().unwrap_or_else(PoisonError::into_inner);
        for m in g.act(a) {
            let _ = self.sender.send(&m);
        }
    }
}

impl Drop for Plugged {
    fn drop(&mut self) {
        self.sender.close();
    }
}

/// A USB drive: an image file, one FAT32 volume, that the computer can open
/// too while it is not in the Kode Dot.
struct Drive {
    file: File,
}

impl Drive {
    fn open(path: &Path) -> io::Result<Drive> {
        if !path.exists() {
            make_drive(path)?;
        }
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        // The one just pulled out may still be letting it go.
        for _ in 0..20 {
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(Drive { file });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other(format!("{} is in another Kode Dot", path.display())))
    }

    /// Text files into its first folder, in place of any of the same name.
    fn put(&mut self, files: &[(String, String)]) -> io::Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let volume = Volume { file: self.file.try_clone()?, at: 0, size: self.file.metadata()?.len() - start() };
        let fs = fatfs::FileSystem::new(volume, fatfs::FsOptions::new())?;
        for (name, says) in files {
            let mut f = fs.root_dir().create_file(name)?;
            f.truncate()?;
            f.write_all(says.as_bytes())?;
        }
        fs.unmount()
    }
}

impl Blocks for Drive {
    fn count(&self) -> u32 {
        self.file.metadata().map_or(0, |m| (m.len() / BLOCK as u64) as u32)
    }

    fn read_only(&self) -> bool {
        false
    }

    fn read(&mut self, lba: u32, into: &mut [u8]) -> io::Result<()> {
        self.file.read_exact_at(into, u64::from(lba) * BLOCK as u64)
    }

    fn write(&mut self, lba: u32, from: &[u8]) -> io::Result<()> {
        self.file.write_all_at(from, u64::from(lba) * BLOCK as u64)
    }
}

fn start() -> u64 {
    u64::from(FIRST_LBA) * BLOCK as u64
}

/// A blank drive at @path: made beside it and moved there whole.
fn make_drive(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let half = PathBuf::from(format!("{}.{}", path.display(), std::process::id()));
    let made = (|| {
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&half)?;
        file.set_len(DRIVE_BYTES)?;
        let sectors = (DRIVE_BYTES / BLOCK as u64) as u32 - FIRST_LBA;
        let mut mbr = [0u8; BLOCK];
        // One partition: not bootable, CHS "past 8 GB", FAT32 (LBA).
        mbr[446..454].copy_from_slice(&[0x00, 0xfe, 0xff, 0xff, 0x0C, 0xfe, 0xff, 0xff]);
        mbr[454..458].copy_from_slice(&FIRST_LBA.to_le_bytes());
        mbr[458..462].copy_from_slice(&sectors.to_le_bytes());
        mbr[510..].copy_from_slice(&[0x55, 0xaa]);
        file.write_all_at(&mbr, 0)?;
        let mut volume = Volume { file, at: 0, size: DRIVE_BYTES - start() };
        let how = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32).volume_label(*b"KODE USB   ");
        fatfs::format_volume(&mut volume, how)?;
        std::fs::rename(&half, path)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(&half);
    }
    made
}

/// The drive's one partition, as the FAT library reads and writes it.
struct Volume {
    file: File,
    at: u64,
    size: u64,
}

impl Read for Volume {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let room = buf.len().min(self.size.saturating_sub(self.at) as usize);
        let n = self.file.read_at(&mut buf[..room], start() + self.at)?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Write for Volume {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = buf.len().min(self.size.saturating_sub(self.at) as usize);
        let n = self.file.write_at(&buf[..room], start() + self.at)?;
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Volume {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(n) => self.size as i64 + n,
            SeekFrom::Current(n) => self.at as i64 + n,
        };
        self.at = u64::try_from(at).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_is_read_and_what_is_not_known_is_said() {
        let asked = |j| Asked::from_json(&j);
        assert_eq!(asked(Value::Null), Ok(Asked::Out));
        // Nothing said of its supply: it has none.
        let k = Thing { what: What::Keyboard, own_power: false };
        assert_eq!(asked(json!({"plug": "keyboard"})), Ok(Asked::In(k)));
        let d = What::Drive(vec![("a.txt".into(), "hi".into())]);
        assert_eq!(
            asked(json!({"plug": "drive", "own_power": true, "files": {"a.txt": "hi"}})),
            Ok(Asked::In(Thing { what: d, own_power: true }))
        );
        let c = Thing { what: What::Computer, own_power: true };
        assert_eq!(Shown::of(&c).json(), json!({"plug": "computer"}));
        assert_eq!(asked(json!({"plug": "computer"})), Ok(Asked::In(c)));
        assert_eq!(asked(json!({"type": "hi"})), Ok(Asked::Do(Act::Type("hi".into()))));
        assert_eq!(
            asked(json!({"move": [3, -4], "buttons": 1})),
            Ok(Asked::Do(Act::Mouse { buttons: 1, x: 3, y: -4, wheel: 0 }))
        );
        for bad in [
            json!({"plug": "webcam"}),
            json!({"plug": "keyboard", "own_power": "yes"}),
            json!({"plug": "drive", "files": {"a/b": "x"}}),
            json!({"jump": 1}),
        ] {
            assert!(asked(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_drive_is_made_once_holds_the_files_put_on_it_and_is_in_one_kode_dot() {
        let dir = std::env::temp_dir().join(format!("kode-emu-drive-{}", std::process::id()));
        let path = dir.join("drive.img");
        let mut d = Drive::open(&path).unwrap();
        d.put(&[("hello.txt".into(), "hi there".into())]).unwrap();
        d.put(&[("hello.txt".into(), "hi".into())]).unwrap();
        assert_eq!(u64::from(d.count()) * BLOCK as u64, DRIVE_BYTES);
        let mut mbr = [0; BLOCK];
        d.read(0, &mut mbr).unwrap();
        assert_eq!((&mbr[510..], mbr[450]), (&[0x55, 0xaa][..], 0x0C));
        assert!(Drive::open(&path).is_err(), "it is in one already");
        drop(d);
        let d = Drive::open(&path).unwrap();
        let volume = Volume { file: d.file.try_clone().unwrap(), at: 0, size: DRIVE_BYTES - start() };
        let fs = fatfs::FileSystem::new(volume, fatfs::FsOptions::new()).unwrap();
        let mut says = String::new();
        fs.root_dir().open_file("hello.txt").unwrap().read_to_string(&mut says).unwrap();
        assert_eq!((says.as_str(), fs.fat_type()), ("hi", fatfs::FatType::Fat32));
        drop(fs);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
