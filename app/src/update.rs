//! A newer Kode Emu, by itself: it is looked for a while after the app opens
//! and every few hours, brought without a word, only the parts that changed
//! (`kode-emu update`, crates/kode-emu/src/update.rs), and put in place as the
//! app closes, or when the person presses the page's button, and then it opens
//! again. Never under a page that is open: what kode-emu serves is in the app.
//!
//! The one there was is kept until the new one has turned a Kode Dot on. If it
//! could not, the next time the app opens the one before is back, and that
//! version is not brought again.
//!
//! Where to look, and the key that what comes must be signed with, are the
//! `updater` of the build's settings (docs/RELEASING.md). A build without them
//! looks nowhere.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::mac::{another, bundle};
use crate::place::{swap, swap_with_password, writable};

/// The Kode Dot turns on first.
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Default)]
pub struct Updates {
    /// The version of the one that is here whole, to be put in place.
    ready: Mutex<Option<String>>,
    /// The person pressed the button, with this open.
    again: Mutex<Option<Vec<String>>>,
    pressed: AtomicBool,
    failed: AtomicBool,
    /// Who is bringing one, with its curl: a group of processes. None, 0.
    bringing: AtomicI32,
}

impl Updates {
    fn ready(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.ready.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The version that waits.
    pub fn version(&self) -> Option<String> {
        self.ready().clone()
    }
}

/// `kode-emu update` on @me, to be told where the newest is said, or nothing: then it only looks at the one that waits.
fn asked(app: &AppHandle, me: &Path) -> Option<(Command, String)> {
    let how = app.config().plugins.0.get("updater")?;
    let mut c = Command::new(crate::engine());
    c.args(["update", "--now", &app.package_info().version.to_string(), "--key", how["pubkey"].as_str()?]);
    c.arg("--app").arg(me).arg("--folder").arg(kept(app).join("update")).stdin(Stdio::null());
    Some((c, how["endpoints"][0].as_str()?.into()))
}

/// Look now and then, and call @found when there is one ready.
pub fn watch(app: &AppHandle, found: impl Fn(&str) + Send + 'static) {
    let Some(me) = bundle().filter(|me| asked(app, me).is_some()) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            // In a disk image there is nowhere to put it.
            if me.parent().is_some_and(writable) {
                match look(&app, &me) {
                    Ok(Some(version)) => found(&version),
                    Ok(None) => {}
                    Err(e) => note(&app, &format!("no update: {e}")),
                }
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// The newest one, if it is newer than this and than the one that waits, brought and looked at.
fn look(app: &AppHandle, me: &Path) -> Result<Option<String>, String> {
    use std::os::unix::process::CommandExt;
    let (mut c, feed) = asked(app, me).ok_or("it says nowhere to look")?;
    c.args(["--feed", &feed]);
    if let Ok(bad) = std::fs::read_to_string(kept(app).join(WRONG)) {
        c.args(["--but", bad.trim()]);
    }
    let child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().map_err(|e| e.to_string())?;
    let updates = app.state::<Updates>();
    updates.bringing.store(child.id() as i32, Ordering::Relaxed);
    let done = child.wait_with_output();
    updates.bringing.store(0, Ordering::Relaxed);
    let (version, said) = answer(done)?;
    let mut ready = updates.ready();
    let new = version.is_some() && *ready != version;
    ready.clone_from(&version);
    drop(ready);
    if !new {
        return Ok(None);
    }
    note(app, &format!("{} is ready. {said}", version.as_deref().unwrap_or_default()));
    Ok(version)
}

/// The version it says, if any, and what else.
fn answer(done: std::io::Result<std::process::Output>) -> Result<(Option<String>, String), String> {
    let done = done.map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if !done.status.success() {
        return Err(text(&done.stderr));
    }
    Ok((Some(text(&done.stdout)).filter(|v| !v.is_empty()), text(&done.stderr)))
}

/// The person pressed the button: close, put it in place, and open again with @what.
pub fn now(app: &AppHandle, what: Option<String>) {
    let updates = app.state::<Updates>();
    updates.pressed.store(true, Ordering::Relaxed);
    *updates.again.lock().unwrap_or_else(|e| e.into_inner()) = Some(what.into_iter().collect());
    app.exit(0);
}

/// What waits is not to be put in place: the app is going away.
pub fn never(app: &AppHandle) {
    app.state::<Updates>().ready().take();
}

/// As the app ends, with its Kode Dot already stopped.
pub fn finish(app: &AppHandle) {
    let updates = app.state::<Updates>();
    // What it had brought so far is there the next time.
    match updates.bringing.load(Ordering::Relaxed) {
        0 => {}
        group => unsafe {
            libc::kill(-group, libc::SIGTERM);
        },
    }
    let Some(me) = bundle() else { return };
    if !updates.failed.load(Ordering::Relaxed) {
        Before::of(app).closed();
    }
    let pressed = updates.pressed.load(Ordering::Relaxed);
    let ready = updates.ready().take();
    // Another window has its page in this same app: the last one to close does
    // it. And no password is asked for but to whoever pressed.
    let mine = writable(&me) && me.parent().is_some_and(writable);
    if let Some(version) = ready.filter(|_| pressed || (!another(&me) && mine)) {
        match put(app, &me, mine) {
            Ok(()) => note(app, &format!("{version} is in place")),
            Err(e) => note(app, &format!("{version} could not be put in place: {e}")),
        }
    }
    let again = updates.again.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(what) = again {
        open(&me, &what);
    }
}

fn open(me: &Path, what: &[String]) {
    let mut c = Command::new("open");
    c.arg("-n").arg(me);
    if !what.is_empty() {
        c.arg("--args").args(what);
    }
    let _ = c.status();
}

/// The one that waits in the place of @me, if it is still as it was signed.
fn put(app: &AppHandle, me: &Path, mine: bool) -> Result<(), String> {
    let (mut c, _) = asked(app, me).ok_or("it says nowhere to look")?;
    let version = answer(c.output())?.0.ok_or("it is not newer")?;
    let folder = kept(app).join("update");
    let new = folder.join("new");
    if mine {
        Before::of(app).keep(&swap(&new, me)?, &version);
    } else {
        swap_with_password(&new, me)?;
    }
    let _ = std::fs::remove_dir_all(folder);
    Ok(())
}

/// The new one could not turn its Kode Dot on.
pub fn failed(app: &AppHandle) {
    app.state::<Updates>().failed.store(true, Ordering::Relaxed);
}

/// The Kode Dot is on.
pub fn opened(app: &AppHandle) {
    if bundle().is_some() {
        Before::of(app).forget();
    }
}

/// As the app opens, before its window: true if the one before is back, and opens instead of this one.
pub fn back(app: &AppHandle) -> bool {
    let Some(me) = bundle() else { return false };
    let version = app.package_info().version.to_string();
    if another(&me) || !Before::of(app).again(&version) {
        return false;
    }
    match Before::of(app).put_back(&me, &version, &kept(app).join(WRONG)) {
        Ok(()) => {
            note(app, &format!("{version} did not open: the one before is back"));
            open(&me, &std::env::args().skip(1).collect::<Vec<_>>());
            true
        }
        Err(e) => {
            note(app, &format!("{version} did not open, and the one before could not be put back: {e}"));
            false
        }
    }
}

/// The version that did not open, among what kode-emu keeps.
const WRONG: &str = "did-not-open";

/// The app there was before this one: `app`, the version that took its place in
/// `trying`, and `opening` from when that one opens until it has turned a Kode
/// Dot on or is closed in good order.
struct Before(PathBuf);

impl Before {
    fn of(app: &AppHandle) -> Before {
        Before(kept(app).join("before"))
    }

    fn keep(&self, old: &Path, by: &str) {
        self.forget();
        let _ = std::fs::create_dir_all(&self.0);
        let kept = std::fs::write(self.0.join("trying"), by).and_then(|()| std::fs::rename(old, self.0.join("app")));
        if kept.is_err() {
            // On another disk: there is no way back, as with the first one.
            let _ = std::fs::remove_dir_all(old);
            self.forget();
        }
    }

    /// @version opens. True: it had already tried, and could not.
    fn again(&self, version: &str) -> bool {
        if !self.0.join("app").is_dir() {
            return false;
        }
        if std::fs::read_to_string(self.0.join("trying")).ok().as_deref() != Some(version) {
            self.forget(); // the person has put yet another one there
            return false;
        }
        let opening = self.0.join("opening");
        let again = opening.exists();
        let _ = std::fs::write(opening, "");
        again
    }

    fn put_back(&self, me: &Path, version: &str, wrong: &Path) -> Result<(), String> {
        let bad = swap(&self.0.join("app"), me)?;
        let _ = std::fs::write(wrong, version);
        let _ = std::fs::remove_dir_all(bad);
        self.forget();
        Ok(())
    }

    fn closed(&self) {
        let _ = std::fs::remove_file(self.0.join("opening"));
    }

    fn forget(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// With what else kode-emu can fetch again.
fn kept(app: &AppHandle) -> PathBuf {
    app.path().home_dir().unwrap_or_default().join("Library/Caches/kode-emu")
}

/// How the last one went, beside kode-emu's own journals, for whoever has to find out.
fn note(app: &AppHandle, what: &str) {
    eprintln!("kode-emu-app: {what}");
    let logs = app.path().home_dir().unwrap_or_default().join("Library/Logs/Kode Emu");
    if Path::is_dir(&logs) {
        let _ = std::fs::write(logs.join("update.txt"), format!("{what}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// @me is the new one, 2, and 1 was there before.
    fn updated(name: &str) -> (PathBuf, PathBuf, Before) {
        let at = std::env::temp_dir().join(format!("kode-emu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        let (me, new) = (at.join("Kode Emu.app"), at.join("new"));
        for (app, version) in [(&me, "1"), (&new, "2")] {
            std::fs::create_dir_all(app).unwrap();
            std::fs::write(app.join("version"), version).unwrap();
        }
        let before = Before(at.join("before"));
        before.keep(&swap(&new, &me).unwrap(), "2");
        assert_eq!(is(&me), "2");
        (at, me, before)
    }
    fn is(app: &Path) -> String {
        std::fs::read_to_string(app.join("version")).unwrap()
    }
    fn there(at: &Path) -> Vec<String> {
        let mut all: Vec<_> =
            std::fs::read_dir(at).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn one_that_does_not_open_gives_its_place_back() {
        let (at, me, before) = updated("back");
        assert!(!before.again("2"), "the first time it is let try");
        assert!(before.again("2"));
        before.put_back(&me, "2", &at.join(WRONG)).unwrap();
        assert_eq!(is(&me), "1");
        assert_eq!(std::fs::read_to_string(at.join(WRONG)).unwrap(), "2");
        assert_eq!(there(&at), ["Kode Emu.app", WRONG]);
        assert!(!before.again("1"));
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn one_that_opens_or_is_closed_before_stays() {
        let (at, me, before) = updated("stays");
        assert!(!before.again("2"));
        before.closed(); // the person was in a hurry
        assert!(!before.again("2"));
        before.forget(); // the Kode Dot is on
        assert!(!before.again("2"));
        assert_eq!((is(&me).as_str(), there(&at)), ("2", vec!["Kode Emu.app".to_string()]));
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn one_put_there_by_hand_is_not_taken_away() {
        let (at, me, before) = updated("by-hand");
        assert!(!before.again("2"));
        std::fs::write(me.join("version"), "3").unwrap();
        assert!(!before.again("3"));
        assert!(!before.again("3"));
        assert_eq!(is(&me), "3");
        std::fs::remove_dir_all(at).unwrap();
    }
}
