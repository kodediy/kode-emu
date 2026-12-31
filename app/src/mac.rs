//! What the app asks this computer: its language, where it is, and who else
//! runs from there.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::json;

/// What @c says; nothing, if it cannot.
pub fn said(c: &mut Command) -> String {
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// kode-emu's answer to `kode-emu language`: which one, and its words.
fn language() -> std::sync::MutexGuard<'static, serde_json::Value> {
    static KEPT: Mutex<serde_json::Value> = Mutex::new(serde_json::Value::Null);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if kept.is_null() {
        *kept = serde_json::from_str(&said(Command::new(crate::engine()).arg("language"))).unwrap_or(json!({}));
        speak(kept["language"].as_str().unwrap_or("en-US"));
    }
    kept
}

/// Ask kode-emu again: the person has chosen another.
pub fn language_changed() {
    *language() = serde_json::Value::Null;
}

/// @text in the language the person chose (ui/languages/); as it is, if it is not there.
pub fn t(text: &str) -> String {
    language()["words"][text].as_str().unwrap_or(text).to_string()
}

/// All the texts, for the page that waits.
pub fn words() -> serde_json::Value {
    language()["words"].clone()
}

/// What the Mac itself writes for this app, such as the window to pick a file,
/// in @code too. The Mac reads it as the app opens, so there it is the next time.
fn speak(code: &str) {
    if bundle().is_some() {
        let _ = Command::new("defaults").args(["write", "diy.kode.emu", "AppleLanguages", "-array", code]).status();
    }
}

/// @url in the person's own browser.
pub fn browse(url: &tauri::Url) {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    if let Err(e) = Command::new(opener).arg(url.as_str()).spawn() {
        eprintln!("kode-emu-app: {url} does not open: {e}");
    }
}

/// The page's garbage, cleaned up now: WebKit leaves it, hundreds of MB, until the Mac needs the room. It has no
/// other way to ask for it than the one of its own tests; without it, all goes on as it would.
#[cfg(target_os = "macos")]
pub fn tidy(w: &tauri::WebviewWindow) {
    use objc2::{msg_send, runtime::AnyObject, sel};
    let _ = w.with_webview(|view| unsafe {
        let view: *mut AnyObject = view.inner().cast();
        let about: *mut AnyObject = msg_send![view, configuration];
        let pool: *mut AnyObject = msg_send![about, processPool];
        let clean = sel!(_garbageCollectJavaScriptObjectsForTesting);
        let can: bool = msg_send![pool, respondsToSelector: clean];
        if can {
            let _: () = msg_send![pool, _garbageCollectJavaScriptObjectsForTesting];
        }
    });
}
#[cfg(not(target_os = "macos"))]
pub fn tidy(_: &tauri::WebviewWindow) {}

/// A window with @title and @text that waits for an answer: true for @yes. With no @no there is nothing to choose.
#[cfg(target_os = "macos")]
pub fn ask(title: &str, text: &str, yes: &str, no: Option<&str>) -> bool {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
    let buttons = match no {
        Some(no) => MessageButtons::OkCancelCustom(yes.into(), no.into()),
        None => MessageButtons::OkCustom(yes.into()),
    };
    let answer = MessageDialog::new().set_title(title).set_description(text).set_buttons(buttons).show();
    answer == MessageDialogResult::Custom(yes.into())
}
#[cfg(not(target_os = "macos"))]
pub fn ask(title: &str, text: &str, _: &str, _: Option<&str>) -> bool {
    eprintln!("{title} {text}");
    false
}

/// The .app this runs from; none in the checkout.
pub fn bundle() -> Option<PathBuf> {
    bundle_of(&std::env::current_exe().ok()?)
}

fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    (app.extension()? == "app" && exe.parent()?.ends_with("Contents/MacOS")).then(|| app.to_path_buf())
}

/// Whether a window of @app is open, besides this one.
pub fn another(app: &Path) -> bool {
    let window = app.join("Contents/MacOS/kode-emu-app");
    let me = std::process::id();
    running(&said(Command::new("ps").args(["-axo", "pid=,comm="]))).any(|(pid, exe)| pid != me && exe == window)
}

/// Every process of `ps -axo pid=,comm=`, which on a Mac gives its whole path.
fn running(ps: &str) -> impl Iterator<Item = (u32, PathBuf)> + '_ {
    ps.lines().filter_map(|l| {
        let (pid, exe) = l.trim_start().split_once(' ')?;
        Some((pid.parse().ok()?, PathBuf::from(exe.trim())))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_is_told_from_its_program() {
        let app = |p| bundle_of(Path::new(p));
        let there = PathBuf::from("/Applications/Kode Emu.app");
        assert_eq!(app("/Applications/Kode Emu.app/Contents/MacOS/kode-emu-app"), Some(there));
        assert_eq!(app("/home/me/kode-emu/app/target/release/kode-emu-app"), None);
        assert_eq!(app("/kode-emu-app"), None);
    }

    #[test]
    fn a_program_with_spaces_in_its_path_is_read_whole() {
        let ps = "    1 /sbin/launchd\n  812 /Applications/Kode Emu.app/Contents/MacOS/kode-emu-app\n";
        let all: Vec<_> = running(ps).collect();
        assert_eq!(all[1], (812, PathBuf::from("/Applications/Kode Emu.app/Contents/MacOS/kode-emu-app")));
    }
}
