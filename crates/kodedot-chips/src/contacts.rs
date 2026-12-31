//! The six buttons' contacts, which bounce as those of a real Kode Dot did
//! (tools/button_bench): each press and each release goes through one of the
//! recorded ones, the next each time, so that a test is the same in every run.

use std::collections::VecDeque;

/// A press or a release as recorded: the us between one change of the contact
/// and the next, always an even number of them. With none it changes once.
type Bounce = &'static [u32];

/// What each button (the bit of its `BTN_*`) goes through as it closes, and as
/// it opens.
type Recorded = [[&'static [Bounce]; 2]; 6];

const RECORDED: Recorded = [[&[]; 2]; 6];

pub struct Contacts {
    recorded: Recorded,
    /// The buttons a person has down.
    down: u8,
    /// How many times each has closed and opened.
    times: [[usize; 2]; 6],
    /// When each is still again.
    still_us: [u64; 6],
    /// The changes to come, by their time.
    due: VecDeque<(u64, u8, bool)>,
}

impl Default for Contacts {
    fn default() -> Self {
        Contacts::with(RECORDED)
    }
}

impl Contacts {
    fn with(recorded: Recorded) -> Self {
        Contacts { recorded, down: 0, times: [[0; 2]; 6], still_us: [0; 6], due: VecDeque::new() }
    }

    /// The buttons down from now on, as `BTN_*`. What changed, its bounce
    /// from `now_us` on: each one's bit, when it begins and its widths.
    pub fn set(&mut self, mask: u8, now_us: u64) -> Vec<(u8, u64, Bounce)> {
        let mut began = vec![];
        for b in (0..6).filter(|b| (mask ^ self.down) >> b & 1 != 0) {
            let i = b as usize;
            let closes = mask >> b & 1 != 0;
            let nth = &mut self.times[i][!closes as usize];
            let all = self.recorded[i][!closes as usize];
            let bounce = if all.is_empty() { &[][..] } else { all[*nth % all.len()] };
            *nth += 1;
            // A finger is not quicker than the contact.
            let from = now_us.max(self.still_us[i]);
            let (mut at, mut closed) = (from, closes);
            self.due.push_back((at, 1 << b, closed));
            for us in bounce {
                at += *us as u64;
                closed = !closed;
                self.due.push_back((at, 1 << b, closed));
            }
            self.still_us[i] = at + 1;
            began.push((1 << b, from, bounce));
        }
        self.down = mask;
        self.due.make_contiguous().sort_by_key(|d| d.0);
        began
    }

    /// The next change that has come by `now_us`: a button, and whether it is closed.
    pub fn next(&mut self, now_us: u64) -> Option<(u8, bool)> {
        self.due.pop_front_if(|d| d.0 <= now_us).map(|(_, b, closed)| (b, closed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_goes_through_the_recorded_ones_in_turn() {
        let mut recorded: Recorded = [[&[]; 2]; 6];
        recorded[0] = [&[&[100, 50], &[]], &[&[10, 20, 30, 40]]];
        let mut c = Contacts::with(recorded);
        let mut all = |mask, at| {
            c.set(mask, at);
            let mut seen = vec![];
            for t in at..at + 1000 {
                while let Some((_, closed)) = c.next(t) {
                    seen.push((t - at, closed));
                }
            }
            seen
        };
        assert_eq!(all(1, 0), [(0, true), (100, false), (150, true)]);
        assert_eq!(all(0, 5000), [(0, false), (10, true), (30, false), (60, true), (100, false)]);
        assert_eq!(all(1, 9000), [(0, true)]);
        all(0, 12_000);
        assert_eq!(all(1, 15_000), [(0, true), (100, false), (150, true)], "round again");
    }

    #[test]
    fn a_release_waits_for_the_press_to_be_still_and_every_recording_ends_as_it_should() {
        let mut recorded: Recorded = [[&[]; 2]; 6];
        recorded[2] = [&[&[100, 50]], &[]];
        let mut c = Contacts::with(recorded);
        c.set(4, 0);
        c.set(0, 20);
        let seen: Vec<_> = std::iter::from_fn(|| c.next(1000)).map(|(_, closed)| closed).collect();
        assert_eq!(seen, [true, false, true, false]);
        assert!(RECORDED.iter().flatten().flat_map(|r| r.iter()).all(|b| b.len() % 2 == 0));
    }
}
