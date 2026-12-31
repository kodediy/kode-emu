//! What the P4 reads from the screen's panel, and how its link goes. esp-emu
//! tells the panel's chip of a read and then answers it with zeros by itself, so
//! the answer is put in the P4's hands over its `--gdb`: it is stopped where it
//! takes a word out of the DSI host's FIFO, and goes on with the panel's.
//!
//! Where that is comes from the code of the app that runs, looked at once as it
//! starts: the loads from the FIFO's register that have one from its state near.
//! Code in RAM is not looked at. An app with none there gets esp-emu's zeros,
//! and the panel says so.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::chips::{Handle, Out};
use crate::registers::Registers;

const HOST: u32 = 0x500A_0000;
const FIFO: u32 = 0x70;
const STATE: u32 = 0x74;
/// In it: the FIFO has no more words.
const EMPTY: u32 = 0x10;
/// The last packet that the host sent.
const HEADER: u32 = 0x6C;
/// Where the flash is seen, by pages. Each part of an app begins 20h into one,
/// after its own address and its length.
const FLASH: u32 = 0x4000_0000;
const PAGE: u32 = 0x1_0000;
const PARTS: u32 = 0x18;
/// The most of an app that is looked for.
const PAGES: u32 = 512;
/// What an app's data begins with: its description.
const DESCRIPTION: [u8; 4] = 0xABCD_5432u32.to_le_bytes();
/// The loads that are one read: so many bytes apart.
const NEAR: u32 = 64;
/// The DSI host's lines and pixels, the bridge's, and the clock of these.
const LINK: [u32; 4] = [HOST + 0x50, HOST + 0x10, HOST + 0x838, 0x500E_6000 + 0x3C];

const FORGET: u8 = 1;
const LOOK: u8 = 2;
const MEASURE: u8 = 4;

/// What there is to do with the P4 stopped, asked from the board's thread.
#[derive(Clone)]
pub struct Reads {
    wanted: Arc<AtomicU8>,
    /// Held while the P4 is stopped.
    stopped: Arc<Mutex<()>>,
    stop: Arc<dyn Fn() + Send + Sync>,
}

impl Reads {
    /// On a P4 whose esp-emu serves GDB there.
    pub fn attach(at: SocketAddr, board: Handle, sink: Box<dyn Fn(Out) + Send>) -> io::Result<Reads> {
        let chip = Registers::connect(at)?;
        let stop = chip.stopper()?;
        let reads = Reads {
            wanted: Arc::default(),
            stopped: Arc::default(),
            stop: Arc::new(move || {
                let _ = stop.stop();
            }),
        };
        let mine = reads.clone();
        std::thread::Builder::new().name("reads".into()).spawn(move || {
            let mut t = Taker { chip, board, sink, sites: HashMap::new(), known: HashMap::new(), more: false };
            // Until esp-emu goes.
            while let Ok(why) = t.chip.stopped() {
                let held = mine.stopped.lock().unwrap_or_else(PoisonError::into_inner);
                let done = t.at_stop(&why, mine.wanted.swap(0, Ordering::SeqCst));
                let done = done.and_then(|crashes| if crashes { t.chip.detach() } else { t.chip.go() });
                drop(held);
                if done.is_err() {
                    return;
                }
            }
        })?;
        Ok(reads)
    }

    fn ask(&self, what: u8) {
        self.wanted.fetch_or(what, Ordering::SeqCst);
        if let Ok(_free) = self.stopped.try_lock() {
            (self.stop)();
        }
    }

    /// The P4 restarts: what runs next is another code.
    pub fn restarts(&self) {
        self.ask(FORGET);
    }

    /// An app has started.
    pub fn starts(&self) {
        self.ask(LOOK);
    }

    /// The video starts.
    pub fn streams(&self) {
        self.ask(MEASURE);
    }
}

struct Taker {
    chip: Registers,
    board: Handle,
    sink: Box<dyn Fn(Out) + Send>,
    /// Where the P4 stops, now.
    sites: HashMap<u32, Load>,
    /// Those of each app that has been looked at.
    known: HashMap<Vec<u8>, Vec<(u32, Load)>>,
    /// The FIFO has more words of the read that it was stopped at.
    more: bool,
}

impl Taker {
    /// True if the P4 crashes. With somebody at its GDB esp-emu halts it there, and says
    /// where the crash was once it is left alone.
    fn at_stop(&mut self, why: &str, wanted: u8) -> io::Result<bool> {
        if why.contains("swbreak") {
            self.take()?;
        } else if !why.starts_with("T02") {
            return Ok(true);
        }
        if wanted & FORGET != 0 {
            for (at, load) in std::mem::take(&mut self.sites) {
                self.chip.breaks(at, load.len, false)?;
            }
        }
        if wanted & LOOK != 0 && self.sites.is_empty() {
            for (at, load) in self.look()? {
                self.chip.breaks(at, load.len, true)?;
                self.sites.insert(at, load);
            }
            self.board.panel_answers(!self.sites.is_empty());
        }
        if wanted & MEASURE != 0 {
            let mut said = [0; LINK.len()];
            for (v, at) in said.iter_mut().zip(LINK) {
                *v = self.chip.word(at)?;
            }
            if let Some(link) = Link::of(said) {
                (self.sink)(Out::Link(link));
            }
        }
        Ok(false)
    }

    /// It is about to take a word: the load is done, and then has the panel's.
    fn take(&mut self) -> io::Result<()> {
        let pc = self.chip.register(PC)?;
        let Some(load) = self.sites.get(&pc).copied() else { return Ok(()) };
        if self.chip.register(load.from)? != HOST {
            // Something else that is laid out alike.
            self.sites.remove(&pc);
            return self.chip.breaks(pc, load.len, false);
        }
        // The emulator tells of the read once it goes on: which one it is stays in the host.
        let command = (self.chip.word(HOST + HEADER)? >> 8) as u8;
        let word = self.board.panel_word(command, !self.more);
        self.chip.step()?;
        self.more = self.chip.word(HOST + STATE)? & EMPTY == 0;
        self.chip.set_register(load.to, word)
    }

    /// The loads of the app that runs.
    fn look(&mut self) -> io::Result<Vec<(u32, Load)>> {
        let mut parts = vec![];
        let mut at = FLASH;
        while at < FLASH + PAGES * PAGE {
            let own = self.chip.memory(at + PARTS, 8)?;
            let [to, len] = [0, 4].map(|i| u32::from_le_bytes(std::array::from_fn(|b| own[i + b])));
            if to != at + PARTS + 8 || len > PAGES * PAGE {
                at += PAGE;
                continue;
            }
            parts.push((to, len));
            at = (to + len).next_multiple_of(PAGE);
            if parts.len() == 2 {
                break;
            }
        }
        // Its description has its digest, and is its name here.
        let mut name = vec![];
        let mut code = None;
        for (to, len) in parts {
            let first = self.chip.memory(to, len.min(256) as usize)?;
            if first.starts_with(&DESCRIPTION) {
                name = first;
            } else {
                code = Some((to, len));
            }
        }
        let Some((to, len)) = code.filter(|_| !name.is_empty()) else { return Ok(vec![]) };
        if let Some(known) = self.known.get(&name) {
            return Ok(known.clone());
        }
        let found = takes(to, &self.chip.memory(to, len as usize)?);
        self.known.insert(name, found.clone());
        Ok(found)
    }
}

const PC: u8 = 32;

/// `lw`: into this register, from where this other one points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Load {
    to: u8,
    from: u8,
    len: u8,
}

/// The load at the start of an instruction, if it is one, and its offset.
fn load(i: u32) -> Option<(Load, u32)> {
    if i & 3 != 3 {
        // c.lw
        let offset = (i >> 10 & 7) << 3 | (i >> 6 & 1) << 2 | (i >> 5 & 1) << 6;
        let load = Load { to: 8 + (i >> 2 & 7) as u8, from: 8 + (i >> 7 & 7) as u8, len: 2 };
        return (i & 0xE003 == 0x4000).then_some((load, offset));
    }
    let load = Load { to: (i >> 7 & 31) as u8, from: (i >> 15 & 31) as u8, len: 4 };
    (i & 0x707F == 0x2003).then_some((load, i >> 20))
}

/// The loads of the FIFO's words in a code that begins there.
fn takes(at: u32, code: &[u8]) -> Vec<(u32, Load)> {
    let half = |i: usize| u16::from_le_bytes([code[i], code[i + 1]]) as u32;
    let (mut words, mut states) = (vec![], vec![]);
    let mut i = 0;
    while i + 4 <= code.len() {
        let instruction = half(i) | half(i + 2) << 16;
        match load(instruction) {
            Some((l, FIFO)) => words.push((at + i as u32, l)),
            Some((_, STATE)) => states.push(at + i as u32),
            _ => {}
        }
        i += if instruction & 3 == 3 { 4 } else { 2 };
    }
    words.retain(|(w, _)| states.iter().any(|s| s.abs_diff(*w) <= NEAR));
    words
}

/// The panel's link, as its video starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub mbps: f64,
    /// Of a pixel.
    pub bits: u32,
    /// What the video asks of the lane while a line is drawn.
    pub asks: f64,
}

impl Link {
    fn of([line, coding, h, clock]: [u32; 4]) -> Option<Link> {
        let bits = match coding & 0xF {
            0..=2 => 16,
            3 | 4 => 18,
            5 => 24,
            _ => return None,
        };
        let source = match clock >> 5 & 3 {
            0 => 40.0,
            1 => 240.0,
            2 => 160.0,
            _ => return None,
        };
        let pixel_mhz = source / ((clock >> 8 & 0xFF) + 1) as f64;
        // A line is as long in bytes of the lane as in pixels.
        let (total, seen) = (h & 0xFFF, h >> 16 & 0xFFF);
        let us = total as f64 / pixel_mhz;
        let mbps = (line & 0x7FFF) as f64 * 8.0 / us;
        (total > 0 && line > 0).then_some(Link { mbps, bits, asks: (seen * bits) as f64 / us })
    }

    /// What the real one may do that is not seen here, and whether the app is wrong.
    pub fn over(&self) -> Option<(String, bool)> {
        let Link { mbps, bits, asks } = self;
        if *asks > *mbps {
            let text = format!(
                "the video asks for {asks:.0} Mbps while it draws a line and the screen's lane goes at {mbps:.0}: here it is seen well, and a Kode Dot would break it"
            );
            return Some((text, true));
        }
        (*mbps > self.borne() + 1.0).then(|| {
            let most = self.most();
            let text = format!(
                "the screen's lane goes at {mbps:.0} Mbps with pixels of {bits} bits, over the {most:.0} of its data sheet: a Kode Dot may misread some lines, which is not seen here"
            );
            (text, false)
        })
    }

    /// The most that the CO5300 takes, by its data sheet.
    fn most(&self) -> f64 {
        match self.bits {
            16 => 320.0,
            18 => 360.0,
            _ => 500.0,
        }
    }

    /// The most that a Kode Dot has been seen to bear: kode-sdk goes at 360 with 16 bits.
    fn borne(&self) -> f64 {
        self.most().max(360.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loads_of_a_read_are_found_whichever_way_they_are_written() {
        // IDF's: lw a5,0(s2); lw s0,116(a5); bexti s0,s0,4; bnez s0,.; lw a4,112(a5)
        let idf = [0x83, 0x27, 0x09, 0x00, 0xE0, 0x5B, 0x13, 0x54, 0x44, 0x48, 0x61, 0xF4, 0xB8, 0x5B, 1, 0, 1, 0];
        assert_eq!(takes(0x4000_0020, &idf), [(0x4000_002C, Load { to: 14, from: 15, len: 2 })]);
        // lw t3,112(t1); lw t4,116(t1)
        let long: Vec<u8> = [0x0703_2E03u32, 0x0743_2E83].iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(takes(0x4000_0020, &long), [(0x4000_0020, Load { to: 28, from: 6, len: 4 })]);
        // The same load with no state near is another structure's.
        assert_eq!(takes(0x4000_0020, &idf[12..]), []);
        // A pair of bytes that look like one, in the middle of an instruction.
        let jalr = [0xE7, 0x80, 0xA0, 0x5A, 0xE0, 0x5B, 1, 0, 1, 0];
        assert_eq!(takes(0x4000_0020, &jalr), []);
    }

    #[test]
    fn the_lane_s_rate_comes_out_of_the_video_s_lines() {
        // kode-sdk's: 424 pixels at 13.33 MHz (240 / 18), 360 Mbps.
        let line = (424.0f64 * 360.0 / 13.0 / 8.0).round() as u32;
        let h = 410 << 16 | (424.0f64 * (240.0 / 18.0) / 13.0).round() as u32;
        let link = Link::of([line, 0, h, 1 << 5 | 17 << 8]).unwrap();
        assert!((link.mbps - 360.0).abs() < 1.0 && link.bits == 16, "{link:?}");
        assert!((link.asks - 201.0).abs() < 2.0, "{link:?}");
        assert_eq!(link.over(), None, "over the data sheet's, and it works");
        assert!(!Link { mbps: 480.0, ..link }.over().unwrap().1);
        assert!(Link { mbps: 190.0, ..link }.over().unwrap().1);
    }
}
