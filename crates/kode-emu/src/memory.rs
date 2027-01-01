//! The memory of the computer it runs on: no more of it than what is in use.

use std::ffi::{c_void, OsString};
use std::fs::File;
use std::io;
use std::ops::Deref;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::OnceLock;

/// What was used for a moment, to lay a table or to look through a flash, back
/// to the system: the allocator keeps it otherwise, and it was over 100 MB with a
/// robot. It takes some milliseconds.
pub fn give_back() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
        }
        // SAFETY: every zone, and all that there is free in them.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: it only touches what is free.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// How macOS's allocator is told not to keep the large blocks that are let go. It reads it as a program starts.
const LARGE: &str = "MallocLargeCache";
static OURS: OnceLock<Option<OsString>> = OnceLock::new();

/// Takes that one of the window's for this process alone: esp-emu and the rest keep theirs.
/// Before there is any other thread.
pub fn ours() {
    OURS.get_or_init(|| std::env::var_os(LARGE));
    std::env::remove_var(LARGE);
}

/// For this same process once more, in another run.
pub fn ours_again() -> Option<(&'static str, &'static OsString)> {
    Some((LARGE, OURS.get()?.as_ref()?))
}

/// A file read where the system has it, and not from a copy: a flash is 32 MB.
/// For one that nobody makes shorter meanwhile.
pub struct Mapped {
    at: *mut c_void,
    len: usize,
}

// SAFETY: it is only read.
unsafe impl Send for Mapped {}

impl Mapped {
    pub fn open(path: &Path) -> io::Result<Mapped> {
        let file = File::open(path)?;
        let len = usize::try_from(file.metadata()?.len()).map_err(io::Error::other)?;
        if len == 0 {
            return Ok(Mapped { at: std::ptr::null_mut(), len }); // mmap takes no empty one
        }
        // SAFETY: a new mapping of an open file, where the system likes.
        let at =
            unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapped { at, len })
    }
}

impl Deref for Mapped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: mapped until it is dropped, and @len long.
        unsafe { std::slice::from_raw_parts(self.at.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        if self.len > 0 {
            // SAFETY: what mmap gave.
            unsafe { libc::munmap(self.at, self.len) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::tests::Tmp;

    #[test]
    fn a_file_is_read_as_it_is_also_with_no_name_any_more() {
        let tmp = Tmp::new("mapped");
        let (some, none) = (tmp.0.join("some"), tmp.0.join("none"));
        std::fs::write(&some, vec![7u8; 10_000]).unwrap();
        std::fs::write(&none, "").unwrap();
        let is = Mapped::open(&some).unwrap();
        std::fs::remove_file(&some).unwrap();
        assert_eq!(*is, vec![7u8; 10_000][..]);
        assert!(Mapped::open(&none).unwrap().is_empty());
        assert!(Mapped::open(&some).is_err());
    }
}
