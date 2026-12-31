//! The charger, BQ25896 (Texas Instruments), as its data sheet has it (SLUSC76C):
//! every register and mode, whoever writes them, and not only what kode-sdk's
//! kdrv_bq25896 does with it.
//!
//! It charges the cell (trickle, precharge, constant current, constant
//! voltage, done, and again), shares the cable between the cell and the
//! board, makes 5 V from the cell for J3, measures, and opens the switch
//! between the battery and the board (the BATFET), which turns the board off.
//!
//! Its pins are what the board sets ([`Pins`]) and what it drives
//! ([`Outputs`]), so another board can wire it in its own way. How the Kode
//! Dot does: the cable's presence holds the OTG pin low, so there is no 5 V
//! from the cell with it in; 590 ohm on ILIM; the pack's thermistor on TS; the
//! bottom button on QON; CE always low, so it may charge; and INT, STAT and PG
//! go nowhere. PSEL is always low too, so whatever is plugged in is an adapter
//! of 3.25 A to it, a computer too, and ILIM is what limits it. J3's 5 V hang
//! from the cable before it: they do not go through it nor count for its limit.
//! The magnetic connector's are its VBUS too, with nothing between them, so a
//! dock's charge it and its own come out there. The cable gives 5 V whatever is
//! taken.
//!
//! Where the data sheet does not say, or says two things:
//! - EN_ILIM comes up at 1, and REG14 as 06h, as read on real chips; the
//!   data sheet's heads of those registers have 08h and 02h.
//! - A conversion takes the longest of its range (8 ms to 1 s).
//! - What its converter loses is Figures 1 to 3, read by eye, at 5 V and 3.8 V.
//! - In high impedance VBUS_STAT and PG_STAT stay, and nothing else charges.
//! - The charge is done after 250 ms under ITERM.
//! - Its two pulse trains to the adapter (PUMPX), its search for the input's
//!   limit (ICO) and FORCE_DPDM end at once, and find the same as before.
//! - INT's pulses for a new cable (it is good, what it is, its voltage's
//!   limit) are one, once it has looked at it.
//! - REG0C cannot be read together with others: here it is given and not
//!   cleared, and it is told.
//!
//! Not in it: its own temperature, so no thermal regulation (120 C) nor
//! shutdown (160 C). How hot it gets is up to the board, its copper and its
//! case, and the data sheet only has it for Texas's own test board.

use crate::cell::{ts_percent, BOARD_MA, CHARGES_C, GIVES_C, MOST_IN_MA, MOST_OUT_MA, PEAK_OUT_MA, R_CHARGER};
use crate::{Chip, Ctx, Event};

const COUNT: usize = 0x15;
const DEFAULTS: [u8; COUNT] =
    [0x48, 0x06, 0x11, 0x1A, 0x20, 0x13, 0x5E, 0x9D, 0x03, 0x44, 0x73, 0, 0, 0x12, 0, 0, 0, 0, 0, 0, 0x06];
/// The bits that the watchdog leaves as they are.
const KEPT: [u8; COUNT] = [0x3F, 0x1F, 0x11, 0x0E, 0, 0, 0, 0, 0, 0x2C, 0x28, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0xFF];
/// The bits that go back to 0 by themselves at once.
const PULSES: [u8; COUNT] = [0, 0, 0x02, 0x40, 0, 0, 0, 0, 0, 0x83, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80];

const FAULTS: usize = 0x0C;
/// What it gives of what it takes, against the mA that it gives: from the
/// cable (Figures 2 and 1), and the 5 V from the cell (Figure 3).
const BUCK: [(f64, f64); 9] = [
    (125.0, 0.855),
    (220.0, 0.882),
    (320.0, 0.903),
    (530.0, 0.928),
    (730.0, 0.937),
    (1130.0, 0.942),
    (1500.0, 0.937),
    (2000.0, 0.928),
    (3000.0, 0.910),
];
const BOOST: [(f64, f64); 7] =
    [(40.0, 0.85), (130.0, 0.912), (320.0, 0.92), (440.0, 0.938), (630.0, 0.94), (1250.0, 0.928), (2000.0, 0.906)];
const VBUS_MV: f64 = 5000.0;
/// VBUS_STAT and IINLIM by PSEL: low, an adapter of 3.25 A; high, a USB host, 500 mA.
const ADAPTER: (u8, u8) = (2, 0x3F);
const USB_HOST: (u8, u8) = (1, 0x08);
/// ILIM's mA by its ohms, and its voltage at that current.
const KILIM: f64 = 355_000.0;
const ILIM_MV: f64 = 800.0;
const INT_US: u64 = 256;
/// STAT blinks at 1 Hz.
const BLINK_US: u64 = 500_000;
/// From the cable in to a good input: REGN, the poor source's test and PSEL.
const DETECTS_US: u64 = 250_000;
const CONVERTS_US: u64 = 1_000_000;
const BOOSTS_US: u64 = 30_000;
/// Off this long after too much current (hiccup).
const HICCUP_US: u64 = 30_000;
const SHIP_DELAY_US: u64 = 10_000_000;
const DONE_US: u64 = 250_000;
/// The bottom button held this long closes the BATFET again...
const QON_WAKES_US: u64 = 1_000_000;
/// ...and this long, with it closed, takes the battery away for a moment.
const QON_RESET_US: u64 = 16_000_000;
const HOUR_US: f64 = 3.6e9;
/// Out of the cell over this, the BATFET opens and stays so (IBATFET_OCP).
const BATFET_MOST_MA: f64 = 9000.0;
const LOAD_TEST_MA: f64 = 15.0;
const BOOST_LIM_MA: [f64; 8] = [500.0, 750.0, 1200.0, 1400.0, 1650.0, 1875.0, 2150.0, 2150.0];

const WD_FAULT: u8 = 0x80;
const BOOST_FAULT: u8 = 0x40;
const TIMER_FAULT: u8 = 0x30;
const BAT_FAULT: u8 = 0x08;
const COLD: u8 = 5;
const HOT: u8 = 6;

const EXPIRED: &str = "its watchdog ran out, and it went back to charging as when it is new (2048 mA, 4.208 V): an app that writes to it stops the watchdog (register 7, bits 5:4 at 0) or writes bit 6 of register 3 in time";
const OVER: &str = "it is asked to charge over 4.208 V: the Kode Dot's cell is one of 4.2 V";
const CABLE: &str = "it is asked for 5 V from the battery (OTG_CONFIG) with the USB cable in: the Kode Dot holds its OTG pin low then, and it does nothing";
const FAST: &str = "it charges the cell at over 1 A, which is the most that its maker gives for it";
const HARD: &str =
    "it takes over 2 A from the cell, which is the most that its maker gives for it to give all the time";
const PEAK: &str = "it takes over 3 A from the cell, which is more than its maker gives for it even in peaks";
const OVERFULL: &str =
    "it charged the cell to 4.28 V, and the battery's own protection stopped it: the Kode Dot's cell is one of 4.2 V";
const SHORTED: &str = "over 9 A were taken from the cell, and it cut the battery off: it stays so until the USB cable goes in or the bottom button is pressed";
const WEATHER: &str = "it charges the cell under 10 C or over 45 C: its maker has it charged between them";
const EXTREME: &str = "it takes current from the cell under -10 C or over 55 C: its maker has it used between them";
const BURST: &str = "register 0x0C is read together with others, and its data sheet does not allow it: read it alone";
const RESERVED: &str = "BOOST_LIM (register 0x0A) is 7, which its data sheet reserves";

#[derive(Clone, Copy, PartialEq)]
enum Charge {
    Idle,
    /// Since when the current is under ITERM.
    Going(Option<u64>),
    Done,
}

/// What the board puts on its pins. As it comes, the Kode Dot's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pins {
    /// Low, what is plugged in is an adapter; high, a USB host.
    pub psel: bool,
    /// Low, it may charge.
    pub ce: bool,
    /// High, it may make 5 V from the cell.
    pub otg: bool,
    /// From ILIM to ground: 0, only the register limits; none, it takes nothing.
    pub ilim_ohms: Option<f64>,
    /// TS, as a percentage of REGN.
    pub ts: f64,
}

impl Default for Pins {
    fn default() -> Self {
        // R58 on ILIM. The cable is in, and the cell at 25 C.
        Pins { psel: false, ce: false, otg: false, ilim_ohms: Some(590.0), ts: ts_percent(25.0) }
    }
}

/// What it puts on its own; the first three are open drain, and true is high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outputs {
    /// Low for 256 us when something happens.
    pub int: bool,
    /// Low as it charges, blinking when it had to stop.
    pub stat: bool,
    /// Low with a good input.
    pub pg: bool,
    /// ILIM's voltage, which goes with the current that it takes from the cable.
    pub ilim_mv: f64,
    /// REGN, the supply of TS's divider, is on.
    pub regn: bool,
}

/// How the power goes at a moment.
struct Flow {
    cell_ma: f64,
    charges: bool,
    /// The input's current is at its limit; its voltage is.
    idpm: bool,
    vdpm: bool,
    /// What it takes from the cable.
    in_ma: f64,
}

fn efficiency(curve: &[(f64, f64)], ma: f64) -> f64 {
    let i = curve.partition_point(|&(at, _)| at < ma).clamp(1, curve.len() - 1);
    let ((from, low), (to, high)) = (curve[i - 1], curve[i]);
    low + ((ma - from) / (to - from)).clamp(0.0, 1.0) * (high - low)
}

pub struct Bq25896 {
    pins: Pins,
    reg: [u8; COUNT],
    /// With a cable in, when its input is good.
    good_at: Option<u64>,
    /// The input is good.
    good: bool,
    /// VBUS_STAT as it was found.
    found: u8,
    /// Since when its watchdog counts, once something has been written to it.
    host: Option<u64>,
    /// REG0C's faults since it was read.
    latched: u8,
    converts: Option<u64>,
    charge: Charge,
    /// How long it has charged, by its safety timer.
    timer_us: f64,
    /// The cell is over 104 % of VREG.
    over: bool,
    boost_at: Option<u64>,
    boosting: bool,
    /// The cell was too low for the 5 V.
    low: bool,
    /// Too much was taken from the 5 V: off until then.
    rests_until: u64,
    /// When the BATFET opens.
    opens_at: Option<u64>,
    off: bool,
    qon_since: Option<u64>,
    ntc: u8,
    /// INT is low until then.
    int_until: u64,
    /// The faults last seen, and whether one has been told by INT, which then
    /// tells no other until REG0C is read with none left.
    seen: u8,
    told: bool,
    said: Vec<&'static str>,
}

impl Default for Bq25896 {
    fn default() -> Self {
        Bq25896 {
            pins: Pins::default(),
            reg: DEFAULTS,
            good_at: Some(0),
            good: false,
            found: 0,
            host: None,
            latched: 0,
            converts: None,
            charge: Charge::Idle,
            timer_us: 0.0,
            over: false,
            boost_at: None,
            boosting: false,
            low: false,
            rests_until: 0,
            opens_at: None,
            off: false,
            qon_since: None,
            ntc: 0,
            int_until: 0,
            seen: WD_FAULT,
            told: false,
            said: vec![],
        }
    }
}

impl Bq25896 {
    fn on(&self, reg: usize, bit: u8) -> bool {
        self.reg[reg] & (1 << bit) != 0
    }

    /// `width` bits of a register, from bit `low` on, in their steps.
    fn value(&self, reg: usize, low: u8, width: u8, from: f64, step: f64) -> f64 {
        from + ((self.reg[reg] >> low) & ((1 << width) - 1)) as f64 * step
    }

    /// The board changes what is on its pins.
    pub(crate) fn wire(&mut self, ctx: &mut Ctx, pins: Pins) {
        self.pins = pins;
        self.settle(ctx);
    }

    pub(crate) fn pins(&self) -> Pins {
        self.pins
    }

    pub(crate) fn outputs(&self, ctx: &Ctx) -> Outputs {
        let f = self.flow(ctx);
        let now = ctx.cell.clock_us;
        let stopped = self.may_charge(ctx) && self.held() || self.asks_boost() && self.ntc != 0;
        let stat = if self.on(0x07, 6) {
            true
        } else if stopped {
            now / BLINK_US % 2 == 1
        } else {
            !f.charges
        };
        let ilim_mv = match self.pins.ilim_ohms {
            _ if !self.on(0x00, 6) || !self.fed() => 0.0,
            Some(ohms) => (f.in_ma * ohms / KILIM * ILIM_MV).min(ILIM_MV),
            None => ILIM_MV,
        };
        let regn = self.fed() || self.boosting || self.converts.is_some();
        Outputs { int: now >= self.int_until, stat, pg: !self.good, ilim_mv, regn }
    }

    fn pulse(&mut self, ctx: &Ctx) {
        self.int_until = ctx.cell.clock_us + INT_US;
    }

    /// 5 V from the cell are asked for: by the register, the pin, and no cable.
    fn asks_boost(&self) -> bool {
        self.on(0x03, 5) && self.pins.otg && self.good_at.is_none()
    }

    /// Does it make 5 V from the cell, for J3?
    pub fn boosts(&self) -> bool {
        self.boosting
    }

    /// It is charging the cell.
    pub fn charges(&self, ctx: &Ctx) -> bool {
        self.flow(ctx).charges
    }

    /// All that is taken from the cable.
    pub fn usb_ma(&self, ctx: &Ctx) -> f64 {
        if self.good_at.is_none() {
            return 0.0;
        }
        self.flow(ctx).in_ma + ctx.five_volts_ma
    }

    /// It takes current from the cable.
    fn fed(&self) -> bool {
        self.good && !self.on(0x00, 7)
    }

    /// The input's limit: the lower of the register's and the ILIM pin's.
    fn limit_ma(&self) -> f64 {
        let set = self.value(0x00, 0, 6, 100.0, 50.0);
        if self.on(0x00, 6) {
            set.min(self.pins.ilim_ohms.map_or(0.0, |ohms| KILIM / ohms))
        } else {
            set
        }
    }

    /// REG0D as it reads: relative to the cable's voltage, or as written.
    fn vindpm(&self) -> u8 {
        let mv = if self.on(0x0D, 7) {
            self.value(0x0D, 0, 7, 2600.0, 100.0)
        } else if self.good {
            VBUS_MV - self.value(0x01, 0, 5, 0.0, 100.0)
        } else {
            return self.reg[0x0D];
        };
        self.reg[0x0D] & 0x80 | ((mv.max(3900.0) - 2600.0) / 100.0) as u8
    }

    /// The cable has been in for long enough: it looks at what it is.
    fn look_at_input(&mut self, ctx: &Ctx) {
        if self.good || self.good_at.is_none_or(|at| ctx.cell.clock_us < at) {
            return;
        }
        self.good = true;
        if self.on(0x02, 0) {
            self.detect();
        }
        self.pulse(ctx);
    }

    /// What is plugged in, by PSEL.
    fn detect(&mut self) {
        let (found, iinlim) = if self.pins.psel { USB_HOST } else { ADAPTER };
        self.found = found;
        self.reg[0x00] = self.reg[0x00] & 0xC0 | iinlim;
    }

    fn vreg_mv(&self) -> f64 {
        let set = self.value(0x06, 2, 6, 3840.0, 16.0).min(4608.0);
        // Warm, unless JEITA_VSET.
        if self.ntc == 2 && !self.on(0x09, 4) {
            set - 200.0
        } else {
            set
        }
    }

    fn batlow_mv(&self) -> f64 {
        self.value(0x06, 1, 1, 2800.0, 200.0)
    }

    fn sys_min_mv(&self) -> f64 {
        self.value(0x03, 1, 3, 3000.0, 100.0)
    }

    fn open(&self, ctx: &Ctx) -> bool {
        self.opens_at.is_some_and(|at| ctx.cell.clock_us >= at)
    }

    /// Charging is asked for and there is what to charge from.
    fn may_charge(&self, ctx: &Ctx) -> bool {
        self.fed() && self.on(0x03, 4) && !self.pins.ce && self.reg[0x04] & 0x7F != 0 && !self.open(ctx)
    }

    fn held(&self) -> bool {
        matches!(self.ntc, COLD | HOT) || self.over || self.timed_out()
    }

    fn timer_most_us(&self, ctx: &Ctx) -> f64 {
        let hours = if ctx.cell.charger_mv() < self.batlow_mv() {
            4.0
        } else {
            [5.0, 8.0, 12.0, 20.0][(self.reg[0x07] >> 1) as usize & 3]
        };
        hours * HOUR_US
    }

    fn timed_out(&self) -> bool {
        self.timer_us.is_infinite()
    }

    /// What the cell would take now, by its voltage and what is set.
    fn wants_ma(&self, ctx: &Ctx) -> f64 {
        let (ocv, set) = (ctx.cell.ocv_mv(), self.value(0x04, 0, 7, 0.0, 64.0).min(3008.0));
        let most = if ocv < 2000.0 {
            100.0
        } else if ocv < self.batlow_mv() {
            self.value(0x05, 4, 4, 64.0, 64.0)
        } else if self.ntc == 3 {
            set * if self.on(0x07, 0) { 0.2 } else { 0.5 }
        } else {
            set
        };
        // At constant voltage, with what it adds for the resistance on the way (BAT_COMP, VCLAMP).
        let (r, clamp) = (self.value(0x08, 5, 3, 0.0, 0.02), self.value(0x08, 2, 3, 0.0, 32.0));
        let left = self.vreg_mv() - ocv;
        let taper = (left / (R_CHARGER - r)).min((left + clamp) / R_CHARGER);
        if ctx.cell.overfull {
            return 0.0;
        }
        most.min(taper).max(0.0)
    }

    fn flow(&self, ctx: &Ctx) -> Flow {
        let mut f = Flow { cell_ma: 0.0, charges: false, idpm: false, vdpm: false, in_ma: 0.0 };
        let test = if self.on(0x03, 7) { LOAD_TEST_MA } else { 0.0 };
        if !self.fed() {
            let boost = if self.boosting {
                let ma = ctx.five_volts_ma;
                ma * self.boost_mv() / ctx.cell.charger_mv() / efficiency(&BOOST, ma)
            } else {
                0.0
            };
            if !self.open(ctx) && !ctx.cell.empty {
                f.cell_ma = -(BOARD_MA + ctx.system_ma + boost + test);
            }
            return f;
        }
        f.vdpm = 2600.0 + (self.vindpm() & 0x7F) as f64 * 100.0 >= VBUS_MV;
        let most = if f.vdpm { 0.0 } else { self.limit_ma() };
        // What the most from the cable is for the board and the cell.
        let full = most * VBUS_MV / self.sys_mv(ctx);
        let board = BOARD_MA + ctx.system_ma;
        let room = full * efficiency(&BUCK, full) - board;
        f.charges = self.charge != Charge::Idle && self.charge != Charge::Done && !self.held();
        let wants = if f.charges { self.wants_ma(ctx) } else { 0.0 };
        f.idpm = !f.vdpm && wants > room;
        f.in_ma = if wants > room {
            most
        } else {
            (wants + board) * self.sys_mv(ctx) / VBUS_MV / efficiency(&BUCK, wants + board)
        };
        // The board goes first; what the input lacks for it comes from the cell.
        f.cell_ma = wants.min(room) - test;
        if self.open(ctx) {
            f.cell_ma = 0.0;
        }
        f
    }

    pub(crate) fn sys_mv(&self, ctx: &Ctx) -> f64 {
        let cell = ctx.cell.charger_mv();
        if !self.fed() {
            cell
        } else if cell < self.sys_min_mv() {
            self.sys_min_mv() + 150.0
        } else {
            cell + 50.0
        }
    }

    fn boost_mv(&self) -> f64 {
        self.value(0x0A, 4, 4, 4550.0, 64.0)
    }

    /// TS against its thresholds: NTC_FAULT, charging or making 5 V.
    fn thermistor(&self, boost: bool) -> u8 {
        let ts = self.pins.ts;
        if boost {
            let hot = [34.375, 37.75, 31.25, 0.0][(self.reg[0x01] >> 6) as usize];
            let cold = if self.on(0x01, 5) { 80.0 } else { 77.0 };
            return if ts > cold {
                COLD
            } else if ts < hot {
                HOT
            } else {
                0
            };
        }
        match ts {
            t if t > 73.25 => COLD,
            t if t > 68.25 => 3,
            t if t < 34.375 => HOT,
            t if t < 44.75 => 2,
            _ => 0,
        }
    }

    fn odd(&mut self, ctx: &mut Ctx, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            ctx.events.push(Event::Odd { chip: "BQ25896", what });
        }
    }

    /// The faults that there are now.
    fn faults(&self, ctx: &Ctx) -> u8 {
        let mut now = self.ntc;
        now |= if self.host.is_none() { WD_FAULT } else { 0 };
        now |= if self.low || ctx.cell.clock_us < self.rests_until { BOOST_FAULT } else { 0 };
        now |= if self.timed_out() { TIMER_FAULT } else { 0 };
        now | if self.over { BAT_FAULT } else { 0 }
    }

    /// Somebody gives it 5 V: the cable, or a dock on the magnetic connector,
    /// unless it is raising them itself, and then it cannot tell.
    fn given(&self, ctx: &Ctx) -> bool {
        ctx.battery.usb || ctx.magnet && !self.boosting
    }

    /// The cable, or a dock, goes in or out.
    pub fn cable(&mut self, ctx: &mut Ctx) {
        let usb = self.given(ctx);
        if usb == self.good_at.is_some() {
            return;
        }
        if self.good {
            self.pulse(ctx);
        }
        (self.good, self.found) = (false, 0);
        self.good_at = usb.then_some(ctx.cell.clock_us + DETECTS_US);
        if usb {
            // Plugging it in leaves ship mode, and the input is looked at anew.
            self.closes();
            self.reg[0x0D] = DEFAULTS[0x0D];
            self.reg[0x14] &= !0x40;
        }
        self.settle(ctx);
    }

    /// The BATFET closes again.
    fn closes(&mut self) {
        (self.opens_at, self.off) = (None, false);
        self.reg[0x09] &= !0x20;
    }

    /// The bottom button, which is its QON pin.
    pub fn qon(&mut self, ctx: &Ctx, down: bool) {
        self.qon_since = down.then(|| self.qon_since.unwrap_or(ctx.cell.clock_us));
    }

    /// `us` have gone by.
    pub fn step(&mut self, ctx: &mut Ctx, us: u64) {
        let now = ctx.cell.clock_us;
        if self.charge != Charge::Idle && self.charge != Charge::Done && !self.held() && self.on(0x07, 3) {
            let f = self.flow(ctx);
            // At half its pace while the input is short (TMR2X_EN).
            self.timer_us += us as f64 * if self.on(0x09, 6) && (f.idpm || f.vdpm) { 0.5 } else { 1.0 };
            if self.timer_us >= self.timer_most_us(ctx) {
                self.timer_us = f64::INFINITY;
            }
        }
        let watchdog = [0, 40, 80, 160][(self.reg[0x07] >> 4) as usize & 3] * 1_000_000;
        if watchdog > 0 && self.host.is_some_and(|since| now >= since + watchdog) {
            for (r, kept) in KEPT.iter().enumerate() {
                self.reg[r] = self.reg[r] & kept | DEFAULTS[r] & !kept;
            }
            self.host = None;
            self.odd(ctx, EXPIRED);
        }
        // Pressed once it was open, not before.
        if let (Some(since), Some(open)) = (self.qon_since, self.opens_at) {
            if since > open && now >= since + QON_WAKES_US {
                self.qon_since = None;
                if self.off && !ctx.cell.empty {
                    ctx.events.push(Event::PowerCycle);
                }
                self.closes();
            }
        }
        if self.qon_since.is_some_and(|since| now >= since + QON_RESET_US) && self.good_at.is_none() && self.on(0x09, 2)
        {
            self.qon_since = None;
            ctx.events.push(Event::PowerCycle);
        }
        self.settle(ctx);
        // Its own 5 V down with a dock on: it sees the dock's now.
        self.cable(ctx);
    }

    /// What follows from its registers, the cable and the cell as they are.
    fn settle(&mut self, ctx: &mut Ctx) {
        let now = ctx.cell.clock_us;
        self.look_at_input(ctx);
        let fed = self.fed();
        let asked = self.asks_boost();
        self.ntc = if fed || asked { self.thermistor(asked) } else { 0 };

        let vreg = self.vreg_mv();
        self.over = fed && ctx.cell.charger_mv() > vreg * if self.over { 1.02 } else { 1.04 };
        if !self.may_charge(ctx) {
            self.charge = Charge::Idle;
            self.timer_us = 0.0;
        } else if self.charge == Charge::Idle {
            self.charge = Charge::Going(None);
        }
        let again = vreg - if self.on(0x06, 0) { 200.0 } else { 100.0 };
        match self.charge {
            Charge::Done if ctx.cell.ocv_mv() < again => {
                self.charge = Charge::Going(None);
                self.timer_us = 0.0;
            }
            Charge::Going(since) => {
                let f = self.flow(ctx);
                let full = f.charges
                    && self.on(0x07, 7)
                    && !f.idpm
                    && !f.vdpm
                    && self.wants_ma(ctx) < self.value(0x05, 0, 4, 64.0, 64.0)
                    && ctx.cell.ocv_mv() > again;
                if full && since.is_some_and(|at| now >= at + DONE_US) {
                    self.pulse(ctx);
                }
                self.charge = match since {
                    _ if !full => Charge::Going(None),
                    Some(at) if now >= at + DONE_US => Charge::Done,
                    since => Charge::Going(since.or(Some(now))),
                };
            }
            _ => {}
        }

        // 5 V from the cell. It starts over BATLOWV and goes on down to MIN_VBAT_SEL's.
        let mv = ctx.cell.charger_mv();
        if self.boosting && mv < if self.on(0x03, 0) { 2500.0 } else { 2900.0 } {
            self.low = true;
        } else if !asked || mv > self.batlow_mv() {
            self.low = false;
        }
        if self.boosting && ctx.five_volts_ma > BOOST_LIM_MA[self.reg[0x0A] as usize & 7] {
            self.rests_until = now + HICCUP_US;
        }
        let can = asked
            && (self.boosting || mv > self.batlow_mv())
            && !self.low
            && !self.on(0x00, 7)
            && self.ntc == 0
            && now >= self.rests_until;
        self.boost_at = if can { self.boost_at.or(Some(now + BOOSTS_US)) } else { None };
        self.boosting = self.boost_at.is_some_and(|at| now >= at);

        // One conversion after another, or the one that was asked for.
        if self.converts.is_some_and(|at| now >= at) {
            self.converts = None;
            self.reg[0x02] &= !0x80;
            self.measure(ctx);
        }
        if self.converts.is_none() && self.reg[0x02] & 0xC0 != 0 {
            self.converts = Some(now + CONVERTS_US);
        }

        ctx.cell.ma = self.flow(ctx).cell_ma;
        let ma = ctx.cell.ma;
        if ma > MOST_IN_MA {
            self.odd(ctx, FAST);
        }
        if ma < -MOST_OUT_MA {
            self.odd(ctx, HARD);
        }
        if ma < -PEAK_OUT_MA {
            self.odd(ctx, PEAK);
        }
        if ctx.cell.overfull {
            self.odd(ctx, OVERFULL);
        }
        if ma > 0.0 && !CHARGES_C.contains(&ctx.battery.temp_c) {
            self.odd(ctx, WEATHER);
        }
        if ma < 0.0 && !GIVES_C.contains(&ctx.battery.temp_c) {
            self.odd(ctx, EXTREME);
        }
        if ma < -BATFET_MOST_MA {
            // At once, whatever BATFET_DLY says.
            self.reg[0x09] |= 0x20;
            self.opens_at = Some(now);
            ctx.cell.ma = 0.0;
            self.odd(ctx, SHORTED);
        }
        let faults = self.faults(ctx);
        self.latched |= faults & !7;
        let new = faults & !7 & !self.seen != 0 || faults & 7 != 0 && faults & 7 != self.seen & 7;
        self.seen = faults;
        if new && !self.told {
            self.told = true;
            self.pulse(ctx);
        }
        if self.good_at.is_none() && (self.open(ctx) || ctx.cell.empty) && !self.off {
            self.off = true;
            ctx.events.push(Event::PowerOff);
        }
    }

    /// REG0E to REG12, as a conversion leaves them.
    fn measure(&mut self, ctx: &Ctx) {
        let cell = ctx.cell.charger_mv();
        // On the battery alone it measures only over SYS_MIN.
        if !self.fed() && !self.boosting && cell <= self.sys_min_mv() {
            return;
        }
        let code = |v: f64, from: f64, step: f64| ((v - from) / step).clamp(0.0, 127.0) as u8;
        self.reg[0x0E] = code(cell, 2304.0, 20.0);
        self.reg[0x0F] = code(self.sys_mv(ctx), 2304.0, 20.0);
        self.reg[0x10] = code(self.pins.ts, 21.0, 0.465);
        let vbus = if self.good_at.is_some() {
            VBUS_MV
        } else if self.boosting {
            self.boost_mv()
        } else {
            0.0
        };
        self.reg[0x11] = code(vbus, 2600.0, 100.0);
        self.reg[0x12] = if cell > 2000.0 { code(ctx.cell.ma, 0.0, 50.0) } else { 0 };
    }

    fn live(&self, ctx: &Ctx, reg: usize) -> u8 {
        let f = self.flow(ctx);
        match reg {
            0x0B => {
                let vbus = if self.boosting { 7 } else { self.found };
                let charge = match self.charge {
                    Charge::Done => 3,
                    _ if !f.charges => 0,
                    _ if ctx.cell.ocv_mv() < self.batlow_mv() => 1,
                    _ => 2,
                };
                let short = self.fed() && ctx.cell.charger_mv() < self.sys_min_mv();
                vbus << 5 | charge << 3 | (self.good as u8) << 2 | 0x02 | short as u8
            }
            FAULTS => self.latched | self.faults(ctx),
            0x0D => self.vindpm(),
            0x11 => (self.good as u8) << 7 | self.reg[reg],
            0x13 => {
                let limit = if self.good { ((self.limit_ma() - 100.0) / 50.0) as u8 } else { 0 };
                (f.vdpm as u8) << 7 | (f.idpm as u8) << 6 | limit
            }
            _ => self.reg[reg],
        }
    }

    fn set(&mut self, ctx: &mut Ctx, reg: usize, v: u8) {
        let now = ctx.cell.clock_us;
        let was = self.reg[reg];
        self.host = self.host.or(Some(now));
        match reg {
            0x0B | FAULTS | 0x0E..=0x13 => return,               // status and ADC
            0x0D if v & 0x80 == 0 => self.reg[reg] = was & 0x7F, // only read while it is relative
            0x14 => {
                if v & 0x80 != 0 {
                    self.reg = DEFAULTS;
                    self.host = Some(now);
                    (self.timer_us, self.charge) = (0.0, Charge::Idle);
                    (self.converts, self.opens_at) = (None, None);
                }
                return;
            }
            _ => self.reg[reg] = v & !PULSES[reg],
        }
        match reg {
            0x02 => {
                // A conversion under way goes on, whatever is written.
                if was & 0xC0 != 0 && self.converts.is_some() {
                    self.reg[reg] |= was & 0x80;
                }
                if v & 0x02 != 0 && self.good {
                    self.detect(); // FORCE_DPDM
                    self.pulse(ctx);
                }
                // BOOST_FREQ cannot be changed with the 5 V asked for.
                if self.on(0x03, 5) {
                    self.reg[reg] = self.reg[reg] & !0x20 | was & 0x20;
                }
            }
            0x03 if v & 0x40 != 0 => self.host = Some(now),
            0x03 if v & 0x20 != 0 && ctx.battery.usb => self.odd(ctx, CABLE),
            0x06 if v >> 2 > DEFAULTS[0x06] >> 2 => self.odd(ctx, OVER),
            0x07 => {
                if (v ^ was) & 0x30 != 0 {
                    self.host = Some(now);
                }
                if v & 0x08 == 0 {
                    self.timer_us = 0.0;
                }
            }
            0x09 => {
                if v & 0x80 != 0 && self.fed() {
                    self.reg[0x14] |= 0x40; // ICO: the limit it finds is the one it had
                }
                let delay = if v & 0x08 != 0 { SHIP_DELAY_US } else { 0 };
                self.opens_at = (v & 0x20 != 0).then(|| self.opens_at.unwrap_or(now + delay));
            }
            0x0A if v & 7 == 7 => self.odd(ctx, RESERVED),
            _ => {}
        }
    }
}

impl Chip for Bq25896 {
    fn addr(&self) -> u8 {
        0x6B
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        *self = Bq25896 { pins: self.pins, ..Self::default() };
        self.good_at = self.given(ctx).then_some(ctx.cell.clock_us);
        self.settle(ctx);
    }

    fn write(&mut self, ctx: &mut Ctx, reg: u8, v: &[u8]) -> bool {
        for (i, &b) in v.iter().enumerate() {
            let r = reg as usize + i;
            if r >= COUNT {
                self.settle(ctx);
                return false;
            }
            self.set(ctx, r, b);
        }
        self.settle(ctx);
        true
    }

    fn read(&mut self, ctx: &mut Ctx, reg: u8, v: &mut [u8]) -> bool {
        let from = reg as usize;
        if from >= COUNT {
            return false;
        }
        for (i, b) in v.iter_mut().enumerate() {
            *b = if from + i < COUNT { self.live(ctx, from + i) } else { 0xFF };
        }
        if from == FAULTS && v.len() == 1 {
            self.latched = 0;
            self.told &= self.faults(ctx) != 0;
        } else if (from..from + v.len()).contains(&FAULTS) {
            self.odd(ctx, BURST);
        }
        true
    }
}
