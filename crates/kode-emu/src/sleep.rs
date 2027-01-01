//! The P4 asleep, for the ways to wake that esp-emu 1.7.0 lacks: it wakes a
//! sleep with the timer, and a light one with a GPIO. Here are the others the
//! board has: the pads of the EXT1 (kodeOS goes off with the buttons' alone),
//! the LP pads that wake one by one, and the serial ports.
//!
//! While the chip sleeps its pads are looked at every few milliseconds, over
//! its debugger. When one of them has to wake it, the timer is what does: it
//! is set for that moment, and the firmware is told the true cause as it reads
//! it ([`crate::loads`]), for the register that has it takes nobody's writes.
//!
//! And the cable: esp-emu's USB-Serial/JTAG always has a computer on it, and
//! kodeOS sleeps light only with none. With the cable out, the reads that ask
//! for the computer's frames get none.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::loads::{images, Address, Load, Special, Store};
use crate::lp_core::LpCore;
use crate::memory::{give_back, Mapped};
use crate::missing::{reaches, Missing, Reach};
use crate::pads::Pads;
use crate::registers::{AtBreak, Chip, Stopped};
use crate::spots::Spots;

/// How often the pads of a chip asleep are looked at.
const LOOK: Duration = Duration::from_millis(5);

// ESP32-P4 technical reference manual, revision 3: PMU, LP timer, GPIO, LP
// GPIO, UART and USB-Serial/JTAG.
const WAKEUP_ENABLE: u32 = 0x5011_5128;
const WAKEUP_CAUSE: u32 = 0x5011_5144;
const EXT1_LEVELS: u32 = 0x5011_51e8;
const EXT1_PADS: u32 = 0x5011_51ec;
const EXT1_STATUS: u32 = 0x5011_51f0;
const TIMER_TARGET_LOW: u32 = 0x5011_2000;
const TIMER_TARGET_HIGH: u32 = 0x5011_2004;
const TIMER_UPDATE: u32 = 0x5011_2010;
const TIMER_NOW_LOW: u32 = 0x5011_2014;
const TIMER_NOW_HIGH: u32 = 0x5011_2018;
const PADS: u32 = 0x500e_003c;
const LP_PADS: u32 = 0x5012_a030;
const LP_PADS_STATUS: u32 = 0x5012_a020;
const LP_PAD_0: u32 = 0x5012_a034;
const UART_0_STATUS: u32 = 0x500c_a01c;
const UART_SIZE: u32 = 0x1000;
const USB_RAW: u32 = 0x500d_2008;
/// Where the ROM starts, after a deep sleep too.
const ROM: u32 = 0x4fc0_0000;

// What may wake it, in WAKEUP_ENABLE and WAKEUP_CAUSE.
const BY_UART_0: u32 = 8;
const BY_LP_CORE: u32 = 1 << 1;
const BY_LP_PADS: u32 = 1 << 9;
const BY_EXT1: u32 = 1 << 12;
const BY_TIMER: u32 = 1 << 13;
/// The UART n's bit is the 8 - n.
const UARTS: std::ops::Range<u32> = 0..5;
const BY_UARTS: u32 = 0x1f0;
/// The ones that this wakes it by.
const OURS: u32 = BY_LP_CORE | BY_LP_PADS | BY_EXT1 | BY_UARTS;

/// The first 16 pads are the LP ones.
const LP: u32 = 0xffff;
/// USB_RAW with no computer: the frames' bit out.
const NO_FRAMES: u32 = 0x8;

/// What the sleep hears of.
enum News {
    Asleep {
        deep: bool,
        by: u32,
    },
    Awake,
    /// The chip starts again, with the flash as it now is.
    Restarted,
    Cable(bool),
    /// The LP core calls the main ones.
    Called,
    /// Its esp-emu has gone.
    Gone,
}

/// The P4's sleep, for whoever has news for it.
#[derive(Clone)]
pub struct Sleep(Sender<News>);

impl Sleep {
    /// Before the chip there is: what is said to it waits for [`Sleep::watch`].
    pub fn new() -> (Sleep, Waiting) {
        let (tx, rx) = mpsc::channel();
        (Sleep(tx), Waiting(rx))
    }

    /// A line of esp-emu's: how the chip sleeps and wakes is told there.
    /// False for one that nobody should read: it is not true any more, or
    /// there is one each time that a firmware with nothing to do sleeps light.
    pub fn heard(&self, line: &str) -> bool {
        if let Some(by) = after(line, "nothing modelled ends this sleep (wakeup_ena=0x") {
            return by & OURS == 0;
        }
        let (news, told) = if let Some(by) = after(line, "pmu: HP deep sleep (wakeup_ena=0x") {
            (News::Asleep { deep: true, by }, true)
        } else if let Some(by) = after(line, "pmu: HP light sleep (wakeup_ena=0x") {
            (News::Asleep { deep: false, by }, false)
        } else if line.contains("pmu: HP wake, cause") {
            (News::Awake, false)
        } else if line.contains("CPU reset at ROM entry") {
            (News::Restarted, true)
        } else {
            return true;
        };
        let _ = self.0.send(news);
        told
    }

    /// Its esp-emu has gone. The LP core that is watched over holds one of these,
    /// so the news would never end by themselves.
    pub fn gone(&self) {
        let _ = self.0.send(News::Gone);
    }

    /// The LP core calls the main ones.
    pub fn called(&self) {
        let _ = self.0.send(News::Called);
    }

    /// The cable to a computer goes in or out.
    pub fn cable(&self, there: bool) {
        let _ = self.0.send(News::Cable(there));
    }
}

/// The hexadecimal number after @what in @line.
fn after(line: &str, what: &str) -> Option<u32> {
    let digits = line.split_once(what)?.1;
    let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
    u32::from_str_radix(&digits[..end], 16).ok()
}

/// What was said to a [`Sleep`] that nobody watches yet.
pub struct Waiting(Receiver<News>);

/// The flash as it now is, that many bytes of it.
pub type ReadFlash = Box<dyn Fn(usize) -> io::Result<Mapped> + Send>;

impl Waiting {
    /// Watch over @chip's sleep, from before its firmware in @flash starts,
    /// until its esp-emu goes.
    pub fn watch(
        self,
        chip: Chip,
        flash: &Path,
        read_flash: ReadFlash,
        around: (LpCore, Pads, Missing),
    ) -> io::Result<()> {
        let (lp, pads, missing) = around;
        let mut watch = Watch {
            chip,
            lp,
            pads,
            missing,
            news: self.0,
            read_flash,
            size: 0,
            loads: Loads::default(),
            spots: Spots::default(),
            woke: Arc::default(),
            cable: Arc::new(AtomicBool::new(true)),
        };
        // A deep sleep ends in a start, and esp-emu's forgets which pads they were.
        let woke = watch.woke.clone();
        let (pads, missing, spots) = (watch.pads.clone(), watch.missing.clone(), watch.spots.clone());
        let again = move |s: &mut Stopped| {
            spots.starts(s)?;
            missing.starts();
            pads.starts(s)?;
            of(&woke).map_or(Ok(()), |why| why.tell(s))
        };
        watch.chip.break_at(ROM, Box::new(again))?;
        let flash = Mapped::open(flash)?;
        watch.size = size(&flash);
        watch.learn(Loads::of(&flash))?;
        std::thread::Builder::new().name("sleep".into()).spawn(move || while watch.turn().is_ok() {})?;
        Ok(())
    }
}

/// What the firmwares in the flash read of what is answered here.
#[derive(Default, PartialEq)]
struct Loads {
    cause: Vec<Load>,
    /// From the LP pads: esp-emu has them all low.
    lp_pads: Vec<Load>,
    usb: Vec<Load>,
    /// Where each has to do with the LP core and its pads, or with the P4's.
    stores: Vec<Store>,
    /// …and with its cores' own GPIO.
    specials: Vec<Special>,
    /// Where each takes the address of registers that are kept elsewhere.
    addresses: Vec<Address>,
    /// Where each reaches for what is not emulated.
    missing: Vec<Reach>,
    /// Where each starts, its code in the RAM by then.
    entries: Vec<u32>,
}

impl Loads {
    fn of(flash: &[u8]) -> Loads {
        let mut l = Loads::default();
        for image in images(flash) {
            l.cause.extend(image.loads(WAKEUP_CAUSE));
            l.lp_pads.extend(image.loads(LP_PADS));
            l.usb.extend(image.loads(USB_RAW));
            l.stores.extend(LpCore::stores(&image));
            l.stores.extend(Pads::stores(&image));
            l.specials.extend(Pads::specials(&image));
            l.addresses.extend(Pads::addresses(&image));
            l.missing.extend(reaches(&image));
            l.entries.push(image.entry);
        }
        l.stores.sort_by_key(|l| (l.at, l.word));
        l.stores.dedup();
        l.specials.sort_by_key(|l| (l.at, l.word));
        l.specials.dedup();
        l.addresses.sort_by_key(|l| (l.at, l.word));
        l.addresses.dedup();
        l.missing.sort_by_key(|l| (l.at, l.word));
        l.missing.dedup();
        for all in [&mut l.cause, &mut l.lp_pads, &mut l.usb] {
            all.sort_by_key(|l| (l.at, l.word));
            all.dedup();
        }
        l
    }
}

/// A flash's size, which its bootloader's header says: 4 is 16 MB.
fn size(flash: &[u8]) -> usize {
    flash.get(0x2003).map_or(flash.len(), |b| (1 << 20) << (b >> 4).min(7))
}

struct Watch {
    chip: Chip,
    lp: LpCore,
    pads: Pads,
    missing: Missing,
    news: Receiver<News>,
    read_flash: ReadFlash,
    /// Of its flash.
    size: usize,
    loads: Loads,
    spots: Spots,
    /// What it was woken by from here, until it sleeps again.
    woke: Arc<Mutex<Option<Why>>>,
    cable: Arc<AtomicBool>,
}

/// The chip or its owner is no more.
struct Over;

impl Watch {
    fn turn(&mut self) -> Result<(), Over> {
        match self.news.recv().map_err(|_| Over)? {
            News::Asleep { deep, by } => self.asleep(deep, by),
            News::Restarted => {
                if let Ok(flash) = (self.read_flash)(self.size) {
                    let now = Loads::of(&flash);
                    if now != self.loads {
                        let _ = self.learn(now);
                    }
                    give_back();
                }
                Ok(())
            }
            // The LP core's call while they are awake wakes nobody.
            News::Awake | News::Called => Ok(()),
            News::Cable(there) => {
                self.plug(there);
                Ok(())
            }
            News::Gone => Err(Over),
        }
    }

    /// The cable in or out: now, and in what starts from now on.
    fn plug(&self, there: bool) {
        if self.cable.swap(there, Ordering::Relaxed) == there {
            return;
        }
        for load in self.loads.usb.iter().copied().filter(|l| !in_ram(l)) {
            let _ = if there {
                self.chip.unbreak(load.at)
            } else {
                self.chip.break_at(load.at, Box::new(move |s| load.answer(s, USB_RAW, NO_FRAMES)))
            };
        }
        let reads: Vec<Load> = self.loads.usb.iter().copied().filter(in_ram).collect();
        let _ = self.chip.at_once(move |s| reads.iter().try_for_each(|l| l.fix(s, (!there).then_some(NO_FRAMES))));
    }

    /// The reads of the firmwares there are, answered from now on.
    fn learn(&mut self, loads: Loads) -> io::Result<()> {
        for at in self.spots.all().into_iter().chain(self.loads.entries.iter().copied()) {
            self.chip.unbreak(at)?;
        }
        self.loads = loads;
        let all = &self.loads;
        let mut spots: Vec<(u32, u32, AtBreak)> = vec![];
        for load in all.cause.iter().copied() {
            let woke = self.woke.clone();
            let answer = move |s: &mut Stopped| of(&woke).map_or(Ok(()), |why| load.answer(s, WAKEUP_CAUSE, why.cause));
            spots.push((load.at, load.word, Box::new(answer)));
        }
        for load in all.lp_pads.iter().copied() {
            let lp = self.lp.clone();
            let answer = move |s: &mut Stopped| {
                let pads = lp.levels(s)?;
                load.answer(s, LP_PADS, pads)
            };
            spots.push((load.at, load.word, Box::new(answer)));
        }
        for store in all.stores.iter().copied() {
            let (mut lp, pads) = (self.lp.at(store), self.pads.clone());
            let both = move |s: &mut Stopped| {
                lp(s)?;
                pads.at(store, s)
            };
            spots.push((store.at, store.word, Box::new(both)));
        }
        for special in all.specials.iter().copied() {
            spots.push((special.at, special.word, self.pads.at_special(special)));
        }
        for address in all.addresses.iter().copied() {
            spots.push((address.at, address.word, Box::new(move |s| Pads::address(address, s))));
        }
        for reach in all.missing.iter().copied() {
            spots.push((reach.at, reach.word, self.missing.at(reach)));
        }
        for (at, what) in self.spots.learn(spots) {
            self.chip.break_at(at, what)?;
        }
        // The one in the RAM is read at each tick of the system, too often to
        // stop there: it is written over as the firmware starts, once there.
        for at in self.loads.entries.clone() {
            let reads: Vec<Load> = self.loads.usb.iter().copied().filter(in_ram).collect();
            let cable = self.cable.clone();
            let start = move |s: &mut Stopped| {
                if cable.load(Ordering::Relaxed) {
                    return Ok(());
                }
                reads.iter().try_for_each(|l| l.fix(s, Some(NO_FRAMES)))
            };
            self.chip.break_at(at, Box::new(start))?;
        }
        Ok(())
    }

    /// Until it wakes, by itself or from here.
    fn asleep(&mut self, deep: bool, by: u32) -> Result<(), Over> {
        *self.woke.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if by & OURS == 0 {
            return Ok(());
        }
        let (mut before, mut called) = (None, false);
        loop {
            let (then, woke) = (before.take(), self.woke.clone());
            let look = self.chip.at_once(move |s| {
                let Some(now) = Look::at(s, by)? else { return Ok(None) }; // it woke by itself
                let by_lp_core = (called && by & BY_LP_CORE != 0).then_some(Why { cause: BY_LP_CORE, pads: 0 });
                let Some(why) = by_lp_core.or_else(|| now.wakes(then.as_ref().unwrap_or(&now))) else {
                    return Ok(Some(then.unwrap_or(now)));
                };
                *woke.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
                why.wake(s, deep)?;
                Ok(None)
            });
            let Ok(Some(look)) = look else { return Ok(()) };
            before = Some(look);
            match self.news.recv_timeout(LOOK) {
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Over),
                Ok(News::Cable(there)) => self.plug(there),
                Ok(News::Called) => called = true,
                Ok(News::Awake | News::Restarted) => return Ok(()),
                Ok(News::Gone) => return Err(Over),
                Ok(News::Asleep { by: again, .. }) if again == by => {}
                Ok(News::Asleep { deep, by }) => return self.asleep(deep, by),
            }
        }
    }
}

fn of(woke: &Mutex<Option<Why>>) -> Option<Why> {
    *woke.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What runs from the RAM can be written over.
fn in_ram(load: &Load) -> bool {
    load.at >= 0x4ff0_0000
}

/// What the chip asleep has in front of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Look {
    by: u32,
    pads: u32,
    ext1_pads: u32,
    /// Of each of those, the level that wakes.
    ext1_levels: u32,
    /// The LP pads that wake it when low, and when high.
    low: u32,
    high: u32,
    /// The bytes that each UART has taken in.
    uarts: [u32; 5],
}

/// What woke it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Why {
    cause: u32,
    /// The pads that did.
    pads: u32,
}

impl Look {
    /// None when it is awake: the cause is empty for as long as it sleeps.
    fn at(s: &mut Stopped, by: u32) -> io::Result<Option<Look>> {
        let mut all = vec![WAKEUP_CAUSE, PADS, EXT1_PADS, EXT1_LEVELS];
        all.extend((0..16).map(|n| LP_PAD_0 + 4 * n));
        all.extend(UARTS.map(|n| UART_0_STATUS + UART_SIZE * n));
        let is = s.words(&all)?;
        let (lp, uarts) = is[4..].split_at(16);
        // Bit 0 arms the pad, 3..1 say the kind: 4 is low and 5 is high.
        let armed = |kind: u32| (0..16).filter(|n| lp[*n] & 0xf == kind << 1 | 1).fold(0, |all, n| all | 1 << n);
        Ok((is[0] == 0).then(|| Look {
            by,
            pads: is[1] & LP,
            ext1_pads: is[2] & LP,
            ext1_levels: is[3] & LP,
            low: armed(4),
            high: armed(5),
            uarts: std::array::from_fn(|n| uarts[n] & 0xff),
        }))
    }

    fn wakes(&self, before: &Look) -> Option<Why> {
        let ext1 = self.ext1_pads & !(self.pads ^ self.ext1_levels);
        if self.by & BY_EXT1 != 0 && ext1 != 0 {
            return Some(Why { cause: BY_EXT1, pads: ext1 });
        }
        let lp = self.low & !self.pads | self.high & self.pads;
        if self.by & BY_LP_PADS != 0 && lp != 0 {
            return Some(Why { cause: BY_LP_PADS, pads: lp });
        }
        let heard = |n: &u32| self.uarts[*n as usize] != before.uarts[*n as usize];
        UARTS
            .map(|n| (n, 1 << (BY_UART_0 - n)))
            .find_map(|(n, bit)| (self.by & bit != 0 && heard(&n)).then_some(Why { cause: bit, pads: 0 }))
    }
}

impl Why {
    /// Out of its sleep, by the timer: set for now.
    fn wake(self, s: &mut Stopped, deep: bool) -> io::Result<()> {
        if !deep {
            self.tell(s)?;
        }
        s.write(&[(TIMER_UPDATE, 1 << 28)])?;
        let is = s.words(&[TIMER_NOW_LOW, TIMER_NOW_HIGH, WAKEUP_ENABLE])?;
        // In a few ticks of its slow clock.
        let then = ((is[1] as u64 & 0xffff) << 32 | is[0] as u64) + 5;
        s.write(&[
            (WAKEUP_ENABLE, is[2] | BY_TIMER),
            (TIMER_TARGET_LOW, then as u32),
            (TIMER_TARGET_HIGH, (then >> 32) as u32 & 0xffff | 1 << 31),
        ])
    }

    /// Which pads they were, where the firmware asks.
    fn tell(self, s: &mut Stopped) -> io::Result<()> {
        match self.cause {
            BY_EXT1 => s.write(&[(EXT1_STATUS, self.pads)]),
            BY_LP_PADS => s.write(&[(LP_PADS_STATUS, self.pads)]),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASLEEP: Look = Look { by: OURS, pads: 0b1111, ext1_pads: 0, ext1_levels: 0, low: 0, high: 0, uarts: [0; 5] };

    #[test]
    fn esp_emu_s_lines_say_how_it_sleeps() {
        let (sleep, waiting) = Sleep::new();
        assert!(sleep.heard("[INFO  periph::lp_core] pmu: HP deep sleep (wakeup_ena=0x1000)"));
        assert!(matches!(waiting.0.try_recv(), Ok(News::Asleep { deep: true, by: 0x1000 })));
        assert!(!sleep.heard("pmu: nothing modelled ends this sleep (wakeup_ena=0x1000): only the RTC timer"));
        assert!(!sleep.heard("[INFO  periph::lp_core] pmu: HP light sleep (wakeup_ena=0x2204)"));
        assert!(matches!(waiting.0.try_recv(), Ok(News::Asleep { deep: false, by: 0x2204 })));
        // Nor is there anything here for a touch.
        assert!(sleep.heard("pmu: nothing modelled ends this sleep (wakeup_ena=0x800): only the RTC timer"));
        assert!(sleep.heard("I (33) app: hello"));
        assert!(waiting.0.try_recv().is_err());
    }

    #[test]
    fn each_pad_wakes_it_at_its_own_level() {
        assert_eq!(ASLEEP.wakes(&ASLEEP), None);
        // Pads 1 and 2: the first wakes when low, the second when high.
        let ext1 = Look { ext1_pads: 0b110, ext1_levels: 0b100, ..ASLEEP };
        assert_eq!(ext1.wakes(&ASLEEP), Some(Why { cause: BY_EXT1, pads: 0b100 }));
        assert_eq!(Look { pads: 0b10, ..ext1.clone() }.wakes(&ASLEEP), None);
        assert_eq!(Look { pads: 0, ..ext1.clone() }.wakes(&ASLEEP), Some(Why { cause: BY_EXT1, pads: 0b10 }));
        // Armed, but the firmware did not ask to be woken by them.
        assert_eq!(Look { by: BY_LP_PADS, ..ext1 }.wakes(&ASLEEP), None);
        let lp = Look { low: 1 << 6, ..ASLEEP };
        assert_eq!(lp.wakes(&ASLEEP), Some(Why { cause: BY_LP_PADS, pads: 1 << 6 }));
        assert_eq!(Look { pads: 1 << 6, ..lp }.wakes(&ASLEEP), None);
    }

    #[test]
    fn a_byte_on_a_uart_wakes_it() {
        let heard = Look { uarts: [0, 0, 1, 0, 0], ..ASLEEP };
        assert_eq!(heard.wakes(&ASLEEP), Some(Why { cause: 1 << 6, pads: 0 }));
        assert_eq!(heard.wakes(&heard), None);
        assert_eq!(Look { by: 1 << 8, ..heard }.wakes(&ASLEEP), None);
    }
}
