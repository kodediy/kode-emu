//! The charger (BQ25896), the gauge (CW2217) and the cell that they share,
//! through the board's I2C bus, against what their data sheets say.

use kodedot_chips::{Battery, Board, Event, BTN_BOT};

const BQ: u8 = 0x6B;
const CW: u8 = 0x64;
const HOUR: f64 = 3600.0;

/// A Kode Dot, and its emulated time.
struct Bench {
    board: Board,
    us: u64,
}

impl Bench {
    fn new(percent: u8, usb: bool) -> Bench {
        let mut b = Bench { board: Board::new(), us: 0 };
        b.set(percent, usb, 25);
        b.wait(0.5);
        b.board.take_events();
        b
    }

    fn set(&mut self, percent: u8, usb: bool, temp_c: i8) {
        self.board.set_battery(Battery { percent, usb, temp_c });
    }

    fn wait(&mut self, s: f64) {
        self.us += (s * 1e6) as u64;
        self.board.set_now_us(self.us);
    }

    /// As [`Bench::wait`], with its watchdog fed.
    fn wait_awake(&mut self, s: f64) {
        for _ in 0..(s / 30.0).ceil() as u32 {
            self.bits(0x03, 0x40, 0x40);
            self.wait(30.0);
        }
    }

    fn get(&mut self, chip: u8, reg: u8) -> u8 {
        self.board.i2c(chip, &[reg], 1, false).expect("it answers")[0]
    }

    fn put(&mut self, chip: u8, reg: u8, v: u8) {
        assert!(self.board.i2c(chip, &[reg, v], 0, false).is_some());
    }

    /// The charger's register @reg, its bits @mask at @v.
    fn bits(&mut self, reg: u8, mask: u8, v: u8) {
        let was = self.get(BQ, reg);
        self.put(BQ, reg, was & !mask | v);
    }

    fn word(&mut self, reg: u8) -> u16 {
        let v = self.board.i2c(CW, &[reg], 2, false).unwrap();
        u16::from_be_bytes([v[0], v[1]])
    }

    /// The gauge's current, in mA, charging positive.
    fn ma(&mut self) -> f64 {
        self.word(0x0E) as i16 as f64 * 0.16
    }

    fn mv(&mut self) -> f64 {
        self.word(0x02) as f64 * 0.3125
    }

    fn charge(&mut self) -> u8 {
        self.get(BQ, 0x0B) >> 3 & 3
    }

    fn odd(&mut self) -> Vec<&'static str> {
        let said = self.board.take_events().into_iter();
        said.filter_map(|e| if let Event::Odd { what, .. } = e { Some(what) } else { None }).collect()
    }

    /// The gauge awake, and the charger's watchdog off.
    fn ready(mut self) -> Bench {
        self.put(CW, 0x08, 0x30);
        self.put(CW, 0x08, 0x00);
        self.bits(0x07, 0x30, 0);
        self.wait(1.2);
        self
    }
}

// ---- the charger -------------------------------------------------------------

#[test]
fn it_comes_up_as_its_data_sheet_has_it() {
    let mut b = Bench::new(50, true);
    let regs: Vec<u8> = (0..=0x0A).map(|r| b.get(BQ, r)).collect();
    // IINLIM is 3.25 A: PSEL is low on the Kode Dot.
    assert_eq!(regs, [0x7F, 0x06, 0x11, 0x1A, 0x20, 0x13, 0x5E, 0x9D, 0x03, 0x44, 0x73]);
    assert_eq!(b.get(BQ, 0x14) >> 3 & 7, 0, "PN: a BQ25896");
    assert_eq!(b.get(BQ, 0x0B), 0x56, "an adapter, fast charge, good power");
    assert_eq!(b.board.i2c(BQ, &[0x15], 1, false), None, "no register there");
}

#[test]
fn its_status_follows_the_cable() {
    let mut b = Bench::new(80, false);
    assert_eq!(b.get(BQ, 0x0B), 0x02);
    assert_eq!(b.get(BQ, 0x11) & 0x80, 0);
    b.set(80, true, 25);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 0, "it looks at the adapter first");
    b.wait(0.3);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 2, "an adapter, a computer too");
    assert_eq!(b.get(BQ, 0x11) & 0x80, 0x80);
}

#[test]
fn its_watchdog_puts_the_charge_back_and_a_host_that_feeds_it_does_not_see_it() {
    let mut b = Bench::new(50, true);
    assert_eq!(b.get(BQ, 0x0C) & 0x80, 0x80, "nobody has written to it: default mode");
    b.put(BQ, 0x04, 0x08);
    b.put(BQ, 0x00, 0x08);
    b.get(BQ, 0x0C); // what was latched
    assert_eq!(b.get(BQ, 0x0C) & 0x80, 0);
    b.wait_awake(90.0);
    assert_eq!(b.get(BQ, 0x04), 0x08);
    b.wait(41.0);
    assert_eq!(b.get(BQ, 0x04), 0x20, "2048 mA again");
    assert_eq!(b.get(BQ, 0x00), 0x48 & !0x3F | 0x08, "its input's limit stays, by the data sheet");
    assert_eq!(b.get(BQ, 0x0C) & 0x80, 0x80);
    assert!(b.odd().iter().any(|w| w.contains("watchdog")));

    b.bits(0x07, 0x30, 0);
    b.put(BQ, 0x04, 0x08);
    b.wait(300.0);
    assert_eq!(b.get(BQ, 0x04), 0x08, "stopped, it lasts");
}

#[test]
fn a_fault_stays_until_it_is_read_and_a_burst_over_it_is_told() {
    let mut b = Bench::new(50, true);
    b.bits(0x07, 0x30, 0);
    assert_eq!(b.get(BQ, 0x0C), 0x80, "as it was");
    assert_eq!(b.get(BQ, 0x0C), 0x00, "as it is");
    assert!(b.odd().is_empty());
    b.board.i2c(BQ, &[0x0B], 3, false).unwrap();
    assert!(b.odd()[0].contains("0x0C"));
}

#[test]
fn it_measures_when_asked_and_once_a_second() {
    let mut b = Bench::new(50, false).ready();
    assert_eq!(b.get(BQ, 0x0E), 0, "nothing yet");
    b.bits(0x02, 0x80, 0x80);
    b.wait(0.5);
    assert_eq!(b.get(BQ, 0x02) & 0x80, 0x80, "converting");
    b.wait(0.6);
    assert_eq!(b.get(BQ, 0x02) & 0x80, 0);
    let batv = 2304.0 + 20.0 * b.get(BQ, 0x0E) as f64;
    let mv = b.mv();
    assert!((mv - batv).abs() <= 22.0, "a step of 20, and what the shunt drops: {batv} {mv}");
    let ts = 21.0 + 0.465 * b.get(BQ, 0x10) as f64;
    assert!((57.0..60.0).contains(&ts), "{ts}");
    assert_eq!(b.get(BQ, 0x12), 0, "it measures what goes in, not what comes out");

    b.set(20, false, 25);
    b.wait(5.0);
    assert_eq!(2304.0 + 20.0 * b.get(BQ, 0x0E) as f64, batv, "it was once");
    b.bits(0x02, 0x40, 0x40);
    b.wait(1.1);
    let low = 2304.0 + 20.0 * b.get(BQ, 0x0E) as f64;
    assert!(low < batv);
    b.set(80, false, 25);
    b.wait(1.1);
    assert!(2304.0 + 20.0 * b.get(BQ, 0x0E) as f64 > batv);
}

#[test]
fn the_cell_charges_up_to_the_end_and_starts_again_once_it_falls() {
    let mut b = Bench::new(85, true).ready();
    b.put(BQ, 0x04, 0x05); // 320 mA
    b.put(BQ, 0x05, 0x10); // and done at 64
    b.wait(1.0);
    assert!((b.ma() - 320.0).abs() < 1.0, "{}", b.ma());
    assert_eq!(b.charge(), 2);
    b.wait(0.25 * HOUR);
    assert_eq!(b.board.power().battery.percent, 93, "80 mAh more, of 1000");
    assert!(b.board.take_events().iter().any(|e| matches!(e, Event::Battery(n) if n.percent == 93)));

    b.wait(3.0 * HOUR);
    assert_eq!((b.charge(), b.ma()), (3, 0.0), "done, and it rests");
    assert_eq!(b.board.power().battery.percent, 100);

    b.set(80, true, 25);
    b.wait(0.1);
    assert_eq!(b.charge(), 2, "under VRECHG");
}

#[test]
fn at_the_end_it_holds_the_voltage_and_the_current_falls() {
    let mut b = Bench::new(90, true).ready();
    b.put(BQ, 0x05, 0x10); // done at 64 mA
    b.set(97, true, 25);
    b.put(BQ, 0x06, 0x5A); // 4.192 V
    b.put(BQ, 0x04, 0x08); // 512 mA
    b.wait(0.1);
    let (mv, ma) = (b.mv(), b.ma());
    assert!((mv + ma * 0.01 - 4192.0).abs() < 1.0, "{mv}: at the charger, past the gauge's 10 mohm");
    assert!((60.0..512.0).contains(&ma), "{ma}");
    b.wait(120.0);
    assert!(b.ma() < ma);
}

#[test]
fn the_input_s_limit_is_shared_with_the_board() {
    let mut b = Bench::new(50, true).ready();
    b.wait(1.0);
    assert!((590.0..640.0).contains(&b.ma()), "of the 600 mA of R58, at 5 V: {}", b.ma());
    assert_eq!(b.get(BQ, 0x13), 0x40 | 10, "IDPM, at 600 mA, though IINLIM has 3.25 A");
    b.put(BQ, 0x00, 0x48); // 500 mA
    b.wait(0.1);
    assert!((470.0..530.0).contains(&b.ma()), "{}", b.ma());
    b.put(BQ, 0x00, 0x40); // 100 mA
    b.wait(0.1);
    assert!((0.0..60.0).contains(&b.ma()), "{}", b.ma());
    b.put(BQ, 0x00, 0x80 | 0x48); // high impedance: all from the cell
    b.wait(0.1);
    assert_eq!((b.charge(), b.ma().round()), (0, -100.0));
}

#[test]
fn what_j3_takes_from_the_cable_goes_by_the_charger() {
    let mut b = Bench::new(50, true).ready();
    b.wait(1.0);
    let (alone, charged) = (b.board.power().usb_ma, b.ma());
    assert!((600.0..602.0).contains(&alone), "R58: {alone}");
    b.board.set_five_volts_ma(1500.0);
    b.wait(0.1);
    assert_eq!(b.board.power().usb_ma, alone + 1500.0);
    assert!((b.ma() - charged).abs() < 1.0, "and it charges the same");
    // Full, only the board is left.
    b.bits(0x03, 0x10, 0);
    b.board.set_five_volts_ma(0.0);
    b.wait(0.1);
    assert!((70.0..110.0).contains(&b.board.power().usb_ma), "{}", b.board.power().usb_ma);
    b.set(50, false, 25);
    assert_eq!(b.board.power().usb_ma, 0.0);
}

#[test]
fn an_input_threshold_over_the_cable_s_voltage_leaves_it_with_nothing() {
    let mut b = Bench::new(50, true).ready();
    assert_eq!(b.get(BQ, 0x0D), 18, "0.6 V under 5 V");
    b.put(BQ, 0x0D, 0x80 | 30); // 5.6 V, absolute
    b.wait(0.1);
    assert_eq!(b.get(BQ, 0x13) & 0x80, 0x80, "VDPM");
    assert!(b.ma() < 0.0);
}

#[test]
fn an_empty_cell_starts_slowly() {
    let mut b = Bench::new(0, false).ready();
    b.wait(0.3 * HOUR); // 22 mAh more: under 3.0 V
    b.put(BQ, 0x05, 0x13); // 128 mA
    b.set(0, true, 25);
    b.wait(0.4);
    assert!(b.mv() < 3000.0, "{}", b.mv());
    assert_eq!(b.get(BQ, 0x0B) & 1, 1, "VSYSMIN");
    assert_eq!(b.charge(), 1);
    assert!((b.ma() - 128.0).abs() < 1.0, "{}", b.ma());
    b.wait(0.2 * HOUR);
    assert_eq!(b.charge(), 2, "over BATLOWV");
}

#[test]
fn it_does_not_charge_a_cell_that_is_too_cold_or_too_hot() {
    let mut b = Bench::new(50, true).ready();
    b.put(BQ, 0x04, 0x05); // 320 mA
                           // (degrees, NTC_FAULT, mA): JEITA_ISET is 20 % as it comes.
    for (temp, fault, ma) in [(25, 0, 320.0), (-5, 5, 0.0), (5, 3, 64.0), (50, 2, 320.0), (65, 6, 0.0)] {
        b.set(50, true, temp);
        b.wait(0.2);
        assert_eq!(b.get(BQ, 0x0C) & 7, fault, "at {temp} C");
        assert!((b.ma() - ma).abs() < 2.0, "at {temp} C, {} mA", b.ma());
    }
}

#[test]
fn it_gives_up_after_its_hours() {
    let mut b = Bench::new(5, true).ready();
    b.put(BQ, 0x04, 0x01); // 64 mA
    b.put(BQ, 0x07, 0x88); // 5 h
    b.wait(4.9 * HOUR);
    assert_eq!(b.charge(), 2);
    b.wait(0.2 * HOUR);
    assert_eq!((b.charge(), b.get(BQ, 0x0C) & 0x30), (0, 0x30));
    b.bits(0x03, 0x10, 0); // CHG_CONFIG off and on
    b.bits(0x03, 0x10, 0x10);
    b.wait(0.1);
    assert_eq!(b.charge(), 2);
}

#[test]
fn five_volts_come_from_the_cell_when_asked_and_not_with_the_cable_in() {
    let mut b = Bench::new(80, false).ready();
    assert!(!b.board.five_volts());
    b.bits(0x03, 0x20, 0x20);
    assert!(!b.board.five_volts(), "it takes 30 ms");
    b.wait(0.04);
    assert!(b.board.five_volts());
    assert_eq!(b.get(BQ, 0x0B) >> 5, 7);
    let alone = b.ma();
    b.board.set_five_volts_ma(400.0);
    b.wait(0.02);
    assert!((-700.0..-500.0).contains(&(b.ma() - alone)), "{}", b.ma());

    b.board.set_five_volts_ma(0.0);
    b.set(80, true, 25);
    b.wait(0.5);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 2, "an adapter, a computer too");
    b.bits(0x03, 0x20, 0x20);
    assert!(b.odd().iter().any(|w| w.contains("OTG")));
}

#[test]
fn too_much_from_the_five_volts_turns_them_off() {
    let mut b = Bench::new(80, false).ready();
    b.bits(0x03, 0x20, 0x20);
    b.wait(0.05);
    b.get(BQ, 0x0C);
    // BOOST_LIM comes up at 3: 1.4 A.
    b.board.set_five_volts_ma(1300.0);
    b.wait(0.05);
    assert!(b.board.five_volts());
    b.put(BQ, 0x0A, 0x70); // 0.5 A
    b.wait(0.01);
    assert!(!b.board.five_volts());
    b.board.set_five_volts_ma(0.0);
    b.wait(0.05);
    b.wait(0.05);
    assert!(b.board.five_volts(), "it tries again");
    assert_eq!(b.get(BQ, 0x0C) & 0x40, 0x40, "and says that it was");
    assert_eq!(b.get(BQ, 0x0C) & 0x40, 0);
}

#[test]
fn the_board_goes_off_on_battery_at_once_or_after_a_while() {
    let off = |b: &mut Bench| b.board.take_events().contains(&Event::PowerOff);
    let mut b = Bench::new(50, false);
    b.bits(0x09, 0x28, 0x20);
    assert!(off(&mut b));

    let mut b = Bench::new(50, false).ready();
    b.bits(0x09, 0x28, 0x28); // BATFET_DLY
    b.wait(9.0);
    assert!(!off(&mut b));
    b.wait(1.1);
    assert!(off(&mut b));

    // With the cable, the board goes on; the cell is apart from it.
    let mut b = Bench::new(50, true).ready();
    b.bits(0x09, 0x28, 0x20);
    b.wait(0.1);
    assert!(!off(&mut b));
    assert_eq!(b.ma(), 0.0);
    b.set(50, false, 25);
    assert!(off(&mut b), "until it is unplugged");
}

#[test]
fn over_9_a_the_battery_is_cut_off_until_the_cable_goes_in() {
    let mut b = Bench::new(80, false).ready();
    b.bits(0x09, 0x08, 0x08); // BATFET_DLY, which does not hold it back
    b.board.set_system_ma(8800.0);
    b.wait(0.1);
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0);
    assert!(!b.board.take_events().contains(&Event::PowerOff));

    b.board.set_system_ma(9000.0);
    b.wait(0.1);
    let events = b.board.take_events();
    assert!(events.contains(&Event::PowerOff));
    assert!(events.iter().any(|e| matches!(e, Event::Odd { what, .. } if what.contains("9 A"))));
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0x20, "BATFET_DIS");

    // The short gone, it stays cut off: nothing goes out of the cell.
    b.board.set_system_ma(0.0);
    b.wait(2.0);
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0x20);
    assert_eq!(b.board.power().cell_ma, 0.0);

    b.set(80, true, 25);
    b.wait(0.5);
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0);
    assert!(b.board.power().cell_ma > 0.0, "and it charges");
}

#[test]
fn the_cable_brings_the_battery_back() {
    let mut b = Bench::new(50, false).ready();
    b.bits(0x09, 0x28, 0x28);
    b.set(50, true, 25);
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0);
    b.wait(12.0);
    assert!(!b.board.take_events().contains(&Event::PowerOff));
}

#[test]
fn the_bottom_button_held_16_s_starts_the_board_again() {
    let mut b = Bench::new(50, false).ready();
    b.put(0x30, 0x04, 0x01);
    b.board.set_buttons(BTN_BOT);
    b.wait(15.0);
    assert!(!b.board.take_events().contains(&Event::PowerCycle));
    b.wait(1.5);
    assert!(b.board.take_events().contains(&Event::PowerCycle));
    assert_eq!(b.get(0x30, 0x04), 0, "the LED's driver starts again");
    assert_eq!(b.get(CW, 0x08), 0, "and the gauge, on the cell, goes on");
    b.wait(20.0);
    assert!(!b.board.take_events().contains(&Event::PowerCycle), "once a hold");
}

#[test]
fn a_register_reset_gives_the_defaults() {
    let mut b = Bench::new(50, true);
    b.put(BQ, 0x04, 0x01);
    b.put(BQ, 0x14, 0x80);
    assert_eq!((b.get(BQ, 0x04), b.get(BQ, 0x14)), (0x20, 0x06));
}

#[test]
fn charging_over_the_cell_s_voltage_is_told() {
    let mut b = Bench::new(50, true);
    b.put(BQ, 0x06, 0x5E); // 4.208 V, as it comes
    assert!(b.odd().is_empty());
    b.put(BQ, 0x06, 0x82); // 4.352 V
    assert!(b.odd()[0].contains("4.2 V"));
}

#[test]
fn the_battery_runs_flat_and_the_board_goes_off() {
    let mut b = Bench::new(3, false).ready();
    b.wait(0.2 * HOUR);
    assert!((-101.0..-99.0).contains(&b.ma()), "{}", b.ma());
    assert_eq!(b.board.power().battery.percent, 1, "15 mAh of 1000");
    b.wait(1.0 * HOUR);
    assert!(b.board.take_events().contains(&Event::PowerOff));
}

#[test]
fn from_full_to_3_volts_it_gives_its_1000_mah() {
    let mut b = Bench::new(100, false).ready();
    let mut mah = 0.0;
    while b.mv() - b.ma() * 0.17 > 3000.0 {
        mah -= b.ma() * 0.01;
        b.wait(0.01 * HOUR);
    }
    assert!((995.0..1005.0).contains(&mah), "{mah}");
}

#[test]
fn an_empty_cell_gives_nothing_until_it_is_charged_to_3_volts() {
    let mut b = Bench::new(1, false).ready();
    b.wait(1.0 * HOUR);
    assert!(b.board.take_events().contains(&Event::PowerOff));
    for (mah, goes) in [(5.0, false), (15.0, true)] {
        b.board.set_battery(Battery { percent: b.board.power().battery.percent, usb: true, temp_c: 25 });
        b.wait(0.5);
        b.bits(0x07, 0x30, 0);
        b.put(BQ, 0x00, 0x3F);
        let mut given = 0.0;
        while given < mah {
            given += b.ma() / 360.0;
            b.wait(10.0);
        }
        b.board.set_battery(Battery { percent: b.board.power().battery.percent, usb: false, temp_c: 25 });
        b.wait(1.0);
        assert_eq!(b.ma() < 0.0, goes, "after {mah} mAh, at {} mV", b.mv());
    }
}

#[test]
fn its_protection_stops_a_charge_over_4_28_volts() {
    let mut b = Bench::new(99, true).ready();
    b.bits(0x06, 0xFC, 47 << 2); // 4.592 V
    b.wait(1.0 * HOUR);
    let odd = b.odd();
    assert!(odd.iter().any(|o| o.contains("4.28 V")), "{odd:?}");
    assert_eq!(b.ma(), 0.0);
    assert!((4275.0..4285.0).contains(&b.mv()), "{}", b.mv());
}

#[test]
fn a_reset_of_the_p4_does_not_take_the_battery_back() {
    let mut b = Bench::new(50, false).ready();
    b.wait(0.4 * HOUR);
    assert_eq!(b.board.power().battery.percent, 46);
    b.us = 0; // esp-emu's time starts over
    b.wait(0.001);
    b.wait(1.0);
    assert_eq!(b.board.power().battery.percent, 46);
    assert_eq!(b.get(CW, 0x08), 0, "nor does it put the gauge to sleep");
}

#[test]
fn an_app_that_goes_over_what_the_cell_takes_is_told() {
    let mut b = Bench::new(50, true).ready();
    b.wait(1.0);
    assert!(b.odd().is_empty(), "as kode-sdk leaves it");
    b.put(BQ, 0x00, 0x3F); // no ILIM pin, and 3.25 A
    b.wait(0.1);
    assert!(b.odd()[0].contains("1 A"));

    let mut b = Bench::new(50, false).ready();
    b.put(BQ, 0x0A, 0x76);
    b.bits(0x03, 0x20, 0x20);
    b.wait(0.05);
    b.board.set_five_volts_ma(2000.0);
    b.wait(0.02);
    assert!(b.odd()[0].contains("2 A"));

    let mut b = Bench::new(50, false).ready();
    for (temp, told) in [(-10, false), (55, false), (56, true)] {
        b.set(50, false, temp);
        b.wait(0.1);
        assert_eq!(b.odd().iter().any(|o| o.contains("55 C")), told, "at {temp} C");
    }

    let mut b = Bench::new(50, true).ready();
    b.set(50, true, 5);
    b.wait(0.1);
    assert!(b.odd()[0].contains("10 C"));
}

// ---- the gauge ---------------------------------------------------------------

#[test]
fn the_gauge_sleeps_until_it_is_woken_and_takes_a_second() {
    let mut b = Bench::new(50, false);
    assert_eq!((b.get(CW, 0x00), b.get(CW, 0x08)), (0xA0, 0xF0));
    assert_eq!((b.word(0x02), b.get(CW, 0xA7)), (0, 0));
    b.put(CW, 0x08, 0x30);
    b.put(CW, 0x08, 0x00);
    b.wait(0.8);
    assert_eq!(b.word(0x02), 0);
    b.wait(0.3);
    assert_eq!(b.get(CW, 0xA7), 0x0C);
    assert!((3700.0..3850.0).contains(&b.mv()), "{}", b.mv());
    assert!((b.ma() + 100.0).abs() < 0.2, "{}", b.ma());
    b.put(CW, 0x08, 0xF0);
    assert_eq!(b.word(0x02), 0, "asleep again");
}

#[test]
fn with_no_profile_the_gauge_has_no_percentage_and_with_one_it_is_told() {
    let mut b = Bench::new(50, false).ready();
    assert_eq!(b.word(0x04), 0x6400, "100 % for the first moment");
    b.wait(2.0);
    assert_eq!(b.word(0x04), 0xFEB3);
    assert_eq!((b.get(CW, 0x06), b.get(CW, 0xA6)), (0, 0), "-40 C: its pin is in the air");
    assert!(b.odd().is_empty());

    b.put(CW, 0x08, 0xF0);
    b.board.i2c(CW, &[&[0x10][..], &[0x5A; 80]].concat(), 0, false).unwrap();
    assert_eq!(b.get(CW, 0x5F), 0x5A);
    b.put(CW, 0x0B, 0x80 | 49); // UPDATE_FLAG, and the alarm at 49 %
    b.put(CW, 0x0A, 0x40);
    b.put(CW, 0x08, 0x00);
    b.wait(1.2);
    assert_eq!(b.word(0x04) >> 8, 49, "a little under 50 by now");
    assert!(b.odd()[0].contains("profile"));
}

#[test]
fn the_gauge_s_alarm_is_raised_as_the_percentage_crosses_it() {
    let mut b = Bench::new(50, false);
    b.board.i2c(CW, &[&[0x10][..], &[0x5A; 80]].concat(), 0, false).unwrap();
    b.put(CW, 0x0B, 0x80 | 48);
    b.put(CW, 0x08, 0x00);
    b.wait(1.2);
    assert_eq!(b.get(CW, 0x0A), 0x40);
    b.wait(0.2 * HOUR);
    assert_eq!(b.get(CW, 0x0A), 0x44);
    b.put(CW, 0x0A, 0x40);
    assert_eq!(b.get(CW, 0x0A), 0x40, "cleared with a 0");
}

/// kodeOS's power_ao turns the cell's voltage into the percentage it shows,
/// through kode-sdk's curve (kbsp_cell.h); this is that function.
fn kodeos_soc_from_ocv(mv: i32) -> u32 {
    const MV: [i32; 13] = [3300, 3500, 3600, 3680, 3740, 3800, 3850, 3920, 3980, 4040, 4100, 4150, 4200];
    const PCT: [i32; 13] = [0, 5, 11, 19, 30, 42, 53, 65, 75, 84, 90, 96, 100];
    let Some(i) = MV.iter().position(|&m| mv < m) else { return 100 };
    if i == 0 {
        return 0;
    }
    let (span, rise) = (MV[i] - MV[i - 1], PCT[i] - PCT[i - 1]);
    (PCT[i - 1] + ((mv - MV[i - 1]) * rise + span / 2) / span) as u32
}

/// kodeOS's percentage comes from the voltage by kode-sdk's curve, and the cell
/// here is the one measured: so it is off as it is on a real Kode Dot, a few
/// points less above the half, and some ten more than there is near the end.
/// If kode-sdk changes its curve, this table changes with it.
#[test]
fn kodeos_reads_the_cell_as_it_does_on_a_real_one() {
    let mut b = Bench::new(50, false).ready();
    for (pct, shows) in [(0, 1), (5, 16), (10, 21), (20, 30), (30, 37), (50, 47), (70, 69), (80, 78), (100, 99)] {
        b.set(pct, false, 25);
        b.wait(0.01);
        let soc = kodeos_soc_from_ocv((b.mv() - b.ma() * 0.18).round() as i32);
        assert!(soc.abs_diff(shows) <= 1, "{pct} % of charge: kodeOS shows {soc}, not {shows}");
    }
}

/// The voltage at rest is the one measured, and never goes down with more charge.
#[test]
fn the_cell_s_voltage_goes_as_measured() {
    let mut b = Bench::new(50, false).ready();
    let mut last = 0.0;
    for pct in 0..=100u8 {
        b.set(pct, false, 25);
        b.wait(0.01);
        let rest = b.mv() - b.ma() * 0.13;
        assert!(rest >= last, "{pct} %: {rest} after {last}");
        last = rest;
        if let Some((_, mv)) =
            [(0, 3333.0), (10, 3689.0), (50, 3818.0), (90, 4080.0), (100, 4181.0)].iter().find(|m| m.0 == pct)
        {
            assert!((rest - mv).abs() < 2.0, "{pct} %: {rest}, not {mv}");
        }
    }
}

// ---- their pins, wired in another way than the Kode Dot's -----------------------

/// How many times a pin goes low in `s` seconds.
fn falls(b: &mut Bench, s: f64, pin: impl Fn(&Board) -> bool) -> u32 {
    let (mut n, mut was) = (0, pin(&b.board));
    for _ in 0..(s * 100.0) as u32 {
        b.wait(0.01);
        let now = pin(&b.board);
        n += (was && !now) as u32;
        was = now;
    }
    n
}

fn int(b: &Board) -> bool {
    b.charger_outputs().int
}

#[test]
fn psel_says_what_is_plugged_in() {
    let mut b = Bench::new(50, false).ready();
    b.board.wire_charger(|p| p.psel = true);
    b.set(50, true, 25);
    b.wait(0.4);
    assert_eq!((b.get(BQ, 0x0B) >> 5, b.get(BQ, 0x00) & 0x3F), (1, 8), "a USB host, 500 mA");
    assert!((499.0..501.0).contains(&b.board.power().usb_ma));
    b.board.wire_charger(|p| p.psel = false);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 1, "it only looks when it is plugged in...");
    b.bits(0x02, 0x02, 0x02);
    assert_eq!((b.get(BQ, 0x0B) >> 5, b.get(BQ, 0x00) & 0x3F), (2, 0x3F), "...or asked to");
    assert!(!int(&b.board));
}

#[test]
fn ce_stops_the_charge_and_starts_it_again() {
    let mut b = Bench::new(50, true).ready();
    assert_eq!(b.charge(), 2);
    b.board.wire_charger(|p| p.ce = true);
    b.wait(0.1);
    assert_eq!(b.charge(), 0);
    assert!(b.board.charger_outputs().stat, "high: it does not charge");
    b.board.wire_charger(|p| p.ce = false);
    b.wait(0.1);
    assert_eq!(b.charge(), 2);
    assert!(!b.board.charger_outputs().stat);
}

#[test]
fn otg_lets_the_five_volts_out() {
    let mut b = Bench::new(80, false).ready();
    b.board.wire_charger(|p| p.otg = false);
    b.bits(0x03, 0x20, 0x20);
    b.wait(0.1);
    assert!(!b.board.five_volts());
    b.board.wire_charger(|p| p.otg = true);
    b.wait(0.1);
    assert!(b.board.five_volts());
}

#[test]
fn ilim_limits_the_input_by_its_resistor() {
    let mut b = Bench::new(50, true).ready();
    let out = b.board.charger_outputs();
    assert!((out.ilim_mv - 800.0).abs() < 1.0 && out.regn, "at its limit: {out:?}");
    // (ohms, mA): 355 / 260; short, the register's; open, nothing.
    for (ohms, ma) in [(Some(260.0), 1365.0), (Some(0.0), 1500.0), (None, 0.0)] {
        b.board.wire_charger(|p| p.ilim_ohms = ohms);
        b.put(BQ, 0x00, 0x40 | 28); // 1500 mA
        b.wait(0.1);
        assert!((b.board.power().usb_ma - ma).abs() < 1.0, "{ohms:?}: {}", b.board.power().usb_ma);
    }
    b.put(BQ, 0x00, 28); // EN_ILIM off
    b.wait(0.1);
    assert!((b.board.power().usb_ma - 1500.0).abs() < 1.0);
}

#[test]
fn pg_and_int_follow_the_cable() {
    let mut b = Bench::new(50, false).ready();
    assert!(b.board.charger_outputs().pg);
    b.set(50, true, 25);
    assert_eq!(falls(&mut b, 1.0, int), 1);
    assert!(!b.board.charger_outputs().pg);
    b.set(50, false, 25);
    assert!(!int(&b.board), "it has gone");
    assert!(b.board.charger_outputs().pg);
}

#[test]
fn stat_blinks_when_the_charge_is_stopped_and_int_tells_a_fault_once_until_it_is_read() {
    let mut b = Bench::new(50, true).ready();
    let stat = |b: &Board| b.charger_outputs().stat;
    b.get(BQ, 0x0C);
    b.get(BQ, 0x0C);
    assert_eq!(falls(&mut b, 1.0, int), 0);
    b.set(50, true, -5);
    assert!(!int(&b.board), "too cold");
    assert_eq!(falls(&mut b, 5.0, stat), 5);
    b.set(50, true, 25);
    b.wait(0.1);
    assert!(!stat(&b.board));
    b.set(50, true, -5);
    assert!(int(&b.board), "nobody has read the first one");
    b.bits(0x07, 0x40, 0x40);
    assert_eq!(falls(&mut b, 2.0, stat), 0, "STAT_DIS");
    b.set(50, true, 25);
    b.wait(0.1);
    b.get(BQ, 0x0C);
    b.set(50, true, 65);
    assert!(!int(&b.board));
}

#[test]
fn int_tells_that_the_charge_is_done() {
    let mut b = Bench::new(100, true).ready();
    b.wait(2.0);
    b.bits(0x03, 0x10, 0);
    b.bits(0x03, 0x10, 0x10);
    assert_eq!(falls(&mut b, 1.0, int), 1);
    assert_eq!(b.charge(), 3);
    assert!(b.board.charger_outputs().stat);
}

#[test]
fn the_bottom_button_held_1_s_brings_the_battery_back() {
    let mut b = Bench::new(50, false).ready();
    b.board.set_buttons(BTN_BOT);
    b.bits(0x09, 0x28, 0x20);
    b.wait(3.0);
    assert_eq!(b.board.power().cell_ma, 0.0, "it was pressed before");
    b.board.take_events();
    b.board.set_buttons(0);
    b.wait(0.1);
    b.board.set_buttons(BTN_BOT);
    b.wait(0.8);
    assert_eq!(b.board.power().cell_ma, 0.0);
    b.wait(0.3);
    assert!(b.board.power().cell_ma < 0.0);
    assert!(b.board.take_events().contains(&Event::PowerCycle), "the board starts");
    assert_eq!(b.get(BQ, 0x09) & 0x20, 0);
}

#[test]
fn the_gauge_reads_a_thermistor_and_its_alarm_goes_on_while_it_is_hot() {
    let mut b = Bench::new(50, false).ready();
    let gauge = |b: &Board| b.gauge_int();
    b.board.wire_gauge(|p| p.ts_ohms = Some(10_000.0));
    assert_eq!(b.get(CW, 0x06), 130, "25 C");
    b.put(CW, 0x0A, 0x30); // both temperature alarms
    assert_eq!(falls(&mut b, 20.0, gauge), 0);
    b.board.wire_gauge(|p| p.ts_ohms = Some(4_161.0)); // 50 C, over 45
    assert_eq!(falls(&mut b, 4.5, gauge), 5, "once a second");
    assert_eq!(b.get(CW, 0x0A), 0x32);
    b.board.wire_gauge(|p| p.ts_ohms = Some(10_000.0));
    b.put(CW, 0x0A, 0x30);
    assert_eq!(falls(&mut b, 3.0, gauge), 0);
    assert_eq!(b.get(CW, 0x0A), 0x30);
}

#[test]
fn telling_the_gauge_the_temperature_changes_nothing_as_on_a_real_one() {
    let mut b = Bench::new(50, false).ready();
    b.put(CW, 0x0A, 0x20);
    for i in 0..18 {
        b.put(CW, 0xA1, i % 2 + 1);
        b.wait(1.0);
    }
    assert_eq!((b.get(CW, 0x0A), b.get(CW, 0x06)), (0x22, 0));
}

#[test]
fn the_gauge_s_current_goes_by_its_shunt() {
    let mut b = Bench::new(80, false).ready();
    b.board.wire_gauge(|p| p.shunt_mohms = 50.0);
    assert!((b.ma() / 5.0 + 100.0).abs() < 0.2, "{}", b.ma());
    b.board.set_system_ma(1500.0);
    b.wait(0.1);
    assert_eq!(b.word(0x0E), 0x8001, "the most it can say");
}

// ---- against what was measured on real boards ---------------------------------

#[test]
fn it_goes_as_the_real_ones_measured() {
    // The first boards had 470 ohm on ILIM: 850 mA into a cell at 3.78 V.
    let mut b = Bench::new(30, true).ready();
    b.board.wire_charger(|p| p.ilim_ohms = Some(470.0));
    b.wait(1.0);
    assert!((800.0..880.0).contains(&b.ma()), "{} mA at {} mV", b.ma(), b.mv());

    // Once it is full it rests at 4.14 to 4.17 V, and not at the 4.208 it was charged to.
    let mut b = Bench::new(90, true).ready();
    b.wait(1.5 * HOUR);
    assert_eq!(b.charge(), 3);
    assert!((4140.0..4175.0).contains(&b.mv()), "{} mV", b.mv());

    // From charging at 0.7 A to giving 1.8 A its voltage falls some 320 mV.
    let mut b = Bench::new(65, true).ready();
    b.put(BQ, 0x00, 0x3F); // no ILIM
    b.put(BQ, 0x04, 0x0B); // 704 mA
    b.wait(1.0);
    let (mv, ma) = (b.mv(), b.ma());
    b.bits(0x00, 0x80, 0x80); // EN_HIZ
    b.board.set_system_ma(1700.0);
    b.wait(1.0);
    assert!((ma - 704.0).abs() < 1.0 && (b.ma() + 1800.0).abs() < 1.0);
    assert!((300.0..350.0).contains(&(mv - b.mv())), "{}", mv - b.mv());
}

#[test]
fn a_dock_on_the_magnetic_connector_charges_unless_the_charger_makes_the_5_v() {
    let mut b = Bench::new(50, false);
    b.bits(0x03, 0x10, 0x10); // CHG_CONFIG
    assert!(!b.board.five_volts() && b.charge() == 0);
    b.board.set_magnet(true);
    b.wait(1.0);
    assert!(b.board.five_volts());
    assert_eq!(b.get(BQ, 0x0B) >> 2 & 1, 1, "power good");
    assert_eq!(b.charge(), 2);
    b.bits(0x03, 0x20, 0x20);
    b.wait(1.0);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 2, "it is given 5 V: it makes none");
    // Off the dock, it makes them; and back on it, it goes on.
    b.board.set_magnet(false);
    b.wait(1.0);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 7);
    b.board.set_magnet(true);
    b.wait(1.0);
    assert_eq!(b.get(BQ, 0x0B) >> 5, 7);
    assert_eq!(b.charge(), 0);
    b.bits(0x03, 0x20, 0);
    b.wait(1.0);
    assert_eq!((b.get(BQ, 0x0B) >> 5, b.charge()), (2, 2), "and charges once it stops");
}
