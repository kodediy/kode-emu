//! Where the app is. Opened from the disk image it came in, or from where a
//! Mac runs what has just been downloaded, it is on a disk that cannot be
//! written and is gone the next day: it offers to go to the Applications
//! folder, and opens from there.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::mac::{another, ask, bundle, t};

/// The person's answer, before there is a window. True: another one opens, and this one ends.
pub fn moved() -> bool {
    let Some(app) = bundle().filter(|a| cannot_be_written(a)) else { return false };
    // With no one to ask: tools/try_installer.sh.
    let asked = std::env::args().any(|a| a == "--to-applications");
    if !asked
        && !ask(
            &t("Move Kode Emu to Applications?"),
            &t("It is still inside the file you downloaded. In Applications, it stays on this Mac."),
            &t("Move and open"),
            Some(&t("Not now")),
        )
    {
        return false;
    }
    match go(&app) {
        Ok(at) => Command::new("open").arg("-n").arg(at).status().is_ok_and(|s| s.success()),
        Err(why) => {
            eprintln!("kode-emu-app: it cannot go to Applications: {why}");
            if !asked {
                let title = t("Kode Emu could not be moved");
                ask(&title, &why, &t("Continue from here"), None);
            }
            false
        }
    }
}

/// A disk image, and where a Mac runs a download from (AppTranslocation).
fn cannot_be_written(at: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(at) = std::ffi::CString::new(at.as_os_str().as_bytes()) else { return false };
    let mut of: libc::statvfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statvfs(at.as_ptr(), &mut of) == 0 && of.f_flag & libc::ST_RDONLY != 0 }
}

pub fn writable(at: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(at.as_os_str().as_bytes())
        .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) == 0 })
}

/// @app into Applications, the person's own if they may not write in everyone's.
fn go(app: &Path) -> Result<PathBuf, String> {
    let mut all = PathBuf::from("/Applications");
    if !writable(&all) {
        all = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications");
        std::fs::create_dir_all(&all).map_err(|e| format!("{}: {e}", all.display()))?;
    }
    let at = all.join(app.file_name().unwrap_or_default());
    if another(&at) {
        return Err(t("There is another Kode Emu open. Quit it and try again."));
    }
    put(app, &at)?;
    Ok(at)
}

/// A copy of @app at @at, instead of the one there may be: whole or not at all.
fn put(app: &Path, at: &Path) -> Result<(), String> {
    let new = beside(at, "new");
    copy(app, &new)?;
    // The person has just let this one open; with the mark of a download
    // still on it, the Mac would run the copy from that other place again.
    let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&new).output();
    let old = swap(&new, at)?;
    let _ = std::fs::remove_dir_all(old);
    Ok(())
}

/// Where something waits next to @at, so that it takes its place at once.
fn beside(at: &Path, what: &str) -> PathBuf {
    at.with_file_name(format!(".kode-emu-{what}-{}", std::process::id()))
}

fn copy(app: &Path, to: &Path) -> Result<(), String> {
    let copied = Command::new("ditto").arg(app).arg(to).output().map_err(|e| e.to_string())?;
    if !copied.status.success() {
        let _ = std::fs::remove_dir_all(to);
        return Err(String::from_utf8_lossy(&copied.stderr).trim().into());
    }
    Ok(())
}

/// @new takes the place of @at, or all stays as it was. Where the one there was is now.
pub fn swap(new: &Path, at: &Path) -> Result<PathBuf, String> {
    let (near, old) = (beside(at, "new"), beside(at, "old"));
    if new != near && std::fs::rename(new, &near).is_err() {
        copy(new, &near)?; // it is on another disk
    }
    let had = at.exists();
    let put = (|| {
        if had {
            std::fs::rename(at, &old)?;
        }
        std::fs::rename(&near, at).inspect_err(|_| {
            if had {
                let _ = std::fs::rename(&old, at);
            }
        })
    })();
    if put.is_err() {
        let _ = std::fs::remove_dir_all(&near);
    }
    put.map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(old)
}

/// The same where this person may not write: the Mac asks for the password of one who may.
pub fn swap_with_password(new: &Path, at: &Path) -> Result<(), String> {
    let say = "on run a\n\
        set {new, at, old} to {quoted form of item 1 of a, quoted form of item 2 of a, quoted form of item 3 of a}\n\
        do shell script \"mv \" & at & \" \" & old & \" && { mv \" & new & \" \" & at & \" || { mv \" & old & \" \" & at & \"; exit 1; }; } && rm -rf \" & old with administrator privileges\n\
        end run";
    let done = Command::new("osascript").args(["-e", say]).args([new, at, &beside(at, "old")]).output();
    match done {
        Ok(d) if d.status.success() => Ok(()),
        Ok(d) => Err(String::from_utf8_lossy(&d.stderr).trim().into()),
        Err(e) => Err(e.to_string()),
    }
}
