//! A newer Kode Emu, bringing only the parts of it that changed: `kode-emu
//! update`, which the app asks for (app/src/update.rs).
//!
//! What a release says of itself (tools/make_feed.mjs), signed with the key of
//! the updates, is the list of every file of the app, with its print, and the
//! parts they travel in: the CAD, the program for boards, the things of the
//! table, and the program itself. The new app is made beside the one there is,
//! out of its own files and of the parts that have something new. In the end it
//! is, byte by byte, the one that was signed and that Apple looked at, so its
//! seal is good, and it can only have the engines it was tried with.
//!
//! ```text
//! <folder>/latest.json     what the new one is, once it is whole
//! <folder>/new/            the new app
//! <folder>/<print>         a part, as it comes; one that was cut goes on
//! ```

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// What a program of the new app has to say its version. The Mac looks at
/// each of them whole the first time it runs.
const ANSWERS: Duration = Duration::from_secs(90);

/// latest.json: what is said, as it was signed, and its signature.
#[derive(Deserialize)]
struct Feed {
    signed: String,
    signature: String,
}

#[derive(Deserialize)]
struct Release {
    version: Version,
    parts: Vec<Part>,
}

/// One package, and all the files that are in it.
#[derive(Deserialize)]
struct Part {
    name: String,
    url: String,
    size: u64,
    sha256: String,
    files: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: PathBuf,
    sha256: String,
    /// Whether it is a program.
    #[serde(default)]
    runs: bool,
}

impl Entry {
    /// Whether it is in @app as it has to be.
    fn is_in(&self, app: &Path) -> bool {
        let at = app.join(&self.path);
        at.symlink_metadata().is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0) == self.runs)
            && print(&at).is_ok_and(|p| p == self.sha256)
    }
}

pub struct Update {
    /// Where the newest one is said.
    pub feed: Option<String>,
    /// The public key, as in app/updates.json.
    pub key: String,
    /// The app there is.
    pub app: PathBuf,
    /// The version it is.
    pub now: String,
    /// One that did not open here.
    pub but: Option<String>,
    pub folder: PathBuf,
}

/// `kode-emu update`: the version of the new app, if there is one whole in the
/// folder in the end; nothing, if there is nothing newer.
pub fn command(u: &Update) -> ExitCode {
    match u.look() {
        Ok(found) => {
            found.iter().for_each(|v| println!("{v}"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

impl Update {
    fn look(&self) -> Result<Option<Version>, String> {
        let now = Version::parse(&self.now).map_err(|e| format!("{}: {e}", self.now))?;
        std::fs::create_dir_all(&self.folder).map_err(|e| at(&self.folder, e))?;
        let _only = self.only_one()?;
        let (kept, new) = (self.folder.join("latest.json"), self.folder.join("new"));
        let Some(feed) = &self.feed else {
            // Only whether the one there is can be put in place.
            let r = self.read(&std::fs::read(&kept).map_err(|e| at(&kept, e))?)?;
            whole(&r, &new)?;
            return Ok((r.version > now).then_some(r.version));
        };
        let said = curl(&["--max-time", "60", feed])?;
        let release = self.read(&said)?;
        let files = || release.parts.iter().flat_map(|p| &p.files);
        let bad = self.but.as_deref() == Some(&*release.version.to_string());
        if bad || release.version <= now || files().all(|f| f.is_in(&self.app)) {
            self.clear(&[]);
            return Ok(None);
        }
        if std::fs::read(&kept).is_ok_and(|b| b == said) && whole(&release, &new).is_ok() {
            return Ok(Some(release.version));
        }
        let _ = std::fs::remove_file(&kept);
        let _ = std::fs::remove_dir_all(&new);
        let (keep, bring): (Vec<_>, Vec<_>) =
            release.parts.iter().partition(|p| p.files.iter().all(|f| f.is_in(&self.app)));
        self.clear(&bring.iter().map(|p| p.sha256.as_str()).collect::<Vec<_>>());
        let packages = bring.iter().map(|p| self.bring(p)).collect::<Result<Vec<_>, _>>()?;
        let making = self.folder.join("making");
        self.make(&release, &making, &keep, &packages).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&making);
        })?;
        std::fs::rename(&making, &new).map_err(|e| at(&new, e))?;
        std::fs::write(&kept, &said).map_err(|e| at(&kept, e))?;
        for p in &bring {
            let _ = std::fs::remove_file(self.folder.join(&p.sha256));
        }
        // For whoever wants to know what an update costs.
        let names: Vec<_> = bring.iter().map(|p| format!("{} {} MB", p.name, p.size.div_ceil(1_000_000))).collect();
        eprintln!("brought: {}", names.join(", "));
        Ok(Some(release.version))
    }

    /// The new app at @to: the parts @keep out of the one there is, and @packages.
    fn make(&self, release: &Release, to: &Path, keep: &[&Part], packages: &[PathBuf]) -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| at(to, e))?;
        for f in keep.iter().flat_map(|p| &p.files) {
            let to = to.join(&f.path);
            std::fs::create_dir_all(to.parent().expect("it is in it")).map_err(|e| at(&to, e))?;
            // On a Mac they are the same bytes of the disk until one changes.
            std::fs::copy(self.app.join(&f.path), &to).map_err(|e| at(&to, e))?;
        }
        for p in packages {
            run(Command::new("tar").arg("-xJf").arg(p).arg("-C").arg(to))?;
        }
        whole(release, to)?;
        if cfg!(target_os = "macos") {
            // The mark of a download is not for what the person already let open.
            let _ = Command::new("xattr").arg("-cr").arg(to).output();
        }
        starts(to)
    }

    /// One at a time: each window looks. The next one finds the work done; an app
    /// that is closing does not wait for it.
    fn only_one(&self) -> Result<File, String> {
        let path = self.folder.join("lock");
        let lock = File::create(&path).map_err(|e| at(&path, e))?;
        let how = if self.feed.is_some() { libc::LOCK_EX } else { libc::LOCK_EX | libc::LOCK_NB };
        if unsafe { libc::flock(lock.as_raw_fd(), how) } != 0 {
            return Err(at(&path, std::io::Error::last_os_error()));
        }
        Ok(lock)
    }

    /// Nothing in the folder but the parts @but.
    fn clear(&self, but: &[&str]) {
        for f in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = f.file_name();
            if name == "lock" || but.iter().any(|b| name == *b) {
                continue;
            }
            let _ = if f.path().is_dir() { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) };
        }
    }

    /// What @feed says, if the key signed it.
    fn read(&self, feed: &[u8]) -> Result<Release, String> {
        let not = |e: &dyn std::fmt::Display| format!("what is said of the newest one is not to be trusted: {e}");
        let feed: Feed = serde_json::from_slice(feed).map_err(|e| not(&e))?;
        let text = |b64: &str| {
            let b = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| not(&e))?;
            String::from_utf8(b).map_err(|e| not(&e))
        };
        let key = minisign_verify::PublicKey::decode(&text(&self.key)?).map_err(|e| not(&e))?;
        let signature = minisign_verify::Signature::decode(&text(&feed.signature)?).map_err(|e| not(&e))?;
        key.verify(feed.signed.as_bytes(), &signature, false).map_err(|e| not(&e))?;
        let release: Release = serde_json::from_str(&feed.signed).map_err(|e| not(&e))?;
        let inside = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
        let print = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        for p in &release.parts {
            if !print(&p.sha256) || p.files.iter().any(|f| f.path.as_os_str().is_empty() || !inside(&f.path)) {
                return Err(not(&p.name));
            }
        }
        Ok(release)
    }

    /// The package of @p, whole; what there was of it is not asked for again.
    fn bring(&self, p: &Part) -> Result<PathBuf, String> {
        let to = self.folder.join(&p.sha256);
        let size = || to.metadata().map_or(0, |m| m.len());
        let good = || size() == p.size && print(&to).is_ok_and(|s| s == p.sha256);
        if good() {
            return Ok(to);
        }
        if size() >= p.size {
            let _ = std::fs::remove_file(&to);
        }
        // Slow is fine; still is not.
        let still = ["--speed-limit", "1", "--speed-time", "60", "-C", "-"];
        let most = p.size.to_string();
        let mut said = curl(&[&still[..], &["--max-filesize", &most, "-o", &to.to_string_lossy(), &p.url]].concat());
        if said.is_err() && size() > 0 && size() < p.size {
            // One that does not know how to go on from the middle. If it was cut, it is
            // kept for the next time.
            if said.as_ref().is_err_and(|e| e.contains("(33)")) {
                let _ = std::fs::remove_file(&to);
                said = curl(&["--speed-limit", "1", "--speed-time", "60", "-o", &to.to_string_lossy(), &p.url]);
            }
        }
        said?;
        if !good() {
            let _ = std::fs::remove_file(&to);
            return Err(format!("{} is not as it was signed", p.name));
        }
        Ok(to)
    }
}

/// Whether @app has every file of @release as it was signed, and no other.
fn whole(release: &Release, app: &Path) -> Result<(), String> {
    let files = || release.parts.iter().flat_map(|p| &p.files);
    if let Some(f) = files().find(|f| !f.is_in(app)) {
        return Err(format!("{} is not as it was signed", f.path.display()));
    }
    let said: BTreeSet<&Path> = files().map(|f| f.path.as_path()).collect();
    let mut there = vec![];
    all(app, &mut there).map_err(|e| at(app, e))?;
    match there.iter().filter_map(|p| p.strip_prefix(app).ok()).find(|p| !said.contains(p)) {
        Some(p) => Err(format!("{} was not signed", p.display())),
        None => Ok(()),
    }
}

fn all(folder: &Path, to: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for f in std::fs::read_dir(folder)? {
        let f = f?;
        if f.file_type()?.is_dir() {
            all(&f.path(), to)?;
        } else {
            to.push(f.path());
        }
    }
    Ok(())
}

/// Each program of @app says its version: one that this computer refuses, for its
/// signature, its libraries or its own version of the system, is known before.
fn starts(app: &Path) -> Result<(), String> {
    let programs = app.join("Contents/MacOS");
    for p in std::fs::read_dir(&programs).map_err(|e| at(&programs, e))?.flatten() {
        let mut c = Command::new(p.path());
        c.arg("--version").env("KELVIN_OFFLINE", "1").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| at(&p.path(), e))?;
        let until = Instant::now() + ANSWERS;
        let how = loop {
            match child.try_wait() {
                Ok(Some(how)) => break how.to_string(),
                _ if Instant::now() > until => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break "it says nothing".into();
                }
                _ => std::thread::sleep(Duration::from_millis(30)),
            }
        };
        if how != "exit status: 0" {
            return Err(format!("{} does not start on this computer: {how}", p.file_name().to_string_lossy()));
        }
    }
    Ok(())
}

fn print(file: &Path) -> std::io::Result<String> {
    let (mut from, mut sum, mut some) = (File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
    loop {
        match from.read(&mut some)? {
            0 => return Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&some[..n]),
        }
    }
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut c = Command::new("curl");
    run(c.args(["-fsSL", "--connect-timeout", "30"]).args(args))
}

fn run(c: &mut Command) -> Result<Vec<u8>, String> {
    let done = c.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if done.status.success() {
        return Ok(done.stdout);
    }
    Err(String::from_utf8_lossy(&done.stderr).trim().to_string())
}

fn at(p: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", p.display())
}
