//! A program that kode-emu carries beside itself and gives work to: the CAD
//! ([`crate::design`]) and the one for boards ([`crate::pcb`]). Both answer over
//! the Model Context Protocol, on their stdin and stdout.

use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use base64::Engine as _;
use serde_json::{json, Value};

/// What a tool answered: a picture, or words.
pub struct Answer {
    pub said: Value,
    pub pictures: Vec<Vec<u8>>,
}

impl Answer {
    /// On a terminal, its last picture in @picture.
    pub fn print(&self, picture: &Path) -> Result<(), String> {
        match self.said.as_str() {
            Some(s) => println!("{s}"),
            None => println!("{:#}", self.said),
        }
        for p in &self.pictures {
            std::fs::write(picture, p).map_err(|e| format!("{}: {e}", picture.display()))?;
            eprintln!("kode-emu: a picture in {}", picture.display());
        }
        Ok(())
    }
}

/// One that is running. It ends as this is dropped.
pub struct Engine {
    child: Child,
    /// None once it is told to end.
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    asked: u64,
    /// What it is called in what is said of it.
    name: &'static str,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // As its stdin ends it leaves all tidy; one that is busy is not waited for.
        self.to = None;
        for _ in 0..100 {
            if !self.runs() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The program @name beside this one, or in @kept of the checkout. @var names another.
pub fn beside(var: &str, name: &str, kept: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(var) {
        return Some(p.into());
    }
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target").join(kept).join(name);
    [me.with_file_name(name), checkout].into_iter().find(|p| p.is_file())
}

impl Engine {
    pub fn start(run: &mut Command, name: &'static str) -> Result<Engine, String> {
        let mut child = run
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{name} did not start: {e}"))?;
        let to = child.stdin.take();
        let from = BufReader::new(child.stdout.take().expect("piped"));
        let mut engine = Engine { child, to, from, asked: 0, name };
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "kode-emu", "version": env!("CARGO_PKG_VERSION")}});
        engine.ask("initialize", &hello)?;
        engine.tell(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(engine)
    }

    pub fn runs(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn tell(&mut self, m: &Value) -> Result<(), String> {
        let to = self.to.as_mut().expect("until it is dropped");
        writeln!(to, "{m}").and_then(|()| to.flush()).map_err(|e| format!("{} has stopped: {e}", self.name))
    }

    fn ask(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        self.tell(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut line = String::new();
        loop {
            line.clear();
            match self.from.read_line(&mut line) {
                Ok(0) => return Err(format!("{} has stopped", self.name)),
                Err(e) => return Err(format!("{} has stopped: {e}", self.name)),
                Ok(_) => {}
            }
            // Its notices go by.
            let Ok(mut m) = serde_json::from_str::<Value>(&line) else { continue };
            if m["id"] != json!(id) || m["method"].is_string() {
                continue;
            }
            return match m["error"]["message"].as_str() {
                Some(e) => Err(e.into()),
                None => Ok(m["result"].take()),
            };
        }
    }

    /// One of its tools, by the name its own guides give it.
    pub fn tool(&mut self, tool: &str, args: &Value) -> Result<Answer, String> {
        let r = self.ask("tools/call", &json!({"name": tool, "arguments": args}))?;
        let content = r["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let words = || content.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        if r["isError"] == json!(true) {
            return Err(words());
        }
        let picture = |c: &Value| base64::engine::general_purpose::STANDARD.decode(c["data"].as_str()?).ok();
        let mut said = r["structuredContent"]["result"].clone();
        if let Some(notes) = r["structuredContent"].get("notes").filter(|_| said.is_object()) {
            said["notes"] = notes.clone();
        }
        if said.is_null() {
            said = json!(words());
        }
        Ok(Answer { said, pictures: content.iter().filter_map(picture).collect() })
    }
}
