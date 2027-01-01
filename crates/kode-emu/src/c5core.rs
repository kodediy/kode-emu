//! What an ESP32-C5 has and esp-emu 1.7.0 does not give it, put beside its core
//! over `--gdb`: its sleep, light and deep; the low-power timer that counts
//! through it; the 32 kHz crystal; the Wi-Fi network at 5 GHz too; and
//! the pins that the core looks at by itself (ESP-IDF's dedicated GPIO).
//!
//! The firmware is Kode's or anybody's, unchanged: it is stopped where it
//! touches one of those, given what the chip would give it, and let go.
//!
//! - **Asleep** the core waits in a loop of the chip's own ROM, so the emulated
//!   time goes on, and with it the pins, the radio and the link to the P4. Its
//!   timers and watchdogs are held, as their clocks are. In deep sleep it has
//!   been reset first, as the chip's digital side is off: its RAM and its pins
//!   are gone, and the low-power memory is not.
//! - **What wakes it**: the low-power timer, a pin (any in light sleep, the
//!   low-power ones in deep sleep), EXT1, a UART that hears something, and in
//!   light sleep the Wi-Fi and the Bluetooth.
//! - **The P4 that starts again** while the radio is sending it something: that
//!   is lost, and the firmware is told it went, or it would wait for ever.
//! - **Not here**: the low-power core, which esp-emu does not have, so nothing
//!   it does wakes the chip; and what the chip draws from the battery.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cosim::{register, Client, Payload};

use crate::debugger::{Batch, Debugger, Regs, Stopped};
use crate::rv::Firmware;

// ---- The chip's ROM (ESP32-C5 v1.0) -----------------------------------------

/// Where it starts after any reset, and where that jumps to.
const START: u32 = 0x4000_0000;
const START_TO: u32 = 0x4000_1610;
/// Its `ets_delay_us`, and how many of the core's cycles it takes for a
/// microsecond: a sleeping core waits in it. (At a `wfi` with nothing to wait
/// for, esp-emu's time runs away.) And a jump to itself, to come back to.
const DELAY: u32 = 0x4001_bfac;
const DELAY_CYCLES: u32 = 0x4085_fba0;
const WAITED: u32 = 0x4001_be7e;
const SOFTWARE_RESET: u32 = 0x4000_0094;
/// Where it reads why it was reset, and what woke it, and into which register.
const ROM_READS_RESET: [(u32, u8); 3] = [(0x4000_166e, 6), (0x4001_de2e, 10), (0x4001_de44, 10)];
const ROM_READS_CAUSE: (u32, u8) = (0x4001_de3a, 10);
/// What is written at some of those: another ROM has something else.
const ROM_IS: [(u32, u32); 3] = [(DELAY, 0xb000_2773), (0x4000_166e, 0x0003_2303), (0x4001_de2e, 0x4107_a503)];

// ---- Its registers ----------------------------------------------------------

const TIMER_GROUPS: [u32; 2] = [0x6000_8000, 0x6000_9000];
/// From a timer group: its watchdog, what feeds it, and its lock.
const TG_WDT: [u32; 3] = [0x48, 0x60, 0x64];
const LP_WDT: u32 = 0x600B_1C00;
const LP_WDT_LOCK: u32 = 0x600B_1C18;
const UNLOCK: u32 = 0x50D8_3AA1;
/// A timer's or a watchdog's enable; and the low-power watchdog's own hold
/// in sleep, and the boot's, which every one of them has on after a reset.
const EN: u32 = 1 << 31;
const LP_WDT_HELD: u32 = 1 << 9;
const LP_WDT_BOOT: u32 = 1 << 12;
const TG_WDT_BOOT: u32 = 1 << 14;
/// The system timer: its two units are latched, read and loaded.
const ST_LATCH: u32 = 0x6000_A004;
const ST_LOADS: u32 = 0x6000_A00C;
const ST_VALUES: u32 = 0x6000_A040;
const ST_LOAD: u32 = 0x6000_A05C;
/// Its alarms' enables.
const ST_CONF: u32 = 0x6000_A000;
const ST_ALARMS: u32 = 7 << 22;
const ST_NS: (u64, u64) = (125, 2); // 16 MHz
/// The low-power timer: when it goes off, and the last time read.
const LP_TIMER_TARGET: u32 = 0x600B_0C00;
const LP_TIMER_READ: u32 = 0x600B_0C14;
const GPIO_IN: u32 = 0x6009_1064;
const GPIO_PINS: u32 = 0x6009_10D4;
const LP_GPIO_STATUS: u32 = 0x600B_4420;
const LP_GPIO_PINS: u32 = 0x600B_4430;
const PINS: usize = 29;
/// The core's own look at eight signals, and what each comes from.
const CORE_IN: u32 = 0x804;
const CORE_IN_SELECTS: u32 = 0x6009_1340;
const LP_PINS: usize = 7;
/// Which peripherals ask for the processor.
const ASKING: u32 = 0x6001_0150;
const ASKING_WIFI: u32 = 0b1101;
const ASKING_BLUETOOTH: u32 = 1 << 5 | 1 << 9;
/// Each UART's status: how much it has received is in the lowest byte.
const UARTS: [u32; 2] = [0x6000_001C, 0x6000_101C];

/// What the P4 has asked for over the SDIO link, and the pin of it that a
/// sleeping C5 is woken by: its command line, which goes low with anything the
/// P4 sends. esp-emu carries the link by itself, and that pin stays high.
const SDIO_ASKED: u32 = 0x6001_7004;
const PIN_SDIO_CMD: u32 = 10;

/// The SDIO slave's registers, with its interrupts as they come; what is being
/// sent to the P4 is in the first descriptor; it has all gone; and among
/// those that the P4 sees, where the new packet's is cleared.
const SLC: u32 = 0x6001_7000;
const SLC_RAW: u32 = SLC + 0x04;
const SLC_SENDS: u32 = SLC + 0x40;
const SENT: u32 = 1 << 17;
const HOST_CLEAR: u32 = 0xD4;
const NEW_PACKET: u32 = 1 << 23;
/// ESP-IDF's own notes of it (`sdio_slave_context_t` of its HAL), as words: the
/// two groups of registers, how the sending goes, and what is on its way.
const LINK_WORDS: usize = 17;
const LINK_STATE: usize = 13;
const LINK_SENDING: u32 = 3;
const LINK_FIRST: usize = 15;

/// Registers that esp-emu does not keep: here they are.
const WAKE_CAUSE: u32 = 0x600B_0144;
const SLOW_CLOCK: u32 = 0x600B_0400;
const RESET_CAUSE: u32 = 0x600B_0410;
const EXT1: u32 = 0x600B_1040;

const FROM_DEEP_SLEEP: u32 = 5;
const POWERED_ON: u32 = 1;

/// What may wake it, as the PMU's bits.
const BY_EXT1: u32 = 1 << 1;
const BY_PIN: u32 = 1 << 2;
const BY_BEACON: u32 = 1 << 3;
const BY_TIMER: u32 = 1 << 4;
const BY_WIFI: u32 = 1 << 5;
const BY_UART: [u32; 2] = [1 << 6, 1 << 7];
const BY_BLUETOOTH: u32 = 1 << 10;

/// The slow clock's sources: its own oscillator, as esp-emu has it, and the
/// crystal.
const RC_SLOW_HZ: u64 = 136_000;
const CRYSTAL_HZ: u64 = 32_768;
const FROM_CRYSTAL: u32 = 1;
/// What `rtc_clk_cal` is asked to measure, and what it says of 32 768 Hz: the
/// microseconds of one period, times 2^19.
const CAL_SLOW: u32 = u32::MAX;
const CAL_CRYSTAL: u32 = 1;
const CRYSTAL_PERIOD: u32 = ((1_000_000u64 << 19) / CRYSTAL_HZ) as u32;

/// The 5 GHz channel that the network is on, beside its 2.4 GHz one.
const CHANNEL_5G: u8 = 36;
/// In the Wi-Fi library: the channel it is on, in what `g_chm` points to; and
/// the frame, in what a beacon's reader is given.
const CHM_CHANNEL: u32 = 91;
const PACKET_FRAME: u32 = 0x44;

/// How long a sleeping chip goes without being looked at, in microseconds of its
/// time: when more than the timer may wake it, and at most. Looked at more often
/// than that, its time falls behind the P4's.
const LOOK_US: u64 = 20_000;
const LONGEST_US: u64 = 1_000_000;

/// How long esp-emu has to listen for a debugger, on a busy computer.
const LISTENS: Duration = Duration::from_secs(10);

/// Why it stops somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Starts,
    ReadsTime,
    Sleeps,
    /// It is asleep, and it is time to look at it.
    Waited,
    /// An instruction, so long, between that of its registers and one of ours.
    Reads(u8, u32, u32),
    Writes(u8, u32, u32),
    /// `csrr` of its own look at the pins, into that register.
    ReadsPins(u8),
    Calibrates,
    CrystalOn,
    Beacon {
        chm: u32,
    },
    /// The link to the P4 opens, or closes.
    Link,
}

/// Where a firmware is stopped, and why at each.
fn places(fw: &Firmware) -> HashMap<u32, Why> {
    let mut at = HashMap::from([(START, Why::Starts), (WAITED, Why::Waited)]);
    at.extend(ROM_READS_RESET.map(|(pc, reg)| (pc, Why::Reads(reg, 4, RESET_CAUSE))));
    at.insert(ROM_READS_CAUSE.0, Why::Reads(ROM_READS_CAUSE.1, 4, WAKE_CAUSE));
    // The chip's random numbers are stirred with the time, thousands in a
    // second at times: those go without.
    let time = fw.at("rtc_time_get").map(|f| fw.callers(f, |name| name.contains("random")));
    at.extend(time.unwrap_or_default().into_iter().map(|pc| (pc, Why::ReadsTime)));
    for a in fw.accesses(&[WAKE_CAUSE, SLOW_CLOCK, RESET_CAUSE, EXT1]) {
        at.insert(a.at, if a.write { Why::Writes } else { Why::Reads }(a.reg, a.len, a.address));
    }
    at.extend(fw.looks(CORE_IN).into_iter().map(|(pc, reg)| (pc, Why::ReadsPins(reg))));
    let named = [
        ("pmu_sleep_start", Why::Sleeps),
        ("rtc_clk_cal", Why::Calibrates),
        ("rtc_clk_32k_enable", Why::CrystalOn),
        ("sdio_slave_hal_set_ioready", Why::Link),
    ];
    at.extend(named.into_iter().filter_map(|(name, why)| Some((fw.at(name)?, why))));
    if let (Some(pc), Some(chm)) = (fw.at("ieee80211_parse_beacon"), fw.at("g_chm")) {
        at.insert(pc, Why::Beacon { chm });
    }
    at
}

// ---- Time -------------------------------------------------------------------

/// The emulated time as esp-emu tells it, once a millisecond, from 0 at each
/// reset; and how it stood at the last one.
#[derive(Clone, Copy, Default)]
struct Beat {
    ns: u64,
    resets: u32,
    before: u64,
}

/// The emulated time since the last reset, finer than its beats: between them
/// it is the system timer's.
#[derive(Default)]
struct Clock {
    beat: Arc<Mutex<Beat>>,
    resets: u32,
    ns: u64,
    system: u64,
}

impl Clock {
    fn beat(&self) -> Beat {
        *self.beat.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Now, when the system timer has that.
    fn now(&mut self, system: u64) -> u64 {
        let beat = self.beat();
        self.resets = self.resets.max(beat.resets);
        // The firmware sets it at times: then only the beats count.
        let more = system.checked_sub(self.system).map(|t| t * ST_NS.0 / ST_NS.1);
        self.ns += more.filter(|ns| *ns < 2_000_000_000).unwrap_or(0);
        self.system = system;
        if beat.resets == self.resets {
            self.ns = self.ns.clamp(beat.ns, beat.ns + 1_000_000);
        }
        self.ns
    }

    /// It has been reset: what it had come to.
    fn restart(&mut self) -> u64 {
        let beat = self.beat();
        let had = if beat.resets > self.resets { beat.before } else { self.ns.max(beat.ns) };
        (self.resets, self.ns, self.system) = (self.resets + 1, 0, 0);
        had.max(self.ns)
    }
}

/// The low-power timer: it counts the slow clock from when the chip got its
/// power, whatever it sleeps or is reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LpTimer {
    ticks: u64,
    since_ns: u64,
}

impl LpTimer {
    fn at(&self, ns: u64, hz: u64) -> u64 {
        self.ticks + (ns.saturating_sub(self.since_ns) as u128 * hz as u128 / 1_000_000_000) as u64
    }

    /// From @ns on its clock is another, or the time starts at @from again.
    fn turn(&mut self, ns: u64, hz: u64, from: u64) {
        *self = LpTimer { ticks: self.at(ns, hz), since_ns: from };
    }
}

// ---- Asleep -----------------------------------------------------------------

/// How the outside is, for a sleeping chip.
#[derive(Clone, Copy, Debug, Default)]
struct Outside {
    ticks: u64,
    levels: u32,
    asking: u32,
    heard: [u32; 2],
    sdio: u32,
}

/// A chip asleep, and what may wake it.
#[derive(Clone, Debug, Default)]
struct Asleep {
    deep: bool,
    /// The PMU's bits of what may.
    by: u32,
    until: u64,
    /// The pins that may, with the kind of interrupt each has.
    pins: Vec<(u8, u32)>,
    /// EXT1's, and the level that each waits for.
    ext1: (u32, u32),
    before: Outside,
    /// Where it was called from.
    back: u32,
    /// What it had in the registers that are held meanwhile.
    held: Vec<(u32, u32)>,
    system: [u32; 4],
}

/// What woke it: the PMU's bits, and which pins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Woken {
    by: u32,
    pins: u32,
    ext1: u32,
}

impl Asleep {
    fn woken(&self, now: &Outside) -> Woken {
        let mut woken = Woken::default();
        let mut now = *now;
        if now.sdio != self.before.sdio && !self.deep {
            now.levels &= !(1 << PIN_SDIO_CMD);
        }
        for &(pin, kind) in &self.pins {
            let (was, is) = (self.before.levels >> pin & 1, now.levels >> pin & 1);
            let hit = match kind {
                1 => was < is,
                2 => was > is,
                3 => was != is,
                4 => is == 0,
                5 => is == 1,
                _ => false,
            };
            woken.pins |= (hit as u32) << pin;
        }
        woken.ext1 = self.ext1.0 & !(now.levels ^ self.ext1.1);
        let mut by = 0;
        by |= if now.ticks >= self.until { BY_TIMER } else { 0 };
        by |= if woken.pins != 0 { BY_PIN } else { 0 };
        by |= if woken.ext1 != 0 { BY_EXT1 } else { 0 };
        if !self.deep {
            by |= if now.asking & ASKING_WIFI != 0 { BY_WIFI | BY_BEACON } else { 0 };
            by |= if now.asking & ASKING_BLUETOOTH != 0 { BY_BLUETOOTH } else { 0 };
            for (n, bit) in BY_UART.into_iter().enumerate() {
                by |= if now.heard[n] > self.before.heard[n] { bit } else { 0 };
            }
        }
        woken.by = by & self.by;
        woken
    }

    /// May anything but the timer wake it?
    fn looks(&self) -> bool {
        self.by & !BY_TIMER != 0
    }
}

/// What the core sees by itself, with the pins at @levels: each of its eight
/// signals comes from a pin, turned round or not, or is always the same.
fn core_sees(levels: u32, selects: &[u32]) -> u32 {
    let one = |select: u32| match select & 0x7F {
        _ if select >> 8 & 1 == 0 => 0,
        pin if pin < PINS as u32 => (levels >> pin ^ select >> 7) & 1,
        // As ESP-IDF has them: 0x40 is always high, 0x60 low.
        0x40 => 1 ^ select >> 7 & 1,
        _ => select >> 7 & 1,
    };
    selects.iter().enumerate().fold(0, |sees, (n, select)| sees | one(*select) << n)
}

/// The pins that may wake a chip, of the registers of some.
fn waking(pins: &[u32]) -> Vec<(u8, u32)> {
    let on = pins.iter().enumerate().filter(|(_, p)| *p >> 10 & 1 == 1);
    on.map(|(n, p)| (n as u8, p >> 7 & 7)).collect()
}

/// Where a beacon or a probe's answer says which channel it is on: a byte of
/// the frame, if it says one.
fn channel_said(frame: &[u8]) -> Option<usize> {
    if !matches!(frame.first()?, 0x80 | 0x50) {
        return None;
    }
    let mut at = 36;
    loop {
        match (*frame.get(at)?, *frame.get(at + 1)? as usize) {
            (3, 1) => return frame.get(at + 2).map(|_| at + 2),
            (_, len) => at += 2 + len,
        }
    }
}

// ---- The chip ---------------------------------------------------------------

struct Chip {
    debugger: Debugger,
    at: HashMap<u32, Why>,
    clock: Clock,
    timer: LpTimer,
    crystal: bool,
    slow_clock: u32,
    ext1: u32,
    cause: u32,
    /// Why it was reset, when esp-emu has it wrong: it came from deep sleep.
    reset: Option<u32>,
    /// On its way into deep sleep.
    falling: Option<Asleep>,
    asleep: Option<Asleep>,
    /// Where the firmware keeps its notes of the link to the P4.
    link: Option<u32>,
    gone: bool,
}

/// The C5's core. Whoever has one may read the chip's registers as it runs.
#[derive(Clone)]
pub struct Core(Arc<Mutex<Chip>>);

/// Was something on its way to the P4, by the firmware's notes of the @link and
/// the descriptor that it @sends? Then, where the P4's interrupt is cleared.
/// Notes of another shape are left alone.
fn lost(link: &[u32], sends: u32) -> Option<u32> {
    let [slc, host] = [link[0], link[1]];
    let sending = link[LINK_STATE] == LINK_SENDING && link[LINK_FIRST] != 0 && link[LINK_FIRST] == sends;
    (slc == SLC && sending).then_some(host + HOST_CLEAR)
}

impl Core {
    /// To a C5 whose esp-emu stands still from its start (`--gdb-halt`), to let
    /// it go; its firmware is that of @elf.
    pub fn attach(gdb: SocketAddr, cosim: &str, elf: &Path) -> io::Result<Core> {
        let fw = std::fs::read(elf).ok().and_then(|elf| Firmware::read(&elf));
        if fw.is_none() {
            eprintln!("kode-emu: {} is no ELF of a C5: this one goes without its sleep", elf.display());
        }
        // esp-emu may still be on its way to listening.
        let end = Instant::now() + LISTENS;
        let mut debugger = loop {
            match Debugger::connect(gdb) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                other => break other?,
            }
        };
        let rom = debugger.read(&ROM_IS.map(|(at, _)| (at, 1)))?;
        let known = rom.iter().zip(ROM_IS).all(|(is, (_, word))| is[0] == word);
        let at = fw.filter(|_| known).map(|fw| places(&fw)).unwrap_or_default();
        debugger.stop_at(at.keys().copied())?;
        let mut first = Batch::default();
        if !at.is_empty() {
            first.over(START);
        }
        debugger.run(&first)?;
        debugger.go()?;
        let fd = debugger.fd();
        let beat = Arc::new(Mutex::new(Beat::default()));
        let clock = Clock { beat: beat.clone(), ..Default::default() };
        let core = Core(Arc::new(Mutex::new(Chip {
            debugger,
            at,
            clock,
            timer: LpTimer::default(),
            crystal: false,
            slow_clock: 0,
            ext1: 0,
            cause: 0,
            reset: None,
            falling: None,
            asleep: None,
            link: None,
            gone: false,
        })));
        let mut client = Client::connect(cosim, Duration::from_secs(10))?;
        std::thread::Builder::new().name("c5 clock".into()).spawn(move || {
            if client.send(&register("kodedot-c5", &[])).is_err() {
                return;
            }
            while let Ok(Some(m)) = client.next_message() {
                let mut beat = beat.lock().unwrap_or_else(PoisonError::into_inner);
                if matches!(m.payload, Payload::ChipReset { .. }) {
                    *beat = Beat { ns: 0, resets: beat.resets + 1, before: beat.ns };
                } else {
                    beat.ns = m.sim_time_ns;
                }
            }
        })?;
        let runs = core.clone();
        std::thread::Builder::new().name("c5".into()).spawn(move || runs.serve(fd))?;
        Ok(core)
    }

    fn chip(&self) -> MutexGuard<'_, Chip> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The 32-bit registers at @addresses, all at one instant.
    pub fn read<const N: usize>(&self, addresses: [u32; N]) -> io::Result<[u32; N]> {
        let mut chip = self.chip();
        if chip.gone {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let why = chip.debugger.stop()?;
        let said = chip.debugger.read(&addresses.map(|at| (at, 1)));
        chip.stopped(why)?;
        said.map(|words| std::array::from_fn(|i| words[i][0]))
    }

    /// The P4 has started again, and esp-emu has thrown away what the firmware
    /// was sending it, without a word: the firmware would wait for that to
    /// end, and nothing would ever go to the P4 again. So it hears that it went.
    pub fn p4_is_back(&self) -> io::Result<()> {
        let mut chip = self.chip();
        let Some(link) = chip.link.filter(|_| !chip.gone) else { return Ok(()) };
        let why = chip.debugger.stop()?;
        let read = chip.debugger.read(&[(link, LINK_WORDS), (SLC_RAW, 1), (SLC_SENDS, 1)])?;
        if let Some(clear) = lost(&read[0], read[2][0]) {
            let mut batch = Batch::default();
            // Nor is there a new packet for the P4 to read.
            batch.write(clear, &[NEW_PACKET]).write(SLC_RAW, &[read[1][0] | SENT]);
            chip.debugger.run(&batch)?;
        }
        chip.stopped(why)
    }

    fn serve(&self, fd: i32) {
        loop {
            let mut heard = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one pollfd, for as long as the call.
            unsafe { libc::poll(&mut heard, 1, -1) };
            let mut chip = self.chip();
            if chip.turn().is_err() {
                chip.gone = true;
            }
            if chip.gone {
                return;
            }
        }
    }
}

impl Chip {
    fn hz(&self) -> u64 {
        if self.slow_clock & 3 == FROM_CRYSTAL {
            CRYSTAL_HZ
        } else {
            RC_SLOW_HZ
        }
    }

    /// What it has to say, if anything.
    fn turn(&mut self) -> io::Result<()> {
        match self.debugger.stopped()? {
            Some(why) => self.stopped(why),
            None => Ok(()),
        }
    }

    /// It sleeps on, until it is time to look at it.
    fn wait(&self, asleep: &Asleep, now: u64, batch: &mut Batch) {
        let mut us = if asleep.looks() { LOOK_US } else { LONGEST_US };
        if asleep.by & BY_TIMER != 0 {
            let left = asleep.until.saturating_sub(now).saturating_mul(1_000_000);
            us = us.min(left.div_ceil(self.hz())).max(1);
        }
        batch.reg(10, us as u32).reg(1, WAITED).pc(DELAY);
    }

    /// Asleep: does it wake?
    fn waited(&mut self, batch: &mut Batch) -> io::Result<()> {
        let Some(mut asleep) = self.asleep.take() else {
            return Err(io::Error::other("it is not asleep"));
        };
        let ticks = self.ticks()?;
        let outside = Outside { ticks, ..self.outside()? };
        let woken = asleep.woken(&outside);
        asleep.before.levels = outside.levels;
        if woken.by != 0 {
            self.wake(asleep, woken, batch);
        } else {
            self.wait(&asleep, ticks, batch);
            self.asleep = Some(asleep);
        }
        Ok(())
    }

    fn outside(&mut self) -> io::Result<Outside> {
        let read = self.debugger.read(&[(GPIO_IN, 1), (ASKING, 1), (UARTS[0], 1), (UARTS[1], 1), (SDIO_ASKED, 1)])?;
        Ok(Outside {
            ticks: 0,
            levels: read[0][0],
            asking: read[1][0],
            heard: [read[2][0] & 0xFF, read[3][0] & 0xFF],
            sdio: read[4][0],
        })
    }

    /// It stands still: do what there is to do there, and let it go.
    fn stopped(&mut self, why: Stopped) -> io::Result<()> {
        match why {
            Stopped::Asked => return self.debugger.go(),
            Stopped::Crashed => {
                self.debugger.leave();
                self.gone = true;
                return Ok(());
            }
            Stopped::There => {}
        }
        let mut regs = self.debugger.regs()?;
        // A breakpoint of the firmware's own.
        if !self.at.contains_key(&regs.pc()) {
            self.debugger.leave();
            self.gone = true;
            return Ok(());
        }
        // Where that takes it may be another: it would go through that one.
        while let Some(why) = self.at.get(&regs.pc()).copied() {
            let mut batch = Batch::default();
            self.serve_at(why, &regs, &mut batch)?;
            self.debugger.run(&batch)?;
            regs = self.debugger.regs()?;
        }
        self.debugger.go()
    }

    fn serve_at(&mut self, why: Why, regs: &Regs, batch: &mut Batch) -> io::Result<()> {
        let (pc, back, a0) = (regs.pc(), regs.0[1], regs.0[10]);
        match why {
            Why::Starts => return self.starts(batch),
            Why::Sleeps => return self.sleeps(regs, batch),
            Why::Waited => return self.waited(batch),
            Why::ReadsTime => {
                let ticks = self.ticks()?;
                batch.write(LP_TIMER_READ, &[ticks as u32, (ticks >> 32) as u32 & 0xFFFF]).over(pc);
            }
            Why::Reads(_, _, RESET_CAUSE) if self.reset.is_none() => drop(batch.over(pc)),
            Why::Reads(reg, len, of) => {
                let has = match of {
                    WAKE_CAUSE => self.cause,
                    SLOW_CLOCK => self.slow_clock,
                    EXT1 => self.ext1,
                    _ => self.reset.unwrap_or(0),
                };
                batch.reg(reg as usize, has).pc(pc + len);
            }
            Why::Writes(reg, len, of) => {
                let to = if reg == 0 { 0 } else { regs.0[reg as usize] };
                match of {
                    SLOW_CLOCK => {
                        self.ticks()?;
                        self.timer.turn(self.clock.ns, self.hz(), self.clock.ns);
                        self.slow_clock = to;
                    }
                    // Which woke it stays until it is told to forget it.
                    EXT1 => {
                        let kept = if to >> 14 & 1 == 1 { 0 } else { self.ext1 & 0xFF };
                        self.ext1 = to & !(0xFF | 1 << 14) | kept;
                    }
                    _ => {}
                }
                batch.pc(pc + len);
            }
            Why::ReadsPins(reg) => {
                let read = self.debugger.read(&[(GPIO_IN, 1), (CORE_IN_SELECTS, 8)])?;
                if reg != 0 {
                    batch.reg(reg as usize, core_sees(read[0][0], &read[1]));
                }
                batch.pc(pc + 4);
            }
            Why::Calibrates => {
                let crystal = a0 == CAL_CRYSTAL || a0 == CAL_SLOW && self.slow_clock & 3 == FROM_CRYSTAL;
                if crystal {
                    batch.reg(10, if self.crystal { CRYSTAL_PERIOD } else { 0 }).pc(back);
                } else {
                    batch.over(pc);
                }
            }
            Why::CrystalOn => {
                self.crystal = a0 & 1 == 1;
                batch.over(pc);
            }
            Why::Beacon { chm } => {
                if let Ok(Some(at)) = self.beacon(chm, regs.0[11]) {
                    batch.byte(at, CHANNEL_5G);
                }
                batch.over(pc);
            }
            Why::Link => {
                self.link = Some(a0);
                batch.over(pc);
            }
        }
        Ok(())
    }

    /// The low-power timer, now, with the chip standing still.
    fn ticks(&mut self) -> io::Result<u64> {
        let mut latch = Batch::default();
        latch.write(ST_LATCH, &[1 << 30]);
        self.debugger.run(&latch)?;
        let read = self.debugger.read(&[(ST_VALUES, 2)])?;
        let now = self.clock.now((read[0][0] as u64) << 32 | read[0][1] as u64);
        Ok(self.timer.at(now, self.hz()))
    }

    /// esp-emu's network is heard on every channel, and says it is on its own,
    /// so the Wi-Fi library takes it only there. On one of 5 GHz it is told
    /// that it is on that one: where in the memory that is said.
    fn beacon(&mut self, chm: u32, packet: u32) -> io::Result<Option<u32>> {
        let at = self.debugger.read(&[(chm, 1), (packet + PACKET_FRAME, 1)])?;
        let (channel, frame) = (at[0][0] + CHM_CHANNEL, at[1][0]);
        let read = self.debugger.read(&[(channel & !3, 1), (frame, 64)])?;
        if read[0][0].to_le_bytes()[channel as usize & 3] != CHANNEL_5G {
            return Ok(None);
        }
        let bytes: Vec<u8> = read[1].iter().flat_map(|w| w.to_le_bytes()).collect();
        Ok(channel_said(&bytes).map(|n| frame + n as u32))
    }

    /// The chip starts, from a reset of any kind.
    fn starts(&mut self, batch: &mut Batch) -> io::Result<()> {
        let hz = self.hz();
        let had = self.clock.restart();
        self.timer.turn(had, hz, 0);
        (self.asleep, self.reset, self.link) = (None, None, None);
        if self.debugger.read(&[(RESET_CAUSE, 1)])?[0][0] & 0x1F == POWERED_ON {
            self.timer = LpTimer::default();
            (self.crystal, self.slow_clock, self.ext1, self.cause) = (false, 0, 0, 0);
        }
        if let Some(mut asleep) = self.falling.take() {
            self.hold(&mut asleep, batch)?;
            self.asleep = Some(asleep);
            return Ok(());
        }
        batch.pc(START_TO);
        Ok(())
    }

    /// The firmware puts it to sleep.
    fn sleeps(&mut self, regs: &Regs, batch: &mut Batch) -> io::Result<()> {
        let [by, refuses, _, deep] = std::array::from_fn(|i| regs.0[10 + i]);
        let deep = deep & 0xFF != 0;
        let ticks = self.ticks()?;
        let read = self.debugger.read(&[(LP_TIMER_TARGET, 2), (GPIO_PINS, PINS), (LP_GPIO_PINS, LP_PINS)])?;
        let before = Outside { ticks, ..self.outside()? };
        let may = |bit, pins| if by & bit != 0 { pins } else { Default::default() };
        let mut asleep = Asleep {
            deep,
            by,
            until: (read[0][1] as u64 & 0xFFFF) << 32 | read[0][0] as u64,
            pins: may(BY_PIN, waking(&read[if deep { 2 } else { 1 }])),
            ext1: if by & BY_EXT1 != 0 { (self.ext1 >> 15 & 0xFF, self.ext1 >> 23 & 0xFF) } else { (0, 0) },
            before,
            back: regs.0[1],
            ..Default::default()
        };
        let woken = asleep.woken(&before);
        if woken.by & refuses != 0 {
            batch.reg(10, 1).pc(asleep.back);
        } else if deep {
            self.falling = Some(asleep);
            batch.pc(SOFTWARE_RESET);
        } else {
            self.hold(&mut asleep, batch)?;
            self.asleep = Some(asleep);
        }
        Ok(())
    }

    /// Its timers and watchdogs stand still, and the core waits.
    fn hold(&mut self, asleep: &mut Asleep, batch: &mut Batch) -> io::Result<()> {
        let mut latch = Batch::default();
        latch.write(ST_LATCH, &[1 << 30, 1 << 30]);
        self.debugger.run(&latch)?;
        let [a, b] = TIMER_GROUPS;
        let held = [a, a + TG_WDT[0], b, b + TG_WDT[0], LP_WDT, ST_CONF];
        let mut places: Vec<(u32, usize)> = held.iter().map(|at| (*at, 1)).collect();
        places.push((ST_VALUES, 4));
        let read = self.debugger.read(&places)?;
        asleep.held = held.iter().zip(&read).map(|(at, v)| (*at, v[0])).collect();
        asleep.system.copy_from_slice(&read[held.len()]);
        for (at, had) in &asleep.held {
            let off = match *at {
                ST_CONF => had & !ST_ALARMS,
                // Only if it was told to stand still too.
                LP_WDT if !asleep.deep && had & LP_WDT_HELD == 0 => continue,
                LP_WDT => had & !(EN | LP_WDT_BOOT),
                at if at == a || at == b => had & !EN,
                _ => had & !(EN | TG_WDT_BOOT),
            };
            set(batch, *at, off);
        }
        if asleep.deep {
            // The reset took this too.
            batch.write(DELAY_CYCLES, &[48]);
        }
        self.wait(asleep, asleep.before.ticks, batch);
        Ok(())
    }

    /// It wakes, by that.
    fn wake(&mut self, asleep: Asleep, woken: Woken, batch: &mut Batch) {
        self.cause = woken.by;
        if woken.by & BY_EXT1 != 0 {
            self.ext1 |= woken.ext1 & 0xFF;
        }
        // The system timer did not run: in deep sleep it was not even there.
        let system = if asleep.deep { [0; 4] } else { asleep.system };
        batch.write(ST_LOADS, &system).write(ST_LOAD, &[1, 1]);
        self.clock.system = (system[0] as u64) << 32 | system[1] as u64;
        for (at, had) in &asleep.held {
            set(batch, *at, *had);
        }
        if asleep.deep {
            self.reset = Some(FROM_DEEP_SLEEP);
            if woken.by & BY_PIN != 0 {
                batch.write(LP_GPIO_STATUS, &[woken.pins]);
            }
            batch.pc(START_TO);
        } else {
            batch.reg(10, 0).pc(asleep.back);
        }
    }
}

/// Write one of the registers that are held, past its lock if it has one; a
/// watchdog is fed too, as it has not counted.
fn set(batch: &mut Batch, at: u32, to: u32) {
    match at {
        LP_WDT => drop(batch.write(LP_WDT_LOCK, &[UNLOCK]).write(at, &[to]).write(LP_WDT_LOCK, &[0])),
        at if at & 0xFFF == TG_WDT[0] => {
            let group = at & !0xFFF;
            batch.write(group + TG_WDT[2], &[UNLOCK]).write(at, &[to]);
            batch.write(group + TG_WDT[1], &[1]).write(group + TG_WDT[2], &[0]);
        }
        at => drop(batch.write(at, &[to])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIGH: u32 = u32::MAX;

    #[test]
    fn the_low_power_timer_counts_on_whatever_clock_it_has() {
        let mut t = LpTimer::default();
        assert_eq!(t.at(1_000_000_000, RC_SLOW_HZ), 136_000);
        // To the crystal after a second, and then a reset two seconds later.
        t.turn(1_000_000_000, RC_SLOW_HZ, 1_000_000_000);
        assert_eq!(t.at(3_000_000_000, CRYSTAL_HZ), 136_000 + 65_536);
        t.turn(3_000_000_000, CRYSTAL_HZ, 0);
        assert_eq!(t.at(0, CRYSTAL_HZ), 136_000 + 65_536);
        assert_eq!(CRYSTAL_PERIOD, 16_000_000);
    }

    #[test]
    fn the_time_is_the_system_timers_between_two_beats() {
        let mut c = Clock::default();
        let beat = |ns, resets| Beat { ns, resets, before: 9_000_000 };
        *c.beat.lock().unwrap() = beat(5_000_000, 0);
        assert_eq!(c.now(80_000 + 8_000), 5_500_000);
        // The firmware puts it back: the beats go on.
        assert_eq!(c.now(0), 5_500_000);
        *c.beat.lock().unwrap() = beat(7_000_000, 0);
        assert_eq!(c.now(0), 7_000_000);
        // A reset that is heard before its beats, and one heard after.
        assert_eq!(c.restart(), 7_000_000);
        assert_eq!(c.now(1_600), 100_000);
        *c.beat.lock().unwrap() = beat(0, 1);
        assert_eq!(c.now(3_200), 200_000);
        *c.beat.lock().unwrap() = beat(0, 2);
        assert_eq!(c.restart(), 9_000_000);
    }

    #[test]
    fn it_wakes_by_what_it_was_told_and_nothing_else() {
        let now = Outside { ticks: 100, levels: HIGH, ..Default::default() };
        let timer = Asleep { by: BY_TIMER, until: 200, before: now, ..Default::default() };
        assert_eq!(timer.woken(&now), Woken::default());
        assert_eq!(timer.woken(&Outside { ticks: 200, ..now }).by, BY_TIMER);
        let wifi = Outside { asking: 1, heard: [3, 0], ..now };
        assert_eq!(timer.woken(&wifi).by, 0, "it was not told to wake by the Wi-Fi");
        let all = Asleep { by: BY_WIFI | BY_UART[0] | BY_UART[1], ..timer.clone() };
        assert_eq!(all.woken(&wifi).by, BY_WIFI | BY_UART[0]);
        assert_eq!(Asleep { deep: true, ..all }.woken(&wifi).by, 0, "in deep sleep neither is there");
    }

    #[test]
    fn a_pin_wakes_it_by_its_level_or_its_edge() {
        let before = Outside { levels: 0b0100, ..Default::default() };
        // As the registers have them: a wake's enable, and the kind of interrupt.
        let reg = |kind: u32| 1 << 10 | kind << 7;
        assert_eq!(waking(&[0, reg(4), 5 << 7, reg(5)]), [(1, 4), (3, 5)]);
        let by =
            |kind, pin| Asleep { by: BY_PIN, until: u64::MAX, pins: vec![(pin, kind)], before, ..Default::default() };
        let is = |levels| Outside { levels, ..Default::default() };
        assert_eq!(by(4, 2).woken(&is(0b0100)).by, 0);
        assert_eq!(by(4, 2).woken(&is(0)), Woken { by: BY_PIN, pins: 0b100, ext1: 0 });
        assert_eq!(by(5, 3).woken(&is(0b1000)).pins, 0b1000);
        assert_eq!(by(1, 2).woken(&is(0b0100)).by, 0, "it was high already");
        assert_eq!(by(2, 2).woken(&is(0)).by, BY_PIN);
        assert_eq!(by(3, 3).woken(&is(0b1000)).by, BY_PIN);
        let ext1 = Asleep { by: BY_EXT1, until: u64::MAX, ext1: (0b11, 0b01), before, ..Default::default() };
        assert_eq!(ext1.woken(&is(0b10)).by, 0);
        assert_eq!(ext1.woken(&is(0b11)), Woken { by: BY_EXT1, pins: 0, ext1: 0b01 });
        assert_eq!(ext1.woken(&is(0b00)).ext1, 0b10);
    }

    #[test]
    fn the_p4_wakes_it_by_the_links_command_line() {
        let before = Outside { levels: HIGH, sdio: 1, ..Default::default() };
        let asleep = Asleep { by: BY_PIN, pins: vec![(10, 4)], before, ..Default::default() };
        assert_eq!(asleep.woken(&before).by, 0);
        assert_eq!(asleep.woken(&Outside { sdio: 0x81, ..before }), Woken { by: BY_PIN, pins: 1 << 10, ext1: 0 });
    }

    #[test]
    fn the_core_sees_the_pins_it_is_given() {
        let from = |pin: u32, round: u32| 1 << 8 | round << 7 | pin;
        assert_eq!(core_sees(0b1010, &[from(0, 0), from(1, 0), from(2, 1), from(3, 1)]), 0b0110);
        assert_eq!(core_sees(HIGH, &[3, from(0x40, 0), from(0x40, 1)]), 0b010, "the first is not from the matrix");
    }

    #[test]
    fn what_was_on_its_way_to_the_p4_is_known() {
        let mut link = [0u32; LINK_WORDS];
        (link[0], link[1], link[LINK_STATE], link[LINK_FIRST]) = (SLC, 0x6001_5000, LINK_SENDING, 0x4085_D664);
        assert_eq!(lost(&link, 0x4085_D664), Some(0x6001_50D4));
        assert_eq!(lost(&link, 0x4085_D678), None, "not what the chip is sending");
        link[LINK_STATE] = 2;
        assert_eq!(lost(&link, 0x4085_D664), None, "nothing on its way");
        (link[LINK_STATE], link[0]) = (LINK_SENDING, 0);
        assert_eq!(lost(&link, 0x4085_D664), None, "notes of another shape");
    }

    #[test]
    fn a_beacon_says_its_channel() {
        let mut frame = vec![0x80, 0];
        frame.resize(36, 0);
        frame.extend([0, 8]);
        frame.extend(b"kode-emu");
        frame.extend([1, 4, 0x82, 0x84, 0x8b, 0x96, 3, 1, 1, 5, 4, 0, 1, 0, 0]);
        assert_eq!(channel_said(&frame), Some(54));
        assert_eq!(channel_said(&frame[..54]), None, "cut");
        frame[0] = 0x40;
        assert_eq!(channel_said(&frame), None, "a question, not an answer");
        assert_eq!(channel_said(&[]), None);
    }
}

#[cfg(test)]
mod bench {
    //! A C5 alone, on a firmware of one's own: `C5_APP=folder C5_SECS=8 cargo test
    //! c5core::bench -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn run() {
        let dir = std::path::PathBuf::from(std::env::var("C5_APP").unwrap());
        let secs = std::env::var("C5_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
        let elf = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "elf"));
        let port = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (gdb, cosim) = (port(), port());
        let elf = elf.unwrap();
        let mut emu = std::process::Command::new(std::env::var("ESP_EMU").unwrap())
            .args([
                "--chip",
                "esp32c5",
                "--gdb-halt",
                "--gdb",
                &gdb.port().to_string(),
                "--cosim-tcp",
                &cosim.to_string(),
            ])
            .args(["--wifi-ssid", "kode-emu", "--wifi-password", "", "--net", "user,net=192.168.4.0/24"])
            .arg("--firmware")
            .arg(dir.join("merged-binary.bin"))
            .arg("--elf")
            .arg(&elf)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let core = loop {
            match super::Core::attach(gdb, &cosim.to_string(), &elf) {
                Ok(c) => break c,
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                Err(e) => panic!("{e}"),
            }
        };
        // The outside: IO1 and IO3 go low, and IO2 high, for 100 ms in each second.
        let mut pins = cosim::Client::connect(&cosim.to_string(), std::time::Duration::from_secs(5)).unwrap();
        pins.send(&cosim::register("bench", &[cosim::Claim::Gpio { drive: 0b1110, watch: 0, edge: 0, pwm: 0 }]))
            .unwrap();
        while !matches!(pins.next_message().unwrap().unwrap().payload, cosim::Payload::Registered { .. }) {}
        for _ in 0..secs {
            for (idle, ms) in [(true, 900), (false, 100)] {
                for pin in 1..=3 {
                    pins.send(&cosim::gpio_drive(0, pin, idle ^ (pin == 2))).unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            let _ = std::io::Write::write_all(&mut emu.stdin.as_ref().unwrap(), b"xxxx");
        }
        let chip = core.chip();
        println!("\n-- gone {} ns {} cause {:x} asleep {:?}", chip.gone, chip.clock.beat().ns, chip.cause, chip.asleep);
        drop(chip);
        emu.kill().unwrap();
        emu.wait().unwrap();
    }
}
