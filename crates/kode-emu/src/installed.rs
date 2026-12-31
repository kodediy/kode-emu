//! An app kodeOS has already installed once, kept, so opening it again does
//! not wait for kodeOS to copy it again (half a minute of a cloud machine).
//!
//! Nothing here installs: kodeOS does, the first time, out of its mailbox.
//! What it leaves in the flash - its settings, its files, its `apps` region
//! with the app and the request to boot it - is copied out as the app
//! starts, and laid over the factory flash the next time the same app meets
//! the same kodeOS. The one word changed is the request's state, back from
//! "booted" to "to boot", as kodeOS wrote it.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// `apps`, where the request to boot an app is (kode-sdk's kapps_fmt.h,
/// which the bootloader and kodeOS share and never move).
const REQUEST_AT: u32 = 0x2000;
pub const REQUEST_LEN: u32 = 20;
const REQUEST_MAGIC: u32 = 0x4E55_524B;
const TO_BOOT: u32 = 0x5555_5555;
const BOOTED: u32 = 0x0000_5555;
/// The images begin here, after the directory and the request.
const IMAGES_AT: u32 = 0x10000;

const MAGIC: &[u8; 8] = b"KODEIN02"; // 02: with WiFi off, as on a new board
/// How many are kept: the last ones used.
const KEPT: usize = 8;

/// Where things are in this kodeOS's flash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub apps: (u32, u32),
    /// What else an install leaves behind: kodeOS's settings and files.
    pub around: Vec<(u32, u32)>,
    /// Those of them where an app saves what is its own: [`crate::saved`].
    pub saves: Vec<(u32, u32)>,
}

impl Places {
    pub fn of(table: &[u8]) -> Option<Places> {
        let parts = crate::build::partitions(table);
        let find = |name: &str| parts.iter().find(|p| p.name == name).map(|p| (p.offset, p.size));
        Some(Places {
            apps: find("apps")?,
            around: ["nvs", "otadata", "storage"].into_iter().filter_map(find).collect(),
            saves: ["nvs", "storage"].into_iter().filter_map(find).collect(),
        })
    }

    pub fn request(&self) -> u32 {
        self.apps.0 + REQUEST_AT
    }
}

/// kodeOS's request to boot an app: where the app is in `apps`, its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub offset: u32,
    pub size: u32,
    pub state: u32,
}

impl Request {
    pub fn read(b: &[u8], apps: (u32, u32)) -> Option<Request> {
        let word = |i: usize| b.get(i..i + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        let r = Request { offset: word(4)?, size: word(8)?, state: word(16)? };
        let fits = r.offset >= IMAGES_AT && r.offset.checked_add(r.size).is_some_and(|end| end <= apps.1);
        (word(0)? == REQUEST_MAGIC && fits).then_some(r)
    }

    /// The bootloader took it: the app is what runs.
    pub fn booted(&self) -> bool {
        self.state == BOOTED
    }
}

/// The same request, for the bootloader to take again.
pub fn to_boot(request: &mut [u8]) {
    request[16..20].copy_from_slice(&TO_BOOT.to_le_bytes());
}

/// Pieces of a flash: where each goes, and its bytes.
pub type Pieces = Vec<(u32, Vec<u8>)>;

/// What kodeOS left of `app` in `apps` (its bytes from the start), if it is
/// that app whole: the request ready to be taken again.
pub fn apps_piece(places: &Places, mut apps: Vec<u8>, app: &[u8]) -> Option<(u32, Vec<u8>)> {
    let at = REQUEST_AT as usize;
    let r = Request::read(apps.get(at..)?, places.apps)?;
    let image = apps.get(r.offset as usize..(r.offset + r.size) as usize)?;
    if image != app {
        return None;
    }
    to_boot(&mut apps[at..at + REQUEST_LEN as usize]);
    Some((places.apps.0, apps))
}

/// Where the install of `app` in `kodeos` is kept, or would be.
pub fn kept_at(dir: &Path, kodeos: &[u8], app: &[u8]) -> PathBuf {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update((kodeos.len() as u64).to_le_bytes());
    h.update(kodeos);
    h.update(app);
    let name: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    dir.join(name)
}

/// `pieces` as `file`, whole or not at all.
pub fn write(file: &Path, pieces: &Pieces) -> std::io::Result<()> {
    let dir = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let new = file.with_extension(format!("{}.new", std::process::id()));
    let write = || {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&new)?);
        f.write_all(MAGIC)?;
        for (at, data) in pieces {
            f.write_all(&at.to_le_bytes())?;
            f.write_all(&(data.len() as u32).to_le_bytes())?;
            f.write_all(data)?;
        }
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&new, file)
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&new)))
}

/// Keep `pieces` as `file`, and let the oldest go.
pub fn keep(file: &Path, pieces: &Pieces) -> std::io::Result<()> {
    write(file, pieces)?;
    let dir = file.parent().unwrap_or(Path::new("."));
    let used = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path())).collect();
    all.sort_by_key(|p| std::cmp::Reverse(used(p)));
    for old in all.iter().skip(KEPT) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

pub fn pieces(file: &Path) -> Option<Pieces> {
    let mut all = vec![];
    std::fs::File::open(file).ok()?.read_to_end(&mut all).ok()?;
    let mut rest = all.strip_prefix(MAGIC)?;
    let mut out = vec![];
    while !rest.is_empty() {
        let (head, more) = rest.split_at_checked(8)?;
        let at = u32::from_le_bytes(head[..4].try_into().ok()?);
        let len = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let (data, more) = more.split_at_checked(len)?;
        out.push((at, data.to_vec()));
        rest = more;
    }
    Some(out)
}

/// @flash without what is erased at its end, which esp-emu gives by itself: it
/// holds the file it was given twice, and kodeOS leaves the last 6 MB erased.
fn written(flash: &[u8]) -> &[u8] {
    let len = flash.iter().rposition(|b| *b != 0xff).map_or(0, |last| last + 1);
    &flash[..len.next_multiple_of(0x1000).min(flash.len())]
}

/// `kodeos` with `app` installed as it was kept, written to `flash`. False:
/// it was not kept, or no longer is that app whole.
pub fn lay(file: &Path, kodeos: &[u8], app: &[u8], flash: &Path) -> std::io::Result<bool> {
    let whole = || {
        let places = Places::of(kodeos.get(0x8000..0x8C00)?)?;
        let kept = pieces(file)?;
        let (_, apps) = kept.iter().find(|(at, _)| *at == places.apps.0)?;
        apps_piece(&places, apps.clone(), app)?;
        Some(kept)
    };
    let Some(kept) = whole() else { return Ok(false) };
    let kodeos = written(kodeos);
    let mut f = std::fs::File::create(flash)?;
    f.write_all(kodeos)?;
    // Past its end the flash is erased, which is ones.
    let end = kept.iter().map(|(at, d)| *at as usize + d.len()).max().unwrap_or(0);
    f.write_all(&vec![0xff; end.saturating_sub(kodeos.len())])?;
    for (at, data) in &kept {
        f.seek(SeekFrom::Start(u64::from(*at)))?;
        f.write_all(data)?;
    }
    // Used now: the last to go.
    if let Ok(kept) = std::fs::File::options().append(true).open(file) {
        let _ = kept.set_modified(std::time::SystemTime::now());
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::tests::Tmp;

    const APPS: (u32, u32) = (0x20000, 0x40000);

    #[test]
    fn a_flash_is_laid_without_its_erased_end() {
        let mut flash = vec![0xff; 0x5000];
        assert!(written(&flash).is_empty());
        flash[0x1fff] = 0;
        assert_eq!(written(&flash).len(), 0x2000);
        flash[0x2000] = 0;
        assert_eq!(written(&flash).len(), 0x3000);
        assert_eq!(written(&[0; 10]).len(), 10);
    }

    fn kodeos() -> Vec<u8> {
        let mut flash = vec![0xffu8; 0x10000];
        for (i, (name, sub, at, size)) in
            [("nvs", 2u8, 0xB000u32, 0x1000u32), ("apps", 0x40, APPS.0, APPS.1)].into_iter().enumerate()
        {
            let e = &mut flash[0x8000 + 32 * i..][..32];
            e.fill(0);
            e[..4].copy_from_slice(&[0xaa, 0x50, 1, sub]);
            e[4..8].copy_from_slice(&at.to_le_bytes());
            e[8..12].copy_from_slice(&size.to_le_bytes());
            e[12..12 + name.len()].copy_from_slice(name.as_bytes());
        }
        flash
    }

    fn installed(app: &[u8], state: u32) -> Vec<u8> {
        let mut apps = vec![0xffu8; 0x10000];
        for (i, w) in [REQUEST_MAGIC, IMAGES_AT, app.len() as u32, 7, state].into_iter().enumerate() {
            apps[0x2000 + 4 * i..][..4].copy_from_slice(&w.to_le_bytes());
        }
        apps.extend_from_slice(app);
        apps
    }

    #[test]
    fn an_app_installed_once_is_laid_over_the_factory_flash_ready_to_boot() {
        let t = Tmp::new("installed");
        let (kodeos, app) = (kodeos(), b"the app".to_vec());
        let places = Places::of(&kodeos[0x8000..0x8C00]).unwrap();
        assert_eq!(places, Places { apps: APPS, around: vec![(0xB000, 0x1000)], saves: vec![(0xB000, 0x1000)] });
        let apps = apps_piece(&places, installed(&app, BOOTED), &app).unwrap();
        let (file, flash) = (kept_at(&t.0, &kodeos, &app), t.0.join("flash"));
        assert!(!lay(&file, &kodeos, &app, &flash).unwrap(), "not kept yet");
        keep(&file, &vec![(0xB000, b"settings".to_vec()), apps]).unwrap();
        assert!(lay(&file, &kodeos, &app, &flash).unwrap());
        let f = std::fs::read(&flash).unwrap();
        assert_eq!(f[..0x8C00], kodeos[..0x8C00]);
        assert_eq!(&f[0xB000..0xB008], b"settings");
        assert!(f[0x10000..0x20000].iter().all(|&b| b == 0xff), "erased between the two");
        let r = Request::read(&f[places.request() as usize..], APPS).unwrap();
        assert_eq!((r.offset, r.size, r.state), (IMAGES_AT, 7, TO_BOOT));
        assert_eq!(&f[0x30000..], b"the app");

        // Cut short on the disk, it is as if it had not been kept.
        let whole = std::fs::read(&file).unwrap();
        std::fs::write(&file, &whole[..whole.len() - 1]).unwrap();
        assert!(!lay(&file, &kodeos, &app, &flash).unwrap());
    }

    #[test]
    fn another_app_or_another_kodeos_is_another_install() {
        let t = Tmp::new("installed-other");
        let one = kept_at(&t.0, b"kodeOS", b"app");
        assert_ne!(one, kept_at(&t.0, b"kodeOS", b"apq"));
        assert_ne!(one, kept_at(&t.0, b"kodeOT", b"app"));
        assert_ne!(one, kept_at(&t.0, b"kodeOSa", b"pp"));
        let places = Places { apps: APPS, around: vec![], saves: vec![] };
        assert!(apps_piece(&places, installed(b"app", BOOTED), b"apq").is_none());
    }

    #[test]
    fn only_a_request_that_fits_is_one() {
        assert!(Request::read(&[0xff; 20], APPS).is_none(), "erased");
        let mut r = installed(b"app", BOOTED)[0x2000..0x2014].to_vec();
        assert!(Request::read(&r, APPS).unwrap().booted());
        to_boot(&mut r);
        assert!(!Request::read(&r, APPS).unwrap().booted());
        r[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Request::read(&r, APPS).is_none());
    }

    #[test]
    fn the_oldest_make_room() {
        let t = Tmp::new("installed-room");
        for i in 0..KEPT as u64 + 2 {
            let file = t.0.join(format!("{i}"));
            keep(&file, &vec![(0, vec![1])]).unwrap();
            let at = std::time::SystemTime::now() - std::time::Duration::from_secs(1000 - i);
            std::fs::File::options().append(true).open(&file).unwrap().set_modified(at).unwrap();
        }
        keep(&t.0.join("last"), &vec![(0, vec![1])]).unwrap();
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), KEPT);
        assert!(t.0.join("last").exists() && !t.0.join("0").exists());
    }
}
