//! What an app saves in the Kode Dot (its settings, a game's progress), kept
//! from one time to the next as on the board: esp-emu starts every time from
//! a fresh flash and forgets it.
//!
//! It is the flash's `nvs` and `storage`, as they were last seen, in a file
//! by the app's own name: a new build of the app, or its folder elsewhere,
//! finds what the one before saved. Only what is not as kodeOS leaves it by
//! itself: an app that saves nothing has no file, and a new kodeOS its own files.

use std::path::{Path, PathBuf};

use crate::installed::{self, Pieces, Places};

/// Where what @app saves is kept, or would be.
pub fn file(app: &Path) -> Option<PathBuf> {
    let (name, _) = crate::open::names(app).ok()?;
    Some(crate::emu::kept(&Path::new("saved").join(plain(&name))))
}

/// @name as a file's.
fn plain(name: &str) -> String {
    let safe = |c: char| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' };
    format!("{}.saved", name.chars().map(safe).collect::<String>())
}

/// Of @now, the regions as they are, those that something was saved in:
/// @factory is the kodeOS that they began as.
pub fn only_saved(now: Pieces, factory: &Path) -> std::io::Result<Pieces> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(factory)?;
    let mut saved = vec![];
    for (at, data) in now {
        let mut was = vec![];
        f.seek(SeekFrom::Start(u64::from(at)))?;
        (&mut f).take(data.len() as u64).read_to_end(&mut was)?;
        was.resize(data.len(), 0xff);
        if was != data && !untouched(&data) {
            saved.push((at, data));
        }
    }
    Ok(saved)
}

/// An NVS partition with nothing in it but what kodeOS writes as it starts:
/// how hard it buzzes (`haptic`, 100), and the names of its namespaces.
fn untouched(nvs: &[u8]) -> bool {
    const ACTIVE: u32 = 0xFFFF_FFFE;
    let mut any = false;
    for page in nvs.as_chunks::<0x1000>().0 {
        let state = u32::from_le_bytes([page[0], page[1], page[2], page[3]]);
        if state == u32::MAX {
            continue;
        }
        // ESP-IDF's: ACTIVE, FULL, FREEING, CORRUPT, each with a bit less.
        if state & !ACTIVE != 0 || state < 0xFFFF_FFF0 {
            return false; // not NVS
        }
        any = true;
        let mut i = 0;
        while i < 126 {
            let written = page[32 + i / 4] >> (2 * (i % 4)) & 3 == 2;
            let e = &page[64 + i * 32..][..32];
            if written && e[0] != 0 && !(e[8..15] == *b"haptic\0" && e[24] == 100) {
                return false;
            }
            i += if written { usize::from(e[2]).max(1) } else { 1 };
        }
    }
    any
}

/// What @file keeps, written into @flash. False: it was made for a flash laid
/// out otherwise, and nothing was touched.
pub fn lay(file: &Path, flash: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut f = std::fs::File::options().read(true).write(true).open(flash)?;
    let mut table = vec![0; 0xc00];
    f.seek(SeekFrom::Start(0x8000))?;
    f.read_exact(&mut table)?;
    let kept = installed::pieces(file);
    let fits = |p: &Pieces, to: &Places| p.iter().all(|(at, d)| to.saves.contains(&(*at, d.len() as u32)));
    let Some((kept, _)) = kept.zip(Places::of(&table)).filter(|(p, at)| fits(p, at)) else { return Ok(false) };
    // Past the image's end the flash is erased, which is ones.
    let long = f.metadata()?.len();
    let end = kept.iter().map(|(at, d)| u64::from(*at) + d.len() as u64).max().unwrap_or(0);
    f.seek(SeekFrom::End(0))?;
    f.write_all(&vec![0xff; end.saturating_sub(long) as usize])?;
    for (at, data) in &kept {
        f.seek(SeekFrom::Start(u64::from(*at)))?;
        f.write_all(data)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::tests::Tmp;

    fn flash(nvs: u32) -> Vec<u8> {
        let mut flash = vec![0xffu8; 0xC000];
        let parts = [
            ("nvs", 1u8, 2u8, nvs, 0x1000u32),
            ("apps", 1, 0x40, 0x20000, 0x1000),
            ("storage", 1, 0x81, 0x30000, 0x1000),
        ];
        for (i, (name, kind, sub, at, size)) in parts.into_iter().enumerate() {
            let e = &mut flash[0x8000 + 32 * i..][..32];
            e.fill(0);
            e[..4].copy_from_slice(&[0xaa, 0x50, kind, sub]);
            e[4..8].copy_from_slice(&at.to_le_bytes());
            e[8..12].copy_from_slice(&size.to_le_bytes());
            e[12..12 + name.len()].copy_from_slice(name.as_bytes());
        }
        flash
    }

    #[test]
    fn what_was_saved_goes_back_where_it_was_and_nowhere_else() {
        let tmp = Tmp::new("saved");
        let (file, to) = (tmp.0.join("app.saved"), tmp.0.join("flash.bin"));
        installed::write(&file, &vec![(0xB000, vec![1; 0x1000]), (0x30000, vec![2; 0x1000])]).unwrap();
        std::fs::write(&to, flash(0xB000)).unwrap();
        assert!(lay(&file, &to).unwrap());
        let now = std::fs::read(&to).unwrap();
        assert_eq!(now.len(), 0x31000);
        assert!(now[0xB000..0xC000].iter().all(|b| *b == 1) && now[0x30000..].iter().all(|b| *b == 2));
        assert!(now[0xC000..0x30000].iter().all(|b| *b == 0xff));
        assert_eq!(now[..0xB000], flash(0xB000)[..0xB000]);
        // Another layout: untouched.
        std::fs::write(&to, flash(0xA000)).unwrap();
        assert!(!lay(&file, &to).unwrap());
        assert_eq!(std::fs::read(&to).unwrap(), flash(0xA000));
    }

    /// An NVS page with these entries: namespace, key and value.
    fn nvs(entries: &[(u8, &str, u8)]) -> Vec<u8> {
        let mut page = vec![0xffu8; 0x2000];
        page[..4].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        for (i, (space, key, value)) in entries.iter().enumerate() {
            page[32 + i / 4] &= !(1 << (2 * (i % 4)));
            let e = &mut page[64 + i * 32..][..32];
            (e[0], e[1], e[2]) = (*space, 1, 1);
            e[8..24].fill(0);
            e[8..8 + key.len()].copy_from_slice(key.as_bytes());
            e[24] = *value;
        }
        page
    }

    #[test]
    fn what_kodeos_writes_by_itself_is_not_something_saved() {
        let tmp = Tmp::new("saved-only");
        let factory = tmp.0.join("kodeos.bin");
        std::fs::write(&factory, [vec![0xff; 0x2000], vec![7; 0x10]].concat()).unwrap();
        let files = [vec![7; 0x10], vec![0xff; 0xff0]].concat();
        let own = nvs(&[(0, "kset", 1), (1, "haptic", 100)]);
        assert!(only_saved(vec![(0, own.clone()), (0x2000, files.clone())], &factory).unwrap().is_empty());
        for more in
            [nvs(&[(0, "kset", 1), (1, "haptic", 40)]), nvs(&[(0, "kset", 1), (1, "haptic", 100), (1, "game", 3)])]
        {
            assert_eq!(only_saved(vec![(0, more.clone()), (0x2000, files.clone())], &factory).unwrap(), [(0, more)]);
        }
        let written = vec![9; 0x1000];
        assert_eq!(only_saved(vec![(0, own), (0x2000, written.clone())], &factory).unwrap(), [(0x2000, written)]);
    }

    #[test]
    fn a_name_is_never_a_way_out_of_the_folder() {
        assert_eq!(plain("hojas_y_cafe"), "hojas_y_cafe.saved");
        assert_eq!(plain("../a b/ñ"), ".._a_b__.saved");
    }
}
