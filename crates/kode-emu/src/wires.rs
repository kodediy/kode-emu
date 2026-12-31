//! Reads how the P4 has the codec's wires, over its `--gdb`, each time that the
//! board asks: esp-emu gives the samples of the I2S, and not its format on the
//! wires nor its MCLK. What they come to is [`kodedot_board::wires`]'s.
//!
//! The chip stands still for a few milliseconds each time, so it is read when
//! the sound is set up and not as it plays.

use std::net::SocketAddr;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use kodedot_board::wires::{Wires, REGISTERS};

use crate::chips::Handle;
use crate::registers::Registers;

/// How long a crash may wait to be told ([`Registers::look`]).
const LOOKS_EVERY: Duration = Duration::from_millis(20);
/// esp-emu does not hear a stop that is right after the chip went on.
const APART: Duration = Duration::from_millis(10);

/// Reads them from a thread of its own, for @board, whenever something is sent:
/// the bus has to be answered meanwhile. None: that esp-emu cannot be read.
pub fn watch(at: SocketAddr, board: Handle) -> Option<mpsc::Sender<()>> {
    let mut chip = Registers::connect(at).ok()?;
    let (ask, asked) = mpsc::channel();
    let read = move || loop {
        let gone = match asked.recv_timeout(LOOKS_EVERY) {
            Ok(()) => {
                std::thread::sleep(APART);
                while asked.try_recv().is_ok() {}
                let blocks = chip.blocks(&REGISTERS);
                board.set_wires(blocks.ok().and_then(|b| Wires::read(&b)));
                false
            }
            Err(RecvTimeoutError::Timeout) => chip.look().is_err(),
            Err(RecvTimeoutError::Disconnected) => true,
        };
        if gone {
            return;
        }
    };
    std::thread::Builder::new().name("wires".into()).spawn(read).ok()?;
    Some(ask)
}
