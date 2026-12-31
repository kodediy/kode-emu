//! The microSD card in the simulated Kode Dot's slot: a card image on the Mac.
//!
//! esp-emu answers the SD protocol; this makes the image and holds it for one
//! emulator at a time. The image is a 32 GB card as it comes from its shop: as
//! many sectors as one has, an MBR, and one FAT32 volume of 32 KB clusters,
//! laid out as the SD Association's formatter does. The Mac opens it too:
//! `diskutil image attach card.img` while the simulator is not running.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub const BLOCK: u64 = 512;
pub const LABEL: &str = "KODEDOT";
/// What a 32 GB card holds, 29.7 GB as a computer counts them.
pub const SECTORS: u32 = 62_333_952;
/// Where its one partition starts: 4 MB in, on an erase block of the card.
const FIRST_LBA: u32 = 8192;
/// Sectors in a cluster, 32 KB.
const PER_CLUSTER: u32 = 64;
/// The card kode-emu made until 1.0.0-alpha.49.
const OLD_BYTES: u64 = 1 << 30;

/// The card `kode-emu run` uses unless told otherwise.
pub fn default_path() -> PathBuf {
    crate::emu::kept(Path::new("sd/card.img"))
}

/// A blank card, in a sparse file: only what is written takes room.
pub fn make_card(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    }
    File::create(path).and_then(|f| format(&f)).map_err(|e| {
        let _ = std::fs::remove_file(path);
        format!("could not make {}: {e}", path.display())
    })
}

/// An MBR and an empty FAT32 volume, on a file with nothing in it.
fn format(card: &File) -> io::Result<()> {
    let sectors = SECTORS - FIRST_LBA;
    // The FATs and what goes before them end on an erase block, so the files
    // start on one. No cluster is lost to it: a FAT has room to spare.
    let fat = (sectors / PER_CLUSTER + 2).div_ceil(BLOCK as u32 / 4);
    let files = (32 + 2 * fat).next_multiple_of(FIRST_LBA);
    let reserved = files - 2 * fat;
    let clusters = (sectors - files) / PER_CLUSTER;
    let id = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs() as u32);

    card.set_len(SECTORS as u64 * BLOCK)?;
    let put = |lba: u32, bytes: &[u8]| card.write_all_at(bytes, lba as u64 * BLOCK);
    let sector = |fields: &[(usize, &[u8])]| {
        let mut s = [0u8; BLOCK as usize];
        for (at, bytes) in fields {
            s[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        s[510..].copy_from_slice(&[0x55, 0xaa]);
        s
    };
    let label = format!("{LABEL:<11}");
    // Not bootable, FAT32 (LBA), its cylinders "past 8 GB".
    put(
        0,
        &sector(&[
            (446, &[0x00, 0xfe, 0xff, 0xff, 0x0c, 0xfe, 0xff, 0xff]),
            (454, &FIRST_LBA.to_le_bytes()),
            (458, &sectors.to_le_bytes()),
        ]),
    )?;
    let boot = sector(&[
        (0, b"\xeb\x58\x90MSDOS5.0"),
        (11, &(BLOCK as u16).to_le_bytes()),
        (13, &[PER_CLUSTER as u8]),
        (14, &(reserved as u16).to_le_bytes()),
        (16, &[2]),    // FATs
        (21, &[0xf8]), // a fixed disk
        (24, &63u16.to_le_bytes()),
        (26, &255u16.to_le_bytes()),
        (28, &FIRST_LBA.to_le_bytes()),
        (32, &sectors.to_le_bytes()),
        (36, &fat.to_le_bytes()),
        (44, &2u32.to_le_bytes()), // the root folder's cluster
        (48, &1u16.to_le_bytes()), // FSInfo
        (50, &6u16.to_le_bytes()), // the copy of these sectors
        (64, &[0x80, 0, 0x29]),
        (67, &id.to_le_bytes()),
        (71, label.as_bytes()),
        (82, b"FAT32   "),
    ]);
    let info = sector(&[
        (0, b"RRaA"),
        (484, b"rrAa"),
        (488, &(clusters - 1).to_le_bytes()), // free: all but the root folder's
        (492, &3u32.to_le_bytes()),           // and where to look for one
    ]);
    for copy in [0, 6] {
        put(FIRST_LBA + copy, &boot)?;
        put(FIRST_LBA + copy + 1, &info)?;
        put(FIRST_LBA + copy + 2, &sector(&[]))?;
    }
    for n in [0, 1] {
        // The two entries no cluster has, and the root folder: one cluster long.
        let first = [0x0fff_fff8u32, 0x0fff_ffff, 0x0fff_ffff].map(u32::to_le_bytes).concat();
        put(FIRST_LBA + reserved + n * fat, &first)?;
    }
    let mut named = [0u8; 32];
    named[..11].copy_from_slice(label.as_bytes());
    named[11] = 0x08; // the volume's name
    put(FIRST_LBA + files, &named)
}

/// The 1 GB card at @path that kode-emu made before, changed for a 32 GB one
/// with the same files. The old one stays beside it as card-1gb.img: that is
/// what comes back. None when there is nothing to change; if it cannot be, the
/// old card is still the one at @path.
pub fn enlarge(path: &Path) -> Result<Option<PathBuf>, String> {
    if std::fs::metadata(path).map_or(true, |m| m.len() != OLD_BYTES) {
        return Ok(None);
    }
    let _held = match Card::open(path) {
        Ok(card) => card,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None), // the run says whose it is
        Err(e) => return Err(e.to_string()),
    };
    let (old, new) = (path.with_file_name("card-1gb.img"), path.with_extension("img.new"));
    if old.exists() {
        return Err(format!("{} is there already", old.display()));
    }
    let done = make_card(&new).and_then(|()| copy(path, &new).map_err(|e| e.to_string())).and_then(|()| {
        std::fs::hard_link(path, &old).map_err(|e| e.to_string())?;
        std::fs::rename(&new, path).map_err(|e| {
            let _ = std::fs::remove_file(&old);
            e.to_string()
        })
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map(|()| Some(old))
}

/// One card's files into another, and read back from it.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let from = fatfs::FileSystem::new(Volume::open(from, false)?, fatfs::FsOptions::new())?;
    let write = fatfs::FileSystem::new(Volume::open(to, true)?, fatfs::FsOptions::new())?;
    copy_dir(&from.root_dir(), &write.root_dir())?;
    write.unmount()?;
    let read = fatfs::FileSystem::new(Volume::open(to, false)?, fatfs::FsOptions::new())?;
    let same = same_dir(&from.root_dir(), &read.root_dir());
    same
}

type Dir<'a> = fatfs::Dir<'a, Volume>;

/// What is in @dir, but for itself and its parent.
fn inside<'a>(dir: &Dir<'a>) -> io::Result<Vec<fatfs::DirEntry<'a, Volume>>> {
    let all = dir.iter().collect::<io::Result<Vec<_>>>()?;
    Ok(all.into_iter().filter(|e| !matches!(e.file_name().as_str(), "." | "..")).collect())
}

fn copy_dir(from: &Dir, to: &Dir) -> io::Result<()> {
    for e in inside(from)? {
        let name = e.file_name();
        if e.is_dir() {
            copy_dir(&e.to_dir(), &to.create_dir(&name)?)?;
        } else {
            let mut file = to.create_file(&name)?;
            io::copy(&mut e.to_file(), &mut file)?;
            #[allow(deprecated)] // no clock to give it the file's own date with
            file.set_modified(e.modified());
            file.flush()?;
        }
    }
    Ok(())
}

fn same_dir(a: &Dir, b: &Dir) -> io::Result<()> {
    for e in inside(a)? {
        let name = e.file_name();
        if e.is_dir() {
            same_dir(&e.to_dir(), &b.open_dir(&name)?)?;
        } else {
            let (mut one, mut other) = (e.to_file(), b.open_file(&name)?);
            let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
            loop {
                let n = one.read(&mut x)?;
                other.read_exact(&mut y[..n])?;
                if x[..n] != y[..n] || (n == 0 && other.read(&mut y)? != 0) {
                    return Err(io::Error::other(format!("{name} did not copy well")));
                }
                if n == 0 {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// The first partition of a card image, where its files are.
struct Volume {
    card: File,
    start: u64,
    bytes: u64,
    at: u64,
}

impl Volume {
    fn open(path: &Path, write: bool) -> io::Result<Volume> {
        let card = OpenOptions::new().read(true).write(write).open(path)?;
        let mut entry = [0; 8];
        card.read_exact_at(&mut entry, 454)?;
        let part = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as u64 * BLOCK;
        Ok(Volume { card, start: part(0), bytes: part(4), at: 0 })
    }

    fn room(&self, want: usize) -> usize {
        want.min(self.bytes.saturating_sub(self.at) as usize)
    }
}

impl Read for Volume {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let room = self.room(buf.len());
        let n = self.card.read_at(&mut buf[..room], self.start + self.at)?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Write for Volume {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.card.write_at(&buf[..self.room(buf.len())], self.start + self.at)?;
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Volume {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.bytes.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// A card image held for one simulator: esp-emu reads and writes its
/// blocks (`--sd`), and this keeps a second simulator off it.
pub struct Card {
    _file: File,
}

impl Card {
    /// The image at `path`, for this simulator alone: two on one image
    /// would each write its FAT over the other's. The lock (flock, an
    /// advisory one) goes with the card.
    pub fn open(path: &Path) -> io::Result<Card> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::WouldBlock {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!(
                        "{} is the card of another simulator already running: give this one its own with --sd OTHER.img",
                        path.display()
                    ),
                ));
            }
            return Err(e);
        }
        Ok(Card { _file: file })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kode-emu-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("card.img")
    }

    #[test]
    fn a_new_card_is_a_32_gb_one_that_takes_no_room() {
        use std::os::unix::fs::MetadataExt;
        let img = tmp("new");
        make_card(&img).unwrap();
        let m = std::fs::metadata(&img).unwrap();
        assert_eq!(m.len(), 31_914_983_424);
        assert!(m.blocks() * 512 < 1 << 20, "{} bytes on the disk", m.blocks() * 512);
        let fs = fatfs::FileSystem::new(Volume::open(&img, false).unwrap(), fatfs::FsOptions::new()).unwrap();
        assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);
        assert_eq!(fs.cluster_size(), 32 * 1024);
        assert_eq!(fs.volume_label(), LABEL);
        assert_eq!(fs.read_volume_label_from_root_dir().unwrap().as_deref(), Some(LABEL));
        let s = fs.stats().unwrap();
        assert_eq!(s.free_clusters(), s.total_clusters() - 1);
        // And to a checker of its own, where there is one.
        let volume = img.with_extension("fat");
        let mut v = Volume::open(&img, false).unwrap();
        let f = File::create(&volume).unwrap();
        f.set_len(v.bytes).unwrap();
        let mut start = vec![0; 16 << 20]; // past the FATs and the root folder
        v.read_exact(&mut start).unwrap();
        f.write_all_at(&start, 0).unwrap();
        if let Ok(out) = std::process::Command::new("fsck.vfat").arg("-n").arg(&volume).output() {
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        }
        std::fs::remove_dir_all(img.parent().unwrap()).unwrap();
    }

    /// A card as kode-emu made them: 1 GB, one volume at sector 2048.
    fn old_card(img: &Path) -> fatfs::FileSystem<Volume> {
        let f = File::create(img).unwrap();
        f.set_len(OLD_BYTES).unwrap();
        f.write_all_at(&2048u32.to_le_bytes(), 454).unwrap();
        f.write_all_at(&((OLD_BYTES / BLOCK) as u32 - 2048).to_le_bytes(), 458).unwrap();
        let mut v = Volume::open(img, true).unwrap();
        fatfs::format_volume(&mut v, fatfs::FormatVolumeOptions::new().bytes_per_cluster(4096)).unwrap();
        fatfs::FileSystem::new(Volume::open(img, true).unwrap(), fatfs::FsOptions::new()).unwrap()
    }

    #[test]
    fn a_1_gb_card_becomes_a_32_gb_one_with_its_files() {
        let img = tmp("enlarge");
        let song: Vec<u8> = (0..300_000u32).flat_map(|n| n.to_le_bytes()).collect();
        let fs = old_card(&img);
        let music = fs.root_dir().create_dir("Mi música").unwrap();
        music.create_dir("empty").unwrap();
        music.create_file("Canción de cuna.wav").unwrap().write_all(&song).unwrap();
        fs.root_dir().create_file("nothing.txt").unwrap();
        drop(music);
        fs.unmount().unwrap();

        let held = Card::open(&img).unwrap();
        assert_eq!(enlarge(&img), Ok(None), "another simulator has it");
        drop(held);
        let old = enlarge(&img).unwrap().expect("it was not enlarged");
        assert_eq!(std::fs::metadata(&old).unwrap().len(), OLD_BYTES);
        assert_eq!(std::fs::metadata(&img).unwrap().len(), SECTORS as u64 * BLOCK);
        let fs = fatfs::FileSystem::new(Volume::open(&img, false).unwrap(), fatfs::FsOptions::new()).unwrap();
        let mut got = Vec::new();
        fs.root_dir().open_file("Mi música/Canción de cuna.wav").unwrap().read_to_end(&mut got).unwrap();
        assert!(got == song);
        assert_eq!(fs.root_dir().open_file("nothing.txt").unwrap().read(&mut [0; 1]).unwrap(), 0);
        assert!(fs.root_dir().open_dir("Mi música/empty").is_ok());
        assert_eq!(enlarge(&img), Ok(None), "it is large already");
        std::fs::remove_dir_all(img.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_1_gb_card_that_cannot_be_read_stays_as_it_is() {
        let img = tmp("unreadable");
        File::create(&img).unwrap().set_len(OLD_BYTES).unwrap();
        assert!(enlarge(&img).is_err());
        assert_eq!(std::fs::metadata(&img).unwrap().len(), OLD_BYTES);
        assert_eq!(std::fs::read_dir(img.parent().unwrap()).unwrap().count(), 1, "nothing left over");
        std::fs::remove_dir_all(img.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_card_is_in_one_simulator_at_a_time() {
        let img = tmp("lock");
        File::create(&img).unwrap().set_len(1024 * 1024).unwrap();
        let first = Card::open(&img).unwrap();
        let e = Card::open(&img).err().expect("a second simulator opened the same card");
        let said = e.to_string();
        assert!(said.contains(&img.display().to_string()) && said.contains("--sd"), "{said}");
        drop(first);
        // Free again once the first lets it go - after a moment at most: a
        // child another test forks holds every descriptor until its exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while let Err(e) = Card::open(&img) {
            assert!(std::time::Instant::now() < deadline, "still taken: {e}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::remove_dir_all(img.parent().unwrap()).unwrap();
    }
}
