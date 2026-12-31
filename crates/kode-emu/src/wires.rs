//! Reads how the P4 has the codec's wires, each time that the board asks:
//! esp-emu gives the samples of the I2S, and not its format on the wires nor its
//! MCLK. What they come to is [`kodedot_board::wires`]'s.
//!
//! The chip stands still for a few milliseconds each time, so it is read when
//! the sound is set up and not as it plays.

use kodedot_board::wires::{Wires, REGISTERS};

use crate::registers::Stopped;

/// None: they cannot be read.
pub fn read(s: &mut Stopped) -> Option<Wires> {
    let all: Vec<u32> = REGISTERS.iter().flat_map(|&(at, n)| (0..n as u32).map(move |i| at + 4 * i)).collect();
    let mut words = s.words(&all).ok()?.into_iter();
    let blocks: Vec<_> = REGISTERS.iter().map(|&(_, n)| words.by_ref().take(n).collect()).collect();
    Wires::read(&blocks)
}
