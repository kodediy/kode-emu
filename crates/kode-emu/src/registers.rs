//! A chip's registers and memory, read and written while it runs, for what
//! esp-emu keeps in them and tells nobody, or does not do: over its `--gdb`, as
//! a debugger does. The chip stands still for the moment it takes, under a
//! millisecond, and its emulated time with it.
//!
//! esp-emu serves one debugger at a time, so a chip has one [`Chip`], shared by
//! whoever needs it. Its stub answers about once a millisecond but takes many
//! packets together, so what can be asked at once is ([`Stopped::words`]). It
//! has breakpoints, and no watchpoints (1.7.0).

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(500);
/// esp-emu may not hear a stop that is right after the chip went on.
const AGAIN: Duration = Duration::from_millis(2);
/// The flash and the PSRAM, as the P4's cores see them.
const BEHIND_CACHE: [std::ops::Range<u32>; 2] = [0x4000_0000..0x4400_0000, 0x4800_0000..0x4C00_0000];
/// The memory that the cores' stacks are in.
const RAM: std::ops::Range<u32> = 0x4FF0_0000..0x4FFC_0000;
/// How long a crash has to tell why, before the chip is reached again.
const AFTER_A_CRASH: Duration = Duration::from_secs(1);
/// The signals that it stops with: asked to, and at a breakpoint. With any
/// other, the firmware crashed.
const ASKED: &str = "T02";
const BROKE: &str = "T05";
/// A core's program counter, as its debugger numbers its registers.
pub const PC: u32 = 0x20;
/// Where a function goes back to.
const RA: u32 = 1;
const SP: u32 = 2;
/// a0, and mstatus, a CSR, with its bit for the interrupts.
pub const A0: u32 = 10;
const MSTATUS: u32 = 0x300 + 65;
const MIE: u32 = 1 << 3;

/// The end of the P4's SPM: memory that code runs from, and ESP-IDF gives an
/// app only what it asks for by name.
const SPM_FREE: usize = 256;
const SPM: u32 = 0x3010_2000 - SPM_FREE as u32;

/// A chip whose registers can be reached, from any thread.
#[derive(Clone)]
pub struct Chip(Arc<Sender<Event>>);

type Job = Box<dyn FnOnce(io::Result<&mut Stopped>) + Send>;
/// What is done when the chip gets to a breakpoint.
pub type AtBreak = Box<dyn FnMut(&mut Stopped) -> io::Result<()> + Send>;

enum Event {
    /// What it says.
    Said(String),
    /// To do while it stands still.
    Job(Job),
    Break(u32, AtBreak),
    Unbreak(u32),
    /// Its esp-emu has gone.
    Gone,
}

impl Chip {
    /// To a chip whose esp-emu serves GDB there.
    pub fn connect(at: SocketAddr) -> io::Result<Chip> {
        let (tx, rx) = mpsc::channel();
        let stream = reach(at, &tx)?;
        let mut chip = Stopped { stream, events: rx, later: VecDeque::new(), breaks: HashMap::new(), unbroken: vec![] };
        chip.greet()?;
        // Not a sender of its own to hold: when nobody has the chip any more, it is let go.
        let again = Box::new(move |to: &Sender<Event>| reach(at, to));
        let kept = Arc::new(tx);
        let own_tx = Arc::downgrade(&kept);
        std::thread::Builder::new().name("gdb".into()).spawn(move || own(chip, again, &own_tx))?;
        Ok(Chip(kept))
    }

    /// @what, with the chip stopped: all of it at one instant. After it, the
    /// chip goes on. An error when it has gone or crashed.
    pub fn at_once<T: Send + 'static>(
        &self,
        what: impl FnOnce(&mut Stopped) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        let (tx, rx) = mpsc::channel();
        let job: Job = Box::new(move |chip| drop(tx.send(chip.and_then(what))));
        self.0.send(Event::Job(job)).map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    /// The 32-bit registers at @addresses, all at one instant.
    pub fn read<const N: usize>(&self, addresses: [u32; N]) -> io::Result<[u32; N]> {
        self.at_once(move |s| {
            let words = s.words(&addresses)?;
            Ok(std::array::from_fn(|i| words[i]))
        })
    }

    /// @what, each time that a core is about to run what is at @pc. One place
    /// is one's alone: whoever asks for it last has it, and that is told.
    pub fn break_at(&self, pc: u32, what: AtBreak) -> io::Result<()> {
        self.0.send(Event::Break(pc, what)).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    /// No more of [`Chip::break_at`] @pc.
    pub fn unbreak(&self, pc: u32) -> io::Result<()> {
        self.0.send(Event::Unbreak(pc)).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

/// A connection to the debugger at @at; what it says goes to @to.
fn reach(at: SocketAddr, to: &Sender<Event>) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&at, PATIENCE)?;
    stream.set_nodelay(true)?;
    let (heard, reader) = (to.clone(), stream.try_clone()?);
    std::thread::Builder::new().name("gdb-in".into()).spawn(move || hear(reader, &heard))?;
    Ok(stream)
}

/// The chip, standing still.
pub struct Stopped {
    stream: TcpStream,
    events: Receiver<Event>,
    /// What came while it was waited for something else.
    later: VecDeque<Event>,
    /// What to do at each breakpoint, by its address.
    breaks: HashMap<u32, AtBreak>,
    /// Those taken out at a stop: the one it stands at may be of them.
    unbroken: Vec<u32>,
}

impl Stopped {
    /// The first words with it, which whoever connects finds stopped.
    fn greet(&mut self) -> io::Result<()> {
        self.ask(["QStartNoAckMode".to_string()])?;
        self.stream.write_all(b"+")?;
        self.say(&["c"])
    }

    /// The 32-bit registers at @addresses.
    pub fn words(&mut self, addresses: &[u32]) -> io::Result<Vec<u32>> {
        self.ask(addresses.iter().map(|at| format!("m{at:x},4")))?
            .iter()
            .map(|hex| word(hex).ok_or_else(|| odd(hex)))
            .collect()
    }

    /// @len bytes from @at on, of its memory. What is behind the cache cannot
    /// always be read: it is then [`io::ErrorKind::WouldBlock`], for a while.
    pub fn memory(&mut self, at: u32, len: usize) -> io::Result<Vec<u8>> {
        const AT_ONCE: usize = 0x1000;
        if behind_cache(at) && !self.sees_flash()? {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let some = |from: usize| (at + from as u32, (len - from).min(AT_ONCE));
        let all: Vec<_> = (0..len).step_by(AT_ONCE).map(some).collect();
        let all = self.blocks(&all)?.concat();
        if all.len() == len {
            Ok(all)
        } else {
            Err(odd("less than it was asked for"))
        }
    }

    /// Is the instruction @word at @at? One at a time: it need not be on a word.
    pub fn is_at(&mut self, at: u32, word: u32) -> io::Result<bool> {
        let len = if word & 3 == 3 { 4 } else { 2 };
        let there = self.blocks(&std::array::from_fn::<_, 4, _>(|i| (at + i as u32, 1))[..len])?.concat();
        Ok(there == word.to_le_bytes()[..len])
    }

    /// @first, a breakpoint more or less, and those that have been asked for
    /// since, at the same stop: a firmware that starts asks for a hundred.
    fn change(&mut self, first: Event) -> io::Result<()> {
        let (mut packets, mut next) = (vec![], Some(first));
        while let Some(event) = next {
            match event {
                Event::Break(pc, what) => {
                    packets.push(format!("Z1,{pc:x},2"));
                    self.set_break(pc, what);
                }
                Event::Unbreak(pc) => {
                    packets.push(format!("z1,{pc:x},2"));
                    self.breaks.remove(&pc);
                }
                // In its turn.
                other => {
                    self.later.push_front(other);
                    break;
                }
            }
            next = self.later.pop_front().or_else(|| self.events.try_recv().ok());
        }
        self.ok(packets)
    }

    /// As [`Chip::break_at`], from the instant it stands at.
    pub fn break_at(&mut self, pc: u32, what: AtBreak) -> io::Result<()> {
        self.ok(vec![format!("Z1,{pc:x},2")])?;
        self.set_break(pc, what);
        Ok(())
    }

    /// @what is done at @pc, and no longer what was. Says whether there was: two
    /// parts of kode-emu that want one place are a mistake in it, and the first
    /// is left without.
    fn set_break(&mut self, pc: u32, what: AtBreak) -> bool {
        let two = self.breaks.insert(pc, what).is_some();
        if two {
            eprintln!("kode-emu: two parts of it stop the ESP32-P4 at {pc:08x}, and only the last one is heard");
        }
        two
    }

    /// As [`Chip::unbreak`].
    pub fn unbreak(&mut self, pc: u32) -> io::Result<()> {
        self.unbroken.push(pc);
        self.breaks.remove(&pc);
        self.ok(vec![format!("z1,{pc:x},2")])
    }

    /// Runs what is at @pc, the breakpoint it stands at, with no breakpoint on it.
    pub fn over(&mut self, pc: u32) -> io::Result<()> {
        self.say(&[format!("z1,{pc:x},2"), "s".into()])?;
        // The step's own stop comes after that answer, and a late one before it.
        self.answer()?;
        self.next(PATIENCE)?.ok_or(io::ErrorKind::TimedOut)?;
        self.ask([format!("Z1,{pc:x},2")]).map(drop)
    }

    /// The memory in each (address, how many bytes), all at one instant.
    pub fn blocks(&mut self, all: &[(u32, usize)]) -> io::Result<Vec<Vec<u8>>> {
        self.ask(all.iter().map(|(at, len)| format!("m{at:x},{len:x}")))?
            .iter()
            .map(|hex| {
                let bytes = hex
                    .as_bytes()
                    .chunks(2)
                    .map(|b| std::str::from_utf8(b).ok().and_then(|b| u8::from_str_radix(b, 16).ok()));
                bytes.collect::<Option<_>>().ok_or_else(|| odd(hex))
            })
            .collect()
    }

    /// Each address and the bytes to put there.
    pub fn write_blocks(&mut self, all: &[(u32, Vec<u8>)]) -> io::Result<()> {
        let write = |(at, bytes): &(u32, Vec<u8>)| {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            format!("M{at:x},{:x}:{hex}", bytes.len())
        };
        self.ok(all.iter().map(write).collect())
    }

    /// One byte at @at, @times times: from a FIFO, each its next one. Its four
    /// bytes read as a word would be four of them.
    pub fn bytes(&mut self, at: u32, times: usize) -> io::Result<Vec<u8>> {
        self.ask((0..times).map(|_| format!("m{at:x},1")))?
            .iter()
            .map(|hex| u8::from_str_radix(hex, 16).map_err(|_| odd(hex)))
            .collect()
    }

    /// All of @bytes, one by one, at @at: into a FIFO. The chip writes them
    /// itself, by a few instructions in its SPM which are gone after it: for
    /// what a debugger writes, esp-emu reads first, which takes a byte out.
    pub fn put(&mut self, at: u32, bytes: &[u8]) -> io::Result<()> {
        // Each byte of a1 up to a3, as a word, at a0; and there it stays.
        const CODE: [u32; 5] = [0x0005_C603, 0x00C5_2023, 0x0015_8593, 0xFED5_9AE3, 0x0000_006F];
        const END: u32 = SPM + 16;
        const FROM: u32 = SPM + 20;
        if bytes.is_empty() {
            return Ok(());
        }
        let used = 20 + bytes.len();
        assert!(used <= SPM_FREE);
        // All that can be asked together is: each answer on its own takes a millisecond.
        let regs = [PC, A0, A0 + 1, A0 + 2, A0 + 3, MSTATUS];
        let core = || "Hg1".to_string();
        let asked = regs.iter().map(|r| format!("p{r:x}"));
        let mut said = self.ask([core()].into_iter().chain(asked).chain([format!("m{SPM:x},{used:x}")]))?;
        let there = said.pop().unwrap_or_default();
        let had = said[1..].iter().map(|hex| word(hex).ok_or_else(|| odd(hex))).collect::<io::Result<Vec<_>>>()?;
        let mut ours: String = CODE.iter().map(|w| format!("{:08x}", w.swap_bytes())).collect();
        ours.extend(bytes.iter().map(|b| format!("{b:02x}")));
        // With no interrupts, or another of the app's tasks could be at it.
        let set = [SPM, at, FROM, 0, FROM + bytes.len() as u32, had[5] & !MIE];
        let mut all = vec![format!("M{SPM:x},{used:x}:{ours}"), format!("Z1,{END:x},4")];
        all.extend(regs.iter().zip(set).map(|(r, v): (_, u32)| format!("P{r:x}={:08x}", v.swap_bytes())));
        self.ok(all)?;
        self.say(&["c"])?;
        loop {
            let said = self.next(PATIENCE)?.ok_or(io::ErrorKind::TimedOut)?;
            if word(&self.ask([core(), format!("p{PC:x}")])?[1]) == Some(END) {
                break;
            }
            self.stopped(&said)?;
        }
        let mut back = vec![format!("z1,{END:x},4"), format!("M{SPM:x},{used:x}:{there}")];
        back.extend(regs.iter().zip(had).map(|(r, v): (_, u32)| format!("P{r:x}={:08x}", v.swap_bytes())));
        self.ok(back)
    }

    /// @packets, all of them answered with an OK.
    fn ok(&mut self, packets: Vec<String>) -> io::Result<()> {
        let said = self.ask(packets)?;
        said.iter().find(|s| *s != "OK").map_or(Ok(()), |s| Err(odd(s)))
    }

    /// Each address and the 32 bits to put there, in order.
    pub fn write(&mut self, all: &[(u32, u32)]) -> io::Result<()> {
        self.ok(all.iter().map(|(at, v)| format!("M{at:x},4:{:08x}", v.swap_bytes())).collect())
    }

    /// The core that the next calls are about: 0 or 1.
    pub fn core(&mut self, core: u8) -> io::Result<()> {
        self.ask([format!("Hg{}", core + 1)]).map(drop)
    }

    /// One of the core's own registers: its number for a debugger, which for a
    /// CSR is its address and 65.
    pub fn register(&mut self, number: u32) -> io::Result<u32> {
        let hex = self.ask([format!("p{number:x}")])?;
        word(&hex[0]).ok_or_else(|| odd(&hex[0]))
    }

    /// Each of [`Stopped::register`]'s numbers and what to put there, in order.
    pub fn set_registers(&mut self, all: &[(u32, u32)]) -> io::Result<()> {
        self.ok(all.iter().map(|(n, v)| format!("P{n:x}={:08x}", v.swap_bytes())).collect())
    }

    /// Can the flash be read, and what else is behind the cache? While the
    /// firmware writes or reads the flash itself the cache is off, and whoever
    /// reads through it makes the chip crash, a debugger too. It is on for sure
    /// while one of its cores runs from there.
    fn sees_flash(&mut self) -> io::Result<bool> {
        for core in self.cores()? {
            self.core(core)?;
            if behind_cache(self.register(PC)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The cores that are on.
    fn cores(&mut self) -> io::Result<Vec<u8>> {
        let said = self.ask(["Hg1", "Hg2"].map(String::from))?;
        Ok((0..).zip(said).filter(|(_, s)| s == "OK").map(|(core, _)| core).collect())
    }

    /// Where the cores may go back to behind the cache, from what they run in
    /// the RAM: what is of there at the top of their stacks. Some may be no code,
    /// and are never got to.
    pub fn ways_back(&mut self) -> io::Result<Vec<u32>> {
        const TOP: u32 = 16;
        let mut ways = vec![];
        for core in self.cores()? {
            self.core(core)?;
            let (from, top) = (self.register(RA)?, self.register(SP)?);
            let mut some = vec![from];
            if RAM.contains(&top) {
                some.extend(self.words(&std::array::from_fn::<_, { TOP as usize }, _>(|i| top + 4 * i as u32))?);
            }
            ways.extend(some.into_iter().filter(|at| behind_cache(*at) && at % 2 == 0));
        }
        ways.sort_unstable();
        ways.dedup();
        Ok(ways)
    }

    /// Whether something is done at @pc.
    pub fn breaks_at(&self, pc: u32) -> bool {
        self.breaks.contains_key(&pc)
    }

    /// Lets the chip go on for a moment, and stops it again.
    pub fn go_on(&mut self, for_: Duration) -> io::Result<()> {
        self.say(&["c"])?;
        std::thread::sleep(for_);
        self.settle()
    }

    /// @packets, and what is answered to each.
    fn ask(&mut self, packets: impl IntoIterator<Item = String>) -> io::Result<Vec<String>> {
        let packets: Vec<String> = packets.into_iter().collect();
        self.say(&packets)?;
        packets.iter().map(|_| self.answer()).collect()
    }

    fn say(&mut self, packets: &[impl AsRef<str>]) -> io::Result<()> {
        let mut out = vec![];
        for p in packets.iter().map(AsRef::as_ref) {
            let sum = p.bytes().fold(0u8, u8::wrapping_add);
            out.extend_from_slice(format!("${p}#{sum:02x}").as_bytes());
        }
        self.stream.write_all(&out)
    }

    /// What it says next, within @patience: None after that.
    fn next(&mut self, patience: Duration) -> io::Result<Option<String>> {
        loop {
            match self.events.recv_timeout(patience) {
                Ok(Event::Said(s)) => return Ok(Some(s)),
                Ok(Event::Gone) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                Ok(other) => self.later.push_back(other),
                Err(RecvTimeoutError::Timeout) => return Ok(None),
            }
        }
    }

    /// The answer to what was asked: a stop that came late is not one.
    fn answer(&mut self) -> io::Result<String> {
        loop {
            let said = self.next(PATIENCE)?.ok_or(io::ErrorKind::TimedOut)?;
            if !said.starts_with('T') {
                return Ok(said);
            }
        }
    }

    /// Stops it, and says how it was: asked to, or what stopped it just before.
    fn stop(&mut self) -> io::Result<String> {
        for _ in 0..PATIENCE.as_millis() / AGAIN.as_millis() {
            self.stream.write_all(b"\x03")?;
            if let Some(said) = self.next(AGAIN)? {
                return Ok(said);
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

impl Stopped {
    /// Stops the chip, whatever it was at.
    fn settle(&mut self) -> io::Result<()> {
        loop {
            let said = self.stop()?;
            if said.starts_with(ASKED) {
                return Ok(());
            }
            self.stopped(&said)?;
        }
    }

    /// It stopped by itself, as @said says: at a breakpoint, whose turn it is,
    /// and it goes on. A stop that was asked for twice comes twice.
    fn stopped(&mut self, said: &str) -> io::Result<()> {
        if said.starts_with(ASKED) {
            return self.say(&["c"]);
        }
        if !said.starts_with(BROKE) {
            return Err(odd(said));
        }
        let thread = said.split("thread:").nth(1).and_then(|t| t.split(';').next()).unwrap_or("1");
        let at = self.ask([format!("Hg{thread}"), format!("Hc{thread}"), format!("p{PC:x}")])?;
        let pc = word(&at[2]).ok_or_else(|| odd(&at[2]))?;
        let mut what = self.breaks.remove(&pc).ok_or_else(|| odd(said))?;
        self.unbroken.clear();
        let done = what(self);
        let stays = !self.unbroken.contains(&pc);
        if stays {
            self.breaks.insert(pc, what);
        }
        done?;
        if stays && self.register(PC)? == pc {
            self.over(pc)?;
        }
        self.say(&["c"])
    }
}

fn behind_cache(at: u32) -> bool {
    BEHIND_CACHE.iter().any(|r| r.contains(&at))
}

/// A word as its debugger writes it, the low byte first.
fn word(hex: &str) -> Option<u32> {
    u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 8).map(u32::swap_bytes)
}

fn odd(said: &str) -> io::Error {
    io::Error::other(format!("esp-emu's debugger said {said:?}"))
}

/// Does what it is asked to until the chip goes or nobody has it any more. One
/// that crashed stands still for the debugger, and tells why it crashed once
/// there is none: it is left for a moment, and reached @again.
fn own(mut chip: Stopped, again: Again, to: &Weak<Sender<Event>>) {
    while let Ok(event) = chip.later.pop_front().map_or_else(|| chip.events.recv(), Ok) {
        if turn(&mut chip, event).is_ok() {
            continue;
        }
        let _ = chip.say(&["D"]);
        let _ = chip.stream.shutdown(std::net::Shutdown::Both);
        std::thread::sleep(AFTER_A_CRASH);
        // What was asked meanwhile was of the chip that crashed.
        let left: Vec<Event> = chip.later.drain(..).chain(chip.events.try_iter()).collect();
        for event in left {
            match event {
                Event::Job(j) => j(Err(io::Error::other("the firmware crashed"))),
                Event::Break(pc, what) => drop(chip.set_break(pc, what)),
                Event::Unbreak(pc) => drop(chip.breaks.remove(&pc)),
                Event::Said(_) | Event::Gone => {}
            }
        }
        let Some(Ok(stream)) = to.upgrade().map(|to| again(&to)) else { break };
        chip.stream = stream;
        let all: Vec<String> = chip.breaks.keys().map(|pc| format!("Z1,{pc:x},2")).collect();
        if chip.ask(all).is_err() || chip.greet().is_err() {
            break;
        }
    }
}

type Again = Box<dyn Fn(&Sender<Event>) -> io::Result<TcpStream> + Send>;

fn turn(chip: &mut Stopped, event: Event) -> io::Result<()> {
    match event {
        Event::Gone => return Err(io::ErrorKind::UnexpectedEof.into()),
        Event::Said(said) => return chip.stopped(&said),
        event @ (Event::Break(..) | Event::Unbreak(_)) => {
            chip.settle()?;
            chip.change(event)?;
        }
        Event::Job(job) => match chip.settle() {
            Ok(()) => job(Ok(chip)),
            Err(e) => {
                job(Err(io::Error::new(e.kind(), e.to_string())));
                return Err(e);
            }
        },
    }
    chip.say(&["c"])
}

/// Each packet it sends, `$...#` and two digits, to @to.
fn hear(mut from: TcpStream, to: &Sender<Event>) {
    let (mut heard, mut some) = (Vec::<u8>::new(), [0; 4096]);
    while let Ok(n @ 1..) = from.read(&mut some) {
        heard.extend_from_slice(&some[..n]);
        while let Some(start) = heard.iter().position(|b| *b == b'$') {
            let Some(len) = heard[start..].iter().position(|b| *b == b'#') else { break };
            if heard.len() < start + len + 3 {
                break;
            }
            let packet = String::from_utf8_lossy(&heard[start + 1..start + len]).into_owned();
            heard.drain(..start + len + 3);
            if to.send(Event::Said(packet)).is_err() {
                return;
            }
        }
    }
    let _ = to.send(Event::Gone);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Where [`stub`] keeps the PC of its cores, and the two registers after it.
    const STUB_PC: u32 = 0x10;
    const STUB_RA: u32 = 0x14;
    const STUB_SP: u32 = 0x18;

    /// A stub with some memory, that answers as esp-emu's; what it was told.
    pub fn stub(at_stop: &'static str) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let told = Arc::new(Mutex::new(vec![]));
        let said = told.clone();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut memory = HashMap::from([("60006048".to_string(), "1d041c04".to_string())]);
            let (mut buf, mut some) = (vec![], [0; 256]);
            while let Ok(n @ 1..) = s.read(&mut some) {
                buf.extend_from_slice(&some[..n]);
                loop {
                    let answer = if buf.first() == Some(&3) {
                        buf.remove(0);
                        at_stop.to_string()
                    } else if buf.first() == Some(&b'+') {
                        buf.remove(0);
                        continue;
                    } else if let Some(end) = buf.iter().position(|b| *b == b'#').filter(|e| buf.len() >= e + 3) {
                        let p = String::from_utf8(buf[1..end].to_vec()).unwrap();
                        buf.drain(..end + 3);
                        said.lock().unwrap().push(p.clone());
                        match (&p[..1], p[1..].split_once(',')) {
                            ("c" | "D", _) => continue,
                            ("p", _) if [PC, RA, SP].iter().any(|r| p == format!("p{r:x}")) => {
                                let kept = [(PC, STUB_PC), (RA, STUB_RA), (SP, STUB_SP)];
                                let at = kept.iter().find(|(r, _)| p == format!("p{r:x}")).unwrap().1;
                                memory.get(&format!("{at:x}")).cloned().unwrap_or("00000000".into())
                            }
                            ("m", Some((a, _))) => memory.get(a).cloned().unwrap_or("00000000".into()),
                            ("M", Some((a, v))) => {
                                memory.insert(a.into(), v[2..].into());
                                "OK".into()
                            }
                            _ => "OK".into(),
                        }
                    } else {
                        break;
                    };
                    s.write_all(format!("${answer}#00").as_bytes()).unwrap();
                }
            }
        });
        (at, told)
    }

    #[test]
    fn the_breakpoints_asked_for_meanwhile_go_in_at_one_stop() {
        let (at, told) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        let (go, wait) = mpsc::channel::<()>();
        let busy = chip.clone();
        let held = std::thread::spawn(move || busy.at_once(move |_| Ok(wait.recv())));
        while told.lock().unwrap().last().is_none_or(|t| t != "c") {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(50));
        chip.break_at(0x10, Box::new(|_| Ok(()))).unwrap();
        chip.break_at(0x20, Box::new(|_| Ok(()))).unwrap();
        chip.unbreak(0x10).unwrap();
        go.send(()).unwrap();
        held.join().unwrap().unwrap().unwrap();
        // In its turn, after them.
        assert_eq!(chip.read([0x6000_6048]).unwrap(), [0x041c_041d]);
        let told = told.lock().unwrap().join(" ");
        assert!(told.contains("c Z1,10,2 Z1,20,2 z1,10,2 c m60006048,4"), "{told}");
    }

    #[test]
    fn registers_are_read_and_written_at_once_and_the_chip_goes_on() {
        let (at, told) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        assert_eq!(chip.read([0x6000_6048]).unwrap(), [0x041c_041d]);
        let back = chip.at_once(|s| {
            s.write(&[(0x5012_8010, 0x1234_5678), (0x5012_8014, 1)])?;
            s.words(&[0x5012_8010, 0x5012_8014])
        });
        assert_eq!(back.unwrap(), [0x1234_5678, 1]);
        drop(chip);
        std::thread::sleep(Duration::from_millis(50));
        let told = told.lock().unwrap();
        assert_eq!(told.iter().filter(|p| *p == "c").count(), 3, "it goes on each time: {told:?}");
        assert!(told.contains(&"M50128010,4:78563412".to_string()));
    }

    #[test]
    fn the_flash_is_not_read_unless_a_core_runs_from_there() {
        let (at, told) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        for (pc, reads) in [(0x4FF2_93D6, false), (0x4000_1234, true), (0x4800_1234, true)] {
            let back = chip.at_once(move |s| {
                s.write(&[(STUB_PC, pc)])?;
                s.memory(0x4000_0018, 4)
            });
            assert_eq!(back.map_err(|e| e.kind()), if reads { Ok(vec![0; 4]) } else { Err(io::ErrorKind::WouldBlock) });
            let asked = told.lock().unwrap().iter().any(|p| p.starts_with("m40000018"));
            assert_eq!(asked, reads);
        }
        assert_eq!(chip.at_once(|s| s.memory(0x4FF0_0000, 4)).unwrap(), [0; 4], "the RAM always is");
    }

    #[test]
    fn a_core_that_waits_in_the_ram_goes_back_to_what_its_stack_has_of_the_flash() {
        const TOP: u32 = 0x4FF3_9000;
        let (at, _) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        let ways = chip.at_once(|s| {
            s.write(&[(STUB_PC, 0x4FF2_4750), (STUB_RA, 0x4FF2_473E), (STUB_SP, TOP)])?;
            s.write(&[(TOP + 4, 0x4FF3_0000), (TOP + 12, 0x4001_56DA), (TOP + 20, 0x4000_0101)])?;
            s.ways_back()
        });
        assert_eq!(ways.unwrap(), [0x4001_56DA], "neither the RAM nor an odd one");
    }

    #[test]
    fn a_place_that_two_want_is_told() {
        let (at, _) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        let does = || -> AtBreak { Box::new(|_| Ok(())) };
        let two = chip.at_once(move |s| {
            let first = s.set_break(0x4000_0100, does());
            let other = s.set_break(0x4000_0200, does());
            let again = s.set_break(0x4000_0100, does());
            s.unbreak(0x4000_0100)?;
            Ok([first, other, again, s.set_break(0x4000_0100, does())])
        });
        assert_eq!(two.unwrap(), [false, false, true, false]);
    }

    #[test]
    fn a_stop_for_another_firmware_s_code_goes_until_the_chip_starts_again() {
        const AT: u32 = 0x4011_C1A2;
        let (at, told) = stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        let spots = crate::spots::Spots::default();
        let done = Arc::new(Mutex::new(vec![]));
        let does = |what: &'static str| -> AtBreak {
            let done = done.clone();
            Box::new(move |_| {
                done.lock().unwrap().push(what);
                Ok(())
            })
        };
        let mut stops = spots.learn(vec![(AT, 0x0001, does("kodeOS")), (AT, 0x00F7_2023, does("app"))]);
        let (_, mut stop) = stops.pop().unwrap();
        assert!(stops.is_empty() && spots.all() == [AT]);
        let puts = |s: &mut Stopped, code: [u8; 4]| {
            s.write_blocks(&code.iter().enumerate().map(|(i, b)| (AT + i as u32, vec![*b])).collect::<Vec<_>>())
        };
        chip.at_once(move |s| {
            puts(s, [0x23, 0x20, 0xF7, 0x00])?;
            stop(s)?;
            puts(s, [0x01, 0x00, 0xF7, 0x00])?;
            stop(s)?;
            puts(s, [0x33, 0x20, 0xF7, 0x00])?;
            stop(s)?;
            spots.starts(s)?;
            spots.starts(s)
        })
        .unwrap();
        assert_eq!(*done.lock().unwrap(), ["app", "kodeOS"]);
        let told = told.lock().unwrap();
        let moves: Vec<_> = told.iter().filter(|t| t[1..].starts_with("1,")).collect();
        assert_eq!(moves, ["z1,4011c1a2,2", "Z1,4011c1a2,2"]);
    }

    #[test]
    fn a_chip_that_crashed_is_left_to_say_why() {
        let (at, told) = stub("T0bthread:1;");
        let chip = Chip::connect(at).unwrap();
        assert!(chip.read([0x6000_6048]).is_err());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(told.lock().unwrap().last().unwrap(), "D", "and nothing more is asked of it");
    }

    /// On a real esp-emu: KODE_EMU_GDB_FIRMWARE is an app for the P4, and
    /// KODE_EMU_GDB_AT the address of a function that it calls all the time.
    #[test]
    #[ignore = "needs esp-emu and an app"]
    fn on_esp_emu() {
        let app = std::env::var("KODE_EMU_GDB_FIRMWARE").unwrap();
        let pc = u32::from_str_radix(&std::env::var("KODE_EMU_GDB_AT").unwrap(), 16).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let exe = crate::emu::ensure_esp_emu().unwrap();
        let mut emu = std::process::Command::new(exe)
            .args(["--chip", "esp32p4", "--gdb", &port.port().to_string(), "--firmware", &app])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let chip = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            Chip::connect(port).ok()
        });
        let chip = chip.unwrap();
        let hits = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let hit = hits.clone();
        chip.break_at(
            pc,
            Box::new(move |s| {
                assert_eq!(s.register(PC)?, pc);
                hit.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }),
        )
        .unwrap();
        let start = std::time::Instant::now();
        for i in 0..300u32 {
            let back = chip.at_once(move |s| {
                s.write(&[(0x5012_8010, i)])?;
                s.words(&[0x5012_8010, 0x500E_003C])
            });
            assert_eq!(back.unwrap()[0], i);
            std::thread::sleep(Duration::from_millis(2));
        }
        eprintln!("300 visits in {:?}, {} breaks", start.elapsed(), hits.load(std::sync::atomic::Ordering::SeqCst));
        assert!(hits.load(std::sync::atomic::Ordering::SeqCst) > 1);
        chip.unbreak(pc).unwrap();
        chip.read([0x5012_8010]).unwrap();
        let then = hits.load(std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        chip.read([0x5012_8010]).unwrap();
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), then, "no more breaks");
        emu.kill().unwrap();
        let _ = emu.wait();
    }
}
