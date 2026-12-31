//! The speaker's amplifier, NS4150B, as its data sheet (Nsiway) has it: what
//! comes out between VoP and VoN for what goes in between INP and INN.
//!
//! Its gain is its own feedback resistor over the board's two in series with
//! the inputs. A board says what those are, what the load is and what feeds it.
//!
//! Where the data sheets do not say, or say two things:
//! - One has 240 k of feedback and another 300 k. Kode measured 352 mW at the
//!   codec's full scale, which is 240.
//! - One has it wake up in 35 ms (30 as it is powered), as kode-sdk counts on,
//!   and another in 120. The two say 80 ms to turn off: here it goes on sounding.
//! - Under-voltage turns it off, at a voltage that is not given: here under the
//!   3 V that it works from.
//! - How far the output goes is what 1 % of distortion leaves: 1.3 W in 8 ohm
//!   and 2 W in 4 ohm at 5 V are the supply less [`ON_OHM`]. Past that it is cut.
//!
//! Not modelled: it turns off from heat and from too much current, and nobody
//! gives the figures. A short gives nothing, as it should.

const FEEDBACK_OHM: f64 = 240_000.0;
/// Its output transistors, on.
const ON_OHM: f64 = 0.85;
const LEAST_V: f64 = 3.0;
const WAKE_NS: u64 = 35_000_000;
const OFF_NS: u64 = 80_000_000;

pub struct Ns4150b {
    gain: f64,
    load_ohm: f64,
    /// CTRL's level, and since when the output is as it says.
    on: bool,
    at_ns: u64,
}

impl Ns4150b {
    /// With @input_ohm in series with each input and @load_ohm between the
    /// outputs. CTRL is open, which is on.
    pub fn new(input_ohm: f64, load_ohm: f64) -> Self {
        Ns4150b { gain: FEEDBACK_OHM / input_ohm, load_ohm, on: true, at_ns: 0 }
    }

    /// CTRL, from @now_ns: high is on.
    pub fn ctrl(&mut self, on: bool, now_ns: u64) {
        if on == self.on {
            return;
        }
        // One that had not got to start, or to stop, goes on as it was.
        let sounds = self.sounds(now_ns);
        self.on = on;
        self.at_ns = match (on, sounds) {
            (true, false) => now_ns + WAKE_NS,
            (false, true) => now_ns + OFF_NS,
            _ => now_ns,
        };
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    fn sounds(&self, now_ns: u64) -> bool {
        self.on == (now_ns >= self.at_ns)
    }

    /// The time starts again from 0.
    pub fn restart(&mut self) {
        self.at_ns = 0;
    }

    /// The volts of @input as they come out with @supply_v on VCC.
    pub fn out(&self, input: f64, supply_v: f64, now_ns: u64) -> f64 {
        if !self.sounds(now_ns) || supply_v < LEAST_V {
            return 0.0;
        }
        let most = supply_v * self.load_ohm / (self.load_ohm + ON_OHM);
        (input * self.gain).clamp(-most, most)
    }
}
