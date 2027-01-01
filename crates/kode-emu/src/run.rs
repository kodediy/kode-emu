//! `kode-emu run`: boot a built firmware and serve the Kode Dot to the browser.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{mpsc, watch};

use crate::bridge::{Bridge, Config};
use crate::emu::{self, Launch};
use crate::{install, sdcard, web};

pub struct Args {
    pub firmware: PathBuf,
    pub elf: Option<PathBuf>,
    pub port: u16,
    pub open: bool,
    pub forwards: Vec<(u16, u16)>,
    pub wifi: bool,
    pub phone: bool,
    /// Nothing out but DNS.
    pub restrict: bool,
    pub sd: PathBuf,
    pub sd_in: bool,
    pub exit_on_crash: bool,
    /// Its stdin is whoever started it: gone, it stops.
    pub until_eof: bool,
    /// What its servos move, a MuJoCo scene.
    pub table: Option<PathBuf>,
    /// What was opened, for a page.
    pub about: Option<serde_json::Value>,
    /// Its window is open already, from what ran before it.
    pub window_open: bool,
    pub save_state: bool,
    /// The project it runs, its bench and the kode-sdk to build it again with.
    pub project: Option<crate::project::Project>,
    pub j3: Vec<crate::parts::Plugged>,
    pub sdk: Option<PathBuf>,
    /// An app to install into the kodeOS it boots, once it runs (a project's).
    pub app: Option<PathBuf>,
}

/// `PORT` or `PORT:KODE_PORT`, for `--forward`.
pub fn parse_forward(text: &str) -> Result<(u16, u16), String> {
    let (host, guest) = text.split_once(':').unwrap_or((text, ""));
    let guest = if guest.is_empty() { host } else { guest };
    let bad = || format!("{text:?} is not PORT or PORT:KODE_PORT");
    let (h, g) = (host.parse::<u32>().map_err(|_| bad())?, guest.parse::<u32>().map_err(|_| bad())?);
    if !(1..65536).contains(&h) || !(1..65536).contains(&g) {
        return Err(format!("{text:?}: ports go from 1 to 65535"));
    }
    Ok((h as u16, g as u16))
}

/// The flash `run PROJECT --save-state` boots, and esp-emu writes back
/// into: flash.bin beside the build's out/ in the cache, not the build's
/// own merged image, which the next build makes again. Seeded from that
/// image when there is none yet, or when the build has changed since (its
/// SHA-1 is kept beside it, in flash.bin.sha1); kept otherwise, with what
/// was installed in it. In one simulator at a time: the lock that comes
/// with it is held for the run, as two would each write their flash back
/// over the other's (and seed it under the other's feet).
pub fn saved_flash(merged: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let work = merged.parent().and_then(Path::parent).unwrap_or(Path::new("."));
    kept_flash(merged, &for_good(work, "flash.bin"))
}

/// [`saved_flash`] for a project, which boots the official kodeOS with its
/// app installed: its own copy of @kodeos beside the app's build (never the
/// factory one in the cache, which every project starts from), seeded again
/// when kodeOS's release changes.
pub fn saved_kodeos(kodeos: &Path, app_merged: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let work = app_merged.parent().and_then(Path::parent).unwrap_or(Path::new("."));
    kept_flash(kodeos, &for_good(work, "kodeos-flash.bin"))
}

/// Where @flash of the build in @work is kept, with its stamp: by itself in
/// [`crate::emu::kept`], when the build is in the cache, and beside it if not.
fn for_good(work: &Path, flash: &str) -> PathBuf {
    match work.strip_prefix(crate::emu::cache_dir()) {
        Ok(of) => {
            crate::emu::kept(&of.join(format!("{flash}.sha1")));
            crate::emu::kept(&of.join(flash))
        }
        Err(_) => work.join(flash),
    }
}

/// @flash, seeded from @seed, with its lock held: see [`saved_flash`].
fn kept_flash(seed: &Path, flash: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    use sha1::{Digest, Sha1};
    use std::os::fd::AsRawFd;
    let flash = flash.to_path_buf();
    let with = |ext: &str| {
        let mut name = flash.file_name().unwrap_or_default().to_os_string();
        name.push(ext);
        flash.with_file_name(name)
    };
    if let Some(dir) = flash.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(with(".lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(std::io::Error::other(format!(
            "{} is in another simulator's hands (kode-emu run --save-state): stop that one first",
            flash.display()
        )));
    }
    let stamp = with(".sha1");
    let built: String = Sha1::digest(std::fs::read(seed)?).iter().map(|b| format!("{b:02x}")).collect();
    let seeded = std::fs::read_to_string(&stamp).ok();
    if !flash.exists() || seeded.as_deref().map(str::trim) != Some(built.as_str()) {
        let fresh = with(".new");
        std::fs::copy(seed, &fresh)?;
        std::fs::rename(&fresh, &flash)?;
        std::fs::write(&stamp, format!("{built}\n"))?;
    }
    Ok((flash, lock))
}

/// How long the window's page may be gone (a reload is well under it)
/// before the window counts as closed.
const WINDOW_GONE: std::time::Duration = std::time::Duration::from_secs(3);

/// The exit code: 0 when stopped (Ctrl-C, SIGTERM, SIGHUP), 2 when the
/// firmware crashed under `--exit-on-crash`, 1 when it could not start.
pub async fn run(a: Args) -> i32 {
    if !a.sd.exists() {
        eprintln!("kode-emu: making a card image at {} (32 GB, FAT32) ...", a.sd.display());
        if let Err(e) = sdcard::make_card(&a.sd) {
            eprintln!("kode-emu: {e}");
            return 1;
        }
    } else if a.sd == sdcard::default_path() {
        match sdcard::enlarge(&a.sd) {
            Ok(None) => {}
            Ok(Some(old)) => eprintln!(
                "kode-emu: the microSD card is now one of 32 GB, with the same files. The 1 GB one is kept in {}",
                old.display()
            ),
            Err(e) => eprintln!("kode-emu: the microSD card stays at 1 GB: {e}"),
        }
    }
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", a.port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("kode-emu: could not serve the page on 127.0.0.1:{}: {e}", a.port);
            return 1;
        }
    };
    // The port it got: --port 0 leaves the choice to the Mac.
    let port = listener.local_addr().map(|l| l.port()).unwrap_or(a.port);
    let bridge = Bridge::new(Config {
        launch: Launch {
            firmware: a.firmware.clone(),
            elf: a.elf.clone(),
            forwards: a.forwards.clone(),
            restrict: a.restrict,
            save_state: a.save_state,
            sd: None,
            board: None,
            outputs: vec![],
            sensed: Default::default(),
            i2c: false,
            serial: vec![],
            measured: Default::default(),
            wifi: a.wifi,
            phone: a.phone,
        },
        http_port: port,
        sd: Some(a.sd.clone()),
        sd_in: a.sd_in,
        project: a.project.clone(),
        sdk: a.sdk.clone(),
        j3: a.j3.clone(),
        table: a.table.clone(),
        about: a.about.clone().inspect(crate::remember::opened),
        app: a.app.clone(),
        journal: Arc::new(crate::journal::Journal::begin()),
    });
    // Not println!, which panics once the terminal's pipe is closed
    // (`kode-emu run | head`): those lines are lost there, and nowhere else.
    bridge.on_line(Box::new(|line| {
        let _ = writeln!(std::io::stdout().lock(), "{line}");
    }));
    let (state_tx, mut states) = mpsc::unbounded_channel();
    bridge.on_state(state_tx);

    if let Some(root) = a.about.as_ref().filter(|a| a["kind"] == "project").and_then(|a| a["path"].as_str()) {
        let weak = Arc::downgrade(&bridge);
        let wrong = Box::new(move |text: &str| {
            if let Some(b) = weak.upgrade() {
                b.note("view_error", serde_json::json!({"text": text}));
            }
        });
        match crate::room::Room::open(root.as_ref(), wrong).await {
            Ok(room) => {
                tokio::spawn(crate::room::guide(bridge.clone(), room.clone()));
                let _ = bridge.room.set(room);
            }
            Err(e) => eprintln!("kode-emu: no room for the app and its views: {e}"),
        }
    }
    let app = web::app(bridge.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let (eof_tx, mut eof) = watch::channel(false);
    if a.until_eof {
        read_until_eof(bridge.clone(), eof_tx);
    }
    let mut stop = stopped();
    let work = async {
        let started = tokio::select! {
            started = bridge.start() => started,
            // Not on yet, so its window is not open either.
            next = bridge.next() => return End::Next(next, a.window_open),
        };
        match started {
            // A project's app is installed by every boot (Bridge::boot).
            Ok(()) => serve(&bridge, &a, &mut states).await,
            Err(e) => {
                eprintln!("kode-emu: {e}");
                End::Code(1)
            }
        }
    };
    let end = tokio::select! {
        end = work => end,
        _ = stop.changed() => End::Code(0),
        _ = eof.wait_for(|e| *e), if a.until_eof => End::Code(0),
    };
    if matches!(end, End::Next(..)) {
        // Whoever asked for it is answered first.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    install::withdraw();
    server.abort();
    bridge.close().await;
    emu::stop_all().await;
    match end {
        End::Code(code) => code,
        End::Next(next, window_open) => instead(&a, port, &next, window_open),
    }
}

/// How a run ends: with an exit code, or in another one, and whether the
/// window is open by then.
enum End {
    Code(i32),
    Next(Arc<crate::open::Opened>, bool),
}

/// This same process, from the start and with @next: the page keeps its
/// address and whoever started it keeps its pipes. Returns only if it cannot.
fn instead(a: &Args, port: u16, next: &crate::open::Opened, window_open: bool) -> i32 {
    use std::os::unix::process::CommandExt;
    eprintln!("kode-emu: opening {}", next.title);
    let me = std::env::current_exe().unwrap_or_else(|_| "kode-emu".into());
    let mut c = std::process::Command::new(me);
    c.arg("run").args(next.args()).args(["--port", &port.to_string()]).arg("--sd").arg(&a.sd);
    let flags = [
        (!a.open || window_open, "--no-open"),
        (window_open, "--window-open"),
        (!a.wifi, "--no-wifi"),
        (!a.phone, "--no-phone"),
        (a.restrict, "--no-internet"),
        (!a.sd_in, "--no-sd"),
        (a.exit_on_crash, "--exit-on-crash"),
        (a.until_eof, "--until-eof"),
    ];
    c.args(flags.into_iter().filter(|(on, _)| *on).map(|(_, flag)| flag));
    for (h, g) in &a.forwards {
        c.args(["--forward", &format!("{h}:{g}")]);
    }
    c.envs(crate::memory::ours_again());
    eprintln!("kode-emu: could not start again: {}", c.exec());
    1
}

/// SIGTERM, SIGHUP (a closed terminal) and SIGINT (Ctrl-C), from the
/// start: each ends it the same way, the emulator stopped and the note taken
/// away, nothing left behind. `review` stops on them too.
pub fn stopped() -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    let kinds = [SignalKind::terminate(), SignalKind::hangup(), SignalKind::interrupt()];
    let mut signals: Vec<_> = kinds.into_iter().filter_map(|k| signal(k).ok()).collect();
    tokio::spawn(async move {
        let any = futures_util::future::select_all(signals.iter_mut().map(|s| Box::pin(s.recv())));
        any.await;
        let _ = tx.send(true);
    });
    rx
}

async fn serve(bridge: &Arc<Bridge>, a: &Args, states: &mut mpsc::UnboundedReceiver<(String, String)>) -> End {
    let url = format!("http://127.0.0.1:{}/", bridge.cfg.http_port);
    let serial = bridge.serial_path().unwrap_or_default();
    eprintln!("kode-emu: the Kode Dot is at {url}  (Ctrl-C to stop)");
    eprintln!("kode-emu: its console is the serial port {serial}  (kcli.py -p {serial} ...)");
    eprintln!("kode-emu: install an app in it from another terminal: kode-emu install path/to/the/app");
    if !a.wifi {
        eprintln!("kode-emu: no WiFi - its C5 never comes up");
    }
    if a.restrict {
        eprintln!("kode-emu: its network lets nothing out but DNS");
    }
    eprintln!("kode-emu: its microSD is {}{}", a.sd.display(), if a.sd_in { "" } else { " (out of the slot for now)" });
    for (h, g) in &a.forwards {
        eprintln!("kode-emu: 127.0.0.1:{h} on this Mac reaches the Kode Dot's port {g}");
    }
    if let Err(e) = install::announce(&serial, &url) {
        eprintln!("kode-emu: could not leave a note for kode-emu install: {e}");
    }
    // The window's browser: when it goes, the window was closed, and so is
    // the simulator.
    let mut window = if a.open { crate::window::open(&url) } else { None };
    let watched = window.is_some() || a.window_open;

    if !a.until_eof {
        read_terminal(bridge.clone());
    }

    // A browser that outlives its last window (Chrome on a Mac does) is told
    // closed by its page: gone, and not back within WINDOW_GONE.
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(250));
    let mut empty_since = None::<std::time::Instant>;
    loop {
        tokio::select! {
            next = bridge.next() => {
                // Let go of, not dropped: that would close it.
                std::mem::forget(window.take());
                return End::Next(next, watched);
            }
            _ = tick.tick(), if watched => {
                if bridge.page_count() > 0 || !bridge.ever_joined() {
                    empty_since = None;
                } else if empty_since.get_or_insert_with(std::time::Instant::now).elapsed() >= WINDOW_GONE {
                    eprintln!("kode-emu: its window was closed");
                    return End::Code(0);
                }
            }
            _ = async { window.as_mut().unwrap().wait().await }, if window.is_some() => {
                eprintln!("kode-emu: its window was closed");
                return End::Code(0);
            }
            Some((state, detail)) = states.recv() => {
                if state == "crashed" {
                    eprintln!("kode-emu: the firmware crashed - {}", detail.lines().next().unwrap_or(""));
                    if a.exit_on_crash {
                        return End::Code(2);
                    }
                }
            }
        }
    }
}

/// The terminal is the device's console too. A thread of its own: a read from
/// a terminal cannot be abandoned, and the process exits without waiting for it.
fn read_terminal(typed: Arc<Bridge>) {
    // Run in the background of a shell (`kode-emu run &`), a read from the
    // terminal would stop the whole process (SIGTTIN): ignored, the read
    // fails with EIO instead, and is tried again until the job is in front.
    unsafe { libc::signal(libc::SIGTTIN, libc::SIG_IGN) };
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        loop {
            line.clear();
            match stdin.lock().read_line(&mut line) {
                Ok(0) => break, // stdin closed: keep serving
                Ok(_) => typed.console_in(line.trim_end_matches(['\n', '\r'])),
                Err(e) if e.raw_os_error() == Some(libc::EIO) => {
                    std::thread::sleep(std::time::Duration::from_millis(500))
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
}

/// `--until-eof`: what comes on stdin goes to the console, and its end, the
/// app gone, however it went, is said on @end.
fn read_until_eof(typed: Arc<Bridge>, end: watch::Sender<bool>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            typed.console_in(&line);
        }
        let _ = end.send(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The saved flash once it is free: a child another test forks holds the
    /// lock's descriptor until its exec, so a moment is given it to let go.
    fn free_flash(merged: &Path) -> (PathBuf, std::fs::File) {
        (0..100)
            .find_map(|_| {
                saved_flash(merged).ok().or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    None
                })
            })
            .expect("the flash is free")
    }

    #[test]
    fn a_project_s_saved_flash_outlives_its_next_build_until_the_build_changes() {
        let work = std::env::temp_dir().join(format!("kode-emu-test-{}-flash", std::process::id()));
        let out = work.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let merged = out.join("merged-binary.bin");
        std::fs::write(&merged, b"build one").unwrap();

        let (flash, lock) = free_flash(&merged);
        drop(lock);
        assert_eq!(flash, work.join("flash.bin")); // beside the build, not in it
        assert_eq!(std::fs::read(&flash).unwrap(), b"build one"); // seeded from it
        std::fs::write(&flash, b"build one, an app installed").unwrap(); // esp-emu wrote it back

        std::fs::write(&merged, b"build one").unwrap(); // built again, the same
        assert_eq!(std::fs::read(free_flash(&merged).0).unwrap(), b"build one, an app installed");

        std::fs::write(&merged, b"build two").unwrap(); // the build changed: a new flash
        assert_eq!(std::fs::read(free_flash(&merged).0).unwrap(), b"build two");
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_saved_flash_is_in_one_simulator_at_a_time() {
        let work = std::env::temp_dir().join(format!("kode-emu-test-{}-flashlock", std::process::id()));
        let out = work.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let merged = out.join("merged-binary.bin");
        std::fs::write(&merged, b"build one").unwrap();
        let (flash, held) = saved_flash(&merged).unwrap();
        std::fs::write(&flash, b"build one, an app installed").unwrap();
        std::fs::write(&merged, b"build two").unwrap(); // rebuilt while the first still runs
        let e = saved_flash(&merged).unwrap_err().to_string();
        assert!(e.contains("flash.bin") && e.contains("--save-state"), "{e}");
        assert_eq!(std::fs::read(&flash).unwrap(), b"build one, an app installed"); // not seeded over
        drop(held);
        let again = free_flash(&merged); // free once the first lets go
        assert_eq!(std::fs::read(again.0).unwrap(), b"build two");
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_project_s_saved_kodeos_is_its_own_and_the_factory_one_is_never_written() {
        let work = std::env::temp_dir().join(format!("kode-emu-test-{}-kodeos", std::process::id()));
        let (out, factory) = (work.join("app/out"), work.join("kodeos/v1/flash.bin"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(factory.parent().unwrap()).unwrap();
        let merged = out.join("merged-binary.bin");
        std::fs::write(&merged, b"the app").unwrap();
        std::fs::write(&factory, b"kodeOS v1").unwrap();

        let (flash, lock) = saved_kodeos(&factory, &merged).unwrap();
        assert_eq!(flash, work.join("app/kodeos-flash.bin"), "beside the app's build");
        assert_eq!(std::fs::read(&flash).unwrap(), b"kodeOS v1");
        std::fs::write(&flash, b"kodeOS v1, the app installed").unwrap(); // esp-emu wrote it back
        assert!(saved_kodeos(&factory, &merged).is_err(), "one simulator at a time");
        drop(lock);
        assert_eq!(std::fs::read(&factory).unwrap(), b"kodeOS v1", "the factory one stays as it came");
        let kept = (0..100)
            .find_map(|_| {
                saved_kodeos(&factory, &merged).ok().or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    None
                })
            })
            .unwrap();
        assert_eq!(std::fs::read(&kept.0).unwrap(), b"kodeOS v1, the app installed", "kept");
        drop(kept);
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_forward_is_a_port_or_two() {
        assert_eq!(parse_forward("25565"), Ok((25565, 25565)));
        assert_eq!(parse_forward("8080:80"), Ok((8080, 80)));
        assert_eq!(parse_forward("80:"), Ok((80, 80)));
        assert!(parse_forward("x").unwrap_err().contains("PORT"));
        assert!(parse_forward("0").unwrap_err().contains("1 to 65535"));
        assert!(parse_forward("70000").unwrap_err().contains("1 to 65535"));
        assert!(parse_forward("80:x").is_err());
    }
}
