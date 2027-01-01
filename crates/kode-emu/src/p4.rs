//! What the board needs done to the P4 as it runs, over its debugger
//! ([`crate::registers`]): the panel's answers ([`crate::reads`]), the codec's
//! wires ([`crate::wires`]) and the PARLIO sender ([`crate::parlio`]).

use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use crate::chips::Handle;
use crate::reads::{Reads, Sink};
use crate::registers::{Chip, Stopped};
use crate::{parlio, wires};

const RESTARTED: u8 = 1;
const APP: u8 = 2;
const VIDEO: u8 = 4;
const SOUND: u8 = 8;
const CARD: u8 = 16;

/// How often what the PARLIO plays is looked at, while a reader is in front:
/// some 4 ms of the chip's each time.
const PLAYS: Duration = Duration::from_millis(100);
/// The code of an app that starts is looked for before it reads the panel: with
/// its flash out of reach, this soon again.
const SOON: Duration = Duration::from_micros(200);
/// …so many times, and then at each of [`PLAYS`].
const TRIES: u32 = 50;
/// A chip that crashed cannot be reached for a while.
const AGAIN: Duration = Duration::from_millis(20);

/// Asked from the board's thread, which never waits for it.
#[derive(Clone)]
pub struct P4 {
    wanted: Arc<AtomicU8>,
    asks: mpsc::Sender<()>,
    over: Arc<AtomicBool>,
}

impl P4 {
    pub fn serve(chip: Chip, board: Handle, sink: Sink) -> io::Result<P4> {
        let (asks, asked) = mpsc::channel();
        let p4 = P4 { wanted: Arc::default(), asks, over: Arc::default() };
        let (wanted, over) = (p4.wanted.clone(), p4.over.clone());
        std::thread::Builder::new().name("p4".into()).spawn(move || {
            let reads = Reads::new(board.clone(), sink);
            let (mut plays, mut tries) = (false, 0);
            loop {
                // Until its esp-emu goes.
                let asked = asked.recv_timeout(PLAYS);
                if over.load(Ordering::SeqCst) {
                    return;
                }
                match asked {
                    Ok(()) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let read = board.rfid_is_read();
                        if read {
                            wanted.fetch_or(CARD, Ordering::SeqCst);
                        } else if plays && board.play_rfid(None).is_err() {
                            return;
                        }
                        plays = read;
                        if tries > TRIES {
                            wanted.fetch_or(APP, Ordering::SeqCst);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                while wanted.load(Ordering::SeqCst) != 0 {
                    let (all, reads, board) = (wanted.clone(), reads.clone(), board.clone());
                    let job = move |s: &mut Stopped| Ok(does(s, all.swap(0, Ordering::SeqCst), &reads, &board));
                    // What fails is not done, and the program goes on.
                    match chip.at_once(job) {
                        Ok(0) => tries = 0,
                        Ok(_) if tries >= TRIES => tries = TRIES + 1,
                        Ok(later) => {
                            tries += 1;
                            // One that restarted meanwhile runs another code.
                            let again = |now| (now & RESTARTED == 0).then_some(now | later);
                            let _ = wanted.try_update(Ordering::SeqCst, Ordering::SeqCst, again);
                            std::thread::sleep(SOON);
                        }
                        Err(e) if matches!(e.kind(), ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof) => return,
                        Err(_) => std::thread::sleep(AGAIN),
                    }
                }
            }
        })?;
        Ok(p4)
    }

    fn ask(&self, what: u8) {
        self.wanted.fetch_or(what, Ordering::SeqCst);
        let _ = self.asks.send(()); // or its esp-emu has gone
    }

    /// Its esp-emu has gone.
    pub fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
        let _ = self.asks.send(());
    }

    /// The P4 restarts: what runs next is another code.
    pub fn restarts(&self) {
        self.wanted.fetch_and(!APP, Ordering::SeqCst);
        self.ask(RESTARTED);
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

/// Says what could not be done yet.
fn does(s: &mut Stopped, wanted: u8, reads: &Reads, board: &Handle) -> u8 {
    let mut later = 0;
    if wanted & RESTARTED != 0 {
        let _ = reads.forget(s);
        let _ = parlio::make_ready(s);
    }
    if wanted & APP != 0 && reads.look(s).is_err_and(|e| e.kind() == ErrorKind::WouldBlock) {
        let _ = reads.look_when_back(s);
        later = APP;
    }
    if wanted & VIDEO != 0 {
        let _ = reads.measure(s);
    }
    if wanted & SOUND != 0 {
        board.set_wires(wires::read(s));
    }
    if wanted & CARD != 0 {
        if let Ok(played) = parlio::played(s) {
            let _ = board.play_rfid(played); // or it has gone
        }
    }
    later
}
