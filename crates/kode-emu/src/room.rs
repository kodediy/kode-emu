//! The room of an app with views: what a Kode network is to it, on this
//! computer. The app joins it as it would join Kode's, a view opens in a
//! browser or in the window, and what one says the other hears. Nothing goes
//! out of here, and nobody needs an account.
//!
//! It has a port of its own, so that a view, which is a page that comes with
//! somebody's project, is another site for the browser and cannot ask Kode Emu
//! for anything. It gets there what Kode gives it, `window.KODE_NET`: messages
//! and the project's data as it begins. A project's functions, collections and
//! files are Kode's cloud, and the view is told so.

mod mqtt;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{self, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::bridge::Bridge;

/// This computer, for the Kode Dot (emu.rs has its network).
const FROM_THE_DOT: &str = "192.168.4.1";
const NET: &str = "net_kode_emu";
/// The Kode Dot's name in the room.
const DOT: &str = "kode_dot";

pub struct Room {
    root: PathBuf,
    port: u16,
    /// Where the app's MQTT goes: with no web around it.
    plain: u16,
    broker: Arc<mqtt::Broker>,
    /// What the app and the views say to come in, of this run.
    token: String,
    /// The Kode Dot's own key: the same every time, as it is kept in it.
    key: String,
    wrong: Box<dyn Fn(&str) + Send + Sync>,
}

impl Room {
    /// Open for the project in @root. @wrong is told what goes wrong in a view.
    pub async fn open(root: &Path, wrong: Box<dyn Fn(&str) + Send + Sync>) -> std::io::Result<Arc<Room>> {
        // The same port every time, if it is free: the Kode Dot remembers it.
        let http = match TcpListener::bind(("127.0.0.1", port_of(root))).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind(("127.0.0.1", 0)).await?,
        };
        let plain = TcpListener::bind(("127.0.0.1", 0)).await?;
        let token = random()?;
        let broker = mqtt::Broker::new(&token, NET);
        let ports = (http.local_addr()?.port(), plain.local_addr()?.port());
        let room =
            Arc::new(Room { root: root.into(), port: ports.0, plain: ports.1, broker, token, key: key()?, wrong });
        for (name, value) in blueprint(root)["data"]["seed"].as_object().into_iter().flatten() {
            room.broker.say(&format!("$data/{name}"), value.to_string(), true);
        }
        let web = Router::new()
            .route("/v/{name}", get(view))
            .route("/net.js", get(script))
            .route("/wrong", post(went_wrong))
            .route("/mqtt", get(upgrade))
            .route("/networks/join", post(join))
            .route("/net/{id}", get(about))
            .route("/projects/{id}/components/{component}/properties/{name}", get(property))
            .route("/projects/{id}/components/{component}/actions/{name}", post(action))
            .layer(axum::middleware::from_fn(from_here))
            .with_state(room.clone());
        tokio::spawn(async move { axum::serve(http, web).await });
        let broker = room.broker.clone();
        tokio::spawn(async move {
            while let Ok((line, _)) = plain.accept().await {
                tokio::spawn(device(broker.clone(), line));
            }
        });
        Ok(room)
    }

    /// For the page: the project's `views`, each with its address, whether the
    /// app is in the room (`app`), and whether the project has `more` than what
    /// is here: functions and the like, which only run in Kode.
    pub fn json(&self) -> Value {
        let is = blueprint(&self.root);
        let more = ["functions", "collections"].iter().any(|k| is[k].as_array().is_some_and(|a| !a.is_empty()));
        json!({"views": self.views(&is), "app": self.broker.names().iter().any(|n| n == DOT), "more": more})
    }

    /// As its site in Kode lists them.
    fn views(&self, blueprint: &Value) -> Vec<Value> {
        let all = views(blueprint).into_iter();
        // So that whoever shows it knows that it changed.
        let made = |file: &str| {
            let at = std::fs::metadata(self.root.join(file)).and_then(|m| m.modified()).ok()?;
            Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
        };
        let url = |name: &str| format!("http://127.0.0.1:{}/v/{name}", self.port);
        all.map(|v| json!({"name": v.name, "label": v.label, "visibility": "private", "url": url(&v.name), "made": made(&v.file)})).collect()
    }

    /// What the Kode Dot has to know to come here.
    fn known(&self) -> [(&'static str, String); 4] {
        let join = format!("http://{FROM_THE_DOT}:{}/networks/join", self.port);
        [("join_url", join), ("netid", NET.into()), ("name", DOT.into()), ("pat", self.key.clone())]
    }

    fn enters(headers: &HeaderMap, word: &str) -> bool {
        headers.get(header::AUTHORIZATION).is_some_and(|v| v.as_bytes() == format!("Bearer {word}").as_bytes())
    }
}

/// What a project's blueprint.json says; nothing, if it has none.
fn blueprint(root: &Path) -> Value {
    std::fs::read(root.join("blueprint.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

struct View {
    name: String,
    label: String,
    file: String,
}

/// Its views written by hand: one that has to be made first (`entry`) is not here.
fn views(blueprint: &Value) -> Vec<View> {
    let mut all: Vec<View> = vec![];
    for v in blueprint["views"].as_array().into_iter().flatten() {
        let Some(file) = v["file"].as_str() else { continue };
        let stem = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
        let name: String =
            v["name"].as_str().unwrap_or(&stem).chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        if all.iter().all(|o| o.name != name) {
            all.push(View { label: v["label"].as_str().unwrap_or(&name).into(), file: file.into(), name });
        }
    }
    all
}

pub fn has_views(root: &Path) -> bool {
    !views(&blueprint(root)).is_empty()
}

/// Out of what the system's own programs use.
fn port_of(root: &Path) -> u16 {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(root.to_string_lossy().as_bytes());
    41000 + u16::from_be_bytes([h[0], h[1]]) % 6000
}

fn random() -> std::io::Result<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

fn key() -> std::io::Result<String> {
    let at = crate::emu::kept("room".as_ref());
    if let Some(key) = std::fs::read_to_string(&at).ok().filter(|k| k.len() == 32) {
        return Ok(key);
    }
    let key = random()?;
    at.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(at, &key)?;
    Ok(key)
}

// ---- The Kode Dot, told where to go ----

/// The Kode Dot is told of the room as soon as it has a console, which is
/// before the app: it keeps it. An app that was already on only reads it as it
/// starts, so it is started again, and that is once.
pub async fn guide(bridge: Arc<Bridge>, room: Arc<Room>) {
    let mut lines = bridge.hear();
    let (mut on, mut again, mut told) = (String::new(), None::<String>, false);
    while let Some(line) = lines.recv().await {
        if let Some(p) = crate::review::project_in(&line) {
            on = p;
        }
        if !line.contains("kcli console up") || !has_views(&room.root) {
            continue;
        }
        let home = on == crate::review::KODEOS;
        if told && !home {
            continue;
        }
        let (mut new, mut kept) = (false, 0);
        for (key, value) in room.known() {
            let get = format!("nvs_get key=\"{key}\"");
            // Its line, and not what another command says meanwhile.
            let Some(is) = said(&bridge, &mut lines, &get, &format!(">|key=\"{key}\"")).await else { break };
            if is.contains(&format!("value=\"{value}\"")) {
                kept += 1;
                continue;
            }
            let set = format!("nvs_set key=\"{key}\" value=\"{value}\"");
            if said(&bridge, &mut lines, &set, ">ok").await.is_some() {
                (new, kept) = (true, kept + 1);
            }
        }
        told = kept == room.known().len();
        if home {
            // A restart leaves it here, and not in its app.
            if let Some(app) = again.take() {
                said(&bridge, &mut lines, &format!("app_run name=\"{app}\""), ">ok").await;
            }
        } else if new {
            bridge.line("[kode-emu] its room is on this computer: starting it again, to join it");
            bridge.console_in("restart");
            again = Some(on.clone());
        }
    }
}

/// What its console says to @this, a line that begins with @how. It does one
/// thing at a time, and joining the WiFi takes it seconds: it is asked again.
/// The emulated clock may be slow.
async fn said(bridge: &Bridge, lines: &mut UnboundedReceiver<String>, this: &str, how: &str) -> Option<String> {
    let it = async {
        loop {
            bridge.console_in(this);
            loop {
                let l = lines.recv().await?;
                if l.trim_start().starts_with(how) {
                    return Some(l);
                }
                if l.contains("msg=busy") {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), it).await.ok()?
}

// ---- The lines ----

async fn device(broker: Arc<mqtt::Broker>, line: TcpStream) {
    let _ = line.set_nodelay(true);
    let (mut from, mut to) = line.into_split();
    let (mut client, mut out) = broker.client();
    let mut b = [0u8; 4096];
    loop {
        let quiet = client.quiet.unwrap_or(Duration::from_secs(30));
        tokio::select! {
            n = tokio::time::timeout(quiet, from.read(&mut b)) => match n {
                Ok(Ok(n)) if n > 0 && client.take(&b[..n]).is_ok() => {}
                _ => break,
            },
            Some(p) = out.recv() => if to.write_all(&p).await.is_err() { break },
        }
    }
    // Why not, if it was not let in.
    while let Ok(p) = out.try_recv() {
        let _ = to.write_all(&p).await;
    }
}

async fn browser(broker: Arc<mqtt::Broker>, mut socket: WebSocket) {
    let (mut client, mut out) = broker.client();
    loop {
        let quiet = client.quiet.unwrap_or(Duration::from_secs(30));
        tokio::select! {
            m = tokio::time::timeout(quiet, socket.recv()) => match m {
                Ok(Some(Ok(Message::Binary(b)))) => if client.take(&b).is_err() { break },
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
                _ => break,
            },
            Some(p) = out.recv() => if socket.send(Message::Binary(p)).await.is_err() { break },
        }
    }
    while let Ok(p) = out.try_recv() {
        let _ = socket.send(Message::Binary(p)).await;
    }
}

// ---- What it answers ----

type In = State<Arc<Room>>;

/// Only by this computer's own names: a site whose name is made to lead here is not one of its pages.
async fn from_here(r: extract::Request, next: axum::middleware::Next) -> Response {
    let host = r.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if ["127.0.0.1", "localhost", FROM_THE_DOT].contains(&host.split(':').next().unwrap_or("")) {
        next.run(r).await
    } else {
        no(StatusCode::FORBIDDEN, "forbidden", "")
    }
}

fn no(status: StatusCode, error: &str, detail: &str) -> Response {
    (status, Json(json!({"error": error, "detail": detail}))).into_response()
}

async fn view(State(room): In, extract::Path(name): extract::Path<String>) -> Response {
    let is = blueprint(&room.root);
    let Some(v) = views(&is).into_iter().find(|v| v.name == name) else {
        return no(StatusCode::NOT_FOUND, "not_found", "the project has no such view");
    };
    let html = match crate::tree::read(&room.root, &v.file) {
        Ok((_, bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => return no(StatusCode::NOT_FOUND, "not_found", &format!("{} cannot be read", v.file)),
    };
    let views = room.views(&is);
    let title = is["name"].as_str().unwrap_or("project");
    let net = json!({
        "netId": NET, "wssUrl": format!("ws://127.0.0.1:{}/mqtt", room.port), "token": room.token,
        "viewer": {"id": "local", "displayName": null, "avatarUrl": null, "githubUsername": null, "role": "owner"},
        "lane": "u/local", "apiUrl": format!("http://127.0.0.1:{}", room.port),
        "project": {"id": "local", "slug": title, "name": title, "owner": {"handle": null, "displayName": null}},
        "view": views.iter().find(|o| o["name"] == json!(name)), "views": views,
    });
    let net = net.to_string().replace('<', "\\u003c");
    let html = without_doctype(&html);
    // As strict as Kode: what does not work there is seen here.
    let port = room.port;
    let may = format!(
        "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; worker-src blob:; \
         connect-src 'self' ws://127.0.0.1:{port}; form-action 'none'; base-uri 'none'"
    );
    let head = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
        (header::CONTENT_SECURITY_POLICY, may),
        (header::REFERRER_POLICY, "no-referrer".into()),
        (header::CACHE_CONTROL, "no-store".into()),
    ];
    (head, format!("<!doctype html><script>window.KODE_NET={net}</script><script src=\"/net.js\"></script>{html}"))
        .into_response()
}

/// Kode's own goes first, or the browser would take the page for one of the nineties.
fn without_doctype(html: &str) -> &str {
    let html = html.trim_start_matches('\u{feff}').trim_start();
    match html.get(..9) {
        Some(d) if d.eq_ignore_ascii_case("<!doctype") => html.split_once('>').map_or("", |(_, rest)| rest),
        _ => html,
    }
}

async fn script() -> Response {
    match std::fs::read_to_string(crate::web::web_dir().join("vendor/mqtt/mqtt.min.js")) {
        Ok(mqtt) => {
            let head = [(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")];
            (head, format!("{mqtt}\n{}", include_str!("room/net.js"))).into_response()
        }
        Err(e) => no(StatusCode::INTERNAL_SERVER_ERROR, "no_client", &e.to_string()),
    }
}

async fn went_wrong(State(room): In, text: String) -> StatusCode {
    (room.wrong)(&text.chars().take(500).collect::<String>());
    StatusCode::NO_CONTENT
}

async fn upgrade(State(room): In, upgrade: WebSocketUpgrade) -> Response {
    upgrade.protocols(["mqtt"]).on_upgrade(move |socket| browser(room.broker.clone(), socket))
}

/// The app's way in, as Kode's: with the key that the Kode Dot has.
async fn join(State(room): In, headers: HeaderMap, body: Bytes) -> Response {
    if !Room::enters(&headers, &room.key) {
        return no(StatusCode::UNAUTHORIZED, "unauthorized", "");
    }
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    if asked["netId"].as_str().is_some_and(|id| id != NET) {
        return no(StatusCode::NOT_FOUND, "not_found", "");
    }
    Json(json!({
        "netId": NET, "role": "member", "token": room.token,
        "brokerUrl": format!("mqtt://{FROM_THE_DOT}:{}", room.plain), "wssUrl": format!("ws://{FROM_THE_DOT}:{}/mqtt", room.port),
    }))
    .into_response()
}

async fn about(State(room): In, headers: HeaderMap, extract::Path(id): extract::Path<String>) -> Response {
    if !Room::enters(&headers, &room.token) {
        return no(StatusCode::UNAUTHORIZED, "invalid_net_token", "");
    }
    if id != NET {
        return no(StatusCode::NOT_FOUND, "not_found", "");
    }
    Json(json!({"netId": NET, "label": blueprint(&room.root)["name"], "projectId": "local"})).into_response()
}

type Part = extract::Path<(String, String, String)>;

/// A component's property that is one of the project's data, as it is now.
async fn property(State(room): In, headers: HeaderMap, extract::Path((_, component, name)): Part) -> Response {
    if !Room::enters(&headers, &room.token) {
        return no(StatusCode::UNAUTHORIZED, "invalid_net_token", "");
    }
    let is = blueprint(&room.root);
    let made = is["components"].as_array().into_iter().flatten().find(|c| c["name"] == json!(component));
    let read =
        |f: &str| crate::tree::read(&room.root, f).ok().and_then(|(_, b)| serde_json::from_slice::<Value>(&b).ok());
    let source = made.and_then(|c| read(c["file"].as_str()?)).map(|c| c["properties"][&name]["source"].clone());
    match source {
        Some(s) if s["data"].is_string() => {
            let kept = room.broker.kept(&format!("$data/{}", s["data"].as_str().unwrap_or("")));
            Json(json!({"value": kept.and_then(|b| serde_json::from_slice::<Value>(&b).ok())})).into_response()
        }
        Some(s) if s["collection"].is_string() => {
            no(StatusCode::NOT_IMPLEMENTED, "no_api", "a project's collections are in Kode's cloud")
        }
        _ => no(StatusCode::NOT_FOUND, "not_found", ""),
    }
}

async fn action() -> Response {
    no(StatusCode::NOT_IMPLEMENTED, "no_api", "a project's actions run in Kode's cloud")
}
