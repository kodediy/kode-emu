//! A yellow TT gear motor (1:48) on a channel of the Robotics module's bridge
//! (an AT8833), on the Kode Dot's 5 V: from what its two inputs say and how
//! fast it turns, its torque and what it takes from the 5 V.
//!
//! The motor's figures are a data sheet's (Adafruit 3777, at 6 V: 250 rpm and
//! 0.16 A with nothing on its shaft, 1.5 A and 0.0785 N m held still), all as
//! seen at the output shaft; its coil's inductance is an estimate. The gears'
//! rubbing and what turns inside are the scene's (the joint's `frictionloss`
//! and `armature`). None of it has been measured on Kode's.

/// J3's 5 V.
const VOLTS: f64 = 5.0;
/// The coil and its brushes, ohms.
const OHMS: f64 = 4.0;
/// Volts it makes per rad/s of its shaft, and N m per ampere.
const KE: f64 = 0.205;
const KT: f64 = 0.0586;
/// Estimated, henries: how much current a short pulse leaves.
const HENRIES: f64 = 1.5e-3;
/// Where the module's bridge stops the current of each channel.
pub const LIMIT_A: f64 = 0.4;

/// One input of the bridge: how much of each period it is high, and the period.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub high: f64,
    pub period_ns: u64,
}

/// What a motor does at one moment: its coil's current (its sign, which way it
/// pushes), and what it takes from the 5 V.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Does {
    pub amps: f64,
    pub supply: f64,
}

impl Does {
    /// N m at the output shaft.
    pub fn torque(&self) -> f64 {
        KT * self.amps
    }
}

/// @one and @two, a channel's inputs, with its shaft at @speed (rad/s).
///
/// One high and the other pulsing is slow decay: between pulses the coil is
/// shorted, so its current goes on. One low and the other pulsing is fast
/// decay: between pulses the current goes back to the supply and dies, and at
/// half of the pulse there is next to none.
pub fn drive(one: Input, two: Input, speed: f64) -> Does {
    let (h1, h2) = (one.high.clamp(0.0, 1.0), two.high.clamp(0.0, 1.0));
    if h1 == 0.0 && h2 == 0.0 {
        return Does::default(); // it coasts
    }
    let way = if h1 >= h2 { 1.0 } else { -1.0 };
    let duty = (h1 - h2).abs();
    let back = way * KE * speed;
    let amps = if h1.max(h2) >= 1.0 {
        // Shorted when it is not driven, all of it a brake: what it makes itself runs through it too.
        (VOLTS * duty - back) / OHMS
    } else {
        let period = one.period_ns.max(two.period_ns) as f64 / 1e9;
        // The current of each pulse, up and down again before the next one...
        let up = (VOLTS - back).max(0.0);
        let down = (duty * up / (VOLTS + back).max(0.1)).min(1.0 - duty);
        let pulse = (up * duty * period / HENRIES * (duty + down) / 2.0).min(duty * up / OHMS);
        // ...or never down to none.
        pulse.max((VOLTS * (2.0 * duty - 1.0) - back) / OHMS)
    };
    let amps = amps.clamp(-LIMIT_A, LIMIT_A);
    // The bridge cuts its pulses short at the limit, and takes from the 5 V only during them.
    let taken = duty.min(((amps * OHMS + back) / VOLTS).max(0.0));
    Does { amps: way * amps, supply: (amps * taken).max(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Input = Input { high: 1.0, period_ns: 0 };
    const OFF: Input = Input { high: 0.0, period_ns: 0 };
    /// At the Robotics SDK's 20 kHz.
    fn pulsing(high: f64) -> Input {
        Input { high, period_ns: 50_000 }
    }
    /// What the scene's gears take to turn.
    const RUBBING: f64 = 0.0094;
    /// The speed it settles at against the rubbing, in rpm.
    fn rpm(one: Input, two: Input) -> f64 {
        let mut w = 0.0;
        for _ in 0..200_000 {
            let t = drive(one, two, w).torque();
            w += if w == 0.0 && t.abs() <= RUBBING { 0.0 } else { (t - RUBBING * (t + w).signum()) * 0.05 };
        }
        w * 60.0 / std::f64::consts::TAU
    }

    #[test]
    fn it_turns_as_the_data_sheet_says_at_its_voltage() {
        // 250 rpm at 6 V is some 200 at 5.
        assert!((190.0..215.0).contains(&rpm(ON, OFF)), "{}", rpm(ON, OFF));
        assert!((rpm(ON, OFF) + rpm(OFF, ON)).abs() < 0.1, "the other way as fast");
    }

    #[test]
    fn held_still_it_takes_what_the_bridge_lets_it() {
        assert_eq!(drive(ON, OFF, 0.0).amps, LIMIT_A);
        let supply = drive(ON, OFF, 0.0).supply;
        assert!((supply - 0.128).abs() < 1e-3, "4 ohms at 0.4 A are 1.6 V of the 5: {supply}");
    }

    #[test]
    fn half_the_pulse_turns_it_in_slow_decay_and_not_in_fast() {
        assert!((70.0..110.0).contains(&rpm(ON, pulsing(0.5))), "{}", rpm(ON, pulsing(0.5)));
        assert_eq!(rpm(pulsing(0.5), OFF), 0.0);
        assert!(rpm(pulsing(0.9), OFF) > 100.0);
    }

    #[test]
    fn both_high_brake_it_and_both_low_let_it_go() {
        assert!(drive(ON, ON, 10.0).torque() < -0.01);
        assert_eq!(drive(ON, ON, 10.0).supply, 0.0);
        assert_eq!(drive(OFF, OFF, 10.0), Does::default());
    }
}
