//! The C5's IO6, which has the card slot's switch at its other end.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosim::{gpio_drive, register, Claim, Client, Payload};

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

/// Claim @claim on the C5, at its `--cosim-tcp`.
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
    /// Of the C5 at @c5, with a card in the slot or not.
    pub fn attach(c5: &str, card: bool) -> io::Result<Pins> {
        let mut from = join(c5, "kodedot-c5-pins", Claim::Gpio { drive: 1 << PIN_CARD, watch: 0, edge: 0, pwm: 0 })?;
        let pins = Pins { c5: from.sender(), card: Arc::new(Mutex::new(card)) };
        pins.set_card(card);
        // Its reset lets the pins go, and the switch is still there.
        let again = pins.clone();
        std::thread::Builder::new().name("c5 pins".into()).spawn(move || {
            while let Ok(Some(m)) = from.next_message() {
                if let Payload::ChipReset { .. } = m.payload {
                    let card = *again.card.lock().unwrap_or_else(PoisonError::into_inner);
                    again.set_card(card);
                }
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
