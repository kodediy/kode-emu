//! kode-emu as an app: a window, and in it the page that the kode-emu it
//! carries serves. The emulator, the physics and the page are the same as from
//! a terminal; this starts them, says how that goes, and stops them.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// What kode-emu says once the Kode Dot is on, before its page's address.
const SERVED: &str = "the Kode Dot is at ";
/// How long it has to stop by itself.
const STOP: Duration = Duration::from_secs(8);

struct Engine(Mutex<Option<Child>>);

/// kode-emu itself: beside this program, in the app; in the checkout, its build.
fn engine() -> PathBuf {
    let here = std::env::current_exe().unwrap_or_default();
    let beside = here.with_file_name("kode-emu");
    if beside.is_file() {
        return beside;
    }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/release/kode-emu"))
}

/// The folder with ui/, web/, parts/ and the example.
fn home(app: &tauri::App) -> PathBuf {
    app.path()
        .resource_dir()
        .ok()
        .filter(|d| d.join("ui").is_dir())
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/..")))
}

/// The folder "kode-emu-looks" beside the app, for whoever makes one: how the
/// table goes on this Mac is kept there, and why it did not start.
fn looks() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let app = here.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?;
    Some(app.with_file_name("kode-emu-looks")).filter(|d| d.is_dir())
}

fn start(app: &tauri::App) -> std::io::Result<Child> {
    let home = home(app);
    // A project given on the command line, or the example it comes with.
    let project = std::env::args_os().nth(1).map_or_else(|| home.join("examples/servo-arm"), PathBuf::from);
    let mut c = Command::new(engine());
    c.arg("run")
        .arg(project)
        // The C5's firmware is built with ESP-IDF, which whoever opens an app
        // does not have: no WiFi and no Bluetooth until it comes built.
        .args(["--port", "0", "--no-open", "--no-wifi", "--until-eof"]);
    if let Some(dir) = looks() {
        let _ = std::fs::remove_file(dir.join("failed.txt"));
        c.arg("--looks").arg(dir);
    }
    c.env("KODE_EMU_HOME", home)
        // Its end is how it knows this app has gone, however it went.
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

/// Call `name(text)` in the opening page.
fn tell(w: &WebviewWindow, name: &str, text: &str) {
    let _ = w.eval(format!("window.{name}?.({})", serde_json::json!(text)));
}

/// What kode-emu says as it starts, in the window; its page, once it is there.
fn follow(w: WebviewWindow, said: impl std::io::Read) {
    let mut last: Vec<String> = vec![];
    let mut served = false;
    for line in BufReader::new(said).lines().map_while(Result::ok) {
        eprintln!("{line}");
        if served {
            continue;
        }
        if let Some(url) = line.split(SERVED).nth(1).and_then(|r| r.split_whitespace().next()) {
            if let Ok(url) = format!("{url}ui/").parse() {
                served = w.navigate(url).is_ok();
                continue;
            }
        }
        tell(&w, "said", &line);
        last.push(line);
        if last.len() > 12 {
            last.remove(0);
        }
    }
    if !served {
        eprintln!("kode-emu: the Kode Dot is not on");
        // Gone at once, it may be gone before the opening page is there.
        std::thread::sleep(Duration::from_secs(1));
        let why = last.join("\n");
        if let Some(dir) = looks() {
            let _ = std::fs::write(dir.join("failed.txt"), &why);
        }
        tell(&w, "failed", &why);
    }
}

fn stop(app: &tauri::AppHandle) {
    let Some(mut child) = app.state::<Engine>().0.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    drop(child.stdin.take());
    let until = Instant::now() + STOP;
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    // It takes its emulator with it on SIGTERM, not on SIGKILL.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
}

fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let w = WebviewWindowBuilder::new(app, "table", WebviewUrl::App("index.html".into()))
                .title("Kode Emu")
                .inner_size(1280.0, 820.0)
                .min_inner_size(760.0, 520.0)
                .background_color(tauri::window::Color(0xDE, 0xD7, 0xCD, 0xFF))
                // The page takes the files dropped on it.
                .disable_drag_drop_handler()
                .build()?;
            match start(app) {
                Ok(mut child) => {
                    let said = child.stderr.take();
                    app.manage(Engine(Mutex::new(Some(child))));
                    if let Some(said) = said {
                        std::thread::spawn(move || follow(w, said));
                    }
                }
                Err(e) => {
                    app.manage(Engine(Mutex::new(None)));
                    let said = format!("{}: {e}", engine().display());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(1)); // the page is there by then
                        tell(&w, "failed", &said);
                    });
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("a window");
    app.run(|app, e| {
        if let RunEvent::Exit = e {
            stop(app);
        }
    });
}
