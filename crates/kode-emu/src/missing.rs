//! The ESP32-P4's peripherals that nobody does here, neither esp-emu nor
//! kode-emu: a firmware that reaches for one is told so, once each time that
//! it starts, instead of being left to wonder why it waits.

use std::sync::{Arc, Mutex, PoisonError};

use crate::loads::Image;
use crate::lp_core::Says;
use crate::registers::AtBreak;

/// Each, by where its registers start.
const ALL: [(u32, &str); 3] =
    [(0x500A_3000, "BitScrambler"), (0x500D_A000, "I3C controller"), (0x500D_F000, "DMA of the UARTs (UHCI)")];

/// Where a firmware takes the registers of one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    pub at: u32,
    pub word: u32,
    what: &'static str,
}

/// Where @image reaches for each.
pub fn reaches(image: &Image) -> Vec<Reach> {
    ALL.iter()
        .flat_map(|(from, what)| image.pages(*from).into_iter().map(|(at, word)| Reach { at, word, what }))
        .collect()
}

#[derive(Clone)]
pub struct Missing {
    says: Says,
    said: Arc<Mutex<Vec<&'static str>>>,
}

impl Missing {
    pub fn new(says: Says) -> Missing {
        Missing { says, said: Arc::default() }
    }

    /// The chip starts again.
    pub fn starts(&self) {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// What is done at @reach.
    pub fn at(&self, reach: Reach) -> AtBreak {
        let me = self.clone();
        Box::new(move |_| {
            let mut said = me.said.lock().unwrap_or_else(PoisonError::into_inner);
            if !said.contains(&reach.what) {
                said.push(reach.what);
                (me.says)(format!("ESP32-P4: Kode Emu does not emulate the {} yet", reach.what));
            }
            Ok(())
        })
    }
}
