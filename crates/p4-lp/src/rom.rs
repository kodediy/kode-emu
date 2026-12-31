//! The LP ROM's functions, which a program for the LP core calls at fixed
//! addresses (ESP-IDF's esp32p4lp.rom*.ld). The ROM itself is Espressif's and
//! is not here: these do what each one's interface says.

use crate::cpu::{Bus, Cpu};

pub const ROM: std::ops::Range<u32> = 0x5010_0000..0x5010_8000;

/// Where a character goes that `ets_printf` writes, when the program said.
#[derive(Clone, Debug, Default)]
pub struct Rom {
    putc: [Option<u32>; 2],
    /// What `ets_printf` has still to give to the program's own function.
    left: std::collections::VecDeque<u8>,
    /// Where it goes back to then.
    back: u32,
}

/// What a call did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Called {
    Done,
    /// For the ROM's own serial port.
    Said(Vec<u8>),
    /// The one there is not here.
    Unknown(u32),
}

/// Where the program's `putc` comes back to: no function starts there.
const AFTER_PUTC: u32 = ROM.start + 0x7ffc;

const A0: usize = 10;
const RA: usize = 1;

impl Rom {
    /// The core is at @cpu.pc, in the ROM: does what is there and goes back.
    pub fn call(&mut self, cpu: &mut Cpu, bus: &mut impl Bus) -> Called {
        let [a0, a1, a2] = [cpu.x[A0], cpu.x[A0 + 1], cpu.x[A0 + 2]];
        let mut result = a0;
        let mut said = vec![];
        let byte = |bus: &mut dyn Bus, at: u32| bus.read(at, 1).unwrap_or(0) as u8;
        cpu.cycles += 10;
        match cpu.pc - ROM.start {
            0x0a4 => {
                let text = printf(cpu, bus);
                result = text.len() as u32;
                if self.putc[0].is_some() {
                    (self.left, self.back) = (text.into(), cpu.x[RA]);
                    self.next(cpu);
                    return Called::Done;
                }
                said = text;
            }
            0x7ffc => {
                self.next(cpu);
                return Called::Done;
            }
            0x0a8 => self.putc[0] = Some(a0).filter(|p| *p != 0),
            0x0ac => self.putc[1] = Some(a0).filter(|p| *p != 0),
            0x0b0 => cpu.cycles += a0 as u64 * 16,
            0x0b4 => (result, said) = (0, vec![a0 as u8]),
            0x0b8 => {}
            0x134 => (0..a2).for_each(|i| {
                let _ = bus.write(a0.wrapping_add(i), 1, a1);
            }),
            0x138 => (0..a2).for_each(|i| copy(bus, a0, a1, i)),
            0x13c if a0 > a1 => (0..a2).rev().for_each(|i| copy(bus, a0, a1, i)),
            0x13c => (0..a2).for_each(|i| copy(bus, a0, a1, i)),
            0x140 => {
                let differs = (0..a2).map(|i| (byte(bus, a0 + i), byte(bus, a1 + i))).find(|(a, b)| a != b);
                result = differs.map_or(0, |(a, b)| (a as i32 - b as i32) as u32);
            }
            0x144 | 0x148 => {
                let most = if cpu.pc - ROM.start == 0x148 { a2 } else { u32::MAX };
                let mut ended = false;
                for i in 0..most {
                    let b = if ended { 0 } else { byte(bus, a1.wrapping_add(i)) };
                    let _ = bus.write(a0.wrapping_add(i), 1, b as u32);
                    ended |= b == 0;
                    if ended && most == u32::MAX {
                        break;
                    }
                }
            }
            0x14c | 0x150 => {
                let most = if cpu.pc - ROM.start == 0x150 { a2 } else { u32::MAX };
                result = 0;
                for i in 0..most {
                    let (a, b) = (byte(bus, a0.wrapping_add(i)), byte(bus, a1.wrapping_add(i)));
                    if a != b || a == 0 {
                        result = (a as i32 - b as i32) as u32;
                        break;
                    }
                }
            }
            0x154 => result = text(bus, a0).len() as u32,
            other => return Called::Unknown(ROM.start + other),
        }
        cpu.x[A0] = result;
        cpu.pc = cpu.x[RA];
        if said.is_empty() {
            Called::Done
        } else {
            Called::Said(said)
        }
    }

    /// The next character to the program's own function, or back from the call.
    fn next(&mut self, cpu: &mut Cpu) {
        match (self.left.pop_front(), self.putc[0]) {
            (Some(b), Some(putc)) => (cpu.x[A0], cpu.x[RA], cpu.pc) = (b as u32, AFTER_PUTC, putc),
            _ => (cpu.x[RA], cpu.pc) = (self.back, self.back),
        }
    }
}

fn copy(bus: &mut impl Bus, to: u32, from: u32, i: u32) {
    if let Some(b) = bus.read(from.wrapping_add(i), 1) {
        let _ = bus.write(to.wrapping_add(i), 1, b);
    }
}

/// The text at @at.
fn text(bus: &mut impl Bus, at: u32) -> Vec<u8> {
    (at..at.saturating_add(0x8000)).map_while(|at| bus.read(at, 1).filter(|b| *b != 0)).map(|b| b as u8).collect()
}

/// `ets_printf`: a small printf, with no floats.
fn printf(cpu: &Cpu, bus: &mut impl Bus) -> Vec<u8> {
    let format = text(bus, cpu.x[A0]);
    // The first seven after it come in registers, the others on the stack.
    let mut n = 0;
    let mut next = |bus: &mut dyn Bus| {
        n += 1;
        if n < 8 {
            cpu.x[A0 + n]
        } else {
            bus.read(cpu.x[2].wrapping_add(4 * (n as u32 - 8)), 4).unwrap_or(0)
        }
    };
    let (mut out, mut from) = (vec![], format.iter().copied().peekable());
    while let Some(c) = from.next() {
        if c != b'%' {
            out.push(c);
            continue;
        }
        let left = from.next_if_eq(&b'-').is_some();
        let zero = from.next_if_eq(&b'0').is_some();
        let mut width = 0usize;
        while let Some(d) = from.next_if(u8::is_ascii_digit) {
            width = (width * 10 + (d - b'0') as usize).min(256);
        }
        while from.next_if(|c| matches!(c, b'l' | b'h' | b'z')).is_some() {}
        let one = match from.next() {
            Some(b'd' | b'i') => (next(bus) as i32).to_string().into_bytes(),
            Some(b'u') => next(bus).to_string().into_bytes(),
            Some(b'x') => format!("{:x}", next(bus)).into_bytes(),
            Some(b'X') => format!("{:X}", next(bus)).into_bytes(),
            Some(b'p') => format!("0x{:08x}", next(bus)).into_bytes(),
            Some(b'c') => vec![next(bus) as u8],
            Some(b's') => {
                let at = next(bus);
                text(&mut Whole(bus), at)
            }
            Some(other) => vec![other],
            None => break,
        };
        let pad = width.saturating_sub(one.len());
        match (left, zero, one.first()) {
            (true, ..) => {
                out.extend(&one);
                out.extend(vec![b' '; pad]);
            }
            (_, true, Some(b'-')) => {
                out.push(b'-');
                out.extend(vec![b'0'; pad]);
                out.extend(&one[1..]);
            }
            (_, zero, _) => {
                out.extend(vec![if zero { b'0' } else { b' ' }; pad]);
                out.extend(&one);
            }
        }
    }
    out
}

/// A bus behind a reference.
struct Whole<'a>(&'a mut dyn Bus);

impl Bus for Whole<'_> {
    fn read(&mut self, at: u32, bytes: u32) -> Option<u32> {
        self.0.read(at, bytes)
    }

    fn write(&mut self, at: u32, bytes: u32, value: u32) -> Option<()> {
        self.0.write(at, bytes, value)
    }
}
