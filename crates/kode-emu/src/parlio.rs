//! The P4's PARLIO sender, which esp-emu 1.7.0 has as plain memory: what is
//! written there stays, and nothing plays. A program waits for ever for it to
//! be ready, and kode-sdk's `kdrv_rfid` imitates a card with it. Here it is
//! made ready, over esp-emu's `--gdb` ([`crate::registers`]), and while a
//! 125 kHz reader is in front, what it was given to play on the pin that loads
//! the antenna is read from the chip's memory and played.

use std::io;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use kodedot_board::rfid::{Played, PIN_FIELD, PIN_PULL};

use crate::chips::Handle;
use crate::registers::Registers;

/// How often it is looked at: some 4 ms of the chip's each time.
const EVERY: Duration = Duration::from_millis(100);

const DATA_CFG: u32 = 0x500C_F010;
const START_CFG: u32 = 0x500C_F014;
/// Its bit 31: the FIFO takes data.
const STATUS: u32 = 0x500C_F024;
const READY: u32 = 1 << 31;
/// The clock of PARLIO's sender: source and divider, and the divider's fraction.
const CLOCK: [u32; 2] = [0x500E_6088, 0x500E_608C];
/// Which signal goes out by [`PIN_PULL`], and the sender's first line.
const PIN_OUT: u32 = 0x500E_0558 + 4 * PIN_PULL as u32;
const LINE_0: u32 = 188;
/// Which pin gives the sender's external clock.
const CLOCK_IN: u32 = 0x500E_0158 + 4 * 187;
/// The three AXI DMA channels out: the list's address and whom it feeds.
const LISTS: [u32; 3] = [0x5008_A15C, 0x5008_A1C4, 0x5008_A22C];
const FEEDS: u32 = 0x20;
const PARLIO: u32 = 3;

/// How long a program that crashes takes to start over, at most.
const STARTS_OVER: Duration = Duration::from_secs(10);

/// Follow the P4's PARLIO, ready again after each of @resets, until its
/// esp-emu goes.
pub fn follow(at: SocketAddr, board: &Handle, resets: &Receiver<()>) {
    let mut ready = true;
    while let Ok(mut chip) = Registers::connect(at) {
        while watch(&mut chip, board, resets, &mut ready).is_ok() {}
        // A crash, told by now as with no debugger; or esp-emu's end.
        if resets.recv_timeout(STARTS_OVER).is_err() {
            return;
        }
        ready = false;
    }
}

/// Look at it once: an error, when it no longer answers.
fn watch(c: &mut Registers, board: &Handle, resets: &Receiver<()>, ready: &mut bool) -> io::Result<()> {
    match resets.recv_timeout(EVERY) {
        Ok(()) => *ready = false,
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::BrokenPipe.into()),
    }
    let mut look = || {
        if c.crashed()? {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        if !*ready {
            c.stopped(|c| c.write(STATUS, READY))?;
            *ready = true;
        }
        // All of it each time: another card may be played from the same place.
        let read = |c: &mut Registers| sender(c)?.map(|s| s.played(c)).transpose();
        board.play_rfid(if board.rfid_is_read() { c.stopped(read)? } else { None })
    };
    match look() {
        // Slow to answer it may be.
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(()),
        done => done,
    }
}

/// The sender as it is set, while it plays on the antenna's pin.
#[derive(Clone, Debug, PartialEq)]
struct Sender {
    data: u32,
    clock: [u32; 2],
    clock_in: u32,
    pin_out: u32,
    list: u32,
}

fn sender(c: &mut Registers) -> io::Result<Option<Sender>> {
    if c.word(START_CFG)? >> 31 == 0 {
        return Ok(None);
    }
    let pin_out = c.word(PIN_OUT)?;
    if !(LINE_0..LINE_0 + 16).contains(&(pin_out & 0x1FF)) {
        return Ok(None);
    }
    for at in LISTS {
        if c.word(at + FEEDS)? & 0x3F == PARLIO {
            return Ok(Some(Sender {
                data: c.word(DATA_CFG)?,
                clock: [c.word(CLOCK[0])?, c.word(CLOCK[1])?],
                clock_in: c.word(CLOCK_IN)?,
                pin_out,
                list: c.word(at)?,
            }));
        }
    }
    Ok(None)
}

impl Sender {
    /// The DMA's list, read through: owner, size and length, the bytes, the next.
    fn played(&self, c: &mut Registers) -> io::Result<Played> {
        const MOST: usize = 64;
        let (mut at, mut bytes) = (self.list, vec![]);
        for _ in 0..MOST {
            let head = c.word(at)?;
            let from = c.word(at + 4)?;
            bytes.extend(c.bytes(from, (head >> 12 & 0xFFF) as usize)?);
            at = c.word(at + 8)?;
            if at == 0 || at == self.list {
                break;
            }
        }
        let mut bits = self.bits(&bytes);
        let looped = at != 0;
        if !looped {
            bits.truncate((self.data >> 9 & 0x7_FFFF) as usize >> (self.data >> 29).min(4));
        }
        Ok(Played { bits, bit_ns: self.bit_ns(), looped })
    }

    /// The line on the antenna's pin, of the one to sixteen that share the bytes.
    fn bits(&self, bytes: &[u8]) -> Vec<bool> {
        let wide = 1 << (self.data >> 29).min(4);
        let line = ((self.pin_out & 0x1FF) - LINE_0) as usize;
        let last_first = self.data >> 28 & 1 != 0 && wide < 8;
        let inverted = self.pin_out >> 9 & 1 != 0;
        (0..bytes.len() * 8 / wide)
            .map(|i| {
                let (byte, bit) = (i * wide / 8, i * wide % 8);
                let bit = if last_first { 8 - wide - bit } else { bit } + line;
                line < wide && (bytes[byte + bit / 8] >> (bit % 8) & 1 != 0)
            })
            .map(|b| b != inverted)
            .collect()
    }

    /// None: the clock is the field's in front.
    fn bit_ns(&self) -> Option<f64> {
        let [set, part] = self.clock;
        let source = match set >> 16 & 3 {
            0 => 40.0e6,
            1 => 17.5e6,
            2 => 160.0e6,
            // From another pin it has no clock that is known: it stays still.
            _ if self.clock_in & 0x3F == u32::from(PIN_FIELD) => return None,
            _ => return Some(f64::INFINITY),
        };
        let (over, under) = (part & 0xFF, part >> 8 & 0xFF);
        let part = if under == 0 { 0.0 } else { f64::from(over) / f64::from(under) };
        Some((f64::from(set >> 19 & 0xFF) + 1.0 + part) * 1.0e9 / source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Sender = Sender { data: 0, clock: [0, 0], clock_in: 46, pin_out: LINE_0, list: 0 };

    #[test]
    fn the_line_on_the_pin_is_told_from_the_others() {
        let on = |s: Sender, bytes: &[u8]| s.bits(bytes).iter().map(|b| if *b { '1' } else { '0' }).collect::<String>();
        assert_eq!(on(SET, &[0b0000_0101]), "10100000");
        assert_eq!(on(Sender { data: 1 << 28, ..SET }, &[0b0000_0101]), "00000101");
        assert_eq!(on(Sender { pin_out: LINE_0 | 1 << 9, ..SET }, &[0b0000_0101]), "01011111", "inverted");
        // Two lines, the second on the pin; then sixteen.
        assert_eq!(on(Sender { data: 1 << 29, pin_out: LINE_0 + 1, ..SET }, &[0b1000_0010]), "1001");
        assert_eq!(on(Sender { data: 4 << 29, pin_out: LINE_0 + 9, ..SET }, &[0, 2, 0xFF, 0]), "10");
    }

    #[test]
    fn a_bit_lasts_what_its_clock_says() {
        // 40 MHz by 160, as kode-sdk has it: 250 kHz.
        assert_eq!(Sender { clock: [159 << 19, 0], ..SET }.bit_ns(), Some(4000.0));
        assert_eq!(Sender { clock: [2 << 16 | 1 << 19, 1 | 2 << 8], ..SET }.bit_ns(), Some(15.625));
        assert_eq!(Sender { clock: [3 << 16, 0], ..SET }.bit_ns(), None);
        assert_eq!(Sender { clock: [3 << 16, 0], clock_in: 3, ..SET }.bit_ns(), Some(f64::INFINITY));
    }
}
