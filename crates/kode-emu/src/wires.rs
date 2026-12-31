//! Reads how the P4 has the codec's wires, each time that the board asks:
//! esp-emu gives the samples of the I2S, and not its format on the wires nor its
//! MCLK. What they come to is [`kodedot_board::wires`]'s.
//!
//! The chip stands still for a few milliseconds each time, so it is read when
//! the sound is set up and not as it plays.

use kodedot_board::wires::{Wires, REGISTERS};

use crate::registers::Registers;

/// Of a chip that is stopped. None: they cannot be read.
pub fn read(chip: &mut Registers) -> Option<Wires> {
    let blocks: Result<Vec<_>, _> = REGISTERS.iter().map(|&(at, n)| chip.words(at, n)).collect();
    Wires::read(&blocks.ok()?)
}
