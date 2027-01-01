//! kode-emu for whoever makes an invention and wants to see that it works, an
//! AI above all: open a project, look at it, test it. It talks to a kode-emu
//! that is running (the app's, a terminal's), as its page does, so what is
//! tested is what the person sees; with none, it starts one. The console's
//! commands and the MCP server ([`crate::mcp`]) are both this.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Where this kode-emu is, for a terminal that does not find it by its name, and the examples that came with it.
fn here() -> String {
    let me = std::env::current_exe().map_or("kode-emu".into(), |p| p.display().to_string());
    let examples = crate::files::home().join("examples");
    let all: Vec<PathBuf> = ["servo-arm", "dimmer", "line-follower"].iter().map(|e| examples.join(e)).collect();
    let all: Vec<String> = all
        .iter()
        .filter(|e| e.is_dir())
        .filter_map(|e| Some(format!("`{}`", e.canonicalize().ok()?.display())))
        .collect();
    format!("\nThis one is `{me}`. Its examples: {}.\n", all.join(", "))
}

/// How to make an invention: the text, and the parts there are.
pub fn guide() -> String {
    let mut parts = String::new();
    for k in crate::parts::kinds() {
        let pins: Vec<&str> = k.pins.iter().map(|(n, _)| *n).collect();
        let inputs: Vec<String> = k
            .controls
            .iter()
            .filter_map(|c| match *c {
                crate::parts::Control::Hold(_, down, up) => Some(format!("`{down}`, `{up}`")),
                crate::parts::Control::Tap(_, input) => Some(format!("`{input}`")),
                crate::parts::Control::Set(q, _, min, max, ..) => Some(format!("`set:{q}=V` ({min} to {max})")),
                _ => None,
            })
            .collect();
        let inputs = if inputs.is_empty() { "none".into() } else { inputs.join(", ") };
        parts.push_str(&format!("| `{}` | {} | {} | {inputs} |\n", k.id, k.label, pins.join(", ")));
    }
    include_str!("../../../docs/MAKING.md")
        .replace("<!-- HERE -->\n", &here())
        .replace("<!-- PARTS -->\n", &parts)
        .replace("<!-- LIBRARY -->\n", &crate::library::rows())
        .replace("<!-- MINE -->\n", &crate::mine::rows(&crate::mine::folder()))
        .replace("<!-- DESIGNS -->\n", &crate::library::designs(&crate::files::home().join("library")))
}

// ---- talking to it -------------------------------------------------------------

/// An answer of kode-emu's page server: its status and its body.
fn ask(url: &str, method: &str, path: &str, body: &[u8], wait: Duration) -> Result<(u16, Vec<u8>), String> {
    let addr = crate::install::page_addr(url).ok_or_else(|| format!("{url} is not kode-emu's address"))?;
    let gone = |e: std::io::Error| format!("kode-emu at {url} does not answer: {e}");
    let mut s = std::net::TcpStream::connect(&addr).map_err(gone)?;
    s.set_read_timeout(Some(wait)).map_err(gone)?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|()| s.write_all(body)).map_err(gone)?;
    let mut raw = vec![];
    s.read_to_end(&mut raw).map_err(gone)?;
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("kode-emu's answer was cut short")?;
    let (status, _) = crate::install::http_reply(&raw[..end + 4]).ok_or("kode-emu's answer is not HTTP")?;
    Ok((status, raw.split_off(end + 4)))
}

/// [`ask`], for the JSON of a good answer, or what went wrong.
fn ask_json(url: &str, method: &str, path: &str, body: &Value, wait: Duration) -> Result<Value, String> {
    let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
    match ask(url, method, path, &body, wait)? {
        (200, b) => serde_json::from_slice(&b).map_err(|e| format!("kode-emu's answer is not JSON: {e}")),
        (404, _) => {
            Err(format!("the kode-emu at {url} is older than this one and cannot do it: close it and open this one"))
        }
        (status, b) => {
            let j: Value = serde_json::from_slice(&b).unwrap_or_default();
            Err(j["error"].as_str().map_or_else(|| format!("kode-emu said {status}"), str::to_string))
        }
    }
}

const SOON: Duration = Duration::from_secs(20);
/// The table's picture may need a browser opened first.
const PICTURE: Duration = Duration::from_secs(90);
/// The wires of a crowded table, on a slow computer.
const LAID: Duration = Duration::from_secs(30);
/// A test may last a day; its own limit ends it before.
const TEST: Duration = Duration::from_secs(90_000);

pub fn how(url: &str) -> Result<Value, String> {
    ask_json(url, "GET", "/api/how", &Value::Null, SOON)
}

fn picture(url: &str, path: &str) -> Result<Vec<u8>, String> {
    match ask(url, "GET", path, &[], PICTURE)? {
        (200, b) => Ok(b),
        (status, b) => {
            let j: Value = serde_json::from_slice(&b).unwrap_or_default();
            Err(j["error"].as_str().map_or_else(|| format!("kode-emu said {status}"), str::to_string))
        }
    }
}

/// Whether the page of @look, its figures, has wires to lay yet: until it has
/// loaded a table it says nothing of them.
fn laying(look: &Value) -> bool {
    let table = look["library"] != true && look["bodies"].as_object().is_some_and(|b| !b.is_empty());
    table && (look["wires"].is_null() || look["wires"]["laying"] == true)
}

/// Into @said, [`how`]'s, what only a page that draws the table knows: how
/// its wires go, and what it could not draw. Nothing, if there is no such page.
pub fn drawn(url: &str, said: &mut Value) {
    let Ok(look) = ask_json(url, "GET", "/api/look", &Value::Null, SOON) else { return };
    let wires = &look["wires"];
    if laying(&look) {
        said["wires"] = json!("still being laid: look again in a moment");
    } else if wires.is_object() {
        let inside = wires["ribbons"].as_object().into_iter().flatten();
        let inside: serde_json::Map<String, Value> = inside
            .filter(|(_, r)| r["inside"].as_f64().is_some_and(|n| n > 0.0))
            .map(|(id, r)| (id.clone(), r["inside"].clone()))
            .collect();
        said["wires"] = json!({"not_drawn": wires["not_drawn"], "crossed": wires["crossed"], "inside": inside});
    }
    said["errors"] = look["errors"].clone();
}

/// The Kode Dot's screen, a PNG.
pub fn screen(url: &str) -> Result<Vec<u8>, String> {
    picture(url, "/api/screen.png")
}

/// The 3D table, a JPEG, with its wires: a page that has just opened takes some seconds to lay them.
pub fn table(url: &str) -> Result<Vec<u8>, String> {
    let first = picture(url, "/api/picture.jpg")?;
    let laying = || ask_json(url, "GET", "/api/look", &Value::Null, SOON).is_ok_and(|l| self::laying(&l));
    let until = Instant::now() + LAID;
    if !laying() {
        return Ok(first);
    }
    while Instant::now() < until && laying() {
        std::thread::sleep(Duration::from_millis(300));
    }
    picture(url, "/api/picture.jpg")
}

/// A test played, to its end: its verdict.
pub fn test(url: &str, test: &Value) -> Result<Value, String> {
    ask_json(url, "POST", "/api/try", test, TEST)
}

/// An AI's `kode-emu mcp` says it is there this often, and is taken for gone after this long in silence.
pub const AI_SAYS: Duration = Duration::from_secs(3);
pub const AI_GONE: Duration = Duration::from_secs(8);

/// Tell the kode-emu that is running, if any, that @client is connected and what it @does.
pub fn i_am_here(client: &str, does: Option<&str>) {
    if let Some(n) = crate::install::running(None) {
        let said = json!({"from": std::process::id(), "client": client, "does": does});
        let _ = ask_json(&n.url, "POST", "/api/ai", &said, AI_SAYS);
    }
}

// ---- a kode-emu to talk to -------------------------------------------------------

/// What a kode-emu that was started says as it starts.
#[derive(Default)]
struct Said {
    url: Option<String>,
    notes: Vec<String>,
    last: VecDeque<String>,
    ended: bool,
}

/// The kode-emu an AI works with: the one that is running, or its own.
#[derive(Default)]
pub struct Desk {
    own: Option<(Child, Arc<Mutex<Said>>)>,
}

/// kode-emu says this once its Kode Dot is on, before its page's address.
const SERVED: &str = "the Kode Dot is at ";
/// How long one that is starting has: the first time it fetches kodeOS too.
const STARTS: Duration = Duration::from_secs(600);

/// What the app says when the kode-emu it carries has ended (app/src/main.rs).
const NOT_ON: &str = "the Kode Dot is not on";

/// The app that carries this kode-emu, in a Mac's bundle.
fn window_app() -> Option<PathBuf> {
    let app = std::env::current_exe().ok()?.canonicalize().ok()?.with_file_name("kode-emu-app");
    app.is_file().then_some(app)
}

impl Desk {
    /// Its address, if there is one.
    pub fn url(&mut self) -> Option<String> {
        if let Some((child, said)) = &mut self.own {
            if matches!(child.try_wait(), Ok(None)) {
                return said.lock().unwrap_or_else(PoisonError::into_inner).url.clone();
            }
            self.own = None;
        }
        crate::install::running(None).map(|n| n.url)
    }

    pub fn here(&mut self) -> Result<String, String> {
        self.url().ok_or_else(|| "no kode-emu is running: open a project first".into())
    }

    /// @path (a Kode project's folder, or an app's .bin) on the table: in the
    /// kode-emu that is running, if it takes another project; or in a new one,
    /// in the app's window if there is an app and @window. Back once the Kode
    /// Dot is on, or it cannot be; the app may still be starting.
    pub fn open(&mut self, path: &Path, window: bool) -> Result<Value, String> {
        let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        // What can be told to be wrong with it, before anything starts.
        crate::open::open(&path).map_err(|e| e.to_string())?;
        if let Some(url) = self.url() {
            if let Ok(open) = ask_json(&url, "GET", "/api/open", &Value::Null, SOON) {
                return self.open_there(&url, &path, &open["run"]);
            }
        }
        self.close();
        match window_app().filter(|_| window) {
            Some(app) => self.open_window(&app, &path),
            None => self.open_own(&path),
        }
    }

    /// Into the one at @url: it checks it, and starts again with it.
    fn open_there(&mut self, url: &str, path: &Path, before: &Value) -> Result<Value, String> {
        ask_json(url, "POST", "/api/open", &json!({ "path": path }), PICTURE)?;
        let until = Instant::now() + STARTS;
        // It is the same run for a moment yet, and then nobody for some more.
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            let Ok(open) = ask_json(url, "GET", "/api/open", &Value::Null, SOON) else { continue };
            if open["run"] != *before {
                let all = ["notes", "details"].iter().filter_map(|k| open[k].as_array()).flatten();
                let notes: Vec<String> = all.map(plain).collect();
                return Ok(json!({"url": url, "notes": notes}));
            }
        }
        Err("kode-emu did not come back with the project".into())
    }

    /// One of its own with no window, gone when this is.
    fn open_own(&mut self, path: &Path) -> Result<Value, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut c = Command::new(me);
        c.arg("run");
        if path.is_file() {
            c.arg("--app");
        }
        let mut child = c
            .arg(path)
            .args(["--port", "0", "--no-open", "--no-phone", "--until-eof", "--sd"])
            .arg(crate::emu::cache_dir().join("sd/agent.img")) // the person's own may be in use
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start kode-emu: {e}"))?;
        let said = Arc::new(Mutex::new(Said::default()));
        let (heard, err) = (said.clone(), child.stderr.take().expect("piped"));
        std::thread::spawn(move || follow(err, &heard));
        self.own = Some((child, said.clone()));
        let until = Instant::now() + STARTS;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let (url, notes, ended, last) = {
                let s = said.lock().unwrap_or_else(PoisonError::into_inner);
                (s.url.clone(), s.notes.clone(), s.ended, Vec::from(s.last.clone()).join("\n"))
            };
            if let Some(url) = url {
                // What draws its pictures takes a while to load: now, and not at the first look.
                let at = url.clone();
                std::thread::spawn(move || table(&at));
                return Ok(json!({"url": url, "notes": notes}));
            }
            if ended || Instant::now() > until {
                self.close();
                return Err(if last.is_empty() { "kode-emu did not start".into() } else { last });
            }
        }
    }

    /// The app, with its window: the person's from then on, whatever becomes of this.
    fn open_window(&mut self, app: &Path, path: &Path) -> Result<Value, String> {
        use std::os::unix::process::CommandExt;
        let before = crate::install::running(None);
        let mut child = Command::new(app)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| format!("could not open the app: {e}"))?;
        let said = Arc::new(Mutex::new(Said::default()));
        let (heard, err) = (said.clone(), child.stderr.take().expect("piped"));
        std::thread::spawn(move || follow(err, &heard));
        let until = Instant::now() + STARTS;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            if let Some(n) = crate::install::running(None).filter(|n| Some(n) != before.as_ref()) {
                let notes = said.lock().unwrap_or_else(PoisonError::into_inner).notes.clone();
                return Ok(json!({"url": n.url, "window": true, "notes": notes}));
            }
            // The app stays open to say what is wrong; what it carries has said it too.
            let s = said.lock().unwrap_or_else(PoisonError::into_inner);
            if s.ended || !matches!(child.try_wait(), Ok(None)) || s.last.iter().any(|l| l.starts_with(NOT_ON)) {
                return Err(Vec::from(s.last.clone()).join("\n"));
            }
        }
        Err("the app did not get the Kode Dot on".into())
    }

    /// Its own kode-emu stopped; the person's stays.
    pub fn close(&mut self) -> bool {
        let Some((mut child, _)) = self.own.take() else { return false };
        drop(child.stdin.take()); // it stops by itself when this closes
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if !matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        // SIGTERM, so that it takes its esp-emu along.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let _ = child.wait();
        true
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.close();
    }
}

/// A note of /api/open, its `{0}` filled in.
pub(crate) fn plain(note: &Value) -> String {
    if let Some(s) = note.as_str() {
        return s.into();
    }
    let with = note["with"].as_array().into_iter().flatten().enumerate();
    with.fold(note["text"].as_str().unwrap_or("").to_string(), |said, (n, w)| {
        said.replace(&format!("{{{n}}}"), w.as_str().unwrap_or(""))
    })
}

/// What it says on stderr, kept: its address, what it noted of the project
/// (the lines set in under their title), and the last of the rest.
fn follow(err: impl Read, said: &Mutex<Said>) {
    let keep = || said.lock().unwrap_or_else(PoisonError::into_inner);
    for line in BufReader::new(err).lines().map_while(Result::ok) {
        let mut s = keep();
        if let Some(url) = line.split(SERVED).nth(1).and_then(|r| r.split_whitespace().next()) {
            s.url = Some(url.into());
        } else if let Some(note) = line.strip_prefix("kode-emu:   ") {
            s.notes.push(note.into());
        }
        s.last.push_back(line.strip_prefix("kode-emu: ").unwrap_or(&line).to_string());
        if s.last.len() > 12 {
            s.last.pop_front();
        }
    }
    keep().ended = true;
}

// ---- the console's commands --------------------------------------------------------

fn say(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn running() -> Result<String, String> {
    crate::install::running(None)
        .map(|n| n.url)
        .ok_or_else(|| "no kode-emu is running: open the app, or `kode-emu run PROJECT`".into())
}

pub fn look_command(out: Option<&Path>) -> ExitCode {
    let looked = running().and_then(|url| {
        let mut said = how(&url)?;
        if let Some(dir) = out {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for (name, bytes) in [("screen.png", screen(&url)?), ("table.jpg", table(&url)?)] {
                std::fs::write(dir.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
            }
            drawn(&url, &mut said);
        }
        say(&said);
        Ok(())
    });
    match looked {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kode-emu: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What has happened: [`crate::journal`], of the one at @url.
pub fn log(url: &str, w: &crate::journal::Wanted) -> Result<Value, String> {
    let mut path = format!("/api/log?is={}", w.is.join(","));
    for (k, v) in [("since", w.since), ("last", w.last.map(|n| n as u64))] {
        path.push_str(&v.map_or(String::new(), |v| format!("&{k}={v}")));
    }
    ask_json(url, "GET", &path, &Value::Null, SOON)
}

/// Its events, a line each; with @follow, until it is stopped or kode-emu goes.
pub fn log_command(mut w: crate::journal::Wanted, follow: bool) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let mut first = true;
    loop {
        let said = match running() {
            Ok(url) => log(&url, &w),
            Err(_) if first && !follow => crate::journal::read_newest(&w),
            Err(e) => Err(e),
        };
        let said = match said {
            Ok(said) => said,
            Err(e) => {
                eprintln!("kode-emu: {e}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(file) = said["file"].as_str() {
            eprintln!("kode-emu: none is running; this is the last one's, {file}");
        }
        for e in said["events"].as_array().into_iter().flatten() {
            // Whoever read it has gone (`| head`).
            if writeln!(out, "{e}").and_then(|()| out.flush()).is_err() {
                return ExitCode::SUCCESS;
            }
        }
        if !follow {
            return ExitCode::SUCCESS;
        }
        (w.since, w.last, first) = (said["last"].as_u64(), Some(usize::MAX), false);
        std::thread::sleep(Duration::from_millis(300));
    }
}

pub fn test_command(file: &Path, on: bool) -> ExitCode {
    let verdict = running().and_then(|url| {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut t: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if on {
            t["on"] = json!(true);
        }
        test(&url, &t)
    });
    match verdict {
        Ok(v) => {
            say(&v);
            ExitCode::from(u8::from(v["ok"] != true))
        }
        Err(e) => {
            eprintln!("kode-emu: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_has_every_part_and_every_step() {
        let g = guide();
        for k in crate::parts::kinds() {
            assert!(g.contains(&format!("| `{}` |", k.id)), "{}", k.id);
        }
        for step in crate::review::step_kinds() {
            assert!(g.contains(&format!("{{\"{step}\"")), "{step}");
        }
    }

    #[test]
    fn the_guide_s_test_is_one() {
        let g = guide();
        let json = g.split("```json test\n").nth(1).unwrap().split("```").next().unwrap();
        crate::review::check_scenario(&serde_json::from_str(json).unwrap()).unwrap();
    }

    #[test]
    fn what_it_says_as_it_starts_is_kept() {
        let said = Mutex::new(Said::default());
        let text = "kode-emu: the Kode project x\nkode-emu:   led: LED, A on IO11\n\
                    kode-emu: the Kode Dot is at http://127.0.0.1:41/  (Ctrl-C to stop)\n";
        follow(text.as_bytes(), &said);
        let s = said.into_inner().unwrap();
        assert_eq!(s.url.as_deref(), Some("http://127.0.0.1:41/"));
        assert_eq!(s.notes, ["led: LED, A on IO11"]);
        assert!(s.ended);
    }
}
