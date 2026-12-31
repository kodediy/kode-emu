//! The noise of a sensor: random, and the same every time it runs, so that a
//! test that passed passes again.

pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Noise(seed)
    }

    /// The next one, of a spread (rms) of 1 and never past 3.5.
    pub fn next(&mut self) -> f64 {
        // SplitMix64, and the sum of its four parts, which is close enough to a bell.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut v = self.0;
        v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        v ^= v >> 31;
        let sum: f64 = (0..4).map(|i| (v >> (16 * i) & 0xFFFF) as f64 / 65535.0 - 0.5).sum();
        sum * 3f64.sqrt()
    }

    pub fn three(&mut self) -> [f64; 3] {
        [self.next(), self.next(), self.next()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_the_spread_it_says_and_is_the_same_again() {
        let take = || {
            let mut n = Noise::new(7);
            (0..10_000).map(|_| n.next()).collect::<Vec<_>>()
        };
        let v = take();
        let mean = v.iter().sum::<f64>() / 1e4;
        let rms = (v.iter().map(|x| x * x).sum::<f64>() / 1e4).sqrt();
        assert!(mean.abs() < 0.03 && (rms - 1.0).abs() < 0.03, "{mean} {rms}");
        assert_eq!(v, take());
    }
}
