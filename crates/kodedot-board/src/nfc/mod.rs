//! The Kode Dot's NFC: its chip, an ST25R3916B ([`chip`]), and what can be
//! held to its antenna: cards and tags ([`tag`]), or a phone that reads the
//! card that the Kode Dot plays ([`phone`]). What crosses between them are
//! frames with their bits and their times ([`air`]), so whatever drives the
//! chip gets what it would from a real one: kode-sdk through ST's RFAL,
//! another library, or code that writes the registers.

pub mod air;
pub mod chip;
mod classic;
mod crypto1;
mod ndef;
pub mod peer;
pub mod phone;
pub mod tag;
mod type2;
mod type4;
mod types;
mod wave;

pub use chip::{St25r3916, PIN_CLK, PIN_CS, PIN_MISO, PIN_MOSI};
pub use phone::Reading;
pub use tag::{Tag, KINDS};

#[cfg(test)]
mod tests;
