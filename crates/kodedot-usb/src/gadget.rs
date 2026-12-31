//! What is plugged into the Kode Dot's USB-C when the firmware is the USB
//! host: a keyboard, a mouse, a disk or a serial port, from its descriptors
//! to what its endpoints say. The firmware's own host stack finds it,
//! enumerates it and drives it, over esp-emu's model of the P4's controller.
//!
//! A machine with no socket and no thread, like the rest of this crate:
//! [`Gadget::said`] takes a message of the bus and gives back what goes to
//! the emulator, [`Gadget::act`] is a hand on the device, and
//! [`Gadget::news`] what someone looking at it would see.
//!
//! The Kode Dot's USB-C gives no 5 V to what is plugged in (its charger's
//! boost stops at a one-way switch before the connector), so each of these
//! says in its descriptor that it feeds itself. One that does not is dead in
//! that port: whoever carries this never connects it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;

use cosim::{usb_reply, Message, Payload, UsbReply, UsbToken};

use crate::usbhost::usage_of;

pub const BLOCK: usize = 512;
/// A full-speed bulk endpoint's packet.
const MPS: usize = 64;
/// A key goes down or up this often, as a fast typist's (emulated time).
const KEY_NS: u64 = 15_000_000;
/// How long a host is given to open a keyboard it has just configured
/// before the keys typed meanwhile come.
const SETTLE_NS: u64 = 300_000_000;

/// A disk's blocks, wherever they are kept.
pub trait Blocks: Send {
    fn count(&self) -> u32;
    fn read_only(&self) -> bool;
    fn read(&mut self, lba: u32, into: &mut [u8]) -> io::Result<()>;
    fn write(&mut self, lba: u32, from: &[u8]) -> io::Result<()>;
}

/// What is plugged in.
pub enum Kind {
    Keyboard,
    Mouse,
    Disk(Box<dyn Blocks>),
    /// A serial port (CDC-ACM); with `echo`, it sends back what it is sent.
    Serial {
        echo: bool,
    },
}

/// A hand on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Text typed on the keyboard, a US one.
    Type(String),
    /// The mouse moved and its wheel turned, with these buttons held (bit 0 left, 1 right, 2 middle).
    Mouse { buttons: u8, x: i32, y: i32, wheel: i32 },
    /// Bytes out of the serial port, once the firmware has it open.
    Send(Vec<u8>),
}

/// What it did, for whoever looks at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The firmware's host found it and set it up (true), or reset the port
    /// or stopped (false).
    InUse(bool),
    /// The firmware wrote this to the serial port.
    Serial(Vec<u8>),
}

/// The control transfer under way.
enum Control {
    /// A device-to-host one: what is left of its data stage.
    In(Option<Vec<u8>>),
    /// A host-to-device one, its data still coming.
    Out {
        setup: [u8; 8],
        got: Vec<u8>,
    },
    /// Its status stage is all that is left.
    Status,
    Stalled,
}

pub struct Gadget {
    kind: Working,
    now_ns: u64,
    resets: u32,
    address: u8,
    /// SET_ADDRESS's, taken once its status stage is over.
    new_address: Option<u8>,
    configured: bool,
    halted: BTreeSet<u8>,
    control: Control,
    /// IN tokens nothing was there for yet: endpoint, token, most bytes.
    waiting: BTreeMap<u8, (u64, usize)>,
    news: Vec<News>,
}

impl Gadget {
    pub fn new(kind: Kind) -> Gadget {
        Gadget {
            kind: match kind {
                Kind::Keyboard => Working::Keyboard(Keys::default()),
                Kind::Mouse => Working::Mouse(VecDeque::new(), 0),
                Kind::Disk(b) => Working::Disk(Disk::new(b)),
                Kind::Serial { echo } => Working::Serial(Serial { echo, ..Serial::default() }),
            },
            now_ns: 0,
            resets: 0,
            address: 0,
            new_address: None,
            configured: false,
            halted: BTreeSet::new(),
            control: Control::Stalled,
            waiting: BTreeMap::new(),
            news: vec![],
        }
    }

    /// What someone looking at it would have seen since they last asked.
    pub fn news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }

    /// A message of the bus: what goes back to the emulator.
    pub fn said(&mut self, m: &Message) -> Vec<Vec<u8>> {
        self.now_ns = m.sim_time_ns;
        let mut out = vec![];
        match &m.payload {
            Payload::UsbPort { powered, resets } => {
                if *resets != self.resets || !powered {
                    self.resets = *resets;
                    self.bus_reset();
                }
            }
            Payload::UsbToken(t) => {
                if let Some(r) = self.token(t) {
                    out.push(usb_reply(self.now_ns, t.id, &r));
                }
            }
            _ => {}
        }
        self.serve(&mut out);
        out
    }

    /// A hand on the device: what goes to the emulator for it.
    pub fn act(&mut self, a: Act) -> Vec<Vec<u8>> {
        match (&mut self.kind, a) {
            (Working::Keyboard(k), Act::Type(text)) => k.type_text(&text),
            (Working::Mouse(reports, held), Act::Mouse { buttons, x, y, wheel }) => {
                mouse_reports(reports, buttons, x, y, wheel);
                *held = buttons;
            }
            (Working::Serial(s), Act::Send(bytes)) => s.tx.extend(bytes),
            _ => {}
        }
        let mut out = vec![];
        self.serve(&mut out);
        out
    }

    /// As a bus reset leaves it: at address 0, not configured.
    fn bus_reset(&mut self) {
        if self.configured {
            self.news.push(News::InUse(false));
        }
        self.address = 0;
        self.new_address = None;
        self.configured = false;
        self.halted.clear();
        self.control = Control::Stalled;
        self.waiting.clear();
        self.kind.bus_reset();
    }

    fn token(&mut self, t: &UsbToken) -> Option<UsbReply> {
        if t.address != self.address {
            return Some(UsbReply::Silence);
        }
        if t.endpoint & 0x0F == 0 {
            return Some(self.endpoint_0(t));
        }
        if !self.configured || !self.kind.has(t.endpoint) {
            return Some(UsbReply::Silence);
        }
        if self.halted.contains(&t.endpoint) {
            return Some(UsbReply::Stall);
        }
        if t.endpoint & 0x80 != 0 {
            // Answered by serve(), now or once there is something.
            self.waiting.insert(t.endpoint, (t.id, t.length as usize));
            return None;
        }
        match &mut self.kind {
            Working::Disk(d) => {
                if !d.out(&t.data) {
                    // Not a command: both ends are halted until the host
                    // resets the disk (Bulk-Only Transport, 6.6.1).
                    self.halted.extend([0x01, 0x81]);
                    return Some(UsbReply::Stall);
                }
            }
            Working::Serial(s) => {
                if s.echo {
                    s.tx.extend(&t.data);
                }
                self.news.push(News::Serial(t.data.clone()));
            }
            _ => {}
        }
        Some(UsbReply::Ack(vec![]))
    }

    /// Answer the IN tokens left open that now have something.
    fn serve(&mut self, out: &mut Vec<Vec<u8>>) {
        let now = self.now_ns;
        let kind = &mut self.kind;
        self.waiting.retain(|ep, (id, room)| match kind.input(*ep, *room, now) {
            Some(data) => {
                out.push(usb_reply(now, *id, &UsbReply::Ack(data)));
                false
            }
            None => true,
        });
    }

    // ---- endpoint 0 ----

    fn endpoint_0(&mut self, t: &UsbToken) -> UsbReply {
        if let Ok(setup) = <[u8; 8]>::try_from(t.setup.as_slice()) {
            let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
            self.control = if setup[0] & 0x80 == 0 && length > 0 {
                Control::Out { setup, got: vec![] }
            } else {
                match self.request(setup, &[]) {
                    None => Control::Stalled,
                    Some(_) if length == 0 => Control::Status,
                    Some(mut data) => {
                        data.truncate(length);
                        Control::In(Some(data))
                    }
                }
            };
            return UsbReply::Ack(vec![]);
        }
        match &mut self.control {
            Control::Stalled => UsbReply::Stall,
            Control::In(left) if t.endpoint & 0x80 != 0 => {
                // The data stage, in pieces the host has room for; asked
                // past its end, nothing.
                let mut piece = left.take().unwrap_or_default();
                let rest = piece.split_off(piece.len().min(t.length as usize));
                if !rest.is_empty() {
                    *left = Some(rest);
                }
                UsbReply::Ack(piece)
            }
            Control::In(_) => UsbReply::Ack(vec![]),
            Control::Out { setup, got } => {
                let (setup, want) = (*setup, usize::from(u16::from_le_bytes([setup[6], setup[7]])));
                got.extend(&t.data);
                if got.len() >= want || t.data.is_empty() {
                    let got = std::mem::take(got);
                    self.control = Control::Status;
                    if self.request(setup, &got).is_none() {
                        self.control = Control::Stalled;
                        return UsbReply::Stall;
                    }
                }
                UsbReply::Ack(vec![])
            }
            Control::Status => {
                if let Some(a) = self.new_address.take() {
                    self.address = a;
                }
                UsbReply::Ack(vec![])
            }
        }
    }

    /// One request, its data in when it has some: what a device-to-host one
    /// answers, nothing for the rest, None to stall it.
    fn request(&mut self, setup: [u8; 8], data: &[u8]) -> Option<Vec<u8>> {
        let [kind, request, lo, hi, index, ..] = setup;
        if kind & 0x60 != 0 {
            return self.kind.class_request(kind, request, lo, data);
        }
        let ok = Some(vec![]);
        match (kind, request) {
            // GET_DESCRIPTOR
            (0x80, 6) => match hi {
                1 => Some(self.kind.device()),
                2 => Some(self.kind.configuration()),
                3 if lo == 0 => Some(vec![4, 3, 0x09, 0x04]), // US English
                3 => string(self.kind.strings().get(usize::from(lo) - 1)?),
                // No qualifier: full speed only.
                _ => None,
            },
            (0x81, 6) => match (&self.kind, hi) {
                (Working::Keyboard(_), 0x22) => Some(KEYBOARD_REPORT.to_vec()),
                (Working::Mouse(..), 0x22) => Some(MOUSE_REPORT.to_vec()),
                (Working::Keyboard(_) | Working::Mouse(..), 0x21) => Some(self.kind.configuration()[18..27].to_vec()),
                _ => None,
            },
            // SET_ADDRESS
            (0x00, 5) => {
                self.new_address = Some(lo & 0x7F);
                ok
            }
            // SET_CONFIGURATION
            (0x00, 9) if lo <= 1 => {
                self.halted.clear();
                self.waiting.clear();
                self.configured = lo == 1;
                if let Working::Keyboard(k) = &mut self.kind {
                    k.not_before = self.now_ns + SETTLE_NS;
                }
                self.news.push(News::InUse(self.configured));
                ok
            }
            // GET_CONFIGURATION
            (0x80, 8) => Some(vec![u8::from(self.configured)]),
            // GET_STATUS: of the device, that it feeds itself.
            (0x80, 0) => Some(vec![1, 0]),
            (0x81, 0) => Some(vec![0, 0]),
            (0x82, 0) => Some(vec![u8::from(self.halted.contains(&index)), 0]),
            // CLEAR_FEATURE and SET_FEATURE, an endpoint's halt.
            (0x02, 1) if lo == 0 => {
                self.halted.remove(&index);
                ok
            }
            (0x02, 3) if lo == 0 => {
                self.halted.insert(index);
                ok
            }
            // SET_INTERFACE and GET_INTERFACE: there is one of each.
            (0x01, 11) if lo == 0 => ok,
            (0x81, 10) => Some(vec![0]),
            _ => None,
        }
    }
}

// ---- the four kinds ---------------------------------------------------------

enum Working {
    Keyboard(Keys),
    /// Its reports not sent yet, and the buttons held.
    Mouse(VecDeque<[u8; 4]>, u8),
    Disk(Disk),
    Serial(Serial),
}

/// A boot keyboard's report descriptor (HID 1.11, appendix B.1).
#[rustfmt::skip]
const KEYBOARD_REPORT: [u8; 63] = [
    0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00, 0x25, 0x01,
    0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01,
    0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0x95, 0x06,
    0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xc0,
];

/// A boot mouse's (B.2), with a wheel after it as mice have.
#[rustfmt::skip]
const MOUSE_REPORT: [u8; 52] = [
    0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
    0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x75, 0x08, 0x95, 0x03,
    0x81, 0x06, 0xc0, 0xc0,
];

const BULK: u8 = 2;
const INTERRUPT: u8 = 3;

fn endpoint(address: u8, kind: u8, mps: usize, interval: u8) -> [u8; 7] {
    [7, 5, address, kind, mps as u8, (mps >> 8) as u8, interval]
}

fn interface(number: u8, endpoints: u8, class: u8, sub: u8, protocol: u8) -> [u8; 9] {
    [9, 4, number, 0, endpoints, class, sub, protocol, 0]
}

fn string(text: &str) -> Option<Vec<u8>> {
    let raw: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Some([vec![2 + raw.len() as u8, 3], raw].concat())
}

impl Working {
    fn strings(&self) -> [&'static str; 3] {
        let name = match self {
            Working::Keyboard(_) => "Keyboard",
            Working::Mouse(..) => "Mouse",
            Working::Disk(_) => "USB drive",
            Working::Serial(_) => "Serial port",
        };
        // A disk's serial number is 12 hex digits at least (Bulk-Only Transport, 4.1.1).
        ["Kode Emu", name, "0123456789AB"]
    }

    fn device(&self) -> Vec<u8> {
        // Espressif's test IDs, as esp-emu's own devices have.
        let (class, pid) = match self {
            Working::Serial(_) => (2, 0x4001u16),
            Working::Disk(_) => (0, 0x4002),
            Working::Keyboard(_) => (0, 0x4003),
            Working::Mouse(..) => (0, 0x4004),
        };
        let mut d = vec![18, 1, 0x00, 0x02, class, 0, 0, MPS as u8, 0x3A, 0x30];
        d.extend(pid.to_le_bytes());
        d.extend([0x00, 0x01, 1, 2, 3, 1]);
        d
    }

    fn configuration(&self) -> Vec<u8> {
        let hid = |report: usize| [9, 0x21, 0x11, 0x01, 0, 1, 0x22, report as u8, 0];
        let (interfaces, body) = match self {
            Working::Keyboard(_) => (
                1,
                [&interface(0, 1, 3, 1, 1)[..], &hid(KEYBOARD_REPORT.len()), &endpoint(0x81, INTERRUPT, 8, 10)]
                    .concat(),
            ),
            Working::Mouse(..) => (
                1,
                [&interface(0, 1, 3, 1, 2)[..], &hid(MOUSE_REPORT.len()), &endpoint(0x81, INTERRUPT, 8, 10)].concat(),
            ),
            Working::Disk(_) => (
                1,
                [&interface(0, 2, 8, 6, 0x50)[..], &endpoint(0x01, BULK, MPS, 0), &endpoint(0x81, BULK, MPS, 0)]
                    .concat(),
            ),
            Working::Serial(_) => (
                2,
                [
                    &interface(0, 1, 2, 2, 1)[..],
                    &[5, 0x24, 0, 0x10, 0x01], // CDC 1.10
                    &[5, 0x24, 1, 0, 1],       // call management on interface 1
                    &[4, 0x24, 2, 0x02],       // line coding and control lines
                    &[5, 0x24, 6, 0, 1],       // interface 0 controls 1
                    &endpoint(0x81, INTERRUPT, 8, 16),
                    &interface(1, 2, 0x0A, 0, 0),
                    &endpoint(0x02, BULK, MPS, 0),
                    &endpoint(0x82, BULK, MPS, 0),
                ]
                .concat(),
            ),
        };
        let total = 9 + body.len() as u16;
        // Self-powered (0xC0): it draws nothing from the port.
        let mut c = vec![9, 2, total as u8, (total >> 8) as u8, interfaces, 1, 0, 0xC0, 0];
        c.extend(body);
        c
    }

    fn has(&self, ep: u8) -> bool {
        match self {
            Working::Keyboard(_) | Working::Mouse(..) => ep == 0x81,
            Working::Disk(_) => matches!(ep, 0x01 | 0x81),
            Working::Serial(_) => matches!(ep, 0x02 | 0x81 | 0x82),
        }
    }

    fn bus_reset(&mut self) {
        match self {
            Working::Disk(d) => d.reset(),
            Working::Serial(s) => (s.open, s.owes_empty) = (false, false),
            Working::Keyboard(_) | Working::Mouse(..) => {}
        }
    }

    fn class_request(&mut self, kind: u8, request: u8, lo: u8, data: &[u8]) -> Option<Vec<u8>> {
        let ok = Some(vec![]);
        match (self, kind, request) {
            // SET_REPORT (the keyboard's lights), SET_IDLE, SET_PROTOCOL: a
            // boot report and the report protocol's are the same here.
            (Working::Keyboard(_) | Working::Mouse(..), 0x21, 0x09..=0x0B) => ok,
            (Working::Keyboard(_), 0xA1, 0x01) => Some(vec![0; 8]),
            (Working::Mouse(_, held), 0xA1, 0x01) => Some(vec![*held, 0, 0, 0]),
            // GET MAX LUN, and the Bulk-Only reset.
            (Working::Disk(_), 0xA1, 0xFE) => Some(vec![0]),
            (Working::Disk(d), 0x21, 0xFF) => {
                d.reset();
                ok
            }
            // The line coding, and DTR: the firmware opened the port or left it.
            (Working::Serial(s), 0x21, 0x20) => {
                s.line = <[u8; 7]>::try_from(data).ok()?;
                ok
            }
            (Working::Serial(s), 0xA1, 0x21) => Some(s.line.to_vec()),
            (Working::Serial(s), 0x21, 0x22) => {
                s.open = lo & 1 != 0;
                ok
            }
            (Working::Serial(_), 0x21, 0x23) => ok, // a break
            _ => None,
        }
    }

    /// What an IN endpoint has now, at most `room` bytes; None while nothing.
    fn input(&mut self, ep: u8, room: usize, now: u64) -> Option<Vec<u8>> {
        match self {
            Working::Keyboard(k) => k.report(now).map(|r| r[..r.len().min(room)].to_vec()),
            Working::Mouse(reports, _) => reports.pop_front().map(|r| r[..r.len().min(room)].to_vec()),
            Working::Disk(d) => d.input(room),
            Working::Serial(s) if ep == 0x82 => s.input(room),
            Working::Serial(_) => None,
        }
    }
}

#[derive(Default)]
struct Keys {
    reports: VecDeque<[u8; 8]>,
    not_before: u64,
}

impl Keys {
    fn type_text(&mut self, text: &str) {
        for (mods, key) in text.chars().filter_map(usage_of) {
            self.reports.push_back([mods, 0, key, 0, 0, 0, 0, 0]);
            self.reports.push_back([0; 8]);
        }
    }

    fn report(&mut self, now: u64) -> Option<[u8; 8]> {
        if now < self.not_before {
            return None;
        }
        let r = self.reports.pop_front()?;
        self.not_before = now + KEY_NS;
        Some(r)
    }
}

/// A move of any length, in steps a report can carry.
fn mouse_reports(reports: &mut VecDeque<[u8; 4]>, buttons: u8, x: i32, y: i32, wheel: i32) {
    let mut left = [x, y, wheel].map(|v| v.clamp(-10_000, 10_000));
    loop {
        let step = left.map(|v| v.clamp(-127, 127));
        reports.push_back([buttons & 7, step[0] as i8 as u8, step[1] as i8 as u8, step[2] as i8 as u8]);
        for (l, s) in left.iter_mut().zip(step) {
            *l -= s;
        }
        if left == [0; 3] {
            return;
        }
    }
}

struct Serial {
    echo: bool,
    /// 115200 8N1 until the firmware says otherwise.
    line: [u8; 7],
    open: bool,
    tx: VecDeque<u8>,
    /// What went out last filled its packets: an empty one ends it.
    owes_empty: bool,
}

impl Default for Serial {
    fn default() -> Serial {
        Serial {
            echo: false,
            line: [0x00, 0xC2, 0x01, 0x00, 0, 0, 8],
            open: false,
            tx: VecDeque::new(),
            owes_empty: false,
        }
    }
}

impl Serial {
    fn input(&mut self, room: usize) -> Option<Vec<u8>> {
        if !self.open {
            return None;
        }
        if self.tx.is_empty() {
            return std::mem::take(&mut self.owes_empty).then(Vec::new);
        }
        let data: Vec<u8> = self.tx.drain(..self.tx.len().min(room)).collect();
        self.owes_empty = data.len().is_multiple_of(MPS) && data.len() < room;
        Some(data)
    }
}

/// A mass-storage disk: Bulk-Only Transport and the SCSI commands a host's
/// driver sends one.
struct Disk {
    blocks: Box<dyn Blocks>,
    /// The sense of the last failure: its key and its ASC.
    sense: (u8, u8),
    /// The data stage still to be sent.
    data: VecDeque<u8>,
    /// The status that ends the command, once its data is through.
    status: Option<[u8; 13]>,
    /// A command's data still to come: how much, what has, and where it goes.
    owed: usize,
    got: Vec<u8>,
    write: Option<(u32, usize)>,
}

enum Scsi {
    Nothing,
    Data(Vec<u8>),
    Write(u32, u32),
    Failed(u8, u8),
}

const ILLEGAL: u8 = 0x05;

impl Disk {
    fn new(blocks: Box<dyn Blocks>) -> Disk {
        Disk { blocks, sense: (0, 0), data: VecDeque::new(), status: None, owed: 0, got: vec![], write: None }
    }

    fn reset(&mut self) {
        self.data.clear();
        self.status = None;
        self.owed = 0;
        self.got.clear();
        self.write = None;
    }

    fn scsi(&mut self, cb: &[u8; 16]) -> Scsi {
        let count = self.blocks.count();
        let ro = if self.blocks.read_only() { 0x80 } else { 0 };
        let lba = u32::from_be_bytes([cb[2], cb[3], cb[4], cb[5]]);
        let n = u32::from(u16::from_be_bytes([cb[7], cb[8]]));
        match cb[0] {
            // TEST UNIT READY, START STOP UNIT, PREVENT REMOVAL, VERIFY, SYNCHRONIZE CACHE
            0x00 | 0x1B | 0x1E | 0x2F | 0x35 => Scsi::Nothing,
            // REQUEST SENSE
            0x03 => {
                let (key, asc) = std::mem::take(&mut self.sense);
                Scsi::Data(vec![0x70, 0, key, 0, 0, 0, 0, 10, 0, 0, 0, 0, asc, 0, 0, 0, 0, 0])
            }
            // INQUIRY: a removable disk
            0x12 => Scsi::Data([&[0, 0x80, 4, 2, 31, 0, 0, 0][..], b"Kode    USB drive       1.0 "].concat()),
            0x1A => Scsi::Data(vec![3, 0, ro, 0]),
            0x5A => Scsi::Data(vec![0, 6, 0, ro, 0, 0, 0, 0]),
            // READ FORMAT CAPACITIES
            0x23 => Scsi::Data(
                [&[0, 0, 0, 8][..], &count.to_be_bytes(), &(0x0200_0000 | BLOCK as u32).to_be_bytes()].concat(),
            ),
            // READ CAPACITY (10)
            0x25 => Scsi::Data([count.saturating_sub(1).to_be_bytes(), (BLOCK as u32).to_be_bytes()].concat()),
            // READ (10), WRITE (10)
            0x28 | 0x2A if u64::from(lba) + u64::from(n) > u64::from(count) => Scsi::Failed(ILLEGAL, 0x21),
            0x28 => {
                let mut data = vec![0; n as usize * BLOCK];
                match self.blocks.read(lba, &mut data) {
                    Ok(()) => Scsi::Data(data),
                    Err(_) => Scsi::Failed(0x03, 0x11), // medium error, unrecovered read
                }
            }
            0x2A if ro != 0 => Scsi::Failed(0x07, 0x27), // write protected
            0x2A => Scsi::Write(lba, n),
            _ => Scsi::Failed(ILLEGAL, 0x20),
        }
    }

    /// What the host sent; false for something that is not a command where
    /// one was due.
    fn out(&mut self, data: &[u8]) -> bool {
        if self.owed > 0 {
            let n = data.len().min(self.owed);
            self.got.extend(&data[..n]);
            self.owed -= n;
            if self.owed == 0 {
                let got = std::mem::take(&mut self.got);
                if let Some((lba, n)) = self.write.take() {
                    if self.blocks.write(lba, &got[..n]).is_err() {
                        self.sense = (0x03, 0x0C); // medium error, write error
                        if let Some(s) = &mut self.status {
                            s[12] = 1;
                        }
                    }
                }
            }
            return true;
        }
        let Ok(cbw) = <&[u8; 31]>::try_from(data) else { return false };
        if &cbw[..4] != b"USBC" {
            return false;
        }
        self.reset();
        let length = u32::from_le_bytes([cbw[8], cbw[9], cbw[10], cbw[11]]) as usize;
        let to_host = cbw[12] & 0x80 != 0;
        let mut cb = [0; 16];
        cb.copy_from_slice(&cbw[15..31]);
        let (mut moved, mut failed) = (0, false);
        match self.scsi(&cb) {
            Scsi::Nothing => {}
            Scsi::Failed(key, asc) => {
                self.sense = (key, asc);
                failed = true;
            }
            Scsi::Data(d) if to_host => {
                moved = d.len().min(length);
                self.data.extend(&d[..moved]);
            }
            Scsi::Write(lba, n) if !to_host => {
                moved = (n as usize * BLOCK).min(length);
                self.write = Some((lba, moved));
            }
            // The host and the command do not agree on which way the data goes.
            Scsi::Data(_) | Scsi::Write(..) => {
                self.sense = (ILLEGAL, 0x24);
                failed = true;
            }
        }
        if to_host {
            // Short of what the host waits for, zeros: it is told how many by the residue.
            self.data.resize(length, 0);
        } else {
            self.owed = length;
        }
        let mut s = [0; 13];
        s[..4].copy_from_slice(b"USBS");
        s[4..8].copy_from_slice(&cbw[4..8]);
        s[8..12].copy_from_slice(&((length - moved) as u32).to_le_bytes());
        s[12] = u8::from(failed);
        self.status = Some(s);
        true
    }

    fn input(&mut self, room: usize) -> Option<Vec<u8>> {
        if !self.data.is_empty() {
            return Some(self.data.drain(..self.data.len().min(room)).collect());
        }
        if self.owed > 0 {
            return None;
        }
        self.status.take().map(|s| s[..s.len().min(room)].to_vec())
    }
}
