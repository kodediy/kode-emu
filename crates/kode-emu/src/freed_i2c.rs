//! The pins that an app has taken its I2C bus off.
//!
//! ESP-IDF, when a bus is deleted, turns its pins' outputs off and leaves the
//! bus's signal chosen on them: the wires have nobody. esp-emu goes by the
//! signal alone (1.7.0), so what is on those pins would go on answering the
//! app's next bus, on others: a camera looked for one way round and then the
//! other would be found both ways. Here such a pin is given back to being a
//! plain GPIO, which with its output off is the same thing to the board.
//!
//! What it does not do: it takes up to two turns of [`EVERY`], and an app that
//! goes back to pins it has used, and to others, faster than that still finds
//! the part on both.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::registers::{Chip, Stopped};

const EVERY: Duration = Duration::from_millis(40);

// The P4's registers (ESP-IDF, soc/esp32p4/register/hw_ver3).
const GPIO: u32 = 0x500E_0000;
/// Which of GPIO0 to GPIO31 have their outputs on.
const ENABLE: u32 = GPIO + 0x20;
const fn out_sel(gpio: u32) -> u32 {
    GPIO + 0x558 + 4 * gpio
}
/// What a pin puts out: the signal, or its own level.
const SIGNAL: u32 = 0x1FF;
const PLAIN: u32 = 0x100;
/// The clock and data of I2C0 and I2C1.
const I2C: std::ops::RangeInclusive<u32> = 68..=71;
/// J3's: GPIO8 to GPIO21.
const PINS: std::ops::RangeInclusive<u32> = 8..=21;

/// Who looks at them; dropped, nobody does. Each look stops the chip: for while
/// there is a part on J3 that talks I2C.
pub struct Freed(Arc<AtomicBool>);

impl Freed {
    pub fn serve(chip: Chip) -> io::Result<Freed> {
        let over = Arc::new(AtomicBool::new(false));
        let stop = over.clone();
        std::thread::Builder::new().name("freed-i2c".into()).spawn(move || {
            let mut before = 0;
            while !stop.load(Ordering::SeqCst) {
                // While the chip crashes it cannot be reached: it comes back.
                before = chip.at_once(move |s| turn(s, before)).unwrap_or(0);
                std::thread::sleep(EVERY);
            }
        })?;
        Ok(Freed(over))
    }
}

impl Drop for Freed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Frees the pins that were off a bus at the last turn too (@before, a bit for
/// each GPIO): at one alone, a driver might be half way through taking them.
/// Gives those that are off one now.
fn turn(s: &mut Stopped, before: u32) -> io::Result<u32> {
    let asked: Vec<u32> = std::iter::once(ENABLE).chain(PINS.map(out_sel)).collect();
    let said = s.words(&asked)?;
    let off = PINS
        .zip(&said[1..])
        .filter(|(pin, sel)| I2C.contains(&(**sel & SIGNAL)) && said[0] >> pin & 1 == 0)
        .fold(0, |m, (pin, _)| m | 1 << pin);
    let free: Vec<_> = PINS.filter(|pin| off & before & 1 << pin != 0).map(|pin| (out_sel(pin), PLAIN)).collect();
    if !free.is_empty() {
        s.write(&free)?;
    }
    Ok(off & !before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_off_a_bus_is_freed_at_the_second_look_and_one_on_a_bus_is_not() {
        let (at, _) = crate::registers::tests::stub("T02thread:1;");
        let chip = Chip::connect(at).unwrap();
        let sels = [8, 10, 15, 16].map(out_sel);
        // A bus on GPIO8, a PWM that is off on GPIO10, and a bus gone from the others.
        let all = [(ENABLE, 1 << 8), (sels[0], 0x444), (sels[1], 0x20), (sels[2], 0x445), (sels[3], 0x444)];
        chip.at_once(move |s| s.write(&all)).unwrap();
        let off = chip.at_once(|s| turn(s, 0)).unwrap();
        assert_eq!(off, 1 << 15 | 1 << 16);
        assert_eq!(chip.read(sels).unwrap(), [0x444, 0x20, 0x445, 0x444]);
        assert_eq!(chip.at_once(move |s| turn(s, off)).unwrap(), 0);
        assert_eq!(chip.read(sels).unwrap(), [0x444, 0x20, PLAIN, PLAIN]);
    }
}
