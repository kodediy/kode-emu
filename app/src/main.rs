//! kode-emu as an app: a window, and in it the page that the kode-emu it
//! carries serves. The emulator, the physics and the page are the same as from
//! a terminal; this starts them, says how that goes, and stops them. What a
//! person picks or drops is told to the page as a path, and the page asks
//! kode-emu for it (ui/open.js).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod mac;
mod place;
mod uninstall;
mod update;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mac::t;
use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{
    AppHandle, DragDropEvent, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// What kode-emu says once the Kode Dot is on, before its page's address.
const SERVED: &str = "the Kode Dot is at ";
/// How long it has to stop by itself.
const STOP: Duration = Duration::from_secs(8);

/// The kode-emu that runs, and its page, once it is in the window.
#[derive(Default)]
struct Engine {
    child: Option<Child>,
    served: Option<tauri::Url>,
    /// Which one it is: what an earlier one says last is not heard.
    turn: u32,
}

struct State {
    engine: Mutex<Engine>,
    /// The page that waits for it, as the window opened with it.
    opening: tauri::Url,
}

fn engine_of(app: &AppHandle) -> std::sync::MutexGuard<'_, Engine> {
    app.state::<State>().inner().engine.lock().unwrap_or_else(|e| e.into_inner())
}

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
fn home(app: &AppHandle) -> PathBuf {
    app.path()
        .resource_dir()
        .ok()
        .filter(|d| d.join("ui").is_dir())
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/..")))
}

/// kode-emu with @what, a project's folder or an app's .bin.
fn spawn(app: &AppHandle, what: &Path) -> std::io::Result<Child> {
    let home = home(app);
    let mut c = Command::new(engine());
    c.arg("run");
    if what.is_file() {
        c.arg("--app");
    }
    c.arg(what)
        // The phone needs Python, which a Mac does not come with: no Bluetooth.
        .args(["--port", "0", "--no-open", "--no-phone", "--until-eof"]);
    c.env("KODE_EMU_HOME", home)
        // macOS's allocator keeps the large blocks let go for a minute otherwise: over 400 MB once a part is
        // sliced. It reads this only as a program starts.
        .env("MallocLargeCache", "0")
        // Its end is how it knows this app has gone, however it went.
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

/// Call `name(what)` in the page.
fn tell(w: &WebviewWindow, name: &str, what: impl Into<serde_json::Value>) {
    let _ = w.eval(format!("window.{name}?.({})", what.into()));
}

/// There is a newer Kode Emu: kept for the page, which may still be being laid, and said.
fn tell_update(w: &WebviewWindow, version: &str) {
    let version = serde_json::Value::from(version);
    let _ = w.eval(format!("window.newer = {version}; window.onnewer?.()"));
}

/// The Kode Dot with @what, instead of the one there is, from the page that waits.
fn start(w: &WebviewWindow, what: PathBuf) {
    let app = w.app_handle();
    let turn = {
        let mut e = engine_of(app);
        e.turn += 1;
        e.served = None;
        e.turn
    };
    if turn > 1 {
        let _ = w.navigate(app.state::<State>().opening.clone());
    }
    let w = w.clone();
    std::thread::spawn(move || {
        let app = w.app_handle();
        stop(app);
        match spawn(app, &what) {
            Ok(mut child) => {
                let said = child.stderr.take();
                {
                    let mut e = engine_of(app);
                    if e.turn != turn {
                        drop(e);
                        end(child); // something else was opened meanwhile
                        return;
                    }
                    e.child = Some(child);
                }
                if let Some(said) = said {
                    follow(&w, said, turn);
                }
            }
            Err(e) => failed(&w, &format!("{}: {e}", engine().display())),
        }
    });
}

/// What kode-emu says as it starts, in the window; its page, once it is there.
/// It starts again by itself when something else is opened, and the page with
/// it: only its end, while it is still the one that runs, is a failure.
fn follow(w: &WebviewWindow, said: impl std::io::Read, turn: u32) {
    let mut last: Vec<String> = vec![];
    for line in BufReader::new(said).lines().map_while(Result::ok) {
        eprintln!("{line}");
        let served = {
            let mut e = engine_of(w.app_handle());
            if e.turn != turn {
                continue;
            }
            match line.split(SERVED).nth(1).and_then(|r| r.split_whitespace().next()) {
                Some(url) if e.served.is_none() => {
                    e.served =
                        format!("{url}ui/").parse().ok().filter(|url: &tauri::Url| w.navigate(url.clone()).is_ok());
                    let served = e.served.is_some();
                    drop(e);
                    if served {
                        update::opened(w.app_handle());
                    }
                    continue;
                }
                _ => e.served.is_some(),
            }
        };
        if !served {
            tell(w, "said", line.as_str());
        }
        last.push(line);
        if last.len() > 12 {
            last.remove(0);
        }
    }
    let was_served = {
        let mut e = engine_of(w.app_handle());
        if e.turn != turn {
            return;
        }
        std::mem::take(&mut e.served)
    };
    if was_served.is_some() {
        let _ = w.navigate(w.state::<State>().opening.clone());
    }
    failed(w, &last.join("\n"));
}

fn failed(w: &WebviewWindow, why: &str) {
    update::failed(w.app_handle());
    // `kode-emu mcp`, which may have opened this window, waits for it (agent.rs).
    eprintln!("kode-emu: the Kode Dot is not on");
    // The opening page may not be there yet.
    std::thread::sleep(Duration::from_secs(1));
    // Beside kode-emu's own journals, for whoever has to find out.
    let logs = w.app_handle().path().home_dir().unwrap_or_default().join("Library/Logs/Kode Emu");
    if std::fs::create_dir_all(&logs).is_ok() {
        let _ = std::fs::write(logs.join("failed.txt"), why);
    }
    tell(w, "failed", why);
}

/// Open @path. With a page there, it asks kode-emu, which reads it before it
/// stops what runs, and says why it cannot; without one, from the start.
fn open(w: &WebviewWindow, path: PathBuf) {
    if engine_of(w.app_handle()).served.is_some() {
        tell(w, "openPath", path.to_string_lossy());
    } else {
        start(w, path);
    }
}

/// The Mac's own window to pick a file or a folder.
fn pick(w: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        let (w, app) = (w.clone(), w.app_handle().clone());
        let _ = app.run_on_main_thread(move || {
            let picked = rfd::AsyncFileDialog::new().add_filter("Kode", &["bin"]).set_parent(&w).pick_file_or_folder();
            tauri::async_runtime::spawn(async move {
                if let Some(p) = picked.await {
                    open(&w, p.path().to_path_buf());
                }
            });
        });
    }
    #[cfg(not(target_os = "macos"))]
    eprintln!("no window to pick from but on a Mac, for {}", w.label());
}

/// A folder the person picks, to the page's @then: "copyTo", where they want their copy of
/// an example, or "partsTo", where they have their own parts. It asks kode-emu for the rest.
fn pick_folder(w: &WebviewWindow, then: &'static str) {
    #[cfg(target_os = "macos")]
    {
        let (w, app) = (w.clone(), w.app_handle().clone());
        let _ = app.run_on_main_thread(move || {
            let picked = rfd::AsyncFileDialog::new().set_can_create_directories(true).set_parent(&w).pick_folder();
            tauri::async_runtime::spawn(async move {
                if let Some(p) = picked.await {
                    tell(&w, then, p.path().to_string_lossy());
                }
            });
        });
    }
    #[cfg(not(target_os = "macos"))]
    eprintln!("no window to pick from but on a Mac, for {then} in {}", w.label());
}

fn stop(app: &AppHandle) {
    let child = {
        let mut e = engine_of(app);
        e.served = None;
        e.child.take()
    };
    if let Some(child) = child {
        end(child);
    }
}

fn end(mut child: Child) {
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

/// The usual menu, with Open… first in its File, in the person's language.
fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    let open = MenuItem::with_id(app, "open", t("Open…"), true, Some("CmdOrCtrl+O"))?;
    let mut has_file = false;
    for item in menu.items()? {
        let MenuItemKind::Submenu(sub) = item else { continue };
        let file = sub.text()? == "File";
        for item in sub.items()? {
            if let MenuItemKind::Predefined(item) = item {
                let name = item.text()?.replace('&', "");
                if !name.is_empty() {
                    item.set_text(t(&name))?;
                }
            }
        }
        sub.set_text(t(&sub.text()?.replace('&', "")))?;
        if file {
            sub.prepend(&PredefinedMenuItem::separator(app)?)?;
            sub.prepend(&open)?;
            has_file = true;
        }
    }
    if !has_file {
        menu.prepend(&Submenu::with_items(app, t("File"), true, &[&open])?)?;
    }
    uninstall::item(app, &menu)?;
    Ok(menu)
}

/// The person chose another language in the page, and kode-emu has kept it:
/// the menus in it too, and the page again.
fn language_changed(w: &WebviewWindow) {
    mac::language_changed();
    let app = w.app_handle();
    if let Err(e) = menu(app).and_then(|m| app.set_menu(m)) {
        eprintln!("kode-emu-app: the menus stay as they were: {e}");
    }
    let _ = w.eval("location.reload()");
}

/// Whether the window may go to @url. With the table there, nowhere else: a
/// "back" from the keyboard or the mouse went to the page that waits, which
/// then waited for ever. An app's view is a page inside it, at another port of
/// this computer's (crates/kode-emu/src/room.rs), and is asked for here too.
fn may_go(served: Option<&tauri::Url>, url: &tauri::Url) -> bool {
    let view = url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.path().starts_with("/v/");
    view || served.is_none_or(|table| table.origin() == url.origin())
}

/// Where a `kode-emu://browse?url=…` leads: a web page, never a file nor another app.
fn goes_out(url: &tauri::Url) -> Option<tauri::Url> {
    let to: tauri::Url = url.query_pairs().find(|(k, _)| k == "url")?.1.parse().ok()?;
    matches!(to.scheme(), "http" | "https").then_some(to)
}

fn main() {
    // An update asks it before it takes this one's place.
    if std::env::args().nth(1).is_some_and(|a| a == "--version") {
        println!("kode-emu-app {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let app = tauri::Builder::default()
        .menu(menu)
        .on_menu_event(|app, e| {
            if e.id() == "uninstall" {
                uninstall::chosen(app);
            }
            if let (true, Some(w)) = (e.id() == "open", app.get_webview_window("table")) {
                pick(&w);
            }
        })
        .setup(|app| {
            if place::moved() || update::back(app.handle()) {
                std::process::exit(0);
            }
            app.manage(update::Updates::default());
            let h = app.handle().clone();
            let w = WebviewWindowBuilder::new(app, "table", WebviewUrl::App("index.html".into()))
                .title("Kode Emu")
                .inner_size(1280.0, 820.0)
                .min_inner_size(760.0, 520.0)
                .background_color(tauri::window::Color(0xDE, 0xD7, 0xCD, 0xFF))
                // A page's button to open something: a link of its own, that goes nowhere.
                .initialization_script(format!("window.inApp = true; window.words = {};", mac::words()))
                .on_navigation(move |url| {
                    if url.scheme() != "kode-emu" {
                        // The window asks once before there is a state.
                        let served = h.try_state::<State>().and_then(|_| engine_of(&h).served.clone());
                        return may_go(served.as_ref(), url);
                    }
                    match (url.host_str(), h.get_webview_window("table")) {
                        (Some("open"), Some(w)) => pick(&w),
                        (Some("copy"), Some(w)) => pick_folder(&w, "copyTo"),
                        (Some("parts"), Some(w)) => pick_folder(&w, "partsTo"),
                        // A link to somewhere else (ui/main.js): the window itself never leaves the table.
                        (Some("browse"), _) => {
                            if let Some(to) = goes_out(url) {
                                mac::browse(&to);
                            }
                        }
                        // Not in here: the page has not been told yet that it goes nowhere.
                        (Some("language"), Some(w)) => {
                            let app = h.clone();
                            let _ = app.run_on_main_thread(move || language_changed(&w));
                        }
                        // All is laid and nothing moves: what that left behind can go.
                        (Some("tidy"), Some(w)) => mac::tidy(&w),
                        // The page says what is open, to open it again.
                        (Some("update"), _) => {
                            update::now(
                                &h,
                                url.query_pairs()
                                    .find(|(k, _)| k == "open")
                                    .map(|(_, v)| v.into_owned())
                                    .filter(|v| !v.is_empty()),
                            );
                        }
                        _ => {}
                    }
                    false
                })
                // A page that comes when one is already waiting is told too.
                .on_page_load(|w, _| {
                    // What it had as the window was made may be of another language.
                    tell(&w, "speak", mac::words());
                    if let Some(version) = w.try_state::<update::Updates>().and_then(|u| u.version()) {
                        tell_update(&w, &version);
                    }
                })
                .build()?;
            app.manage(State { engine: Mutex::default(), opening: w.url()? });
            let dropped = w.clone();
            w.on_window_event(move |e| {
                let WindowEvent::DragDrop(e) = e else { return };
                match e {
                    DragDropEvent::Enter { .. } => tell(&dropped, "dropping", true),
                    DragDropEvent::Leave => tell(&dropped, "dropping", false),
                    DragDropEvent::Drop { paths, .. } => {
                        tell(&dropped, "dropping", false);
                        if let Some(p) = paths.first() {
                            open(&dropped, p.clone());
                        }
                    }
                    _ => {}
                }
            });
            let shown = w.clone();
            update::watch(app.handle(), move |version| tell_update(&shown, version));
            // Something given on the command line, or the example it comes with.
            let what = std::env::args_os().nth(1).map(PathBuf::from);
            start(&w, what.unwrap_or_else(|| home(app.handle()).join("examples/servo-arm")));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("a window");
    app.run(|app, e| {
        if let RunEvent::Exit = e {
            engine_of(app).turn += 1; // its end is no failure
            stop(app);
            update::finish(app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{goes_out, may_go};

    #[test]
    fn only_a_web_page_goes_to_the_browser() {
        let to = |s: &str| goes_out(&format!("kode-emu://browse?{s}").parse().unwrap()).map(String::from);
        assert_eq!(
            to("url=https%3A%2F%2Fapp.kode.diy%2Fusage%3Fa%3D1%26b").as_deref(),
            Some("https://app.kode.diy/usage?a=1&b")
        );
        assert_eq!(to("url=file%3A%2F%2F%2FApplications%2FCalculator.app"), None);
        assert_eq!(to("url=-a%20Calculator"), None);
        assert_eq!(to(""), None);
    }

    #[test]
    fn back_does_not_leave_the_table() {
        let url = |s: &str| s.parse::<tauri::Url>().unwrap();
        let table = url("http://127.0.0.1:5000/ui/");
        assert!(may_go(Some(&table), &table));
        assert!(!may_go(Some(&table), &url("tauri://localhost/index.html")));
        assert!(!may_go(Some(&table), &url("http://127.0.0.1:4000/ui/")), "the table of one that has gone");
        assert!(may_go(Some(&table), &url("http://127.0.0.1:41000/v/panel?1")), "an app's view");
        assert!(!may_go(Some(&table), &url("https://example.com/v/panel")));
        assert!(may_go(None, &url("tauri://localhost/index.html")));
        assert!(may_go(None, &table));
    }
}
