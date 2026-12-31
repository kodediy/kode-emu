//! The P4's LP core beside esp-emu, which has none: [`p4_lp`] runs its program
//! here, and the chip's debugger is how it reaches the rest of the chip.
//!
//! The main cores and it share their memory, so they take turns: every few
//! milliseconds the chip stands still, the LP core does what it would have
//! done meanwhile, and leaves its memory as it now is. An answer between them
//! takes up to that long. While it sleeps the chip is let be until its timer,
//! or whatever may wake it.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use p4_lp::soc::{self, Clocks, Lp, News, Outside, State};

use crate::chips::Handle;
use crate::loads::{Image, Store};
use crate::registers::{AtBreak, Chip, Stopped};

/// How often it and the main cores take turns.
const TURN: Duration = Duration::from_millis(10);

// ESP32-P4 technical reference manual, revision 3: LP clocks, GPIO and IO MUX.
const CLOCK_SOURCES: u32 = 0x5011_1000;
const GPIO_OUT_SET: u32 = 0x500e_0008;
const GPIO_OUT_CLEAR: u32 = 0x500e_000c;
const GPIO_ENABLE_SET: u32 = 0x500e_0024;
const GPIO_ENABLE_CLEAR: u32 = 0x500e_0028;
const GPIO_IN: u32 = 0x500e_003c;
const GPIO_0_FROM: u32 = 0x500e_0558;
/// From GPIO_OUT and GPIO_ENABLE, and no peripheral.
const FROM_OUT: u32 = 0x100 | 1 << 10;
const LP_PAD_0: u32 = 0x5012_b008;
const LP_DOWN: u32 = 1 << 2;
const LP_UP: u32 = 1 << 3;
const IO_MUX_0: u32 = 0x500e_1004;
const MUX_DOWN: u32 = 1 << 7;
const MUX_UP: u32 = 1 << 8;
/// The pad is the LP side's.
const IS_LP: u32 = 1 << 4;

const UART_CLOCK: u32 = 0x5012_1088;
/// The LP UART takes its new settings when this is 1, and puts it back to 0:
/// the main cores wait for that, and in esp-emu it stays.
const UART_UPDATE: u32 = 0x5012_1098;
/// How often that is looked at while it is being set up, and for how long
/// after the last one.
const UPDATE: Duration = Duration::from_millis(2);
const UPDATES_OVER: u32 = 30;

/// What each turn needs, read together.
const LOOKS_AT: [(u32, usize); 8] = [
    (soc::LP_SYS + 0x18, 0x14),
    (soc::TIMER + 0x08, 0x40),
    (soc::PMU + 0x174, 0x2c),
    (soc::GPIO, 0x7c),
    (GPIO_IN, 4),
    (CLOCK_SOURCES, 4),
    (0x5012_100c, 4),
    (0x5012_2028, 4),
];
/// The registers that move or set the LP pads' outputs.
const OUTPUTS: [u32; 6] = [soc::OUT, soc::OUT_SET, soc::OUT_CLEAR, soc::ENABLE, soc::ENABLE_SET, soc::ENABLE_CLEAR];

/// For the thread that runs it.
enum Told {
    /// Its next turn is after this, or when it is told.
    Next(Option<Duration>),
    /// The main cores set up its serial port.
    UartSet,
}

/// What the main cores do to it.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Start,
    Call,
}

/// Where what it says goes.
pub type Says = Arc<dyn Fn(String) + Send + Sync>;

/// The LP core of a chip, for the breakpoints that tell of it.
#[derive(Clone)]
pub struct LpCore {
    told: Sender<Told>,
    around: Around,
    /// It, and what it has said since its last line.
    lp: Arc<Mutex<(Lp, Vec<u8>)>>,
}

impl LpCore {
    /// @calls_hp is told each time that it calls the main cores.
    pub fn new(chip: Chip, board: Handle, says: Says, calls_hp: Box<dyn Fn() + Send + Sync>) -> io::Result<LpCore> {
        let (told, news) = mpsc::channel();
        let around = Around { board, says, pads: Arc::default(), calls_hp: calls_hp.into() };
        let me = LpCore { told, around, lp: Arc::default() };
        let (around, lp) = (me.around.clone(), me.lp.clone());
        std::thread::Builder::new().name("lp-core".into()).spawn(move || run(&chip, &around, &lp, &news))?;
        Ok(me)
    }

    /// Where @image starts it, calls it or moves an LP pad.
    pub fn stores(image: &Image) -> Vec<Store> {
        [soc::WAKES, soc::CALLS, UART_CLOCK].iter().chain(&OUTPUTS).flat_map(|r| image.stores(*r)).collect()
    }

    /// What is done at @store.
    pub fn at(&self, store: Store) -> AtBreak {
        let me = self.clone();
        Box::new(move |s| {
            let Some((at, value)) = store.writes(s)? else { return Ok(()) };
            match at {
                soc::WAKES if value != 0 => {
                    s.write(&[(at, value)])?;
                    me.now(s, Does::Start)?;
                }
                soc::CALLS if value & soc::TO_LP != 0 => me.now(s, Does::Call)?,
                UART_CLOCK => drop(me.told.send(Told::UartSet)),
                at if OUTPUTS.contains(&at) => {
                    let is = s.words(&[soc::OUT, soc::ENABLE])?;
                    let output = soc::output(at, value, |r| if r == soc::OUT { is[0] } else { is[1] });
                    if let Some(output) = output {
                        s.write(&[output])?;
                        drive(s, &me.around.pads)?;
                    }
                }
                _ => {}
            }
            Ok(())
        })
    }

    /// The LP pads as they are, for a read of them.
    pub fn levels(&self, s: &mut Stopped) -> io::Result<u32> {
        pull(s, &self.around.pads)?;
        Ok(s.words(&[GPIO_IN])?[0] & 0xffff)
    }

    /// At this very moment of the main cores.
    fn now(&self, s: &mut Stopped, does: Does) -> io::Result<()> {
        let (next, _) = turn(s, &self.around, &self.lp, Some(does))?;
        let _ = self.told.send(Told::Next(next));
        Ok(())
    }
}

/// What the LP pads were last given on the main cores' side of them.
#[derive(Default)]
struct Pads {
    /// The ones that are driven.
    driven: u32,
    /// Each one's settings when its pulls were set.
    set: [u32; 16],
}

/// The LP pads' pull-ups and pull-downs, which esp-emu keeps and takes nowhere,
/// on the pads.
fn pull(s: &mut Stopped, pads: &Mutex<Pads>) -> io::Result<()> {
    let is = s.words(&std::array::from_fn::<_, 16, _>(|n| LP_PAD_0 + 4 * n as u32))?;
    let mut pads = pads.lock().unwrap_or_else(PoisonError::into_inner);
    for (n, now) in is.into_iter().enumerate() {
        if now & IS_LP == 0 || pads.set[n] == now {
            continue;
        }
        pads.set[n] = now;
        let mux = IO_MUX_0 + 4 * n as u32;
        let old = s.words(&[mux])?[0] & !(MUX_UP | MUX_DOWN);
        let to = |is: u32, bit: u32| if now & is != 0 { bit } else { 0 };
        s.write(&[(mux, old | to(LP_UP, MUX_UP) | to(LP_DOWN, MUX_DOWN))])?;
    }
    Ok(())
}

/// The LP pads' outputs, which esp-emu keeps and takes nowhere, on the pads:
/// as if the main cores drove them.
fn drive(s: &mut Stopped, pads: &Mutex<Pads>) -> io::Result<()> {
    pull(s, pads)?;
    let mut all = vec![soc::OUT, soc::ENABLE];
    all.extend((0..16).map(|n| LP_PAD_0 + 4 * n));
    all.extend((0..16).map(|n| soc::FROM_0 + 4 * n));
    let is = s.words(&all)?;
    // The others are an LP peripheral's, whose transfers do not go by the pads.
    let lp = (0..16)
        .filter(|n| is[2 + n] & IS_LP != 0 && is[18 + n] >> 3 & 0x3f == soc::FROM_OUT)
        .fold(0, |all, n| all | 1 << n);
    let on = is[1] & lp;
    let mut pads = pads.lock().unwrap_or_else(PoisonError::into_inner);
    let mut to: Vec<(u32, u32)> =
        (0..16).filter(|n| on & !pads.driven >> n & 1 != 0).map(|n| (GPIO_0_FROM + 4 * n, FROM_OUT)).collect();
    to.extend([(GPIO_OUT_SET, on & is[0]), (GPIO_OUT_CLEAR, on & !is[0]), (GPIO_ENABLE_SET, on)]);
    // A pad that went back to the main cores is theirs to set.
    to.push((GPIO_ENABLE_CLEAR, pads.driven & lp & !on));
    pads.driven = on;
    s.write(&to)
}

/// What is around the LP core.
#[derive(Clone)]
struct Around {
    board: Handle,
    says: Says,
    pads: Arc<Mutex<Pads>>,
    calls_hp: Arc<dyn Fn() + Send + Sync>,
}

fn update_uart(chip: &Chip) -> io::Result<()> {
    let mut quiet = 0;
    while quiet < UPDATES_OVER {
        let asked = chip.at_once(|s| {
            let asked = s.words(&[UART_UPDATE])?[0] & 1 != 0;
            if asked {
                s.write(&[(UART_UPDATE, 0)])?;
            }
            Ok(asked)
        })?;
        quiet = if asked { 0 } else { quiet + 1 };
        std::thread::sleep(UPDATE);
    }
    Ok(())
}

/// The LP core's turns, until nobody has it any more.
fn run(chip: &Chip, around: &Around, lp: &Arc<Mutex<(Lp, Vec<u8>)>>, news: &Receiver<Told>) {
    let mut next = None;
    loop {
        let told = match next {
            None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(next) => news.recv_timeout(next),
        };
        match told {
            Ok(Told::Next(when)) => next = when,
            Ok(Told::UartSet) => {
                let chip = chip.clone();
                std::thread::spawn(move || update_uart(&chip));
            }
            Err(RecvTimeoutError::Timeout) => {
                let (its, beside) = (lp.clone(), around.clone());
                let done = chip.at_once(move |s| turn(s, &beside, &its, None));
                // A chip that crashed or restarts is there again later.
                let (when, calls) = done.unwrap_or((Some(TURN), false));
                if calls {
                    (around.calls_hp)();
                }
                next = when;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// One turn of its: when the next one is, None until it is told, and whether it
/// calls the main cores.
fn turn(
    s: &mut Stopped,
    around: &Around,
    lp: &Mutex<(Lp, Vec<u8>)>,
    does: Option<Does>,
) -> io::Result<(Option<Duration>, bool)> {
    let mut lp = lp.lock().unwrap_or_else(PoisonError::into_inner);
    let (lp, line) = &mut *lp;
    let mut turn = Turn::start(s, around, line)?;
    let now = turn.now;
    match does {
        Some(Does::Start) => lp.start(now),
        Some(Does::Call) => lp.called(),
        None => {}
    }
    let clocks = turn.clocks();
    lp.run(now, clocks, &mut turn);
    let wakes = turn.read(soc::WAKES).unwrap_or(0);
    let calls = turn.end()?;
    let until = |at: u64| Duration::from_secs_f64((at.saturating_sub(now) as f64 / clocks.timer_hz).min(1.0));
    let next = match (lp.state, wakes & !soc::BY_HP) {
        (State::Dead, _) | (State::Asleep, 0) => None,
        (State::Asleep, soc::BY_TIMER) => lp.alarm().map(until),
        _ => Some(TURN),
    };
    Ok((next, calls))
}

/// The chip while it stands still for the LP core.
struct Turn<'a> {
    s: &'a mut Stopped,
    around: &'a Around,
    /// What it has said since its last line.
    line: &'a mut Vec<u8>,
    now: u64,
    /// The words of the chip that are known.
    known: HashMap<u32, u32>,
    /// What it wrote, in order.
    wrote: Vec<(u32, u32)>,
    left: Vec<(u32, Vec<u8>)>,
    calls: bool,
}

impl<'a> Turn<'a> {
    fn start(s: &'a mut Stopped, around: &'a Around, line: &'a mut Vec<u8>) -> io::Result<Turn<'a>> {
        pull(s, &around.pads)?;
        s.write(&[(soc::TIMER + 0x10, 1 << 28)])?;
        let blocks = s.blocks(&LOOKS_AT)?;
        let known: HashMap<u32, u32> = LOOKS_AT
            .iter()
            .zip(&blocks)
            .flat_map(|((at, _), bytes)| {
                let words = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b));
                (*at..).step_by(4).zip(words)
            })
            .collect();
        let now = (known[&(soc::TIMER + 0x18)] as u64 & 0xffff) << 32 | known[&(soc::TIMER + 0x14)] as u64;
        Ok(Turn { s, around, line, now, known, wrote: vec![], left: vec![], calls: false })
    }

    /// Its clocks, by what the main cores chose for them.
    fn clocks(&mut self) -> Clocks {
        let is = self.known[&CLOCK_SOURCES];
        let timer_hz = if is & 3 == 0 { 136e3 } else { 32768.0 };
        let core_hz = if is >> 2 & 3 == 0 { 16.5e6 } else { 40e6 };
        Clocks { core_hz, timer_hz }
    }

    /// What it did, done in the chip. Whether it calls the main cores.
    fn end(self) -> io::Result<bool> {
        if !self.wrote.is_empty() {
            self.s.write(&self.wrote)?;
        }
        if !self.left.is_empty() {
            self.s.write_blocks(&self.left)?;
        }
        if self.wrote.iter().any(|(at, _)| OUTPUTS.contains(at)) {
            drive(self.s, &self.around.pads)?;
        }
        Ok(self.calls)
    }
}

impl Outside for Turn<'_> {
    fn read(&mut self, at: u32) -> Option<u32> {
        if let Some(word) = self.known.get(&at) {
            return Some(*word);
        }
        let word = *self.s.words(&[at]).ok()?.first()?;
        self.known.insert(at, word);
        Some(word)
    }

    fn write(&mut self, at: u32, value: u32) -> Option<()> {
        self.known.insert(at, value);
        self.wrote.push((at, value));
        Some(())
    }

    fn memory(&mut self) -> Vec<u8> {
        let all = self.s.blocks(&[(soc::RAM.start, soc::RAM.len())]);
        all.ok().and_then(|mut all| all.pop()).unwrap_or_else(|| vec![0; soc::RAM.len()])
    }

    fn keep(&mut self, at: u32, bytes: &[u8]) {
        self.left.push((at, bytes.into()));
    }

    fn i2c(&mut self, bus: (u8, u8), addr: u8, write: &[u8], read: usize, more: bool) -> Option<Vec<u8>> {
        if bus != (kodedot_board::dot::SCL, kodedot_board::dot::SDA) {
            return None; // nobody is on those pads
        }
        self.around.board.i2c(addr, write, read, more)
    }

    fn said(&mut self, bytes: &[u8]) {
        for b in bytes {
            match b {
                b'\n' => (self.around.says)(format!("LP core: {}", String::from_utf8_lossy(self.line))),
                b'\r' => continue,
                b => {
                    self.line.push(*b);
                    continue;
                }
            }
            self.line.clear();
        }
    }

    fn call(&mut self) {
        self.calls = true;
    }

    fn news(&mut self, news: News) {
        (self.around.says)(match news {
            News::Fault { cause, at, value } => {
                format!("LP core: it broke at 0x{at:08x}: exception {cause}, mtval 0x{value:08x}")
            }
            News::Missing(what) => format!("LP core: Kode Emu does not emulate the {what} yet"),
            News::NoSuchCall(at) => {
                format!("LP core: Kode Emu does not have the function of its ROM at 0x{at:08x}, and it stops there")
            }
        });
    }
}
