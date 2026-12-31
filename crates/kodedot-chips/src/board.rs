//! The nine chips on the Kode Dot's I2C bus, as esp-emu's transactions
//! reach them.
//!
//! esp-emu delivers one logical transaction at a time: the bytes the master
//! clocked out, and how many it expects back. The first byte written is the
//! register; a read with no write carries on from where the last access to
//! that chip left off, as a read the driver split in pieces does on the wire.

use crate::{
    bottom::Bottom, bq25896, cell, cw2217, Aw86233, Battery, Bq25896, Chip, Cst820, Ctx, Cw2217, Es8311, Event,
    Ktd2026, Motion, Move, Power, Qmc5883p, Qmi8658a, Tca6408a,
};

/// The power is worked out this often, and in no longer steps.
const POWER_US: u64 = 10_000;
const POWER_MOST_US: u64 = 100_000;
/// The time going back by more than this is another boot of the P4; by less, a message that came late.
const OUT_OF_ORDER_US: u64 = 50_000;

pub struct Board {
    ctx: Ctx,
    pub ktd2026: Ktd2026,
    pub tca6408a: Tca6408a,
    pub cst820: Cst820,
    pub aw86233: Aw86233,
    pub bq25896: Bq25896,
    pub cw2217: Cw2217,
    pub es8311: Es8311,
    pub qmi8658a: Qmi8658a,
    pub qmc5883p: Qmc5883p,
    bottom: Bottom,
    /// Each chip's register pointer, for a read that continues.
    pointer: [u8; 128],
    /// Up to when the power has been worked out.
    powered_us: u64,
    /// The time that went by before the P4's last reset.
    before_us: u64,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

impl Board {
    /// The board just powered: every chip at its reset state.
    pub fn new() -> Self {
        let mut b = Board {
            ctx: Ctx::default(),
            ktd2026: Ktd2026::default(),
            tca6408a: Tca6408a::default(),
            cst820: Cst820::default(),
            aw86233: Aw86233::default(),
            bq25896: Bq25896::default(),
            cw2217: Cw2217::default(),
            es8311: Es8311::default(),
            qmi8658a: Qmi8658a::default(),
            qmc5883p: Qmc5883p::default(),
            bottom: Bottom::default(),
            pointer: [0; 128],
            powered_us: 0,
            before_us: 0,
        };
        b.reset();
        b
    }

    fn chips(&mut self) -> [&mut dyn Chip; 9] {
        [
            &mut self.ktd2026,
            &mut self.tca6408a,
            &mut self.cst820,
            &mut self.aw86233,
            &mut self.bq25896,
            &mut self.cw2217,
            &mut self.es8311,
            &mut self.qmi8658a,
            &mut self.qmc5883p,
        ]
    }

    /// Every chip back to its power-on state; the battery stays as set.
    pub fn reset(&mut self) {
        let mut ctx = std::mem::take(&mut self.ctx);
        for c in self.chips() {
            c.reset(&mut ctx);
        }
        self.ctx = ctx;
        self.pointer = [0; 128];
    }

    /// The volts of VSYS, which feed the speaker's amplifier.
    pub fn sys_v(&self) -> f64 {
        self.bq25896.sys_mv(&self.ctx) / 1000.0
    }

    /// The addresses the board answers.
    pub fn addrs(&mut self) -> Vec<u8> {
        self.chips().iter().map(|c| c.addr()).collect()
    }

    /// One I2C transaction: `write` clocked out, `read_len` bytes expected
    /// back, `continues` for the next piece of a split read. None is a NACK.
    pub fn i2c(&mut self, addr: u8, write: &[u8], read_len: usize, continues: bool) -> Option<Vec<u8>> {
        let mut ctx = std::mem::take(&mut self.ctx);
        self.ktd2026.traffic(&mut ctx);
        let ptr = self.pointer[addr as usize & 0x7F];
        let chip = self.chips().into_iter().find(|c| c.addr() == addr);
        let out = chip.and_then(|chip| {
            if !chip.answers(&mut ctx) {
                return None;
            }
            if write.is_empty() && read_len == 0 {
                return Some((ptr, vec![])); // a probe
            }
            let reg = match write.first() {
                Some(&r) if !continues => r,
                _ => ptr,
            };
            if read_len == 0 {
                return chip.write(&mut ctx, reg, &write[1..]).then(|| (reg, vec![]));
            }
            let mut v = vec![0; read_len];
            chip.read(&mut ctx, reg, &mut v).then(|| (chip.after(reg, read_len), v))
        });
        self.ctx = ctx;
        self.imu_line();
        self.screen_wires();
        out.map(|(next, v)| {
            self.pointer[addr as usize & 0x7F] = next;
            v
        })
    }

    /// The five expander buttons and TOP, as `BTN_*`; TOP is a P4 pin, so it
    /// comes out as an [`Event::Pin`] on 35 (active low).
    pub fn set_buttons(&mut self, mask: u8) {
        for button in [crate::BTN_LEFT, crate::BTN_RIGHT, crate::BTN_UP, crate::BTN_DOWN] {
            self.tca6408a.set_button(&mut self.ctx, button, mask & button != 0);
        }
        self.bottom.set(mask & crate::BTN_BOT != 0, self.ctx.now_us);
        self.run_bottom();
        self.bq25896.qon(&self.ctx, mask & crate::BTN_BOT != 0);
        self.ctx.events.push(Event::Pin { pin: crate::PIN_BUTTON_TOP, level: mask & crate::BTN_TOP == 0 });
    }

    /// The bottom button's line, up to now.
    fn run_bottom(&mut self) {
        while let Some(low) = self.bottom.next(self.ctx.now_us) {
            self.tca6408a.set_button(&mut self.ctx, crate::BTN_BOT, low);
        }
    }

    /// A finger on the glass, or none: the controller finds it as it scans.
    pub fn set_touch(&mut self, pressed: bool, x: u16, y: u16) {
        self.set_fingers(pressed.then_some((x, y)), None);
    }

    /// The same, with a second finger.
    pub fn set_fingers(&mut self, first: Option<(u16, u16)>, second: Option<(u16, u16)>) {
        self.cst820.set_fingers(&mut self.ctx, first, second);
        self.screen_wires();
    }

    /// The reset line of the screen and its touch (GPIO7), held low or not.
    pub fn set_screen_reset(&mut self, held: bool) {
        self.cst820.set_reset(&mut self.ctx, held);
        self.screen_wires();
    }

    /// The panel has its supply (VCI_EN), from the expander's P7.
    pub fn screen_power(&self) -> bool {
        self.tca6408a.screen_power()
    }

    /// The wire between the expander's P6 and the touch's INT.
    fn screen_wires(&mut self) {
        if self.tca6408a.pulls_touch_irq() {
            self.cst820.int_pulled(&mut self.ctx);
        }
        let irq = self.cst820.irq(&self.ctx);
        self.tca6408a.set_touch_irq(&mut self.ctx, irq);
    }

    pub fn set_battery(&mut self, battery: Battery) {
        self.ctx.battery = Battery { percent: battery.percent.min(100), ..battery };
        self.ctx.cell.set(self.ctx.battery.percent);
        // The cable holds the charger's OTG pin low.
        let ts = cell::ts_percent(battery.temp_c as f64);
        self.wire_charger(|pins| (pins.otg, pins.ts) = (!battery.usb, ts));
        self.bq25896.cable(&mut self.ctx);
        self.bq25896.step(&mut self.ctx, 0);
    }

    /// 5 V come in by the magnetic connector, or no longer do.
    pub fn set_magnet(&mut self, on: bool) {
        self.ctx.magnet = on;
        self.bq25896.cable(&mut self.ctx);
        self.bq25896.step(&mut self.ctx, 0);
    }

    /// Changes what is on the charger's pins, for a board that wires it in
    /// another way than the Kode Dot. [`Board::set_battery`] sets OTG and TS.
    pub fn wire_charger(&mut self, how: impl FnOnce(&mut bq25896::Pins)) {
        let mut pins = self.bq25896.pins();
        how(&mut pins);
        self.bq25896.wire(&mut self.ctx, pins);
    }

    /// What the charger puts on its INT, STAT, PG, ILIM and REGN pins.
    pub fn charger_outputs(&self) -> bq25896::Outputs {
        self.bq25896.outputs(&self.ctx)
    }

    /// As [`Board::wire_charger`], for the gauge.
    pub fn wire_gauge(&mut self, how: impl FnOnce(&mut cw2217::Pins)) {
        let mut pins = self.cw2217.pins();
        how(&mut pins);
        self.cw2217.wire(pins);
    }

    /// The gauge's INT_N pin, true for high.
    pub fn gauge_int(&self) -> bool {
        self.cw2217.int(&self.ctx)
    }

    /// What J3 takes from its 5 V, in mA.
    pub fn set_five_volts_ma(&mut self, ma: f64) {
        self.ctx.five_volts_ma = ma;
    }

    /// What is taken from the board's own supply, over what it takes by itself,
    /// in mA: a short, for one. Nothing on the table does it yet.
    pub fn set_system_ma(&mut self, ma: f64) {
        self.ctx.system_ma = ma;
    }

    pub fn power(&self) -> Power {
        Power {
            battery: self.ctx.battery,
            cell_mv: self.ctx.cell.mv(),
            cell_ma: self.ctx.cell.ma,
            charging: self.bq25896.charges(&self.ctx),
            five_volts: self.five_volts(),
            usb_ma: self.bq25896.usb_ma(&self.ctx),
        }
    }

    /// The power goes on up to now, in steps: a clock that jumps is caught up with.
    fn run_power(&mut self) {
        let now = self.ctx.now_us;
        while now >= self.powered_us + POWER_US {
            let us = (now - self.powered_us).min(POWER_MOST_US);
            self.powered_us += us;
            let before = self.ctx.events.len();
            cell::flow(&mut self.ctx, us);
            self.bq25896.step(&mut self.ctx, us);
            self.cw2217.step(&mut self.ctx, us);
            if self.ctx.events[before..].contains(&Event::PowerCycle) {
                self.power_cycle();
            }
        }
    }

    /// The board loses its power for a moment: every chip starts again but the
    /// charger and the gauge, which hang from the cell itself.
    fn power_cycle(&mut self) {
        let mut ctx = std::mem::take(&mut self.ctx);
        for c in self.chips().into_iter().filter(|c| !matches!(c.addr(), 0x6B | 0x64)) {
            c.reset(&mut ctx);
        }
        ctx.events.push(Event::Led { ua: [0; 3], most_ua: 0 });
        self.ctx = ctx;
    }

    /// Whether J3 and the magnetic connector have their 5 V, which are the same:
    /// from the USB cable, from a dock, or raised from the cell.
    pub fn five_volts(&self) -> bool {
        self.ctx.battery.usb || self.ctx.magnet || self.bq25896.boosts()
    }

    /// Its motion sensors measure what is there and nothing else: see [`Ctx::perfect`].
    pub fn perfect(mut self) -> Self {
        self.ctx.perfect = true;
        self
    }

    /// What the motion sensors measure, as the page sets it.
    pub fn set_motion(&mut self, motion: Motion) {
        self.feel();
        self.ctx.motion = motion;
        self.feel();
    }

    /// Something done with the board.
    pub fn make(&mut self, m: Move) {
        self.qmi8658a.start_move(&mut self.ctx, m);
    }

    /// The motion sensors, up to now.
    fn feel(&mut self) {
        self.qmi8658a.run(&mut self.ctx);
        self.qmc5883p.run(&mut self.ctx);
        self.imu_line();
    }

    /// The motion sensor's INT1, on the expander's P5.
    fn imu_line(&mut self) {
        self.tca6408a.set_imu_int(&mut self.ctx, self.qmi8658a.int1());
    }

    /// The emulated time, which every chip goes by. It counts from the P4's
    /// last reset; the chips' goes on, since they did not reset.
    pub fn set_now_us(&mut self, us: u64) {
        if self.before_us + us + OUT_OF_ORDER_US < self.ctx.now_us {
            self.before_us = self.ctx.now_us;
        }
        self.ctx.now_us = self.ctx.now_us.max(self.before_us + us);
        self.run_bottom();
        self.ktd2026.tick(&mut self.ctx);
        self.run_power();
        self.aw86233.tick(&mut self.ctx);
        self.feel();
        self.cst820.tick(&mut self.ctx);
        self.screen_wires();
    }

    pub fn now_us(&self) -> u64 {
        self.ctx.now_us
    }

    /// What the chips' time has over the emulated one: how long the board was on before the P4's last reset.
    pub fn before_us(&self) -> u64 {
        self.before_us
    }

    /// What the chips raised since the last call, oldest first.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.ctx.events)
    }
}
