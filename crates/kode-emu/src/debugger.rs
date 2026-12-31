//! The P4 in hand, over its `--gdb`: what esp-emu does not do by itself and
//! what it tells nobody. It serves one client only, so whoever needs the P4
//! asks here: the panel's answers ([`crate::reads`]), the codec's wires
//! ([`crate::wires`]) and the PARLIO sender ([`crate::parlio`]).
//!
//! The chip stands still while something is done to it, and its emulated time
//! with it.

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::chips::{Handle, Out};
use crate::reads::Reads;
use crate::registers::{Registers, Stopper};
use crate::{parlio, wires};

const RESTARTED: u8 = 1;
const APP: u8 = 2;
const VIDEO: u8 = 4;
const SOUND: u8 = 8;
const CARD: u8 = 16;

/// esp-emu does not hear a stop that is right after the chip went on.
const APART: Duration = Duration::from_millis(10);
/// One that is not answered by then was not heard.
const HEARD: Duration = Duration::from_millis(50);
/// How often what the PARLIO plays is looked at, while a reader is in front.
const PLAYS: Duration = Duration::from_millis(100);
/// How long a program that crashes takes to start over, at most.
const STARTS_OVER: Duration = Duration::from_secs(10);

/// What there is to do with the P4 stopped, asked from the board's thread,
/// which never waits for it.
#[derive(Clone)]
pub struct Debugger {
    chip: Arc<Chip>,
    asks: mpsc::Sender<()>,
    resets: mpsc::Sender<()>,
}

struct Chip {
    wanted: AtomicU8,
    /// Its esp-emu has gone.
    gone: AtomicBool,
    /// Held while the P4 is stopped.
    running: Mutex<Running>,
}

struct Running {
    /// None: nobody holds it.
    stop: Option<Stopper>,
    since: Instant,
}

impl Debugger {
    /// Of a P4 whose esp-emu serves GDB there.
    pub fn attach(at: SocketAddr, board: Handle, sink: Box<dyn Fn(Out) + Send>) -> io::Result<Debugger> {
        let gdb = Registers::connect(at)?;
        let running = Mutex::new(Running { stop: Some(gdb.stopper()?), since: Instant::now() });
        let chip = Arc::new(Chip { wanted: AtomicU8::new(0), gone: AtomicBool::new(false), running });
        let (asks, asked) = mpsc::channel();
        let (resets, reset) = mpsc::channel();
        let (c, b) = (chip.clone(), board.clone());
        std::thread::Builder::new().name("p4 stops".into()).spawn(move || c.stops(&asked, &b))?;
        let c = chip.clone();
        std::thread::Builder::new().name("p4".into()).spawn(move || {
            c.holds(at, gdb, &reset, &board, sink);
            c.gone.store(true, Ordering::SeqCst);
        })?;
        Ok(Debugger { chip, asks, resets })
    }

    fn ask(&self, what: u8) {
        self.chip.wanted.fetch_or(what, Ordering::SeqCst);
        let _ = self.asks.send(()); // or its esp-emu has gone
    }

    /// The P4 restarts: what runs next is another code.
    pub fn restarts(&self) {
        self.ask(RESTARTED);
        let _ = self.resets.send(());
    }

    /// An app has started.
    pub fn starts(&self) {
        self.ask(APP);
    }

    /// The video starts.
    pub fn streams(&self) {
        self.ask(VIDEO);
    }

    /// The codec's wires have to be read again.
    pub fn sounds(&self) {
        self.ask(SOUND);
    }
}

impl Chip {
    /// Stops it for whatever is asked, until there is somebody at it.
    fn stops(&self, asked: &mpsc::Receiver<()>, board: &Handle) {
        let mut plays = false;
        while !self.gone.load(Ordering::SeqCst) {
            match asked.recv_timeout(PLAYS) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let read = board.rfid_is_read();
                    if read {
                        self.wanted.fetch_or(CARD, Ordering::SeqCst);
                    } else if plays {
                        let _ = board.play_rfid(None); // or it has gone
                    }
                    plays = read;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let mut told: Option<Instant> = None;
            while self.wanted.load(Ordering::SeqCst) != 0 && !self.gone.load(Ordering::SeqCst) {
                if let Ok(running) = self.running.try_lock() {
                    let rested = running.since.elapsed() >= APART;
                    if let Some(stop) = running.stop.as_ref().filter(|_| rested) {
                        if told.is_none_or(|t| t.elapsed() >= HEARD) {
                            let _ = stop.stop();
                            told = Some(Instant::now());
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// At each stop does what is asked, until its esp-emu goes.
    fn holds(
        &self,
        at: SocketAddr,
        mut gdb: Registers,
        resets: &mpsc::Receiver<()>,
        board: &Handle,
        sink: Box<dyn Fn(Out) + Send>,
    ) {
        let mut reads = Reads::new(board.clone(), sink);
        loop {
            while let Ok(why) = gdb.stopped() {
                let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
                let breakpoint = why.contains("swbreak");
                if !breakpoint && !why.starts_with("T02") {
                    // The program crashed: esp-emu halts it there while somebody is at its
                    // GDB, and says where it was once it is left alone.
                    running.stop = None;
                    resets.try_iter().for_each(drop);
                    let _ = gdb.detach();
                    break;
                }
                // What fails is not done, and the program goes on: it cannot be left stopped.
                if breakpoint {
                    let _ = reads.take(&mut gdb);
                }
                self.does(&mut gdb, &mut reads, board);
                running.since = Instant::now();
                if gdb.go().is_err() {
                    return;
                }
            }
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            if running.stop.take().is_some() {
                return; // it did not crash: there is no esp-emu any more
            }
            drop(running);
            if resets.recv_timeout(STARTS_OVER).is_err() {
                return;
            }
            let Ok(again) = Registers::connect(at) else { return };
            gdb = again;
            reads.forgotten();
            running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            *running = Running { stop: gdb.stopper().ok(), since: Instant::now() };
        }
    }

    fn does(&self, gdb: &mut Registers, reads: &mut Reads, board: &Handle) {
        let wanted = self.wanted.swap(0, Ordering::SeqCst);
        if wanted & RESTARTED != 0 {
            let _ = reads.forget(gdb);
            let _ = parlio::make_ready(gdb);
        }
        if wanted & APP != 0 {
            let _ = reads.look(gdb);
        }
        if wanted & VIDEO != 0 {
            let _ = reads.measure(gdb);
        }
        if wanted & SOUND != 0 {
            board.set_wires(wires::read(gdb));
        }
        if wanted & CARD != 0 {
            if let Ok(played) = parlio::played(gdb) {
                let _ = board.play_rfid(played); // or it has gone
            }
        }
    }
}
