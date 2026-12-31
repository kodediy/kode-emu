//! The vibration motor on the haptic driver's output: a Leader LD0832BC, a
//! linear resonant actuator, which is a mass on a spring pushed by a coil.
//!
//! Its maker's specification gives 21 ohm, 1.8 Vrms rated and 1.9 at most, and
//! 1.0 Grms at the rated voltage on a 100 g jig, as the least a good one does.
//!
//! Its pitch, how fast it starts and stops and how little it does with a soft push
//! are what a real Kode Dot measured with its own accelerometer (tools/haptic_bench,
//! HAPTIC_CURVES): 240 Hz, where the specification says 235; 23 ms, where it only has
//! limits, 50 ms to half the vibration and 80 back; and the first 0.25 V of any push
//! move nothing, so that 40 % of the volts give 31 % of the hit. Sixteen vibrations,
//! soft, strong, growing, fading and braked, come out within some 5 % of their peak on
//! average, 8 % the lightest. What is left is mostly the first milliseconds, where the
//! real one is slower, and a small bounce after a brake: they fit a second resonance,
//! perhaps of the case on the table, and this has none.
//!
//! The mass is one complex number that turns at the resonance and shrinks: its
//! length is how much it vibrates, and its real part goes as the mass's speed,
//! so as the voltage that the motor gives back (its BEMF).

use std::f64::consts::{SQRT_2, TAU as TURN};

pub const F0_HZ: f64 = 240.0;
pub const OHM: f64 = 21.0;
const RATED_V: f64 = 1.8;
/// The time constant of its vibration, in seconds.
const TAU: f64 = 0.023;
/// The volts of any push that move nothing.
const IDLE_V: f64 = 0.25;
/// What the rest does of a rated sine, against a motor with no such loss.
const LEFT: f64 = 0.875;
/// The vibration, in Grms, is this times the length of `z`.
const G: f64 = 1.0 / (RATED_V * SQRT_2 * LEFT * TAU / 2.0);

/// What one step of a given length does to it.
#[derive(Clone, Copy, Default)]
pub struct Step {
    dt: f64,
    /// How `z` turns and shrinks, and what a volt adds to it.
    turn: (f64, f64),
    volt: (f64, f64),
}

impl Step {
    pub fn of(dt: f64) -> Self {
        let turn = turned(dt);
        // (e^(l dt) - 1) / l, with l = -1/TAU + i w: a voltage held through the step.
        let (re, im) = (-1.0 / TAU, TURN * F0_HZ);
        let (a, b, n) = (turn.0 - 1.0, turn.1, re * re + im * im);
        Step { dt, turn, volt: ((a * re + b * im) / n, (b * re - a * im) / n) }
    }

    pub fn dt(&self) -> f64 {
        self.dt
    }
}

fn turned(dt: f64) -> (f64, f64) {
    let (k, a) = ((-dt / TAU).exp(), TURN * F0_HZ * dt);
    (k * a.cos(), k * a.sin())
}

/// The motor at one instant, left to ring from then on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shake((f64, f64));

impl Shake {
    /// How fast its mass changes speed @dt seconds later, in g, on the
    /// specification's jig.
    pub fn g(&self, dt: f64) -> f64 {
        let (c, s) = turned(dt);
        (self.0 .0 * s + self.0 .1 * c) * G * SQRT_2
    }
}

#[derive(Default)]
pub struct Lra {
    z: (f64, f64),
}

impl Lra {
    pub fn push(&mut self, s: &Step, volts: f64) {
        let volts = (volts.abs() - IDLE_V).max(0.0).copysign(volts);
        self.turn(s.turn);
        self.z.0 += s.volt.0 * volts;
        self.z.1 += s.volt.1 * volts;
    }

    /// Left alone for @dt seconds: it rings.
    pub fn ring(&mut self, dt: f64) {
        self.turn(turned(dt));
    }

    fn turn(&mut self, (c, s): (f64, f64)) {
        self.z = (self.z.0 * c - self.z.1 * s, self.z.0 * s + self.z.1 * c);
    }

    pub fn still(&mut self) {
        self.z = (0.0, 0.0);
    }

    /// How much it vibrates, in Grms on the specification's jig.
    pub fn g(&self) -> f64 {
        self.z.0.hypot(self.z.1) * G
    }

    pub fn shake(&self) -> Shake {
        Shake(self.z)
    }

    /// Which way the voltage it gives back goes.
    pub fn bemf(&self) -> f64 {
        self.z.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The most it vibrates in @ms of a sine of @volts rms.
    fn hit(ms: usize, volts: f64) -> f64 {
        let (hz, mut m, mut most) = (48_000.0, Lra::default(), 0.0f64);
        let s = Step::of(1.0 / hz);
        for i in 0..ms * 48 {
            m.push(&s, volts * SQRT_2 * (TURN * F0_HZ * i as f64 / hz).sin());
            most = most.max(m.g());
        }
        most
    }

    #[test]
    fn a_soft_push_does_less_than_its_share_as_measured() {
        assert!((hit(500, RATED_V) - 1.0).abs() < 0.03, "{}", hit(500, RATED_V));
        let part = hit(12, 0.4 * RATED_V) / hit(12, RATED_V);
        assert!((part - 0.31).abs() < 0.03, "{part}");
        assert_eq!(hit(12, 0.1), 0.0);
    }
}
