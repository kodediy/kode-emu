//! Compiling in Kode's cloud, in the person's own Kode account, for whoever
//! has no ESP-IDF: `POST /projects/ID/builds` of api.kode.diy.
//!
//! Signing in is what `kode login` does (OAuth 2.0 with PKCE, RFC 7636 and
//! 8252): the person approves in their browser, which comes back to this
//! computer with a code that is worth nothing without the secret kept here,
//! and this Kode Emu gets a key of its own. It never touches another's.
//!
//! What goes up to be compiled is the app's folder and the project's
//! blueprint.json: no other file of the project leaves the computer, and nothing
//! else that the project has in the account changes. Its views and data are
//! apart (cloud/views.rs).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::open::{name, said, Said};

pub mod here;
mod kodes;
pub mod upload;
pub mod views;

/// How long the browser is waited for.
const APPROVAL: Duration = Duration::from_secs(10 * 60);
/// A build that is not over by then is given up here; the cloud's own limit is 15 minutes of compiling.
const LONGEST: Duration = Duration::from_secs(30 * 60);
/// How long the cloud may go without answering how a build goes.
const SILENCE: Duration = Duration::from_secs(5 * 60);
/// What the cloud takes of one file.
const MAX_FILE: u64 = 10 << 20;
/// The hashes one question may have.
const ASK: usize = 1000;

type Files = BTreeMap<String, PathBuf>;
type Manifest = BTreeMap<String, String>;

/// Why it did not compile.
#[derive(Debug)]
pub struct Failed {
    pub why: Said,
    /// The compiler's own errors: `file` as the project has it, `line`, `message`.
    pub errors: Vec<Value>,
    /// The end of what it said.
    pub log: String,
}

impl From<Said> for Failed {
    fn from(why: Said) -> Failed {
        Failed { why, errors: vec![], log: String::new() }
    }
}

impl Failed {
    pub fn json(&self) -> Value {
        json!({"error": self.why.to_string(), "said": self.why.json(), "errors": self.errors, "log": self.log})
    }
}

// ---- The account ----

/// Where the cloud is, and where this computer keeps its key to it.
#[derive(Clone)]
pub struct Cloud {
    api: String,
    apps: String,
    kept: PathBuf,
}

/// An answer: its status and its body.
struct Answer(u16, Vec<u8>);

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.1).unwrap_or(Value::Null)
    }
}

/// What is asked for: a method, a path, and a body in JSON.
type Asked<'a> = (&'a str, &'a str, Option<Value>);

impl Cloud {
    pub fn new() -> Cloud {
        let at = |name: &str, usual: &str| {
            std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or(usual.into()).trim_end_matches('/').to_string()
        };
        Cloud {
            api: at("KODE_API_URL", "https://api.kode.diy"),
            apps: at("KODE_APPS_URL", "https://app.kode.diy"),
            kept: crate::emu::home().join(".config/kode-emu/account.json"),
        }
    }

    fn account(&self) -> Option<Value> {
        let kept: Value = serde_json::from_slice(&std::fs::read(&self.kept).ok()?).ok()?;
        kept["key"].is_string().then_some(kept)
    }

    /// Who is signed in, for a page: never the key.
    pub fn who(&self) -> Option<Value> {
        let a = self.account()?;
        Some(json!({"name": a["name"], "username": a["username"]}))
    }

    /// Only the person may read it.
    fn keep(&self, account: &Value) -> std::io::Result<()> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = self.kept.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = self.kept.with_extension("new");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(account.to_string().as_bytes())?;
        std::fs::rename(new, &self.kept)
    }

    /// Out of the account: this computer's key is ended there, and forgotten here.
    pub fn leave(&self) -> Result<(), Said> {
        if let Some(key) = self.account().and_then(|a| a["key"].as_str().map(str::to_string)) {
            let Answer(status, _) = self.ask(Some(&key), ("DELETE", "/auth/key", None))?;
            // 401: it had ended already.
            if status != 204 && status != 401 {
                return Err(said!("Kode couldn't sign you out ({0}). Try again later", status));
            }
        }
        let _ = std::fs::remove_file(last_projects());
        match std::fs::remove_file(&self.kept) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(said!("{0} can't be deleted: {1}", self.kept.display(), e))
            }
            _ => Ok(()),
        }
    }

    // ---- Asking ----

    /// One request. The key goes in through curl's stdin: a command line is seen by all.
    fn ask(&self, key: Option<&str>, (method, path, body): Asked) -> Result<Answer, Said> {
        let mut c = format!(
            "url = {}\nrequest = {method}\nwrite-out = \"\\n%{{http_code}}\"\n",
            quoted(&format!("{}{path}", self.api))
        );
        // A question that a network going to sleep leaves with no answer is asked again: it is not held for long.
        c += &head(key, if method == "GET" && !path.ends_with("/artifact") { 20 } else { 300 });
        if let Some(body) = body {
            c += &format!("header = \"content-type: application/json\"\ndata-raw = {}\n", quoted(&body.to_string()));
        }
        answer(curl(&c)?)
    }

    /// The key of whoever is signed in.
    fn key(&self) -> Result<String, Failed> {
        self.account().and_then(|a| a["key"].as_str().map(str::to_string)).ok_or_else(signed_out)
    }

    /// The same as whoever is signed in, and what it answers when all is well.
    fn call(&self, what: Asked) -> Result<Answer, Failed> {
        self.call_or(what, refused)
    }

    /// The same, with its no in the words of @no.
    fn call_or(&self, what: Asked, no: fn(u16, &Value) -> Failed) -> Result<Answer, Failed> {
        let a = self.ask(Some(&self.key()?), what)?;
        if a.0 < 300 {
            return Ok(a);
        }
        if a.0 == 401 {
            // Ended from the account's page: there is nobody signed in any more.
            let _ = std::fs::remove_file(&self.kept);
        }
        Err(no(a.0, &a.json()))
    }

    fn get(&self, path: &str) -> Result<Value, Failed> {
        Ok(self.call(("GET", path, None))?.json())
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, Failed> {
        Ok(self.call(("POST", path, Some(body)))?.json())
    }

    /// The files @all, each under its hash, in one go.
    fn send(&self, project: &str, all: &[(&String, &PathBuf)]) -> Result<(), Failed> {
        let key = self.key()?;
        let each = all.iter().map(|(sha, path)| {
            format!(
                "url = {}\nrequest = PUT\noutput = /dev/null\nwrite-out = \"%{{http_code}}\\n\"\n{}header = \"content-type: application/octet-stream\"\ndata-binary = {}\n",
                quoted(&format!("{}/projects/{project}/blobs/{sha}", self.api)),
                head(Some(&key), 300),
                quoted(&format!("@{}", path.display())),
            )
        });
        let out = curl(&each.collect::<Vec<_>>().join("next\n"))?;
        let said = String::from_utf8_lossy(&out);
        match said.split_whitespace().filter_map(|s| s.parse::<u16>().ok()).find(|s| *s >= 300 || *s == 0) {
            // A file was written again as it went.
            Some(400) => Err(said!("The app changed while it was uploading. Compile it again").into()),
            Some(0) => Err(unreachable().into()),
            Some(status) => Err(refused(status, &Value::Null)),
            None => Ok(()),
        }
    }
}

/// @most seconds for all of it.
fn head(key: Option<&str>, most: u32) -> String {
    let key = key.map(|k| format!("header = {}\n", quoted(&format!("authorization: Bearer {k}"))));
    format!("silent\nconnect-timeout = 15\nmax-time = {most}\n{}", key.unwrap_or_default())
}

/// @s as curl's settings take it.
fn quoted(s: &str) -> String {
    let s = s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
    format!("\"{s}\"")
}

/// What came, whose last line is its status.
fn answer(mut out: Vec<u8>) -> Result<Answer, Said> {
    let end = out.iter().rposition(|b| *b == b'\n').ok_or_else(unreachable)?;
    let status = std::str::from_utf8(&out[end + 1..]).ok().and_then(|s| s.trim().parse().ok()).filter(|s| *s != 0);
    let status = status.ok_or_else(unreachable)?;
    out.truncate(end);
    Ok(Answer(status, out))
}

fn curl(settings: &str) -> Result<Vec<u8>, Said> {
    let out = start(settings)?.wait_with_output().map_err(|e| said!("curl didn't start: {0}", e))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(unreachable())
    }
}

/// curl, already going.
fn start(settings: &str) -> Result<std::process::Child, Said> {
    let mut c = Command::new("curl")
        // Nothing of the person's own settings for it.
        .args(["-q", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| said!("curl didn't start: {0}", e))?;
    if let Some(mut to) = c.stdin.take() {
        let _ = to.write_all(settings.as_bytes());
    }
    Ok(c)
}

pub fn unreachable() -> Said {
    said!("Can't reach Kode's cloud. Are you connected to the internet?")
}

fn signed_out() -> Failed {
    said!("Sign in to your Kode account").into()
}

/// Whether it may be otherwise in a moment: no line, or a cloud that is busy or down.
fn passing(e: &Failed) -> bool {
    [unreachable(), refused(429, &Value::Null).why, refused(500, &Value::Null).why].contains(&e.why)
}

/// @file, as the compiler said it, among the app's @own in @folder. The
/// cloud's path ends as the app's does; what is before may be cut anywhere
/// (`../..main/x.c`).
fn own_file<'a>(own: &'a Files, folder: &str, file: &str) -> Option<&'a str> {
    let file = file.trim_start_matches(['.', '/']);
    let is = |k: &&String| {
        let k = k.strip_prefix(folder).and_then(|k| k.strip_prefix('/')).unwrap_or(k);
        file.strip_suffix(k).is_some_and(|before| before.is_empty() || before.ends_with('/'))
    };
    own.keys().filter(is).max_by_key(|k| k.len()).map(String::as_str)
}

/// What the cloud says no with, in words.
fn refused(status: u16, body: &Value) -> Failed {
    let code = body["error"].as_str().unwrap_or("");
    match (status, code) {
        (401, _) => signed_out(),
        (_, "cloud_beta") => {
            said!("Compiling in the cloud is invite-only, and your account isn't on the list yet").into()
        }
        (_, "build_no_koins") => said!("Your Kode plan has no usage left to compile with").into(),
        (_, "build_in_flight") => said!("This app is already compiling. Wait a minute").into(),
        (_, "builder_busy") | (429, _) => said!("Kode's cloud is busy. Try again in a minute").into(),
        (_, "project_limit_reached") => {
            said!("Your Kode account has reached its project limit. Delete one you don't use").into()
        }
        (_, "firmware_invalid") => {
            let reasons = body["reasons"].as_array().into_iter().flatten().map(|r| {
                let (at, code) = (r["path"].as_str().unwrap_or(""), r["code"].as_str().unwrap_or(""));
                json!({"file": at, "line": 0, "message": r["detail"].as_str().map_or(code.into(), |d| format!("{code}: {d}"))})
            });
            Failed { errors: reasons.collect(), ..said!("Kode's cloud can't accept this app as it is").into() }
        }
        (500.., _) => said!("Kode's cloud can't compile right now. Try again later").into(),
        _ => said!("Kode's cloud refused it ({0})", if code.is_empty() { status.to_string() } else { code.into() })
            .into(),
    }
}

// ---- Signing in ----

/// What nobody can guess, in letters that an address takes.
fn secret() -> Result<String, Said> {
    let mut bytes = [0; 32];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    read.map_err(|e| said!("Couldn't create a secret for signing in: {0}", e))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// The name the person sees when approving it, and in their list of keys.
fn this_computer() -> String {
    let mut host = [0u8; 256];
    let is = unsafe { libc::gethostname(host.as_mut_ptr().cast(), host.len() - 1) } == 0;
    let host = String::from_utf8_lossy(&host[..host.iter().position(|b| *b == 0).unwrap_or(0)]).into_owned();
    let host: String = host.trim_end_matches(".local").chars().filter(|c| c.is_ascii_graphic()).collect();
    let all = if is && !host.is_empty() { format!("Kode Emu · {host}") } else { "Kode Emu".into() };
    all.chars().take(48).collect()
}

/// A sign-in that waits for the browser.
pub struct Entering {
    listener: TcpListener,
    verifier: String,
    state: String,
    back: String,
    client: String,
    /// What the browser has to open.
    pub url: String,
}

impl Cloud {
    pub fn enter(&self) -> Result<Entering, Said> {
        // Only this computer reaches it.
        let listener = TcpListener::bind("127.0.0.1:0").and_then(|l| l.set_nonblocking(true).map(|()| l));
        let listener = listener.map_err(|e| said!("The browser can't get back to Kode Emu: {0}", e))?;
        let port = listener.local_addr().map_err(|e| said!("The browser can't get back to Kode Emu: {0}", e))?.port();
        let (verifier, state, client) = (secret()?, secret()?, this_computer());
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let back = format!("http://127.0.0.1:{port}/callback");
        let url = format!(
            "{}/token/authorize?client={}&challenge={challenge}&redirect={}&state={state}",
            self.apps,
            encoded(&client),
            encoded(&back)
        );
        Ok(Entering { listener, verifier, state, back, client, url })
    }

    /// Until the person approves it in the browser, or @enough says to stop: None, stopped.
    pub fn entered(&self, e: &Entering, enough: impl Fn() -> bool) -> Result<Option<Value>, Said> {
        let until = Instant::now() + APPROVAL;
        let code = loop {
            if enough() {
                return Ok(None);
            }
            if Instant::now() > until {
                return Err(said!("It was never approved in the browser"));
            }
            match e.listener.accept() {
                Ok((mut s, _)) => match callback(&mut s, &e.state) {
                    Some(Ok(code)) => break code,
                    Some(Err(())) => return Err(said!("It wasn't approved in the browser")),
                    None => {}
                },
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let body = json!({"code": code, "verifier": e.verifier, "redirect": e.back});
        let a = self.ask(None, ("POST", "/auth/cli/exchange", Some(body)))?;
        let given = a.json();
        let Some(key) = given["key"].as_str().filter(|_| a.0 == 200) else {
            return Err(said!("The approval came too late. Sign in again"));
        };
        let user = self.ask(Some(key), ("GET", "/auth/key", None))?.json()["user"].clone();
        let called = user["displayName"].as_str().or(user["username"].as_str()).unwrap_or("Kode");
        let before = self.account();
        self.keep(&json!({"key": key, "name": called, "username": user["username"], "client": e.client}))
            .map_err(|e| said!("Your sign-in couldn't be saved: {0}", e))?;
        // This computer's own one of before, if it had one.
        if let Some(old) = before.as_ref().and_then(|b| b["key"].as_str()) {
            let _ = self.ask(Some(old), ("DELETE", "/auth/key", None));
        }
        Ok(self.who())
    }
}

/// What the browser came back with: a code, or a no. None, it is not this sign-in.
fn callback(s: &mut TcpStream, state: &str) -> Option<Result<String, ()>> {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let mut head = vec![];
    let mut some = [0; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
        match s.read(&mut some) {
            Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
            _ => break,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let asked = head.split_whitespace().nth(1).unwrap_or("");
    let query = asked.strip_prefix("/callback?").unwrap_or("");
    let has = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).map(str::to_string);
    if has("state").as_deref() != Some(state) {
        let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        return None;
    }
    // The api's codes are letters, digits, - and _.
    let code = has("code").filter(|c| c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    let says = crate::language::t(if code.is_some() {
        "You're in. Go back to Kode Emu."
    } else {
        "You're not signed in. You can close this page."
    });
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Kode Emu</title><body style=\"font:600 22px system-ui;background:#DED7CD;\
         color:#191919;display:grid;place-items:center;height:100vh;margin:0\"><p>{says}</p>"
    );
    let _ = write!(
        s,
        "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
        page.len()
    );
    Some(code.ok_or(()))
}

fn encoded(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---- Compiling ----

/// Where a build is: a word, and its place in the queue if it waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step(pub &'static str, pub Option<u64>);

impl Cloud {
    /// The project in @root's app compiled, where kode-emu finds it: `.kode/artifacts/firmware/APP/`.
    /// @app is its folder's name in `firmware/`; with none, its only one.
    pub fn build(&self, root: &Path, app: Option<&str>, step: impl Fn(Step)) -> Result<PathBuf, Failed> {
        // The examples inside the app: a file more in it, and the Mac does not open it again.
        if carried(root) {
            return Err(inside().into());
        }
        let app = which(root, app)?;
        let folder = format!("firmware/{app}");
        self.account().ok_or_else(signed_out)?;
        step(Step("sending", None));
        let files = files(root, &folder)?;
        let ours = hashed(&files)?;
        let (project, made) = self.project(root)?;
        let inside = format!("{folder}/");
        let revision = self.push(root, &project, made, &|k| k.starts_with(&inside), &files, ours)?;
        // The same app compiled already, or being compiled since before this was closed: that one, and nothing is spent.
        let builds = self.get(&format!("/projects/{project}/builds"))?;
        let same = |b: &&Value| {
            b["revisionId"] == revision.as_str() && b["path"] == folder.as_str() && b["status"] != "failed"
        };
        let mut b = match builds["builds"].as_array().into_iter().flatten().find(same) {
            Some(b) => b.clone(),
            None => {
                let asked = json!({"path": folder, "revision": revision});
                self.post(&format!("/projects/{project}/builds"), asked)?["build"].clone()
            }
        };
        let id = b["id"].as_str().ok_or_else(unreachable)?.to_string();
        let (from, mut heard) = (Instant::now(), Instant::now());
        loop {
            match b["status"].as_str().unwrap_or("") {
                "succeeded" => break,
                "failed" => return Err(self.why(root, &folder, &project, &id)),
                "queued" => step(Step("queued", b["position"].as_u64())),
                _ => step(Step("compiling", None)),
            }
            if from.elapsed() > LONGEST {
                return Err(said!("Kode's cloud is taking too long. Try again later").into());
            }
            std::thread::sleep(Duration::from_secs(if from.elapsed() < Duration::from_secs(60) { 1 } else { 4 }));
            // It is paid for: a line that is lost for a moment does not lose it.
            match self.get(&format!("/projects/{project}/builds/{id}")) {
                Ok(is) => (b, heard) = (is["build"].clone(), Instant::now()),
                Err(e) if heard.elapsed() < SILENCE && passing(&e) => {}
                Err(e) => return Err(e),
            }
        }
        let bin = self.call(("GET", &format!("/projects/{project}/builds/{id}/artifact"), None))?.1;
        if b["artifact"]["sha256"].as_str() != Some(&hex(&Sha256::digest(&bin))) {
            return Err(said!("The compiled app arrived incomplete. Compile it again").into());
        }
        keep(root, &app, &bin)
    }

    /// The projects the account has, for the person's list: never what is in them.
    pub fn projects(&self) -> Result<Vec<Value>, Failed> {
        let all = self.call_or(("GET", "/projects/mine", None), |status, body| match body["error"].as_str() {
            Some("cloud_beta") => said!("Kode's cloud is invite-only, and your account isn't on the list yet").into(),
            _ if status == 401 => signed_out(),
            _ => said!("Kode can't say which projects your account has right now. Try again later").into(),
        })?;
        let of = |p: &Value| json!({"id": p["id"], "title": p["label"].as_str().or(p["slug"].as_str()), "thumbnail": p["thumbnail"]});
        let all: Vec<Value> = all.json()["projects"].as_array().into_iter().flatten().map(of).collect();
        // For the next time their list is opened: it is there at once.
        let kept = json!({"of": self.who().map(|w| w["username"].clone()), "projects": all});
        let at = last_projects();
        let _ = at.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(at, kept.to_string());
        Ok(all)
    }

    /// The account's projects as they were the last time Kode said so, with nothing asked of it. None, if it never did.
    pub fn projects_before(&self) -> Option<Vec<Value>> {
        let kept = json_of(&last_projects());
        let of = self.who()?["username"].clone();
        (kept["of"] == of).then(|| kept["projects"].as_array().cloned()).flatten()
    }

    /// The month of the person's plan, in shares of it, for the window; or nothing if the account does not say it.
    /// Today it says it only to a browser: a key gets a 401 there, which does not mean that it was ended.
    pub fn plan(&self) -> Result<Option<Value>, Failed> {
        let a = self.ask(Some(&self.key()?), ("GET", "/usage/month", None))?;
        let mut m = a.json()["month"].take();
        let whole = m["usedPct"].is_number()
            && ["tier", "now", "from"].iter().all(|k| m[k].as_str().is_some_and(|s| !s.is_empty()))
            && m["parts"].as_object().is_some_and(|p| p.values().all(Value::is_number))
            && m["builds"]["count"].is_number()
            && m["builds"]["pct"].is_number();
        // What is not shown stays out: the titles of their chats, and which projects run.
        if let Some(m) = m.as_object_mut() {
            m.retain(|k, _| !["kody", "running", "days", "resets"].contains(&k.as_str()));
        }
        Ok((a.0 == 200 && whole).then_some(m))
    }

    /// The project's own in the account, and whether it was made now.
    fn project(&self, root: &Path) -> Result<(String, bool), Failed> {
        let mine = self.get("/projects/mine")?;
        let mine: Vec<&Value> = mine["projects"].as_array().into_iter().flatten().collect();
        // As the kode CLI leaves it; of another account, it is not among these.
        let linked = |file: &str| json_of(&root.join(file))["projectId"].as_str().map(str::to_string);
        let linked = [linked(".kode/head"), linked("blueprint.state.json")];
        if let Some(id) = linked.into_iter().flatten().find(|id| mine.iter().any(|p| p["id"] == id.as_str())) {
            return Ok((id, false));
        }
        let title =
            json_of(&root.join("hardware/parts.json"))["title"].as_str().map_or_else(|| name(root), str::to_string);
        let slug = slug(json_of(&root.join("blueprint.json"))["name"].as_str().unwrap_or(&name(root)));
        // One of the same name is another project, as far as is known: it is not written over.
        for n in 1..=50 {
            let slug = if n == 1 { slug.clone() } else { format!("{slug}-{n}") };
            if mine.iter().any(|p| p["slug"] == slug.as_str() && p["role"] == "owner") {
                continue;
            }
            let label: String = title.chars().take(60).collect();
            let made = self.post("/projects", json!({"slug": slug, "label": label}))?;
            let id = made["project"]["id"].as_str().ok_or_else(unreachable)?.to_string();
            // At once: if the rest fails, the next time it is this one.
            link(root, &id, None);
            return Ok((id, true));
        }
        Err(refused(409, &json!({"error": "project_limit_reached"})))
    }

    /// What is @own as @ours has it, on top of what the project has: the new revision.
    fn push(
        &self,
        root: &Path,
        project: &str,
        made: bool,
        own: &dyn Fn(&str) -> bool,
        files: &Files,
        ours: Manifest,
    ) -> Result<String, Failed> {
        let at = format!("/projects/{project}");
        let revision = |r: &str| -> Result<Option<Value>, Failed> {
            // With none yet, it is a 404: the project itself is there.
            let key = self.key()?;
            let a = self.ask(Some(&key), ("GET", &format!("{at}/revisions/{r}"), None))?;
            match a.0 {
                404 => Ok(None),
                s if s < 300 => Ok(Some(a.json()["revision"].clone())),
                s => Err(refused(s, &a.json())),
            }
        };
        let of = |v: &Value| serde_json::from_value::<Manifest>(v.clone()).unwrap_or_default();
        let app = |m: &Manifest| -> Manifest {
            m.iter().filter(|(k, _)| own(k)).map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        let here = json_of(&root.join(".kode/head"));
        let here = here["revision"].as_str().filter(|_| here["projectId"] == project);
        let head = if made { None } else { revision("head")? };
        let parent = head.as_ref().and_then(|h| h["id"].as_str());
        let mut all = head.as_ref().map(|h| of(&h["sources"])).unwrap_or_default();
        let theirs = app(&all);
        let mine = app(&ours);
        if theirs != mine && !theirs.is_empty() && here != parent {
            let base = here.map(&revision).transpose()?.flatten().map(|b| app(&of(&b["sources"])));
            if base.as_ref() != Some(&theirs) {
                return Err(said!(
                    "This project has changes in your Kode account that this folder doesn't have. Bring them here first"
                )
                .into());
            }
        }
        all.retain(|k, _| !theirs.contains_key(k));
        for (k, v) in &ours {
            // What the project says of itself there stays.
            if own(k) || !all.contains_key(k) {
                all.insert(k.clone(), v.clone());
            }
        }
        if let (Some(p), Some(h)) = (parent, &head) {
            if all == of(&h["sources"]) {
                return Ok(p.to_string());
            }
        }
        let by: BTreeMap<&String, &PathBuf> = ours.iter().map(|(at, sha)| (sha, &files[at])).collect();
        let shas: Vec<&&String> = by.keys().collect();
        for some in shas.chunks(ASK) {
            let missing = self.post(&format!("{at}/blobs/missing"), json!({"sha256": some}))?;
            let missing: Vec<_> =
                missing["missing"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let send: Vec<_> =
                by.iter().filter(|(sha, _)| missing.contains(&sha.as_str())).map(|(s, p)| (*s, *p)).collect();
            // 300 a minute, and 50 MB: what an app has is far below, but one with whole libraries inside may not be.
            for some in send.chunks(250) {
                if let Err(e) = self.send(project, some) {
                    if e.why != refused(429, &Value::Null).why {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_secs(61));
                    self.send(project, some)?;
                }
            }
        }
        let artifacts = head.as_ref().map_or(json!({}), |h| h["artifacts"].clone());
        let asked = json!({"parent": parent, "sources": all, "artifacts": artifacts, "message": "Kode Emu"});
        let new = self.post(&format!("{at}/revisions"), asked)?;
        let new = new["revision"]["id"].as_str().ok_or_else(unreachable)?.to_string();
        // The folder follows the project only if it was up to date with it: else what others added would seem deleted here.
        if parent.is_none() || here == parent {
            link(root, project, Some(&new));
        }
        Ok(new)
    }

    fn why(&self, root: &Path, folder: &str, project: &str, id: &str) -> Failed {
        let b = match self.get(&format!("/projects/{project}/builds/{id}")) {
            Ok(b) => b["build"].clone(),
            Err(e) => return e,
        };
        let why = match b["error"].as_str().unwrap_or("") {
            "compile_error" => said!("The app has an error"),
            "app_too_large" => said!("The app doesn't fit in the Kode Dot. It can be up to 4 MB"),
            "build_timeout" => said!("The app takes too long to compile"),
            "build_no_koins" => return refused(402, &b),
            e if e.starts_with("dependency_") => said!("A library the app needs couldn't be downloaded ({0})", e),
            e => said!("The app couldn't be compiled ({0})", e),
        };
        let own = files(root, folder).unwrap_or_default();
        let errors = b["errors"].as_array().into_iter().flatten().map(|e| {
            let file = e["file"].as_str().unwrap_or("");
            json!({"file": own_file(&own, folder, file).unwrap_or(file), "line": e["line"], "message": e["message"]})
        });
        let log = b["log"].as_str().unwrap_or("");
        let lines: Vec<&str> = log.trim_end().lines().collect();
        Failed { why, errors: errors.collect(), log: lines[lines.len().saturating_sub(40)..].join("\n") }
    }
}

/// The hash of each.
fn hashed(files: &Files) -> Result<Manifest, Said> {
    let of = |(at, path): (&String, &PathBuf)| {
        let bytes = std::fs::read(path).map_err(|e| said!("{0} cannot be read: {1}", at, e))?;
        Ok((at.clone(), hex(&Sha256::digest(bytes))))
    };
    files.iter().map(of).collect()
}

/// @bin, the project's @app compiled, where kode-emu finds it.
fn keep(root: &Path, app: &str, bin: &[u8]) -> Result<PathBuf, Failed> {
    let to = root.join(".kode/artifacts/firmware").join(app).join(format!("{app}.bin"));
    let write = || {
        std::fs::create_dir_all(to.parent()?).ok()?;
        let new = to.with_extension("new");
        std::fs::write(&new, bin).ok()?;
        std::fs::rename(new, &to).ok()
    };
    write().ok_or_else(|| said!("The compiled app couldn't be saved in {0}", name(root)))?;
    Ok(to)
}

/// Compiled where the person chose.
fn build(root: &Path, app: Option<&str>, step: impl Fn(Step)) -> Result<PathBuf, Failed> {
    match here::place() {
        Some(here::Place::Here) => here::build(root, app, step),
        None if crate::remember::compiles().is_some() => {
            Err(said!("You chose to compile on this computer, and ESP-IDF 6.1 isn't installed on it yet").into())
        }
        _ => Cloud::new().build(root, app, step),
    }
}

fn last_projects() -> PathBuf {
    crate::emu::kept("account-projects.json".as_ref())
}

/// The person's projects on this computer, the last opened first: `path`,
/// `title`, and the `project` of the account that it is, if it is one.
pub fn here_are() -> Vec<Value> {
    let mut all = crate::remember::all();
    all.retain(|r| r["path"].as_str().is_some_and(|p| Path::new(p).is_dir() && !carried(p.as_ref())));
    for r in &mut all {
        let head = json_of(&Path::new(r["path"].as_str().unwrap_or("")).join(".kode/head"));
        r["project"] = head["projectId"].clone();
    }
    all
}

fn link(root: &Path, project: &str, revision: Option<&str>) {
    let file = root.join(".kode/head");
    let _ = std::fs::create_dir_all(root.join(".kode"));
    let _ = std::fs::write(file, format!("{}\n", json!({"projectId": project, "revision": revision})));
}

fn json_of(file: &Path) -> Value {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A project's name as the account takes it: `[a-z0-9][a-z0-9._-]*`.
fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' })
        .collect();
    let s: String = s.trim_matches(|c: char| !c.is_ascii_alphanumeric()).chars().take(50).collect();
    if s.is_empty() {
        "kode-emu-project".into()
    } else {
        s
    }
}

/// The app to compile, of those in `firmware/`.
fn which(root: &Path, app: Option<&str>) -> Result<String, Said> {
    let all = std::fs::read_dir(root.join("firmware")).into_iter().flatten().flatten();
    let mut all: Vec<String> = all
        .filter(|e| e.path().join("CMakeLists.txt").is_file())
        .map(|e| e.file_name().to_string_lossy().into())
        .collect();
    all.sort();
    match app {
        Some(app) if all.iter().any(|a| a == app) => Ok(app.into()),
        None if all.len() == 1 => Ok(all.remove(0)),
        _ if all.is_empty() => Err(said!("{0} has no app: nothing in firmware/", name(root))),
        _ => Err(said!("It has several apps. Say which one: {0}", all.join(", "))),
    }
}

/// What is sent to be compiled: the app's files and the project's blueprint.json.
fn files(root: &Path, folder: &str) -> Result<Files, Said> {
    let mut out = under(root, folder)?;
    let about = root.join("blueprint.json");
    if !about.is_file() {
        // The cloud takes no project without one.
        let text = json!({"blueprint": 1, "name": slug(&name(root)), "description": "", "networks": []});
        std::fs::write(&about, format!("{text:#}\n"))
            .map_err(|e| said!("{0} cannot be read: {1}", "blueprint.json", e))?;
    }
    out.insert("blueprint.json".into(), about);
    Ok(out)
}

/// All in the project's @folder, "" for the whole of it, without what a build
/// makes and what may be secret, as the cloud's own rule says.
fn under(root: &Path, folder: &str) -> Result<Files, Said> {
    let mut out = Files::new();
    let mut folders = vec![folder.to_string()];
    while let Some(at) = folders.pop() {
        for e in std::fs::read_dir(root.join(&at)).into_iter().flatten().flatten() {
            let own = e.file_name().to_string_lossy().into_owned();
            let (path, low) = (if at.is_empty() { own.clone() } else { format!("{at}/{own}") }, own.to_lowercase());
            // A link may go out of the folder.
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if ![".kode", ".git", "node_modules", "build", "managed_components"].contains(&low.as_str()) {
                    folders.push(path);
                }
                continue;
            }
            let secret = low == ".envrc"
                || low.starts_with(".env") && (low.len() == 4 || low[4..].starts_with('.'))
                || low.ends_with(".env")
                || low.contains(".env.");
            let made = ["sdkconfig", "sdkconfig.old", "dependencies.lock", ".ds_store"].contains(&low.as_str())
                || low.ends_with(".bin")
                || path == "blueprint.state.json";
            if !kind.is_file() || secret || made {
                continue;
            }
            if e.metadata().is_ok_and(|m| m.len() > MAX_FILE) {
                return Err(said!("{0} is over 10 MB, too big for Kode's cloud", path));
            }
            out.insert(path, e.path());
        }
    }
    Ok(out)
}

// ---- The examples ----

fn inside() -> Said {
    said!("This project is inside Kode Emu. Copy its folder somewhere of yours and open that copy")
}

/// Whether @root came inside Kode Emu's app, where nothing may be written.
pub fn carried(root: &Path) -> bool {
    root.ancestors().any(|p| p.extension().is_some_and(|x| x == "app"))
}

/// The person's own copy of the project in @root, in the folder @to that they
/// chose: a folder of its name, or -2… if there is one already.
pub fn copy(root: &Path, to: &Path) -> Result<PathBuf, Said> {
    fn all(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let (e, kind) = e.and_then(|e| e.file_type().map(|k| (e, k)))?;
            let at = to.join(e.file_name());
            if kind.is_dir() {
                all(&e.path(), &at)?;
            } else if kind.is_file() {
                std::fs::copy(e.path(), at)?;
            }
        }
        Ok(())
    }
    if !to.is_absolute() || !to.is_dir() || carried(to) || to.starts_with(root) {
        return Err(said!("The copy can't be saved in {0}. Choose another folder", to.display()));
    }
    let name = name(root);
    let mut names = (1..).map(|n| to.join(if n == 1 { name.clone() } else { format!("{name}-{n}") }));
    let at = names.find(|p| p.symlink_metadata().is_err()).unwrap_or_else(|| to.join(&name));
    all(root, &at).map_err(|e| {
        // It was made just now, by this.
        let _ = std::fs::remove_dir_all(&at);
        said!("{0} cannot be written: {1}", at.display(), e)
    })?;
    // It is another project, whatever the first was linked to.
    let _ = std::fs::remove_file(at.join(".kode/head"));
    Ok(at)
}

// ---- For whoever is not at the window ----

/// @project's app compiled, for an AI or a terminal: what to do next, or why not, in one text.
pub fn compile(project: &Path, app: Option<&str>, step: impl Fn(Step)) -> Result<Value, String> {
    let project = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
    match build(&project, app, step) {
        Ok(bin) => Ok(json!({"ok": true, "app": bin, "next": "open the project again: it runs this one"})),
        Err(f) if f.errors.is_empty() && f.log.is_empty() => Err(f.why.to_string()),
        Err(f) => {
            let mut said = f.json();
            if let Some(all) = said.as_object_mut() {
                all.remove("said");
                all.insert("ok".into(), json!(false));
            }
            Err(said.to_string())
        }
    }
}

pub fn command(project: &Path, app: Option<&str>) -> i32 {
    let before = std::cell::RefCell::new(None);
    let step = |s: Step| {
        if before.borrow().as_ref() != Some(&s) {
            eprintln!("kode-emu: {}{}", s.0, s.1.map(|p| format!(" ({p} before it)")).unwrap_or_default());
            before.replace(Some(s));
        }
    };
    match compile(project, app, step) {
        Ok(said) => {
            println!("{}", said["app"].as_str().unwrap_or(""));
            0
        }
        Err(e) => {
            eprintln!("kode-emu: {e}");
            1
        }
    }
}

// ---- For the window ----

/// How it failed, and what: the `app`, or getting into the `account`.
fn about(what: &str, why: &Failed) -> Value {
    let mut j = why.json();
    j["of"] = json!(what);
    j
}

/// What is going on, for the page to say: one sign-in and one build at a time.
#[derive(Default)]
struct Now {
    entering: Option<String>,
    /// Each sign-in's number: one that was cancelled does not speak for the next.
    turn: u64,
    step: Option<(Step, Instant)>,
    /// How the last thing went wrong, until something else is asked for.
    failed: Option<Value>,
    /// The app going into a Kode, or the last that went: its `serial`, what it `does`, and `failed`.
    kode: Option<Value>,
    /// Whether a project's views are going up.
    publishing: bool,
    /// The project that is being uploaded whole, by its path.
    uploading: Option<PathBuf>,
}

impl Now {
    fn sending(&self) -> bool {
        self.kode.as_ref().is_some_and(|k| k["does"].is_string())
    }
}

#[derive(Clone, Default)]
pub struct Desk(Arc<Mutex<Now>>);

impl Desk {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether there is something to follow closely.
    pub fn busy(&self) -> bool {
        let n = self.now();
        n.step.is_some() || n.entering.is_some() || n.sending() || n.publishing || n.uploading.is_some()
    }

    pub fn json(&self) -> Value {
        let (who, compiles) = (Cloud::new().who(), here::json());
        let n = self.now();
        let step = n.step.as_ref().map(|(s, at)| json!({"does": s.0, "place": s.1, "seconds": at.elapsed().as_secs()}));
        json!({"account": who, "entering": n.entering, "build": step, "failed": n.failed, "kode": n.kode, "compiles": compiles,
            "publishing": n.publishing, "uploading": n.uploading, "views": if views::chosen() { "kode" } else { "here" }})
    }

    /// Start signing in: the address for the browser.
    pub fn enter(&self) -> Result<String, Said> {
        let cloud = Cloud::new();
        let e = cloud.enter()?;
        let (url, turn) = (e.url.clone(), {
            let mut n = self.now();
            n.turn += 1;
            n.failed = None;
            n.entering = Some(e.url.clone());
            n.turn
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let went = cloud.entered(&e, || me.now().turn != turn);
            let mut n = me.now();
            if n.turn == turn {
                n.entering = None;
                n.failed = went.err().map(|why| about("account", &why.into()));
            }
        });
        Ok(url)
    }

    /// What was compiled cannot be opened.
    pub fn failed(&self, why: Said) {
        self.now().failed = Some(about("app", &why.into()));
    }

    /// The page has said how it failed: once is enough.
    pub fn heard(&self) {
        self.now().failed = None;
    }

    pub fn cancel(&self) {
        let mut n = self.now();
        n.turn += 1;
        n.entering = None;
        n.failed = None;
    }

    /// The project in @root's views and data into the account. False: they are going already.
    pub fn publish(&self, root: PathBuf) -> bool {
        {
            let mut n = self.now();
            if n.publishing {
                return false;
            }
            (n.publishing, n.failed) = (true, None);
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let went = Cloud::new().publish(&root);
            let mut n = me.now();
            n.publishing = false;
            if let Err(why) = went {
                n.failed = Some(about("views", &why));
            }
        });
        true
    }

    /// The whole project in @root into the account. False: one is going already.
    pub fn upload(&self, root: PathBuf) -> bool {
        {
            let mut n = self.now();
            if n.uploading.is_some() {
                return false;
            }
            (n.uploading, n.failed) = (Some(root.clone()), None);
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let went = Cloud::new().upload(&root);
            let mut n = me.now();
            n.uploading = None;
            if let Err(why) = went {
                n.failed = Some(about("upload", &why));
            }
        });
        true
    }

    /// @app into the Kode @serial, by itself. False: one is going already.
    pub fn send(&self, serial: String, app: PathBuf, root: Option<PathBuf>) -> bool {
        {
            let mut n = self.now();
            if n.sending() {
                return false;
            }
            n.kode = Some(json!({"serial": serial, "does": "uploading"}));
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let went = Cloud::new().send_app(&serial, &app, root.as_deref(), |mut is| {
                is["serial"] = json!(serial);
                me.now().kode = Some(is);
            });
            me.now().kode = Some(json!({"serial": serial, "failed": went.err().map(|f| f.why.json())}));
        });
        true
    }

    /// Compile @root's @app; @done takes the app when it is there. False: one is being compiled already.
    pub fn build(&self, root: PathBuf, app: Option<String>, done: impl FnOnce(PathBuf) + Send + 'static) -> bool {
        {
            let mut n = self.now();
            if n.step.is_some() {
                return false;
            }
            n.failed = None;
            let first = if here::place() == Some(here::Place::Here) { "compiling" } else { "sending" };
            n.step = Some((Step(first, None), Instant::now()));
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let went = build(&root, app.as_deref(), |s| {
                let mut n = me.now();
                // Its seconds are of what it does now.
                match &mut n.step {
                    Some((was, _)) if was.0 == s.0 => *was = s,
                    step => *step = Some((s, Instant::now())),
                }
            });
            match went {
                Ok(bin) => {
                    me.now().step = Some((Step("opening", None), Instant::now()));
                    done(bin);
                }
                Err(why) => me.now().failed = Some(about("app", &why)),
            }
            me.now().step = None;
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_goes_up_without_what_is_made_or_secret() {
        let root = std::env::temp_dir().join(format!("kode-emu-cloud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in [
            "firmware/lamp/CMakeLists.txt",
            "firmware/lamp/main/lamp.c",
            "firmware/lamp/appdata/icon.png",
            "firmware/lamp/build/lamp.elf",
            "firmware/lamp/managed_components/x/x.c",
            "firmware/lamp/sdkconfig",
            "firmware/lamp/.env",
            "firmware/lamp/prod.env.local",
            "firmware/lamp/old.bin",
            "hardware/parts.json",
            "notes.txt",
        ] {
            let f = root.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        let sent: Vec<String> = files(&root, "firmware/lamp").unwrap().into_keys().collect();
        assert_eq!(
            sent,
            [
                "blueprint.json",
                "firmware/lamp/CMakeLists.txt",
                "firmware/lamp/appdata/icon.png",
                "firmware/lamp/main/lamp.c"
            ]
        );
        assert_eq!(which(&root, None).unwrap(), "lamp");
        assert!(which(&root, Some("other")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_errors_file_is_found_however_its_path_was_cut() {
        let own = ["main/arm.c", "main/more/arm.c", "main/farm.c", "CMakeLists.txt"];
        let own: Files = own.iter().map(|f| (format!("firmware/arm/{f}"), PathBuf::new())).collect();
        for (said, is) in [
            ("../..main/arm.c", "main/arm.c"),
            ("../../app/main/arm.c", "main/arm.c"),
            ("/work/src/firmware/arm/main/more/arm.c", "main/more/arm.c"),
            ("main/farm.c", "main/farm.c"),
        ] {
            assert_eq!(own_file(&own, "firmware/arm", said), Some(format!("firmware/arm/{is}").as_str()), "{said}");
        }
        assert_eq!(own_file(&own, "firmware/arm", "/opt/esp-idf/components/x/arm.c"), None);
    }

    #[test]
    fn an_example_is_copied_whole_and_over_nothing() {
        let at = std::env::temp_dir().join(format!("kode-emu-copy-{}", std::process::id()));
        let (root, mine) = (at.join("Kode Emu.app/examples/lamp"), at.join("mine"));
        for f in ["firmware/lamp/main/lamp.c", ".kode/artifacts/lamp.bin", ".kode/head"] {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), "x").unwrap();
        }
        std::fs::create_dir_all(mine.join("lamp")).unwrap();
        assert!(carried(&root) && !carried(&mine));
        let made = copy(&root, &mine).unwrap();
        assert_eq!(made, mine.join("lamp-2"));
        assert!(made.join("firmware/lamp/main/lamp.c").is_file() && made.join(".kode/artifacts/lamp.bin").is_file());
        assert!(!made.join(".kode/head").exists());
        assert_eq!(std::fs::read_dir(mine.join("lamp")).unwrap().count(), 0);
        assert!(copy(&root, &root).is_err() && copy(&root, Path::new("mine")).is_err());
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn names_are_as_the_cloud_and_curl_take_them() {
        assert_eq!(slug("Robot sigue líneas"), "robot-sigue-l-neas");
        assert_eq!(slug("  ¡¡ "), "kode-emu-project");
        assert_eq!(quoted("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(encoded("Kode Emu · x"), "Kode%20Emu%20%C2%B7%20x");
        assert!(this_computer().starts_with("Kode Emu") && this_computer().chars().count() <= 48);
    }
}
