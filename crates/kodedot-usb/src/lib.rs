//! The computer on the other end of the Kode Dot's USB cable, for kode-emu
//! and for a browser tab alike: [`usbhost`] is the computer, [`usblink`]
//! carries its frames to esp-emu's co-simulation USB host, [`hid`] and
//! [`usbconfig`] read what the device says it is. And the other way round,
//! [`gadget`] is what is plugged into it when the firmware is the host.

pub mod gadget;
pub mod hid;
pub mod usbconfig;
pub mod usbhost;
pub mod usblink;

use kodedot_board::proto;
