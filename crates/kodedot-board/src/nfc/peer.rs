//! Another device of NFCIP-1 (ISO/IEC 18092) held to the Kode Dot, in its
//! active mode: whoever speaks has its field on, and turns it off to listen.
//! It waits to be called, or calls; it says its text, and hears the other's.
//! What they exchange goes in the frames of NFC-DEP, one to a side.

use super::air::{Frame, Tech};
use super::phone::{Act, Reading, Timed};

const MS: u64 = 13_560;
/// How long after the other's field goes its own comes, and how long this is
/// on before it speaks (by the standard, more than 1024/fc), and after.
const T_ADT: u64 = 768;
const T_GUARD: u64 = 4_096;
const T_OFF: u64 = 1_024;
/// The same for who calls, whose field the other had not seen: 5 ms at least.
const T_FIRST: u64 = 6 * MS;
/// Its number.
const ID: [u8; 10] = [0x01, 0xFE, 0x4B, 0x4F, 0x44, 0x45, 0x50, 0x45, 0x45, 0x52];

/// Where one that calls is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Its field off, until it calls again.
    Away,
    Calling,
    Saying,
    Leaving,
    /// It has said it, and been heard.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    text: Vec<u8>,
    /// It calls; else it waits to be called.
    starts: bool,
    /// The rate it calls at, as in a frame.
    rate: u8,
    step: Step,
    at: Option<u64>,
    /// What it says when the other's field goes.
    says: Option<Frame>,
    /// The other's number, and what it has said so far.
    id: Vec<u8>,
    got: Vec<u8>,
    /// Its text has gone.
    said: bool,
    did: Option<u8>,
}

impl Peer {
    /// One that arrives now. @rate: 0, 106 kbit/s; 1, 212; 2, 424.
    pub fn new(now: u64, text: &str, starts: bool, rate: u8) -> Peer {
        Peer {
            text: text.bytes().take(200).collect(),
            starts,
            rate,
            step: Step::Away,
            at: starts.then_some(now),
            says: None,
            id: vec![],
            got: vec![],
            said: false,
            did: None,
        }
    }

    /// When it goes on by itself.
    pub fn next(&self) -> Option<u64> {
        self.at
    }

    /// @data in a transport frame: its length before it and its CRC after,
    /// with a byte of start at 106 kbit/s.
    fn frame(&self, data: &[u8]) -> Frame {
        let body = [&[data.len() as u8 + 1], data].concat();
        if self.rate == 0 {
            Frame::crc(Tech::A, &[&[0xF0], &body[..]].concat())
        } else {
            Frame::crc(Tech::F, &body).at(self.rate)
        }
    }

    /// The data of the other's frame.
    fn data(f: &Frame) -> Option<Vec<u8>> {
        let whole = f.tech.checked(&f.bytes)?;
        let body = match f.tech {
            Tech::A if f.last == 0 && f.parity_holds() => whole.strip_prefix(&[0xF0])?,
            Tech::F => whole,
            _ => return None,
        };
        let (len, data) = body.split_first()?;
        (usize::from(*len) == body.len()).then(|| data.to_vec())
    }

    /// Its field on, what it says, and off.
    fn speak(&mut self, now: u64, guard: u64, f: Frame) -> Vec<Timed> {
        let from = now + guard;
        let off = from + f.time() + T_OFF;
        if self.starts {
            // An app has more to do before it answers what it was told.
            let waits = if self.step == Step::Calling { 60 } else { 300 };
            self.at = Some(off + waits * MS);
        }
        vec![(now, Act::Field(true)), (from, Act::Send(f)), (off, Act::Field(false))]
    }

    /// Its time came: it calls, for the first time or because nobody answered.
    pub fn due(&mut self, now: u64) -> Vec<Timed> {
        if self.step != Step::Away {
            (self.step, self.at) = (Step::Away, Some(now + 300 * MS));
            return vec![];
        }
        (self.step, self.said, self.got, self.says) = (Step::Calling, false, vec![], None);
        let f = self.frame(&[&[0xD4, 0x00], &ID[..], &[0, 0, 0, 0x30]].concat());
        self.speak(now, T_FIRST, f)
    }

    /// The other's field came or went. When it goes, it is its turn.
    pub fn field(&mut self, now: u64, on: bool) -> Vec<Timed> {
        if on {
            return vec![];
        }
        match self.says.take() {
            Some(f) => self.speak(now + T_ADT, T_GUARD, f),
            None => vec![],
        }
    }

    /// The other's frame ends now.
    pub fn hear(&mut self, now: u64, f: &Frame) -> Vec<Timed> {
        let Some(d) = Peer::data(f).filter(|d| d.len() >= 2) else { return vec![] };
        if !self.starts {
            self.rate = f.rate;
        }
        match (self.starts, d[0], d[1]) {
            (false, 0xD4, _) => self.asked(now, &d[1..]),
            (true, 0xD5, _) => self.answered(now, &d[1..]),
            _ => vec![],
        }
    }

    /// It was called: what it will answer once the other's field goes.
    fn asked(&mut self, now: u64, d: &[u8]) -> Vec<Timed> {
        let mut acts = vec![];
        let did = |d: &[u8], at: usize| d.get(at).copied().into_iter().collect::<Vec<_>>();
        let answer = match d[0] {
            // ATR_REQ: its number, and what it can do.
            0x00 if d.len() >= 15 => {
                (self.id, self.said, self.got) = (d[1..11].to_vec(), false, vec![]);
                self.did = Some(d[11]).filter(|d| *d > 0);
                [&[0x01], &ID[..], &[d[11], 0, 0, 0x09, 0x30]].concat()
            }
            // WUP_REQ, of the one it knew.
            0x02 if d.len() >= 11 && d[1..11] == ID => [&[0x03], &did(d, 11)[..]].concat(),
            0x04 if d.len() >= 4 => vec![0x05, d[1]],
            0x06 => match self.block(d) {
                Some((pfb, said)) => {
                    if !said.is_empty() {
                        self.got.extend(said);
                    }
                    if pfb & 0xE0 == 0 && pfb & 0x10 == 0 && !self.got.is_empty() {
                        let says = String::from_utf8_lossy(&std::mem::take(&mut self.got)).into_owned();
                        acts.push((now, Act::Read(Reading { uid: self.id.clone(), sak: None, says: Some(says) })));
                    }
                    self.block_out(0x07, pfb)
                }
                None => return vec![],
            },
            0x08 | 0x0A => [&[d[0] + 1], &did(d, 1)[..]].concat(),
            _ => return vec![],
        };
        // The new rate begins after this answer: it speaks as it is spoken to.
        self.says = Some(self.frame(&[&[0xD5], &answer[..]].concat()));
        acts
    }

    /// A DEP's PFB and data: the device's number, if it goes, is its own.
    fn block(&self, d: &[u8]) -> Option<(u8, Vec<u8>)> {
        let pfb = *d.get(1)?;
        let mut at = 2;
        if pfb & 0x04 != 0 {
            if self.did != d.get(at).copied() {
                return None;
            }
            at += 1;
        }
        at += usize::from(pfb & 0x08 != 0);
        Some((pfb, d.get(at..)?.to_vec()))
    }

    /// The answer to a block: its text the first time, and then nothing more
    /// than that it is there.
    fn block_out(&mut self, code: u8, pfb: u8) -> Vec<u8> {
        let did: Vec<u8> = self.did.filter(|_| pfb & 0x04 != 0).into_iter().collect();
        let (say, body) = match pfb & 0xE0 {
            // More of the same is to come: only that it was heard.
            0x00 if pfb & 0x10 != 0 => (0x40 | pfb & 0x07, vec![]),
            0x00 => {
                let body = if self.said { vec![] } else { self.text.clone() };
                self.said = true;
                (pfb & 0x07, body)
            }
            // It is asked whether it is there, or for the last again.
            0x80 => (pfb & 0xF7, vec![]),
            _ => (pfb & 0x07, self.text.clone()),
        };
        [&[code, say], &did[..], &body].concat()
    }

    /// The one it called answers.
    fn answered(&mut self, now: u64, d: &[u8]) -> Vec<Timed> {
        let more = |n: u8, body: &[u8]| [&[0xD4, 0x06, n], body].concat();
        let next = match (self.step, d[0]) {
            (Step::Calling, 0x01) if d.len() >= 11 => {
                self.id = d[1..11].to_vec();
                self.step = Step::Saying;
                more(0, &self.text.clone())
            }
            (Step::Saying, 0x07) if d.len() >= 2 => match d[1] {
                // It asks for time.
                p if p & 0xF0 == 0x90 => [&[0xD4, 0x06], &d[1..]].concat(),
                p if p & 0xE0 == 0 => {
                    self.got.extend(&d[2..]);
                    if p & 0x10 != 0 {
                        more(0x40 | (p + 1) & 3, &[])
                    } else {
                        self.step = Step::Leaving;
                        vec![0xD4, 0x0A]
                    }
                }
                _ => return vec![],
            },
            (Step::Leaving, 0x0B) => {
                (self.step, self.at) = (Step::Done, None);
                let says = String::from_utf8_lossy(&self.got).into_owned();
                return vec![(now, Act::Read(Reading { uid: self.id.clone(), sak: None, says: Some(says) }))];
            }
            _ => return vec![],
        };
        self.says = Some(self.frame(&next));
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One that calls and one that waits, with nothing in between.
    #[test]
    fn two_of_them_tell_each_other_what_they_say() {
        for rate in 0..3 {
            let mut all = [Peer::new(0, "hello", true, rate), Peer::new(0, "hi", false, 0)];
            let mut read = [vec![], vec![]];
            let mut todo: Vec<(u64, usize, Act)> = vec![];
            for _ in 0..200 {
                todo.sort_by_key(|t| (t.0, t.1));
                let next = todo.first().map_or(u64::MAX, |t| t.0);
                if let Some(at) = all[0].next().filter(|at| *at < next) {
                    todo.extend(all[0].due(at).into_iter().map(|(t, a)| (t, 0, a)));
                    continue;
                }
                if todo.is_empty() {
                    break;
                }
                let (at, who, act) = todo.remove(0);
                let other = 1 - who;
                let acts = match act {
                    Act::Field(on) => all[other].field(at, on),
                    Act::Send(f) => all[other].hear(at + f.time(), &f),
                    Act::Read(r) => {
                        read[who].push(r.says.unwrap());
                        vec![]
                    }
                };
                todo.extend(acts.into_iter().map(|(t, a)| (t, other, a)));
            }
            assert_eq!(read, [["hi"], ["hello"]], "at rate {rate}");
        }
    }
}
