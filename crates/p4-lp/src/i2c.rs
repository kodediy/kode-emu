//! The LP I2C as a master: a list of commands that it runs when it is told to,
//! with a FIFO each way. A transfer longer than the FIFO comes in pieces, each
//! ended by an END, and is one for the chips on the bus.

use std::collections::VecDeque;

use crate::soc::Outside;

const CTR: u32 = 0x04;
const SR: u32 = 0x08;
const FIFO_CONF: u32 = 0x18;
const DATA: u32 = 0x1c;
pub const RAW: u32 = 0x20;
const CLR: u32 = 0x24;
pub const ENA: u32 = 0x28;
const STATUS: u32 = 0x2c;
const COMMANDS: std::ops::Range<u32> = 0x58..0x78;

const START: u32 = 1 << 5;
const FSM_RST: u32 = 1 << 10;
const RX_RST: u32 = 1 << 12;
const TX_RST: u32 = 1 << 13;
const DONE: u32 = 1 << 31;

const END_DETECT: u32 = 1 << 3;
const COMPLETE: u32 = 1 << 7;
const NACK: u32 = 1 << 10;
const DET_START: u32 = 1 << 15;
/// What a FIFO holds.
const FIFO: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct I2c {
    pub raw: u32,
    commands: [u32; 8],
    tx: VecDeque<u8>,
    rx: VecDeque<u8>,
    now: Transfer,
}

/// One between a START and the next.
#[derive(Clone, Debug, Default)]
struct Transfer {
    open: bool,
    /// Whom, once told: the 7 bits and whether it is read.
    to: Option<(u8, bool)>,
    /// What was written to it that the chip has not had yet.
    wrote: Vec<u8>,
    /// It has already given some of what is read.
    read: bool,
}

impl I2c {
    /// None for what is a plain register.
    pub fn read(&mut self, at: u32, ena: u32) -> Option<u32> {
        Some(match at {
            SR => (self.now.open as u32) << 4 | (self.rx.len() as u32) << 8 | (self.tx.len() as u32) << 18,
            DATA => self.rx.pop_front().unwrap_or(0) as u32,
            RAW => self.raw,
            STATUS => self.raw & ena,
            CLR => 0,
            at if COMMANDS.contains(&at) => self.commands[(at - COMMANDS.start) as usize / 4],
            _ => return None,
        })
    }

    /// Whether it was one of its own. @bus is where its pads go, (SCL, SDA).
    pub fn write(&mut self, at: u32, value: u32, bus: (u8, u8), outside: &mut impl Outside) -> bool {
        match at {
            CTR => {
                if value & FSM_RST != 0 {
                    self.now = Transfer::default();
                }
                if value & START != 0 {
                    self.run(bus, outside);
                }
                return false;
            }
            FIFO_CONF => {
                if value & RX_RST != 0 {
                    self.rx.clear();
                }
                if value & TX_RST != 0 {
                    self.tx.clear();
                }
                return false;
            }
            DATA => {
                if self.tx.len() < FIFO {
                    self.tx.push_back(value as u8);
                }
            }
            CLR => self.raw &= !value,
            at if COMMANDS.contains(&at) => self.commands[(at - COMMANDS.start) as usize / 4] = value,
            _ => return false,
        }
        true
    }

    fn run(&mut self, bus: (u8, u8), outside: &mut impl Outside) {
        for n in 0..self.commands.len() {
            let command = self.commands[n];
            let (count, checks) = ((command & 0xff) as usize, command & 1 << 8 != 0);
            self.commands[n] |= DONE;
            match command >> 11 & 7 {
                6 => {
                    // What was written and what is now read go together: the
                    // chip has both when the read comes.
                    self.now =
                        Transfer { open: true, wrote: std::mem::take(&mut self.now.wrote), ..Transfer::default() };
                    self.raw |= DET_START;
                }
                1 => {
                    let acked = (0..count).all(|_| {
                        let byte = self.tx.pop_front().unwrap_or(0);
                        self.byte(byte, bus, outside)
                    });
                    if !acked && checks {
                        self.raw |= NACK;
                        self.now = Transfer::default();
                        return;
                    }
                }
                3 => {
                    let (addr, _) = self.now.to.unwrap_or((0x7f, true));
                    let wrote = std::mem::take(&mut self.now.wrote);
                    // With no chip there the line stays high.
                    let got = outside.i2c(bus, addr, &wrote, count, self.now.read).unwrap_or_else(|| vec![0xff; count]);
                    self.now.read = true;
                    self.rx.extend(got);
                    self.rx.truncate(FIFO);
                }
                2 => {
                    self.wrote(bus, outside);
                    self.now = Transfer::default();
                    self.raw |= COMPLETE;
                    return;
                }
                4 => {
                    self.raw |= END_DETECT;
                    return;
                }
                _ => {}
            }
        }
    }

    /// A byte goes out: whether somebody took it.
    fn byte(&mut self, byte: u8, bus: (u8, u8), outside: &mut impl Outside) -> bool {
        if self.now.to.is_some() {
            self.now.wrote.push(byte);
            return true;
        }
        let (addr, reads) = (byte >> 1, byte & 1 != 0);
        self.now.to = Some((addr, reads));
        if !reads {
            // A write that no read followed was one by itself.
            self.wrote(bus, outside);
        }
        outside.i2c(bus, addr, &[], 0, false).is_some()
    }

    fn wrote(&mut self, bus: (u8, u8), outside: &mut impl Outside) {
        if let (Some((addr, _)), false) = (self.now.to, self.now.wrote.is_empty()) {
            let _ = outside.i2c(bus, addr, &std::mem::take(&mut self.now.wrote), 0, false);
        }
    }
}
