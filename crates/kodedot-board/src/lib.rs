//! The Kode Dot's board on esp-emu's co-simulation bus, whatever carries the
//! bus: kode-emu's socket or a browser tab's byte queues. [`dot::Dot`] is the
//! board; the other modules are the models it puts on the bus beside
//! kodedot-chips' I2C chips.

pub mod audio;
pub mod dot;
mod filter;
pub mod ir;
pub mod near;
pub mod nfc;
pub mod page;
pub mod panel;
pub mod proto;
pub mod rfid;
pub mod tof;
pub mod wires;

pub use dot::{Dot, Near, Out};
