//! Three of the C5's pins that have the rest of the Kode Dot at their other end:
//! IO3, which it raises to wake the P4 (the P4's GPIO2); IO2, by which the P4
//! wakes it (the P4's GPIO3); and IO6, the card slot's switch.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

use cosim::client::Sender;
use cosim::{gpio_drive, register, Claim, Client, Payload};

const PIN_WAKES_P4: u8 = 3;
const P4_PIN_WOKEN: u8 = 2;
const PIN_WOKEN: u8 = 2;
const P4_PIN_WAKES_C5: u8 = 3;
const PIN_CARD: u8 = 6;

/// The switch closes to ground with a card in, and its pull-up holds it high
/// without one: as such slots have it, and not measured on a Kode Dot.
fn switch(card: bool) -> bool {
    !card
}

/// What is at the other end of each wire, kept: a chip's reset lets its own
/// pins go, and what drives them is still there.
#[derive(Default)]
struct Levels {
    card: AtomicBool,
    to_p4: AtomicBool,
    to_c5: AtomicBool,
}

#[derive(Clone)]
pub struct Pins {
    c5: Sender,
    p4: Sender,
    levels: Arc<Levels>,
}

/// Claim @claim on one of the two chips, at its `--cosim-tcp`.
fn join(cosim: &str, name: &str, claim: Claim) -> io::Result<Client> {
    let mut client = Client::connect(cosim, Duration::from_secs(10))?;
    client.send(&register(name, &[claim]))?;
    loop {
        match client.next_message()? {
            None => return Err(io::ErrorKind::UnexpectedEof.into()),
            Some(m) => match m.payload {
                Payload::Registered { accepted: true, .. } => return Ok(client),
                Payload::Registered { reason, .. } => return Err(io::Error::other(reason)),
                _ => {}
            },
        }
    }
}

impl Pins {
    /// Between the C5 at @c5 and the P4 at @p4, with a card in the slot or not.
    pub fn attach(c5: &str, p4: &str, card: bool) -> io::Result<Pins> {
        let gpio = |drive, watch| Claim::Gpio { drive, watch, edge: 0, pwm: 0 };
        let mut c5 = join(c5, "kodedot-c5-pins", gpio(1 << PIN_CARD | 1 << PIN_WOKEN, 1 << PIN_WAKES_P4))?;
        let mut p4 = join(p4, "kodedot-c5-wakes", gpio(1 << P4_PIN_WOKEN, 1 << P4_PIN_WAKES_C5))?;
        let pins = Pins { c5: c5.sender(), p4: p4.sender(), levels: Arc::default() };
        pins.levels.card.store(card, Relaxed);
        pins.drive_c5();
        pins.drive_p4();
        let of = pins.clone();
        std::thread::Builder::new().name("p4 wakes c5".into()).spawn(move || {
            while let Ok(Some(m)) = p4.next_message() {
                match m.payload {
                    Payload::Level { pin: P4_PIN_WAKES_C5, level } => of.levels.to_c5.store(level, Relaxed),
                    Payload::ChipReset { .. } => {
                        of.levels.to_c5.store(false, Relaxed);
                        of.drive_p4();
                    }
                    _ => continue,
                }
                of.drive_c5();
            }
        })?;
        let of = pins.clone();
        std::thread::Builder::new().name("c5 wakes p4".into()).spawn(move || {
            while let Ok(Some(m)) = c5.next_message() {
                match m.payload {
                    Payload::Level { pin: PIN_WAKES_P4, level } => of.levels.to_p4.store(level, Relaxed),
                    Payload::ChipReset { .. } => {
                        of.levels.to_p4.store(false, Relaxed);
                        of.drive_c5();
                    }
                    _ => continue,
                }
                of.drive_p4();
            }
        })?;
        Ok(pins)
    }

    fn drive_c5(&self) {
        let _ = self.c5.send(&gpio_drive(0, PIN_CARD, switch(self.levels.card.load(Relaxed))));
        let _ = self.c5.send(&gpio_drive(0, PIN_WOKEN, self.levels.to_c5.load(Relaxed)));
    }

    fn drive_p4(&self) {
        let _ = self.p4.send(&gpio_drive(0, P4_PIN_WOKEN, self.levels.to_p4.load(Relaxed)));
    }

    /// A card goes into the slot, or comes out.
    pub fn set_card(&self, card: bool) {
        self.levels.card.store(card, Relaxed);
        self.drive_c5();
    }
}
