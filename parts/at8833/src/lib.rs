// SPDX-License-Identifier: GPL-3.0-or-later
//! The Kode Robotics module (KDROB001): its dual H-bridge, an AT8833 (a
//! DRV8833 pin for pin), with a yellow TT gear motor on each output, as an
//! esp-emu virtual part.
//!
//! What the Kode Robotics SDK (`kode-robotics-sdk`, robotics_bsp.h) asks of
//! the module:
//!
//! - **Being found:** SCL, SDA and nFAULT held high by the module's pull-ups
//!   (R401, R402, R501), the bridge's inputs left to the chip's own
//!   pull-downs. A part drives, so the three are driven high.
//! - **The bridge:** each channel follows its two inputs as the DRV8833's
//!   truth table has it, a PWM on an input taken as its duty: IN1 high and
//!   IN2 low drives forward, the other way reverse, both low lets the motor
//!   coast, both high brakes it. With one input held high and the other a
//!   PWM (slow decay), what drives is what the PWM leaves high. nSLEEP low
//!   puts both channels to sleep: they coast.
//! - **The motors:** a TT gear motor (1:48) turns at about 200 rpm on the
//!   Dot's 5 V with nothing on its shaft, in proportion to what drives it,
//!   and reaches it, or stops, with its inertia.
//! - **The servo:** J402 takes an SG90 micro servo, its signal on the SERVO
//!   line, pulses 20 ms apart: 500 us is 0 degrees and 2500 us 180, as the
//!   SDK has them. It turns there as an SG90 does, speeding up and slowing
//!   down on the way, and stops at its stops;
//!   with no pulses it goes limp where it was.
//!
//! README.md lists what it leaves out.

use esp_part::prelude::*;

/// A TT gear motor's speed with nothing on its shaft, on the Dot's 5 V (its
/// datasheets give 200 rpm at 5 V, 1:48).
const TT_RPM_5V: f64 = 200.0;
/// How fast a motor follows: its time constant, in seconds, driven, braked
/// (the windings shorted) and coasting (only friction).
const TAU_DRIVEN: f64 = 0.12;
const TAU_BRAKED: f64 = 0.03;
const TAU_COASTING: f64 = 0.4;

/// An SG90's speed: 0.1 s for 60 degrees (its datasheet, 4.8 V).
const SERVO_DEG_PER_S: f64 = 600.0;
/// How hard it speeds up and slows down, degrees a second squared: its top
/// speed in a little under a tenth of a second, as a small geared motor.
const SERVO_ACCEL: f64 = 8000.0;
/// Its controller near the target: the speed in proportion to what is left,
/// per second, so the last degrees come slowly.
const SERVO_GAIN: f64 = 40.0;
/// The pulses for 0 and 180 degrees (robotics_bsp.h, by default).
const SERVO_US_AT_0: f64 = 500.0;
const SERVO_US_AT_180: f64 = 2500.0;

/// The board's names for the module's lines.
const SCL: &str = "SCL";
const SDA: &str = "SDA";
const NFAULT: &str = "NFAULT";
const NSLEEP: &str = "NSLEEP";
const SERVO: &str = "SERVO";
const INPUTS: [&str; 4] = ["AIN1", "AIN2", "BIN1", "BIN2"];

/// What a channel does now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bridge {
    Coast,
    Brake,
    /// -1 (full reverse) to 1 (full forward).
    Drive(f64),
}

impl Bridge {
    fn name(self) -> &'static str {
        match self {
            Bridge::Coast => "coast",
            Bridge::Brake => "brake",
            Bridge::Drive(d) if d > 0.0 => "forward",
            Bridge::Drive(d) if d < 0.0 => "reverse",
            Bridge::Drive(_) => "coast",
        }
    }
}

/// One input: its level, and the PWM on it if there is one.
#[derive(Clone, Copy, Default)]
struct Input {
    pin: Option<u32>,
    level: bool,
    /// The fraction of each period it is high, while a PWM runs on it.
    duty: Option<f64>,
}

impl Input {
    /// How much of the time it is high.
    fn high(&self) -> f64 {
        self.duty.unwrap_or(if self.level { 1.0 } else { 0.0 })
    }
}

#[derive(Default)]
struct At8833 {
    scl: Option<u32>,
    sda: Option<u32>,
    nfault: Option<u32>,
    nsleep: Option<u32>,
    /// AIN1, AIN2, BIN1, BIN2.
    inputs: [Input; 4],
    /// nSLEEP's level: the module's R502 pulls it up, so unwired or let go it
    /// is awake.
    asleep: bool,
    /// The two motors' speeds, rpm, and when they were last worked out.
    rpm: [f64; 2],
    last_ns: u64,
    /// The pull-ups' levels, put on the lines once.
    held: usize,
    /// J402's signal, the width of its pulses (us) while they come, and
    /// where the servo's shaft is, degrees.
    servo: Option<u32>,
    servo_pulse_us: Option<f64>,
    servo_angle: f64,
    /// Its speed, degrees a second.
    servo_speed: f64,
}

impl At8833 {
    /// Channel 0 (A) or 1 (B), from its two inputs.
    fn bridge(&self, ch: usize) -> Bridge {
        let (in1, in2) = (self.inputs[2 * ch], self.inputs[2 * ch + 1]);
        if self.asleep {
            return Bridge::Coast;
        }
        let (h1, h2) = (in1.high(), in2.high());
        if h1 == 0.0 && h2 == 0.0 {
            Bridge::Coast
        } else if h1 == 1.0 && h2 == 1.0 {
            Bridge::Brake
        } else {
            Bridge::Drive(h1 - h2)
        }
    }

    /// The motors' speeds moved on to @now_ns, each towards what its channel
    /// asks, at its motor's pace.
    fn run_to(&mut self, now_ns: u64) {
        if now_ns <= self.last_ns {
            // The chip reset, or nothing has passed.
            self.last_ns = now_ns;
            return;
        }
        let dt = (now_ns - self.last_ns) as f64 / 1e9;
        self.last_ns = now_ns;
        self.run_servo(dt);
        for ch in 0..2 {
            let (target, tau) = match self.bridge(ch) {
                Bridge::Coast => (0.0, TAU_COASTING),
                Bridge::Brake => (0.0, TAU_BRAKED),
                Bridge::Drive(d) => (d * TT_RPM_5V, TAU_DRIVEN),
            };
            let r = &mut self.rpm[ch];
            *r += (target - *r) * (1.0 - (-dt / tau).exp());
            if (*r - target).abs() < 0.05 {
                *r = target;
            }
        }
    }

    /// The servo moved on @dt seconds, a millisecond at a time: towards the
    /// angle of its pulses, as fast as it may stop in time, as close
    /// as its controller asks and as quickly as its motor speeds up.
    fn run_servo(&mut self, dt: f64) {
        let Some(us) = self.servo_pulse_us else {
            self.servo_speed = 0.0;
            return;
        };
        let target = ((us - SERVO_US_AT_0) / (SERVO_US_AT_180 - SERVO_US_AT_0) * 180.0).clamp(0.0, 180.0);
        if dt > 1.0 {
            // Half a turn takes a third of a second: after a second it is there.
            (self.servo_angle, self.servo_speed) = (target, 0.0);
            return;
        }
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(0.001);
            left -= h;
            let err = target - self.servo_angle;
            let want = (SERVO_GAIN * err.abs()).min((2.0 * SERVO_ACCEL * err.abs()).sqrt()).min(SERVO_DEG_PER_S).copysign(err);
            let dv = (want - self.servo_speed).clamp(-SERVO_ACCEL * h, SERVO_ACCEL * h);
            self.servo_speed += dv;
            let next = self.servo_angle + self.servo_speed * h;
            // Never past the target: there, it stops.
            if (target - next) * err <= 0.0 {
                self.servo_angle = target;
                self.servo_speed = 0.0;
            } else {
                self.servo_angle = next;
            }
            if err.abs() < 0.01 {
                self.servo_angle = target;
                self.servo_speed = 0.0;
            }
        }
    }

    fn holds(&self) -> Vec<u32> {
        [self.scl, self.sda, self.nfault].into_iter().flatten().collect()
    }
}

fn mask(pins: impl IntoIterator<Item = Option<u32>>) -> u64 {
    pins.into_iter().flatten().fold(0, |m, p| m | 1u64 << p)
}

impl Device for At8833 {
    const NAME: &'static str = "at8833";
    const ON_MESSAGE: bool = true;

    fn configure(&mut self, config: &PartConfig) {
        let pin = |name: &str| config.pins.get(name).copied();
        self.scl = pin(SCL);
        self.sda = pin(SDA);
        self.nfault = pin(NFAULT);
        self.nsleep = pin(NSLEEP);
        self.servo = pin(SERVO);
        // Not yet aimed: where an SG90 leaves the factory, the middle.
        self.servo_angle = 90.0;
        for (input, name) in self.inputs.iter_mut().zip(INPUTS) {
            input.pin = pin(name);
        }
    }

    /// The pull-ups it holds, nSLEEP's every change, and the inputs as PWM.
    fn claims(&self) -> Vec<Claim> {
        let drive_pins = mask(self.holds().into_iter().map(Some));
        let pwm_pins = mask(self.inputs.iter().map(|i| i.pin).chain([self.servo]));
        let watch_pins = mask([self.nsleep]);
        if drive_pins | pwm_pins | watch_pins == 0 {
            return vec![];
        }
        vec![Claim { what: Some(claim::What::Gpio(GpioClaim { drive_pins, watch_pins, pwm_pins, edge_pins: 0 })) }]
    }

    fn on_pins(&mut self, levels: u64, now_ns: u64) {
        self.run_to(now_ns);
        let at = |p: Option<u32>| p.map(|p| levels >> p & 1 == 1);
        for input in &mut self.inputs {
            if let Some(l) = at(input.pin) {
                input.level = l;
            }
        }
        // Released, the line is R502's: high, awake.
        self.asleep = at(self.nsleep) == Some(false);
    }

    fn on_pwm(&mut self, state: &PwmState) {
        if self.servo == Some(state.pin) {
            self.servo_pulse_us = (state.period_ns > 0 && state.high_ns > 0).then(|| state.high_ns as f64 / 1000.0);
            return;
        }
        if let Some(input) = self.inputs.iter_mut().find(|i| i.pin == Some(state.pin)) {
            input.duty = (state.period_ns > 0).then(|| (state.high_ns as f64 / state.period_ns as f64).clamp(0.0, 1.0));
        }
    }

    fn poll(&mut self, now_ns: u64) -> Option<EmulatorMessage> {
        if let Some(&pin) = self.holds().get(self.held) {
            self.held += 1;
            return Some(drive(pin, true, now_ns));
        }
        self.run_to(now_ns);
        None
    }

    /// Each channel's state and drive, and its motor's speed.
    fn state(&self) -> Option<State> {
        let mut s = State::new().set("awake", !self.asleep);
        if self.servo.is_some() {
            s = s
                .set("servo", if self.servo_pulse_us.is_some() { "holding" } else { "limp" })
                .set("servo_angle", format!("{:.0}", self.servo_angle))
                .set("servo_pulse", self.servo_pulse_us.map(|us| format!("{us:.0}")).unwrap_or_default());
        }
        for (ch, name) in ["a", "b"].into_iter().enumerate() {
            let b = self.bridge(ch);
            let drive = if let Bridge::Drive(d) = b { d } else { 0.0 };
            s = s
                .set(name, b.name())
                .set(&format!("{name}_drive"), format!("{:.0}", drive * 100.0))
                .set(&format!("{name}_rpm"), format!("{:.1}", self.rpm[ch]));
        }
        Some(s)
    }
}

esp_part::export_part!(At8833, buffer = 4096);

#[cfg(test)]
mod tests {
    use super::*;
    use esp_part::Payload;

    /// The module upright on J3, as robotics_bsp.h has it.
    fn wired() -> At8833 {
        let mut part = At8833::default();
        let pins = [
            ("SCL", 8), ("SDA", 9), ("NFAULT", 12), ("BIN1", 13), ("BIN2", 14), ("AIN2", 21), ("NSLEEP", 19),
            ("AIN1", 20), ("SERVO", 11),
        ];
        part.configure(&PartConfig { pins: pins.iter().map(|(n, p)| (n.to_string(), *p)).collect(), ..Default::default() });
        part
    }

    fn pwm(part: &mut At8833, pin: u32, duty: f64) {
        part.on_pwm(&PwmState { pin, period_ns: 50_000, high_ns: (50_000.0 * duty) as u64 });
    }

    fn level(part: &mut At8833, high: &[u32], now_ns: u64) {
        // nSLEEP (19) high unless the test says otherwise.
        part.on_pins(high.iter().fold(0u64, |m, p| m | 1 << p), now_ns);
    }

    #[test]
    fn it_holds_its_pull_ups_watches_nsleep_and_reads_the_inputs_as_pwm() {
        let claims = wired().claims();
        let Some(claim::What::Gpio(g)) = &claims[0].what else { panic!("{claims:?}") };
        assert_eq!(g.drive_pins, (1 << 8) | (1 << 9) | (1 << 12));
        assert_eq!(g.watch_pins, 1 << 19);
        assert_eq!(g.pwm_pins, (1 << 20) | (1 << 21) | (1 << 13) | (1 << 14) | (1 << 11));
        assert!(At8833::default().claims().is_empty(), "unwired, it claims nothing");
    }

    #[test]
    fn scl_sda_and_nfault_are_held_high() {
        let mut part = wired();
        let mut held = vec![];
        while let Some(EmulatorMessage { payload: Some(Payload::GpioDrive(d)), .. }) = part.poll(5) {
            held.push((d.pin, d.level));
        }
        assert_eq!(held, [(8, true), (9, true), (12, true)]);
    }

    #[test]
    fn each_channel_follows_the_drv8833_truth_table() {
        let mut part = wired();
        level(&mut part, &[19], 0);
        assert_eq!((part.bridge(0), part.bridge(1)), (Bridge::Coast, Bridge::Coast), "all low: coast");
        // A: AIN1 a 60 % PWM, AIN2 low: forward at 60 % (fast decay).
        pwm(&mut part, 20, 0.6);
        assert_eq!(part.bridge(0), Bridge::Drive(0.6));
        // B: BIN1 held high, BIN2 a 25 % PWM: forward at 75 % (slow decay).
        level(&mut part, &[19, 13], 0);
        pwm(&mut part, 14, 0.25);
        assert_eq!(part.bridge(1), Bridge::Drive(0.75));
        // B the other way: BIN1 low, BIN2 a 40 % PWM.
        level(&mut part, &[19], 0);
        pwm(&mut part, 14, 0.4);
        assert_eq!(part.bridge(1), Bridge::Drive(-0.4));
        // Both held high: brake. The PWM stopped, the level counts.
        part.on_pwm(&PwmState { pin: 20, period_ns: 0, high_ns: 0 });
        part.on_pwm(&PwmState { pin: 14, period_ns: 0, high_ns: 0 });
        level(&mut part, &[19, 20, 21, 13, 14], 0);
        assert_eq!((part.bridge(0), part.bridge(1)), (Bridge::Brake, Bridge::Brake));
        // nSLEEP low: both asleep, coasting.
        level(&mut part, &[20, 21, 13, 14], 0);
        assert_eq!((part.bridge(0), part.bridge(1)), (Bridge::Coast, Bridge::Coast));
    }

    #[test]
    fn a_motor_runs_up_to_its_speed_and_brakes_faster_than_it_coasts() {
        let mut part = wired();
        level(&mut part, &[19, 20], 0);
        part.poll(0);
        let s = 1_000_000_000;
        part.run_to(s);
        assert!((part.rpm[0] - 200.0).abs() < 0.1, "full forward: {}", part.rpm[0]);
        assert_eq!(part.rpm[1], 0.0, "B was never driven");
        // Braked, it is all but stopped in a tenth of a second.
        level(&mut part, &[19, 20, 21], s);
        part.run_to(s + 100_000_000);
        assert!(part.rpm[0] < 10.0, "braked: {}", part.rpm[0]);
        // Coasting from full speed, it is still turning after the same time.
        level(&mut part, &[19, 20], s + 100_000_000);
        part.run_to(2 * s);
        level(&mut part, &[19], 2 * s);
        part.run_to(2 * s + 100_000_000);
        assert!(part.rpm[0] > 100.0, "coasting: {}", part.rpm[0]);
    }

    #[test]
    fn its_state_says_each_channel_and_its_motor() {
        let mut part = wired();
        level(&mut part, &[19], 0);
        pwm(&mut part, 13, 0.5);
        part.run_to(2_000_000_000);
        let s = part.state().unwrap();
        assert_eq!((s.get("a"), s.get("b"), s.get("b_drive"), s.get("b_rpm")), (Some("coast"), Some("forward"), Some("50"), Some("100.0")));
        assert_eq!(s.get("awake"), Some("true"));
    }

    fn pulse(part: &mut At8833, us: u64) {
        part.on_pwm(&PwmState { pin: 11, period_ns: 20_000_000, high_ns: us * 1000 });
    }

    /// Where the servo is every millisecond from @from_ns for @ms.
    fn path(part: &mut At8833, from_ns: u64, ms: u64) -> Vec<f64> {
        (1..=ms).map(|k| { part.run_to(from_ns + k * 1_000_000); part.servo_angle }).collect()
    }

    #[test]
    fn the_servo_turns_to_its_pulse_at_an_sg90_s_speed() {
        let mut part = wired();
        part.run_to(1);
        // Limp until the first pulse, where the factory left it: the middle.
        let s = part.state().unwrap();
        assert_eq!((s.get("servo"), s.get("servo_angle")), (Some("limp"), Some("90")));
        // 500 us is 0 degrees, 90 away: at its top speed the most of the way,
        // there in under a quarter of a second.
        pulse(&mut part, 500);
        let p = path(&mut part, 1, 400);
        let fastest = p.windows(2).map(|w| (w[0] - w[1]).abs() * 1000.0).fold(0.0, f64::max);
        assert!((fastest - 600.0).abs() < 1.0, "its top speed: {fastest} degrees/s");
        assert!(p[249] < 0.1, "there in a quarter of a second: {}", p[249]);
        // 1500 us is the middle again.
        pulse(&mut part, 1500);
        part.run_to(2_000_000_001);
        let s = part.state().unwrap();
        assert_eq!((s.get("servo"), s.get("servo_angle"), s.get("servo_pulse")), (Some("holding"), Some("90"), Some("1500")));
    }

    #[test]
    fn the_servo_starts_and_stops_gently_and_does_not_overshoot() {
        let mut part = wired();
        part.run_to(1);
        pulse(&mut part, 2500);
        let p = path(&mut part, 1, 600);
        let speed: Vec<f64> = p.windows(2).map(|w| (w[1] - w[0]) * 1000.0).collect();
        // It speeds up: slow in its first hundredth of a second.
        assert!(speed[4] < 300.0, "starting: {} degrees/s", speed[4]);
        // It slows down as it gets there: under half speed in its last degrees.
        let near = p.iter().position(|a| *a > 175.0).unwrap();
        assert!(speed[near] < 300.0, "5 degrees off: {} degrees/s", speed[near]);
        // Never past what it was told, and never backwards.
        assert!(p.iter().all(|a| *a <= 180.0) && speed.iter().all(|v| *v >= 0.0));
        assert!((p[599] - 180.0).abs() < 0.1, "{}", p[599]);
    }

    #[test]
    fn a_pulse_past_its_stops_stops_there_and_no_pulse_lets_it_go_limp() {
        let mut part = wired();
        pulse(&mut part, 2700);
        part.run_to(1_000_000_000);
        assert_eq!(part.servo_angle, 180.0, "its stop, not past it");
        part.on_pwm(&PwmState { pin: 11, period_ns: 0, high_ns: 0 });
        part.run_to(2_000_000_000);
        let s = part.state().unwrap();
        assert_eq!((s.get("servo"), s.get("servo_angle")), (Some("limp"), Some("180")), "limp, where it was");
    }
}
