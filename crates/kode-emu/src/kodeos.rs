//! The official kodeOS, as a Kode Dot leaves the factory: the newest release
//! of kodediy/KodeOS, its factory pack fetched once, checked against the
//! release's SHA256SUMS.txt, and laid into a 32 MB flash at the offsets its
//! own flash.sh writes them to, the rest erased (0xFF) as `--erase-all` leaves
//! it. A project runs on it: its app is installed into kodeOS, as one is on
//! the board, so a reset goes back to kodeOS.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::emu::version;

const REPO: &str = "kodediy/KodeOS";
/// A newer release may be this long without being seen.
const AGAIN: Duration = Duration::from_secs(3600);
/// The Kode Dot's flash.
const FLASH: usize = 32 * 1024 * 1024;

/// The factory pack's images and where each goes (its README and flash.sh).
const PARTS: [(&str, usize); 6] = [
    ("bootloader.bin", 0x2000),
    ("partition-table.bin", 0x8000),
    ("ota_data_initial.bin", 0x1B000),
    ("kodeos.bin", 0x20000),
    ("apps.bin", 0xC40000),
    ("storage.bin", 0x1800000),
];

fn dir() -> PathBuf {
    crate::emu::tools_dir().join("kodeos")
}

/// The newest release's tag, as GitHub says it; None offline. Out of where the
/// release page sends one on to, and not from GitHub's API: that one answers a
/// person who is not signed in only 60 times an hour, all of an office's Macs
/// together.
fn latest(wait_s: u32) -> Option<String> {
    let wait = wait_s.to_string();
    let out = Command::new("curl")
        .args(["-fsSI", "--connect-timeout", &wait, "--max-time", &wait, "-o", "/dev/null", "-w", "%{redirect_url}"])
        .arg(format!("https://github.com/{REPO}/releases/latest"))
        .output()
        .ok()?;
    tag_in(&String::from_utf8_lossy(&out.stdout))
}

fn tag_in(url: &str) -> Option<String> {
    let (_, tag) = url.trim().split_once("/releases/tag/")?;
    let plain = tag.starts_with('v') && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
    plain.then(|| tag.to_string())
}

/// The newest kodeOS kept here, for when GitHub cannot be asked.
fn newest_kept() -> Option<(String, PathBuf)> {
    let mut kept: Vec<(String, PathBuf)> = std::fs::read_dir(dir())
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let tag = e.file_name().to_string_lossy().into_owned();
            let flash = e.path().join("flash.bin");
            // Not a fetch under way (.<tag>.tmp-<pid>).
            (flash.is_file() && !tag.starts_with('.')).then_some((tag, flash))
        })
        .collect();
    kept.sort_by_key(|k| version(&k.0));
    kept.pop()
}

/// Whether GitHub has been asked within [`AGAIN`], by @file's time: not at each
/// app that is opened and at each test.
fn just_asked(file: &Path) -> bool {
    file.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < AGAIN))
}

/// The official kodeOS's flash, fetched and laid out the first time a
/// release is asked for: (its tag, the flash).
pub fn ensure() -> Result<(String, PathBuf), String> {
    let (kept, asked) = (newest_kept(), dir().join("asked"));
    if let Some(kept) = kept.clone().filter(|_| just_asked(&asked)) {
        return Ok(kept);
    }
    // With one to start with, nobody waits long for an answer.
    let Some(tag) = latest(if kept.is_some() { 4 } else { 15 }) else {
        return kept.ok_or_else(|| format!("could not ask GitHub for {REPO}'s newest release, and none is kept"));
    };
    let flash = dir().join(&tag).join("flash.bin");
    if flash.is_file() {
        let _ = std::fs::write(&asked, b"");
        crate::emu::forget_older(&dir(), "", &tag, &dir().join(&tag));
        return Ok((tag, flash));
    }
    match fetch(&tag) {
        Ok(flash) => Ok((tag, flash)),
        // A release whose pack is not there yet (still uploading), or that
        // did not come whole: the newest kept one boots meanwhile.
        Err(e) => match newest_kept() {
            Some((kept, flash)) => {
                eprintln!("kode-emu: {e}; booting kodeOS {kept}, the newest kept");
                Ok((kept, flash))
            }
            None => Err(e),
        },
    }
}

/// Release @tag's factory pack, fetched, checked and laid out: its flash.
fn fetch(tag: &str) -> Result<PathBuf, String> {
    let here = dir().join(tag);
    let flash = here.join("flash.bin");
    eprintln!("kode-emu: fetching the official kodeOS {tag}, once ...");
    // One of its own: two kode-emu fetching at once do not share it.
    let tmp = dir().join(format!(".{tag}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let pack = format!("kodeos-factory-{tag}.zip");
    let base = format!("https://github.com/{REPO}/releases/download/{tag}");
    // sha256sum on Linux, shasum on the Mac.
    let script = format!(
        "set -e; cd '{t}'; curl -fsSL --connect-timeout 15 --max-time 900 -o '{pack}' '{base}/{pack}'; \
         curl -fsSL --connect-timeout 15 --max-time 60 -o SHA256SUMS.txt '{base}/SHA256SUMS.txt'; \
         grep ' {pack}$' SHA256SUMS.txt > want; \
         if command -v sha256sum >/dev/null; then sha256sum -c want; else shasum -a 256 -c want; fi; \
         unzip -q '{pack}'",
        t = tmp.display()
    );
    let laid = (|| {
        let ok = Command::new("sh").args(["-c", &script]).status().is_ok_and(|s| s.success());
        if !ok {
            return Err(format!("could not fetch kodeOS {tag} from {base}"));
        }
        let image = assemble(&tmp.join(format!("kodeos-factory-{tag}")))?;
        std::fs::write(tmp.join("flash.bin"), image).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&here).map_err(|e| e.to_string())?;
        // Whole or not at all: another kode-emu may have laid it meanwhile.
        std::fs::rename(tmp.join("flash.bin"), &flash).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    laid.map(|()| flash)
}

/// The factory pack in @parts laid into an erased flash.
pub fn assemble(parts: &Path) -> Result<Vec<u8>, String> {
    let mut flash = vec![0xFF; FLASH];
    for (name, at) in PARTS {
        let bytes = std::fs::read(parts.join(name)).map_err(|e| format!("{name}: {e}"))?;
        let end = at + bytes.len();
        if end > FLASH {
            return Err(format!("{name} does not fit at 0x{at:x}"));
        }
        flash[at..end].copy_from_slice(&bytes);
    }
    Ok(flash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_release_is_the_one_its_page_sends_on_to() {
        assert_eq!(tag_in("https://github.com/kodediy/KodeOS/releases/tag/v0.1.6"), Some("v0.1.6".into()));
        for not in ["", "https://github.com/kodediy/KodeOS/releases", "https://github.com/a/b/releases/tag/v1/../x"] {
            assert_eq!(tag_in(not), None, "{not}");
        }
    }

    #[test]
    fn the_factory_pack_lies_where_flash_sh_writes_it_the_rest_erased() {
        let dir = std::env::temp_dir().join(format!("kode-emu-kodeos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, (name, _)) in PARTS.iter().enumerate() {
            std::fs::write(dir.join(name), vec![i as u8; 16]).unwrap();
        }
        let flash = assemble(&dir).unwrap();
        assert_eq!(flash.len(), FLASH);
        assert_eq!(&flash[0x2000..0x2010], &[0u8; 16], "the bootloader");
        assert_eq!(&flash[0x20000..0x20010], &[3u8; 16], "kodeOS itself");
        assert_eq!(&flash[0xC40000..0xC40010], &[4u8; 16], "the apps, the welcome app in them");
        assert_eq!(flash[0x1000], 0xFF, "erased between them");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_newest_kept_release_is_the_highest_version() {
        assert!(version("v0.1.10") > version("v0.1.5"));
    }
}
