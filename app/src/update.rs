//! A newer Kode Emu, by itself: it is looked for a while after the app opens
//! and every few hours, downloaded without a word, and put in place as the app
//! closes, or when the person presses the page's button, and then it opens
//! again. Never under a page that is open: what kode-emu serves is in the app.
//!
//! Where to look, and the key that what comes must be signed with, are the
//! `updater` of the build's settings (docs/RELEASING.md). A build without them
//! looks nowhere.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::mac::{another, bundle};
use crate::place::writable;

/// The Kode Dot turns on first.
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(6 * 3600);
const ANSWERS: Duration = Duration::from_secs(30);

/// One that is here, whole and checked, to be put in place.
struct Ready {
    update: Update,
    package: PathBuf,
}

#[derive(Default)]
pub struct Updates {
    ready: Mutex<Option<Ready>>,
    /// The person pressed the button, with this open.
    again: Mutex<Option<Vec<String>>>,
    pressed: AtomicBool,
}

impl Updates {
    fn ready(&self) -> std::sync::MutexGuard<'_, Option<Ready>> {
        self.ready.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The version that waits.
    pub fn version(&self) -> Option<String> {
        self.ready().as_ref().map(|r| r.update.version.clone())
    }
}

/// Look now and then, and call @found when there is one ready.
pub fn watch(app: &AppHandle, found: impl Fn(&str) + Send + 'static) {
    if !app.config().plugins.0.contains_key("updater") {
        return;
    }
    let Some(me) = bundle() else { return };
    if let Err(e) = app.plugin(tauri_plugin_updater::Builder::new().build()) {
        return note(app, &format!("no updates: {e}"));
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            // In a disk image there is nowhere to put it.
            if me.parent().is_some_and(writable) {
                match tauri::async_runtime::block_on(look(&app)) {
                    Ok(Some(version)) => {
                        note(&app, &format!("{version} is ready"));
                        found(&version);
                    }
                    Ok(None) => {}
                    Err(e) => note(&app, &format!("no update: {e}")),
                }
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// The newest one, if it is newer than this and than the one that waits, downloaded and checked.
async fn look(app: &AppHandle) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let Some(update) = app.updater_builder().timeout(ANSWERS).build()?.check().await? else { return Ok(None) };
    let version = update.version.clone();
    let updates = app.state::<Updates>();
    if updates.version().as_ref() == Some(&version) {
        return Ok(None);
    }
    let package = folder(app)?.join(format!("{version}.tar.gz"));
    // It may be here since a time when the app was not closed but killed.
    if !std::fs::read(&package).is_ok_and(|b| update.verify(&b).is_ok()) {
        let bytes = update.download(|_, _| {}, || {}).await?; // checked too
        clear(app);
        std::fs::create_dir_all(folder(app)?)?;
        let part = package.with_extension(std::process::id().to_string());
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, &package)?;
    }
    *updates.ready() = Some(Ready { update, package });
    Ok(Some(version))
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
    let pressed = updates.pressed.load(Ordering::Relaxed);
    let Some(me) = bundle() else { return };
    let ready = updates.ready().take();
    // Another window has its page in this same app: the last one to close does
    // it. And no password is asked for but to whoever pressed.
    let may = pressed || (!another(&me) && writable(&me) && me.parent().is_some_and(writable));
    if let Some(ready) = ready.filter(|_| may) {
        let put = std::fs::read(&ready.package).map_err(Into::into).and_then(|b| ready.update.install(b));
        match put {
            Ok(()) => {
                note(app, &format!("{} is in place", ready.update.version));
                clear(app);
            }
            Err(e) => note(app, &format!("{} could not be put in place: {e}", ready.update.version)),
        }
    }
    let again = updates.again.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(what) = again {
        let mut c = Command::new("open");
        c.arg("-n").arg(me);
        if !what.is_empty() {
            c.arg("--args").args(what);
        }
        let _ = c.status();
    }
}

/// With what else kode-emu can fetch again.
fn folder(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().home_dir()?.join("Library/Caches/kode-emu/update"))
}

fn clear(app: &AppHandle) {
    if let Ok(f) = folder(app) {
        let _ = std::fs::remove_dir_all(f);
    }
}

/// How the last one went, beside kode-emu's own journals, for whoever has to find out.
fn note(app: &AppHandle, what: &str) {
    eprintln!("kode-emu-app: {what}");
    let logs = app.path().home_dir().unwrap_or_default().join("Library/Logs/Kode Emu");
    if Path::is_dir(&logs) {
        let _ = std::fs::write(logs.join("update.txt"), format!("{what}\n"));
    }
}
