//! What is plugged into the Kode Dot's USB-C, asked as a host asks it.

use std::io;
use std::sync::{Arc, Mutex};

use cosim::{usb_reply, Message, Payload, UsbReply, UsbToken};
use kodedot_usb::gadget::{Act, Blocks, Gadget, Kind, News, BLOCK};
use kodedot_usb::hid;

/// A host's end: it sends tokens and reads the answers.
struct Host {
    device: Gadget,
    now: u64,
    id: u64,
    address: u8,
}

impl Host {
    fn on(kind: Kind) -> Host {
        let mut h = Host { device: Gadget::new(kind), now: 1_000, id: 0, address: 0 };
        assert!(h.say(Payload::UsbPort { powered: true, resets: 1 }).is_empty());
        h
    }

    /// Enumerated as a host does: its address, then its configuration.
    fn set_up(kind: Kind) -> Host {
        let mut h = Host::on(kind);
        assert_eq!(h.control([0, 5, 9, 0, 0, 0, 0, 0], &[]), Some(vec![]));
        h.address = 9;
        assert_eq!(h.control([0, 9, 1, 0, 0, 0, 0, 0], &[]), Some(vec![]));
        assert_eq!(h.device.news(), vec![News::InUse(true)]);
        h
    }

    fn say(&mut self, payload: Payload) -> Vec<Vec<u8>> {
        self.device.said(&Message { sim_time_ns: self.now, payload })
    }

    fn token(&mut self, t: UsbToken) -> Vec<Vec<u8>> {
        self.id += 1;
        self.say(Payload::UsbToken(UsbToken { id: self.id, address: self.address, ..t }))
    }

    /// The answer to a token as (stalled, data); None while there is none.
    fn asked(&mut self, t: UsbToken) -> Option<Result<Vec<u8>, UsbReply>> {
        let got = self.token(t).pop()?;
        Some(self.read(&got))
    }

    fn read(&self, got: &[u8]) -> Result<Vec<u8>, UsbReply> {
        for r in [UsbReply::Stall, UsbReply::Silence, UsbReply::Ack(vec![])] {
            if got == usb_reply(self.now, self.id, &r) {
                return if matches!(r, UsbReply::Ack(_)) { Ok(vec![]) } else { Err(r) };
            }
        }
        // An answer with data: the data is what makes it equal.
        let at = (1..got.len())
            .find(|n| got == usb_reply(self.now, self.id, &UsbReply::Ack(got[got.len() - n..].to_vec())))
            .expect("an answer to this token");
        Ok(got[got.len() - at..].to_vec())
    }

    /// A control transfer: its data, or None when it stalled.
    fn control(&mut self, setup: [u8; 8], data: &[u8]) -> Option<Vec<u8>> {
        assert_eq!(self.asked(UsbToken { setup: setup.to_vec(), ..UsbToken::default() }), Some(Ok(vec![])));
        let mut got = vec![];
        if setup[0] & 0x80 != 0 {
            let want = u16::from_le_bytes([setup[6], setup[7]]) as usize;
            loop {
                let t = UsbToken { endpoint: 0x80, length: 64, ..UsbToken::default() };
                let piece = self.asked(t)?.ok()?;
                got.extend(&piece);
                if piece.len() < 64 || got.len() >= want {
                    break;
                }
            }
            self.asked(UsbToken::default())?.ok()?;
        } else {
            if !data.is_empty() {
                self.asked(UsbToken { data: data.to_vec(), ..UsbToken::default() })?.ok()?;
            }
            self.asked(UsbToken { endpoint: 0x80, length: 64, ..UsbToken::default() })?.ok()?;
        }
        Some(got)
    }

    fn input(&mut self, endpoint: u8, length: u32) -> Option<Result<Vec<u8>, UsbReply>> {
        self.asked(UsbToken { endpoint, length, ..UsbToken::default() })
    }

    fn output(&mut self, endpoint: u8, data: &[u8]) -> Result<Vec<u8>, UsbReply> {
        self.asked(UsbToken { endpoint, data: data.to_vec(), ..UsbToken::default() }).unwrap()
    }

    fn descriptor(&mut self, kind: u8, index: u8) -> Option<Vec<u8>> {
        self.control([0x80, 6, index, kind, 0, 0, 0xFF, 0], &[])
    }
}

#[derive(Clone)]
struct Memory(Arc<Mutex<Vec<u8>>>, bool);

impl Memory {
    fn of(blocks: usize) -> Memory {
        Memory(Arc::new(Mutex::new((0..blocks * BLOCK).map(|i| (i / BLOCK) as u8).collect())), false)
    }
}

impl Blocks for Memory {
    fn count(&self) -> u32 {
        (self.0.lock().unwrap().len() / BLOCK) as u32
    }
    fn read_only(&self) -> bool {
        self.1
    }
    fn read(&mut self, lba: u32, into: &mut [u8]) -> io::Result<()> {
        let at = lba as usize * BLOCK;
        into.copy_from_slice(&self.0.lock().unwrap()[at..at + into.len()]);
        Ok(())
    }
    fn write(&mut self, lba: u32, from: &[u8]) -> io::Result<()> {
        let at = lba as usize * BLOCK;
        self.0.lock().unwrap()[at..at + from.len()].copy_from_slice(from);
        Ok(())
    }
}

fn command(length: u32, to_host: bool, cb: &[u8]) -> Vec<u8> {
    let mut c = b"USBC\x01\x02\x03\x04".to_vec();
    c.extend(length.to_le_bytes());
    c.extend([if to_host { 0x80 } else { 0 }, 0, cb.len() as u8]);
    c.extend(cb);
    c.resize(31, 0);
    c
}

/// A command's status: the residue, and whether it failed.
fn status(csw: &[u8]) -> (u32, bool) {
    assert_eq!((csw.len(), &csw[..8]), (13, &b"USBS\x01\x02\x03\x04"[..]));
    (u32::from_le_bytes(csw[8..12].try_into().unwrap()), csw[12] != 0)
}

#[test]
fn each_kind_says_what_it_is_and_that_it_feeds_itself() {
    let kinds = [
        (Kind::Keyboard, (3, 1, 1)),
        (Kind::Mouse, (3, 1, 2)),
        (Kind::Disk(Box::new(Memory::of(8))), (8, 6, 0x50)),
        (Kind::Serial { echo: true }, (2, 2, 1)),
    ];
    for (kind, class) in kinds {
        let mut h = Host::on(kind);
        let d = h.descriptor(1, 0).unwrap();
        assert_eq!((d.len(), d[0], d[7]), (18, 18, 64));
        let c = h.descriptor(2, 0).unwrap();
        assert_eq!(usize::from(u16::from_le_bytes([c[2], c[3]])), c.len(), "wTotalLength");
        assert_eq!((c[7], c[8]), (0xC0, 0), "self-powered, and draws nothing");
        assert_eq!((c[14], c[15], c[16]), class);
        // Its parts fill it exactly.
        let mut at = 0;
        while at < c.len() {
            at += usize::from(c[at]);
        }
        assert_eq!(at, c.len());
        assert!(h.descriptor(3, 2).is_some() && h.descriptor(3, 0) == Some(vec![4, 3, 9, 4]));
        assert_eq!((h.descriptor(3, 9), h.descriptor(6, 0)), (None, None), "no such string, no high speed");
        assert_eq!(h.control([0x80, 0, 0, 0, 0, 0, 2, 0], &[]), Some(vec![1, 0]));
    }
}

#[test]
fn it_answers_only_its_own_address_and_a_bus_reset_takes_it_away() {
    let mut h = Host::set_up(Kind::Keyboard);
    h.address = 0;
    assert_eq!(h.input(0x81, 8), Some(Err(UsbReply::Silence)));
    h.address = 9;
    assert_eq!(h.input(0x82, 8), Some(Err(UsbReply::Silence)), "no such endpoint");
    h.say(Payload::UsbPort { powered: true, resets: 2 });
    assert_eq!(h.device.news(), vec![News::InUse(false)]);
    assert_eq!(h.input(0x81, 8), Some(Err(UsbReply::Silence)));
    h.address = 0;
    assert!(h.descriptor(1, 0).is_some());
}

#[test]
fn a_keyboard_types_what_it_is_told_a_key_at_a_time() {
    let mut h = Host::set_up(Kind::Keyboard);
    let layout = h.control([0x81, 6, 0, 0x22, 0, 0, 0xFF, 0], &[]).unwrap();
    assert!(hid::Descriptor::parse(&layout).unwrap().keyboard());
    assert_eq!(h.input(0x81, 8), None, "nothing typed: the token waits");
    assert!(h.device.act(Act::Type("aB?".into())).is_empty(), "nor right after it was set up");
    let mut reports = vec![];
    for _ in 0..2000 {
        h.now += 1_000_000;
        for r in h.say(Payload::Other) {
            reports.push((h.now, h.read(&r).unwrap()));
            h.input(0x81, 8);
        }
    }
    let down: Vec<_> = reports.iter().map(|(_, r)| (r[0], r[2])).collect();
    assert_eq!(down, [(0, 4), (0, 0), (2, 5), (0, 0), (2, 56), (0, 0)]);
    assert!(reports.windows(2).all(|w| w[1].0 - w[0].0 >= 15_000_000));
}

#[test]
fn a_mouse_goes_as_far_as_it_is_told_in_steps_a_report_can_carry() {
    let mut h = Host::set_up(Kind::Mouse);
    let layout = h.control([0x81, 6, 0, 0x22, 0, 0, 0xFF, 0], &[]).unwrap();
    assert!(hid::Descriptor::parse(&layout).unwrap().mouse());
    h.device.act(Act::Mouse { buttons: 1, x: 300, y: -5, wheel: 1 });
    let (mut x, mut y, mut wheel) = (0, 0, 0);
    for _ in 0..3 {
        let r = h.input(0x81, 8).unwrap().unwrap();
        assert_eq!((r.len(), r[0]), (4, 1));
        x += i32::from(r[1] as i8);
        y += i32::from(r[2] as i8);
        wheel += i32::from(r[3] as i8);
    }
    assert_eq!((x, y, wheel), (300, -5, 1));
    assert_eq!(h.input(0x81, 8), None);
}

#[test]
fn a_disk_is_read_and_written_with_its_status_after_the_data() {
    let m = Memory::of(300);
    let mut h = Host::set_up(Kind::Disk(Box::new(m.clone())));
    assert_eq!(h.control([0xA1, 0xFE, 0, 0, 0, 0, 1, 0], &[]), Some(vec![0]));
    h.output(1, &command(8, true, &[0x25])).unwrap();
    assert_eq!(h.input(0x81, 64), Some(Ok([[0, 0, 1, 43], [0, 0, 2, 0]].concat())), "READ CAPACITY");
    assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (0, false));
    // Two blocks from 7, in pieces.
    h.output(1, &command(1024, true, &[0x28, 0, 0, 0, 0, 7, 0, 0, 2])).unwrap();
    let mut got = h.input(0x81, 640).unwrap().unwrap();
    got.extend(h.input(0x81, 640).unwrap().unwrap());
    assert_eq!(got, [vec![7; 512], vec![8; 512]].concat());
    assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (0, false));
    // One block to 299, in two pieces; its status only once all of it is in.
    h.output(1, &command(512, false, &[0x2A, 0, 0, 0, 1, 43, 0, 0, 1])).unwrap();
    h.output(1, &[0xAA; 256]).unwrap();
    assert_eq!(h.input(0x81, 64), None);
    let waited = h.id;
    let answers = h.token(UsbToken { endpoint: 1, data: vec![0xBB; 256], ..UsbToken::default() });
    assert_eq!(answers.len(), 2, "the data taken, and the status the host was waiting for");
    h.id = waited;
    assert_eq!(status(&h.read(&answers[1]).unwrap()), (0, false));
    let b = m.0.lock().unwrap()[299 * BLOCK..].to_vec();
    assert_eq!(b, [vec![0xAA; 256], vec![0xBB; 256]].concat());
}

#[test]
fn a_disk_says_no_and_why() {
    let mut m = Memory::of(16);
    m.1 = true;
    let mut h = Host::set_up(Kind::Disk(Box::new(m)));
    let sense = |h: &mut Host| {
        h.output(1, &command(18, true, &[0x03])).unwrap();
        let s = h.input(0x81, 64).unwrap().unwrap();
        assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (0, false));
        (s[2], s[12])
    };
    // Past its end: zeros, a residue of all of it, and the sense.
    h.output(1, &command(512, true, &[0x28, 0, 0, 0, 0, 16, 0, 0, 1])).unwrap();
    assert_eq!(h.input(0x81, 512), Some(Ok(vec![0; 512])));
    assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (512, true));
    assert_eq!((sense(&mut h), sense(&mut h)), ((5, 0x21), (0, 0)));
    // Write-protected: the data is heard out and goes nowhere.
    h.output(1, &command(512, false, &[0x2A, 0, 0, 0, 0, 0, 0, 0, 1])).unwrap();
    h.output(1, &[1; 512]).unwrap();
    assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (512, true));
    assert_eq!(sense(&mut h), (7, 0x27));
    // Not a command: halted until the host resets it.
    assert_eq!(h.output(1, b"hello"), Err(UsbReply::Stall));
    assert_eq!(h.input(0x81, 64), Some(Err(UsbReply::Stall)));
    h.control([0x21, 0xFF, 0, 0, 0, 0, 0, 0], &[]).unwrap();
    h.control([0x02, 1, 0, 0, 0x81, 0, 0, 0], &[]).unwrap();
    h.control([0x02, 1, 0, 0, 0x01, 0, 0, 0], &[]).unwrap();
    h.output(1, &command(0, false, &[0x00])).unwrap();
    assert_eq!(status(&h.input(0x81, 64).unwrap().unwrap()), (0, false));
}

#[test]
fn a_serial_port_speaks_once_it_is_open() {
    let mut h = Host::set_up(Kind::Serial { echo: false });
    let line = [0x80, 0x25, 0, 0, 0, 0, 8];
    h.control([0x21, 0x20, 0, 0, 0, 0, 7, 0], &line).unwrap();
    assert_eq!(h.control([0xA1, 0x21, 0, 0, 0, 0, 7, 0], &[]), Some(line.to_vec()));
    h.device.act(Act::Send(vec![b'x'; 64]));
    h.control([0x21, 0x22, 3, 0, 0, 0, 0, 0], &[]).unwrap();
    assert_eq!(h.input(0x82, 512), Some(Ok(vec![b'x'; 64])));
    assert_eq!(h.input(0x82, 512), Some(Ok(vec![])), "a run of whole packets ends with an empty one");
    h.output(2, b"hello").unwrap();
    assert_eq!(h.device.news(), vec![News::Serial(b"hello".to_vec())]);
    assert_eq!(h.input(0x82, 512), None, "it does not echo");
    let mut shut = Host::set_up(Kind::Serial { echo: false });
    shut.device.act(Act::Send(b"early".to_vec()));
    assert_eq!(shut.input(0x82, 512), None, "nobody has it open");
    let mut e = Host::set_up(Kind::Serial { echo: true });
    e.control([0x21, 0x22, 1, 0, 0, 0, 0, 0], &[]).unwrap();
    e.output(2, b"hello").unwrap();
    assert_eq!(e.input(0x82, 512), Some(Ok(b"hello".to_vec())));
}
