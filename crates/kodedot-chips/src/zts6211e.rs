//! The board's microphone, ZTS6211E: an analog one, with its figures of the
//! data sheet. How it hears each frequency is a drawing there, which the board
//! puts before this.

/// Volts (rms) of a sound of 94 dB SPL: -38 dBV.
const SENSITIVITY_V: f64 = 0.012_589;
/// Its own noise, 65 dB less.
const NOISE_V: f64 = 7.079e-6;
/// The loudest it hears, 125 dB SPL, in sounds of 94: past it, it is cut.
const MOST: f64 = 35.48;

/// The volts of @sound, where 1 is the peak of a sine of 94 dB SPL, with a
/// @noise of an rms of 1.
pub fn zts6211e(sound: f64, noise: f64) -> f64 {
    sound.clamp(-MOST, MOST) * SENSITIVITY_V * std::f64::consts::SQRT_2 + noise * NOISE_V
}
