//! The ESP32-P4's LP core, which esp-emu 1.7.0 does not have: its processor
//! ([`cpu`]), what it calls in its ROM ([`rom`]) and its peripherals ([`soc`],
//! [`i2c`]). It knows nothing of esp-emu: the rest of the chip is an
//! [`soc::Outside`], which `kode-emu` gives it over the emulator's debugger.

pub mod cpu;
pub mod i2c;
pub mod rom;
pub mod soc;
