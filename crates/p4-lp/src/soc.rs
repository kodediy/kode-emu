//! The LP core with its memory and its peripherals, run up to a moment of the
//! chip's LP timer. It keeps only what no register of the chip holds: the
//! others are read from the chip and written to it, for the main cores set
//! them too.

use crate::cpu::{Bus, Cpu, Next};
use crate::i2c::{self, I2c};
use crate::rom::{Called, Rom, ROM};

/// The rest of the chip and of the board.
pub trait Outside {
    /// The word at @at, which is a multiple of 4. None where there is nothing.
    fn read(&mut self, at: u32) -> Option<u32>;
    fn write(&mut self, at: u32, value: u32) -> Option<()>;
    /// Its memory as it now is, asked for only when it runs.
    fn memory(&mut self) -> Vec<u8>;
    /// What it left at @at of its memory.
    fn keep(&mut self, at: u32, bytes: &[u8]);
    /// A transfer on the I2C bus at those pads (SCL, SDA): what was read, or
    /// None when nobody is there. @more is the next piece of a read.
    fn i2c(&mut self, bus: (u8, u8), addr: u8, write: &[u8], read: usize, more: bool) -> Option<Vec<u8>>;
    /// What it wrote on a serial port.
    fn said(&mut self, bytes: &[u8]);
    /// It calls the main cores: out of their sleep, or with an interrupt.
    fn call(&mut self);
    fn news(&mut self, news: News);
}

/// What whoever writes the program should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// An exception, as the manual numbers them, and where.
    Fault { cause: u32, at: u32, value: u32 },
    /// It uses something that is not emulated.
    Missing(&'static str),
    /// It calls a function of the ROM that is not here, and stops.
    NoSuchCall(u32),
}

pub const RAM: std::ops::Range<u32> = 0x5010_8000..0x5011_0000;

pub const LP_SYS: u32 = 0x5011_0000;
const BOOT: u32 = LP_SYS + 0x18;
/// Where the ROM jumps to.
const APP_BOOT: u32 = LP_SYS + 0x28;

pub const TIMER: u32 = 0x5011_2000;
const TARGET_LOW: u32 = TIMER + 0x08;
const TARGET_HIGH: u32 = TIMER + 0x0c;
const UPDATE: u32 = TIMER + 0x10;
const NOW_LOW: u32 = TIMER + 0x14;
const NOW_HIGH: u32 = TIMER + 0x18;
const TIMER_RAW: u32 = TIMER + 0x38;
const TIMER_ST: u32 = TIMER + 0x3c;
const TIMER_ENA: u32 = TIMER + 0x40;
const TIMER_CLR: u32 = TIMER + 0x44;
const ALARM: u32 = 1 << 31;

pub const PMU: u32 = 0x5011_5000;
const LP_RAW: u32 = PMU + 0x174;
const LP_ST: u32 = PMU + 0x178;
const LP_ENA: u32 = PMU + 0x17c;
const LP_CLR: u32 = PMU + 0x180;
const POWER_0: u32 = PMU + 0x184;
const RESETS_ASLEEP: u32 = 1 << 30;
const POWER_1: u32 = PMU + 0x188;
const SLEEP: u32 = 1 << 31;
/// What may wake it: the main cores set it to start it.
pub const WAKES: u32 = PMU + 0x18c;
/// The main cores and this one call each other here.
pub const CALLS: u32 = PMU + 0x19c;
pub const TO_LP: u32 = 1 << 31;
const TO_HP: u32 = 1 << 30;
const CALLED: u32 = 1 << 31;

const BY_PADS: u32 = 1 << 9;
pub const BY_TIMER: u32 = 1 << 18;
pub const BY_HP: u32 = 1 << 22;

pub const GPIO: u32 = 0x5012_a000;
pub const OUT: u32 = GPIO + 0x08;
pub const OUT_SET: u32 = GPIO + 0x0c;
pub const OUT_CLEAR: u32 = GPIO + 0x10;
pub const ENABLE: u32 = GPIO + 0x14;
pub const ENABLE_SET: u32 = GPIO + 0x18;
pub const ENABLE_CLEAR: u32 = GPIO + 0x1c;
const STATUS: u32 = GPIO + 0x20;
const STATUS_SET: u32 = GPIO + 0x24;
const STATUS_CLEAR: u32 = GPIO + 0x28;
const IN: u32 = GPIO + 0x30;
const PIN_0: u32 = GPIO + 0x34;
/// Which pad is each signal's, in bits 7..2: the LP I2C's SCL is the first and its SDA the next.
const SIGNAL_0: u32 = GPIO + 0x74;
/// The main cores' view of the same pads.
const PADS: u32 = 0x500e_003c;
const LP: u32 = 0xffff;
/// Each pad's: where its output comes from, and this from OUT.
pub const FROM_0: u32 = GPIO + 0xf4;
pub const FROM_OUT: u32 = 32;

const UART: u32 = 0x5012_1000;
const UART_RAW: u32 = UART + 0x04;
const UART_ST: u32 = UART + 0x08;
const UART_ENA: u32 = UART + 0x0c;
const UART_CLR: u32 = UART + 0x10;
const UART_STATUS: u32 = UART + 0x1c;
const UART_UPDATE: u32 = UART + 0x98;
/// Its FIFO is empty and all of it is out: at once, here.
const SENT: u32 = 1 << 1 | 1 << 14;

const I2C: u32 = 0x5012_2000;

/// What is not here, and what it is called.
const MISSING: [(u32, &str); 4] =
    [(0x5011_8000, "LP mailbox"), (0x5012_3000, "LP SPI"), (0x5012_5000, "LP I2S"), (0x5012_7000, "LP ADC")];

/// Interrupts of the LP core, as its vector table has them.
const BY_UART_INT: u32 = 1 << 7;
const BY_I2C_INT: u32 = 1 << 17;
const BY_GPIO_INT: u32 = 1 << 18;
const BY_PMU_INT: u32 = 1 << 25;
const BY_TIMER_INT: u32 = 1 << 27;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Until it is called.
    #[default]
    Asleep,
    Runs,
    /// In a `wfi`.
    Waits,
    /// It cannot go on.
    Dead,
}

/// How fast its clocks go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clocks {
    pub core_hz: f64,
    /// The LP timer's.
    pub timer_hz: f64,
}

/// How far behind it may be left and still make it up, in seconds: a computer
/// that stood still does not run it all.
const CATCH_UP: f64 = 0.05;

/// The piece of memory that is given back when some of it changed.
const PIECE: usize = 64;

pub struct Lp {
    /// Empty until it runs, for the main cores write it too.
    ram: Vec<u8>,
    /// As it was then.
    was: Vec<u8>,
    pub state: State,
    cpu: Cpu,
    rom: Rom,
    parts: Parts,
}

/// What is in it but its processor and its memory.
#[derive(Default)]
struct Parts {
    /// The LP timer, as far as this core has got.
    ticks: f64,
    latched: u64,
    timer_raw: u32,
    /// Kept here, for esp-emu's own timer does not.
    timer_ena: u32,
    pmu_raw: u32,
    uart_raw: u32,
    i2c: I2c,
    /// The pads the last time, for their edges.
    pads: u32,
    /// Interrupts and alarm are to be looked at again.
    stale: bool,
    pending: u32,
    /// The timer's alarm, when it is set.
    alarm: Option<u64>,
    /// It asked to sleep.
    sleeps: bool,
    told: Vec<News>,
}

impl Default for Lp {
    fn default() -> Lp {
        Lp {
            ram: vec![],
            was: vec![],
            state: State::Asleep,
            cpu: Cpu::default(),
            rom: Rom::default(),
            parts: Parts::default(),
        }
    }
}

impl Lp {
    /// The main cores start it, or start it again: asleep until what they
    /// chose wakes it.
    pub fn start(&mut self, now: u64) {
        *self = Lp::default();
        (self.parts.ticks, self.parts.pads) = (now as f64, u32::MAX);
    }

    /// The main cores call it.
    pub fn called(&mut self) {
        self.parts.pmu_raw |= CALLED;
    }

    /// When its timer next has something for it, or None.
    pub fn alarm(&self) -> Option<u64> {
        self.parts.alarm
    }

    /// All that it does until the LP timer is at @now.
    pub fn run(&mut self, now: u64, clocks: Clocks, outside: &mut impl Outside) {
        let per_cycle = clocks.timer_hz / clocks.core_hz;
        let parts = &mut self.parts;
        parts.ticks = parts.ticks.max(now as f64 - CATCH_UP * clocks.timer_hz);
        if Parts::stopped(outside) {
            self.state = State::Asleep;
        }
        parts.look(outside);
        self.until(now, per_cycle, outside);
        if !self.ram.is_empty() {
            let was = std::mem::take(&mut self.was);
            for (i, (now, then)) in self.ram.chunks(PIECE).zip(was.chunks(PIECE)).enumerate() {
                if now != then {
                    outside.keep(RAM.start + (i * PIECE) as u32, now);
                }
            }
            self.ram.clear();
        }
    }

    fn until(&mut self, now: u64, per_cycle: f64, outside: &mut impl Outside) {
        while self.state != State::Dead {
            let parts = &mut self.parts;
            if parts.stale {
                parts.settle(outside);
            }
            if parts.alarm.is_some_and(|at| at as f64 <= parts.ticks) {
                parts.ring(outside);
                continue;
            }
            match self.state {
                State::Asleep if parts.wakes(outside) => {
                    self.wake(outside);
                    continue;
                }
                State::Waits if self.cpu.wakes(parts.pending) => {
                    self.state = State::Runs;
                    continue;
                }
                State::Asleep | State::Waits => {
                    // Nothing until the alarm, or until the next time.
                    let next = parts.alarm.map_or(now, |at| at.min(now)) as f64;
                    if next <= parts.ticks {
                        break;
                    }
                    self.cpu.cycles += ((next - parts.ticks) / per_cycle) as u64;
                    parts.ticks = next;
                    if next >= now as f64 && parts.alarm.is_none_or(|at| at > now) {
                        break;
                    }
                }
                State::Runs | State::Dead => {
                    if parts.ticks >= now as f64 {
                        break;
                    }
                    if self.ram.is_empty() {
                        self.ram = outside.memory();
                        self.was = self.ram.clone();
                    }
                    let before = self.cpu.cycles;
                    self.step(outside);
                    self.parts.ticks += self.cpu.cycles.wrapping_sub(before) as f64 * per_cycle;
                }
            }
        }
    }

    fn step(&mut self, outside: &mut impl Outside) {
        let pending = self.parts.pending;
        let mut whole = Whole { ram: &mut self.ram, parts: &mut self.parts, outside };
        if ROM.contains(&self.cpu.pc) {
            match self.rom.call(&mut self.cpu, &mut whole) {
                Called::Done => {}
                Called::Said(text) => outside.said(&text),
                Called::Unknown(at) => {
                    outside.news(News::NoSuchCall(at));
                    self.state = State::Dead;
                }
            }
            return;
        }
        let at = self.cpu.pc;
        if self.cpu.step(&mut whole, pending) == Next::Waits {
            self.state = State::Waits;
        }
        if self.cpu.mepc == at && self.cpu.mcause < 1 << 31 && self.cpu.pc == self.cpu.mtvec & !0xff {
            // One that breaks as it is told of the first would go on for ever.
            let news = News::Fault { cause: self.cpu.mcause, at, value: self.cpu.mtval };
            self.parts.tell(news, outside);
        }
        if std::mem::take(&mut self.parts.sleeps) {
            self.state = State::Asleep;
        }
    }

    fn wake(&mut self, outside: &mut impl Outside) {
        self.state = State::Runs;
        if outside.read(POWER_0).unwrap_or(0) & RESETS_ASLEEP != 0 || self.cpu.pc == 0 {
            // Its ROM only goes on to the program.
            let boot = outside.read(BOOT).unwrap_or(0);
            let boot = if ROM.contains(&boot) { outside.read(APP_BOOT).unwrap_or(0) } else { boot };
            (self.cpu, self.rom) = (Cpu::at(boot), Rom::default());
        }
    }
}

impl Parts {
    /// What the chip has changed since the last time.
    fn look(&mut self, outside: &mut impl Outside) {
        self.stale = true;
        // The chip's timer may have got to the alarm by itself.
        if outside.read(TIMER_RAW).unwrap_or(0) & ALARM != 0 {
            self.timer_raw |= ALARM;
            self.ticks = self.alarm.take().map_or(self.ticks, |at| self.ticks.max(at as f64));
        }
        let pads = self.levels(outside);
        let before = if self.pads == u32::MAX { pads } else { self.pads };
        self.edges(before, pads, outside);
    }

    /// Once each, until it is started again.
    fn tell(&mut self, news: News, outside: &mut impl Outside) {
        if !self.told.contains(&news) {
            self.told.push(news.clone());
            outside.news(news);
        }
    }

    /// The main cores asked it to sleep.
    fn stopped(outside: &mut impl Outside) -> bool {
        let is = outside.read(POWER_1).unwrap_or(0);
        is & SLEEP != 0 && outside.write(POWER_1, is & !SLEEP).is_some()
    }

    /// The pads as they are: what the LP core drives, and the others.
    fn levels(&self, outside: &mut impl Outside) -> u32 {
        let [pads, out, enable] = [PADS, OUT, ENABLE].map(|r| outside.read(r).unwrap_or(0));
        (pads & !enable | out & enable) & LP
    }

    /// What each pad was asked to look for, found or not.
    fn edges(&mut self, before: u32, now: u32, outside: &mut impl Outside) {
        self.pads = now;
        let was = outside.read(STATUS).unwrap_or(0);
        let mut status = was;
        for n in 0..16 {
            let (old, new) = (before >> n & 1, now >> n & 1);
            let is = match outside.read(PIN_0 + 4 * n).unwrap_or(0) >> 1 & 7 {
                1 => new > old,
                2 => new < old,
                3 => new != old,
                4 => new == 0,
                5 => new == 1,
                _ => false,
            };
            status |= (is as u32) << n;
        }
        if status != was {
            let _ = outside.write(STATUS, status);
        }
    }

    fn settle(&mut self, outside: &mut impl Outside) {
        self.stale = false;
        let mut read = |r| outside.read(r).unwrap_or(0);
        let when = |is: bool, bit: u32| if is { bit } else { 0 };
        self.pending = when(self.timer_raw & self.timer_ena != 0, BY_TIMER_INT)
            | when(self.pmu_raw & read(LP_ENA) != 0, BY_PMU_INT)
            | when(self.uart_raw & read(UART_ENA) != 0, BY_UART_INT)
            | when(self.i2c.raw & read(I2C + i2c::ENA) != 0, BY_I2C_INT)
            | when(read(STATUS) & LP != 0, BY_GPIO_INT);
        let high = read(TARGET_HIGH);
        self.alarm = (high & 1 << 31 != 0).then(|| (high as u64 & 0xffff) << 32 | read(TARGET_LOW) as u64);
    }

    /// The timer got to its alarm, which is set for one time alone.
    fn ring(&mut self, outside: &mut impl Outside) {
        let high = outside.read(TARGET_HIGH).unwrap_or(0);
        let _ = outside.write(TARGET_HIGH, high & 0xffff);
        self.timer_raw |= ALARM;
        self.stale = true;
    }

    /// Whether something that may wake it is there.
    fn wakes(&self, outside: &mut impl Outside) -> bool {
        let by = outside.read(WAKES).unwrap_or(0);
        let armed = |outside: &mut dyn FnMut(u32) -> u32| {
            (0..16).filter(|n| outside(PIN_0 + 4 * n) & 1 != 0).fold(0, |all, n| all | 1 << n)
        };
        by & BY_TIMER != 0 && self.timer_raw & ALARM != 0
            || by & BY_HP != 0 && self.pmu_raw & CALLED != 0
            || by & BY_PADS != 0 && {
                let mut read = |r| outside.read(r).unwrap_or(0);
                read(STATUS) & armed(&mut read) != 0
            }
    }

    /// A register that has something of its own; None for one of the chip's.
    fn read(&mut self, at: u32, outside: &mut impl Outside) -> Option<u32> {
        let mut other = |r| outside.read(r).unwrap_or(0);
        Some(match at {
            NOW_LOW => self.latched as u32,
            NOW_HIGH => (self.latched >> 32) as u32,
            TIMER_RAW => self.timer_raw,
            TIMER_ENA => self.timer_ena,
            TIMER_ST => self.timer_raw & self.timer_ena,
            LP_RAW => self.pmu_raw,
            LP_ST => self.pmu_raw & other(LP_ENA),
            IN => self.levels(outside),
            UART | UART_STATUS | UART_UPDATE => 0,
            UART_RAW => self.uart_raw,
            UART_ST => self.uart_raw & other(UART_ENA),
            TIMER_CLR | LP_CLR | UART_CLR | OUT_SET | OUT_CLEAR | ENABLE_SET | ENABLE_CLEAR | STATUS_SET
            | STATUS_CLEAR | CALLS | UPDATE => 0,
            _ if at & !0xfff == I2C => {
                let ena = other(I2C + i2c::ENA);
                return self.i2c.read(at - I2C, ena);
            }
            _ => return None,
        })
    }

    fn write(&mut self, at: u32, value: u32, outside: &mut impl Outside) -> Option<()> {
        self.stale = true;
        match at {
            UPDATE if value & 1 << 28 != 0 => self.latched = self.ticks as u64,
            TIMER_ENA => self.timer_ena = value,
            TIMER_CLR => {
                self.timer_raw &= !value;
                outside.write(at, value)?;
            }
            LP_CLR => self.pmu_raw &= !value,
            UART => {
                outside.said(&[value as u8]);
                self.uart_raw |= SENT;
            }
            UART_CLR => self.uart_raw &= !value,
            POWER_1 if value & SLEEP != 0 => self.sleeps = true,
            CALLS if value & TO_HP != 0 => outside.call(),
            STATUS_SET | STATUS_CLEAR => {
                let is = outside.read(STATUS).unwrap_or(0);
                outside.write(STATUS, if at == STATUS_SET { is | value } else { is & !value })?;
                // A level that is still there tells of itself again.
                self.edges(self.pads, self.pads, outside);
            }
            OUT | OUT_SET | OUT_CLEAR | ENABLE | ENABLE_SET | ENABLE_CLEAR => {
                if let Some((to, value)) = output(at, value, |r| outside.read(r).unwrap_or(0)) {
                    outside.write(to, value)?;
                    let now = self.levels(outside);
                    self.edges(self.pads, now, outside);
                }
            }
            _ if at & !0xfff == I2C => {
                let pad = |n: u32, outside: &mut dyn FnMut(u32) -> u32| (outside(SIGNAL_0 + 4 * n) >> 2 & 0x3f) as u8;
                let mut read = |r| outside.read(r).unwrap_or(0);
                let bus = (pad(0, &mut read), pad(1, &mut read));
                if !self.i2c.write(at - I2C, value, bus, outside) {
                    // The bits that start something go back by themselves.
                    outside.write(at, if at == I2C + 4 { value & !(1 << 5 | 1 << 10 | 1 << 11) } else { value })?;
                }
            }
            _ => {
                if let Some((_, what)) = MISSING.iter().find(|m| m.0 == at & !0xfff) {
                    self.tell(News::Missing(what), outside);
                }
                return outside.write(at, value);
            }
        }
        Some(())
    }
}

/// A write of @value to @at, one of the LP pads' outputs: which register it
/// leaves with what, for the ones that set or clear bits are not there to read.
pub fn output(at: u32, value: u32, mut read: impl FnMut(u32) -> u32) -> Option<(u32, u32)> {
    Some(match at {
        OUT | ENABLE => (at, value & LP),
        OUT_SET | ENABLE_SET => (at - 4, read(at - 4) | value & LP),
        OUT_CLEAR | ENABLE_CLEAR => (at - 8, read(at - 8) & !value),
        _ => return None,
    })
}

/// Its memory, its peripherals and the rest of the chip.
struct Whole<'a, O> {
    ram: &'a mut [u8],
    parts: &'a mut Parts,
    outside: &'a mut O,
}

impl<O: Outside> Bus for Whole<'_, O> {
    fn fetch(&mut self, at: u32) -> Option<u32> {
        if let Some(word) = self.ram.get(at.wrapping_sub(RAM.start) as usize..).and_then(|r| r.first_chunk()) {
            let word = u32::from_le_bytes(*word);
            return Some(if word & 3 == 3 { word } else { word & 0xffff });
        }
        let low = self.read(at, 2)?;
        Some(if low & 3 == 3 { self.read(at.wrapping_add(2), 2)? << 16 | low } else { low })
    }

    fn read(&mut self, at: u32, bytes: u32) -> Option<u32> {
        if RAM.contains(&at) {
            let from = &self.ram[(at - RAM.start) as usize..];
            return match bytes {
                1 => Some(from[0] as u32),
                2 => from.first_chunk().map(|b| u16::from_le_bytes(*b) as u32),
                _ => from.first_chunk().map(|b| u32::from_le_bytes(*b)),
            };
        }
        let (whole, shift) = (at & !3, 8 * (at & 3));
        let word = match self.parts.read(whole, self.outside) {
            Some(word) => word,
            None => self.outside.read(whole)?,
        };
        let mut value = word >> shift;
        if shift + 8 * bytes > 32 {
            value |= self.outside.read(whole + 4)? << (32 - shift);
        }
        Some(if bytes == 4 { value } else { value & ((1 << (8 * bytes)) - 1) })
    }

    fn write(&mut self, at: u32, bytes: u32, value: u32) -> Option<()> {
        if RAM.contains(&at) {
            let from = (at - RAM.start) as usize;
            let all = self.ram.get_mut(from..from + bytes as usize)?;
            all.copy_from_slice(&value.to_le_bytes()[..bytes as usize]);
            return Some(());
        }
        if bytes == 4 && at & 3 == 0 {
            return self.parts.write(at, value, self.outside);
        }
        for i in 0..bytes {
            let (whole, shift) = ((at + i) & !3, 8 * ((at + i) & 3));
            let old = self.outside.read(whole)?;
            let byte = value >> (8 * i) & 0xff;
            self.parts.write(whole, old & !(0xff << shift) | byte << shift, self.outside)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Chip {
        ram: Vec<u8>,
        registers: HashMap<u32, u32>,
        said: Vec<u8>,
        calls: u32,
        news: Vec<News>,
        transfers: Vec<(u8, Vec<u8>, usize)>,
    }

    impl Outside for Chip {
        fn read(&mut self, at: u32) -> Option<u32> {
            Some(self.registers.get(&at).copied().unwrap_or(0))
        }

        fn write(&mut self, at: u32, value: u32) -> Option<()> {
            self.registers.insert(at, value);
            Some(())
        }

        fn memory(&mut self) -> Vec<u8> {
            self.ram.clone()
        }

        fn keep(&mut self, at: u32, bytes: &[u8]) {
            let from = (at - RAM.start) as usize;
            self.ram[from..from + bytes.len()].copy_from_slice(bytes);
        }

        fn i2c(&mut self, bus: (u8, u8), addr: u8, write: &[u8], read: usize, _: bool) -> Option<Vec<u8>> {
            assert_eq!(bus, (5, 4));
            self.transfers.push((addr, write.into(), read));
            (addr == 0x6b).then(|| vec![0x70; read])
        }

        fn said(&mut self, bytes: &[u8]) {
            self.said.extend(bytes);
        }

        fn call(&mut self) {
            self.calls += 1;
        }

        fn news(&mut self, news: News) {
            self.news.push(news);
        }
    }

    const CLOCKS: Clocks = Clocks { core_hz: 16e6, timer_hz: 32768.0 };
    const CODE: u32 = 0x5010_8080;

    /// Started with @code, to be woken by @wakes.
    fn started(code: &[u32], wakes: u32) -> (Lp, Chip) {
        let mut lp = Lp::default();
        let mut chip = Chip { ram: vec![0; RAM.len()], ..Chip::default() };
        for (i, w) in code.iter().enumerate() {
            chip.ram[0x80 + 4 * i..0x84 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        chip.registers.extend([(BOOT, ROM.start), (APP_BOOT, CODE), (WAKES, wakes), (POWER_0, RESETS_ASLEEP)]);
        lp.start(1000);
        (lp, chip)
    }

    /// Adds 1 to the word at 0x50108000, and sleeps.
    const COUNT: [u32; 8] = [
        0x5010_8537, // lui a0,0x50108
        0x0005_2583, // lw a1,0(a0)
        0x0015_8593, // addi a1,a1,1
        0x00b5_2023, // sw a1,0(a0)
        0x5011_5537, // lui a0,0x50115
        0x8000_05b7, // lui a1,0x80000
        0x18b5_2423, // sw a1,0x188(a0)
        0x0000_006f, // j .
    ];

    #[test]
    fn each_call_runs_it_once_from_its_start() {
        let (mut lp, mut chip) = started(&COUNT, BY_HP);
        lp.run(2000, CLOCKS, &mut chip);
        assert_eq!((lp.state, chip.ram[0]), (State::Asleep, 0));
        lp.called();
        // The program clears it as it starts, and this one does not.
        lp.run(3000, CLOCKS, &mut chip);
        assert_eq!(lp.state, State::Runs, "still called, so it starts again and again");
        assert!(chip.ram[0] > 1);
        assert_eq!(chip.news, []);
    }

    /// How long a tenth of a second of the core takes, for whoever makes it faster.
    #[test]
    #[ignore = "a measure"]
    fn how_fast() {
        let (mut lp, mut chip) = started(&[0xb000_25f3, 0x40a5_8633, 0xfe061ce3], BY_HP); // csrr, sub, bnez
        lp.called();
        lp.start(0);
        lp.called();
        let start = std::time::Instant::now();
        for t in (0..3277).step_by(320) {
            lp.run(t, CLOCKS, &mut chip);
        }
        eprintln!("{:?}, {} cycles", start.elapsed(), lp.cpu.cycles);
    }

    #[test]
    fn its_timer_wakes_it_once_for_each_alarm() {
        let (mut lp, mut chip) = started(&COUNT, BY_TIMER);
        chip.registers.extend([(TARGET_LOW, 1500), (TARGET_HIGH, 1 << 31)]);
        lp.run(1400, CLOCKS, &mut chip);
        assert_eq!((chip.ram[0], lp.alarm()), (0, Some(1500)));
        lp.run(1501, CLOCKS, &mut chip);
        assert!(chip.ram[0] >= 1);
        assert_eq!((lp.alarm(), chip.registers[&TARGET_HIGH]), (None, 0));
    }

    #[test]
    fn what_it_prints_and_where_it_breaks_are_told() {
        // lui a0,0x50108 ; addi a0,a0,0x40 ; li a1,-5 ; li a2,0xef ; lui t0,0x50100 ; jalr 0xa4(t0) ; unimp
        let code = [0x5010_8537, 0x0405_0513, 0xffb0_0593, 0x0ef0_0613, 0x5010_02b7, 0x0a42_80e7, 0];
        let (mut lp, mut chip) = started(&code, BY_HP);
        chip.ram[0x40..0x4f].copy_from_slice(b"%d and 0x%04x\n\0");
        lp.called();
        lp.run(1001, CLOCKS, &mut chip);
        assert_eq!(String::from_utf8_lossy(&chip.said), "-5 and 0x00ef\n");
        assert_eq!(chip.news[0], News::Fault { cause: 2, at: CODE + 24, value: 0 });
    }

    #[test]
    fn a_register_of_a_chip_is_read_by_the_lp_i2c() {
        let (mut lp, mut chip) = started(&[], 0);
        chip.registers.extend([(SIGNAL_0, 5 << 2), (SIGNAL_0 + 4, 4 << 2)]);
        let mut to = |at, value| lp.parts.write(I2C + at, value, &mut chip).unwrap();
        // START, address, register, END; START, address, one byte, STOP.
        [6 << 11, 1 << 11 | 1 << 8 | 1, 1 << 11 | 1 << 8 | 1, 4 << 11]
            .into_iter()
            .enumerate()
            .for_each(|(i, c)| to(0x58 + 4 * i as u32, c));
        to(0x1c, 0x6b << 1);
        to(0x1c, 0x0f);
        to(4, 1 << 5);
        assert_eq!(lp.parts.i2c.raw & 0x488, 1 << 3);
        let mut to = |at, value| lp.parts.write(I2C + at, value, &mut chip).unwrap();
        [6 << 11, 1 << 11 | 1 << 8 | 1, 3 << 11 | 1 << 10 | 1, 2 << 11]
            .into_iter()
            .enumerate()
            .for_each(|(i, c)| to(0x58 + 4 * i as u32, c));
        to(0x1c, 0x6b << 1 | 1);
        to(4, 1 << 5);
        assert_eq!(lp.parts.i2c.raw & 0x480, 1 << 7);
        assert_eq!(lp.parts.read(I2C + 0x1c, &mut chip), Some(0x70));
        assert!(chip.transfers.contains(&(0x6b, vec![0x0f], 1)), "{:?}", chip.transfers);
    }

    #[test]
    fn pads_tell_of_their_edges_and_levels() {
        let (mut lp, mut chip) = started(&COUNT, BY_PADS);
        // Pad 6 wakes it when it falls.
        chip.registers.extend([(PADS, 1 << 6), (PIN_0 + 24, 2 << 1 | 1)]);
        lp.run(1100, CLOCKS, &mut chip);
        assert_eq!(chip.ram[0], 0);
        chip.registers.insert(PADS, 0);
        lp.run(1101, CLOCKS, &mut chip);
        assert!(chip.ram[0] > 0);
        assert_eq!(chip.registers[&STATUS], 1 << 6);
        let mut whole = |at, value| lp.parts.write(at, value, &mut chip).unwrap();
        whole(STATUS_CLEAR, 1 << 6);
        whole(ENABLE_SET, 1 << 3);
        whole(OUT_SET, 1 << 3);
        assert_eq!((chip.registers[&STATUS], chip.registers[&OUT]), (0, 1 << 3));
        assert_eq!(lp.parts.read(IN, &mut chip), Some(1 << 3));
    }
}
