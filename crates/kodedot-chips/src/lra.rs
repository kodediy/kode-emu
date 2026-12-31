//! The vibration motor on the haptic driver's output: a Leader LD0832BC, a
//! linear resonant actuator, which is a mass on a spring pushed by a coil.
//!
//! Its maker's specification gives 21 ohm, 1.8 Vrms rated and 1.9 at most, and
//! 1.0 Grms at the rated voltage on a 100 g jig, as the least a good one does.
//!
//! Its pitch and how fast it starts and stops are what a real Kode Dot measured
//! with its own accelerometer (tools/haptic_bench): 240 Hz, where the specification
//! says 235, and 17 ms, where it only has limits, 50 ms to half the vibration and
//! 80 back. Short pushes come out as they were measured, within some 6 % of the
//! peak. A long one leaves a tail that dies slower, and this has none.
//!
//! The mass is one complex number that turns at the resonance and shrinks: its
//! length is how much it vibrates, and its real part goes as the mass's speed,
//! so as the voltage that the motor gives back (its BEMF).

use std::f64::consts::{SQRT_2, TAU as TURN};

pub const F0_HZ: f64 = 240.0;
pub const OHM: f64 = 21.0;
const RATED_V: f64 = 1.8;
/// The time constant of its vibration, in seconds.
const TAU: f64 = 0.0173;
/// The vibration, in Grms, is this times the length of `z`.
const G: f64 = 1.0 / (RATED_V * SQRT_2 * TAU / 2.0);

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
