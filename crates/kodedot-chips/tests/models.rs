//! The virtual chips, driven the way the kode-sdk drivers drive them.
//! (kemu's C models' tests, carried over test for test when kemu went.)

use kodedot_chips::*;

fn r1(c: &mut impl Chip, ctx: &mut Ctx, reg: u8) -> u8 {
    let mut v = [0xEE];
    assert!(c.read(ctx, reg, &mut v));
    v[0]
}

fn w1(c: &mut impl Chip, ctx: &mut Ctx, reg: u8, v: u8) {
    assert!(c.write(ctx, reg, &[v]));
}

fn fresh<C: Chip + Default>() -> (C, Ctx) {
    let mut ctx = Ctx::default();
    let mut c = C::default();
    c.reset(&mut ctx);
    ctx.events.clear();
    (c, ctx)
}

/// The last light told: red, green and blue, in microamperes.
fn last_led(ctx: &Ctx) -> Option<[u16; 3]> {
    ctx.events.iter().rev().find_map(|e| match e {
        Event::Led { ua, .. } => Some(*ua),
        _ => None,
    })
}

fn last_haptic(ctx: &Ctx) -> Option<(u8, u16)> {
    ctx.events.iter().rev().find_map(|e| match e {
        Event::Haptic { strength, ms } => Some((*strength, *ms)),
        _ => None,
    })
}

fn pin(ctx: &Ctx, n: u8) -> Option<bool> {
    ctx.events.iter().rev().find_map(|e| match e {
        Event::Pin { pin, level } if *pin == n => Some(*level),
        _ => None,
    })
}

#[test]
fn ktd2026_red() {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    // kdrv_led: wake, ISET1 (G) ISET2 (B) ISET3 (R), then LED_EN. r=255 is code 39.
    w1(&mut c, &mut ctx, 0x00, 0x18);
    w1(&mut c, &mut ctx, 0x06, 0);
    w1(&mut c, &mut ctx, 0x07, 0);
    w1(&mut c, &mut ctx, 0x08, 39);
    w1(&mut c, &mut ctx, 0x04, 0x01 << 4);
    assert_eq!(last_led(&ctx), Some([5000, 0, 0]));
}

#[test]
fn ktd2026_sleep_is_dark() {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    w1(&mut c, &mut ctx, 0x00, 0x18);
    w1(&mut c, &mut ctx, 0x06, 9);
    w1(&mut c, &mut ctx, 0x04, 0x01);
    assert_eq!(last_led(&ctx), Some([0, 1250, 0]));
    w1(&mut c, &mut ctx, 0x04, 0x00);
    w1(&mut c, &mut ctx, 0x00, 0x08); // asleep
    assert_eq!(last_led(&ctx), Some([0, 0, 0]));
}

#[test]
fn ktd2026_gives_what_is_asked_up_to_24_ma() {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    w1(&mut c, &mut ctx, 0x00, 0x18);
    w1(&mut c, &mut ctx, 0x04, 0x15);
    assert_eq!(last_led(&ctx), Some([10_000; 3]), "10 mA, its default");
    // The data sheet's own examples (0.125, 10, 24 mA), and any code past the last.
    for (code, ua) in [(0x00, 125), (0x4F, 10_000), (0xBE, 23_875), (0xBF, 24_000), (0xC0, 24_000), (0xFF, 24_000)] {
        w1(&mut c, &mut ctx, 0x08, code);
        assert_eq!(last_led(&ctx).unwrap()[0], ua, "code {code:#04x}");
    }
    assert!(matches!(ctx.events.last(), Some(Event::Led { most_ua: 24_000, .. })));
}

#[test]
fn ktd2026_a_reset_is_not_acknowledged_and_leaves_the_defaults() {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    for (reset, acked, iset) in [(0x07, false, 0x4F), (0x05, false, 0x4F), (0x06, true, 39), (0x04, true, 39)] {
        w1(&mut c, &mut ctx, 0x00, 0x18);
        w1(&mut c, &mut ctx, 0x06, 39);
        assert_eq!(c.write(&mut ctx, 0x00, &[0x18 | reset]), acked, "reset {reset}");
        assert_eq!(r1(&mut c, &mut ctx, 0x06), iset, "reset {reset}");
        assert_eq!(r1(&mut c, &mut ctx, 0x00), if acked { 0x18 } else { 0 }, "reset {reset}: its bits clear");
    }
    let mut all = [0; 10];
    assert!(c.write(&mut ctx, 0x00, &[0x18]) && !c.write(&mut ctx, 0x00, &[0x07]) && c.read(&mut ctx, 0, &mut all));
    assert_eq!(all, [0, 0, 1, 1, 0, 0, 0x4F, 0x4F, 0x4F, 0x4F]);
}

/// A chip set up as its registers 0 to 8, and its light every 16 ms from then
/// on: green, blue and red are OUT1, 2 and 3.
fn flashes(regs: [u8; 9], ms: u64) -> Vec<[u16; 3]> {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    ctx.now_us = 5_000_000;
    for r in [0, 1, 2, 3, 5, 6, 7, 8, 4] {
        w1(&mut c, &mut ctx, r, regs[r as usize]);
    }
    let mut now = [0; 3];
    (0..ms / 16)
        .map(|_| {
            for _ in 0..16 {
                ctx.now_us += 1000;
                c.tick(&mut ctx);
            }
            now = last_led(&ctx).unwrap_or(now);
            now
        })
        .collect()
}

/// When a colour is over half of `of`, in ms: each time it comes and goes.
fn over_half(light: &[[u16; 3]], die: usize, of: u16) -> Vec<u64> {
    let up = |v: &[u16; 3]| v[die] > of / 2;
    let mut was = false;
    let mut at = vec![];
    for (i, v) in light.iter().enumerate() {
        if up(v) != was {
            was = !was;
            at.push(i as u64 * 16);
        }
    }
    at
}

fn near(got: &[u64], want: &[u64]) {
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 24),
        "{got:?}, not {want:?}"
    );
}

#[test]
fn ktd2026_blinks_by_itself() {
    // Red on timer 1: a period of 1.024 s (code 6), half of it on, no fade; green always on.
    let light = flashes([0x18, 6, 128, 1, 0b10_00_01, 0, 39, 39, 39], 2100);
    near(&over_half(&light, 0, 5000), &[0, 512, 1024, 1536, 2048]);
    assert!(light.iter().all(|v| v[1] == 5000 && v[2] == 0));
    assert_eq!(light.iter().map(|v| v[0]).max(), Some(5000));
}

#[test]
fn ktd2026_fades_as_the_boards_own_breathing_test_has_it() {
    // Kode's validation of the board: blue on timer 1, 2.048 s, half on, 896 ms up and 896 down.
    let regs = |linear: u8| [0x18, 0x0E | linear, 0x80, 1, 0b00_10_00, 0x77, 0, 39, 0];
    for linear in [0, 0x80] {
        let light = flashes(regs(linear), 2048);
        let at = |ms: usize| light[ms / 16][2];
        near(&over_half(&light, 2, 5000), &[448, 1024 + 448]);
        assert!(at(960) == 5000 && at(1984) == 0);
        // A quarter of the way up, a straight ramp is at a quarter and an S lower.
        let quarter = at(224);
        assert!(if linear == 0 { (700..900).contains(&quarter) } else { (1150..1350).contains(&quarter) }, "{quarter}");
    }
    // Reg0[6:5]: twice as slow a ramp gets half way in the time it is on, and 8 times as fast is 112 ms.
    let slow = flashes([0x38, 0x8E, 0x40, 1, 0b00_10_00, 0x07, 0, 39, 0], 2048);
    assert!((1300..1500).contains(&slow.iter().map(|v| v[2]).max().unwrap()), "512 ms of 1792, straight");
    near(&over_half(&flashes([0x78, 0x0E, 0x80, 1, 0b00_10_00, 0x77, 0, 39, 0], 2048), 2, 5000), &[56, 1024 + 56]);
}

#[test]
fn ktd2026_the_second_timer_goes_in_the_slot_it_is_given() {
    // Green on timer 1 (a quarter of 2.048 s), blue on timer 2 (an eighth), and 2 ms ramps.
    for (slot, on, off) in [(0, 0, 512), (1, 512, 768), (2, 768, 1280), (3, 1280, 1536)] {
        let light = flashes([0x18 | slot, 14, 64, 32, 0b00_11_10, 0, 39, 39, 39], 2048);
        near(&over_half(&light, 1, 5000), &[0, 512]);
        near(&over_half(&light, 2, 5000), &[on, off]);
    }
    // What does not fit in the period is cut by the next one.
    let light = flashes([0x19, 14, 128, 192, 0b00_11_10, 0, 39, 39, 39], 2200);
    near(&over_half(&light, 2, 5000), &[1024, 2048]);
}

#[test]
fn ktd2026_a_one_shot_is_once_and_said() {
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    for (r, v) in [(0, 0x18), (1, 127), (2, 26), (4, 0b10), (6, 39)] {
        w1(&mut c, &mut ctx, r, v);
    }
    let mut lit = 0;
    for _ in 0..40_000 / 16 {
        ctx.now_us += 16_000;
        c.tick(&mut ctx);
        lit += (last_led(&ctx) == Some([0, 5000, 0])) as u32 * 16;
    }
    assert!((1600..1750).contains(&lit), "{lit} ms");
    assert_eq!(ctx.events.iter().filter(|e| matches!(e, Event::Odd { .. })).count(), 1);
}

#[test]
fn ktd2026_lit_by_the_traffic_of_the_bus_when_left_asleep() {
    let mut board = Board::new();
    board.i2c(0x30, &[0x00, 0x08], 0, false); // on while SDA toggles
    board.i2c(0x30, &[0x06, 39], 0, false);
    board.i2c(0x30, &[0x04, 0x01], 0, false); // and a channel left on
    let mut run = |busy: bool| {
        board.take_events();
        for i in 1..=64 {
            board.set_now_us(board.now_us() + 1000);
            if busy && i % 2 == 0 {
                board.i2c(0x6A, &[0x00], 1, false); // the motion sensor's
            }
        }
        board.take_events().iter().rev().find_map(|e| match e {
            Event::Led { ua, .. } => Some(ua[1]),
            _ => None,
        })
    };
    let glow = run(true).unwrap();
    assert!((1300..1700).contains(&glow), "600 us of every 2 ms, of 5 mA: {glow}");
    assert_eq!(run(false), Some(0), "and dark once the bus is quiet");
}

#[test]
fn ktd2026_says_when_the_bus_could_shut_it_down() {
    let odd = |v: &[Event]| v.iter().filter(|e| matches!(e, Event::Odd { chip: "KTD2026", .. })).count();
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    w1(&mut c, &mut ctx, 0x04, 0x01);
    assert_eq!((last_led(&ctx), odd(&ctx.events)), (Some([0, 10_000, 0]), 1));
    w1(&mut c, &mut ctx, 0x04, 0x05);
    assert_eq!(odd(&ctx.events), 1, "once");
    let (mut c, mut ctx) = fresh::<Ktd2026>();
    w1(&mut c, &mut ctx, 0x00, 0x18);
    w1(&mut c, &mut ctx, 0x04, 0x01);
    assert_eq!(odd(&ctx.events), 0);
}

#[test]
fn tca_button_press_pulls_int_low_until_read() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0xFF); // nothing pressed: pulled up
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(true));
    c.set_buttons(&mut ctx, BTN_BOT | BTN_UP);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false)); // INT asserted (active low)
    let input = r1(&mut c, &mut ctx, 0x00);
    assert_eq!(input & 0x01, 0); // P0 bottom, active low
    assert_eq!(input & 0x02, 0); // P1 pad-up
    assert_eq!(input & 0x1C, 0x1C); // left, down, right released
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(true)); // reading the input clears INT
}

#[test]
fn tca_touch_irq_on_p6() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    c.set_touch_irq(&mut ctx, true);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false));
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 0x40, 0);
    c.set_touch_irq(&mut ctx, false);
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 0x40, 0x40);
}

#[test]
fn tca_registers_keep_writes() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    assert_eq!(r1(&mut c, &mut ctx, 0x01), 0xFF);
    assert_eq!(r1(&mut c, &mut ctx, 0x02), 0x00);
    assert_eq!(r1(&mut c, &mut ctx, 0x03), 0xFF);
    w1(&mut c, &mut ctx, 0x03, 0x7F); // P7 an output: the panel's VCI_EN
    w1(&mut c, &mut ctx, 0x01, 0x80);
    assert_eq!(r1(&mut c, &mut ctx, 0x03), 0x7F);
    assert_eq!(r1(&mut c, &mut ctx, 0x01), 0x80);
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 0x80, 0x80); // an output reads its latch
}

#[test]
fn cst820_touch_reported() {
    let (mut c, mut ctx) = fresh::<Cst820>();
    let (mut id, mut fr) = ([0u8; 3], [0u8; 6]);
    assert!(c.read(&mut ctx, 0xA7, &mut id));
    assert_eq!(id[0] & 0xF0, 0xB0);
    assert!(c.read(&mut ctx, 0x01, &mut fr));
    assert_eq!(fr[1], 0);
    c.set_touch(true, 300, 401);
    assert!(c.read(&mut ctx, 0x01, &mut fr));
    assert_eq!(fr[1], 1);
    assert_eq!(((fr[2] as u16 & 0x0F) << 8) | fr[3] as u16, 300);
    assert_eq!(((fr[4] as u16 & 0x0F) << 8) | fr[5] as u16, 401);
    c.set_touch(false, 300, 401);
    assert!(c.read(&mut ctx, 0x01, &mut fr));
    assert_eq!(fr[1], 0);
}

#[test]
fn cst820_irq_ctl_after_reset() {
    let (mut c, mut ctx) = fresh::<Cst820>();
    assert_eq!(r1(&mut c, &mut ctx, 0xFA), 0x60); // touch and change, as from the factory
}

fn aw86233_in_rtp() -> (Aw86233, Ctx) {
    let (mut c, mut ctx) = fresh::<Aw86233>();
    assert_eq!(r1(&mut c, &mut ctx, 0x57), 0x23);
    assert_eq!(r1(&mut c, &mut ctx, 0x69), 0x30);
    w1(&mut c, &mut ctx, 0x46, 0x02); // out of standby, 12 kHz
    w1(&mut c, &mut ctx, 0x07, 128); // gain: half
    w1(&mut c, &mut ctx, 0x08, 0x01); // RTP
    w1(&mut c, &mut ctx, 0x09, 0x01); // GO
    assert_eq!(r1(&mut c, &mut ctx, 0x3F) & 0x0F, 0x08);
    (c, ctx)
}

#[test]
fn aw86233_play_emits_haptic() {
    let (mut c, mut ctx) = aw86233_in_rtp();
    let pcm: Vec<u8> = (0..64).map(|i| if i & 1 == 1 { 127i8 as u8 } else { -127i8 as u8 }).collect();
    assert!(c.write(&mut ctx, 0x32, &pcm));
    let (strength, _) = last_haptic(&ctx).unwrap();
    assert!((45..=55).contains(&strength)); // full swing at half gain
    w1(&mut c, &mut ctx, 0x09, 0x02); // STOP
    assert_eq!(last_haptic(&ctx).map(|h| h.0), Some(0));
}

#[test]
fn aw86233_fifo_fills_and_drains() {
    let (mut c, mut ctx) = aw86233_in_rtp();
    let pcm = [0u8; 64];
    for _ in 0..64 {
        assert!(c.write(&mut ctx, 0x32, &pcm)); // 64 bursts of 64 = 4096 bytes, at t=0
    }
    assert_ne!(r1(&mut c, &mut ctx, 0x01) & 0x08, 0); // almost full
    ctx.now_us = 1_000_000; // a second at 12 kHz drains it
    assert_eq!(r1(&mut c, &mut ctx, 0x01) & 0x08, 0);
}

#[test]
fn bq_identity() {
    let (mut c, mut ctx) = fresh::<Bq25896>();
    assert_eq!((r1(&mut c, &mut ctx, 0x14) >> 3) & 7, 0); // PN: bq25896
}

#[test]
fn bq_status_follows_usb() {
    let (mut c, mut ctx) = fresh::<Bq25896>();
    ctx.battery = Battery { percent: 80, usb: true };
    let st = r1(&mut c, &mut ctx, 0x0B);
    assert!(st >> 5 != 0 && st & 0x04 != 0); // VBUS, power good
    assert_ne!(r1(&mut c, &mut ctx, 0x11) & 0x80, 0); // VBUS_GD
    ctx.battery = Battery { percent: 80, usb: false };
    let st = r1(&mut c, &mut ctx, 0x0B);
    assert!(st >> 5 == 0 && st & 0x04 == 0);
    let batv = (r1(&mut c, &mut ctx, 0x0E) & 0x7F) as u32;
    assert!((3701..4200).contains(&(2304 + 20 * batv)));
}

#[test]
fn bq_makes_5v_from_the_cell_when_asked_and_not_with_usb_in() {
    let (mut c, mut ctx) = fresh::<Bq25896>();
    for usb in [false, true] {
        ctx.battery = Battery { percent: 80, usb };
        let v = r1(&mut c, &mut ctx, 0x03);
        w1(&mut c, &mut ctx, 0x03, v & !0x20);
        assert_ne!(r1(&mut c, &mut ctx, 0x0B) >> 5, 7);
        w1(&mut c, &mut ctx, 0x03, v | 0x20);
        let st = r1(&mut c, &mut ctx, 0x0B);
        assert_eq!((st >> 5 == 7, st & 0x04 != 0), (!usb, usb)); // VBUS_STAT's OTG, or a good input
        let mv = 2600 + 100 * u32::from(r1(&mut c, &mut ctx, 0x11) & 0x7F);
        assert!((4900..5300).contains(&mv), "{mv}");
    }
}

#[test]
fn bq_batfet_off_on_battery_powers_off() {
    let (mut c, mut ctx) = fresh::<Bq25896>();
    ctx.battery = Battery { percent: 50, usb: false };
    let v = r1(&mut c, &mut ctx, 0x09) | 0x20;
    w1(&mut c, &mut ctx, 0x09, v);
    assert!(ctx.events.contains(&Event::PowerOff));
}

#[test]
fn bq_batfet_with_usb_does_nothing() {
    let (mut c, mut ctx) = fresh::<Bq25896>();
    ctx.battery = Battery { percent: 50, usb: true };
    let v = r1(&mut c, &mut ctx, 0x09) | 0x20;
    w1(&mut c, &mut ctx, 0x09, v);
    assert!(!ctx.events.contains(&Event::PowerOff));
}

#[test]
fn cw2217_reports_percent() {
    let (mut c, mut ctx) = fresh::<Cw2217>();
    let mut w = [0u8; 2];
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0xA0);
    assert_eq!(r1(&mut c, &mut ctx, 0xA7) & 0x0C, 0x0C);
    ctx.battery = Battery { percent: 15, usb: false };
    assert!(c.read(&mut ctx, 0x04, &mut w));
    assert_eq!(w[0], 15);
    assert!(c.read(&mut ctx, 0x02, &mut w));
    let mv = (((u16::from_be_bytes(w) & 0x3FFF) as u32) * 5 + 8) / 16;
    assert!((3301..4250).contains(&mv));
    w1(&mut c, &mut ctx, 0x0B, 0x80 | 5); // UPDATE_FLAG + alert, kept
    assert_eq!(r1(&mut c, &mut ctx, 0x0B), 0x80 | 5);
}

/// kodeOS's power_ao turns the cell's voltage into the percentage it shows,
/// through the board's curve (kbsp_cell.h); this is that function.
fn kodeos_soc_from_ocv(mv: i32) -> u32 {
    if mv <= CELL_OCV_MV[0] as i32 {
        return 0;
    }
    for i in 1..CELL_OCV_MV.len() {
        if mv < CELL_OCV_MV[i] as i32 {
            let span = CELL_OCV_MV[i] as i32 - CELL_OCV_MV[i - 1] as i32;
            let rise = CELL_OCV_PCT[i] as i32 - CELL_OCV_PCT[i - 1] as i32;
            let into = mv - CELL_OCV_MV[i - 1] as i32;
            return (CELL_OCV_PCT[i - 1] as i32 + (into * rise + span / 2) / span) as u32;
        }
    }
    100
}

/// The slider's percentage is the one kodeOS shows once it has settled: the
/// cell's voltage (the gauge's VCELL, 312.5 uV a step) is on kodeOS's curve.
#[test]
fn the_cell_voltage_reads_as_the_slider_on_kodeos_curve() {
    let (mut c, mut ctx) = fresh::<Cw2217>();
    let mut bad = vec![];
    for pct in 0..=100u8 {
        ctx.battery = Battery { percent: pct, usb: false };
        let mut w = [0u8; 2];
        assert!(c.read(&mut ctx, 0x02, &mut w));
        let mv = (u16::from_be_bytes(w) as u32 * 5 / 16) as i32;
        if kodeos_soc_from_ocv(mv) != pct as u32 {
            bad.push((pct, mv, kodeos_soc_from_ocv(mv)));
        }
    }
    assert!(bad.is_empty(), "slider %, mV, kodeOS shows: {bad:?}");
}

#[test]
fn es8311_registers() {
    let (mut c, mut ctx) = fresh::<Es8311>();
    let r = |c: &mut Es8311, ctx: &mut Ctx, reg| r1(c, ctx, reg);
    assert_eq!([r(&mut c, &mut ctx, 0xFD), r(&mut c, &mut ctx, 0xFE)], [0x83, 0x11]);
    w1(&mut c, &mut ctx, 0xFD, 0x00);
    assert_eq!(r(&mut c, &mut ctx, 0xFD), 0x83, "read-only");
    // The defaults, which a write of 1 to INI_REG brings back; a digital reset does not.
    assert_eq!([r(&mut c, &mut ctx, 0x0D), r(&mut c, &mut ctx, 0x13), r(&mut c, &mut ctx, 0x1C)], [0xFC, 0x40, 0x4C]);
    w1(&mut c, &mut ctx, 0x32, 0xBF);
    w1(&mut c, &mut ctx, 0x00, 0x1F);
    assert_eq!(r(&mut c, &mut ctx, 0x32), 0xBF);
    w1(&mut c, &mut ctx, 0x00, 0x80);
    assert_eq!(r(&mut c, &mut ctx, 0xFC), 0x70, "its state machine is on");
    w1(&mut c, &mut ctx, 0xFA, 0x01);
    assert_eq!([r(&mut c, &mut ctx, 0x32), r(&mut c, &mut ctx, 0x00), r(&mut c, &mut ctx, 0xFA)], [0, 0x1F, 1]);
}

/// An ES8311 on, 48 kHz and 16 bits in stereo, and then @more. The master
/// clock is on its own pin, and its ADC and its DAC are at 0 dB.
fn es8311(ctx: &mut Ctx, more: &[(u8, u8)]) -> Es8311 {
    let mut c = Es8311::default();
    let on = [
        (0x01, 0x3F),
        (0x09, 0x0C),
        (0x0A, 0x0C),
        (0x00, 0x80),
        (0x17, 0xBF),
        (0x32, 0xBF),
        (0x0E, 0x02),
        (0x12, 0x00),
        (0x14, 0x1A),
        (0x0D, 0x01),
        (0x1C, 0x6A),
        (0x1B, 0x0A),
    ];
    c.frames(48000, 32);
    on.iter().chain(more).for_each(|(r, v)| w1(&mut c, ctx, *r, *v));
    for _ in 0..48000 {
        c.adc(0.0, 0.0);
    }
    c
}

fn db(v: f64) -> f64 {
    20.0 * v.abs().log10()
}

/// The peak of the last of @n samples of a 1 kHz tone at @peak through @f.
fn peak_of(n: usize, peak: f64, mut f: impl FnMut(f64) -> f64) -> f64 {
    let tone = |i: usize| peak * (std::f64::consts::TAU * i as f64 / 48.0).sin();
    (0..n).map(|i| (i, f(tone(i)))).filter(|(i, _)| i + 96 >= n).fold(0.0, |m: f64, (_, v)| m.max(v.abs()))
}

#[test]
fn es8311_plays_only_with_all_that_its_dac_needs() {
    let ctx = &mut Ctx::default();
    assert_eq!(es8311(ctx, &[]).dac(0.5, 0.25), 0.5);
    let off = [
        (0x00, 0x00),
        (0x00, 0x90),
        (0x00, 0x88),
        (0x00, 0x81),
        (0x01, 0x1F),
        (0x01, 0x2F),
        (0x01, 0x3B),
        (0x01, 0x3E),
        (0x0D, 0x81),
        (0x0D, 0x41),
        (0x0D, 0x09),
        (0x0D, 0x05),
        (0x0D, 0x00),
        (0x12, 0x02),
        (0x31, 0x40),
        (0x31, 0x20),
        (0x09, 0x4C),
    ];
    for one in off {
        assert_eq!(es8311(ctx, &[one]).dac(0.5, 0.25), 0.0, "{one:02x?}");
    }
    // What is only the ADC's does not matter to it; and MCLK may be the bit clock.
    for one in [(0x00, 0x82), (0x00, 0x84), (0x01, 0x35), (0x01, 0xB5), (0x01, 0x95), (0x0D, 0x31), (0x0E, 0x7A)] {
        assert_eq!(es8311(ctx, &[one]).dac(0.5, 0.25), 0.5, "{one:02x?}");
    }
}

#[test]
fn es8311_dac_s_slot_phase_volume_and_word() {
    let ctx = &mut Ctx::default();
    assert_eq!(es8311(ctx, &[(0x09, 0x8C)]).dac(0.5, 0.25), 0.25, "the right slot");
    assert_eq!(es8311(ctx, &[(0x09, 0x2C)]).dac(0.5, 0.25), 0.25, "LRCK the other way round");
    assert_eq!(es8311(ctx, &[(0x09, 0xAC)]).dac(0.5, 0.25), 0.5, "both");
    assert_eq!(es8311(ctx, &[(0x31, 0x10)]).dac(0.5, 0.25), -0.5);
    let small = 1.0 / 65536.0;
    assert_eq!(es8311(ctx, &[]).dac(small, 0.0), 0.0, "of 17 bits, and it reads 16");
    assert_eq!(es8311(ctx, &[(0x09, 0x00)]).dac(small, 0.0), small, "it reads 24");
    let at = |ctx: &mut Ctx, v: u8| db(es8311(ctx, &[(0x32, v)]).dac(0.5, 0.0) / 0.5);
    assert!(
        (at(ctx, 0xBE) + 0.5).abs() < 0.01 && (at(ctx, 0xC1) - 1.0).abs() < 0.01 && (at(ctx, 0) + 95.5).abs() < 0.01
    );
    assert_eq!(es8311(ctx, &[(0x32, 0xFF)]).dac(0.5, 0.0), 1.0, "+32 dB: it clips");
}

#[test]
fn es8311_soft_ramp_takes_its_time() {
    let ctx = &mut Ctx::default();
    // Code 4: 0.25 dB every 32 samples. Down 6 dB, 24 steps.
    let mut c = es8311(ctx, &[(0x37, 0x48), (0x32, 0xBF - 12)]);
    let v: Vec<f64> = (0..1000).map(|_| db(c.dac(0.5, 0.0) / 0.5)).collect();
    assert!((v[31 + 32 * 11] + 3.0).abs() < 0.01, "{}", v[383]);
    assert!((v[31 + 32 * 23] + 6.0).abs() < 0.01 && v[31 + 32 * 23] == v[999]);
}

#[test]
fn es8311_drc_and_alc_bring_the_sound_between_their_levels() {
    let ctx = &mut Ctx::default();
    // Windows of 128 samples, between -12 and -9.3 dBFS.
    let drc = |ctx: &mut Ctx, top: u8, peak: f64| {
        let mut c = es8311(ctx, &[(0x35, 0xA7), (0x34, 0x86), (0x32, top)]);
        db(peak_of(96_000, peak, |v| c.dac(v, 0.0)))
    };
    assert!((-12.3..=-9.0).contains(&drc(ctx, 0xFF, 0.05)), "a soft one, up");
    assert!((-12.3..=-9.0).contains(&drc(ctx, 0xFF, 0.9)), "a loud one, down");
    assert!((drc(ctx, 0xBF, 0.05) - db(0.05)).abs() < 0.1, "never over the volume");
    let mut c = es8311(ctx, &[(0x19, 0xA7), (0x18, 0x86), (0x17, 0xFF)]);
    let pga = 10f64.powf(-1.5);
    assert!((-12.4..=-9.0).contains(&db(peak_of(96_000, 0.05 * pga, |v| c.adc(v, 0.0)))));
}

#[test]
fn es8311_adc_s_gains() {
    let ctx = &mut Ctx::default();
    let mut at = |more: &[(u8, u8)]| {
        let mut c = es8311(ctx, more);
        db(peak_of(4800, 0.001, |v| c.adc(v, 0.0)) / 0.001)
    };
    assert!((at(&[]) - 30.0).abs() < 0.1);
    assert!((at(&[(0x14, 0x13)]) - 9.0).abs() < 0.1, "PGA");
    assert!((at(&[(0x16, 0x02)]) - 18.0).abs() < 0.1, "ADC_SCALE");
    assert!((at(&[(0x17, 0xC1)]) - 31.0).abs() < 0.1, "ADC_VOLUME");
    // The guide's settings for 12 MHz and 48 kHz: another OSR, and the scale that makes up for it.
    assert!((at(&[(0x03, 0x19), (0x16, 0x01)]) - 30.0).abs() < 3.1);
}

#[test]
fn es8311_a_recording_starts_with_a_step() {
    let ctx = &mut Ctx::default();
    let mut c = es8311(ctx, &[(0x0E, 0x6A)]);
    assert_eq!(c.adc(0.0, 0.0), 0.0);
    w1(&mut c, ctx, 0x0E, 0x02);
    let mut rms = |from: usize, to: usize| {
        db(((from..to).map(|_| c.adc(0.0, 0.0).powi(2)).sum::<f64>() / (to - from) as f64).sqrt())
    };
    // Kode measured -12 dBFS from 32 to 118 ms, and then -56 with its room.
    rms(0, 32 * 48);
    let step = rms(32 * 48, 118 * 48);
    assert!((-16.0..-8.0).contains(&step), "{step}");
    rms(118 * 48, 200 * 48);
    assert!(rms(200 * 48, 285 * 48) < -56.0);
}

#[test]
fn es8311_automute_and_its_flag() {
    let ctx = &mut Ctx::default();
    // Under -30 dBFS for 2048 samples, 28 dB less.
    let mut c = es8311(ctx, &[(0x18, 0x40), (0x1A, 0x0F), (0x1B, 0xEA), (0x14, 0x10)]);
    assert!((db(peak_of(4800, 0.01, |v| c.adc(v, 0.0))) + 68.0).abs() < 0.1);
    assert_eq!(r1(&mut c, ctx, 0xFC) & 2, 2);
    assert!((db(peak_of(480, 0.5, |v| c.adc(v, 0.0))) + 6.0).abs() < 0.1);
    assert_eq!(r1(&mut c, ctx, 0xFC) & 2, 0);
}

#[test]
fn es8311_what_the_p4_reads() {
    let ctx = &mut Ctx::default();
    let mut read = |more: &[(u8, u8)]| es8311(ctx, more).slots(0.5, 0.25, 0.125);
    let sel = [[0.5, 0.5], [0.5, 0.0], [0.0, 0.5], [0.0, 0.0], [0.25, 0.5], [0.5, 0.125], [0.25, 0.125], [0.0, 0.0]];
    for (n, two) in sel.into_iter().enumerate() {
        assert_eq!(read(&[(0x44, (n as u8) << 4)]), two, "ADCDAT_SEL {n}");
    }
    assert_eq!(read(&[(0x44, 0x10), (0x0A, 0x2C)]), [0.0, 0.5], "LRCK the other way round");
    for off in [(0x0A, 0x4C), (0x07, 0x10), (0x00, 0x00)] {
        assert_eq!(read(&[off]), [0.0; 2], "{off:02x?}");
    }
}

#[test]
fn es8311_says_what_is_odd_once_it_settles() {
    let mut ctx = Ctx { now_us: 1_000, ..Default::default() };
    let mut odd = |out: bool, more: &[(u8, u8)]| {
        let mut c = es8311(&mut ctx, more);
        assert_eq!(c.odd(50_000, out), None, "it may be half set up");
        let what = c.odd(200_000, out);
        assert_eq!(what.and(c.odd(300_000, out)), None, "once");
        what.unwrap_or("")
    };
    assert_eq!((odd(true, &[]), odd(false, &[])), ("", ""));
    // From the bit clock, 32 a frame: times 8 is 256, and that is the least.
    assert_eq!(odd(true, &[(0x01, 0xBF), (0x02, 0x18)]), "");
    assert!(odd(true, &[(0x01, 0xBF), (0x02, 0x10)]).contains("dividers"));
    assert!(odd(true, &[(0x05, 0x0E)]).contains("dividers"), "no MCLK does with 15");
    assert!(odd(true, &[(0x12, 0x02)]).contains("DAC off"));
    assert!(odd(true, &[(0x37, 0x00)]).contains("equalizer"));
    assert!(odd(true, &[(0x00, 0xC0)]).contains("master"));
    assert!(odd(false, &[(0x14, 0x5A)]).contains("digital microphone"));
    assert!(odd(false, &[(0x14, 0x0A)]).contains("not selected"));
    assert!(odd(false, &[(0x03, 0x0A)]).contains("ADC_OSR"));
    // The P4 restarted, and the codec stays as it was: off.
    let mut later = Ctx { now_us: 9_000_000, ..Default::default() };
    assert!(es8311(&mut later, &[(0x12, 0x02)]).odd(200_000, true).unwrap().contains("DAC off"));
}

// ---- The board: what esp-emu's I2C transactions reach -----------------------

#[test]
fn a_register_read_is_one_transaction_and_a_split_read_continues() {
    let mut board = Board::new();
    // The gauge's VERSION, then CHIP_ID 0xA7.. of the touch in two pieces, as
    // the legacy driver splits a read: the second carries no register.
    assert_eq!(board.i2c(0x64, &[0x00], 1, false), Some(vec![0xA0]));
    let first = board.i2c(0x15, &[0xA7], 2, false).unwrap();
    let rest = board.i2c(0x15, &[], 1, true).unwrap();
    assert_eq!([first, rest].concat(), vec![0xB7, 0x00, 0x01]);
}

#[test]
fn a_write_reaches_its_chip_and_a_probe_finds_only_the_board() {
    let mut board = Board::new();
    assert_eq!(board.i2c(0x30, &[0x00, 0x18], 0, false), Some(vec![]));
    assert_eq!(board.i2c(0x30, &[0x00], 1, false), Some(vec![0x18]));
    assert_eq!(board.i2c(0x20, &[], 0, false), Some(vec![])); // probe: ACK
    assert_eq!(board.i2c(0x6A, &[], 0, false), Some(vec![])); // the IMU
    assert_eq!(board.i2c(0x0D, &[], 0, false), None); // nothing at the QMC5883L's address
    let mut addrs = board.addrs();
    addrs.sort();
    assert_eq!(addrs, vec![0x15, 0x18, 0x20, 0x2C, 0x30, 0x5A, 0x64, 0x6A, 0x6B]);
}

#[test]
fn the_board_takes_the_page_s_buttons_touch_and_battery() {
    let mut board = Board::new();
    board.set_buttons(BTN_LEFT);
    assert_eq!(board.i2c(0x20, &[0x00], 1, false), Some(vec![!(1u8 << 2)]));
    board.set_touch(true, 10, 20);
    assert_eq!(board.i2c(0x15, &[0x02], 1, false), Some(vec![1]));
    assert_eq!(board.i2c(0x20, &[0x00], 1, false).unwrap()[0] & 0x40, 0); // INT on P6
    board.set_battery(42, false);
    assert_eq!(board.i2c(0x64, &[0x04], 1, false), Some(vec![42]));
}

#[test]
fn what_the_chips_do_comes_out_as_events() {
    let mut board = Board::new();
    board.take_events();
    board.i2c(0x30, &[0x00, 0x18], 0, false); // KTD2026 awake
    board.i2c(0x30, &[0x08, 39], 0, false); // red at full scale
    board.i2c(0x30, &[0x04, 0x01 << 4], 0, false);
    assert_eq!(board.take_events(), vec![Event::Led { ua: [5000, 0, 0], most_ua: 5000 }]);
    assert!(board.take_events().is_empty());
}

// ---- QMI8658A ----------------------------------------------------------------

fn imu_up() -> (Qmi8658a, Ctx) {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    // kdrv_qmi8658_create(): sensors off, CTRL1, +-8 g and +-512 dps at 896.8 Hz, no filter, the CTRL9 handshake, both on.
    w1(&mut c, &mut ctx, 0x08, 0x00);
    w1(&mut c, &mut ctx, 0x02, 0x58);
    w1(&mut c, &mut ctx, 0x03, 0x23);
    w1(&mut c, &mut ctx, 0x04, 0x53);
    w1(&mut c, &mut ctx, 0x06, 0x00);
    w1(&mut c, &mut ctx, 0x09, 0x80);
    w1(&mut c, &mut ctx, 0x08, 0x03);
    (c, ctx)
}

fn imu_burst(c: &mut Qmi8658a, ctx: &mut Ctx) -> [i32; 7] {
    let mut raw = [0u8; 14];
    assert!(c.read(ctx, 0x33, &mut raw));
    let w = |i: usize| i16::from_le_bytes([raw[i], raw[i + 1]]) as i32;
    [w(0), w(2), w(4), w(6), w(8), w(10), w(12)]
}

#[test]
fn qmi8658a_identity_and_configuration_read_back() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x05);
    assert_eq!(r1(&mut c, &mut ctx, 0x02), 0x20, "CTRL1 resets big-endian with no auto-increment");
    let (mut c, mut ctx) = imu_up();
    for (reg, v) in [(0x02, 0x58), (0x03, 0x23), (0x04, 0x53), (0x06, 0x00), (0x09, 0x80), (0x08, 0x03)] {
        assert_eq!(r1(&mut c, &mut ctx, reg), v, "register {reg:#04x}");
    }
    assert_eq!(c.addr(), 0x6A);
}

#[test]
fn qmi8658a_at_rest_flat_reads_one_g_on_z_in_the_scale_the_driver_chose() {
    let (mut c, mut ctx) = imu_up();
    let [t, ax, ay, az, gx, gy, gz] = imu_burst(&mut c, &mut ctx);
    assert_eq!((ax, ay, az), (0, 0, 4096), "+-8 g is 4096 LSB/g");
    assert_eq!((gx, gy, gz), (0, 0, 0));
    assert_eq!(t, 30 * 256, "30.0 C in 8.8 fixed point");
}

#[test]
fn qmi8658a_converts_motion_with_each_scale_and_clips_to_sixteen_bits() {
    let (mut c, mut ctx) = imu_up();
    ctx.motion.accel_mg = [-500, 250, 8500];
    ctx.motion.gyro_mdps = [90_000, -45_000, 600_000];
    let [_, ax, ay, az, gx, gy, gz] = imu_burst(&mut c, &mut ctx);
    assert_eq!((ax, ay), (-2048, 1024));
    assert_eq!(az, 32767, "8.5 g is past +-8 g: clipped");
    assert_eq!((gx, gy), (90 * 64, -45 * 64), "+-512 dps is 64 LSB/dps");
    assert_eq!(gz, 32767, "600 dps is past +-512: clipped");
    w1(&mut c, &mut ctx, 0x03, 0x03); // +-2 g
    ctx.motion.accel_mg = [0, 0, 1000];
    assert_eq!(imu_burst(&mut c, &mut ctx)[3], 16384);
}

#[test]
fn qmi8658a_a_sensor_that_is_off_reads_zero() {
    let (mut c, mut ctx) = imu_up();
    ctx.motion.gyro_mdps = [10_000; 3];
    w1(&mut c, &mut ctx, 0x08, 0x01); // accelerometer alone
    let d = imu_burst(&mut c, &mut ctx);
    assert_eq!((d[3], d[4], d[5], d[6]), (4096, 0, 0, 0));
    w1(&mut c, &mut ctx, 0x08, 0x00);
    assert_eq!(imu_burst(&mut c, &mut ctx), [0; 7], "the part at rest");
}

#[test]
fn qmi8658a_left_big_endian_without_auto_increment_a_burst_is_one_byte_repeated() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    w1(&mut c, &mut ctx, 0x08, 0x03);
    let mut raw = [0u8; 6];
    assert!(c.read(&mut ctx, 0x33, &mut raw));
    assert!(raw.iter().all(|&b| b == raw[0]), "what the driver's read-back of CTRL1 is there to catch");
}

#[test]
fn qmi8658a_ctrl9_commands_report_done_on_statusint_until_acknowledged() {
    let (mut c, mut ctx) = imu_up();
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0);
    w1(&mut c, &mut ctx, 0x0A, 0x04); // RST_FIFO
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0x80);
    w1(&mut c, &mut ctx, 0x0A, 0x00); // acknowledge
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0);
}

#[test]
fn qmi8658a_self_test_ends_after_its_stimulus_and_leaves_the_shift_for_the_driver_to_judge() {
    for (reg, st, lsb_per_unit, floor) in [(0x03u8, 0x23u8, 2048.0, 0.2), (0x04, 0x53, 16.0, 300.0)] {
        let (mut c, mut ctx) = imu_up();
        w1(&mut c, &mut ctx, 0x08, 0x00);
        w1(&mut c, &mut ctx, reg, st | 0x80);
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 0, "not yet");
        ctx.now_us += 3_000;
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 1);
        w1(&mut c, &mut ctx, reg, st); // the driver clears the trigger ...
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 0, "... and the flag falls");
        let mut dv = [0u8; 6]; // ... and reads what moved
        assert!(c.read(&mut ctx, 0x51, &mut dv));
        let shift = i16::from_le_bytes([dv[0], dv[1]]) as f64 / lsb_per_unit;
        assert!(shift > floor, "shift {shift} must pass the driver's floor {floor}");
        assert_eq!(dv[0..2], dv[2..4]);
    }
}

#[test]
fn qmi8658a_fifo_fills_at_a_kilohertz_and_gives_out_the_oldest_sample() {
    let (mut c, mut ctx) = imu_up();
    w1(&mut c, &mut ctx, 0x08, 0x01);
    w1(&mut c, &mut ctx, 0x14, 0x00);
    w1(&mut c, &mut ctx, 0x0A, 0x04);
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    w1(&mut c, &mut ctx, 0x14, 0x0D);
    let mut cnt = [0u8; 2];
    assert!(c.read(&mut ctx, 0x15, &mut cnt));
    assert_eq!(cnt, [0, 0], "empty when armed");
    ctx.now_us += 20_000;
    assert!(c.read(&mut ctx, 0x15, &mut cnt));
    assert_eq!(cnt[0], 60, "20 samples are 60 words");
    // The driver reads the FIFO with auto-increment off: every byte is FIFO_DATA.
    w1(&mut c, &mut ctx, 0x02, 0x18);
    let mut s = [0u8; 6];
    assert!(c.read(&mut ctx, 0x17, &mut s));
    assert_eq!(i16::from_le_bytes([s[4], s[5]]), 4096);
    ctx.now_us += 1_000_000;
    assert!(c.read(&mut ctx, 0x15, &mut cnt));
    assert_eq!(u16::from_le_bytes([cnt[0], cnt[1] & 3]), 128 * 3 - 3, "128 samples at most, one taken");
}

// ---- QMC5883P ----------------------------------------------------------------

fn mag_up() -> (Qmc5883p, Ctx) {
    let (mut c, mut ctx) = fresh::<Qmc5883p>();
    // kdrv_qmc5883p_create(): the signs, then the range, then the mode
    w1(&mut c, &mut ctx, 0x29, 0x06);
    w1(&mut c, &mut ctx, 0x0B, 0x00);
    w1(&mut c, &mut ctx, 0x0A, 0x07); // continuous, 50 Hz (standby(false))
    (c, ctx)
}

fn mag_read(c: &mut Qmc5883p, ctx: &mut Ctx) -> [i32; 3] {
    let mut raw = [0u8; 6];
    assert!(c.read(ctx, 0x01, &mut raw));
    [0, 2, 4].map(|i| i16::from_le_bytes([raw[i], raw[i + 1]]) as i32)
}

#[test]
fn qmc5883p_identity_is_at_zero_not_the_l_parts_layout() {
    let (mut c, mut ctx) = fresh::<Qmc5883p>();
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x80);
    assert_eq!(c.addr(), 0x2C);
}

#[test]
fn qmc5883p_nothing_is_ready_in_suspend_and_one_conversion_after_the_mode_is_set() {
    let (mut c, mut ctx) = fresh::<Qmc5883p>();
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    ctx.now_us += 100_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0, "kdrv parks the part suspended");
    w1(&mut c, &mut ctx, 0x0A, 0x07);
    assert_eq!(r1(&mut c, &mut ctx, 0x09) & 1, 0, "the first conversion is not done");
    ctx.now_us += 21_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 1);
}

#[test]
fn qmc5883p_field_comes_out_as_milligauss_at_the_default_range() {
    let (mut c, mut ctx) = mag_up();
    ctx.now_us += 25_000;
    ctx.motion.mag_mg = [-1234, 250, -380];
    assert_eq!(mag_read(&mut c, &mut ctx), [-1234, 250, -380], "+-30 G is 1000 LSB/G: a count is a milligauss");
}

#[test]
fn qmc5883p_a_field_past_the_range_sets_overflow_and_the_range_bits_change_the_scale() {
    let (mut c, mut ctx) = mag_up();
    ctx.now_us += 25_000;
    ctx.motion.mag_mg = [31_000, 0, 0];
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0x03, "ready, and overflowed");
    ctx.motion.mag_mg = [29_000, 0, 0];
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0x01);
    w1(&mut c, &mut ctx, 0x0B, 0x08); // +-8 G
    ctx.motion.mag_mg = [1000, -2000, 0];
    assert_eq!(mag_read(&mut c, &mut ctx), [3750, -7500, 0]);
    ctx.motion.mag_mg = [9000, 0, 0];
    assert_eq!(r1(&mut c, &mut ctx, 0x09) & 2, 2);
}

#[test]
fn qmc5883p_self_test_shifts_the_next_data_then_parks_the_part() {
    let (mut c, mut ctx) = mag_up();
    ctx.now_us += 25_000;
    let before = mag_read(&mut c, &mut ctx);
    w1(&mut c, &mut ctx, 0x0B, 0x40);
    ctx.now_us += 10_000;
    let on = mag_read(&mut c, &mut ctx);
    // kdrv: delta = on - before, then X negated (datasheet 7.3): all three come out positive.
    assert!(-(on[0] - before[0]) > 0 && on[1] - before[1] > 0 && on[2] - before[2] > 0);
    assert_eq!(r1(&mut c, &mut ctx, 0x0A) & 3, 0, "the part drops to suspend once the self-test's data is out");
    assert_eq!(r1(&mut c, &mut ctx, 0x0B) & 0x40, 0, "and the bit clears itself");
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    w1(&mut c, &mut ctx, 0x0A, 0x07);
    ctx.now_us += 25_000;
    assert_eq!(mag_read(&mut c, &mut ctx), before, "back to what it measures");
}

#[test]
fn qmc5883p_soft_reset_puts_it_back_as_powered() {
    let (mut c, mut ctx) = mag_up();
    w1(&mut c, &mut ctx, 0x0B, 0x80);
    assert_eq!(r1(&mut c, &mut ctx, 0x0A), 0);
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x80);
}

#[test]
fn the_board_answers_at_the_two_motion_addresses_and_takes_the_motion_the_page_sets() {
    let mut b = Board::new();
    let addrs = b.addrs();
    assert!(addrs.contains(&0x6A) && addrs.contains(&0x2C));
    assert!(!addrs.contains(&0x0D), "the QMC5883L's address stays a NACK: kdrv_qmc5883p_stray() looks there");
    assert_eq!(b.i2c(0x6A, &[0x00], 1, false), Some(vec![0x05]));
    b.set_motion(Motion { accel_mg: [1000, 0, 0], ..Motion::default() });
    b.i2c(0x6A, &[0x02, 0x58], 0, false);
    b.i2c(0x6A, &[0x03, 0x23], 0, false);
    b.i2c(0x6A, &[0x08, 0x01], 0, false);
    let d = b.i2c(0x6A, &[0x33], 14, false).unwrap();
    assert_eq!(i16::from_le_bytes([d[2], d[3]]), 4096);
}
