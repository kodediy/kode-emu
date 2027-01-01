//! `kode-emu uninstall`: Kode Emu off this Mac, with nothing left behind. The
//! app's menu starts it (app/src/uninstall.rs), as the app cannot take itself
//! away while it runs.
//!
//! What can be had again is deleted. The app, and the microSD card, which may
//! hold a person's files, go to the Trash. Projects are not touched: they are
//! the person's, wherever they are.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The app's name for the Mac, which files what it keeps for it under this.
const ID: &str = "diy.kode.emu";

/// What there is of Kode Emu in the @home folder.
struct There {
    /// Fetched, built or written down by the program.
    delete: Vec<PathBuf>,
    /// The person may want it back.
    trash: Vec<PathBuf>,
}

fn there(home: &Path, app: &Path) -> There {
    let library = home.join("Library");
    let delete = [
        "Caches/kode-emu".into(),
        // The Kode account's key.
        "../.config/kode-emu".into(),
        "Logs/Kode Emu".into(),
        // What the Mac keeps for the app's window.
        format!("Caches/{ID}"),
        format!("WebKit/{ID}"),
        format!("HTTPStorages/{ID}"),
        format!("HTTPStorages/{ID}.binarycookies"),
        format!("Application Support/{ID}"),
        format!("Preferences/{ID}.plist"),
        format!("Saved Application State/{ID}.savedState"),
    ];
    let is = |p: &PathBuf| p.symlink_metadata().is_ok();
    let trash = [library.join("Application Support/Kode Emu"), app.to_path_buf()];
    There {
        delete: delete.iter().map(|p: &String| library.join(p)).filter(is).collect(),
        trash: trash.into_iter().filter(is).collect(),
    }
}

/// Do it once @after has ended; with no @yes, only say what it would do.
pub fn command(yes: bool, after: Option<i32>, app: &Path) -> i32 {
    if !cfg!(target_os = "macos") {
        eprintln!("kode-emu: only the Mac's app is uninstalled like this");
        return 2;
    }
    let home = crate::emu::home();
    // What is under them is stopped and taken away: nothing but whole paths.
    if !home.is_absolute() || !app.is_absolute() || app.extension().is_none_or(|x| x != "app") {
        eprintln!("kode-emu: {} is not the whole path of an app", app.display());
        return 2;
    }
    if !yes {
        let it = there(&home, app);
        for (does, all) in [("deleted", it.delete), ("to the Trash", it.trash)] {
            all.iter().for_each(|p| println!("{does}: {}", p.display()));
        }
        println!("and kode-emu out of the settings of the AIs connected to it. To do it: kode-emu uninstall --yes");
        return 0;
    }
    if let Some(pid) = after {
        wait(Duration::from_secs(30), || unsafe { libc::kill(pid, 0) } != 0);
    }
    let mut left: Vec<String> = vec![];
    // The AIs first: they would start it again.
    match crate::connect::Here::new() {
        Ok(here) => left.extend(here.forget()),
        Err(e) => left.push(e.to_string()),
    }
    // With no internet it stays in the account's list of keys, where it can be ended.
    if let Err(e) = crate::cloud::Cloud::new().leave() {
        eprintln!("kode-emu: {e}");
    }
    stop(&home, app);
    // The Mac's own way: it holds them in memory, and would write them again.
    let _ = Command::new("defaults").args(["delete", ID]).output();
    let it = there(&home, app);
    for p in &it.delete {
        let gone = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        if let Err(e) = gone {
            left.push(format!("{}: {e}", p.display()));
        }
    }
    left.extend(it.trash.iter().filter(|p| !trash(p)).map(|p| p.display().to_string()));
    if left.is_empty() {
        return 0;
    }
    let left = left.join("\n");
    eprintln!("kode-emu: still there:\n{left}");
    if after.is_some() {
        // There is no window any more to say it in.
        let say = "on run a\ndisplay alert \"Kode Emu\" message (item 1 of a)\nend run";
        let _ = Command::new("osascript").args(["-e", say]).arg(format!("Still there:\n{left}")).output();
    }
    1
}

/// Up to @most for @done to be true.
fn wait(most: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + most;
    while !done() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// What runs out of the app or out of the cache, but this: a `kode-emu mcp`
/// that an AI started, its esp-emu.
fn others(home: &Path, app: &Path) -> Vec<i32> {
    let cache = home.join("Library/Caches/kode-emu");
    let ps = Command::new("ps").args(["-axo", "pid=,comm="]).output().map(|o| o.stdout).unwrap_or_default();
    let ps = String::from_utf8_lossy(&ps);
    let ours = |exe: &Path| exe.starts_with(&cache) || exe.starts_with(app);
    ps.lines()
        .filter_map(|l| l.trim_start().split_once(' '))
        .filter(|(_, exe)| ours(Path::new(exe.trim())))
        .filter_map(|(pid, _)| pid.parse().ok())
        .filter(|pid| *pid != std::process::id() as i32)
        .collect()
}

fn stop(home: &Path, app: &Path) {
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        for pid in others(home, app) {
            unsafe { libc::kill(pid, signal) };
        }
        if wait(Duration::from_secs(8), || others(home, app).is_empty()) {
            return;
        }
    }
}

/// @p to the Trash, by the Mac itself, which asks no one for leave as the Finder does.
pub fn trash(p: &Path) -> bool {
    let say = "function run(a) { ObjC.import('Foundation'); \
               return $.NSFileManager.defaultManager.trashItemAtURLResultingItemURLError($.NSURL.fileURLWithPath(a[0]), null, null); }";
    let _ = Command::new("osascript").args(["-l", "JavaScript", "-e", say]).arg(p).output();
    p.symlink_metadata().is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_what_is_its_own_and_nothing_else() {
        let home = std::env::temp_dir().join(format!("kode-emu-uninstall-{}", std::process::id()));
        let put = |p: &str| std::fs::create_dir_all(home.join(p)).unwrap();
        ["Library/Caches/kode-emu/sd", "Library/Caches/other", "Library/Application Support/Kode Emu/sd", "Kode"]
            .iter()
            .for_each(|p| put(p));
        let it = there(&home, Path::new("/gone/Kode Emu.app"));
        assert_eq!(it.delete, [home.join("Library/Caches/kode-emu")]);
        assert_eq!(it.trash, [home.join("Library/Application Support/Kode Emu")]);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
