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

/// The motion sensors with no noise and no magnets by them: those have tests of their own.
fn fresh<C: Chip + Default>() -> (C, Ctx) {
    let mut ctx = Ctx { perfect: true, ..Ctx::default() };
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

/// The expander's buttons, as `BTN_*`, with no bounce.
fn press(c: &mut Tca6408a, ctx: &mut Ctx, mask: u8) {
    for b in [BTN_BOT, BTN_LEFT, BTN_RIGHT, BTN_UP, BTN_DOWN] {
        c.set_button(ctx, b, mask & b != 0);
    }
}

#[test]
fn tca_button_press_pulls_int_low_until_read() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x7F); // nothing pressed: pulled up, but P7
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), None); // at rest, as it was
    press(&mut c, &mut ctx, BTN_BOT | BTN_UP);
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
    assert!(!c.screen_power(), "P7 is pulled down until it is driven");
    w1(&mut c, &mut ctx, 0x03, 0x7F); // P7 an output: the panel's VCI_EN
    assert!(c.screen_power(), "the output port comes up high");
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 0x80, 0x80, "an output reads its pin");
    w1(&mut c, &mut ctx, 0x01, 0x00);
    assert!(!c.screen_power());
    assert_eq!(r1(&mut c, &mut ctx, 0x03), 0x7F);
    assert_eq!(r1(&mut c, &mut ctx, 0x01), 0x00);
}

#[test]
fn tca_stays_on_one_register_and_the_bus_s_next_read_too() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    assert!(c.write(&mut ctx, 0x02, &[0x11, 0x22]));
    let mut v = [0u8; 3];
    assert!(c.read(&mut ctx, 0x02, &mut v));
    assert_eq!(v, [0x22; 3]);
    let mut b = Board::new();
    b.i2c(0x20, &[0x03, 0x7F], 0, false);
    assert_eq!(b.i2c(0x20, &[], 2, false), Some(vec![0x7F, 0x7F]), "the last command is kept");
}

#[test]
fn tca_inverts_inputs_only_and_that_raises_nothing() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    w1(&mut c, &mut ctx, 0x03, 0x7F);
    ctx.events.clear();
    w1(&mut c, &mut ctx, 0x02, 0xFF);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), None);
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x80);
    press(&mut c, &mut ctx, BTN_BOT);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false));
    assert_eq!(r1(&mut c, &mut ctx, 0x00), 0x81);
}

#[test]
fn tca_int_is_let_go_by_the_pin_going_back_and_only_the_input_port_s_read() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    press(&mut c, &mut ctx, BTN_UP);
    r1(&mut c, &mut ctx, 0x01);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false));
    press(&mut c, &mut ctx, 0);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(true));
}

#[test]
fn tca_an_output_raises_nothing_until_it_is_an_input_again() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    w1(&mut c, &mut ctx, 0x03, 0x7F);
    r1(&mut c, &mut ctx, 0x00); // P7 high, as it is driven
    ctx.events.clear();
    w1(&mut c, &mut ctx, 0x01, 0x00);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), None);
    w1(&mut c, &mut ctx, 0x03, 0xFF); // pulled down now, and last read high
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false));
}

#[test]
fn tca_a_pressed_button_wins_over_an_output() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    w1(&mut c, &mut ctx, 0x03, 0x00);
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 2, 2);
    press(&mut c, &mut ctx, BTN_UP);
    assert_eq!(r1(&mut c, &mut ctx, 0x00) & 2, 0, "shorted by the button");
}

#[test]
fn tca_refuses_a_command_that_is_not_a_register() {
    let mut b = Board::new();
    assert!(b.i2c(0x20, &[0x02, 0x15], 0, false).is_some());
    for command in [0x04, 0x06, 0x82] {
        assert_eq!(b.i2c(0x20, &[command, 0], 0, false), None);
        assert_eq!(b.i2c(0x20, &[command], 1, false), None);
    }
    assert_eq!(b.i2c(0x20, &[], 1, false), Some(vec![0x15]));
}

#[test]
fn the_bottom_button_rings_after_a_long_hold_only() {
    let falls = |hold_us: u64| {
        let mut b = Board::new();
        b.i2c(0x20, &[0], 1, false);
        b.set_buttons(BTN_BOT);
        b.set_now_us(hold_us);
        assert_eq!(b.i2c(0x20, &[0], 1, false).unwrap()[0] & 1, 0);
        b.set_buttons(0);
        // Read every 20 us for 10 ms: how many times it is seen pressed again.
        let mut was = 1;
        let mut again = 0;
        for i in 0..500 {
            b.set_now_us(hold_us + i * 20);
            let now = b.i2c(0x20, &[0], 1, false).unwrap()[0] & 1;
            again += (was == 1 && now == 0) as u32;
            was = now;
        }
        assert_eq!(was, 1);
        again
    };
    assert_eq!(falls(150_000), 0);
    assert!((8..=20).contains(&falls(1_000_000)));
}

#[test]
fn tca_its_reset_and_address_pins() {
    let (mut c, mut ctx) = fresh::<Tca6408a>();
    assert_eq!(c.addr(), 0x20);
    c.set_addr(true);
    assert_eq!(c.addr(), 0x21);
    w1(&mut c, &mut ctx, 0x03, 0x7F);
    press(&mut c, &mut ctx, BTN_UP);
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(false));
    c.set_reset(&mut ctx, true);
    assert!(!c.answers(&mut ctx) && !c.screen_power());
    assert_eq!(pin(&ctx, PIN_IOEXP_INT), Some(true), "let go");
    c.set_reset(&mut ctx, false);
    assert!(c.answers(&mut ctx));
    assert_eq!((c.addr(), r1(&mut c, &mut ctx, 0x03)), (0x21, 0xFF), "a pin is not a register");
}

// ---- CST820 -------------------------------------------------------------------

/// The touch with its start behind it.
fn touch_up() -> (Cst820, Ctx) {
    let (mut c, mut ctx) = fresh::<Cst820>();
    pass(&mut c, &mut ctx, 100);
    assert!(c.answers(&mut ctx));
    (c, ctx)
}

/// So many ms, as the emulator tells them; how many of them INT began to be low in.
fn pass(c: &mut Cst820, ctx: &mut Ctx, ms: u64) -> usize {
    let mut pulses = 0;
    for _ in 0..ms {
        ctx.now_us += 1000;
        let was = c.irq(ctx);
        c.tick(ctx);
        pulses += (!was && c.irq(ctx)) as usize;
    }
    pulses
}

fn frame(c: &mut Cst820, ctx: &mut Ctx) -> [u8; 6] {
    let mut f = [0; 6];
    assert!(c.read(ctx, 0x01, &mut f));
    f
}

/// The next reports, of 15.3 ms as it comes up.
const REPORT: u64 = 16;

#[test]
fn cst820_a_finger_is_reported_down_then_there_then_up_and_then_its_click() {
    let (mut c, mut ctx) = touch_up();
    let mut id = [0; 4];
    assert!(c.read(&mut ctx, 0xA7, &mut id));
    assert_eq!(id, [0xB7, 0x28, 0xC3, 0xFF]);
    c.set_touch(&mut ctx, true, 300, 401);
    pass(&mut c, &mut ctx, REPORT);
    assert_eq!(frame(&mut c, &mut ctx), [0, 1, 1, 0x2C, 1, 0x91]);
    pass(&mut c, &mut ctx, REPORT);
    assert_eq!(frame(&mut c, &mut ctx)[2], 0x81);
    pass(&mut c, &mut ctx, 2300);
    c.set_touch(&mut ctx, false, 0, 0);
    pass(&mut c, &mut ctx, REPORT);
    assert_eq!(frame(&mut c, &mut ctx), [0, 0, 0x41, 0x2C, 1, 0x91], "up, where it was");
    pass(&mut c, &mut ctx, REPORT);
    assert_eq!(frame(&mut c, &mut ctx), [5, 0, 0x41, 0x2C, 1, 0x91], "a click, however long");
}

#[test]
fn cst820_a_tap_shorter_than_a_scan_is_still_a_tap() {
    let (mut c, mut ctx) = touch_up();
    pass(&mut c, &mut ctx, 1);
    c.set_touch(&mut ctx, true, 10, 20);
    c.set_touch(&mut ctx, false, 10, 20);
    assert_eq!(pass(&mut c, &mut ctx, 60), 2, "it came, it went");
    assert_eq!(frame(&mut c, &mut ctx)[0], 5);
}

#[test]
fn cst820_int_pulses_for_what_irq_ctl_asks() {
    let pulses = |irq_ctl: u8, with_finger: bool| {
        let (mut c, mut ctx) = touch_up();
        assert_eq!(r1(&mut c, &mut ctx, 0xFA), 0x60, "each report and change, as it comes up");
        w1(&mut c, &mut ctx, 0xFA, irq_ctl);
        w1(&mut c, &mut ctx, 0xEE, 2); // a scan every 20 ms, and its pulse
        pass(&mut c, &mut ctx, 20);
        if with_finger {
            c.set_touch(&mut ctx, true, 5, 5);
        }
        let while_down = pass(&mut c, &mut ctx, 210);
        c.set_touch(&mut ctx, false, 5, 5);
        (while_down, pass(&mut c, &mut ctx, 210))
    };
    assert_eq!(pulses(0x40, true), (10, 0));
    assert_eq!(pulses(0x20, true), (1, 1));
    assert_eq!(pulses(0x10, true), (0, 1), "its click");
    assert_eq!(pulses(0x00, true), (0, 0));
    assert_eq!(pulses(0x60, false), (0, 0));
    assert_eq!(pulses(0x80, false), (10, 10), "the test, with nobody there");
}

#[test]
fn cst820_a_wider_pulse_of_int_makes_its_reports_slower() {
    // As the bench had it, and as it comes up.
    for (width, reports, low) in [(20, 36, 13), (1, 65, 1)] {
        let (mut c, mut ctx) = touch_up();
        w1(&mut c, &mut ctx, 0xED, width);
        c.set_touch(&mut ctx, true, 5, 5);
        pass(&mut c, &mut ctx, 20);
        let seen = pass(&mut c, &mut ctx, 1000);
        assert!(seen.abs_diff(reports) <= 3, "{seen} a second with {width}");
        while !c.irq(&ctx) {
            pass(&mut c, &mut ctx, 1);
        }
        let from = ctx.now_us;
        while c.irq(&ctx) {
            pass(&mut c, &mut ctx, 1);
        }
        assert_eq!((ctx.now_us - from) / 1000, low);
    }
}

#[test]
fn cst820_tells_a_slide_once_as_it_gets_there() {
    // MotionMask's bits to repeat it do nothing.
    for (to, code, mask) in [((200, 100), 1, 0), ((200, 300), 2, 2), ((100, 200), 3, 4), ((300, 200), 4, 0)] {
        let (mut c, mut ctx) = touch_up();
        w1(&mut c, &mut ctx, 0xEC, mask);
        w1(&mut c, &mut ctx, 0xFA, 0x10);
        c.set_touch(&mut ctx, true, 200, 200);
        pass(&mut c, &mut ctx, 20);
        let part = |n: i32| {
            let at = |to: i32| (200 + (to - 200) * n / 100) as u16;
            (at(to.0), at(to.1))
        };
        c.set_touch(&mut ctx, true, part(30).0, part(30).1);
        assert_eq!(pass(&mut c, &mut ctx, REPORT), 0, "30 pixels are not enough");
        let mut seen = vec![];
        for n in [31, 60, 100] {
            c.set_touch(&mut ctx, true, part(n).0, part(n).1);
            assert_eq!(pass(&mut c, &mut ctx, REPORT), (n == 31) as usize);
            seen.push(frame(&mut c, &mut ctx)[0]);
        }
        assert_eq!(seen, [code, 0, 0]);
        c.set_touch(&mut ctx, false, 0, 0);
        assert_eq!(pass(&mut c, &mut ctx, 50), 0);
        assert_eq!(frame(&mut c, &mut ctx)[0], 0, "no click");
    }
}

#[test]
fn cst820_waits_for_a_second_click_only_if_asked() {
    let (mut c, mut ctx) = touch_up();
    w1(&mut c, &mut ctx, 0xEC, 1);
    let tap = |c: &mut Cst820, ctx: &mut Ctx, after: u64| {
        c.set_touch(ctx, true, 200, 200);
        pass(c, ctx, 50);
        c.set_touch(ctx, false, 200, 200);
        pass(c, ctx, after);
        frame(c, ctx)[0]
    };
    assert_eq!(tap(&mut c, &mut ctx, 200), 0);
    assert_eq!(tap(&mut c, &mut ctx, 300), 0);
    pass(&mut c, &mut ctx, 70);
    assert_eq!(frame(&mut c, &mut ctx)[0], 0x0B);
    assert_eq!(tap(&mut c, &mut ctx, 370), 5, "nobody came");
}

#[test]
fn cst820_tells_two_fingers_and_makes_no_gesture_of_them() {
    let (mut c, mut ctx) = touch_up();
    w1(&mut c, &mut ctx, 0xFA, 0x20); // changes alone
    let mut told = |first, second| {
        c.set_fingers(&mut ctx, first, second);
        let pulses = pass(&mut c, &mut ctx, REPORT);
        let mut f = [0; 12];
        assert!(c.read(&mut ctx, 0x01, &mut f));
        (pulses, f)
    };
    let none = [0xFF; 4];
    let is = |fingers: u8, first: [u8; 4], second: [u8; 4]| {
        let mut f = [0; 12];
        f[1] = fingers;
        f[2..6].copy_from_slice(&first);
        f[8..].copy_from_slice(&second);
        f
    };
    assert_eq!(told(Some((10, 20)), None), (1, is(1, [0, 10, 0, 20], none)));
    assert_eq!(told(Some((10, 20)), Some((300, 257))), (1, is(2, [0x80, 10, 0, 20], [1, 44, 0x11, 1])));
    assert_eq!(told(Some((200, 20)), Some((100, 257))), (0, is(2, [0x80, 200, 0, 20], [0x80, 100, 0x11, 1])));
    assert_eq!(told(Some((200, 20)), None), (1, is(1, [0x80, 200, 0, 20], [0x40, 100, 0x11, 1])), "it goes");
    assert_eq!(told(Some((200, 20)), None), (0, is(1, [0x80, 200, 0, 20], none)));
    assert_eq!(told(None, None), (1, is(0, [0x40, 200, 0, 20], none)));
    assert_eq!(told(None, None).1[0], 0, "nor a click");
}

#[test]
fn cst820_wakes_the_host_with_a_gesture_while_it_sleeps() {
    let (mut c, mut ctx) = touch_up();
    w1(&mut c, &mut ctx, 0xFA, 0x10); // gestures alone
    w1(&mut c, &mut ctx, 0xFE, 0);
    pass(&mut c, &mut ctx, 2100);
    assert!(!c.answers(&mut ctx), "asleep after its 2 s");
    c.set_touch(&mut ctx, true, 100, 400);
    assert_eq!(pass(&mut c, &mut ctx, 50), 0, "a finger is no gesture");
    c.set_touch(&mut ctx, true, 100, 300);
    assert_eq!(pass(&mut c, &mut ctx, REPORT), 1);
    assert_eq!(frame(&mut c, &mut ctx), [1, 0, 0, 0, 0, 0], "and not where it is");
}

#[test]
fn cst820_sleeps_alone_and_a_finger_or_a_reset_wakes_it() {
    let (mut c, mut ctx) = touch_up();
    pass(&mut c, &mut ctx, 5000);
    assert!(c.answers(&mut ctx), "auto-sleep comes up off");
    w1(&mut c, &mut ctx, 0xF9, 2);
    w1(&mut c, &mut ctx, 0xFE, 0);
    pass(&mut c, &mut ctx, 2900);
    assert!(c.answers(&mut ctx));
    pass(&mut c, &mut ctx, 200);
    assert!(!c.answers(&mut ctx));
    c.set_touch(&mut ctx, true, 7, 7);
    assert!(pass(&mut c, &mut ctx, 20) > 0);
    assert!(c.answers(&mut ctx));
    assert_eq!(r1(&mut c, &mut ctx, 0xFE), 0, "its registers were kept");
    c.set_touch(&mut ctx, false, 7, 7);
    pass(&mut c, &mut ctx, 3200);
    assert!(!c.answers(&mut ctx));
    c.set_reset(&mut ctx, true);
    pass(&mut c, &mut ctx, 1);
    c.set_reset(&mut ctx, false);
    pass(&mut c, &mut ctx, 25);
    assert!(!c.answers(&mut ctx), "still starting");
    pass(&mut c, &mut ctx, 1);
    assert!(c.answers(&mut ctx));
    assert_eq!(r1(&mut c, &mut ctx, 0xA7), 0, "with nothing to say yet");
    pass(&mut c, &mut ctx, 74);
    assert_eq!([r1(&mut c, &mut ctx, 0xA7), r1(&mut c, &mut ctx, 0xFE)], [0xB7, 1]);
}

#[test]
fn cst820_deep_asleep_only_a_reset_wakes_it() {
    let (mut c, mut ctx) = touch_up();
    w1(&mut c, &mut ctx, 0xE5, 3);
    c.set_touch(&mut ctx, true, 7, 7);
    assert_eq!(pass(&mut c, &mut ctx, 500), 0);
    assert!(!c.answers(&mut ctx));
    c.set_reset(&mut ctx, true);
    c.set_reset(&mut ctx, false);
    pass(&mut c, &mut ctx, 120);
    assert!(c.answers(&mut ctx));
    assert_eq!(frame(&mut c, &mut ctx)[1], 1, "the finger never left");
}

#[test]
fn cst820_resets_itself_under_a_finger_if_it_is_asked_to() {
    let (mut c, mut ctx) = touch_up();
    c.set_touch(&mut ctx, true, 7, 7);
    pass(&mut c, &mut ctx, 20_000);
    assert!(c.answers(&mut ctx), "off as it comes up");
    c.set_touch(&mut ctx, false, 7, 7);
    pass(&mut c, &mut ctx, 20);
    w1(&mut c, &mut ctx, 0xFC, 2);
    c.set_touch(&mut ctx, true, 7, 7);
    pass(&mut c, &mut ctx, 2050);
    assert_eq!(r1(&mut c, &mut ctx, 0xA7), 0, "it starts again");
    pass(&mut c, &mut ctx, 100);
    assert_eq!(r1(&mut c, &mut ctx, 0xFC), 0);
}

#[test]
fn cst820_refuses_its_read_only_registers_and_tells_of_the_unknown() {
    let (mut c, mut ctx) = touch_up();
    w1(&mut c, &mut ctx, 0x02, 9);
    w1(&mut c, &mut ctx, 0xA7, 9);
    assert_eq!([r1(&mut c, &mut ctx, 0x02), r1(&mut c, &mut ctx, 0xA7)], [0, 0xB7]);
    assert!(ctx.events.is_empty());
    w1(&mut c, &mut ctx, 0x40, 9);
    w1(&mut c, &mut ctx, 0x41, 9);
    assert_eq!(ctx.events.iter().filter(|e| matches!(e, Event::Odd { chip: "CST820", .. })).count(), 1);
}

/// The haptic driver with these registers written, at 5 s, on a full cell or @percent of one.
fn aw(percent: u8, regs: &[(u8, u8)]) -> (Aw86233, Ctx) {
    let (mut c, mut ctx) = fresh::<Aw86233>();
    ctx.battery.percent = percent;
    ctx.cell.set(percent);
    ctx.now_us = 5_000_000;
    c.tick(&mut ctx);
    for &(r, v) in regs {
        w1(&mut c, &mut ctx, r, v);
    }
    (c, ctx)
}

/// Told by it: mV, mA, thousandths of g, and for how many ms it was driven.
type Buzz = (u16, u16, u16, u16);

fn buzzes(ctx: &mut Ctx) -> Vec<Buzz> {
    let of = |e| match e {
        Event::Haptic { mv, ma, mg, ms } => Some((mv, ma, mg, ms)),
        _ => None,
    };
    std::mem::take(&mut ctx.events).into_iter().filter_map(of).collect()
}

fn later(c: &mut Aw86233, ctx: &mut Ctx, ms: u64) {
    for _ in 0..ms {
        ctx.now_us += 1000;
        c.tick(ctx);
    }
}

/// @ms of a wave of @hz, of this peak, sent as the FIFO takes it, at 12 kHz.
fn stream(c: &mut Aw86233, ctx: &mut Ctx, hz: f64, peak: f64, ms: usize) -> Vec<Buzz> {
    let at = |i: usize| (peak * (std::f64::consts::TAU * hz * i as f64 / 12_000.0).sin()).round() as i8 as u8;
    let pcm: Vec<u8> = (0..ms * 12).map(at).collect();
    for burst in pcm.chunks(64) {
        while r1(c, ctx, 0x01) & 0x08 != 0 {
            later(c, ctx, 1);
        }
        assert!(c.write(ctx, 0x32, burst));
    }
    while r1(c, ctx, 0x3F) == 8 {
        later(c, ctx, 1);
    }
    buzzes(ctx)
}

const RTP: [(u8, u8); 3] = [(0x46, 0x02), (0x08, 0x01), (0x09, 0x01)];
/// What a code of 128 of 128 puts out with a full cell.
const FULL_V: f64 = 4.2;

fn close(got: f64, want: f64, by: f64) {
    assert!((got - want).abs() <= want.abs() * by, "{got}, not {want}");
}

fn odd(ctx: &Ctx) -> usize {
    ctx.events.iter().filter(|e| matches!(e, Event::Odd { chip: "AW86233", .. })).count()
}

#[test]
fn aw86233_comes_up_as_its_data_sheet_has_it() {
    let (mut c, mut ctx) = fresh::<Aw86233>();
    let mut first = [0; 8];
    assert!(c.read(&mut ctx, 0x07, &mut first));
    assert_eq!(first, [0x80, 0x04, 0, 1, 0, 0, 0, 0]);
    assert_eq!((r1(&mut c, &mut ctx, 0x57), r1(&mut c, &mut ctx, 0x69)), (0x23, 0x30));
    assert_eq!((r1(&mut c, &mut ctx, 0x01), r1(&mut c, &mut ctx, 0x3F)), (0x10, 0), "an empty FIFO, at rest");
    w1(&mut c, &mut ctx, 0x57, 9);
    w1(&mut c, &mut ctx, 0x07, 9);
    assert_eq!((r1(&mut c, &mut ctx, 0x57), r1(&mut c, &mut ctx, 0x07)), (0x23, 9));
    w1(&mut c, &mut ctx, 0x00, 0xAA);
    assert_eq!(r1(&mut c, &mut ctx, 0x07), 0x80);
}

#[test]
fn aw86233_the_motor_gets_to_what_its_maker_says() {
    // Its rated 1.8 Vrms, for a second: 1 g, and half of it well before the 50 ms it allows.
    let (mut c, mut ctx) = aw(100, &RTP);
    let told = stream(&mut c, &mut ctx, 240.0, 1.8 * 2f64.sqrt() / FULL_V * 128.0, 1000);
    let (mv, ma, mg, _) = told[told.len() / 2 + 10];
    close(mv as f64, 1800.0, 0.02);
    close(ma as f64, 83.0, 0.03);
    close(mg as f64, 1000.0, 0.02);
    let half = told.iter().position(|b| b.2 > 500).unwrap();
    assert!(half <= 1, "within 42 ms: {half}");
    assert!((1000..=1001).contains(&told.last().unwrap().3), "{:?}", told.last());
    // Then it rings, and it is said to be still, once.
    later(&mut c, &mut ctx, 1000);
    let rings = buzzes(&mut ctx);
    assert!(rings.iter().all(|b| b.0 == 0 && b.3 == 0) && rings.windows(2).all(|w| w[1].2 < w[0].2));
    assert_eq!(rings.last(), Some(&(0, 0, 0, 0)));
    assert!((3..8).contains(&rings.len()), "{}", rings.len());
}

#[test]
fn aw86233_moves_only_near_its_resonance() {
    let mg = |hz| {
        let (mut c, mut ctx) = aw(100, &RTP);
        let told = stream(&mut c, &mut ctx, hz, 64.0, 500);
        assert_eq!(odd(&ctx), 0);
        told[20].2
    };
    let (at, near, far) = (mg(240.0), mg(220.0), mg(170.0));
    assert!(near < at / 2 && near > at / 4 && far < at / 5, "{at} {near} {far}");
}

#[test]
fn aw86233_more_than_the_supply_is_cut() {
    let mv = |percent, gain, peak| {
        let (mut c, mut ctx) = aw(percent, &[(0x07, gain)]);
        RTP.iter().for_each(|&(r, v)| w1(&mut c, &mut ctx, r, v));
        stream(&mut c, &mut ctx, 240.0, peak, 200)[5].0 as f64 / 1000.0
    };
    close(mv(100, 0x80, 64.0), FULL_V / 2.0 / 2f64.sqrt(), 0.02);
    close(mv(0, 0x80, 64.0), 3.3 / 2.0 / 2f64.sqrt(), 0.02);
    // Twice as much, of what was already all: flat most of the time, and never over the supply.
    let cut = mv(100, 0xFF, 127.0);
    assert!(cut > 1.1 * FULL_V / 2f64.sqrt() && cut < FULL_V, "{cut}");
}

#[test]
fn aw86233_rtp_waits_for_its_first_sample_and_ends_with_the_last() {
    let (mut c, mut ctx) = aw(100, &RTP);
    later(&mut c, &mut ctx, 500);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), buzzes(&mut ctx).len()), (8, 0), "for ever");
    c.write(&mut ctx, 0x32, &[100; 1536]);
    assert_eq!(r1(&mut c, &mut ctx, 0x01), 0x08, "almost full");
    later(&mut c, &mut ctx, 100);
    assert_eq!(r1(&mut c, &mut ctx, 0x01), 0x10, "almost empty: 336 of 512");
    later(&mut c, &mut ctx, 30);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), r1(&mut c, &mut ctx, 0x01)), (0, 0x11), "done");
    assert_eq!((r1(&mut c, &mut ctx, 0x02), r1(&mut c, &mut ctx, 0x02)), (0x19, 0x11), "all of it, until it is read");
    let before = odd(&ctx);
    c.write(&mut ctx, 0x32, &[0; 64]);
    assert_eq!((before, odd(&ctx)), (1, 2), "a steady voltage; and samples when it is not on");
}

#[test]
fn aw86233_says_what_does_not_fit_and_what_is_parked() {
    let (mut c, mut ctx) = aw(100, &RTP);
    c.write(&mut ctx, 0x32, &[0; 2048]);
    assert_eq!(odd(&ctx), 0);
    c.write(&mut ctx, 0x32, &[0; 2]);
    assert_eq!(odd(&ctx), 1);
    w1(&mut c, &mut ctx, 0x46, 0x42); // STANDBY, in the middle of it
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 0);
    w1(&mut c, &mut ctx, 0x09, 1);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), odd(&ctx)), (0, 2));
}

#[test]
fn aw86233_auto_dynamic_sine() {
    let (mut c, mut ctx) = aw(100, &[(0x31, 0x04), (0x08, 0x01), (0x09, 0x01)]);
    let w = std::f64::consts::TAU * 240.0 / 48_000.0;
    let [sh, sl] = ((65536.0 * w.sin()) as u16).to_be_bytes();
    let [ch, cl] = ((65536.0 * w.cos()) as u16).to_be_bytes();
    for _ in 0..94 {
        c.write(&mut ctx, 0x32, &[sh, sl, ch, cl, 64]);
    }
    later(&mut c, &mut ctx, 300);
    let told = buzzes(&mut ctx);
    close(told[5].0 as f64 / 1000.0, FULL_V / 2.0 / 2f64.sqrt(), 0.02);
    assert!(told[6].2 > 600, "at the motor's pitch: {:?}", told[6]);
    assert!(told.iter().any(|b| (195..=197).contains(&b.3)), "94 halves of 240 Hz: {told:?}");
}

/// The memory with these waves, each from its first address on.
fn with_waves(c: &mut Aw86233, ctx: &mut Ctx, waves: &[&[u8]]) {
    let mut at = 0x800 + 1 + 4 * waves.len();
    let mut all = vec![0x01];
    for w in waves {
        all.extend([at as u16, (at + w.len() - 1) as u16].iter().flat_map(|a| a.to_be_bytes()));
        at += w.len();
    }
    waves.iter().for_each(|w| all.extend(*w));
    w1(c, ctx, 0x45, 0x77);
    c.write(ctx, 0x40, &[0x08, 0x00]);
    all.chunks(30).for_each(|v| assert!(c.write(ctx, 0x42, v)));
    c.write(ctx, 0x40, &[0x08, 0x00]);
    let mut back = vec![0; all.len()];
    assert!(c.read(ctx, 0x42, &mut back) && back == all);
    w1(c, ctx, 0x45, 0x73);
}

/// How long it plays this sequence: the registers from WAVCFG1 on.
fn sequence(regs: &[(u8, u8)], stop_at: Option<u64>) -> u16 {
    let (mut c, mut ctx) = aw(100, &[(0x46, 0x00)]);
    with_waves(&mut c, &mut ctx, &[&[50; 240], &[20; 480]]); // 10 and 20 ms at 24 kHz
    w1(&mut c, &mut ctx, 0x00, 0xAA); // which leaves the memory as it is
    w1(&mut c, &mut ctx, 0x08, 0x00);
    regs.iter().for_each(|&(r, v)| w1(&mut c, &mut ctx, r, v));
    w1(&mut c, &mut ctx, 0x09, 0x01);
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 7);
    later(&mut c, &mut ctx, stop_at.unwrap_or(400));
    if stop_at.is_some() {
        w1(&mut c, &mut ctx, 0x09, 0x02);
        later(&mut c, &mut ctx, 100);
    }
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 0);
    buzzes(&mut ctx).iter().map(|b| b.3).max().unwrap()
}

#[test]
fn aw86233_plays_the_waves_of_its_memory() {
    let near = |got: u16, want: u16| assert!(got.abs_diff(want) <= 1, "{got} ms, not {want}");
    near(sequence(&[], None), 10);
    near(sequence(&[(0x0B, 2)], None), 30);
    // The first one three times; then a wait of 6 of 64 samples, and the second.
    near(sequence(&[(0x12, 0x20), (0x16, 0x20), (0x0B, 0x86), (0x0C, 2)], None), 30 + 16 + 20);
    near(sequence(&[(0x0B, 2), (0x16, 0x01)], None), 60);
    // For ever, until it is told: at the end of the wave, or at once.
    near(sequence(&[(0x12, 0xF0)], Some(95)), 100);
    near(sequence(&[(0x16, 0x0F)], Some(95)), 100);
    near(sequence(&[(0x12, 0xF0), (0x08, 0x08)], Some(95)), 95);
}

#[test]
fn aw86233_a_wave_that_is_not_there_is_said_and_ends() {
    let (mut c, mut ctx) = aw(100, &[(0x08, 0x00), (0x12, 0xF0), (0x16, 0x0F), (0x09, 0x01)]);
    later(&mut c, &mut ctx, 10);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), odd(&ctx), buzzes(&mut ctx).len()), (0, 1, 0));
    let (mut c, mut ctx) = aw(100, &[(0x42, 0x01)]);
    assert_eq!((r1(&mut c, &mut ctx, 0x42), odd(&ctx)), (0, 1), "nor is its memory open");
}

/// As Kode's validation of the board plays it, for these half waves of each drive.
const CONT: [(u8, u8); 7] =
    [(0x46, 0x80), (0x08, 0x06), (0x18, 102), (0x19, 0x60), (0x1C, 0xE0), (0x1D, 0xE0), (0x1F, 0x5A)];

#[test]
fn aw86233_cont_follows_the_motor_and_finds_its_resonance() {
    for (start, det) in [(102, 0), (0x8D, 0), (102, 0x20)] {
        let (mut c, mut ctx) = aw(100, &CONT);
        w1(&mut c, &mut ctx, 0x18, start);
        w1(&mut c, &mut ctx, 0x17, 0x1E | det);
        w1(&mut c, &mut ctx, 0x09, 0x01);
        later(&mut c, &mut ctx, 100);
        assert_eq!(r1(&mut c, &mut ctx, 0x3F), 6);
        later(&mut c, &mut ctx, 300);
        let told = buzzes(&mut ctx);
        assert!(told[5].2 > 1000 && told[5].0 > 2200, "{:?}", told[5]);
        assert!(told.iter().any(|b| (195..=222).contains(&b.3)), "94 halves: {told:?}");
        let mut f0 = [0; 4];
        c.read(&mut ctx, 0x24, &mut f0);
        let hz = |i: usize| 384_000.0 / u16::from_be_bytes([f0[i], f0[i + 1]]) as f64;
        close(hz(2), 240.0, 0.001);
        assert!(if det > 0 { (hz(0) - 240.0).abs() < 0.2 } else { f0[0] == 0 });
    }
    // Not following it, at the 160 Hz of DRV_WIDTH, it hardly moves.
    let (mut c, mut ctx) = aw(100, &CONT);
    w1(&mut c, &mut ctx, 0x19, 150);
    w1(&mut c, &mut ctx, 0x1C, 0x60);
    w1(&mut c, &mut ctx, 0x09, 0x01);
    later(&mut c, &mut ctx, 200);
    assert!(buzzes(&mut ctx)[6].2 < 400);
}

#[test]
fn aw86233_brakes_the_motor() {
    let rings = |brk: u8| {
        let (mut c, mut ctx) = aw(100, &[(0x46, 0x02), (0x08, 0x01 | brk), (0x20, 16), (0x19, 0x60), (0x09, 0x01)]);
        stream(&mut c, &mut ctx, 240.0, 77.0, 300);
        later(&mut c, &mut ctx, 60);
        assert_eq!(r1(&mut c, &mut ctx, 0x3F), 0);
        buzzes(&mut ctx).last().unwrap().2
    };
    let (alone, braked) = (rings(0), rings(4));
    assert!(alone > 150 && braked < alone / 4, "{alone} {braked}");
}

#[test]
fn aw86233_measures_its_supply_and_the_motor() {
    let (mut c, mut ctx) = aw(100, &[(0x45, 0x77), (0x50, 0x00), (0x4F, 0x25)]);
    later(&mut c, &mut ctx, 3);
    let mut v = [0; 2];
    c.read(&mut ctx, 0x51, &mut v);
    close(
        6.1 * ((v[0] & 3) as f64 * 256.0 + v[1] as f64) / 1023.0,
        kodedot_chips::CELL_OCV_MV[kodedot_chips::CELL_OCV_MV.len() - 1] as f64 / 1000.0,
        0.002,
    );
    w1(&mut c, &mut ctx, 0x50, 0x3 << 3 | 5); // the motor, at a gain of 10
    w1(&mut c, &mut ctx, 0x4F, 0x25);
    later(&mut c, &mut ctx, 3);
    c.read(&mut ctx, 0x51, &mut v);
    close(610.0 * ((v[0] & 3) as f64 * 256.0 + v[1] as f64) / (1023.0 * 10.0), 21.0, 0.005);
}

/// Its pins, with waves of 10 and 20 ms at 24 kHz in its memory, and TRIG1 as a trigger.
fn triggers(regs: &[(u8, u8)]) -> (Aw86233, Ctx) {
    let (mut c, mut ctx) = aw(100, &[]);
    with_waves(&mut c, &mut ctx, &[&[50; 240], &[20; 480]]);
    w1(&mut c, &mut ctx, 0x45, 0x33);
    w1(&mut c, &mut ctx, 0x08, 0x00); // and no brake
    regs.iter().for_each(|&(r, v)| w1(&mut c, &mut ctx, r, v));
    (c, ctx)
}

/// For how long it plays from now on, in ms.
fn plays(c: &mut Aw86233, ctx: &mut Ctx) -> u32 {
    let mut n = 0;
    while r1(c, ctx, 0x3F) != 0 {
        assert_eq!((r1(c, ctx, 0x3F), n < 1000), (9, true));
        later(c, ctx, 1);
        n += 1;
    }
    n
}

#[test]
fn aw86233_its_trigger_pins_play_by_edge_and_by_level() {
    // Up plays the first and down the second, on each pin, once told to.
    for n in 1..=3 {
        let (mut c, mut ctx) = triggers(&[(0x32 + n as u8, 0x81), (0x35 + n as u8, 0x82)]);
        c.trig(&mut ctx, n, true);
        assert!((10..=11).contains(&plays(&mut c, &mut ctx)));
        c.trig(&mut ctx, n, true); // no edge
        assert_eq!(plays(&mut c, &mut ctx), 0);
        c.trig(&mut ctx, n, false);
        assert!((20..=21).contains(&plays(&mut c, &mut ctx)));
        let (mut c, mut ctx) = triggers(&[]);
        c.trig(&mut ctx, n, true);
        assert_eq!(plays(&mut c, &mut ctx), 0, "not told to");
    }
    // By level the wave goes round while it lasts: to the end of one, or at once.
    for (stop, want) in [(0, 40..=41), (4, 34..=35)] {
        let (mut c, mut ctx) = triggers(&[(0x33, 0x01), (0x39, 0x19), (0x3A, 0x08 | stop)]);
        c.trig(&mut ctx, 1, true);
        later(&mut c, &mut ctx, 34);
        c.trig(&mut ctx, 1, false);
        assert!(want.contains(&(34 + plays(&mut c, &mut ctx))));
    }
    // Low is what plays the other way round, and it is the second wave.
    let (mut c, mut ctx) = triggers(&[(0x36, 0x02), (0x39, 0x39)]);
    c.trig(&mut ctx, 1, true);
    assert_eq!(plays(&mut c, &mut ctx), 0);
    c.trig(&mut ctx, 1, false);
    later(&mut c, &mut ctx, 5);
    c.trig(&mut ctx, 1, true);
    assert!((15..=16).contains(&plays(&mut c, &mut ctx)));
}

#[test]
fn aw86233_a_trigger_has_its_gain_its_brake_and_its_priority() {
    let most = |gain| {
        let (mut c, mut ctx) = triggers(&[(0x33, 0x82), (0x43, gain)]);
        c.trig(&mut ctx, 1, true);
        later(&mut c, &mut ctx, 40);
        buzzes(&mut ctx).iter().map(|b| b.0).max().unwrap() as f64
    };
    close(most(0x80), FULL_V * 1000.0 * 20.0 / 128.0, 0.02);
    close(most(0x40), FULL_V * 1000.0 * 10.0 / 128.0, 0.02);
    // The brake wants BRK_EN and TRG1_BRK.
    for (brk_en, own, brakes) in [(4, 8, true), (4, 0, false), (0, 8, false)] {
        let (mut c, mut ctx) = triggers(&[(0x33, 0x81), (0x08, brk_en), (0x39, own)]);
        c.trig(&mut ctx, 1, true);
        later(&mut c, &mut ctx, 12);
        assert_eq!(r1(&mut c, &mut ctx, 0x3F), if brakes { 12 } else { 0 });
    }
    // TRIG1 goes before TRIG2, unless the priorities say otherwise; and GO is the last.
    for (prio, second) in [(0x1B, false), (0x0D, true)] {
        let (mut c, mut ctx) = triggers(&[(0x33, 0x81), (0x34, 0x82), (0x3E, prio), (0x46, 0x00)]);
        c.trig(&mut ctx, 1, true);
        later(&mut c, &mut ctx, 5);
        c.trig(&mut ctx, 2, true);
        w1(&mut c, &mut ctx, 0x09, 0x01);
        assert_eq!(plays(&mut c, &mut ctx) > 15, second);
    }
    // Parked, or with a wave that is not there, it says so.
    for bad in [(0x46, 0x40), (0x33, 0x85)] {
        let (mut c, mut ctx) = triggers(&[(0x33, 0x81), bad]);
        ctx.events.clear();
        c.trig(&mut ctx, 1, true);
        assert_eq!((odd(&ctx), plays(&mut c, &mut ctx)), (1, 0));
    }
}

#[test]
fn aw86233_plays_pwm() {
    let pwm = |mode: u8| aw(100, &[(0x45, 0x03 | mode << 4)]);
    // An LRA: it follows the motor, as strong as the duty is over one half, and under it brakes.
    let (mut c, mut ctx) = pwm(0);
    c.pwm(&mut ctx, 50_000.0, 0.75);
    later(&mut c, &mut ctx, 300);
    let full = buzzes(&mut ctx).last().unwrap().2;
    assert!((700..900).contains(&full), "about half of the supply, 1.5 Vrms: {full}");
    c.pwm(&mut ctx, 50_000.0, 0.5);
    later(&mut c, &mut ctx, 42);
    let rings = buzzes(&mut ctx).last().unwrap().2;
    c.pwm(&mut ctx, 50_000.0, 0.75);
    later(&mut c, &mut ctx, 300);
    buzzes(&mut ctx);
    c.pwm(&mut ctx, 50_000.0, 0.25);
    later(&mut c, &mut ctx, 21);
    let braked = buzzes(&mut ctx).last().unwrap().2;
    later(&mut c, &mut ctx, 21);
    let after = buzzes(&mut ctx).last().unwrap().2;
    assert!(after < rings && after < braked, "{full} {rings} {braked} {after}");
    c.pwm(&mut ctx, 0.0, 0.0);
    later(&mut c, &mut ctx, 3);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), odd(&ctx)), (0, 0));
    // Out of its range it plays nothing; and as a trigger's pin, neither.
    c.pwm(&mut ctx, 1000.0, 0.8);
    assert_eq!((r1(&mut c, &mut ctx, 0x3F), odd(&ctx)), (0, 1));
    let (mut c, mut ctx) = pwm(3);
    c.pwm(&mut ctx, 50_000.0, 0.8);
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 0);
    // An ERM: a voltage held, that the protection cuts after 50 thirds of a ms, unless it is off.
    for (protect, lasts) in [(0xBF, false), (0x3F, true)] {
        let (mut c, mut ctx) = pwm(1);
        w1(&mut c, &mut ctx, 0x4C, protect);
        c.pwm(&mut ctx, 50_000.0, 0.9);
        later(&mut c, &mut ctx, 100);
        assert_eq!(buzzes(&mut ctx).last().unwrap().0 > 3000, lasts);
    }
}

#[test]
fn aw86233_its_interrupt_pin() {
    let (mut c, mut ctx) = aw(100, &[(0x46, 0x02), (0x08, 0x01)]);
    let mut first = [0];
    c.read(&mut ctx, 0x02, &mut first);
    assert!(c.intn(), "all of it is masked");
    w1(&mut c, &mut ctx, 0x03, 0x3E); // DONE
    assert!(c.intn());
    w1(&mut c, &mut ctx, 0x09, 0x01);
    c.write(&mut ctx, 0x32, &[0; 120]);
    later(&mut c, &mut ctx, 5);
    assert!(c.intn(), "still playing");
    later(&mut c, &mut ctx, 20);
    assert!(!c.intn());
    c.read(&mut ctx, 0x02, &mut first);
    c.read(&mut ctx, 0x02, &mut first);
    assert_eq!(first[0] & 1, 1, "DONES goes on, and with it DONEI");
    w1(&mut c, &mut ctx, 0x45, 0x72); // not its pin any more
    assert!(c.intn());
}

#[test]
fn aw86233_goes_on_when_the_kode_dot_restarts() {
    let (mut c, mut ctx) = aw(100, &CONT);
    w1(&mut c, &mut ctx, 0x09, 0x01);
    later(&mut c, &mut ctx, 50);
    ctx.now_us = 0; // its time begins again
    later(&mut c, &mut ctx, 50);
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 6);
    later(&mut c, &mut ctx, 200);
    assert_eq!(r1(&mut c, &mut ctx, 0x3F), 0);
}

#[test]
fn a_read_of_a_fifo_in_pieces_goes_on_at_it() {
    let mut board = Board::new();
    board.i2c(0x5A, &[0x45, 0x77], 0, false);
    board.i2c(0x5A, &[0x40, 0, 0], 0, false);
    board.i2c(0x5A, &[0x42, 1, 2, 3, 4], 0, false);
    board.i2c(0x5A, &[0x40, 0, 0], 0, false);
    assert_eq!(board.i2c(0x5A, &[0x42], 2, false), Some(vec![1, 2]));
    assert_eq!(board.i2c(0x5A, &[], 2, true), Some(vec![3, 4]));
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
        c.adc(Input::Analog(0.0), 0.0);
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
    assert!((-12.4..=-9.0).contains(&db(peak_of(96_000, 0.05 * pga, |v| c.adc(Input::Analog(v), 0.0)))));
}

#[test]
fn es8311_adc_s_gains() {
    let ctx = &mut Ctx::default();
    let mut at = |more: &[(u8, u8)]| {
        let mut c = es8311(ctx, more);
        db(peak_of(4800, 0.001, |v| c.adc(Input::Analog(v), 0.0)) / 0.001)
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
    assert_eq!(c.adc(Input::Analog(0.0), 0.0), 0.0);
    w1(&mut c, ctx, 0x0E, 0x02);
    let mut rms = |from: usize, to: usize| {
        db(((from..to).map(|_| c.adc(Input::Analog(0.0), 0.0).powi(2)).sum::<f64>() / (to - from) as f64).sqrt())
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
    assert!((db(peak_of(4800, 0.01, |v| c.adc(Input::Analog(v), 0.0))) + 68.0).abs() < 0.1);
    assert_eq!(r1(&mut c, ctx, 0xFC) & 2, 2);
    assert!((db(peak_of(480, 0.5, |v| c.adc(Input::Analog(v), 0.0))) + 6.0).abs() < 0.1);
    assert_eq!(r1(&mut c, ctx, 0xFC) & 2, 0);
}

/// How many dB a tone of @hz at 48 kHz changes through @of.
fn tone_db(hz: f64, mut of: impl FnMut(f64) -> f64) -> f64 {
    let at = |i: u32| 0.3 * (std::f64::consts::TAU * hz * f64::from(i) / 48_000.0).sin();
    let sum = |sum: f64, i: u32| sum + of(at(i)).powi(2) * f64::from(u8::from(i >= 4800));
    10.0 * ((0..9600).fold(0.0, sum) / (4800.0 * 0.045)).log10()
}

/// @words, each in four registers from the ones that @at says.
fn coefficients(at: &[u8], words: &[u32]) -> Vec<(u8, u8)> {
    let four = |(at, word): (&u8, &u32)| (0..4).map(|i| (at + i, word.to_be_bytes()[i as usize])).collect::<Vec<_>>();
    at.iter().zip(words).flat_map(four).collect()
}

#[test]
fn es8311_a_coefficient_is_six_powers_of_two() {
    // The words that drivers for it have been published with.
    for (word, value) in [(0x0184_EDAF, 0.99771), (0x206C_E9BE, -0.98724), (0x1FF7_FDFF, 0.0), (0, 6.0)] {
        assert!((coefficient(word) - value).abs() < 1e-4, "{word:08x} {}", coefficient(word));
    }
}

#[test]
fn es8311_the_equalizers_do_what_a_real_one_did() {
    // Both were measured on a real Kode Dot (tools/audio_bench), with the same words.
    let ctx = &mut Ctx::default();
    let low = coefficients(&[0x38, 0x3C, 0x40], &[0x09AF_BFEF, 0x09AF_BFEF, 0x0134_BFEF]);
    let mut c = es8311(ctx, &low);
    assert!(tone_db(4000.0, |v| c.dac(v, 0.0)).abs() < 0.01, "bypassed");
    w1(&mut c, ctx, 0x37, 0x00);
    for (hz, db) in [(300.0, -0.4), (1000.0, -3.0), (4000.0, -12.4), (7500.0, -18.5)] {
        let is = tone_db(hz, |v| c.dac(v, 0.0));
        assert!((is - db).abs() < 0.3, "the DAC's at {hz} Hz: {is}");
    }
    let words = [0x013A_A56D, 0x0012_A1AD, 0x234A_A18F, 0x211A_E3BD, 0x022B_A9EF];
    let cut = coefficients(&[0x1D, 0x21, 0x25, 0x29, 0x2D], &words);
    let mut c = es8311(ctx, &cut);
    let mut flat = [0.0; 4];
    for (round, reg) in [(0, 0x6A), (1, 0x2A)] {
        w1(&mut c, ctx, 0x1C, reg);
        for (n, (hz, db)) in [(1000.0, -3.9), (2000.0, -12.0), (4000.0, -3.8), (7500.0, -1.0)].into_iter().enumerate() {
            let is = tone_db(hz, |v| c.adc(Input::Analog(v / 32.0), 0.0));
            if round == 0 {
                flat[n] = is;
                continue;
            }
            assert!((is - flat[n] - db).abs() < 0.3, "the ADC's at {hz} Hz: {}", is - flat[n]);
        }
    }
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
    assert_eq!(odd(true, &[(0x37, 0x00)]), "", "an equalizer is no oddity");
    // As the master, 256 MCLKs a frame and 4 a bit: what the P4 is set for, or not.
    assert_eq!(odd(true, &[(0x00, 0xC0), (0x07, 0x00), (0x08, 0xFF)]), "");
    assert!(odd(true, &[(0x00, 0xC0), (0x07, 0x00), (0x08, 0x64)]).contains("master"));
    // Off, or with no input, it is only silent, as the chip is.
    assert_eq!((odd(true, &[(0x12, 0x02)]), odd(false, &[(0x14, 0x0A)])), ("", ""));
    assert!(odd(false, &[(0x03, 0x0A)]).contains("ADC_OSR"));
    // The P4 restarted, and the codec stays as it was.
    let mut later = Ctx { now_us: 9_000_000, ..Default::default() };
    assert!(es8311(&mut later, &[(0x05, 0x0E)]).odd(200_000, true).unwrap().contains("dividers"));
}

#[test]
fn es8311_ce_is_the_last_bit_of_its_address() {
    let mut c = Es8311::with_ce(true);
    c.reset(&mut Ctx::default());
    assert_eq!((c.addr(), Es8311::default().addr()), (0x19, 0x18));
}

#[test]
fn es8311_a_digital_microphone_goes_round_the_converter() {
    let ctx = &mut Ctx::default();
    let mut hears = |more: &[(u8, u8)], mic: Input| {
        let mut c = es8311(ctx, more);
        peak_of(4800, 0.1, |v| {
            let mic = match mic {
                Input::Digital(gains) => Input::Digital(gains.map(|g| g * v)),
                Input::Analog(g) => Input::Analog(g * v),
            };
            c.adc(mic, 0.0)
        })
    };
    let two = Input::Digital([1.0, 0.5]);
    assert!((hears(&[(0x14, 0x5A)], two) / 0.1 - 1.0).abs() < 0.02, "the rising edge, and no gain of the PGA");
    assert!((hears(&[(0x14, 0x5A), (0x15, 0x01)], two) / 0.05 - 1.0).abs() < 0.02, "the falling edge");
    assert_eq!(hears(&[(0x14, 0x5A)], Input::Analog(1.0)), 0.0, "an analog one gives no data");
    assert!(hears(&[], two) < 1e-12, "nor a digital one a voltage");
}

#[test]
fn es8311_gives_the_clocks_as_the_master() {
    let ctx = &mut Ctx::default();
    let mut clocks = |more: &[(u8, u8)]| es8311(ctx, more).clocks(12_288_000);
    assert_eq!(clocks(&[]), None, "a slave gives none");
    assert_eq!(clocks(&[(0x00, 0xC0)]), Some((3_072_000.0, 48_000.0)), "by 4 and by 256, as it starts");
    // By 3 and times 2 first; then code 24 is by 32, and 0x1FF by 512.
    let two = [(0x00, 0xC0), (0x02, 0x48), (0x06, 24), (0x07, 0x01)];
    assert_eq!(clocks(&two), Some((256_000.0, 16_000.0)));
    for off in [(0x00, 0xC4), (0x00, 0x40), (0x01, 0xBF), (0x01, 0x1F), (0x07, 0x20), (0x08, 0x00)] {
        assert_eq!(clocks(&[(0x00, 0xC0), off]), None, "{off:02x?}");
    }
}

// ---- The speaker's amplifier and the microphone -----------------------------

#[test]
fn ns4150b_gain_limits_and_enable() {
    const MS: u64 = 1_000_000;
    let mut a = Ns4150b::new(143_000.0, 8.0);
    assert_eq!(a.out(1.0, 5.0, 0), 2.0, "286 k over 143 k, and on with CTRL open");
    assert!((a.out(9.0, 3.2, 0) - 3.1).abs() < 0.01, "3.1 V of 3.2, measured");
    assert_eq!(a.out(-9.0, 3.2, 0), -a.out(9.0, 3.2, 0));
    assert_eq!(a.out(1.0, 2.9, 0), 0.0, "under-voltage");
    assert_eq!(Ns4150b::new(143_000.0, 0.0).out(1.0, 5.0, 0), 0.0, "a short");
    a.ctrl(false, 100 * MS);
    assert_eq!(a.out(1.0, 5.0, 100 * MS), 0.0, "off at once");
    a.ctrl(true, 200 * MS);
    a.ctrl(true, 300 * MS);
    assert_eq!((a.out(1.0, 5.0, 371 * MS), a.out(1.0, 5.0, 372 * MS)), (0.0, 2.0), "172 ms from the first");
}

#[test]
fn zts6211e_s_level_and_its_limit() {
    assert!((db(zts6211e(1.0, 0.0) / 2f64.sqrt()) + 38.0).abs() < 0.01, "-38 dBV at 94 dB SPL");
    assert!((db(zts6211e(0.0, 1.0)) + 103.0).abs() < 0.01, "65 dB less of noise");
    assert!((db(zts6211e(1000.0, 0.0) / 2f64.sqrt()) + 7.0).abs() < 0.01, "125 dB SPL, and no more");
}

// ---- The board: what esp-emu's I2C transactions reach -----------------------

#[test]
fn a_register_read_is_one_transaction_and_a_split_read_continues() {
    let mut board = Board::new();
    // The gauge's VERSION, then CHIP_ID 0xA7.. of the touch in two pieces, as
    // the legacy driver splits a read: the second carries no register.
    assert_eq!(board.i2c(0x64, &[0x00], 1, false), Some(vec![0xA0]));
    board.set_now_us(100_000);
    let first = board.i2c(0x15, &[0xA7], 2, false).unwrap();
    let rest = board.i2c(0x15, &[], 1, true).unwrap();
    assert_eq!([first, rest].concat(), vec![0xB7, 0x28, 0xC3]);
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
    assert_eq!(board.i2c(0x20, &[0x00], 1, false), Some(vec![0x7F & !(1u8 << 2)]), "P7 is pulled down");
    assert_eq!(board.i2c(0x15, &[], 0, false), None, "it has just started");
    board.set_now_us(100_000);
    board.set_touch(true, 10, 20);
    board.set_now_us(116_000);
    assert_eq!(board.i2c(0x15, &[0x02], 1, false), Some(vec![1]));
    assert_eq!(board.i2c(0x20, &[0x00], 1, false).unwrap()[0] & 0x40, 0); // INT on P6
    board.set_battery(Battery { percent: 42, usb: false, ..Battery::default() });
    assert_eq!(board.i2c(0x6B, &[0x0B], 1, false), Some(vec![0x02])); // no cable
                                                                      // The P4 restarts, and the touch goes on.
    board.set_touch(false, 10, 20);
    board.set_now_us(5_000);
    board.set_now_us(30_000);
    assert_eq!(board.i2c(0x15, &[0x02], 1, false), Some(vec![0]));
    board.set_screen_reset(true);
    assert_eq!(board.i2c(0x15, &[], 0, false), None);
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

/// As kdrv_qmi8658 leaves it: +-8 g and +-512 dps at 896.8 Hz, no filter, the CTRL9 handshake on STATUSINT, both on.
fn imu_starting() -> (Qmi8658a, Ctx) {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    for (reg, v) in [(0x08, 0x00), (0x02, 0x58), (0x03, 0x23), (0x04, 0x53), (0x06, 0x00), (0x09, 0x80), (0x08, 0x03)] {
        w1(&mut c, &mut ctx, reg, v);
    }
    (c, ctx)
}

fn imu_up() -> (Qmi8658a, Ctx) {
    let (c, mut ctx) = imu_starting();
    ctx.now_us += 200_000;
    (c, ctx)
}

/// The accelerometer alone, 500 Hz at +-8 g, both pins driven, and @more written before it is on.
fn accel_up(more: &[(u8, u8)]) -> (Qmi8658a, Ctx) {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    for (reg, v) in [(0x02, 0x58), (0x03, 0x24)].iter().chain(more) {
        w1(&mut c, &mut ctx, *reg, *v);
    }
    w1(&mut c, &mut ctx, 0x08, 0x01);
    moves_on(&mut c, &mut ctx, 100);
    (c, ctx)
}

/// Time goes on, as the emulator tells it: a millisecond at a time.
fn moves_on(c: &mut Qmi8658a, ctx: &mut Ctx, ms: u64) {
    for _ in 0..ms {
        ctx.now_us += 1_000;
        c.run(ctx);
    }
}

/// A CTRL9 command with its CAL registers, acknowledged.
fn ctrl9(cal: [u8; 8], cmd: u8) -> Vec<(u8, u8)> {
    let mut w: Vec<_> = cal.iter().enumerate().map(|(i, v)| (0x0B + i as u8, *v)).collect();
    w.extend([(0x0A, cmd), (0x0A, 0)]);
    w
}

fn send(c: &mut Qmi8658a, ctx: &mut Ctx, w: &[(u8, u8)]) {
    w.iter().for_each(|(reg, v)| w1(c, ctx, *reg, *v));
}

fn odd_words(ctx: &Ctx) -> Vec<&'static str> {
    ctx.events.iter().filter_map(|e| if let Event::Odd { what, .. } = e { Some(*what) } else { None }).collect()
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
fn qmi8658a_each_sensor_has_data_once_it_has_turned_on() {
    let (mut c, mut ctx) = imu_starting();
    ctx.motion.gyro_mdps = [-100_000, 0, 0]; // its x is the board's -x
    ctx.now_us += 2_000;
    assert_eq!((r1(&mut c, &mut ctx, 0x2E), imu_burst(&mut c, &mut ctx)[3]), (0, 0), "nothing yet");
    ctx.now_us += 98_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x2E), 1, "the accelerometer, 3 ms and three periods in");
    let d = imu_burst(&mut c, &mut ctx);
    assert_eq!((d[3], d[4]), (4096, 0));
    assert_eq!(r1(&mut c, &mut ctx, 0x2E), 0, "read");
    ctx.now_us += 100_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x2E), 3, "the gyroscope, 150 ms in");
    assert_eq!(imu_burst(&mut c, &mut ctx)[4], 6400);
}

#[test]
fn qmi8658a_converts_motion_with_each_scale_and_clips_to_sixteen_bits() {
    let (mut c, mut ctx) = imu_up();
    ctx.motion.accel_mg = [-500, 250, 8500];
    ctx.motion.gyro_mdps = [90_000, -45_000, 600_000];
    ctx.now_us += 300_000;
    let [_, ax, ay, az, gx, gy, gz] = imu_burst(&mut c, &mut ctx);
    assert_eq!((ax, ay), (2048, -1024), "it sits half a turn round on the board");
    assert_eq!(az, 32767, "8.5 g is past +-8 g: clipped");
    assert_eq!((gx, gy), (-90 * 64, 45 * 64), "+-512 dps is 64 LSB/dps");
    assert_eq!(gz, 32767, "600 dps is past +-512: clipped");
    w1(&mut c, &mut ctx, 0x03, 0x03); // +-2 g
    ctx.motion.accel_mg = [0, 0, 1000];
    ctx.now_us += 100_000;
    assert_eq!(imu_burst(&mut c, &mut ctx)[3], 16384);
}

#[test]
fn qmi8658a_at_rest_it_keeps_its_last_sample_and_the_clock_takes_15_ms_to_start() {
    let (mut c, mut ctx) = imu_up();
    let was = imu_burst(&mut c, &mut ctx);
    w1(&mut c, &mut ctx, 0x08, 0x00);
    w1(&mut c, &mut ctx, 0x02, 0x59); // sensorDisable
    ctx.motion.accel_mg = [-1000, 0, 0];
    ctx.now_us += 100_000;
    assert_eq!(imu_burst(&mut c, &mut ctx), was);
    w1(&mut c, &mut ctx, 0x02, 0x58);
    w1(&mut c, &mut ctx, 0x08, 0x01);
    ctx.now_us += 14_000;
    assert_eq!(imu_burst(&mut c, &mut ctx), was, "not yet");
    ctx.now_us += 10_000;
    assert_eq!(imu_burst(&mut c, &mut ctx)[1], 4096);
}

#[test]
fn qmi8658a_counts_its_samples_at_the_rate_of_each_code() {
    for (ctrl2, ctrl7, hz) in [
        (0x23, 1, 1000.0),
        (0x24, 1, 500.0),
        (0x28, 1, 31.25),
        (0x2C, 1, 128.0),
        (0x2D, 1, 21.0),
        (0x23, 3, 896.8),
        (0x20, 3, 7174.4),
    ] {
        let (mut c, mut ctx) = fresh::<Qmi8658a>();
        send(&mut c, &mut ctx, &[(0x02, 0x40), (0x03, ctrl2), (0x04, ctrl2 & 15), (0x08, ctrl7)]);
        let count = |c: &mut Qmi8658a, ctx: &mut Ctx| {
            let mut t = [0; 4];
            c.read(ctx, 0x30, &mut t[..3]);
            u32::from_le_bytes(t) as f64
        };
        ctx.now_us += 1_000_000;
        let was = count(&mut c, &mut ctx);
        ctx.now_us += 2_000_000;
        assert!((count(&mut c, &mut ctx) - was - 2.0 * hz).abs() <= 1.0, "{ctrl2:#x} {ctrl7}");
        assert!(odd_words(&ctx).is_empty());
    }
    let (_, ctx) = accel_up(&[(0x03, 0x2A)]);
    assert!(odd_words(&ctx)[0].contains("N/A"));
}

#[test]
fn qmi8658a_a_filter_lets_a_quick_change_through_slowly() {
    let after = |ctrl5: u8| {
        let (mut c, mut ctx) = accel_up(&[(0x06, ctrl5)]);
        ctx.motion.accel_mg = [-1000, 0, 0];
        moves_on(&mut c, &mut ctx, 45);
        imu_burst(&mut c, &mut ctx)[1]
    };
    assert_eq!(after(0), 4096);
    let (narrow, wide) = (after(1), after(7));
    assert!(narrow > 1000 && narrow < wide && wide < 4096, "{narrow} {wide}");
}

#[test]
fn qmi8658a_left_big_endian_without_auto_increment_a_burst_is_one_byte_repeated() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    w1(&mut c, &mut ctx, 0x08, 0x03);
    ctx.now_us += 200_000;
    let mut raw = [0u8; 6];
    assert!(c.read(&mut ctx, 0x33, &mut raw));
    assert!(raw.iter().all(|&b| b == raw[0]), "what the driver's read-back of CTRL1 is there to catch");
    w1(&mut c, &mut ctx, 0x02, 0x60);
    ctx.now_us += 10_000;
    c.read(&mut ctx, 0x35, &mut raw);
    assert_eq!(raw[4..], [0x40, 0x00], "1 g at +-2 g, high byte first");
}

#[test]
fn qmi8658a_int2_is_a_pin_a_board_could_use() {
    let (mut c, mut ctx) = accel_up(&[]);
    // DRDY: high for half of each period of the 2 ms.
    let high = (0..100).filter(|_| {
        ctx.now_us += 100;
        c.run(&mut ctx);
        assert_eq!(c.int2(), Some(r1(&mut c, &mut ctx, 0x2D) & 1 == 1), "as STATUSINT says");
        c.int2() == Some(true)
    });
    let high = high.count();
    assert!((40..=60).contains(&high), "{high} of 100");
    w1(&mut c, &mut ctx, 0x08, 0x21); // DRDY_DIS
    assert_eq!(c.int2(), Some(false));
    w1(&mut c, &mut ctx, 0x02, 0x48); // INT2_EN off
    assert_eq!(c.int2(), None, "high impedance");

    // The FIFO's watermark, on INT2 while CTRL1's bit 2 is 0.
    let (mut c, mut ctx) = accel_up(&[(0x13, 4), (0x14, 0x01)]);
    c.run(&mut ctx);
    assert_eq!((c.int1(), c.int2()), (Some(false), Some(true)));
}

#[test]
fn qmi8658a_sa0_chooses_the_address_and_a_reset_does_not_change_it() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    assert_eq!(c.addr(), 0x6A, "unconnected");
    c.sa0(false);
    w1(&mut c, &mut ctx, 0x60, 0xB0);
    assert_eq!(c.addr(), 0x6B);
    c.reset(&mut ctx);
    assert_eq!(c.addr(), 0x6B);
    c.sa0(true);
    assert_eq!(c.addr(), 0x6A);
}

#[test]
fn qmi8658a_over_spi_gives_the_registers_i2c_does() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    assert_eq!(c.spi(&mut ctx, &[0x80, 0]), [None, Some(0x05)], "WHO_AM_I");
    assert_eq!(c.spi(&mut ctx, &[0x02, 0x40]), [None, None], "a write drives nothing");
    assert!(!c.three_wire());
    c.spi(&mut ctx, &[0x03, 0x24]);
    c.spi(&mut ctx, &[0x08, 0x01]);
    moves_on(&mut c, &mut ctx, 100);
    let mut i2c = [0; 6];
    c.read(&mut ctx, 0x35, &mut i2c);
    let spi: Vec<u8> = c.spi(&mut ctx, &[0xB5, 0, 0, 0, 0, 0, 0]).into_iter().flatten().collect();
    assert_eq!((spi.as_slice(), i2c[4..].to_vec()), (&i2c[..], vec![0x00, 0x10]), "1 g at +-8 g");
    c.spi(&mut ctx, &[0x02, 0xC0]);
    assert!(c.three_wire());
}

#[test]
fn qmi8658a_ctrl9_commands_report_done_until_acknowledged_on_statusint_or_int1() {
    let (mut c, mut ctx) = imu_up();
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0);
    w1(&mut c, &mut ctx, 0x0A, 0x04); // RST_FIFO
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0, "it takes some milliseconds");
    ctx.now_us += 4_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x82, 0x80, "INT1 stays out of it");
    w1(&mut c, &mut ctx, 0x0A, 0x00); // acknowledge
    assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0);

    w1(&mut c, &mut ctx, 0x09, 0x00); // the handshake on INT1
    w1(&mut c, &mut ctx, 0x0A, 0x0F);
    assert_eq!((c.int1(), r1(&mut c, &mut ctx, 0x2D) & 0x82), (Some(true), 0x82));
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    assert_eq!(c.int1(), Some(false));
    assert!(odd_words(&ctx).is_empty());
    w1(&mut c, &mut ctx, 0x0A, 0x0F);
    w1(&mut c, &mut ctx, 0x0A, 0x77);
    assert_eq!(odd_words(&ctx).len(), 2, "not acknowledged, and no such command");
}

#[test]
fn qmi8658a_self_test_ends_after_its_stimulus_and_leaves_the_shift_for_the_driver_to_judge() {
    for (reg, st, ms, lsb_per_unit, floor) in [(0x03u8, 0x23u8, 25, 2048.0, 0.2), (0x04, 0x53, 400, 16.0, 300.0)] {
        let (mut c, mut ctx) = imu_up();
        w1(&mut c, &mut ctx, 0x08, 0x00);
        w1(&mut c, &mut ctx, reg, st | 0x80);
        ctx.now_us += ms * 1000 - 1000;
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 0, "not yet");
        ctx.now_us += 2_000;
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 1);
        w1(&mut c, &mut ctx, reg, st); // the driver clears the trigger ...
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 1, 0, "... and the flag falls");
        let mut dv = [0u8; 6]; // ... and reads what moved
        assert!(c.read(&mut ctx, 0x51, &mut dv));
        let shift = i16::from_le_bytes([dv[0], dv[1]]) as f64 / lsb_per_unit;
        assert!(shift > floor, "shift {shift} must pass the driver's floor {floor}");
        assert_eq!(dv[0..2], dv[2..4]);
        assert!(odd_words(&ctx).is_empty());
    }
    let (mut c, mut ctx) = imu_up();
    w1(&mut c, &mut ctx, 0x03, 0xA3);
    assert_eq!(odd_words(&ctx).len(), 1, "with the sensors on");
}

#[test]
fn qmi8658a_soft_reset_takes_15_ms_and_says_so() {
    let (mut c, mut ctx) = imu_up();
    assert_eq!(r1(&mut c, &mut ctx, 0x4D), 0, "a sensor has been on");
    w1(&mut c, &mut ctx, 0x60, 0x0B);
    assert_eq!((r1(&mut c, &mut ctx, 0x08), odd_words(&ctx).len()), (3, 1), "the other code its data sheet gives");
    w1(&mut c, &mut ctx, 0x60, 0xB0);
    w1(&mut c, &mut ctx, 0x02, 0x40);
    assert_eq!(r1(&mut c, &mut ctx, 0x02), 0x20, "too early");
    assert_eq!(r1(&mut c, &mut ctx, 0x4D), 0, "not up yet");
    ctx.now_us += 15_000;
    assert_eq!((r1(&mut c, &mut ctx, 0x4D), r1(&mut c, &mut ctx, 0x08)), (0x80, 0));
    w1(&mut c, &mut ctx, 0x02, 0x40);
    assert_eq!(r1(&mut c, &mut ctx, 0x02), 0x40);
}

#[test]
fn qmi8658a_host_offsets_are_added() {
    let (mut c, mut ctx) = imu_up();
    send(&mut c, &mut ctx, &ctrl9([0x00, 0x08, 0, 0, 0x00, 0xF0, 0, 0], 0x09)); // +0.5 g on x, -1 g on z
    send(&mut c, &mut ctx, &ctrl9([0, 0, 0x40, 0x01, 0, 0, 0, 0], 0x0A)); // +10 dps on y
    ctx.now_us += 10_000;
    assert_eq!(imu_burst(&mut c, &mut ctx)[1..], [2048, 0, 0, 0, 640, 0]);
}

#[test]
fn qmi8658a_fifo_fills_holds_its_mark_and_is_read_after_asking() {
    let (mut c, mut ctx) = imu_up();
    w1(&mut c, &mut ctx, 0x08, 0x01);
    w1(&mut c, &mut ctx, 0x13, 20); // the mark, on INT1
    w1(&mut c, &mut ctx, 0x02, 0x5C);
    w1(&mut c, &mut ctx, 0x14, 0x0D); // FIFO, 128 samples
    let count = |c: &mut Qmi8658a, ctx: &mut Ctx| {
        let mut b = [0u8; 2];
        c.read(ctx, 0x15, &mut b);
        (u16::from_le_bytes([b[0], b[1] & 3]), b[1] & 0xF0)
    };
    assert_eq!(count(&mut c, &mut ctx), (0, 0), "empty when armed");
    // Its first sample at 1 kHz came with the change of rate.
    moves_on(&mut c, &mut ctx, 19);
    assert_eq!((count(&mut c, &mut ctx), c.int1()), ((19 * 3, 0x10), Some(false)));
    moves_on(&mut c, &mut ctx, 1);
    assert_eq!((count(&mut c, &mut ctx), c.int1()), ((20 * 3, 0x50), Some(true)));
    let mut s = [0u8; 120];
    c.read(&mut ctx, 0x17, &mut s);
    assert_eq!((s, odd_words(&ctx).len()), ([0; 120], 1), "not asked for");
    w1(&mut c, &mut ctx, 0x0A, 0x05);
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    moves_on(&mut c, &mut ctx, 5);
    assert!(c.read(&mut ctx, 0x17, &mut s), "a burst stays on it, with auto-increment on too");
    assert!(s.chunks(6).all(|s| *s == [0, 0, 0, 0, 0x00, 0x10]), "1 g on z");
    assert_eq!((count(&mut c, &mut ctx), c.int1()), ((0, 0), Some(true)), "what came meanwhile is lost");
    w1(&mut c, &mut ctx, 0x14, 0x0D);
    assert_eq!(c.int1(), Some(false));
    moves_on(&mut c, &mut ctx, 200);
    assert_eq!(count(&mut c, &mut ctx), (384, 0xF0), "full, and some lost");
}

#[test]
fn qmi8658a_fifo_streams_and_holds_both_sensors() {
    let (mut c, mut ctx) = imu_up();
    ctx.motion.gyro_mdps = [-1_000, 0, 0];
    w1(&mut c, &mut ctx, 0x14, 0x02); // stream, 16 samples
    ctx.now_us += 100_000;
    ctx.motion.accel_mg = [-500, 0, 0];
    ctx.now_us += 100_000;
    w1(&mut c, &mut ctx, 0x0A, 0x05);
    let mut s = [0u8; 16 * 12];
    c.read(&mut ctx, 0x17, &mut s);
    for s in s.chunks(12) {
        assert_eq!((s[0..2].to_vec(), s[6..8].to_vec()), (vec![0x00, 0x08], vec![64, 0]), "the newest");
    }
}

#[test]
fn a_read_that_goes_on_stays_on_the_fifo() {
    let mut b = Board::new().perfect();
    for w in [[0x02, 0x58], [0x03, 0x23], [0x08, 0x01], [0x14, 0x0D]] {
        b.i2c(0x6A, &w, 0, false);
    }
    b.set_now_us(100_000);
    b.i2c(0x6A, &[0x0A, 0x05], 0, false);
    let mut all = b.i2c(0x6A, &[0x17], 32, false).unwrap();
    all.extend(b.i2c(0x6A, &[], 28, true).unwrap());
    assert!(all.chunks(6).all(|s| *s == [0, 0, 0, 0, 0x00, 0x10]), "{all:?}");
}

#[test]
fn qmi8658a_sync_sample_locks_the_data_until_its_last_byte_is_read() {
    let (mut c, mut ctx) = imu_up();
    send(&mut c, &mut ctx, &ctrl9([1, 0, 0, 0, 0, 0, 0, 0], 0x12)); // the AHB clock gating off
    w1(&mut c, &mut ctx, 0x08, 0x83);
    ctx.now_us += 10_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x2D), 3);
    ctx.motion.accel_mg = [-1000, 0, 0];
    ctx.now_us += 100_000;
    assert_eq!(imu_burst(&mut c, &mut ctx)[1], 0, "as it was locked");
    assert_eq!(r1(&mut c, &mut ctx, 0x2D), 0);
    ctx.now_us += 10_000;
    assert_eq!(imu_burst(&mut c, &mut ctx)[1], 4096);
    assert!(odd_words(&ctx).is_empty());
    w1(&mut c, &mut ctx, 0x14, 0x01);
    assert_eq!(odd_words(&ctx).len(), 1, "with the FIFO");
}

/// Any motion over 0.25 g in 3 samples; none under 0.0625 g in 100; significant from 200 to 1000 samples. Each axis alone will do.
fn motion_settings() -> Vec<(u8, u8)> {
    let mut w = ctrl9([8, 8, 8, 2, 2, 2, 0xF7, 1], 0x0E);
    w.extend(ctrl9([3, 100, 200, 0, 0xE8, 3, 0, 2], 0x0E));
    w
}

#[test]
fn qmi8658a_any_no_and_significant_motion_follow_the_board() {
    let mut w = motion_settings();
    w.push((0x09, 0xCE)); // the three, on INT1
    let (mut c, mut ctx) = accel_up(&w);
    moves_on(&mut c, &mut ctx, 300);
    assert_eq!((r1(&mut c, &mut ctx, 0x2F), c.int1()), (0x40, Some(true)), "still");
    let mut far = false;
    let mut jerk = |c: &mut Qmi8658a, ctx: &mut Ctx| {
        // From one side to the other in 40 ms, 20 samples of 0.3 g.
        far = !far;
        ctx.motion.accel_mg = [if far { 3000 } else { -3000 }, 0, 0];
        moves_on(c, ctx, 20);
        let s = r1(c, ctx, 0x2F);
        moves_on(c, ctx, 40);
        (s, r1(c, ctx, 0x2F))
    };
    jerk(&mut c, &mut ctx); // from the middle: half of it, too slow
    moves_on(&mut c, &mut ctx, 100);
    jerk(&mut c, &mut ctx);
    moves_on(&mut c, &mut ctx, 100);
    assert_eq!(jerk(&mut c, &mut ctx), (0x20, 0), "any motion, while it lasts; too soon for a significant one");
    moves_on(&mut c, &mut ctx, 340);
    assert_eq!(r1(&mut c, &mut ctx, 0x2F), 0x40);
    // 560 ms after the first: 280 samples.
    assert_eq!(jerk(&mut c, &mut ctx), (0xA0, 0x80), "significant");
    moves_on(&mut c, &mut ctx, 300);
    assert_eq!(r1(&mut c, &mut ctx, 0x2F), 0x40, "until it is still again");
}

/// The data sheet's own example, for 500 Hz: 20, 50 and 250 samples, 0.0625, 0.25, 0.8 and 0.4 g2.
fn tap_settings() -> Vec<(u8, u8)> {
    let mut w = ctrl9([20, 0, 50, 0, 250, 0, 0, 1], 0x0C);
    w.extend(ctrl9([8, 32, 0x20, 0x03, 0x90, 0x01, 0, 2], 0x0C));
    w
}

#[test]
fn qmi8658a_a_knock_is_a_tap_and_two_are_a_double_one() {
    let mut w = tap_settings();
    w.push((0x09, 0xC1)); // tap, on INT1
    let (mut c, mut ctx) = accel_up(&w);
    c.start_move(&mut ctx, Move::Knock { axis: 2, back: true, times: 1 });
    moves_on(&mut c, &mut ctx, 480);
    assert_eq!(r1(&mut c, &mut ctx, 0x2F), 0, "a second one may still come");
    moves_on(&mut c, &mut ctx, 40);
    assert_eq!(c.int1(), Some(true));
    assert_eq!((r1(&mut c, &mut ctx, 0x2F), r1(&mut c, &mut ctx, 0x59)), (0x02, 0x80 | 3 << 4 | 1), "one, on -z");
    assert_eq!((c.int1(), r1(&mut c, &mut ctx, 0x2F)), (Some(false), 0), "read");
    c.start_move(&mut ctx, Move::Knock { axis: 0, back: false, times: 2 });
    moves_on(&mut c, &mut ctx, 500);
    assert_eq!(
        (r1(&mut c, &mut ctx, 0x2F), r1(&mut c, &mut ctx, 0x59)),
        (0x02, 0x80 | 1 << 4 | 2),
        "two, on the board's left side, which its x looks to"
    );
    // Too close together it is neither, and a slow turn of the board is none at all.
    for _ in 0..2 {
        c.start_move(&mut ctx, Move::Knock { axis: 0, back: false, times: 1 });
        moves_on(&mut c, &mut ctx, 80);
    }
    moves_on(&mut c, &mut ctx, 600);
    ctx.motion.accel_mg = [500, 0, 866];
    moves_on(&mut c, &mut ctx, 600);
    assert_eq!(r1(&mut c, &mut ctx, 0x2F), 0);
}

#[test]
fn qmi8658a_a_shake_is_felt_to_both_sides_and_by_the_gyroscope_and_ends() {
    let (mut c, mut ctx) = fresh::<Qmi8658a>();
    for (reg, v) in [(0x02, 0x58), (0x03, 0x24), (0x04, 0x54), (0x08, 0x03)] {
        w1(&mut c, &mut ctx, reg, v);
    }
    moves_on(&mut c, &mut ctx, 300);
    let still = |c: &mut Qmi8658a, ctx: &mut Ctx| {
        let mut raw = [0u8; 12];
        assert!(c.read(ctx, 0x35, &mut raw));
        [0, 2, 4, 6, 8, 10].map(|i| i16::from_le_bytes([raw[i], raw[i + 1]]))
    };
    let before = still(&mut c, &mut ctx);
    c.start_move(&mut ctx, Move::Shake { tenths: 8 });
    let (mut low, mut high) = ([i16::MAX; 6], [i16::MIN; 6]);
    for _ in 0..80 {
        moves_on(&mut c, &mut ctx, 10);
        for (i, v) in still(&mut c, &mut ctx).into_iter().enumerate() {
            low[i] = low[i].min(v);
            high[i] = high[i].max(v);
        }
    }
    // Along its side about 2 g each way, at 4096 a g; and its wrist turns.
    assert!(high[0] > 7_500 && low[0] < -7_500, "{low:?} {high:?}");
    assert!(high[5] > 3_000 && low[5] < -3_000, "{low:?} {high:?}");
    moves_on(&mut c, &mut ctx, 100);
    assert_eq!(still(&mut c, &mut ctx), before, "and it is over");
}

#[test]
fn qmi8658a_the_pedometer_counts_after_ten_steps_and_then_by_fours() {
    let mut w = ctrl9([50, 0, 0xCC, 0, 0x66, 0, 0, 1], 0x0D); // the data sheet's example, for 50 Hz
    w.extend(ctrl9([200, 0, 20, 10, 0, 4, 0, 2], 0x0D));
    w.extend([(0x03, 0x27), (0x09, 0x90)]);
    let (mut c, mut ctx) = accel_up(&w);
    let count = |c: &mut Qmi8658a, ctx: &mut Ctx| r1(c, ctx, 0x5A);
    c.start_move(&mut ctx, Move::Walk { steps: 9 });
    moves_on(&mut c, &mut ctx, 9_000);
    assert_eq!((count(&mut c, &mut ctx), r1(&mut c, &mut ctx, 0x2F)), (0, 0), "too few");
    c.start_move(&mut ctx, Move::Walk { steps: 24 });
    moves_on(&mut c, &mut ctx, 6_500);
    assert_eq!((count(&mut c, &mut ctx), r1(&mut c, &mut ctx, 0x2F)), (10, 0x10));
    moves_on(&mut c, &mut ctx, 8_000);
    assert_eq!(count(&mut c, &mut ctx), 22);
    send(&mut c, &mut ctx, &[(0x0A, 0x0F)]);
    assert_eq!(count(&mut c, &mut ctx), 0);
    assert!(odd_words(&ctx)[0].contains("revision A"));
}

#[test]
fn qmi8658a_wake_on_motion_toggles_its_line_until_status1_is_read() {
    // 200 mg on INT1, low at rest, the first 4 samples ignored; low power, 21 Hz.
    let mut w = ctrl9([200, 4, 0, 0, 0, 0, 0, 0], 0x08);
    w.push((0x03, 0x2D));
    let (mut c, mut ctx) = accel_up(&w);
    moves_on(&mut c, &mut ctx, 1_000);
    assert_eq!(c.int1(), Some(false));
    ctx.motion.accel_mg = [0, 500, 866];
    moves_on(&mut c, &mut ctx, 40);
    ctx.motion.accel_mg = [0, 700, 700];
    moves_on(&mut c, &mut ctx, 100);
    assert_eq!(c.int1(), Some(true));
    assert_eq!((r1(&mut c, &mut ctx, 0x2F), c.int1()), (0x04, Some(false)));
    assert_eq!(r1(&mut c, &mut ctx, 0x2F), 0);
}

#[test]
fn qmi8658a_calibration_on_demand_wants_the_board_still_and_the_gyroscope_off() {
    let calibrate = |ctrl7: u8, moved: bool| {
        let (mut c, mut ctx) = imu_up();
        w1(&mut c, &mut ctx, 0x08, ctrl7);
        w1(&mut c, &mut ctx, 0x0A, 0xA2);
        ctx.now_us += 1_000_000;
        c.run(&mut ctx);
        if moved {
            c.start_move(&mut ctx, Move::Knock { axis: 1, back: false, times: 1 });
        }
        ctx.now_us += 600_000;
        assert_eq!(r1(&mut c, &mut ctx, 0x2D) & 0x80, 0x80);
        r1(&mut c, &mut ctx, 0x46)
    };
    assert_eq!((calibrate(0, false), calibrate(0, true), calibrate(2, false)), (0, 0x09, 0x03));
}

#[test]
fn qmi8658a_an_engine_with_no_settings_is_told() {
    let (_, ctx) = accel_up(&[(0x09, 0x81)]);
    assert!(odd_words(&ctx)[0].contains("no settings"));
}

#[test]
fn the_motion_sensors_interrupt_reaches_the_p4_through_the_expander() {
    let mut b = Board::new().perfect();
    let mut w = motion_settings();
    w.extend([(0x09, 0xC2), (0x08, 0x01)]);
    for (reg, v) in [(0x02, 0x58), (0x03, 0x24)].into_iter().chain(w) {
        b.i2c(0x6A, &[reg, v], 0, false);
    }
    let read = |b: &mut Board| b.i2c(0x20, &[0x00], 1, false).unwrap()[0];
    b.set_now_us(100_000);
    assert_eq!(read(&mut b) & 0x20, 0, "driven, and nothing to say");
    b.take_events();
    b.set_motion(Motion { accel_mg: [7000, 0, 0], ..Motion::default() });
    b.set_now_us(120_000);
    let called = Event::Pin { pin: PIN_IOEXP_INT, level: false };
    assert!(b.take_events().contains(&called), "the expander calls the P4");
    assert_eq!(read(&mut b) & 0x20, 0x20);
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
    assert_eq!(
        mag_read(&mut c, &mut ctx),
        [-250, -1234, -380],
        "a count is a milligauss, and it sits a quarter of a turn round"
    );
}

#[test]
fn qmc5883p_a_field_past_the_range_sets_overflow_and_the_range_bits_change_the_scale() {
    let (mut c, mut ctx) = mag_up();
    ctx.now_us += 25_000;
    ctx.motion.mag_mg = [31_000, 0, 0];
    ctx.now_us += 1_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0x03, "ready, and overflowed");
    ctx.motion.mag_mg = [29_000, 0, 0];
    ctx.now_us += 1_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0x01);
    w1(&mut c, &mut ctx, 0x0B, 0x08); // +-8 G
    ctx.motion.mag_mg = [1000, -2000, 0];
    ctx.now_us += 1_000;
    assert_eq!(mag_read(&mut c, &mut ctx), [7500, 3750, 0]);
    ctx.motion.mag_mg = [9000, 0, 0];
    ctx.now_us += 1_000;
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
    assert_eq!(r1(&mut c, &mut ctx, 0x09) & 1, 0, "and what it left is not told as new");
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
    let mut b = Board::new().perfect();
    let addrs = b.addrs();
    assert!(addrs.contains(&0x6A) && addrs.contains(&0x2C));
    assert!(!addrs.contains(&0x0D), "the QMC5883L's address stays a NACK: kdrv_qmc5883p_stray() looks there");
    assert_eq!(b.i2c(0x6A, &[0x00], 1, false), Some(vec![0x05]));
    b.set_motion(Motion { accel_mg: [1000, 0, 0], ..Motion::default() });
    b.i2c(0x6A, &[0x02, 0x58], 0, false);
    b.i2c(0x6A, &[0x03, 0x23], 0, false);
    b.i2c(0x6A, &[0x08, 0x01], 0, false);
    b.set_now_us(100_000);
    let d = b.i2c(0x6A, &[0x33], 14, false).unwrap();
    assert_eq!(i16::from_le_bytes([d[2], d[3]]), -4096);
}

#[test]
fn qmc5883p_measures_at_the_rate_of_its_mode_and_reading_status_clears_it() {
    let (mut c, mut ctx) = fresh::<Qmc5883p>();
    w1(&mut c, &mut ctx, 0x29, 0x06);
    w1(&mut c, &mut ctx, 0x0A, 0x01); // normal, 10 Hz
    ctx.now_us += 99_000;
    assert_eq!(r1(&mut c, &mut ctx, 0x09), 0);
    ctx.now_us += 2_000;
    assert_eq!((r1(&mut c, &mut ctx, 0x09), r1(&mut c, &mut ctx, 0x09)), (1, 0));
    let was = mag_read(&mut c, &mut ctx);
    ctx.motion.mag_mg = [500, 0, 0];
    ctx.now_us += 50_000;
    assert_eq!(mag_read(&mut c, &mut ctx), was, "it holds what it measured");
    ctx.now_us += 50_000;
    assert_eq!(mag_read(&mut c, &mut ctx), [0, 500, 0]);
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    w1(&mut c, &mut ctx, 0x0A, 0x02); // single
    ctx.now_us += 1_000;
    assert_eq!((r1(&mut c, &mut ctx, 0x09), r1(&mut c, &mut ctx, 0x0A) & 3), (1, 0), "once, and to rest");
    assert!(odd_words(&ctx).is_empty());
}

#[test]
fn qmc5883p_says_what_its_data_sheet_warns_of() {
    let (mut c, mut ctx) = fresh::<Qmc5883p>();
    w1(&mut c, &mut ctx, 0x0A, 0x01); // without the signs
    w1(&mut c, &mut ctx, 0x0A, 0x03); // with no suspend in between
    w1(&mut c, &mut ctx, 0x0A, 0x00);
    w1(&mut c, &mut ctx, 0x0B, 0x40); // a self-test at rest
    assert_eq!((odd_words(&ctx).len(), r1(&mut c, &mut ctx, 0x0B)), (3, 0));
}

fn rms(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
}

/// So many samples of X of the accelerometer, in mg, and of the gyroscope, in dps, with @regs written first.
fn noisy(regs: &[(u8, u8)], n: usize, us: u64) -> (Vec<f64>, Vec<f64>) {
    let (mut c, _) = fresh::<Qmi8658a>();
    let mut ctx = Ctx::default();
    w1(&mut c, &mut ctx, 0x02, 0x58);
    regs.iter().for_each(|(reg, v)| w1(&mut c, &mut ctx, *reg, *v));
    ctx.now_us += 1_000_000;
    let mut one = |_| {
        ctx.now_us += us;
        let d = imu_burst(&mut c, &mut ctx);
        (d[1] as f64 / 16.384, d[4] as f64 / 64.0)
    };
    (0..n).map(&mut one).unzip()
}

#[test]
fn qmi8658a_noise_is_the_data_sheets_and_the_same_every_time() {
    // +-2 g and +-512 dps, both at 896.8 Hz: 0.15 mg and 0.013 dps by the root of 246.6 Hz.
    let both = [(0x03, 0x03), (0x04, 0x53), (0x08, 0x03)];
    let (a, g) = noisy(&both, 4_000, 1_116);
    close(rms(&a), 2.36, 0.12);
    close(rms(&g), 0.204, 0.01);
    assert_eq!((a, g), noisy(&both, 4_000, 1_116));
    // Slower is quieter, a filter is too, and low power is not.
    close(rms(&noisy(&[(0x03, 0x06), (0x08, 0x01)], 2_000, 8_000).0), 0.88, 0.05);
    assert!(rms(&noisy(&[(0x03, 0x03), (0x06, 0x01), (0x08, 0x01)], 2_000, 1_000).0) < 1.0);
    close(rms(&noisy(&[(0x03, 0x0E), (0x08, 0x01)], 2_000, 91_000).0), 0.50, 0.05);
}

/// What each axis of both sensors feels, rms, at a rate of CTRL2 and CTRL3, with the motor on or off.
fn shaken(rate: u8, play: bool) -> [f64; 6] {
    let mut b = Board::new();
    let mut now = 0;
    for w in [[0x02, 0x40], [0x03, 0x20 | rate], [0x04, 0x40 | rate], [0x08, 0x03]] {
        b.i2c(0x6A, &w, 0, false);
    }
    // CONT, following the motor at its best, for as long as it can.
    for w in [[0x08, 0x02], [0x1C, 0xA0], [0x1D, 0xA0], [0x1E, 0xFF], [0x1F, 0xFF], [0x09, play as u8]] {
        b.i2c(0x5A, &w, 0, false);
    }
    let mut v = vec![];
    for i in 0..700 {
        now += 1_000;
        b.set_now_us(now);
        let d = b.i2c(0x6A, &[0x35], 12, false).unwrap();
        if i >= 300 {
            v.push(d.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f64).collect::<Vec<_>>());
        }
    }
    let of = |i: usize, lsb: f64| rms(&v.iter().map(|v| v[i] / lsb).collect::<Vec<_>>());
    [of(0, 4.096), of(1, 4.096), of(2, 4.096), of(3, 128.0), of(4, 128.0), of(5, 128.0)]
}

#[test]
fn the_motion_sensor_feels_the_vibration_motor_the_less_the_slower_it_samples() {
    let quiet = shaken(3, false);
    assert!(quiet[..3].iter().all(|v| *v < 4.0) && quiet[3..].iter().all(|v| *v < 0.4), "{quiet:?}");
    let [fast, half, slow] = [3, 4, 5].map(|rate| shaken(rate, true));
    // A real one, on a table: 102, 78 and 388 mg, 3.7, 7.3 and 0.8 dps; 0.28 of it at half the rate, and nothing at a quarter.
    assert!(fast[2] > fast[0] && fast[0] > fast[1] && fast[4] > fast[3] && fast[3] > fast[5], "{fast:?}");
    for i in [0, 1, 2, 3, 4] {
        close(half[i] / fast[i], 0.3, 0.1);
    }
    assert!(slow[2] < 2.0 && slow[4] < 0.4, "{slow:?}");
}

#[test]
fn qmc5883p_measures_the_boards_magnets_and_the_noise_of_a_real_one() {
    let of = |ctrl1: u8| {
        let (mut c, mut ctx) = fresh::<Qmc5883p>();
        ctx.perfect = false;
        for (reg, v) in [(0x29, 0x06), (0x0B, 0x08), (0x0A, ctrl1)] {
            w1(&mut c, &mut ctx, reg, v);
        }
        let v: Vec<_> = (0..4_000)
            .map(|_| {
                ctx.now_us += 5_000;
                mag_read(&mut c, &mut ctx).map(|v| v as f64 / 3.75)
            })
            .collect();
        [0, 1, 2].map(|i| {
            let v: Vec<_> = v.iter().map(|v| v[i]).collect();
            (v.iter().sum::<f64>() / v.len() as f64, rms(&v))
        })
    };
    // Its x looks to the bottom of a board whose top looks north.
    for ((mean, noise), (magnets, is)) in
        of(0x0D).into_iter().zip([(385.0 - 250.0, 4.3), (-385.0, 4.0), (-224.0 - 380.0, 6.8)])
    {
        close(mean, magnets, 0.01);
        close(noise, is, 0.1);
    }
    close(of(0x3D)[0].1, 9.5, 0.1); // OSR1 at its least
    close(of(0xCD)[0].1, 1.5, 0.2); // OSR2 at its most
}
