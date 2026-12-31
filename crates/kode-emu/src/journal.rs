//! The journal: what happens while kode-emu runs, one JSON object a line, for
//! whoever was not there to see it, an AI above all. What the Kode Dot says and
//! is told, what moves on the table and what it touches ([`kode_physics`]'s
//! news), the steps of a test, and how smoothly the page draws.
//!
//! The end of it is kept in memory (`GET /api/log`, `kode-emu log`, the `log`
//! tool), and all of it in a file of this computer, written by a thread of its
//! own: whoever tells it something never waits for the disk.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// How many of the last events are kept in memory: half an hour of a robot that drives.
const KEPT: usize = 20_000;
/// How many files are kept, and folders of measures; and the most that one file takes.
const FILES: usize = 20;
const MOST: usize = 100 << 20;
/// How many events are answered, unless told.
const ANSWER: usize = 200;

/// What says how things are and not that something happens: only given when it is asked for.
const FIGURES: [&str; 6] = ["table", "pictures", "led", "battery", "haptic", "sound"];
/// What a page may say of itself.
const FROM_PAGE: [&str; 4] = ["pictures", "slow", "hidden", "page_error"];

struct Event {
    n: u64,
    is: String,
    line: String,
}

/// Told through a shared reference, from any thread.
pub struct Journal {
    kept: Mutex<(u64, VecDeque<Event>)>,
    file: Option<Sender<String>>,
}

/// What to read of it.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    /// The events after this one's `n`.
    pub since: Option<u64>,
    /// Only what is one of these; none, all but the figures.
    pub is: Vec<String>,
    /// The last so many.
    pub last: Option<usize>,
}

impl Wanted {
    fn wants(&self, is: &str) -> bool {
        if self.is.is_empty() {
            !FIGURES.contains(&is)
        } else {
            self.is.iter().any(|w| w == is || w == "all")
        }
    }

    /// The last so many of @lines, each with its `n`.
    fn of<'a>(&self, all: impl DoubleEndedIterator<Item = (u64, &'a str, &'a str)>) -> Vec<Value> {
        let since = self.since.unwrap_or(0);
        let mut out: Vec<Value> = all
            .rev()
            .take_while(|(n, ..)| *n > since)
            .filter(|(_, is, _)| self.wants(is))
            .take(self.last.unwrap_or(ANSWER))
            .filter_map(|(.., line)| serde_json::from_str(line).ok())
            .collect();
        out.reverse();
        out
    }
}

/// Where the files are: ~/Library/Logs/Kode Emu on a Mac, as any app's; in kode-emu's cache elsewhere.
pub fn folder() -> PathBuf {
    match std::env::var_os("KODE_EMU_LOGS") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ if cfg!(target_os = "macos") => crate::emu::home().join("Library/Logs/Kode Emu"),
        _ => crate::emu::cache_dir().join("logs"),
    }
}

/// The files there are in @dir, the newest last: their names are their times.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    all.sort();
    all
}

/// What was measured of each version, a folder each in `measures/`: the oldest
/// go, as the files do.
fn drop_old_measures(dir: &Path) {
    let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir.join("measures"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort();
    for (_, old) in &all[..all.len().saturating_sub(FILES)] {
        let _ = std::fs::remove_dir_all(old);
    }
}

/// Now, as a file's name: 2026-12-29_14-03-22, on this computer's clock.
fn stamp() -> String {
    // SAFETY: localtime_r writes the whole of what it is given, or says that it did not.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut t).is_null() {
            return now.to_string();
        }
        format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            t.tm_year + 1900,
            t.tm_mon + 1,
            t.tm_mday,
            t.tm_hour,
            t.tm_min,
            t.tm_sec
        )
    }
}

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Journal({})", self.last())
    }
}

impl Journal {
    /// One kept in memory alone.
    pub fn unwritten() -> Journal {
        Journal { kept: Mutex::new((0, VecDeque::new())), file: None }
    }

    /// One written in a new file of [`folder`], the oldest there taken away.
    pub fn begin() -> Journal {
        let dir = folder();
        let file = dir.join(format!("{}_{}.jsonl", stamp(), std::process::id()));
        let opened = std::fs::create_dir_all(&dir).and_then(|()| Journal::written(&file));
        let old = files(&dir);
        for f in &old[..old.len().saturating_sub(FILES)] {
            let _ = std::fs::remove_file(f);
        }
        drop_old_measures(&dir);
        opened.unwrap_or_else(|e| {
            eprintln!("kode-emu: its journal is not written: {}: {e}", file.display());
            Journal::unwritten()
        })
    }

    pub fn written(file: &Path) -> std::io::Result<Journal> {
        let mut to = std::io::BufWriter::new(std::fs::File::create(file)?);
        let (tx, rx) = channel::<String>();
        std::thread::Builder::new().name("journal".into()).spawn(move || {
            let mut size = 0;
            loop {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(line) if size < MOST => {
                        size += line.len() + 1;
                        let _ = writeln!(to, "{line}");
                    }
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => drop(to.flush()),
                    Err(RecvTimeoutError::Disconnected) => return drop(to.flush()),
                }
            }
        })?;
        Ok(Journal { file: Some(tx), ..Journal::unwritten() })
    }

    /// @what, an object with what it `is` and when, in the Kode Dot's `ms`.
    pub fn put(&self, mut what: Value) {
        let is = what["is"].as_str().unwrap_or("").to_string();
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64 / 1000.0);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.0 += 1;
        let n = kept.0;
        what["n"] = json!(n);
        what["at"] = json!(at);
        let line = what.to_string();
        if let Some(f) = &self.file {
            let _ = f.send(line.clone());
        }
        kept.1.push_back(Event { n, is, line });
        if kept.1.len() > KEPT {
            kept.1.pop_front();
        }
    }

    /// What a page says of itself, if it is one of the things it may.
    pub fn page_says(&self, mut what: Value, ms: u64) {
        if what["is"].as_str().is_some_and(|is| FROM_PAGE.contains(&is)) {
            what["ms"] = json!(ms);
            self.put(what);
        }
    }

    /// The `events` @wanted, in order, and the `last` one there is: what to ask on from.
    pub fn read(&self, wanted: &Wanted) -> Value {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let events = wanted.of(kept.1.iter().map(|e| (e.n, e.is.as_str(), e.line.as_str())));
        json!({"last": kept.0, "events": events})
    }

    /// The number of the last event.
    pub fn last(&self) -> u64 {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).0
    }
}

/// [`Journal::read`], of the newest file: what ran last, when nothing runs.
pub fn read_newest(wanted: &Wanted) -> Result<Value, String> {
    let dir = folder();
    let file = files(&dir).pop().ok_or_else(|| format!("nothing has run yet: {} is empty", dir.display()))?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let all: Vec<(u64, String, &str)> = text
        .lines()
        .filter_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            Some((v["n"].as_u64()?, v["is"].as_str()?.to_string(), l))
        })
        .collect();
    let last = all.last().map_or(0, |(n, ..)| *n);
    let events = wanted.of(all.iter().map(|(n, is, l)| (*n, is.as_str(), *l)));
    Ok(json!({"file": file, "last": last, "events": events}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_measures_go() {
        let dir = std::env::temp_dir().join(format!("kode-emu-measures-{}", std::process::id()));
        for i in 0..FILES + 2 {
            let one = dir.join(format!("measures/alpha{i}"));
            std::fs::create_dir_all(&one).unwrap();
            std::fs::write(one.join("fps.json"), "").unwrap();
            let at = SystemTime::now() - Duration::from_secs(1000 - i as u64);
            std::fs::File::open(&one).unwrap().set_modified(at).unwrap();
        }
        drop_old_measures(&dir);
        let there = |i: usize| dir.join(format!("measures/alpha{i}")).exists();
        assert_eq!((there(0), there(1), there(2), there(FILES + 1)), (false, false, true, true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_happens_is_read_on_from_where_one_was_and_the_figures_only_if_asked_for() {
        let dir = std::env::temp_dir().join(format!("kode-emu-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.jsonl");
        let j = Journal::written(&file).unwrap();
        j.put(json!({"is": "touch", "a": "robot"}));
        j.put(json!({"is": "table"}));
        j.put(json!({"is": "stops"}));
        let is = |v: Value| -> Vec<String> {
            v["events"].as_array().unwrap().iter().map(|e| e["is"].as_str().unwrap().to_string()).collect()
        };
        let want = |since, is: &[&str], last| Wanted { since, is: is.iter().map(|s| s.to_string()).collect(), last };
        assert_eq!(is(j.read(&Wanted::default())), ["touch", "stops"]);
        assert_eq!(is(j.read(&want(Some(1), &[], None))), ["stops"]);
        assert_eq!(is(j.read(&want(None, &["all"], Some(2)))), ["table", "stops"]);
        assert_eq!(is(j.read(&want(None, &["table"], None))), ["table"]);
        // A page says only what it is of a page to say.
        j.page_says(json!({"is": "touch"}), 5);
        j.page_says(json!({"is": "slow", "for_ms": 80}), 5);
        assert_eq!((j.last(), is(j.read(&want(Some(3), &[], None)))), (4, vec!["slow".to_string()]));
        drop(j);
        for _ in 0..100 {
            if std::fs::read_to_string(&file).unwrap().lines().count() == 4 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
