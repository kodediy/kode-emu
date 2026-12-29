//! Where the app is. Opened from the disk image it came in, or from where a
//! Mac runs what has just been downloaded, it is on a disk that cannot be
//! written and is gone the next day: it offers to go to the Applications
//! folder, and opens from there.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::mac::{another, ask, bundle, words};

/// The person's answer, before there is a window. True: another one opens, and this one ends.
pub fn moved() -> bool {
    let Some(app) = bundle().filter(|a| cannot_be_written(a)) else { return false };
    // With no one to ask: tools/try_installer.sh.
    let asked = std::env::args().any(|a| a == "--to-applications");
    if !asked
        && !ask(
            words("Put Kode Emu in Applications?", "¿Pasar Kode Emu a Aplicaciones?"),
            words(
                "It is still in the file you downloaded. From Applications it stays on this Mac and updates itself.",
                "Todavía está en el archivo que has descargado. En Aplicaciones se queda en este Mac y se actualiza sola.",
            ),
            words("Move it and open it", "Pasarla y abrirla"),
            Some(words("Not now", "Ahora no")),
        )
    {
        return false;
    }
    match go(&app) {
        Ok(at) => Command::new("open").arg("-n").arg(at).status().is_ok_and(|s| s.success()),
        Err(why) => {
            eprintln!("kode-emu-app: it cannot go to Applications: {why}");
            if !asked {
                let title = words("Kode Emu could not be moved", "No se ha podido pasar Kode Emu");
                ask(title, &why, words("Go on from here", "Seguir desde aquí"), None);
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
        return Err(words(
            "There is another Kode Emu open. Quit it and try again.",
            "Hay otro Kode Emu abierto. Ciérralo y prueba otra vez.",
        )
        .into());
    }
    put(app, &at)?;
    Ok(at)
}

/// A copy of @app at @at, instead of the one there may be: whole or not at all.
fn put(app: &Path, at: &Path) -> Result<(), String> {
    let beside = |what: &str| at.with_file_name(format!(".kode-emu-{what}-{}", std::process::id()));
    let (new, old) = (beside("new"), beside("old"));
    let copied = Command::new("ditto").arg(app).arg(&new).output().map_err(|e| e.to_string())?;
    if !copied.status.success() {
        let _ = std::fs::remove_dir_all(&new);
        return Err(String::from_utf8_lossy(&copied.stderr).trim().into());
    }
    // The person has just let this one open; with the mark of a download
    // still on it, the Mac would run the copy from that other place again.
    let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&new).output();
    let had = at.exists();
    let put = (|| {
        if had {
            std::fs::rename(at, &old)?;
        }
        std::fs::rename(&new, at).inspect_err(|_| {
            if had {
                let _ = std::fs::rename(&old, at);
            }
        })
    })();
    let _ = std::fs::remove_dir_all(&new);
    put.map_err(|e| format!("{}: {e}", at.display()))?;
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}
