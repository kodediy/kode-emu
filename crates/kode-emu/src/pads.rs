//! What the ESP32-P4 does between its peripherals and its pads, and esp-emu
//! 1.7.0 takes and does nothing with:
//!
//! - **a signal turned over** in the GPIO matrix (LEDC's `output_invert`,
//!   MCPWM's `invert_pwm`);
//! - **a pad on hold** (`gpio_hold_en`), which stays as it was whatever the
//!   firmware does, a deep sleep or a restart included;
//! - **sigma-delta**, whose pulses are told as a PWM of the same average;
//! - **the dedicated GPIO**: the core's own instructions for the pads.
//!
//! The first three are of what is outside the chip: a servo sees the pad as it
//! would be, and the firmware that reads its own pad back sees it as esp-emu
//! has it. The last one is on the pads themselves, each instruction at its time.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cosim::Payload;

use crate::chips::Handle;
use crate::loads::{Address, Image, Special, Store};
use crate::registers::{AtBreak, Chip, Stopped, PC};

// ESP32-P4 technical reference manual, revision 3.
const GPIO: u32 = 0x500E_0000;
const OUT: [(u32, u32); 2] = [(GPIO + 0x08, GPIO + 0x0C), (GPIO + 0x14, GPIO + 0x18)];
const IN: [u32; 2] = [GPIO + 0x3C, GPIO + 0x40];
const SIGNAL_0_FROM: u32 = GPIO + 0x158;
const PAD_0_FROM: u32 = GPIO + 0x558;
const PADS: usize = 55;
const SIGNAL: u32 = 0x1FF;
const TURNED: u32 = 1 << 9;
const FROM_OUT: u32 = 256;
/// The sigma-delta's eight channels, which esp-emu does not keep. What a
/// firmware writes goes to where there is nothing in the chip and esp-emu keeps
/// it, after the LP system's registers.
const SIGMA_DELTA: u32 = GPIO + 0xF00;
const KEPT: u32 = 0x5011_0F00;
const SIGMA_DELTA_0: u32 = 72;
const HOLD: [u32; 2] = [0x5011_01C4, 0x5011_01C8];
/// Its dedicated GPIO: each core has eight in and eight out.
const CORE_0: u32 = 214;
const CORE_OUT_ENABLE: u32 = 0x803;
const CORE_IN: u32 = 0x804;
const CORE_OUT: u32 = 0x805;
const HART: u32 = 0xF14;
/// An input that is no pad: always high, always low.
const HIGH: u32 = 0x3F;
/// The ROM's `esp_rom_gpio_connect_out_signal(pad, signal, turned, ..)`: a jump
/// to it.
const CONNECT_OUT: u32 = 0x4FC0_0564;
/// As a debugger numbers the registers.
const A0: u32 = 10;
const CSRS: u32 = 65;

/// How often what may change unseen is read, while there is any.
const EVERY: Duration = Duration::from_millis(10);
/// A tick of the sigma-delta's clock, 80 MHz, over its divider: in 256 of them
/// it is high for its density.
const TICKS_NS: (u64, u64) = (25, 2);

/// A pad as something outside the chip has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    level: bool,
    /// Its PWM's period and how much of it is high, in ns.
    pwm: Option<(u64, u64)>,
}

impl Seen {
    fn turned(self, over: bool) -> Seen {
        if !over {
            return self;
        }
        Seen { level: !self.level, pwm: self.pwm.map(|(period, high)| (period, period.saturating_sub(high))) }
    }

    fn told(self, pin: u8) -> Vec<Payload> {
        let (period_ns, high_ns) = self.pwm.unwrap_or_default();
        let pwm = Payload::PwmState { pin, period_ns, high_ns };
        if self.pwm.is_some() {
            vec![pwm]
        } else {
            vec![pwm, Payload::Level { pin, level: self.level }]
        }
    }
}

/// What is between the pads as esp-emu has them and the board around them.
#[derive(Default)]
pub struct Between {
    /// As esp-emu says each is.
    is: HashMap<u8, Seen>,
    turned: u64,
    /// Those on hold, and as they were.
    held: HashMap<u8, Seen>,
    /// The sigma-delta's of a pad that has one.
    pulses: HashMap<u8, (u64, u64)>,
}

impl Between {
    fn seen(&self, pin: u8) -> Seen {
        let mut seen = self.is.get(&pin).copied().unwrap_or_default();
        seen.pwm = self.pulses.get(&pin).copied().or(seen.pwm);
        seen.turned(self.turned >> pin & 1 != 0)
    }

    /// What esp-emu says, as it is for the board.
    pub fn passes(&mut self, p: Payload) -> Vec<Payload> {
        let pin = match p {
            Payload::Level { pin, level } => {
                *self.is.entry(pin).or_default() = Seen { level, pwm: None };
                pin
            }
            Payload::PwmState { pin, period_ns, high_ns } => {
                self.is.entry(pin).or_default().pwm = (period_ns > 0).then_some((period_ns, high_ns));
                pin
            }
            Payload::GpioEdges { pin, first_level, ref widths_ns } => {
                self.is.entry(pin).or_default().level = first_level ^ (widths_ns.len() % 2 != 0);
                pin
            }
            Payload::ChipReset { .. } => {
                self.is.clear();
                self.pulses.clear();
                self.turned = 0;
                // Those on hold are as they were: whoever is told of a reset
                // takes the pads for let go.
                return std::iter::once(p).chain(self.held.iter().flat_map(|(pin, s)| s.told(*pin))).collect();
            }
            p => return vec![p],
        };
        if self.held.contains_key(&pin) || self.pulses.contains_key(&pin) {
            return vec![];
        }
        if pin >= 64 || self.turned >> pin & 1 == 0 {
            return vec![p];
        }
        vec![match p {
            Payload::Level { level, .. } => Payload::Level { pin, level: !level },
            Payload::GpioEdges { first_level, widths_ns, .. } => {
                Payload::GpioEdges { pin, first_level: !first_level, widths_ns }
            }
            Payload::PwmState { period_ns, high_ns, .. } => {
                Payload::PwmState { pin, period_ns, high_ns: period_ns.saturating_sub(high_ns) }
            }
            p => p,
        }]
    }

    /// The pad's signal is turned over or not, and is this sigma-delta or none.
    fn set(&mut self, pin: u8, turned: bool, pulses: Option<(u64, u64)>) -> Vec<Payload> {
        let before = self.seen(pin);
        self.turned = self.turned & !(1 << pin) | u64::from(turned) << pin;
        match pulses {
            Some(p) => drop(self.pulses.insert(pin, p)),
            None => drop(self.pulses.remove(&pin)),
        }
        let now = self.seen(pin);
        if now == before || self.held.contains_key(&pin) {
            vec![]
        } else {
            now.told(pin)
        }
    }

    /// The chip starts anew, as from its EN: no pad is on hold.
    pub fn powered(&mut self) -> Vec<Payload> {
        self.held.clear();
        vec![]
    }

    fn on_hold(&self) -> u64 {
        self.held.keys().fold(0, |all, pin| all | 1 << pin)
    }

    /// The pads on hold are now @held.
    fn hold(&mut self, held: u64) -> Vec<Payload> {
        let mut told = vec![];
        for pin in 0..PADS as u8 {
            let (was, is) = (self.held.contains_key(&pin), held >> pin & 1 != 0);
            if is && !was {
                let seen = self.seen(pin);
                // Pulses stop where they are: which half is not known.
                self.held.insert(pin, Seen { pwm: None, ..seen });
                told.extend(seen.pwm.map(|_| Seen { pwm: None, ..seen }.told(pin)).unwrap_or_default());
            } else if was && !is {
                let before = self.held.remove(&pin);
                let now = self.seen(pin);
                told.extend(before.filter(|b| *b != now).map(|_| now.told(pin)).unwrap_or_default());
            }
        }
        told
    }
}

/// The matrix and the cores' own GPIO, as the firmware has set them.
#[derive(Default)]
struct Set {
    /// The pads with a signal.
    from: HashSet<u8>,
    /// The pads of each core's dedicated outputs, by their signal.
    dedicated: HashMap<u8, u32>,
    /// Each core's registers for them: enable and output.
    cores: [[u32; 2]; 2],
}

/// Those of a chip, for the breakpoints that tell of them.
#[derive(Clone)]
pub struct Pads {
    board: Handle,
    set: Arc<Mutex<Set>>,
    looks: Sender<()>,
}

impl Pads {
    pub fn new(chip: Chip, board: Handle) -> io::Result<Pads> {
        let (looks, asked) = mpsc::channel();
        let me = Pads { board, set: Arc::default(), looks };
        // Held weakly: with nobody to break for, it is over.
        let (board, set) = (me.board.clone(), Arc::downgrade(&me.set));
        std::thread::Builder::new().name("pads".into()).spawn(move || {
            let mut waits = None;
            loop {
                match waits
                    .map_or_else(|| asked.recv().map_err(|_| RecvTimeoutError::Disconnected), |t| asked.recv_timeout(t))
                {
                    Err(RecvTimeoutError::Disconnected) => return,
                    Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                }
                let Some(set) = set.upgrade() else { return };
                let board = board.clone();
                // While the chip crashes it cannot be reached: it comes back.
                let more = chip.at_once(move |s| look(s, &board, &lock(&set))).unwrap_or(true);
                waits = more.then_some(EVERY);
            }
        })?;
        Ok(me)
    }

    /// Where @image may set them.
    pub fn stores(image: &Image) -> Vec<Store> {
        let all = [PAD_0_FROM, HOLD[0], HOLD[1]].into_iter().chain((0..8).map(|n| SIGMA_DELTA + 4 * n));
        all.flat_map(|r| image.stores(r)).collect()
    }

    /// Where @image takes the address of the sigma-delta.
    pub fn addresses(image: &Image) -> Vec<Address> {
        image.addresses(SIGMA_DELTA)
    }

    /// What is done at one of those.
    pub fn address(address: Address, s: &mut Stopped) -> io::Result<()> {
        address.is(s, KEPT)
    }

    /// Where @image uses the dedicated GPIO.
    pub fn specials(image: &Image) -> Vec<Special> {
        image.specials(&[CORE_OUT_ENABLE, CORE_IN, CORE_OUT])
    }

    /// The chip starts: its pads on hold are still so, and nothing else is.
    pub fn starts(&self, s: &mut Stopped) -> io::Result<()> {
        *lock(&self.set) = Set::default();
        let mut held = 0;
        self.board.between(|b| {
            held = b.on_hold();
            vec![]
        });
        s.write(&[(HOLD[0], held as u32), (HOLD[1], (held >> 32) as u32)])
    }

    /// Breaks where the ROM's own function sets them.
    pub fn watch(&self, chip: &Chip) -> io::Result<()> {
        let jump = chip.read([CONNECT_OUT])?[0];
        let Some(to) = jumps(CONNECT_OUT, jump) else { return Ok(()) };
        let me = self.clone();
        chip.break_at(
            to,
            Box::new(move |s| {
                let (pad, signal) = (s.register(A0)?, s.register(A0 + 1)?);
                let turned = s.register(A0 + 2)? & 0xFF != 0;
                me.connect(s, pad, signal, turned, true)
            }),
        )
    }

    /// A pad puts out @signal from now on. The core stands at the start of the
    /// ROM's function with @by_rom.
    fn connect(&self, s: &mut Stopped, pad: u32, signal: u32, turned: bool, by_rom: bool) -> io::Result<()> {
        let Some(pin) = u8::try_from(pad).ok().filter(|p| usize::from(*p) < PADS) else { return Ok(()) };
        let mut set = lock(&self.set);
        set.from.insert(pin);
        set.dedicated.remove(&pin);
        if by_rom && (CORE_0..CORE_0 + 16).contains(&signal) {
            // The pad is on, from GPIO_OUT, which is ours to move.
            set.dedicated.insert(pin, signal - CORE_0);
            put(s, &set)?;
            s.set_registers(&[(A0 + 1, FROM_OUT)])?;
        }
        // A peripheral's, esp-emu turns over itself.
        let turned = turned && [signal, s.register(A0 + 1)?][usize::from(by_rom)] == FROM_OUT;
        let pulses = pulses(s, signal)?;
        if turned || pulses.is_some() {
            let _ = self.looks.send(());
        }
        self.board.between(|b| b.set(pin, turned, pulses));
        Ok(())
    }

    /// The pads on hold are those of the registers, but for @now: a register
    /// that is about to have that.
    fn hold(&self, s: &mut Stopped, now: Option<(u32, u32)>) -> io::Result<()> {
        let mut is = s.words(&HOLD)?;
        for (n, at) in HOLD.iter().enumerate() {
            is[n] = now.filter(|n| n.0 == *at).map_or(is[n], |n| n.1);
        }
        self.board.between(|b| b.hold(u64::from(is[1]) << 32 | u64::from(is[0])));
        Ok(())
    }

    /// What is done at @store.
    pub fn at(&self, store: Store, s: &mut Stopped) -> io::Result<()> {
        let Some((at, value)) = store.writes(s)? else { return Ok(()) };
        if HOLD.contains(&at) {
            return self.hold(s, Some((at, value)));
        }
        if let Some(n) = at.checked_sub(SIGMA_DELTA).filter(|n| *n < 32) {
            return s.write(&[(KEPT + n, value)]);
        }
        match at.checked_sub(PAD_0_FROM).map(|n| n / 4) {
            Some(pad) if (pad as usize) < PADS => self.connect(s, pad, value & SIGNAL, value & TURNED != 0, false),
            _ => Ok(()),
        }
    }

    /// What is done at @special: it, whole.
    pub fn at_special(&self, special: Special) -> AtBreak {
        let me = self.clone();
        Box::new(move |s| {
            if !special.is_there(s)? {
                return Ok(());
            }
            let core = (s.register(CSRS + HART)? & 1) as usize;
            let mut set = lock(&me.set);
            let old = match special.of() {
                CORE_IN => inputs(s, core)?,
                CORE_OUT => set.cores[core][1],
                _ => set.cores[core][0],
            };
            let given = special.gives(s)?;
            if let Some(new) = given.map(|by| special.makes(old, by)).filter(|_| special.of() != CORE_IN) {
                set.cores[core][usize::from(special.of() == CORE_OUT)] = new & 0xFF;
                put(s, &set)?;
            }
            if special.to() != 0 {
                s.set_registers(&[(special.to(), old)])?;
            }
            s.set_registers(&[(PC, special.at + 4)])
        })
    }
}

fn lock(set: &Mutex<Set>) -> MutexGuard<'_, Set> {
    set.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the `j` that is @word, at @at, goes.
fn jumps(at: u32, word: u32) -> Option<u32> {
    let to = ((word >> 31) * 0xFFF0_0000) | word & 0xF_F000 | (word >> 20 & 1) << 11 | (word >> 21 & 0x3FF) << 1;
    (word & 0x7F == 0x6F).then(|| at.wrapping_add(to))
}

/// A sigma-delta @signal's period and its time high, if it is one.
fn pulses(s: &mut Stopped, signal: u32) -> io::Result<Option<(u64, u64)>> {
    let Some(n) = signal.checked_sub(SIGMA_DELTA_0).filter(|n| *n < 8) else { return Ok(None) };
    Ok(Some(density(s.words(&[KEPT + 4 * n])?[0])))
}

fn density(is: u32) -> (u64, u64) {
    let tick = |n: u64| n * (u64::from(is >> 8 & 0xFF) + 1) * TICKS_NS.0 / TICKS_NS.1;
    (tick(256), tick(u64::from((is as u8 as i8 as i32 + 128) as u32)))
}

/// The dedicated outputs on their pads.
fn put(s: &mut Stopped, set: &Set) -> io::Result<()> {
    let mut to = [[0u32; 2]; 2];
    for (pin, n) in &set.dedicated {
        let high = set.cores[(n / 8) as usize][1] >> (n % 8) & 1;
        to[usize::from(pin / 32)][high as usize] |= 1 << (pin % 32);
    }
    let all: Vec<(u32, u32)> =
        (0..2).flat_map(|b| [(OUT[b].0, to[b][1]), (OUT[b].1, to[b][0])]).filter(|w| w.1 != 0).collect();
    s.write(&all)
}

/// What the core's eight dedicated inputs have.
fn inputs(s: &mut Stopped, core: usize) -> io::Result<u32> {
    let first = SIGNAL_0_FROM + 4 * (CORE_0 + 8 * core as u32);
    let is = s.words(&[
        IN[0],
        IN[1],
        first,
        first + 4,
        first + 8,
        first + 12,
        first + 16,
        first + 20,
        first + 24,
        first + 28,
    ])?;
    let pads = u64::from(is[1]) << 32 | u64::from(is[0]);
    Ok(is[2..].iter().enumerate().fold(0, |all, (n, from)| {
        let level = match from & 0x3F {
            HIGH => 1,
            pad if (pad as usize) < PADS => (pads >> pad) as u32 & 1,
            _ => 0,
        };
        all | (level ^ from >> 6 & 1) << n
    }))
}

/// Reads what the firmware may have changed in a way that is not broken at.
/// False when there is nothing to look at any more.
fn look(s: &mut Stopped, board: &Handle, set: &Set) -> io::Result<bool> {
    let block = s.blocks(&[(PAD_0_FROM, 4 * PADS), (KEPT, 32)])?;
    let word = |b: usize, n: usize| u32::from_le_bytes(block[b][4 * n..4 * n + 4].try_into().unwrap_or_default());
    let mut more = false;
    for &pin in &set.from {
        let is = word(0, usize::from(pin));
        let signal = is & SIGNAL;
        let turned = is & TURNED != 0 && signal == FROM_OUT;
        let pulses = signal.checked_sub(SIGMA_DELTA_0).filter(|n| *n < 8).map(|n| density(word(1, n as usize)));
        more |= turned || pulses.is_some();
        board.between(|b| b.set(pin, turned, pulses));
    }
    Ok(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(pin: u8, level: bool) -> Payload {
        Payload::Level { pin, level }
    }

    fn pwm(pin: u8, period_ns: u64, high_ns: u64) -> Payload {
        Payload::PwmState { pin, period_ns, high_ns }
    }

    #[test]
    fn a_pad_turned_over_is_so_for_what_is_outside() {
        let mut b = Between::default();
        assert_eq!(b.passes(pwm(8, 20_000, 5_000)), [pwm(8, 20_000, 5_000)]);
        assert_eq!(b.set(8, true, None), [pwm(8, 20_000, 15_000)]);
        assert_eq!(b.set(8, true, None), []);
        assert_eq!(b.passes(pwm(8, 20_000, 1_000)), [pwm(8, 20_000, 19_000)]);
        assert_eq!(b.passes(level(8, false)), [level(8, true)]);
        assert_eq!(b.passes(level(9, false)), [level(9, false)]);
        assert_eq!(b.set(8, false, None), [pwm(8, 0, 0), level(8, false)]);
    }

    #[test]
    fn a_pad_on_hold_stays_through_a_restart() {
        let mut b = Between::default();
        b.passes(level(8, true));
        assert_eq!(b.hold(1 << 8), []);
        assert_eq!(b.passes(level(8, false)), []);
        let reset = Payload::ChipReset { pin_levels: 0 };
        assert_eq!(b.passes(reset.clone()), [reset, pwm(8, 0, 0), level(8, true)]);
        assert_eq!(b.hold(0), [pwm(8, 0, 0), level(8, false)]);
    }

    #[test]
    fn sigma_delta_is_a_pwm_of_its_density() {
        // Divided by 80, 1 MHz: 0 is half, and -128 none.
        assert_eq!(density(79 << 8), (256_000, 128_000));
        assert_eq!(density(79 << 8 | 0x80), (256_000, 0));
        assert_eq!(density(0x7F), (3_200, 3_187));
        let mut b = Between::default();
        assert_eq!(b.set(20, false, Some((256_000, 128_000))), [pwm(20, 256_000, 128_000)]);
        assert_eq!(b.passes(level(20, true)), []);
    }

    #[test]
    fn a_jump_goes_where_it_says() {
        assert_eq!(jumps(0x4FC0_0564, 0x0080_006F), Some(0x4FC0_056C));
        assert_eq!(jumps(0x4FC0_0564, 0xFFDF_F06F), Some(0x4FC0_0560));
        assert_eq!(jumps(0x4FC0_0564, 0x0000_0013), None);
    }
}
