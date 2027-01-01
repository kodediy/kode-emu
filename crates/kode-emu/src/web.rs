//! The page: web/ served as it is, its WebSocket, and its app upload.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tower_http::services::ServeDir;

use crate::bridge::{Bridge, Msg, Page};
use crate::proto;

/// The largest app image a page may upload.
const MAX_APP: usize = 16 * 1024 * 1024;
/// The largest message a page may send (a microphone frame is 8 KB).
const MAX_MSG: usize = 1 << 20;

/// The page's files. Read from disk on every request, so the page can be
/// edited without a rebuild.
pub fn web_dir() -> PathBuf {
    crate::files::home().join("web")
}

/// The new page's, served at /ui/ until it takes the old one's place; it
/// takes the models, the fonts and three.js from web/.
fn ui_dir() -> PathBuf {
    crate::files::home().join("ui")
}

pub fn app(bridge: Arc<Bridge>) -> Router {
    let mut r = Router::new()
        .route("/ws", get(ws))
        .route("/api/stats", get(stats))
        .route("/api/log", get(log))
        .route("/api/look", get(look))
        .route("/api/look.jpg", get(look_picture))
        .route("/api/look/{id}", post(looked))
        .route("/api/show", post(show))
        .route("/api/install", post(install))
        .route("/api/mailbox", post(mailbox))
        .route("/api/scene", get(scene))
        .route("/api/scene/mesh/{i}", get(scene_mesh))
        .route("/api/scene/look/{i}", get(scene_look))
        .route("/api/project", get(project))
        .route("/api/library", get(library))
        .route("/api/library/mine", post(my_parts))
        .route("/api/library/mine/{part}", get(my_part))
        .route("/api/language", post(choose_language))
        .route("/api/sound", post(sound))
        .route("/api/reveal", post(reveal))
        .route("/api/saved/forget", post(forget_saved))
        .route("/api/language.js", get(language))
        .route("/api/board", get(board))
        .route("/api/board/{part}", get(board_part))
        .route("/api/print", get(print).post(print_it))
        .route("/api/print/seen", post(print_seen))
        .route("/api/files", get(files))
        .route("/api/files/one", get(file))
        .route("/api/project/file", get(project_read).put(project_write))
        .route("/api/project/run", post(project_run))
        .route("/api/apps", get(apps))
        .route("/api/apps/install", post(apps_install))
        .route("/api/how", get(how))
        .route("/api/screen.png", get(screen))
        .route("/api/picture.jpg", get(picture_of_table))
        .route("/api/try", post(try_it))
        .route("/api/connect", get(connectable).post(connect))
        .route("/api/ai", post(ai))
        .route("/api/picture", get(picture).post(pictured))
        .route("/api/cloud", get(cloud).post(clouded))
        .route("/api/wires/{key}", get(wires_kept).put(wires_keep))
        .route("/api/open", get(opened).post(open));
    let web = web_dir();
    if web.exists() {
        // Asked again every time: the page is read from disk on every request
        // so it can be edited without a rebuild, and a cached copy hides that.
        let files = axum::Router::new()
            .nest_service("/ui", ServeDir::new(ui_dir()))
            .fallback_service(ServeDir::new(web))
            .layer(axum::middleware::map_response(|mut res: Response| async move {
                res.headers_mut()
                    .insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-cache"));
                res
            }));
        r = r.fallback_service(files);
    }
    r.with_state(bridge)
}

fn origin(headers: &HeaderMap) -> Option<&str> {
    headers.get("origin").map(|v| v.to_str().unwrap_or("\u{0}"))
}

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, "kode-emu takes pages from itself only").into_response()
}

async fn ws(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    upgrade.max_message_size(MAX_MSG).on_upgrade(move |socket| page(bridge, socket))
}

async fn page(bridge: Arc<Bridge>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (page, mut queue) = Page::new();
    let mut let_go = page.let_go();
    let id = bridge.join(page);
    let pictures = bridge.clone();
    let writer = tokio::spawn(async move {
        let send = |m: Msg| match m {
            Msg::Text(t) => Message::Text(t.into()),
            Msg::Bin(b) => Message::Binary(b),
        };
        while let Some((m, caught_up)) = queue.next().await {
            if sink.send(send(m)).await.is_err() {
                break;
            }
            if caught_up {
                for m in pictures.picture() {
                    if sink.send(send(m)).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    let mut dec = proto::Decoder::new();
    loop {
        // A page the bridge let go (too far behind) is closed under it,
        // even with its writer stuck on a full socket: it reconnects.
        let m = tokio::select! {
            m = stream.next() => m,
            _ = let_go.wait_for(|g| *g) => break,
        };
        let Some(Ok(m)) = m else { break };
        match m {
            Message::Binary(b) => {
                for (t, p) in dec.feed(&b) {
                    bridge.from_page(t, &p).await;
                }
            }
            Message::Text(t) => {
                if let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) {
                    bridge.from_page_json(&j).await;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    bridge.leave(id);
    writer.abort();
}

/// How the simulator is doing: its `version`, the `run` it is, as /api/open says it, `serial_dropped`, the console lines its
/// serial port had no room for, and `sim_ms`, the emulated time since the
/// chip's last reset (0 while it is off): two readings against the wall
/// clock say how fast the Kode Dot runs.
async fn stats(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "run": bridge.run,
        "serial_dropped": bridge.serial_dropped(),
        "app_on": bridge.app_on(),
        "ais": bridge.ais(),
        "cloud": bridge.cloud.busy(),
        "room": bridge.room.get().map(|r| r.json()),
        "board": project_folder(&bridge).and_then(|root| crate::board::version(&root)),
        "print": project_folder(&bridge).and_then(|root| crate::print::version(&root)),
        "saved": bridge.has_saved.load(std::sync::atomic::Ordering::Relaxed),
        "sim_ms": bridge.sim_time_ns().unwrap_or(0) / 1_000_000,
    }))
    .into_response()
}

/// How the 3D table is doing, as the page that draws it says (ui/look.js), so
/// that whoever changes something can see that it works with no hand on the
/// screen: pictures a second, errors, where each thing is.
async fn look(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    looks(&bridge, &headers, false, "application/json").await
}

/// What has happened: [`crate::journal`]. `?since=N`, `&is=touch,stops`, `&last=N`.
async fn log(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Query(q): Query<FileAt>) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let is = q.get("is").map_or("", String::as_str).split(',').filter(|s| !s.is_empty()).map(str::to_string);
    let wanted = crate::journal::Wanted {
        since: q.get("since").and_then(|n| n.parse().ok()),
        is: is.collect(),
        last: q.get("last").and_then(|n| n.parse().ok()),
    };
    Json(bridge.cfg.journal.read(&wanted)).into_response()
}

/// What it draws, now.
async fn look_picture(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    looks(&bridge, &headers, true, "image/jpeg").await
}

async fn looks(bridge: &Arc<Bridge>, headers: &HeaderMap, picture: bool, kind: &'static str) -> Response {
    if !bridge.origin_ok(origin(headers)) {
        return forbidden();
    }
    match bridge.look(picture).await {
        Some(said) if said.is_empty() => refuse(StatusCode::SERVICE_UNAVAILABLE, "the table was drawn empty"),
        Some(said) => ([(axum::http::header::CONTENT_TYPE, kind)], said).into_response(),
        None => refuse(StatusCode::GATEWAY_TIMEOUT, "no page with the 3D table answered: is /ui/ open?"),
    }
}

/// POST by the page: what it was asked in a `{"look": {"id", "picture"}}`.
async fn looked(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<u64>,
    said: Bytes,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    if bridge.looked(id, said) { StatusCode::NO_CONTENT } else { StatusCode::GONE }.into_response()
}

/// POST `{"library": true}`, `{"code": true}`, `{"board": true}` or `{"print": true}`: the window goes there, or back
/// to the project's table with false, as if its button had been pressed.
async fn show(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Json(what): Json<serde_json::Value>) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let known = |n: &&str| what[*n].is_boolean() || (!["code", "print"].contains(n) && what[*n].is_string());
    let Some(name) = ["library", "code", "board", "print"].into_iter().find(known) else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "it takes \"library\", \"code\", \"board\" or \"print\", true or false, a part of the library, or \"schematic\", \"copper\" or \"solid\" of the board",
        );
    };
    bridge.show(name, &what[name]);
    StatusCode::NO_CONTENT.into_response()
}

/// What the Kode Dot's servos move, and what the project says of itself.
async fn scene(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.table() {
        Some(t) => {
            let project = json!(bridge.cfg.about);
            let all = format!(r#"{{"scene":{},"project":{project}}}"#, t.scene());
            ([(axum::http::header::CONTENT_TYPE, "application/json")], all).into_response()
        }
        None => refuse(StatusCode::NOT_FOUND, "nothing on this table moves"),
    }
}

/// Kode's parts, each as `library/` has it, with where its pins are; and as
/// `mine`, the person's own, in their `folder` ([`crate::mine`]).
async fn library(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let mut all = crate::library::catalogue(&web_dir().join("models"));
    let folder = crate::mine::folder();
    all["mine"] = json!(crate::mine::catalogue(&folder));
    all["folder"] = json!(folder);
    all["usual"] = json!(crate::remember::parts().is_none());
    Json(all).into_response()
}

/// How one of the person's own parts is seen: its GLB.
async fn my_part(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(part): axum::extract::Path<String>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match crate::mine::file(&crate::mine::folder(), &part, "glb").and_then(|f| std::fs::read(f).ok()) {
        Some(glb) => glb.into_response(),
        None => refuse(StatusCode::NOT_FOUND, "there is no such part"),
    }
}

/// POST `{"keep": "gripper"}`, the part of the open project with that id, into the
/// person's own library, with `"again": true` in the place of the one there;
/// `{"forget": "gripper"}`, out of it; `{"folder": "/a/folder"}`, where it is from
/// now on, or null for the usual one.
async fn my_parts(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let about = bridge.cfg.about.as_ref().filter(|a| a["kind"] == "project");
    let root = about.and_then(|a| a["path"].as_str()).map(PathBuf::from);
    // The CAD takes some seconds.
    let done = tokio::task::spawn_blocking(move || {
        let folder = crate::mine::folder();
        if let Some(id) = asked["keep"].as_str() {
            let root = root.ok_or_else(|| crate::open::said!("There is no project open"))?;
            return crate::mine::keep(&folder, &root, id, asked["again"] == true)
                .map(|name| json!({"ok": true, "name": name}));
        }
        if let Some(name) = asked["forget"].as_str() {
            return crate::mine::forget(&folder, name).map(|()| json!({"ok": true}));
        }
        let to = asked["folder"].as_str().map(std::path::Path::new);
        if let Some(to) = to.filter(|to| !to.is_absolute() || !to.is_dir()) {
            return Err(crate::open::said!("{0} is not a folder", to.display()));
        }
        crate::remember::keep_parts(to).map_err(|e| crate::open::said!("My parts could not be moved there: {0}", e))?;
        Ok(json!({"ok": true, "folder": crate::mine::folder()}))
    });
    match done.await {
        Ok(Ok(said)) => Json(said).into_response(),
        Ok(Err(e)) => untold(&e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// The folder with the code of what is open, if it has it: [`crate::open::Opened::about`].
fn folder(bridge: &Bridge) -> Option<PathBuf> {
    Some(PathBuf::from(bridge.cfg.about.as_ref()?["code"].as_str()?))
}

/// The files of the open project's code, as they are now: [`crate::tree`].
async fn files(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    match tokio::task::spawn_blocking(move || crate::tree::list(&root)).await {
        Ok(list) => Json(list).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// One of them, `?path=` as listed: 413 if it is too big to show, 415 if it is neither text nor a picture.
async fn file(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Query(q): Query<FileAt>) -> Response {
    use crate::tree::Not;
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    match tokio::task::spawn_blocking(move || crate::tree::read(&root, path_of(&q))).await {
        Ok(Ok((kind, bytes))) => {
            ([(axum::http::header::CONTENT_TYPE, kind), (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes)
                .into_response()
        }
        Ok(Err(Not::There)) => refuse(StatusCode::NOT_FOUND, "it is not there"),
        Ok(Err(Not::Small)) => refuse(StatusCode::PAYLOAD_TOO_LARGE, "too big to show"),
        Ok(Err(Not::Text)) => refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "neither text nor a picture"),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// The folder of the project that is open.
fn project_folder(bridge: &Bridge) -> Option<PathBuf> {
    let about = bridge.cfg.about.as_ref()?;
    Some(PathBuf::from(about["path"].as_str()?)).filter(|p| about["kind"] == "project" && p.is_dir())
}

/// The open project's circuit board, its copper and its schematic's parts: [`crate::board::about`].
async fn board(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = project_folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    match tokio::task::spawn_blocking(move || crate::board::about(&root)).await {
        Ok(Ok(is)) => Json(is).into_response(),
        Ok(Err(e)) => refuse(StatusCode::NOT_FOUND, &e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// Where the ways of a table's wires are kept: @key is made by the page of all
/// that they depend on (ui/wires.js), so one that changes is another.
fn wires_at(key: &str) -> Option<PathBuf> {
    let plain = key.len() == 16 && key.bytes().all(|c| c.is_ascii_hexdigit());
    plain.then(|| crate::emu::cache_dir().join("wires").join(format!("{key}.json")))
}

async fn wires_kept(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(key): axum::extract::Path<String>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match wires_at(&key).and_then(|p| std::fs::read(p).ok()) {
        Some(b) => ([(axum::http::header::CONTENT_TYPE, "application/json")], b).into_response(),
        // Not an error: they have not been looked for yet.
        None => Json(json!(null)).into_response(),
    }
}

async fn wires_keep(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(key): axum::extract::Path<String>,
    body: Bytes,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(at) = wires_at(&key) else { return refuse(StatusCode::BAD_REQUEST, "not a key") };
    if serde_json::from_slice::<serde_json::Value>(&body).is_err() {
        return refuse(StatusCode::BAD_REQUEST, "not JSON");
    }
    match keep_wires(&at, &body) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// @body in @at, whole or not at all, and only the last ones beside it.
fn keep_wires(at: &std::path::Path, body: &[u8]) -> std::io::Result<()> {
    const MOST: usize = 60;
    let dir = at.parent().expect("it is in a folder");
    std::fs::create_dir_all(dir)?;
    let new = at.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&new, body)?;
    std::fs::rename(&new, at)?;
    let mut all: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort();
    for (_, old) in all.iter().rev().skip(MOST) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// A drawing of it, its 3D model or what its checks find, at `?version=`: [`crate::board::part`].
async fn board_part(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(part): axum::extract::Path<String>,
    Query(q): Query<FileAt>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = project_folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    let made = tokio::task::spawn_blocking(move || {
        let version = q.get("version").map_or("", String::as_str);
        if part == "check" {
            return crate::board::check(&root, version).map(|c| ("application/json", c.to_string().into_bytes()));
        }
        crate::board::part(&root, &part, version)
    });
    match made.await {
        Ok(Ok((kind, bytes))) => {
            ([(axum::http::header::CONTENT_TYPE, kind), (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes)
                .into_response()
        }
        Ok(Err(e)) => refuse(StatusCode::NOT_FOUND, &e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// What of the open project can be printed, and on which printers: [`crate::print::about`].
async fn print(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match project_folder(&bridge) {
        Some(root) => Json(crate::print::about(&root)).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "no project is open"),
    }
}

fn job(asked: &serde_json::Value) -> crate::print::Job {
    let text = |k: &str| asked[k].as_str().unwrap_or_default().to_string();
    let ids = asked["pieces"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string));
    crate::print::Job { printer: text("printer"), what: text("for"), pieces: ids.collect() }
}

/// POST `{"printer": "p1s", "for": "use", "pieces": ["base"]}`: their lines, as [`crate::print::seen`] has them.
async fn print_seen(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = project_folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    match tokio::task::spawn_blocking(move || crate::print::seen(&root, &job(&asked))).await {
        Ok(Ok(all)) => ([(axum::http::header::CONTENT_TYPE, "application/octet-stream")], all).into_response(),
        Ok(Err(e)) => untold(&e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// POST `{"choose": "p1s"}`, the person's printer from now on; `{"done": true}`, nobody looks at them any more; or
/// what print_seen takes, to Bambu Connect, or to the downloads with `"file": true`: [`crate::print::send`].
async fn print_it(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(root) = project_folder(&bridge) else { return refuse(StatusCode::NOT_FOUND, "no project is open") };
    let title = bridge.cfg.about.as_ref().and_then(|a| a["title"].as_str()).unwrap_or_default().to_string();
    let did = tokio::task::spawn_blocking(move || {
        if asked["done"] == true {
            crate::print::forget();
            return Ok(json!({"ok": true}));
        }
        if let Some(id) = asked["choose"].as_str() {
            crate::remember::keep_printer(id).map_err(|e| crate::open::said!("The file could not be kept: {0}", e))?;
            return Ok(json!({"ok": true}));
        }
        crate::print::send(&root, &job(&asked), &title, asked["file"] == true)
    });
    match did.await {
        Ok(Ok(is)) => Json(is).into_response(),
        Ok(Err(e)) => untold(&e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// What went wrong, for the page to say in the person's language.
fn untold(e: &crate::open::Said) -> Response {
    let said = json!({"ok": false, "error": e.to_string(), "said": e.json()});
    (StatusCode::UNPROCESSABLE_ENTITY, Json(said)).into_response()
}

/// What is open: `kind` (a "project", an "app" by itself, or "other"), its
/// `title` and `path`, the folder with its `code`, the `app` it runs and its `notes`, each a text and what
/// goes in its `{0}`; and `run`, this run's number.
async fn opened(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let mut said = bridge.cfg.about.clone().unwrap_or_else(|| json!({"kind": "other", "notes": []}));
    said["name"] = said["title"].clone();
    said["run"] = json!(bridge.run);
    said["recent"] = json!(crate::remember::recent(said["path"].as_str()));
    said["sound"] = json!(crate::remember::sounds());
    said["agent"] = json!(crate::remember::agent() || crate::connect::Here::new().is_ok_and(|h| h.any()));
    said["carried"] = json!(said["path"].as_str().is_some_and(|p| crate::cloud::carried(p.as_ref())));
    Json(said).into_response()
}

/// POST `{"path": "/whole/path"}`: that project's folder or that app's .bin
/// instead of what runs. It is read whole before anything is stopped: 422 and
/// why, when it cannot be opened, and nothing changes. With 200 kode-emu starts
/// again with it, at this same address: it does not answer for some seconds,
/// and then `GET` says another `run`.
async fn open(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Json(asked): Json<serde_json::Value>) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(path) = asked["path"].as_str().map(PathBuf::from) else {
        return refuse(StatusCode::BAD_REQUEST, "open what?");
    };
    match tokio::task::spawn_blocking(move || crate::open::open(&path)).await {
        Ok(Ok(o)) => {
            let name = o.title.clone();
            bridge.open(o);
            Json(json!({"ok": true, "name": name})).into_response()
        }
        Ok(Err(e)) => untold(&e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// POST `{"on": false}`: whether the window sounds, for this time and the next.
async fn sound(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match crate::remember::sound(asked["on"] != false) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// POST: what is open, in a window of the Finder. Only that: the page names no path.
async fn reveal(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let path = bridge.cfg.about.as_ref().and_then(|a| a["path"].as_str());
    let (true, Some(path)) = (cfg!(target_os = "macos"), path) else {
        return refuse(StatusCode::NOT_FOUND, "there is nothing to show, or no Finder");
    };
    match tokio::process::Command::new("open").arg("-R").arg(path).status().await {
        Ok(s) if s.success() => Json(json!({"ok": true})).into_response(),
        Ok(s) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &s.to_string()),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// The app as on its first day: [`Bridge::forget_saved`].
async fn forget_saved(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.forget_saved().await {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::CONFLICT, &e),
    }
}

/// The language of the page and its texts, as a module: [`crate::language`].
async fn language() -> Response {
    let no_store = [("content-type", "text/javascript; charset=utf-8"), ("cache-control", "no-store")];
    (no_store, crate::language::module()).into_response()
}

/// POST `{"language": "es"}`, as a person chooses: the page then starts again in it.
async fn choose_language(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match crate::language::choose(asked["language"].as_str().unwrap_or_default()) {
        Ok(()) => {
            bridge.speak();
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

/// The AIs on this computer, and whether each has kode-emu: [`crate::connect`].
async fn connectable(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    connecting(|| {
        let mut is = crate::connect::Here::new()?.json();
        is["seen"] = crate::remember::agents_seen();
        Ok(is)
    })
    .await
}

/// POST `{"ai": "cursor", "on": true}`, as a person presses: kode-emu in that
/// AI's settings, or out of them. 422 and why if it cannot be, and then they are as they were.
async fn connect(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let (Some(ai), Some(on)) = (asked["ai"].as_str().map(str::to_string), asked["on"].as_bool()) else {
        return refuse(StatusCode::BAD_REQUEST, "connect what?");
    };
    connecting(move || {
        let is = crate::connect::Here::new()?.set(&ai, on)?;
        if on {
            crate::remember::an_agent_came();
        }
        Ok(is)
    })
    .await
}

async fn connecting(work: impl FnOnce() -> Result<serde_json::Value, crate::open::Said> + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(j)) => Json(j).into_response(),
        Ok(Err(e)) => untold(&e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// `?path=/whole/path`: how that project of the person's looked the last time.
async fn picture(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match q.get("path").and_then(|p| crate::remember::picture(p)) {
        Some(jpg) => ([(axum::http::header::CONTENT_TYPE, "image/jpeg")], jpg).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "there is no picture of it"),
    }
}

/// POST by the page: a small picture of the open project, a JPEG.
async fn pictured(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, jpg: axum::body::Bytes) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(path) = bridge.cfg.about.as_ref().and_then(|a| a["path"].as_str()) else {
        return refuse(StatusCode::NOT_FOUND, "no project is open");
    };
    if jpg.len() > 1 << 20 || !jpg.starts_with(&[0xff, 0xd8]) {
        return refuse(StatusCode::BAD_REQUEST, "it takes a small JPEG");
    }
    match crate::remember::pictured(path, &jpg) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// Kode's cloud: the `account` signed in, the browser's address while it is
/// being signed in (`entering`), what the `build` does, how the last thing
/// `failed`, the app that goes into a real `kode`, or the last that went, and
/// where an app `compiles`: `at` "here", "kode" or, to be asked, null.
async fn cloud(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    Json(bridge.cloud.json()).into_response()
}

/// POST `{"do": "enter" | "cancel" | "leave" | "build" | "copy" | "heard" | "kodes" | "send" | "where" | "publish" | "weigh" | "upload" | "projects" | "plan"}`, as a person presses.
/// `kodes` says which the account has. `send` puts the open app in the one of that `serial`.
/// `copy` leaves the open project's folder in the one it is told, `to`: to open there.
/// `where` is the person's choice of where to compile, `at`, or where their apps' views and data are, `of` "views".
/// `publish` puts those of the open project in the account. `weigh` says how much of the project in `path` would go
/// up whole, and `upload` does it, once it can be used. `projects`, theirs here and in the account;
/// with `known`, at once: the account's are those of the last time, or null.
/// `plan`, the `month` of theirs, or null if the account does not say it.
/// `build` compiles the open project's app and opens it again with it.
async fn clouded(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(asked): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match asked["do"].as_str().unwrap_or("") {
        "enter" => {
            let desk = bridge.cloud.clone();
            connecting(move || {
                let url = desk.enter()?;
                // The person's own browser, where they are signed in: never the window of the page.
                crate::window::browse(&url);
                Ok(json!({"ok": true, "url": url}))
            })
            .await
        }
        "cancel" => {
            bridge.cloud.cancel();
            Json(json!({"ok": true})).into_response()
        }
        "heard" => {
            bridge.cloud.heard();
            Json(json!({"ok": true})).into_response()
        }
        "leave" => connecting(|| crate::cloud::Cloud::new().leave().map(|()| json!({"ok": true}))).await,
        "copy" => {
            let Some(root) = folder(&bridge).and_then(|f| f.parent().map(PathBuf::from)) else {
                return refuse(StatusCode::NOT_FOUND, "no project is open");
            };
            let to = PathBuf::from(asked["to"].as_str().unwrap_or(""));
            connecting(move || crate::cloud::copy(&root, &to).map(|at| json!({"ok": true, "path": at}))).await
        }
        "build" => {
            let Some(root) = folder(&bridge).and_then(|f| f.parent().map(PathBuf::from)) else {
                return refuse(StatusCode::NOT_FOUND, "no project is open");
            };
            // With several apps, the one whose code is seen, or the one that is on.
            let seen = asked["app"].as_str().map(str::to_string);
            let on = seen.or_else(|| crate::kode_project::app_of(&root, bridge.cfg.app.as_deref()?));
            let me = bridge.clone();
            let began = bridge.cloud.build(root.clone(), on, move |bin| match crate::open::project(&root, Some(bin)) {
                Ok(o) => me.open(o),
                Err(e) => me.cloud.failed(e),
            });
            if began {
                Json(json!({"ok": true})).into_response()
            } else {
                refuse(StatusCode::CONFLICT, "it is being compiled already")
            }
        }
        "where" => {
            let at = asked["at"].as_str().unwrap_or("").to_string();
            let views = asked["of"] == "views";
            connecting(move || {
                let choose = if views { crate::cloud::views::choose } else { crate::cloud::here::choose };
                choose(&at).map(|()| json!({"ok": true}))
            })
            .await
        }
        "publish" => match project_folder(&bridge) {
            Some(root) if bridge.cloud.publish(root.clone()) => Json(json!({"ok": true})).into_response(),
            Some(_) => refuse(StatusCode::CONFLICT, "it is being published already"),
            None => refuse(StatusCode::NOT_FOUND, "no project is open"),
        },
        // Only one of the person's own, and never any folder that a page names.
        what @ ("weigh" | "upload") => {
            let path = asked["path"].as_str().unwrap_or("");
            let Some(root) = crate::cloud::here_are().iter().any(|p| p["path"] == path).then(|| PathBuf::from(path))
            else {
                return refuse(StatusCode::NOT_FOUND, "it is not one of your projects");
            };
            if !crate::cloud::upload::on() {
                refuse(StatusCode::NOT_IMPLEMENTED, "it is not ready yet")
            } else if what == "weigh" {
                connecting(move || crate::cloud::upload::what(&root)).await
            } else if bridge.cloud.upload(root) {
                Json(json!({"ok": true})).into_response()
            } else {
                refuse(StatusCode::CONFLICT, "a project is going up already")
            }
        }
        "projects" => {
            let known = asked["known"] == true;
            connecting(move || {
                let cloud = crate::cloud::Cloud::new();
                let mut said = json!({"ok": true, "here": crate::cloud::here_are(), "account": [], "uploads": crate::cloud::upload::on()});
                if known {
                    said["account"] = json!(cloud.who().map_or(Some(vec![]), |_| cloud.projects_before()));
                    return Ok(said);
                }
                // Those here are listed all the same.
                match cloud.who().map(|_| cloud.projects()) {
                    Some(Ok(all)) => said["account"] = json!(all),
                    Some(Err(e)) => said["wrong"] = e.why.json(),
                    None => {}
                }
                Ok(said)
            })
            .await
        }
        "plan" => {
            connecting(|| {
                let month = crate::cloud::Cloud::new().plan().map_err(|e| e.why)?;
                Ok(json!({"ok": true, "month": month}))
            })
            .await
        }
        "kodes" => {
            let all = || crate::cloud::Cloud::new().kodes().map(|k| json!({"ok": true, "kodes": k})).map_err(|e| e.why);
            connecting(all).await
        }
        "send" => {
            let Some(app) = bridge.cfg.about.as_ref().and_then(|a| a["app"].as_str()).map(PathBuf::from) else {
                return refuse(StatusCode::NOT_FOUND, "no app is open");
            };
            let root = folder(&bridge).and_then(|f| f.parent().map(PathBuf::from));
            if bridge.cloud.send(asked["serial"].as_str().unwrap_or("").into(), app, root) {
                Json(json!({"ok": true})).into_response()
            } else {
                refuse(StatusCode::CONFLICT, "an app is going into a Kode already")
            }
        }
        _ => refuse(
            StatusCode::BAD_REQUEST,
            "it takes enter, cancel, leave, build, copy, heard, kodes, send, where, publish, weigh, upload or projects",
        ),
    }
}

/// POST by an AI's `kode-emu mcp`, every few seconds: `{"from", "client",
/// "does"}`, its process, what its AI calls itself, and the tool it is using.
async fn ai(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Json(said): Json<serde_json::Value>) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let (Some(from), Some(client)) = (said["from"].as_u64(), said["client"].as_str()) else {
        return refuse(StatusCode::BAD_REQUEST, "who?");
    };
    let (id, name) = crate::connect::who(client);
    let does = said["does"].as_str();
    if name.is_empty() {
        crate::remember::an_agent_came();
    } else {
        crate::remember::an_agent_is_here(id, &name, does.is_some());
    }
    bridge.ai(from, json!({"id": id, "name": name, "does": said["does"].as_str()}));
    Json(json!({"ok": true})).into_response()
}

/// One mesh of it: kode_physics::World::mesh's bytes.
async fn scene_mesh(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(i): axum::extract::Path<usize>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.table().and_then(|t| t.mesh(i)) {
        Some(m) => m.clone().into_response(),
        None => refuse(StatusCode::NOT_FOUND, "no such mesh"),
    }
}

/// The GLB that one is drawn from: see [`crate::table::Table::look`].
async fn scene_look(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    axum::extract::Path(i): axum::extract::Path<usize>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.table().and_then(|t| std::fs::read(t.look(i)?).ok()) {
        Some(glb) => glb.into_response(),
        None => refuse(StatusCode::NOT_FOUND, "nothing to draw it from"),
    }
}

/// The project kode-emu runs: its name, its app, the app's files.
async fn project(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match &bridge.cfg.project {
        Some(p) => Json(p.json()).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "kode-emu runs no project"),
    }
}

/// `?path=` of a file request.
type FileAt = std::collections::HashMap<String, String>;

fn path_of(q: &FileAt) -> &str {
    q.get("path").map_or("", String::as_str)
}

/// One of the app's files, as text.
async fn project_read(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, Query(q): Query<FileAt>) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(p) = &bridge.cfg.project else { return refuse(StatusCode::NOT_FOUND, "kode-emu runs no project") };
    match p.read(path_of(&q)) {
        Ok(text) => text.into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

/// One of the app's files saved, as a page has it.
async fn project_write(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Query(q): Query<FileAt>,
    body: Bytes,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(p) = &bridge.cfg.project else { return refuse(StatusCode::NOT_FOUND, "kode-emu runs no project") };
    let Ok(text) = std::str::from_utf8(&body) else { return refuse(StatusCode::UNPROCESSABLE_ENTITY, "not text") };
    match p.write(path_of(&q), text) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

/// Run: the app built again and the Kode Dot restarted with it.
async fn project_run(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.rebuild().await {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

/// apps.kode.diy's catalogue, as its API gives it to anyone, a page at a time.
/// 50 is the most it takes: past it, it ignores the whole query, cursor and all.
const CATALOGUE: &str = "https://api.kode.diy/apps?limit=50";
/// Where the catalogue's images are: the only links handed on to kodeOS.
const CDN: &str = "https://cdn.kode.diy/";
/// The catalogue is asked again after this long (its API keeps to 60 a minute).
const CATALOGUE_KEPT: std::time::Duration = std::time::Duration::from_secs(300);

fn catalogue() -> Result<serde_json::Value, String> {
    static KEPT: std::sync::Mutex<Option<(std::time::Instant, serde_json::Value)>> = std::sync::Mutex::new(None);
    if let Some((at, list)) = &*KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        if at.elapsed() < CATALOGUE_KEPT {
            return Ok(list.clone());
        }
    }
    let mut all = vec![];
    let mut next: Option<(String, String)> = None;
    for _ in 0..10 {
        let url = match &next {
            None => CATALOGUE.to_string(),
            Some((c, id)) => format!("{CATALOGUE}&cursor={c}&cursorId={id}"),
        };
        let out = std::process::Command::new("curl")
            .args(["-fsSL", "--max-time", "15", &url])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("could not reach apps.kode.diy".into());
        }
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        match merge_page(&mut all, &j) {
            Some(cursor) => next = Some(cursor),
            None => break,
        }
    }
    let list = serde_json::Value::Array(all);
    *KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((std::time::Instant::now(), list.clone()));
    Ok(list)
}

/// One page of the catalogue into @all, each app once (by its id); the
/// cursor of the next page, if there is one and it is plain enough to go
/// into a link.
fn merge_page(all: &mut Vec<serde_json::Value>, page: &serde_json::Value) -> Option<(String, String)> {
    for a in page["apps"].as_array().cloned().unwrap_or_default() {
        if !all.iter().any(|b| b["id"] == a["id"]) {
            all.push(a);
        }
    }
    let plain = |v: &serde_json::Value| {
        v.as_str()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-:.".contains(c)))
            .map(str::to_string)
    };
    match (page["hasMore"].as_bool(), plain(&page["nextCursor"]), plain(&page["nextCursorId"])) {
        (Some(true), Some(c), Some(id)) => Some((c, id)),
        _ => None,
    }
}

/// The Apps panel's list: apps.kode.diy's apps for kodeOS.
async fn apps(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match tokio::task::spawn_blocking(catalogue).await {
        Ok(Ok(list)) => Json(list).into_response(),
        Ok(Err(e)) => refuse(StatusCode::BAD_GATEWAY, &e),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// `{"id": ...}`: that app of the catalogue into the Kode Dot, by the road
/// it is reached by. It answers once started; how it goes, and how it
/// ends, comes over the WebSocket as `appinstall`.
async fn apps_install(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Some(id) = req["id"].as_str().map(str::to_string) else { return refuse(StatusCode::BAD_REQUEST, "which app?") };
    let list = match tokio::task::spawn_blocking(catalogue).await {
        Ok(Ok(l)) => l,
        Ok(Err(e)) => return refuse(StatusCode::BAD_GATEWAY, &e),
        Err(e) => return refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    // The link is the catalogue's, never the page's.
    let Some(app) = list.as_array().and_then(|a| a.iter().find(|a| a["id"].as_str() == Some(&id))) else {
        return refuse(StatusCode::NOT_FOUND, "not an app of apps.kode.diy");
    };
    let name = app["name"].as_str().unwrap_or("app").to_string();
    let Some(url) = app["url"].as_str().filter(|u| u.starts_with(CDN)).map(str::to_string) else {
        return refuse(StatusCode::UNPROCESSABLE_ENTITY, "that app has no image to install");
    };
    tokio::spawn(async move {
        let end = match bridge.install_app(&name, &url).await {
            Ok(road) => json!({"appinstall": {"name": name, "ok": true, "road": road}}),
            Err(e) => {
                bridge.line(&format!("[kode-emu] {name}: not installed: {e}"));
                json!({"appinstall": {"name": name, "ok": false, "error": e}})
            }
        };
        bridge.broadcast(end);
    });
    Json(json!({"ok": true, "started": true})).into_response()
}

/// How all of it is: see [`Bridge::how`].
async fn how(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    Json(bridge.how().await).into_response()
}

/// The Kode Dot's screen, now.
async fn screen(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let png = crate::review::png(&bridge.framebuffer(), crate::bridge::W, crate::bridge::H);
    ([(axum::http::header::CONTENT_TYPE, "image/png")], png).into_response()
}

/// The 3D table, now, whether or not a page has it open.
async fn picture_of_table(State(bridge): State<Arc<Bridge>>, headers: HeaderMap) -> Response {
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    match bridge.picture_of_table().await {
        Ok(p) => ([(axum::http::header::CONTENT_TYPE, "image/jpeg")], p).into_response(),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, &e),
    }
}

/// How many tries' pictures are kept.
const TRIES_KEPT: usize = 20;

/// A folder of its own for a try's pictures, in the cache; the oldest go.
fn try_dir() -> PathBuf {
    let all = crate::emu::cache_dir().join("tries");
    let name = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let mut kept: Vec<PathBuf> = std::fs::read_dir(&all).into_iter().flatten().flatten().map(|e| e.path()).collect();
    kept.sort();
    for old in kept.iter().take((kept.len() + 1).saturating_sub(TRIES_KEPT)) {
        let _ = std::fs::remove_dir_all(old);
    }
    all.join(name(std::time::SystemTime::now()).to_string())
}

/// POST a scenario, as `kode-emu review` takes: played here and now, in front
/// of whoever has the page open. Its verdict: see [`crate::review::try_on`].
/// `"on": true` goes on from how things are, instead of starting again.
async fn try_it(
    State(bridge): State<Arc<Bridge>>,
    headers: HeaderMap,
    Json(mut scenario): Json<serde_json::Value>,
) -> Response {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if !bridge.origin_ok(origin(&headers)) {
        return forbidden();
    }
    let Ok(_one) = ONE.try_lock() else {
        return refuse(StatusCode::CONFLICT, "another try is under way");
    };
    let on = scenario.as_object_mut().and_then(|s| s.remove("on")).is_some_and(|v| v == true);
    match crate::review::try_on(&bridge, &scenario, on, &try_dir()).await {
        Ok(verdict) => Json(verdict).into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e.0),
    }
}

fn refuse(code: StatusCode, error: &str) -> Response {
    (code, Json(json!({"ok": false, "error": error}))).into_response()
}

/// The upload's image, read only once its Origin is one of ours: a body
/// of up to [`MAX_APP`] is not taken in for a site that may not send it.
async fn upload(bridge: &Bridge, headers: &HeaderMap, body: Body) -> Result<Bytes, Box<Response>> {
    if !bridge.origin_ok(origin(headers)) {
        return Err(Box::new(forbidden()));
    }
    let image = axum::body::to_bytes(body, MAX_APP)
        .await
        .map_err(|_| Box::new(refuse(StatusCode::PAYLOAD_TOO_LARGE, "an app image is 16 MB at most")))?;
    if !crate::install::is_app_image(&image) {
        return Err(Box::new(refuse(StatusCode::BAD_REQUEST, "not an ESP-IDF app image (.bin)")));
    }
    if !bridge.is_running() {
        return Err(Box::new(refuse(StatusCode::CONFLICT, "the Kode Dot is off")));
    }
    Ok(image)
}

/// POST an app: into this Kode Dot's kodeOS, through its mailbox.
async fn install(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, body: Body) -> Response {
    let image = match upload(&bridge, &headers, body).await {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let Some(one) = bridge.try_installing() else {
        return refuse(StatusCode::CONFLICT, "an install is already under way");
    };
    match bridge.install_with(one, image.to_vec()).await {
        Ok(()) => Json(json!({"ok": true, "bytes": image.len()})).into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e.0),
    }
}

/// POST an app image: into the mailbox (app_pending), and the chip reset,
/// as an Arduino upload does - `kode-emu install --mailbox`.
async fn mailbox(State(bridge): State<Arc<Bridge>>, headers: HeaderMap, body: Body) -> Response {
    let image = match upload(&bridge, &headers, body).await {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let Some(one) = bridge.try_installing() else {
        return refuse(StatusCode::CONFLICT, "an install is already under way");
    };
    match bridge.mailbox(one, image.to_vec()).await {
        Ok(at) => Json(json!({"ok": true, "bytes": image.len(), "offset": at})).into_response(),
        Err(e) => refuse(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_s_pages_are_joined_each_app_once_until_there_are_no_more() {
        let mut all = vec![];
        let first = json!({"apps": [{"id": "a"}, {"id": "b"}], "hasMore": true,
                           "nextCursor": "2026-11-20T10:00:00.000Z", "nextCursorId": "b"});
        assert_eq!(merge_page(&mut all, &first), Some(("2026-11-20T10:00:00.000Z".into(), "b".into())));
        // An API that ignored the cursor and gave page 1 again adds nothing.
        merge_page(&mut all, &first);
        let last = json!({"apps": [{"id": "b"}, {"id": "c"}], "hasMore": false, "nextCursor": null});
        assert_eq!(merge_page(&mut all, &last), None);
        let ids: Vec<_> = all.iter().map(|a| a["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn a_cursor_that_would_change_the_link_ends_the_catalogue() {
        let mut all = vec![];
        for cursor in ["x&limit=500", "x y", ""] {
            let page = json!({"apps": [], "hasMore": true, "nextCursor": cursor, "nextCursorId": "b"});
            assert_eq!(merge_page(&mut all, &page), None, "{cursor:?}");
        }
    }

    #[test]
    fn a_table_s_wires_are_kept_by_a_key_that_is_no_path_and_only_the_last_ones() {
        for key in ["../../../etc/pass", "0123456789abcde", "0123456789abcdeg", "0123456789abcdef0", ""] {
            assert!(wires_at(key).is_none(), "{key:?}");
        }
        assert!(wires_at("0123456789abcdef").unwrap().ends_with("wires/0123456789abcdef.json"));

        let dir = std::env::temp_dir().join(format!("kode-emu-wires-{}", std::process::id()));
        for i in 0..70 {
            let at = dir.join(format!("{i:016x}.json"));
            keep_wires(&at, format!("[{i}]").as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(&at).unwrap(), format!("[{i}]"));
        }
        let left = std::fs::read_dir(&dir).unwrap().count();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, 60);
    }
}
