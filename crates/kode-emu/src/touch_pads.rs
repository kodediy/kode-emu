//! The P4's touch controller, whose pads are on J3: GPIO8 to GPIO15, its
//! channels 6 to 13.
//!
//! In esp-emu 1.7.0 its registers are plain memory: no pad is ever measured,
//! and an app that starts it stops there. So kode-emu is the controller. Each
//! access of an app's to its registers is made a fault (the PMP closes them),
//! which a few instructions put into the chip answer (`chip/touch_pads.S`), at the
//! chip's own speed; what a pad reads, which one is touched and the interrupts
//! are worked out here ([`Pads`]) and written to where they take them from.
//!
//! Its interrupt has no source that esp-emu raises. A UART that the app does
//! not use lends its own: the line is the one the app has given to the touch
//! controller, and the app's handler finds the controller's registers.
//!
//! What it does not do:
//! - How much a pad reads is a guess ([`BARE`], [`FINGER`]): nobody has
//!   measured one on J3. What an app does with it is as on a real one: more
//!   charges read more, a divider less, a finger more than none.
//! - The pads are looked at every [`EVERY`], not every scan: a touch is told
//!   that much later, there are fewer interrupts for a measurement and a scan
//!   that is done, and what the filters take away (noise, a touch shorter than
//!   the debounce) is not there to begin with.
//! - Proximity, the waterproof shield and guard, and the pad that wakes the
//!   chip from deep sleep.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::registers::{Chip, Stopped};

/// How often the pads are looked at when an app has the controller on, and how
/// often whether it has: each look stops the chip, whether or not an app uses it.
const EVERY: Duration = Duration::from_millis(15);
const LOOKS: Duration = Duration::from_millis(100);
/// For the app's handler to have run.
const HANDLED: Duration = Duration::from_micros(300);

/// What a pad of J3 has with nothing on it, and what a finger adds, in pF.
const BARE: f64 = 15.0;
const FINGER: f64 = 8.0;
/// What each pF gives in one charge.
const A_CHARGE: f64 = 0.2;

pub const CHANNELS: usize = 15;
/// Up to three ways of measuring each pad.
const WAYS: usize = 3;

/// The channel of GPIO @gpio.
fn channel(gpio: u8) -> Option<u8> {
    (8..=15).contains(&gpio).then(|| gpio - 2)
}

/// The channels of a list of J3's pins (`["IO8", "IO9"]`), or none.
pub fn channels(pins: &Value) -> Result<u32, String> {
    let one = |pin: &Value| {
        let gpio = pin.as_str().and_then(|p| p.strip_prefix("IO")?.parse().ok());
        gpio.and_then(channel).ok_or_else(|| format!("{pin} feels no finger: it is a list of J3's IO8 to IO15"))
    };
    match pins {
        Value::Null => Ok(0),
        Value::Array(all) => all.iter().try_fold(0, |m, pin| Ok(m | 1 << one(pin)?)),
        other => Err(one(other).err().unwrap_or_else(|| format!("{other} goes in a list: [{other}]"))),
    }
}

// The P4's registers (ESP-IDF, soc/esp32p4/register/hw_ver3).
const LP_ANA: u32 = 0x5011_3000;
/// TOUCH_SCAN_CTRL1 to TOUCH_FILTER3, then CLR, MUX0, MUX1 and the thresholds.
const SETTINGS: u32 = LP_ANA + 0x100;
const WORK: u32 = LP_ANA + 0x108;
const FILTER3: u32 = LP_ANA + 0x118;
const CLR: u32 = LP_ANA + 0x124;
const MUX0: u32 = LP_ANA + 0x13C;
const MUX1: u32 = LP_ANA + 0x140;
const THRESHOLDS: u32 = LP_ANA + 0x144;
const CTRL: u32 = LP_ANA + 0x1FC;
/// In WORK: the controller is on.
const OUT_GATE: u32 = 1 << 27;
/// PMU_TOUCH_PWR_CNTL, whose top bit has the pads measured on and on.
const POWER: u32 = 0x5011_5210;
/// LP_SYS's interrupts, for the slow clock's tick, which the driver waits for.
const TICK_RAW: u32 = 0x5011_0170;
const TICK_CLR: u32 = 0x5011_017C;
const TICK: u32 = 1 << 6;

const PAGE: u32 = 0x5012_8000;
// Where `chip/touch_pads.S` has each thing.
const READS: u32 = PAGE + 0x400;
const REGS: u32 = PAGE + 0x800;
const INT_RAW: u32 = REGS;
const INT_ENA: u32 = REGS + 0x08;
const STATUS: u32 = REGS + 0x10;
const LINE: u32 = REGS + 0x80;
const VECTOR: u32 = REGS + 0x84;

/// SCAN_DONE and DONE; ACTIVE and INACTIVE.
const DONE: u32 = 0b11;
const ACTIVE: u32 = 1 << 2;
const INACTIVE: u32 = 1 << 3;
const MEAS_DONE: u32 = 1 << 15;

/// Where each interrupt goes: a table for each core, by source.
const fn route(core: u32, source: u32) -> u32 {
    0x500D_6000 + 0x800 * core + 4 * source
}
const LP_TOUCH_SOURCE: u32 = 14;
const UART0_SOURCE: u32 = 31;
const fn uart_int_ena(n: u32) -> u32 {
    0x500C_A00C + 0x1000 * n
}

// The CSRs, as a debugger numbers them.
const MTVEC: u32 = 0x305 + 65;
const PMPCFG0: u32 = 0x3A0 + 65;
const PMPADDR0: u32 = 0x3B0 + 65;
/// The controller's 128 bytes, and an entry that lets nobody in, whoever it is.
const CLOSED: u32 = PAGE >> 2 | 0xF;
const NOBODY: u32 = 0x98;

/// `chip/touch_pads.S`, in the P4's ROM, over what talks to esptool there: esp-emu
/// loads the flash itself.
const HANDLER_AT: u32 = 0x4FC0_B600;
#[rustfmt::skip]
const HANDLER: &[u32] = &[
    0xC002_7119, 0xC60E_C206, 0xCA16_C812, 0xCE1E_CC1A, 0xD226_D022, 0xD62E_D42A, 0xDA36_D832, 0xDE3E_DC3A,
    0xC2C6_C0C2, 0xC6CE_C4CA, 0xCAD6_C8D2, 0xCEDE_CCDA, 0xD2E6_D0E2, 0xD6EE_D4EA, 0xDAF6_D8F2, 0xDEFE_DCFA,
    0x5012_9437, 0x8004_0413, 0x3420_22F3, 0xD293_02D2, 0x12ED_0142, 0xFFD2_F293, 0x1602_9D63, 0x3430_24F3,
    0x8493_8C81, 0x0485_7FF4, 0x0800_0293, 0x1654_F363, 0x3410_2A73, 0x000A_5503, 0x0035_7293, 0x8C63_430D,
    0x4709_0062, 0x0025_5913, 0x0079_7913, 0x5993_0921, 0x4789_00F5, 0x5283_A035, 0x02C2_002A, 0x0055_6533,
    0x5993_4711, 0xF993_0055, 0x5913_0019, 0x8463_0075, 0x5913_0009, 0x7913_0145, 0x5793_01F9, 0x8B9D_00C5,
    0x990A_090A, 0x1073_9A3A, 0xF713_341A, 0x070E_0034, 0x9E63_98F1, 0x4291_0609, 0x0054_8D63, 0xFEC4_8293,
    0x03C0_0313, 0x0062_ED63, 0x0084_82B3, 0x0002_A503, 0x4008_A035, 0x0084_2283, 0x0055_7533, 0x3337_A005,
    0x0313_5011, 0x2303_13C3, 0x5313_0003, 0x7313_0083, 0x031A_00F3, 0x92A2_929A, 0xC002_A503, 0x8563_4289,
    0x5533_0257, 0xF313_00E5, 0x030E_0017, 0x82B3_42E1, 0x1533_4062, 0xF313_0055, 0x1563_0047, 0x5533_0003,
    0xA019_4055, 0x0055_5533, 0x00A9_2023, 0x2503_A091, 0x1533_0009, 0x2383_00E5, 0x440C_0004, 0x8C63_42A1,
    0x42B1_0054, 0x0254_9663, 0xFFF5_4513, 0x00A3_F3B3, 0x0074_2023, 0x85AA_A019, 0x2283_C40C, 0x8963_0804,
    0xF3B3_0002, 0x33B3_00B3, 0x0386_0070, 0x0072_A023, 0x41B2_4092, 0x42D2_4242, 0x43F2_4362, 0x5492_5402,
    0x55B2_5522, 0x56D2_5642, 0x57F2_5762, 0x4896_4806, 0x49B6_4926, 0x4AD6_4A46, 0x4BF6_4B66, 0x5C96_5C06,
    0x5DB6_5D26, 0x5ED6_5E46, 0x5FF6_5F66, 0x0073_6109, 0x22F3_3020, 0x028A_F140, 0xA283_92A2, 0x9073_0842,
    0xB77D_3052,
];

/// How an app has set the controller.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The channels it measures, a bit each.
    pub channels: u32,
    /// How many ways of measuring each it uses, and of those how many have to
    /// find it touched.
    pub ways: usize,
    pub agree: usize,
    /// Of each way: the charges, and what the count is divided by.
    pub charges: [u32; WAYS],
    pub divider: [u32; WAYS],
    /// How much over its benchmark a channel has to be.
    pub over: [[u32; WAYS]; CHANNELS],
    /// How much of that it may lose and still be touched, in 32ths.
    pub hysteresis: u32,
}

impl Settings {
    /// From the registers at [`SETTINGS`], [`THRESHOLDS`] and [`CTRL`].
    fn of(at: &[u32], thresholds: &[u32], ctrl: u32) -> Settings {
        let [scan1, scan2, work, charges, filter1] = [at[0], at[1], at[2], at[3], at[4]];
        let ways = if scan2 >> 27 & 1 == 0 { 1 } else { (scan2 >> 28 & 3).clamp(1, 3) as usize };
        Settings {
            channels: scan1 >> 2 & 0x7FFF,
            ways,
            agree: (ctrl >> 6 & 3).clamp(1, ways as u32) as usize,
            charges: [charges >> 20 & 0x3FF, charges >> 10 & 0x3FF, charges & 0x3FF],
            divider: [(work >> 22 & 7) + 1, (work >> 19 & 7) + 1, (work >> 16 & 7) + 1],
            over: std::array::from_fn(|c| std::array::from_fn(|w| thresholds[c * WAYS + w] >> 16)),
            hysteresis: filter1 >> 1 & 3,
        }
    }

    /// What a pad reads.
    fn reads(&self, way: usize, finger: bool) -> u32 {
        let pf = BARE + if finger { FINGER } else { 0.0 };
        ((self.charges[way] as f64 * pf * A_CHARGE) as u32 / self.divider[way]).min(0xFFFF)
    }
}

/// What the controller has worked out of its pads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pads {
    pub reads: [[u32; WAYS]; CHANNELS],
    /// What each reads when nobody touches it, as far as it can tell.
    pub benchmark: [[Option<u32>; WAYS]; CHANNELS],
    /// The channels that are touched.
    pub active: u32,
}

impl Pads {
    /// Measures the pads, a finger on the channels of @fingers. Those whose
    /// state changes.
    pub fn scan(&mut self, how: &Settings, fingers: u32) -> Vec<u8> {
        let mut changed = vec![];
        for c in 0..CHANNELS {
            let bit = 1 << c;
            if how.channels & bit == 0 {
                continue;
            }
            let was = self.active & bit != 0;
            let mut touched = 0;
            for w in 0..how.ways {
                let reads = how.reads(w, fingers & bit != 0);
                self.reads[c][w] = reads;
                let benchmark = self.benchmark[c][w].get_or_insert(reads);
                let over = how.over[c][w];
                let over = if was { over - over * how.hysteresis / 32 } else { over };
                if reads > *benchmark + over {
                    touched += 1;
                } else {
                    // It follows what is no touch: a drift, or one that was
                    // already there and goes.
                    *benchmark = reads;
                }
            }
            if (touched >= how.agree) != was {
                self.active ^= bit;
                changed.push(c as u8);
            }
        }
        changed
    }

    /// The benchmarks of @channels are what they read next.
    pub fn forget(&mut self, channels: u32) {
        (0..CHANNELS).filter(|c| channels >> c & 1 != 0).for_each(|c| self.benchmark[c] = [None; WAYS]);
    }

    /// What `chip/touch_pads.S` answers with: for each data_sel (0 and 1, as read;
    /// 2, the benchmark; 3, smoothed) and way, in the order of MUX0's bits, the
    /// 16 channels.
    fn answers(&self) -> Vec<u32> {
        let mut all = vec![0; 256];
        for c in 0..CHANNELS {
            for w in 0..WAYS {
                let benchmark = self.benchmark[c][w].unwrap_or(self.reads[c][w]);
                for (sel, value) in
                    [self.reads[c][w], self.reads[c][w], benchmark, self.reads[c][w]].into_iter().enumerate()
                {
                    all[(w << 2 | sel) * 16 + c] = value;
                }
            }
        }
        all
    }
}

/// The controller of one Kode Dot; dropped, nobody does its work.
pub struct Touch {
    fingers: Arc<AtomicU32>,
    over: Arc<AtomicBool>,
}

impl Touch {
    pub fn serve(chip: Chip) -> io::Result<Touch> {
        let (fingers, over) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (on_them, stop) = (fingers.clone(), over.clone());
        std::thread::Builder::new().name("touch-pads".into()).spawn(move || {
            let mut state = Some(State::default());
            while !stop.load(Ordering::SeqCst) {
                let (mut had, fingers) = (state.take().unwrap_or_default(), on_them.load(Ordering::SeqCst));
                // While the chip crashes it cannot be reached: it comes back.
                state = chip
                    .at_once(move |s| {
                        had.turn(s, fingers)?;
                        Ok(had)
                    })
                    .ok();
                std::thread::sleep(if state.as_ref().is_some_and(|s| s.on) { EVERY } else { LOOKS });
            }
        })?;
        Ok(Touch { fingers, over })
    }

    /// The channels that have a finger on their pads now, and no others.
    pub fn fingers(&self, channels: u32) {
        self.fingers.store(channels, Ordering::SeqCst);
    }
}

impl Drop for Touch {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct State {
    /// Whether the app has the controller on.
    on: bool,
    pads: Pads,
    /// What the chip has of them.
    told: Vec<u32>,
    /// The UART that lends its interrupt.
    uart: Option<u32>,
    /// The channel whose turn it is.
    next: usize,
}

impl State {
    fn turn(&mut self, s: &mut Stopped, fingers: u32) -> io::Result<()> {
        if s.words(&[WORK])?[0] & OUT_GATE == 0 {
            // Off: what comes next starts anew. The registers stay closed.
            if self.on {
                self.lend(s, None)?;
                *self = State::default();
            }
            return Ok(());
        }
        self.on = true;
        close(s)?;
        let w = s.words(&[TICK_CLR, CLR, FILTER3, CTRL, MUX0, MUX1, POWER])?;
        let [tick, clear, filter3, ctrl, mux0, mux1, power] = std::array::from_fn(|i| w[i]);
        // What clears itself, or a clock would: the driver waits for it.
        let mut done = vec![(TICK_RAW, TICK)];
        if tick != 0 {
            done.push((TICK_CLR, 0));
        }
        if clear != 0 {
            self.pads.forget(clear & 0x7FFF);
            if clear >> 15 & 1 != 0 {
                self.pads.active = 0;
            }
            done.push((CLR, 0));
        }
        if filter3 >> 16 & 1 != 0 {
            let (pad, way) = ((ctrl >> 2 & 0xF) as usize, (ctrl & 3) as usize);
            if pad < CHANNELS && way < WAYS {
                self.pads.benchmark[pad][way] = Some(filter3 & 0xFFFF);
            }
            done.push((FILTER3, filter3 & !(1 << 16)));
        }
        s.write(&done)?;

        let at: Vec<u32> = (0..5).map(|i| SETTINGS + 4 * i).collect();
        let over: Vec<u32> = (0..CHANNELS * WAYS).map(|i| THRESHOLDS + 4 * i as u32).collect();
        let how = Settings::of(&s.words(&at)?, &s.words(&over)?, ctrl);
        // By itself, over and over; or by the app, one channel after another.
        let (by_itself, by_app) = (power >> 31 != 0 && mux0 >> 31 == 0, mux1 & 0x7FFF & how.channels);
        let changed = self.pads.scan(&how, fingers);
        let answers = self.pads.answers();
        if answers != self.told {
            let new = answers.iter().enumerate().filter(|(i, a)| self.told.get(*i) != Some(*a));
            s.write(&new.map(|(i, a)| (READS + 4 * i as u32, *a)).collect::<Vec<_>>())?;
            self.told = answers;
        }
        if !by_itself && by_app == 0 {
            return s.write(&[(STATUS, self.status(0))]);
        }
        self.lend(s, Some(()))?;
        for c in changed {
            let what = if self.pads.active >> c & 1 != 0 { ACTIVE } else { INACTIVE };
            self.interrupt(s, c, what)?;
        }
        let measured = if by_itself { how.channels } else { by_app };
        let next = (self.next + 1..).map(|c| c % CHANNELS).find(|c| measured >> c & 1 != 0);
        self.next = next.unwrap_or(0);
        self.interrupt(s, self.next as u8, DONE)
    }

    /// CHN_STATUS after @channel was measured.
    fn status(&self, channel: u8) -> u32 {
        self.pads.active | MEAS_DONE | u32::from(channel) << 16
    }

    /// Tells the app of @what, of @channel, and waits for its handler a little.
    fn interrupt(&self, s: &mut Stopped, channel: u8, what: u32) -> io::Result<()> {
        let w = s.words(&[INT_RAW, INT_ENA, LINE])?;
        let raw = w[0] | what;
        s.write(&[(STATUS, self.status(channel)), (INT_RAW, raw)])?;
        if raw & w[1] == 0 || w[2] == 0 {
            return Ok(());
        }
        s.write(&[(w[2], 2)])?;
        for _ in 0..4 {
            s.go_on(HANDLED)?;
            if s.words(&[INT_RAW])?[0] & w[1] == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Has a UART that the app does not use lend its interrupt, and take it to
    /// where the app has the controller's; with None, gives it back.
    fn lend(&mut self, s: &mut Stopped, wanted: Option<()>) -> io::Result<()> {
        if wanted.is_none() {
            if let Some(n) = self.uart.take() {
                let routes = [0, 1].map(|core| (route(core, UART0_SOURCE + n), 0));
                s.write(&[(LINE, 0), (uart_int_ena(n), 0), routes[0], routes[1]])?;
            }
            return Ok(());
        }
        let goes = s.words(&[route(0, LP_TOUCH_SOURCE), route(1, LP_TOUCH_SOURCE)])?;
        if self.uart.is_none() {
            for n in (0..5).rev() {
                let has = s.words(&[uart_int_ena(n), route(0, UART0_SOURCE + n), route(1, UART0_SOURCE + n)])?;
                if has == [0, 0, 0] {
                    self.uart = Some(n);
                    break;
                }
            }
        }
        let Some(n) = self.uart else { return Ok(()) };
        s.write(&[
            (LINE, uart_int_ena(n)),
            (route(0, UART0_SOURCE + n), goes[0]),
            (route(1, UART0_SOURCE + n), goes[1]),
        ])
    }
}

/// Has each access to the controller's registers go through [`HANDLER`], on the
/// cores that are up.
fn close(s: &mut Stopped) -> io::Result<()> {
    let ours = HANDLER_AT | 3;
    for core in 0..2 {
        s.core(core)?;
        let vector = s.register(MTVEC)?;
        if vector == 0 || vector == ours {
            continue;
        }
        let mut set = vec![];
        let cfg = (0..8).map(|i| s.register(PMPCFG0 + i)).collect::<io::Result<Vec<_>>>()?;
        let entry = |i: usize| cfg[i / 4] >> (8 * (i % 4)) & 0xFF;
        let closed = (0..32).filter(|i| entry(*i) == NOBODY).map(|i| s.register(PMPADDR0 + i as u32));
        if !closed.collect::<io::Result<Vec<_>>>()?.contains(&CLOSED) {
            // One that nobody has: neither it nor, as the start of a range, the
            // one after it.
            let free = (0..31).find(|i| entry(*i) == 0 && entry(i + 1) >> 3 & 3 != 1);
            let i = free.ok_or_else(|| io::Error::other("the P4's PMP has no entry left"))?;
            set.push((PMPADDR0 + i as u32, CLOSED));
            set.push((PMPCFG0 + i as u32 / 4, cfg[i / 4] | NOBODY << (8 * (i % 4))));
            let code: Vec<_> = HANDLER.iter().enumerate().map(|(i, w)| (HANDLER_AT + 4 * i as u32, *w)).collect();
            s.write(&code)?;
            if core == 0 {
                let had: Vec<u32> = (0..32).map(|i| PAGE + 4 * i).collect();
                let had = s.words(&had)?;
                s.write(&had.into_iter().enumerate().map(|(i, v)| (REGS + 4 * i as u32, v)).collect::<Vec<_>>())?;
                s.write(&[(LINE, 0)])?;
            }
        }
        s.write(&[(VECTOR + 4 * u32::from(core), vector)])?;
        set.push((MTVEC, ours));
        s.set_registers(&set)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn how() -> Settings {
        Settings {
            channels: 0b11 << 6,
            ways: 1,
            agree: 1,
            charges: [500; WAYS],
            divider: [1; WAYS],
            over: [[300; WAYS]; CHANNELS],
            hysteresis: 0,
        }
    }

    #[test]
    fn a_finger_on_a_pad_is_a_touch_while_it_is_there() {
        let mut pads = Pads::default();
        assert_eq!(pads.scan(&how(), 0), [0; 0]);
        let bare = pads.reads[6][0];
        assert_eq!(pads.scan(&how(), 1 << 6), [6]);
        assert_eq!((pads.active, pads.benchmark[6][0]), (1 << 6, Some(bare)));
        assert!(pads.reads[6][0] > bare + 300);
        assert_eq!(pads.scan(&how(), 1 << 6), [0; 0], "told once");
        assert_eq!(pads.scan(&how(), 1 << 9), [6], "and not the one it does not measure");
        assert_eq!(pads.active, 0);
    }

    #[test]
    fn a_threshold_over_what_a_finger_does_finds_none() {
        let mut pads = Pads::default();
        let deaf = Settings { over: [[2000; WAYS]; CHANNELS], ..how() };
        pads.scan(&deaf, 0);
        assert_eq!(pads.scan(&deaf, 1 << 6), [0; 0]);
    }

    #[test]
    fn a_benchmark_taken_with_a_finger_there_is_right_once_it_goes() {
        let mut pads = Pads::default();
        assert_eq!(pads.scan(&how(), 1 << 6), [0; 0]);
        pads.scan(&how(), 0);
        assert_eq!(pads.scan(&how(), 1 << 6), [6]);
        pads.forget(1 << 6);
        assert_eq!(pads.scan(&how(), 1 << 6), [6], "forgotten under a finger: that is how it is");
        assert_eq!(pads.active, 0);
    }

    #[test]
    fn it_takes_as_many_ways_as_the_app_asks_for() {
        let mut over = [[300; WAYS]; CHANNELS];
        over[6][2] = 5000;
        let three = Settings { ways: 3, agree: 3, over, ..how() };
        let mut pads = Pads::default();
        pads.scan(&three, 0);
        assert_eq!(pads.scan(&three, 1 << 6), [0; 0]);
        assert_eq!(pads.scan(&Settings { agree: 2, ..three }, 1 << 6), [6]);
    }

    #[test]
    fn the_registers_say_how() {
        let mut over = vec![0; CHANNELS * WAYS];
        over[6 * WAYS] = 1000 << 16;
        let how = Settings::of(&[0xC0 << 2, 1 << 27 | 2 << 28, 7 << 22, 500 << 20 | 100 << 10, 3 << 1], &over, 2 << 6);
        assert_eq!((how.channels, how.ways, how.agree, how.hysteresis), (0xC0, 2, 2, 3));
        assert_eq!((how.charges, how.divider, how.over[6][0]), ([500, 100, 0], [8, 1, 1], 1000));
        assert_eq!(channels(&json!(["IO8", "IO15"])), Ok(1 << 6 | 1 << 13));
        assert_eq!(channels(&Value::Null), Ok(0));
        assert!(channels(&json!(["IO16"])).is_err() && channels(&json!("IO8")).is_err());
    }
}
