//! What the app asks this computer: its language, where it is, and who else
//! runs from there.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What @c says; nothing, if it cannot.
pub fn said(c: &mut Command) -> String {
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// @en, or @es where the person's first language is Spanish.
pub fn words(en: &'static str, es: &'static str) -> &'static str {
    let first = said(Command::new("defaults").args(["read", "-g", "AppleLanguages"]));
    let first = first.split('"').nth(1).unwrap_or_default();
    if first.starts_with("es") {
        es
    } else {
        en
    }
}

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
