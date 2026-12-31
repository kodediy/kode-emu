//! The bottom button, which rings when it is let go after a while, as measured
//! on a Kode Dot (tools/button_bench). Its contacts do not bounce, nor do those
//! of the others, pressed softly, hard or as quick as one can; the left one was
//! not measured, for that board's had a bad joint. But once held for a while,
//! its line goes up and down for 1.5 to 7 ms before it stays up: most likely
//! because it has no pull-up but the charger's 200 k, and rises slowly.
//!
//! Each release goes through the next of those recorded, so that a test is
//! the same in every run. The expander was looked at every 23 us, and its line
//! moved more often than that.

use std::collections::VecDeque;

/// Held for less it goes up clean. Between the 187 ms that did and the 530 that
/// rang, a guess.
const RINGS_US: u64 = 350_000;

/// The us between one change and the next, from when it first goes up.
const RELEASES: [&[u32]; 8] = [
    &[23, 1687, 23, 440, 23, 369, 24, 138, 46, 24, 23, 92, 46, 116, 185, 23, 116, 23, 115, 23, 93, 23, 23, 23],
    &[
        23, 4624, 24, 323, 23, 93, 46, 93, 46, 23, 23, 93, 23, 92, 70, 92, 116, 92, 23, 24, 46, 46, 139, 23, 116, 23,
        254, 23,
    ],
    &[23, 1780, 24, 254, 23, 162, 46, 93, 92, 23, 46, 24, 46, 46, 278, 23],
    &[
        23, 2375, 23, 948, 24, 624, 23, 185, 23, 93, 23, 23, 23, 185, 69, 47, 23, 23, 46, 23, 23, 93, 69, 23, 139, 46,
        139, 23, 439, 24, 92, 23, 162, 23,
    ],
    &[
        23, 3630, 23, 139, 23, 115, 24, 115, 23, 23, 24, 69, 23, 46, 23, 24, 65, 46, 46, 23, 23, 47, 46, 23, 23, 23,
        116, 46, 115, 24, 92, 23, 416, 23, 208, 23,
    ],
    &[
        23, 254, 23, 185, 23, 23, 24, 115, 23, 46, 24, 23, 23, 23, 69, 139, 69, 23, 24, 69, 92, 23, 70, 23, 555, 23,
        92, 23, 47, 23,
    ],
    &[23, 4438, 23, 277, 23, 46, 23, 24, 23, 208, 92, 23, 46, 24, 23, 46, 139, 23, 46, 23, 23, 46, 208, 23, 463, 23],
    &[23, 231, 92, 93, 46, 46, 24, 92, 23, 70, 115, 70, 46, 23, 23, 46, 23, 24, 46, 46, 69, 24, 231, 23, 69, 23],
];

#[derive(Default)]
pub struct Bottom {
    since_us: Option<u64>,
    /// How many times it has rung.
    rung: usize,
    /// The changes to come, and whether the line is low after each.
    due: VecDeque<(u64, bool)>,
}

impl Bottom {
    pub fn set(&mut self, down: bool, now_us: u64) {
        if down == self.since_us.is_some() {
            return;
        }
        self.due.clear();
        self.due.push_back((now_us, down));
        let since = std::mem::replace(&mut self.since_us, down.then_some(now_us));
        if since.is_some_and(|at| now_us - at >= RINGS_US) {
            let (mut at, mut low) = (now_us, false);
            for us in RELEASES[self.rung % RELEASES.len()] {
                at += *us as u64;
                low = !low;
                self.due.push_back((at, low));
            }
            self.rung += 1;
        }
    }

    /// The next change that has come by `now_us`: whether the line is low.
    pub fn next(&mut self, now_us: u64) -> Option<bool> {
        self.due.pop_front_if(|d| d.0 <= now_us).map(|d| d.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rings_when_let_go_after_a_while_and_ends_up() {
        let mut b = Bottom::default();
        let mut now = 0;
        let mut changes = |hold_us: u64| {
            b.set(true, now);
            assert_eq!([b.next(now), b.next(now + hold_us)], [Some(true), None]);
            now += hold_us;
            b.set(false, now);
            now += 10_000;
            let all: Vec<_> = std::iter::from_fn(|| b.next(now)).collect();
            assert_eq!(all.last(), Some(&false));
            all.len()
        };
        assert_eq!(changes(150_000), 1);
        let lengths: Vec<_> = (0..9).map(|_| changes(600_000)).collect();
        assert_eq!(lengths[0], RELEASES[0].len() + 1);
        assert_eq!(lengths[8], lengths[0], "round again");
    }

    #[test]
    fn a_press_ends_the_ringing() {
        let mut b = Bottom::default();
        b.set(true, 0);
        b.set(false, 400_000);
        b.set(true, 400_100);
        assert_eq!(std::iter::from_fn(|| b.next(500_000)).collect::<Vec<_>>(), [true]);
    }
}
