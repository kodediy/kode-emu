//! The room of an app with views: what a Kode network is to it, on this
//! computer. The app joins it as it would join Kode's, a view opens in a
//! browser or in the window, and what one says the other hears. Nothing goes
//! out of here, and nobody needs an account.
//!
//! For whoever wants it, and published the project (cloud/views.rs), the room
//! is the one it has in Kode. The app and the views here come into that one
//! instead, with what they would have there: a phone and a real Kode Dot are in
//! it too. They still come through here first, so that the account's key stays
//! in this program and is never in the Kode Dot nor in a page.
//!
//! It has a port of its own, so that a view, which is a page that comes with
//! somebody's project, is another site for the browser and cannot ask Kode Emu
//! for anything. It gets there what Kode gives it, `window.KODE_NET`: messages
//! and the project's data as it begins. A project's functions, collections and
//! files are Kode's cloud, and the view is told so.

mod mqtt;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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
use crate::cloud::views::{there, Way};
use crate::cloud::Cloud;
use crate::open::Said;

/// This computer, for the Kode Dot (emu.rs has its network).
const FROM_THE_DOT: &str = "192.168.4.1";
const NET: &str = "net_kode_emu";
/// The Kode Dot's name in the room.
const DOT: &str = "kode_dot";
/// And in Kode's, where the person's own may be too: two of one name throw each other out.
const DOT_THERE: &str = "kode_emu";
/// A way into Kode's is worth 24 hours: another one is asked for well before.
const WORTH: Duration = Duration::from_secs(20 * 3600);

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
    /// The way into its room in Kode, and since when.
    way: tokio::sync::Mutex<Option<(Way, Instant)>>,
    /// The room in Kode that the app asked to come into.
    came: Mutex<String>,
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
        let (way, came) = Default::default();
        let (port, plain_port, key) = (ports.0, ports.1, key()?);
        let room = Arc::new(Room { root: root.into(), port, plain: plain_port, broker, token, key, wrong, way, came });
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
            .route("/token", get(renew))
            .fallback(nothing)
            .layer(axum::middleware::from_fn_with_state(room.clone(), pass))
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
    /// is here: functions and the like, which only run in Kode. `kode`, for who
    /// wants it there: "in", or "changed" since, or "out" of it until the
    /// person publishes it. Those in Kode have their address there too, `out`.
    pub fn json(&self) -> Value {
        let is = blueprint(&self.root);
        let there = there(&self.root);
        let more = ["functions", "collections"].iter().any(|k| is[k].as_array().is_some_and(|a| !a.is_empty()));
        let app = match &there {
            Some(t) => *self.came.lock().unwrap_or_else(PoisonError::into_inner) == t.net,
            None => self.broker.names().iter().any(|n| n == DOT),
        };
        let kode = match &there {
            Some(t) if t.changed(&self.root) => json!("changed"),
            Some(_) => json!("in"),
            None if crate::cloud::views::chosen() => json!("out"),
            None => Value::Null,
        };
        let mut views = self.views(&is);
        for v in &mut views {
            v["out"] = json!(there.as_ref().and_then(|t| t.view(v["name"].as_str()?)));
        }
        json!({"views": views, "app": app, "more": more && there.is_none(), "kode": kode})
    }

    /// Which room it is: this computer's, or the project's in Kode.
    fn net(&self) -> String {
        there(&self.root).map_or(NET.into(), |t| t.net)
    }

    /// The way into the project's room in Kode, as fresh as @most; None, it is not there.
    async fn way(&self, most: Duration) -> Result<Option<Way>, Said> {
        let Some(there) = there(&self.root) else { return Ok(None) };
        let mut kept = self.way.lock().await;
        if let Some((way, since)) = kept.as_ref() {
            if way.there == there && since.elapsed() < most {
                return Ok(Some(way.clone()));
            }
        }
        let asked = tokio::task::spawn_blocking(move || Cloud::new().way(there)).await;
        let way = asked.map_err(|_| crate::cloud::unreachable())?.map_err(|f| f.why)?;
        *kept = Some((way.clone(), Instant::now()));
        Ok(Some(way))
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
        let net = self.net();
        let name = if net == NET { DOT } else { DOT_THERE };
        [("join_url", join), ("netid", net), ("name", name.into()), ("pat", self.key.clone())]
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

/// The name of each of the project's views here, and its file.
pub fn names(root: &Path) -> Vec<(String, String)> {
    views(&blueprint(root)).into_iter().map(|v| (v.name, v.file)).collect()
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
/// starts, so it is started again, and that is once. And once more when its
/// room is another, because the person published it or no longer wants it there.
pub async fn guide(bridge: Arc<Bridge>, room: Arc<Room>) {
    let mut lines = bridge.hear();
    let (mut on, mut again, mut told, mut net) = (String::new(), None::<String>, false, room.net());
    let mut look = tokio::time::interval(Duration::from_secs(2));
    loop {
        let line = tokio::select! {
            line = lines.recv() => match line { Some(line) => line, None => break },
            _ = look.tick() => {
                let is = room.net();
                if is != net {
                    net = is;
                    if std::mem::take(&mut told) {
                        bridge.line("[kode-emu] its room is another now: starting it again, to join it");
                        let bridge = bridge.clone();
                        // Not from here, where its lines are heard.
                        tokio::spawn(async move { bridge.again().await });
                    }
                }
                continue;
            }
        };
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
        let known = room.known();
        net.clone_from(&known[1].1);
        for (key, value) in &known {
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
        told = kept == known.len();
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
    let way = match room.way(WORTH).await {
        Ok(way) => way,
        Err(why) => return sorry(&why),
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
    let mut net = net;
    let mut lines = format!("ws://127.0.0.1:{}", room.port);
    if let Some(w) = &way {
        // As Kode gives it, but for what is asked of the cloud: by way of here.
        let who = Cloud::new().who().unwrap_or_default();
        net["netId"] = json!(w.there.net);
        net["wssUrl"] = json!(w.wss);
        net["token"] = json!(w.token);
        net["tokenUrl"] = json!("/token");
        net["lane"] = json!(w.lane);
        net["viewer"]["displayName"] = who["name"].clone();
        net["viewer"]["role"] = json!(w.role);
        net["project"]["id"] = json!(w.there.project);
        lines = origin_of(&w.wss).into();
    }
    let net = net.to_string().replace('<', "\\u003c");
    let html = without_doctype(&html);
    // As strict as Kode: what does not work there is seen here.
    let may = format!(
        "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; worker-src blob:; \
         connect-src 'self' {lines}; form-action 'none'; base-uri 'none'"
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

/// @url without its path.
fn origin_of(url: &str) -> &str {
    let from = url.find("://").map_or(0, |i| i + 3);
    url[from..].find('/').map_or(url, |to| &url[..from + to])
}

/// In the place of a view that cannot be shown.
fn sorry(why: &Said) -> Response {
    let why = why.told().replace('&', "&amp;").replace('<', "&lt;");
    let page = format!(
        "<!doctype html><meta charset=utf-8><body style=\"font:600 16px system-ui;color:#191919;display:grid;\
         place-items:center;height:100vh;margin:0;text-align:center\"><p style=\"padding:0 24px\">{why}</p>"
    );
    let head = [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")];
    (StatusCode::BAD_GATEWAY, head, page).into_response()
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
    if asked["netId"].as_str().is_some_and(|id| id != room.net()) {
        return no(StatusCode::NOT_FOUND, "not_found", "");
    }
    match room.way(WORTH).await {
        Ok(None) => {}
        Ok(Some(w)) => {
            room.came.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&w.there.net);
            return Json(json!({
                "netId": w.there.net, "role": w.role, "lane": w.lane, "token": w.token, "brokerUrl": w.broker, "wssUrl": w.wss,
            }))
            .into_response();
        }
        Err(why) => return no(StatusCode::BAD_GATEWAY, "unreachable", &why.to_string()),
    }
    Json(json!({
        "netId": NET, "role": "member", "token": room.token,
        "brokerUrl": format!("mqtt://{FROM_THE_DOT}:{}", room.plain), "wssUrl": format!("ws://{FROM_THE_DOT}:{}/mqtt", room.port),
    }))
    .into_response()
}

/// Another key to the same room, for a page that has been open for long.
async fn renew(State(room): In) -> Response {
    match room.way(Duration::from_secs(60)).await {
        Ok(Some(w)) => ([(header::CACHE_CONTROL, "no-store")], Json(json!({"token": w.token}))).into_response(),
        Ok(None) => no(StatusCode::NOT_FOUND, "not_found", ""),
        Err(why) => no(StatusCode::BAD_GATEWAY, "unreachable", &why.to_string()),
    }
}

async fn nothing() -> Response {
    no(StatusCode::NOT_FOUND, "not_found", "")
}

/// What a page asks of the project in Kode goes to it, with the page's own key to the room.
async fn pass(State(room): In, r: extract::Request, next: axum::middleware::Next) -> Response {
    let path = r.uri().path_and_query().map_or("", |p| p.as_str()).to_string();
    if !(path.starts_with("/net/") || path.starts_with("/projects/")) || there(&room.root).is_none() {
        return next.run(r).await;
    }
    let method = r.method().to_string();
    let own = ["authorization", "content-type", "idempotency-key"];
    let headers: Vec<(&str, String)> =
        own.iter().filter_map(|k| Some((*k, r.headers().get(*k)?.to_str().ok()?.to_string()))).collect();
    let body = axum::body::to_bytes(r.into_body(), 1 << 20).await.ok().and_then(|b| String::from_utf8(b.into()).ok());
    let Some(body) = body else { return no(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "") };
    let asked = tokio::task::spawn_blocking(move || {
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        Cloud::new().pass(&method, &path, &headers, &body)
    });
    match asked.await {
        Ok(Ok((status, body))) => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
        }
        Ok(Err(why)) => no(StatusCode::BAD_GATEWAY, "unreachable", &why.to_string()),
        Err(e) => no(StatusCode::BAD_GATEWAY, "unreachable", &e.to_string()),
    }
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
