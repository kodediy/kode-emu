//! A phone, or any reader, held to the Kode Dot while it plays a card: its
//! field comes, it looks for a card as phones do (ISO 14443-A, then FeliCa),
//! reads what the card says, and stays there asking whether it is still there.

use super::air::{Frame, Tech};
use super::ndef;

/// What a phone has read off the Kode Dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The number it saw.
    pub uid: Vec<u8>,
    /// ISO 14443-A's SAK; None, a FeliCa.
    pub sak: Option<u8>,
    /// The text or the link, if it got to one.
    pub says: Option<String>,
}

const MS: u64 = 13_560;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// The field is off until then.
    Away,
    /// It just came: a card needs 5 ms of it.
    Warming,
    Woken,
    Colliding(u8),
    Selecting(u8),
    Rats,
    /// Which command of the application's has been sent.
    Iso(u8),
    /// The capability container, then the pages from this one.
    Two(u8),
    Polling,
    /// A FeliCa's blocks from this one, of so many bytes in all.
    Three(u16, usize),
    /// Everything read: asking whether it is still there.
    Held,
    Resting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone {
    step: Step,
    /// When it goes on, or gives up on an answer.
    at: u64,
    uid: Vec<u8>,
    sak: Option<u8>,
    got: Vec<u8>,
    size: usize,
    block: u8,
    apdu: Vec<u8>,
    told: Option<Reading>,
}

/// What it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Field(bool),
    Send(Frame),
    Read(Reading),
}

/// …and when.
pub type Timed = (u64, Act);

impl Phone {
    /// One that arrives now.
    pub fn new(now: u64) -> Phone {
        Phone {
            step: Step::Away,
            at: now,
            uid: vec![],
            sak: None,
            got: vec![],
            size: 0,
            block: 0,
            apdu: vec![],
            told: None,
        }
    }

    pub fn next(&self) -> u64 {
        self.at
    }

    /// It sends this, and waits so long after its end for an answer.
    fn ask(&mut self, now: u64, step: Step, f: Frame, wait: u64) -> Vec<Timed> {
        (self.step, self.at) = (step, now + f.time() + wait);
        vec![(now, Act::Send(f))]
    }

    fn crc(&mut self, now: u64, step: Step, d: &[u8], wait: u64) -> Vec<Timed> {
        self.ask(now, step, Frame::crc(Tech::A, d), wait)
    }

    /// Its time came: what it waited for did not.
    pub fn due(&mut self, now: u64) -> Vec<Timed> {
        match self.step {
            Step::Away => {
                (self.step, self.at) = (Step::Warming, now + 5 * MS + MS / 10);
                vec![(now, Act::Field(true))]
            }
            Step::Warming => {
                (self.uid, self.sak, self.got) = (vec![], None, vec![]);
                self.ask(now, Step::Woken, Frame::short(7, 0x52), MS / 2)
            }
            Step::Resting if self.sak.is_some_and(|s| s & 0x20 != 0) => {
                let nak = [0xB2 | self.block];
                self.crc(now, Step::Held, &nak, 40 * MS)
            }
            Step::Resting if self.sak == Some(0) => self.crc(now, Step::Held, &[0x30, 0x00], 10 * MS),
            // Nothing of ISO 14443-A there: FeliCa.
            Step::Woken => {
                let f = Frame::crc(Tech::F, &[6, 0x00, 0xFF, 0xFF, 1, 0]).at(1);
                self.ask(now, Step::Polling, f, 4 * MS)
            }
            // It could not go on: what it saw is what it says.
            Step::Selecting(_) | Step::Colliding(_) | Step::Polling | Step::Held | Step::Resting => {
                if self.step != Step::Resting {
                    self.told = None;
                }
                (self.step, self.at) = (Step::Away, now + 150 * MS);
                vec![(now, Act::Field(false))]
            }
            _ => self.done(now, None),
        }
    }

    /// The end of a reading: told, if it is news.
    fn done(&mut self, now: u64, says: Option<String>) -> Vec<Timed> {
        (self.step, self.at) = (Step::Resting, now + 125 * MS);
        let r = Reading { uid: self.uid.clone(), sak: self.sak, says };
        if self.told.as_ref() == Some(&r) {
            return vec![];
        }
        self.told = Some(r.clone());
        vec![(now, Act::Read(r))]
    }

    /// A card's answer ends now.
    pub fn hear(&mut self, now: u64, f: &Frame) -> Vec<Timed> {
        if f.tech == Tech::F {
            return self.felica(now, f);
        }
        if f.tech != Tech::A || !f.parity_holds() {
            return vec![];
        }
        // It waits a moment before what it asks next.
        let now = now + 1200;
        let data = Tech::A.checked(&f.bytes).unwrap_or(&[]).to_vec();
        match self.step.clone() {
            Step::Woken if f.bytes.len() == 2 => {
                self.ask(now, Step::Colliding(0), Frame::new(Tech::A, vec![0x93, 0x20]), MS / 2)
            }
            Step::Colliding(n) if f.bytes.len() == 5 && f.bytes.iter().fold(0, |a, b| a ^ b) == 0 => {
                let ct = usize::from(f.bytes[0] == 0x88);
                self.uid.extend(&f.bytes[ct..4]);
                let d = [&[0x93 + 2 * n, 0x70], &f.bytes[..]].concat();
                self.crc(now, Step::Selecting(n), &d, MS / 2)
            }
            Step::Selecting(n) if data.len() == 1 => {
                if data[0] & 0x04 != 0 && n < 2 {
                    let f = Frame::new(Tech::A, vec![0x95 + 2 * n, 0x20]);
                    return self.ask(now, Step::Colliding(n + 1), f, MS / 2);
                }
                self.sak = Some(data[0]);
                if data[0] & 0x20 != 0 {
                    self.crc(now, Step::Rats, &[0xE0, 0x80], 6 * MS)
                } else if data[0] == 0 {
                    self.crc(now, Step::Two(3), &[0x30, 3], 10 * MS)
                } else {
                    self.done(now, None)
                }
            }
            Step::Two(page) if data.len() == 16 => {
                if page == 3 {
                    if data[0] != 0xE1 {
                        return self.done(now, None);
                    }
                    self.size = usize::from(data[2]) * 8;
                    self.got = data[4..].to_vec();
                } else {
                    self.got.extend(data);
                }
                let whole = ndef::from_tlv(&self.got).map(ndef::says);
                match whole {
                    Some(says) => self.done(now, says),
                    None if self.got.len() >= self.size => self.done(now, None),
                    None => {
                        let page = page + 4;
                        self.crc(now, Step::Two(page), &[0x30, page], 10 * MS)
                    }
                }
            }
            Step::Held if !f.bytes.is_empty() => {
                (self.step, self.at) = (Step::Resting, now + 125 * MS);
                vec![]
            }
            Step::Rats if data.len() > 1 => {
                self.block = 0;
                self.command(now, 0, &[0x00, 0xA4, 0x04, 0x00, 0x07, 0xD2, 0x76, 0x00, 0x00, 0x85, 0x01, 0x01, 0x00])
            }
            Step::Iso(n) if !data.is_empty() => self.block_in(now, n, &data),
            _ => vec![],
        }
    }

    fn command(&mut self, now: u64, n: u8, apdu: &[u8]) -> Vec<Timed> {
        self.apdu.clear();
        let d = [&[0x02 | self.block], apdu].concat();
        self.crc(now, Step::Iso(n), &d, 40 * MS)
    }

    fn block_in(&mut self, now: u64, n: u8, d: &[u8]) -> Vec<Timed> {
        if d[0] & 0xF7 == 0xF2 {
            // It asks for more time, and gets it.
            let more = u64::from(d.get(1).map_or(1, |m| m & 0x3F).max(1));
            return self.crc(now, Step::Iso(n), d, 40 * MS * more);
        }
        if d[0] & 0xE2 != 0x02 || d[0] & 1 != self.block {
            return vec![];
        }
        self.block ^= 1;
        self.apdu.extend(&d[1..]);
        if d[0] & 0x10 != 0 {
            let ack = [0xA2 | self.block];
            return self.crc(now, Step::Iso(n), &ack, 40 * MS);
        }
        let Some(said) = self.apdu.strip_suffix(&[0x90, 0x00]).map(<[u8]>::to_vec) else { return self.done(now, None) };
        match n {
            0 => self.command(now, 1, &[0x00, 0xA4, 0x00, 0x0C, 0x02, 0xE1, 0x03]),
            1 => self.command(now, 2, &[0x00, 0xB0, 0, 0, 15]),
            2 if said.len() >= 15 => {
                self.size = usize::from(u16::from_be_bytes([said[3], said[4]])).clamp(1, 255);
                self.command(now, 3, &[0x00, 0xA4, 0x00, 0x0C, 0x02, said[9], said[10]])
            }
            3 => {
                self.got.clear();
                self.command(now, 4, &[0x00, 0xB0, 0, 0, 2])
            }
            4 | 5 if !said.is_empty() => {
                self.got.extend(said);
                let whole = match self.got[..] {
                    [a, b, ..] => 2 + usize::from(u16::from_be_bytes([a, b])),
                    _ => 2,
                };
                if self.got.len() >= whole {
                    let says = ndef::says(&self.got[2..]);
                    return self.done(now, says);
                }
                let at = (self.got.len() as u16).to_be_bytes();
                let n = (whole - self.got.len()).min(self.size) as u8;
                self.command(now, 5, &[0x00, 0xB0, at[0], at[1], n])
            }
            _ => self.done(now, None),
        }
    }

    fn felica(&mut self, now: u64, f: &Frame) -> Vec<Timed> {
        let Some(d) = Tech::F.checked(&f.bytes) else { return vec![] };
        let now = now + 8 * 1024;
        let read = |s: &Phone, from: u16, n: u8| {
            let mut c = vec![0, 0x06];
            c.extend(&s.uid);
            c.extend([1, 0x0B, 0x00, n]);
            c.extend((from..from + u16::from(n)).flat_map(|b| [0x80, b as u8]));
            c[0] = c.len() as u8;
            Frame::crc(Tech::F, &c).at(1)
        };
        match self.step {
            Step::Polling if d.len() >= 18 && d[1] == 0x01 => {
                self.uid = d[2..10].to_vec();
                let f = read(self, 0, 1);
                self.ask(now, Step::Three(0, 0), f, 20 * MS)
            }
            Step::Three(from, size) if d.len() > 13 && d[1] == 0x07 && d[10] == 0 => {
                let data = &d[13..];
                let (next, size) = if from == 0 && data.len() >= 16 {
                    self.got.clear();
                    (1, u32::from_be_bytes([0, data[11], data[12], data[13]]) as usize)
                } else {
                    self.got.extend(data);
                    (from + (data.len() / 16) as u16, size)
                };
                if self.got.len() >= size {
                    let says = ndef::says(&self.got[..size]);
                    return self.done(now, says);
                }
                let f = read(self, next, 1);
                self.ask(now, Step::Three(next, size), f, 20 * MS)
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::air::Answer;
    use super::super::tag::Tag;
    use super::*;

    /// A phone and a card, with no Kode Dot in between: what it reads.
    fn reads(mut card: Tag) -> Vec<Reading> {
        let (mut phone, mut read) = (Phone::new(0), vec![]);
        while phone.next() < 400 * MS {
            let now = phone.next();
            let mut todo = phone.due(now);
            while let Some((at, act)) = todo.pop() {
                match act {
                    Act::Field(false) => card.unpowered(),
                    Act::Field(true) => {}
                    Act::Read(r) => read.push(r),
                    Act::Send(f) => {
                        if let Some(Answer { after, frame }) = card.hear(&f) {
                            todo.extend(phone.hear(at + f.time() + after + frame.time(), &frame));
                        }
                    }
                }
            }
        }
        read
    }

    #[test]
    fn a_phone_reads_what_each_card_says_once() {
        let long = "k".repeat(600);
        for (kind, uid, says) in [
            ("ntag213", vec![4, 1, 2, 3, 4, 5, 6], "hola"),
            ("ntag216", vec![4, 1, 2, 3, 4, 5, 6], &long[..]),
            ("type4a", vec![4, 1, 2, 3, 4, 5, 6], &long[..]),
            ("type4a", vec![1, 2, 3, 4], "https://kode.diy"),
            ("felica", vec![2, 0xFE, 1, 2, 3, 4, 5, 6], "hola, Felica, que tal estamos"),
        ] {
            let r = reads(Tag::of(kind, uid.clone(), Some(says)).unwrap());
            assert_eq!(r.len(), 1, "{kind}: {r:?}");
            assert_eq!((r[0].uid.clone(), r[0].says.as_deref()), (uid, Some(says)), "{kind}");
        }
        let r = reads(Tag::of("classic1k", vec![1, 2, 3, 4], Some("hidden")).unwrap());
        assert_eq!(r, [Reading { uid: vec![1, 2, 3, 4], sak: Some(8), says: None }], "it has no key for it");
    }
}
