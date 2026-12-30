//! The room's broker: as much of MQTT 3.1.1 as a Kode Dot's app and a view
//! use. Every message goes out once (QoS 0): nobody here is further than this
//! computer. What a message is for, the broker does not know ([`super`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;

/// The largest packet taken.
const MOST: usize = 256 * 1024;
/// As many as wait for one that does not read: past them, it is let go.
const BEHIND: usize = 1024;

type Out = mpsc::Sender<Bytes>;

#[derive(Default)]
struct State {
    here: HashMap<u64, Here>,
    retained: BTreeMap<String, Bytes>,
    last: u64,
}

struct Here {
    id: String,
    out: Out,
    filters: Vec<String>,
}

pub struct Broker {
    /// What every client says to come in, as its password.
    token: String,
    /// All that is said here is under it: `net/ROOM/`.
    under: String,
    state: Mutex<State>,
}

/// One end of a line, for whoever has the other: what comes in is
/// [`Client::take`]n, and what goes out comes by the receiver.
pub struct Client {
    broker: Arc<Broker>,
    out: Out,
    buf: Vec<u8>,
    me: Option<u64>,
    id: String,
    will: Option<(String, Bytes, bool)>,
    /// How long it may be silent.
    pub quiet: Option<Duration>,
}

/// It is over: the line is to be closed.
#[derive(Debug, PartialEq, Eq)]
pub struct Over;

impl Broker {
    pub fn new(token: &str, room: &str) -> Arc<Broker> {
        Arc::new(Broker { token: token.into(), under: format!("net/{room}/"), state: Mutex::default() })
    }

    pub fn client(self: &Arc<Self>) -> (Client, mpsc::Receiver<Bytes>) {
        let (out, rx) = mpsc::channel(BEHIND);
        (Client { broker: self.clone(), out, buf: vec![], me: None, id: String::new(), will: None, quiet: None }, rx)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// @topic, without its room, said by the platform itself.
    pub fn say(&self, topic: &str, payload: impl Into<Bytes>, retain: bool) {
        self.publish(&format!("{}{topic}", self.under), payload.into(), retain);
    }

    fn publish(&self, topic: &str, payload: Bytes, retain: bool) {
        let mut st = self.lock();
        if retain {
            // An empty one takes away what was kept.
            if payload.is_empty() {
                st.retained.remove(topic);
            } else {
                st.retained.insert(topic.into(), payload.clone());
            }
        }
        let packet = message(topic, &payload, false);
        st.here.retain(|_, h| !h.filters.iter().any(|f| matches(f, topic)) || h.out.try_send(packet.clone()).is_ok());
    }

    /// What is kept under @topic, without its room.
    pub fn kept(&self, topic: &str) -> Option<Bytes> {
        self.lock().retained.get(&format!("{}{topic}", self.under)).cloned()
    }

    /// The names of those here, as each gave its own.
    pub fn names(&self) -> Vec<String> {
        self.lock().here.values().map(|h| h.id.clone()).collect()
    }
}

impl Client {
    /// @bytes as they come, whole packets or not.
    pub fn take(&mut self, bytes: &[u8]) -> Result<(), Over> {
        self.buf.extend_from_slice(bytes);
        while let Some((head, from, to)) = whole(&self.buf)? {
            let body = self.buf[from..to].to_vec();
            self.buf.drain(..to);
            self.packet(head, &body).ok_or(Over)??;
        }
        Ok(())
    }

    fn send(&self, packet: Vec<u8>) -> Result<(), Over> {
        self.out.try_send(packet.into()).map_err(|_| Over)
    }

    /// None, if it is not as it should be.
    fn packet(&mut self, head: u8, body: &[u8]) -> Option<Result<(), Over>> {
        let mut b = Read(body);
        if self.me.is_none() {
            return (head == 0x10).then(|| self.enter(&mut b))?;
        }
        // The same one came in by another line, or it was too far behind.
        if self.me.is_none_or(|me| !self.broker.lock().here.contains_key(&me)) {
            return Some(Err(Over));
        }
        Some(match head >> 4 {
            3 => {
                let topic = b.text()?;
                let qos = (head >> 1) & 3;
                let id = if qos > 0 { Some(b.u16()?) } else { None };
                self.said(&topic, b.0, head & 1 == 1);
                match (qos, id) {
                    (1, Some(id)) => self.send(short(0x40, id)),
                    (2, Some(id)) => self.send(short(0x50, id)),
                    _ => Ok(()),
                }
            }
            6 => self.send(short(0x70, b.u16()?)),
            8 => {
                let id = b.u16()?;
                let mut answer = id.to_be_bytes().to_vec();
                let mut new = vec![];
                while !b.0.is_empty() {
                    let filter = b.text()?;
                    b.u8()?;
                    let ours = filter.starts_with(&self.broker.under) && valid(&filter);
                    answer.push(if ours { 0 } else { 0x80 });
                    new.extend(ours.then_some(filter));
                }
                self.send(packet(0x90, &answer)).and_then(|()| self.listen(new))
            }
            10 => {
                let id = b.u16()?;
                while !b.0.is_empty() {
                    let filter = b.text()?;
                    self.forget(&filter);
                }
                self.send(short(0xB0, id))
            }
            12 => self.send(vec![0xD0, 0]),
            14 => {
                // It says goodbye: its will is for those who do not.
                self.will = None;
                Err(Over)
            }
            // The answers to what is sent with a QoS, and nothing is.
            4 | 5 | 7 => Ok(()),
            _ => return None,
        })
    }

    fn enter(&mut self, b: &mut Read) -> Option<Result<(), Over>> {
        let (name, level) = (b.text()?, b.u8()?);
        if (name.as_str(), level) != ("MQTT", 4) {
            let _ = self.send(vec![0x20, 2, 0, 1]);
            return None;
        }
        let flags = b.u8()?;
        let quiet = b.u16()?;
        let id = b.text()?;
        let will = if flags & 4 != 0 {
            Some((b.text()?, Bytes::copy_from_slice(b.block()?), flags & 0x20 != 0))
        } else {
            None
        };
        if flags & 0x80 != 0 {
            b.block()?;
        }
        let word = if flags & 0x40 != 0 { b.block()? } else { &[] };
        if word != self.broker.token.as_bytes() {
            let _ = self.send(vec![0x20, 2, 0, 5]);
            return None;
        }
        self.quiet = (quiet > 0).then(|| Duration::from_millis(u64::from(quiet) * 1500));
        self.will = will;
        let mut st = self.broker.lock();
        // The same one again: its other line goes.
        if !id.is_empty() {
            st.here.retain(|_, h| h.id != id);
        }
        st.last += 1;
        let me = st.last;
        self.id.clone_from(&id);
        st.here.insert(me, Here { id, out: self.out.clone(), filters: vec![] });
        drop(st);
        self.me = Some(me);
        Some(self.send(vec![0x20, 2, 0, 0]))
    }

    fn said(&self, topic: &str, payload: &[u8], retain: bool) {
        // What begins with `$` in a room is the platform's to say.
        let ours = topic.strip_prefix(&self.broker.under).is_some_and(|t| !t.is_empty() && !t.starts_with('$'));
        if ours && !topic.contains(['+', '#']) {
            self.broker.publish(topic, Bytes::copy_from_slice(payload), retain);
        }
    }

    fn listen(&self, new: Vec<String>) -> Result<(), Over> {
        let mut st = self.broker.lock();
        for filter in new {
            for (topic, payload) in st.retained.iter().filter(|(t, _)| matches(&filter, t)) {
                self.out.try_send(message(topic, payload, true)).map_err(|_| Over)?;
            }
            let Some(h) = self.me.and_then(|me| st.here.get_mut(&me)) else { return Err(Over) };
            if !h.filters.contains(&filter) {
                h.filters.push(filter);
            }
        }
        Ok(())
    }

    fn forget(&self, filter: &str) {
        let mut st = self.broker.lock();
        if let Some(h) = self.me.and_then(|me| st.here.get_mut(&me)) {
            h.filters.retain(|f| f != filter);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let Some(me) = self.me else { return };
        let again = {
            let mut st = self.broker.lock();
            st.here.remove(&me);
            st.here.values().any(|h| h.id == self.id)
        };
        // Here by another line already: it did not leave.
        if let Some((topic, payload, retain)) = self.will.take().filter(|_| !again) {
            self.said(&topic, &payload, retain);
        }
    }
}

/// The first packet in @b, if it is all there: its first byte, and from where to where its body goes.
fn whole(b: &[u8]) -> Result<Option<(u8, usize, usize)>, Over> {
    let mut len = 0usize;
    for i in 1..5 {
        let Some(&n) = b.get(i) else { return Ok(None) };
        len |= usize::from(n & 127) << (7 * (i - 1));
        if n & 128 == 0 {
            if len > MOST {
                return Err(Over);
            }
            return Ok((b.len() > i + len).then_some((b[0], i + 1, i + 1 + len)));
        }
    }
    Err(Over)
}

struct Read<'a>(&'a [u8]);

impl<'a> Read<'a> {
    fn u8(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    fn block(&mut self) -> Option<&'a [u8]> {
        let n = self.u16()?.into();
        let (block, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(block)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.block()?.to_vec()).ok()
    }
}

fn packet(head: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![head];
    let mut n = body.len();
    loop {
        let more = if n > 127 { 128 } else { 0 };
        out.push((n & 127) as u8 | more);
        n >>= 7;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

fn short(head: u8, id: u16) -> Vec<u8> {
    packet(head, &id.to_be_bytes())
}

fn message(topic: &str, payload: &[u8], retained: bool) -> Bytes {
    let mut body = (topic.len() as u16).to_be_bytes().to_vec();
    body.extend_from_slice(topic.as_bytes());
    body.extend_from_slice(payload);
    packet(0x30 | u8::from(retained), &body).into()
}

/// `+` and `#` only as whole levels, and `#` the last.
fn valid(filter: &str) -> bool {
    let levels: Vec<&str> = filter.split('/').collect();
    let last = levels.len() - 1;
    levels.iter().enumerate().all(|(i, l)| match *l {
        "+" => true,
        "#" => i == last,
        l => !l.contains(['+', '#']),
    })
}

fn matches(filter: &str, topic: &str) -> bool {
    let (mut f, mut t) = (filter.split('/'), topic.split('/'));
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) | (None, None) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Vec<u8> {
        [&(t.len() as u16).to_be_bytes(), t.as_bytes()].concat()
    }

    fn connect(id: &str, will: Option<&str>, word: &str) -> Vec<u8> {
        let flags = 0xC2 | if will.is_some() { 0x24 } else { 0 };
        let mut b = [text("MQTT"), vec![4, flags, 0, 30], text(id)].concat();
        if let Some(topic) = will {
            b.extend([text(topic), text("")].concat());
        }
        packet(0x10, &[b, text("who"), text(word)].concat())
    }

    fn publish(topic: &str, payload: &str, retain: bool) -> Vec<u8> {
        packet(0x32 | u8::from(retain), &[text(topic), vec![0, 7], payload.as_bytes().to_vec()].concat())
    }

    fn subscribe(filter: &str) -> Vec<u8> {
        packet(0x82, &[vec![0, 1], text(filter), vec![1]].concat())
    }

    fn got(rx: &mut mpsc::Receiver<Bytes>) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| rx.try_recv().ok().map(|b| b.to_vec())).collect()
    }

    fn here(broker: &Arc<Broker>, id: &str) -> (Client, mpsc::Receiver<Bytes>) {
        let (mut c, mut rx) = broker.client();
        c.take(&connect(id, Some(&format!("net/r/peers/{id}")), "word")).unwrap();
        assert_eq!(got(&mut rx), [[0x20, 2, 0, 0]]);
        (c, rx)
    }

    #[test]
    fn what_one_says_the_others_hear_and_what_is_kept_comes_to_who_comes_late() {
        let broker = Broker::new("word", "r");
        let (mut dot, mut dot_rx) = here(&broker, "dot");
        let (mut view, mut view_rx) = here(&broker, "view");
        view.take(&subscribe("net/r/#")).unwrap();
        assert_eq!(got(&mut view_rx), [packet(0x90, &[0, 1, 0])]);
        // In pieces, as a line may bring it.
        for b in publish("net/r/light", "50", true) {
            dot.take(&[b]).unwrap();
        }
        assert_eq!(got(&mut dot_rx), [[0x40, 2, 0, 7]]);
        assert_eq!(got(&mut view_rx), [message("net/r/light", b"50", false).to_vec()]);
        dot.take(&subscribe("net/r/+")).unwrap();
        assert_eq!(got(&mut dot_rx)[1], message("net/r/light", b"50", true).to_vec());
        dot.take(&publish("net/r/light", "", true)).unwrap();
        assert_eq!(broker.kept("light"), None);
    }

    #[test]
    fn nobody_without_the_word_and_nothing_out_of_the_room() {
        let broker = Broker::new("word", "r");
        for first in [connect("x", None, "other"), subscribe("net/r/#")] {
            assert_eq!(broker.client().0.take(&first), Err(Over));
        }
        let (mut c, mut rx) = here(&broker, "a");
        c.take(&subscribe("#")).unwrap();
        c.take(&subscribe("net/other/#")).unwrap();
        c.take(&subscribe("net/r/#")).unwrap();
        got(&mut rx);
        c.take(&publish("net/other/x", "1", true)).unwrap();
        c.take(&publish("net/r/$data/x", "1", true)).unwrap();
        assert_eq!(got(&mut rx), [[0x40, 2, 0, 7], [0x40, 2, 0, 7]], "taken, and nothing done");
        broker.say("$data/x", "2", true);
        assert_eq!(got(&mut rx).len(), 1);
        assert_eq!(c.take(&[0x30, 0xff, 0xff, 0xff, 0x7f]), Err(Over), "too large");
    }

    #[test]
    fn who_goes_without_a_goodbye_leaves_its_will() {
        let broker = Broker::new("word", "r");
        let (mut dot, _rx) = here(&broker, "dot");
        dot.take(&publish("net/r/peers/dot", "on", true)).unwrap();
        // It is back by another line before the first is known to be lost.
        let (mut again, _rx2) = here(&broker, "dot");
        assert_eq!(dot.take(&[0xC0, 0]), Err(Over));
        drop(dot);
        assert!(broker.kept("peers/dot").is_some());
        assert_eq!(again.take(&[0xE0, 0]), Err(Over));
        drop(again);
        assert!(broker.kept("peers/dot").is_some(), "it said goodbye");
        let (dot, _rx) = here(&broker, "dot");
        drop(dot);
        assert_eq!(broker.kept("peers/dot"), None);
        assert!(broker.names().is_empty());
    }

    #[test]
    fn a_filter_is_of_whole_levels() {
        for (f, t, is) in [
            ("a/#", "a/b/c", true),
            ("a/#", "a", true),
            ("a/+/c", "a/b/c", true),
            ("a/+", "a/b/c", false),
            ("a/b", "a/b", true),
            ("a/b", "a/bc", false),
        ] {
            assert_eq!(matches(f, t), is, "{f} {t}");
        }
        assert!(valid("a/+/#") && !valid("a/#/b") && !valid("a/b+"));
    }
}
