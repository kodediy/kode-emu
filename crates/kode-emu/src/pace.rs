//! The P4's clock, held to the host's. Left to itself esp-emu keeps real time
//! while the chip is awake, but jumps to the alarm as soon as it sleeps: five
//! seconds asleep go by in a tenth of one, and whoever presses a button in
//! between is late. So the chip gets its time from here, a little at a time,
//! asleep or awake.

use std::io;
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use cosim::{register, time_grant, Claim, Client, Payload};

/// What the chip gets each time: how late it can be for a button or a finger.
const STEP: Duration = Duration::from_millis(5);
/// How far behind the host it may run and still make it up. A computer that
/// stood still longer than this leaves the chip later, not in a rush.
const CATCH_UP: Duration = Duration::from_millis(50);

/// The clock of a chip that stands still: it runs once this says so.
pub struct Held(Sender<()>);

impl Held {
    pub fn go(self) {
        let _ = self.0.send(());
    }
}

/// Hold the clock of the chip whose `--cosim-tcp` is at @cosim until its
/// esp-emu goes. Returns once the clock is held, with the chip standing still:
/// what it runs before its reset stays in its flash. A kodeOS that had started
/// an app by then would take the reset for the end of that app.
pub fn hold(cosim: &str) -> io::Result<Held> {
    let mut client = Client::connect(cosim, Duration::from_secs(10))?;
    client.send(&register("kodedot-clock", &[Claim::Time]))?;
    loop {
        match client.next_message()? {
            None => return Err(io::ErrorKind::UnexpectedEof.into()),
            Some(m) => match m.payload {
                Payload::Registered { accepted: true, .. } => break,
                Payload::Registered { reason, .. } => return Err(io::Error::other(reason)),
                _ => {}
            },
        }
    }
    let (go, gone) = channel();
    std::thread::Builder::new().name("pace".into()).spawn(move || {
        if gone.recv().is_err() {
            return;
        }
        let mut due = Instant::now();
        while let Ok(Some(m)) = client.next_message() {
            if m.payload != Payload::TimeWaiting {
                continue;
            }
            let now = Instant::now();
            due = next(due, now);
            std::thread::sleep(due.saturating_duration_since(now));
            if client.send(&time_grant(STEP.as_nanos() as u64)).is_err() {
                return;
            }
        }
    })?;
    Ok(Held(go))
}

/// When the step after the one that was due at @due is.
fn next(due: Instant, now: Instant) -> Instant {
    (due + STEP).max(now.checked_sub(CATCH_UP).unwrap_or(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_that_keeps_up_gets_real_time_and_a_late_one_catches_up_a_little() {
        let start = Instant::now();
        // Done early: it waits for its time, whatever it took.
        assert_eq!(next(start, start + Duration::from_millis(1)), start + STEP);
        // A bit late: the steps come one after the other until it is level.
        assert_eq!(next(start, start + Duration::from_millis(30)), start + STEP);
        // The computer slept for a minute: that minute is not run.
        let woke = start + Duration::from_secs(60);
        assert_eq!(next(start, woke), woke - CATCH_UP);
    }
}
