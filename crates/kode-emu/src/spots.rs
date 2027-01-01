//! Where the P4 is stopped for an instruction of one of the firmwares in the
//! flash. Each is at an address where another of them may have something else:
//! an app and kodeOS both begin at the same one. What runs there is known as it
//! gets there, and when it is none of those the stop goes until the chip
//! starts again: one in the middle of what an app does all the time made it go
//! at half its speed.

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::registers::{AtBreak, Stopped};

/// What is behind the cache is one firmware's until the chip starts again. In
/// the RAM the bootloader goes first, and the firmware is put over it.
const FLASH: Range<u32> = 0x4000_0000..0x5000_0000;

/// Each instruction that may be at one address, and what is done at it.
type Ways = Vec<(u32, AtBreak)>;

#[derive(Clone, Default)]
pub struct Spots(Arc<Mutex<All>>);

#[derive(Default)]
struct All {
    at: BTreeMap<u32, Arc<Mutex<Ways>>>,
    /// Those with no stop now.
    out: Vec<u32>,
}

impl Spots {
    /// Where they are.
    pub fn all(&self) -> Vec<u32> {
        lock(&self.0).at.keys().copied().collect()
    }

    /// These and no others from now on, as (where, which instruction, what is
    /// done at it): the stop for each place.
    pub fn learn(&self, spots: Vec<(u32, u32, AtBreak)>) -> Vec<(u32, AtBreak)> {
        let mut at: BTreeMap<u32, Ways> = BTreeMap::new();
        for (pc, word, what) in spots {
            at.entry(pc).or_default().push((word, what));
        }
        let at: BTreeMap<_, _> = at.into_iter().map(|(pc, ways)| (pc, Arc::new(Mutex::new(ways)))).collect();
        let stops = at.iter().map(|(pc, ways)| (*pc, self.stop(*pc, ways.clone()))).collect();
        *lock(&self.0) = All { at, out: vec![] };
        stops
    }

    /// The chip starts, and with any of the firmwares.
    pub fn starts(&self, s: &mut Stopped) -> io::Result<()> {
        let back: Vec<_> = {
            let mut all = lock(&self.0);
            let out = std::mem::take(&mut all.out);
            out.into_iter().filter_map(|pc| Some((pc, all.at.get(&pc)?.clone()))).collect()
        };
        back.into_iter().try_for_each(|(pc, ways)| s.break_at(pc, self.stop(pc, ways)))
    }

    fn stop(&self, pc: u32, ways: Arc<Mutex<Ways>>) -> AtBreak {
        let me = self.clone();
        Box::new(move |s| {
            for (word, what) in lock(&ways).iter_mut() {
                if s.is_at(pc, *word)? {
                    return what(s);
                }
            }
            if FLASH.contains(&pc) {
                s.unbreak(pc)?;
                lock(&me.0).out.push(pc);
            }
            Ok(())
        })
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
