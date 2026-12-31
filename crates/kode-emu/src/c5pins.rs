//! Two of the C5's pins that have the rest of the Kode Dot at their other end:
//! IO3, which it raises to wake the P4 (the P4's GPIO2), and IO6, the card
//! slot's switch.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosim::{gpio_drive, register, Claim, Client, Payload};

const PIN_WAKES_P4: u8 = 3;
const P4_PIN_WOKEN: u8 = 2;
const PIN_CARD: u8 = 6;

/// The switch closes to ground with a card in, and its pull-up holds it high
/// without one: as such slots have it, and not measured on a Kode Dot.
fn switch(card: bool) -> bool {
    !card
}

#[derive(Clone)]
pub struct Pins {
    c5: cosim::client::Sender,
    card: Arc<Mutex<bool>>,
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
        let pins = Claim::Gpio { drive: 1 << PIN_CARD, watch: 1 << PIN_WAKES_P4, edge: 0, pwm: 0 };
        let mut from = join(c5, "kodedot-c5-pins", pins)?;
        let mut to = join(p4, "kodedot-c5-wakes", Claim::Gpio { drive: 1 << P4_PIN_WOKEN, watch: 0, edge: 0, pwm: 0 })?;
        let pins = Pins { c5: from.sender(), card: Arc::new(Mutex::new(card)) };
        pins.set_card(card);
        let wake = Arc::new(Mutex::new(false));
        let woken = to.sender();
        woken.send(&gpio_drive(0, P4_PIN_WOKEN, false))?;
        // Either chip's reset lets its own pins go, and what drives them from
        // the other end is still there.
        let (held, back) = (wake.clone(), woken.clone());
        std::thread::Builder::new().name("c5 wakes p4".into()).spawn(move || {
            while let Ok(Some(m)) = to.next_message() {
                if let Payload::ChipReset { .. } = m.payload {
                    let _ =
                        back.send(&gpio_drive(0, P4_PIN_WOKEN, *held.lock().unwrap_or_else(PoisonError::into_inner)));
                }
            }
        })?;
        let again = pins.clone();
        std::thread::Builder::new().name("c5 pins".into()).spawn(move || {
            while let Ok(Some(m)) = from.next_message() {
                let level = match m.payload {
                    Payload::Level { pin: PIN_WAKES_P4, level } => level,
                    Payload::ChipReset { .. } => {
                        let card = *again.card.lock().unwrap_or_else(PoisonError::into_inner);
                        again.set_card(card);
                        false
                    }
                    _ => continue,
                };
                *wake.lock().unwrap_or_else(PoisonError::into_inner) = level;
                let _ = woken.send(&gpio_drive(0, P4_PIN_WOKEN, level));
            }
        })?;
        Ok(pins)
    }

    /// A card goes into the slot, or comes out.
    pub fn set_card(&self, card: bool) {
        *self.card.lock().unwrap_or_else(PoisonError::into_inner) = card;
        let _ = self.c5.send(&gpio_drive(0, PIN_CARD, switch(card)));
    }
}
