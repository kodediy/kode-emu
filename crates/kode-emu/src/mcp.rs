//! `kode-emu mcp`: [`crate::agent`] for an AI, over the Model Context Protocol
//! on stdin and stdout. Nothing here knows which AI it is: Claude, ChatGPT,
//! Codex, Antigravity and any other client of the protocol start it alike.
//!
//! A client may give a tool as little as a minute (Codex's default), and a
//! test may take longer: what is not over in [`PATIENCE`] goes on, and `wait`
//! asks for it again.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CacheScope, CallToolResult, ContentBlock, DiscoverResult, Implementation, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ResultType, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{schemars, tool, tool_handler, tool_router, ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::agent::{self, Desk};

/// How long a call is held for its answer.
const PATIENCE: Duration = Duration::from_secs(40);

type Work = JoinHandle<Result<Done, String>>;

/// What a piece of work came to: what to say, and the pictures to show.
struct Done {
    said: Value,
    pictures: Vec<(String, Vec<u8>)>,
}

#[derive(Clone)]
struct Server {
    desk: Arc<std::sync::Mutex<Desk>>,
    /// The one thing under way, and what it is.
    work: Arc<Mutex<Option<(&'static str, Work)>>>,
    /// What it is doing now, for the window to say.
    does: Doing,
    /// What the AI calls itself. Since MCP 2026-07-28 it need not introduce
    /// itself first: it says so with each request.
    client: tokio::sync::watch::Sender<String>,
}

impl Server {
    fn met(&self, context: &RequestContext<RoleServer>) {
        let Some(c) = context.client_info() else { return };
        let called = c.title.filter(|t| !t.trim().is_empty()).unwrap_or(c.name);
        self.client.send_if_modified(|was| {
            !called.is_empty() && *was != called && {
                *was = called;
                true
            }
        });
    }
}

type Doing = tokio::sync::watch::Sender<Option<&'static str>>;

/// It says that it does something until it is dropped.
struct Does(Doing);
impl Does {
    fn say(to: &Doing, what: &'static str) -> Does {
        to.send_replace(Some(what));
        Does(to.clone())
    }
}
impl Drop for Does {
    fn drop(&mut self) {
        self.0.send_replace(None);
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Open {
    /// Absolute path of the project's folder (the one with hardware/parts.json), or of a compiled app (.bin).
    path: String,
    /// Show it in the Kode Emu window, so the person can watch (default true). With false, or where there is no window, it runs unseen.
    window: Option<bool>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Compile {
    /// Absolute path of the project's folder (the one with hardware/parts.json).
    project: String,
    /// The app's folder name in firmware/, when it has several.
    app: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Look {
    /// Include a picture of the 3D table (default true).
    table: Option<bool>,
    /// Include a picture of the Kode Dot's screen (default true).
    screen: Option<bool>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Test {
    /// The steps, in order. Each is an object with one of the kinds the guide lists, such as {"button": "top"}, {"wait": 2}, {"expect": {"body": "cube", "z_mm": {"below": 25}}, "timeout_s": 10} or {"picture": "after"}. Any step may add "say", a short sentence in the person's language telling them what it checks.
    steps: Vec<serde_json::Map<String, Value>>,
    /// Go on from how things are now. By default the app and the table start again first, so that a test always gives the same.
    go_on: Option<bool>,
    /// Emulated seconds left to the app after it starts and before the first step (default 5).
    settle_s: Option<f64>,
    /// Real seconds the whole test may take (default 300).
    timeout_s: Option<f64>,
    /// Regular expressions that no console line may match.
    forbid: Option<Vec<String>>,
    /// Say in `measured` what the processor's time goes in while the steps are played: each task and the busiest functions. Use it when the app is slow or jerky. It needs the app compiled with ESP-IDF on this computer.
    measure: Option<bool>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Log {
    /// Only what came after the event with this number: the `last` of the answer before, to read on from there.
    since: Option<u64>,
    /// Only these kinds, such as ["touch", "closest", "stops"]. Without it, everything but the figures; "table" is where all is, ten times a second, "pictures" how smoothly the window draws, and "all" everything.
    is: Option<Vec<String>>,
    /// The last so many (default 200).
    last: Option<usize>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Design {
    /// Absolute path of the project's folder. Its design is hardware/design/<name>.sc, made with the first change if it has none.
    project: String,
    /// The CAD's tool: skill_reference (how the CAD is used: read it first), find_commands, describe_command, call_command, batch, run_script, inspect_design, measure, body_topology, screenshot.
    tool: String,
    /// What that tool takes, as skill_reference and describe_command say. For example, for call_command: {"id": "component.list", "params": {}}.
    args: Option<serde_json::Map<String, Value>>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Pcb {
    /// Absolute path of the project's folder. Its board is hardware/pcb/<name>.kicad_pro, made with the first change if it has none.
    project: String,
    /// The program's tool: search (how something is done: ask it first), do (reads, makes, places, routes, checks and saves), open (a summary), render (a picture).
    tool: String,
    /// What that tool takes, with no path. For example, for search: {"query": "kelvin.build"}; for do: {"dsl": "autoplace; route all max=60; check"} or {"code": "return kelvin.summary()"}; for render: {"view": "board"}.
    args: Option<serde_json::Map<String, Value>>,
}

#[tool_router]
impl Server {
    #[tool(
        description = "How to make a working invention with a Kode Dot: the project's folder, the parts there are and how to wire them, how to describe what moves, and every kind of test step. Read it before making or changing a project.",
        annotations(title = "Read the guide", read_only_hint = true)
    )]
    async fn guide(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text(agent::guide())])
    }

    #[tool(
        description = "Draw the pieces that move or hold things, and the joints between them, in the CAD that comes with Kode Emu. It runs one of the CAD's own tools on the project's design and saves each change; open then puts the pieces on the table and gives their weights and joints to the physics. Read guide first (its part The design says the names and points that Kode Emu looks for, and The form how to make the pieces look designed, which is part of the job), then the CAD's own guide with tool skill_reference.",
        annotations(title = "Design the pieces", read_only_hint = false, destructive_hint = false)
    )]
    async fn design(&self, Parameters(d): Parameters<Design>) -> CallToolResult {
        self.begin("design", move || {
            let args = Value::Object(d.args.unwrap_or_default());
            let a = crate::design::draw(&PathBuf::from(d.project), &d.tool, &args)?;
            Ok(Done { said: a.said, pictures: a.pictures.into_iter().map(|p| ("design.png".into(), p)).collect() })
        })
        .await
    }

    #[tool(
        description = "Make the project's circuit board, schematic and all, in the program for it that comes with Kode Emu (Kelvin). It runs one of that program's own tools on the project's board, saves each change that adds no error, and says what its checks find. The files are KiCad's, for a person to open there. Read guide first (its part The circuit board), and never write those files by hand.",
        annotations(title = "Make the circuit board", read_only_hint = false, destructive_hint = false)
    )]
    async fn pcb(&self, Parameters(p): Parameters<Pcb>) -> CallToolResult {
        self.begin("pcb", move || {
            let args = Value::Object(p.args.unwrap_or_default());
            let a = crate::pcb::work(&PathBuf::from(p.project), &p.tool, &args)?;
            Ok(Done { said: a.said, pictures: a.pictures.into_iter().map(|p| ("pcb.png".into(), p)).collect() })
        })
        .await
    }

    #[tool(
        description = "Put a project on the emulator's table and turn the Kode Dot on with its compiled app. Call it again after any change to the project's files or to the app. It does not compile (idf.py build does, or the tool compile): with no app yet the table opens all the same, to look at. If something is miswired or missing, it says what. `tests` are the files of the project's own tests: play their steps with `test` after a change.",
        annotations(title = "Open a project", read_only_hint = false, destructive_hint = false)
    )]
    async fn open(&self, Parameters(o): Parameters<Open>) -> CallToolResult {
        let desk = self.desk.clone();
        self.begin("open", move || {
            let path = PathBuf::from(o.path);
            let opened = lock(&desk).open(&path, o.window.unwrap_or(true))?;
            let tests = crate::kode_project::KodeProject::open(&path).and_then(Result::ok).map(|k| k.tests());
            let url = opened["url"].as_str().unwrap_or("").to_string();
            // Until the app runs, or it is known that it will not.
            let until = std::time::Instant::now() + Duration::from_secs(120);
            let how = loop {
                let how = agent::how(&url)?;
                let wrong = how["wrong"].to_string();
                let bare = how["dot"] == "running" && wrong.contains(crate::bridge::NO_APP);
                let not = how["dot"] == "crashed" || wrong.contains("did not install") || bare;
                if !how["app"].is_null() || not || std::time::Instant::now() > until {
                    break how;
                }
                std::thread::sleep(Duration::from_millis(300));
            };
            // With no app to put in, the table is open: that is all there was to do, and `wrong` says the rest.
            let bare = how["wrong"].to_string().contains(crate::bridge::NO_APP);
            let ok = (bare || !how["app"].is_null()) && how["dot"] == "running";
            Ok(Done {
                said: json!({"ok": ok, "notes": opened["notes"], "tests": tests.unwrap_or_default(), "how": how}),
                pictures: vec![],
            })
        })
        .await
    }

    #[tool(
        description = "Compile the project's app where the person chose in Kode Emu's window: on this computer with their ESP-IDF, or in Kode's cloud, in their own Kode account. In the cloud each compilation spends some of their Kode plan, so find the mistakes you can before it. If it answers that nobody is signed in, ask the person to press Sign in at the top right of Kode Emu's window. If the app has errors it gives the file and the line of each. After it, open the project again.",
        annotations(title = "Compile the app", read_only_hint = false, destructive_hint = false)
    )]
    async fn compile(&self, Parameters(c): Parameters<Compile>) -> CallToolResult {
        self.begin("compile", move || {
            let said = crate::cloud::compile(&PathBuf::from(c.project), c.app.as_deref(), |_| {})?;
            Ok(Done { said, pictures: vec![] })
        })
        .await
    }

    #[tool(
        description = "See how the emulator is now: the app running, what each part shows, where each thing on the table is (millimetres, z up) and each servo's angle and effort, what is wrong, the last console lines, and pictures of the 3D table and of the Kode Dot's screen.",
        annotations(title = "Look at the table", read_only_hint = true)
    )]
    async fn look(&self, Parameters(l): Parameters<Look>) -> CallToolResult {
        let desk = self.desk.clone();
        let does = Does::say(&self.does, "look");
        let looked = tokio::task::spawn_blocking(move || {
            let _does = does;
            let url = free(&desk)?.here()?;
            let mut missing = vec![];
            let mut all = vec![];
            type Take = fn(&str) -> Result<Vec<u8>, String>;
            let wanted: [(&str, bool, Take, &str); 2] = [
                ("table", l.table.unwrap_or(true), agent::table, "image/jpeg"),
                ("screen", l.screen.unwrap_or(true), agent::screen, "image/png"),
            ];
            for (name, wanted, take, kind) in wanted {
                if wanted {
                    match take(&url) {
                        Ok(b) => all.extend([ContentBlock::text(format!("Picture: the {name}")), image(&b, kind)]),
                        Err(e) => missing.push(format!("no picture of the {name}: {e}")),
                    }
                }
            }
            // After them: the first picture can take a while, and all goes on meanwhile.
            let mut said = agent::how(&url)?;
            if l.table.unwrap_or(true) {
                agent::drawn(&url, &mut said);
            }
            if !missing.is_empty() {
                said["missing"] = json!(missing);
            }
            all.insert(0, ContentBlock::text(said.to_string()));
            Ok::<_, String>(all)
        })
        .await;
        match looked.unwrap_or_else(|e| Err(e.to_string())) {
            Ok(all) => CallToolResult::success(all),
            Err(e) => wrong(&e),
        }
    }

    #[tool(
        description = "Check that the invention does what it should: play steps (press, tap, wait, move something by hand) and expectations (where a thing must end up, what a servo or a part must do, what the console must say) on the emulator, in front of the person. Answers ok true or false, each check with what was measured, how hard each servo worked, why the app crashed if it did, and the pictures asked for. It can also find memory that the app never gives back, and measure its processor. If it fails, find why, fix the project, open it again and repeat.",
        annotations(title = "Test it", read_only_hint = false, destructive_hint = false)
    )]
    async fn test(&self, Parameters(t): Parameters<Test>) -> CallToolResult {
        let desk = self.desk.clone();
        self.begin("test", move || {
            let url = lock(&desk).here()?;
            let mut scenario = json!({"steps": t.steps, "on": t.go_on.unwrap_or(false)});
            if let Some(s) = t.settle_s {
                scenario["settle_s"] = json!(s);
            }
            if let Some(s) = t.timeout_s {
                scenario["timeout_s"] = json!(s);
            }
            if let Some(f) = t.forbid {
                scenario["forbid"] = json!(f);
            }
            if let Some(m) = t.measure {
                scenario["measure"] = json!(m);
            }
            let said = agent::test(&url, &scenario)?;
            let out = PathBuf::from(said["out"].as_str().unwrap_or(""));
            let shots = said["screenshots"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let pictures = shots.filter_map(|s| Some((s.to_string(), std::fs::read(out.join(s)).ok()?))).collect();
            Ok(Done { said, pictures })
        })
        .await
    }

    #[tool(
        description = "Read what has happened, in order and with its time: what touched what and how fast, what started and stopped moving or tipped over, how near two things came, what a hand or a button did, what the console said, and the pictures that came late. Use it while a test goes on, after one, or to see what the person did. It also keeps the last run when nothing is running.",
        annotations(title = "Read the log", read_only_hint = true)
    )]
    async fn log(&self, Parameters(l): Parameters<Log>) -> CallToolResult {
        let desk = self.desk.clone();
        let wanted = crate::journal::Wanted { since: l.since, is: l.is.unwrap_or_default(), last: l.last };
        let read = tokio::task::spawn_blocking(move || {
            // The desk may be held by a project that is being opened: the log is read all the same.
            let url = desk.try_lock().ok().and_then(|mut d| d.url());
            match url.or_else(|| crate::install::running(None).map(|n| n.url)) {
                Some(url) => agent::log(&url, &wanted),
                None => crate::journal::read_newest(&wanted),
            }
        })
        .await;
        match read.unwrap_or_else(|e| Err(e.to_string())) {
            Ok(said) => CallToolResult::success(vec![ContentBlock::text(said.to_string())]),
            Err(e) => wrong(&e),
        }
    }

    #[tool(
        description = "Get the answer of an open, a design, a pcb, a compile or a test that said it was still going on.",
        annotations(title = "Wait for it", read_only_hint = true)
    )]
    async fn wait(&self) -> CallToolResult {
        self.patiently().await
    }

    #[tool(
        description = "Stop the emulator that was started unseen. The person's own window stays open.",
        annotations(title = "Stop the emulator", read_only_hint = false, destructive_hint = false)
    )]
    async fn close(&self) -> CallToolResult {
        let desk = self.desk.clone();
        let stopped = tokio::task::spawn_blocking(move || Ok(free(&desk)?.close())).await;
        let said = match stopped.unwrap_or_else(|e| Err(e.to_string())) {
            Ok(true) => "stopped",
            Ok(false) => "nothing of mine was running",
            Err(e) => return wrong(&e),
        };
        CallToolResult::success(vec![ContentBlock::text(said)])
    }
}

impl Server {
    /// @work begun, if nothing else is under way, and its answer if it is quick.
    async fn begin(
        &self,
        what: &'static str,
        work: impl FnOnce() -> Result<Done, String> + Send + 'static,
    ) -> CallToolResult {
        {
            let mut now = self.work.lock().await;
            // An answer nobody came for is of no more use.
            if let Some((was, _)) = now.as_ref().filter(|(_, w)| !w.is_finished()) {
                return wrong(&format!("the {was} from before is still going on: call wait for its answer first"));
            }
            let does = Does::say(&self.does, what);
            let work = move || {
                let _does = does;
                work()
            };
            *now = Some((what, tokio::task::spawn_blocking(work)));
        }
        self.patiently().await
    }

    /// The answer of what is under way, or that it goes on.
    async fn patiently(&self) -> CallToolResult {
        let mut now = self.work.lock().await;
        let Some((what, work)) = now.as_mut() else { return wrong("nothing is going on") };
        let Ok(ended) = tokio::time::timeout(PATIENCE, work).await else {
            let said = json!({"still_going_on": what, "next": "call wait to get its answer"});
            return CallToolResult::success(vec![ContentBlock::text(said.to_string())]);
        };
        *now = None;
        match ended.unwrap_or_else(|e| Err(e.to_string())) {
            Ok(done) => {
                let mut all = vec![ContentBlock::text(done.said.to_string())];
                for (name, b) in done.pictures {
                    let kind = if name.ends_with(".png") { "image/png" } else { "image/jpeg" };
                    all.extend([ContentBlock::text(format!("Picture: {name}")), image(&b, kind)]);
                }
                CallToolResult::success(all)
            }
            Err(e) => wrong(&e),
        }
    }
}

fn lock(desk: &std::sync::Mutex<Desk>) -> std::sync::MutexGuard<'_, Desk> {
    desk.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The desk, unless a project is being opened on it.
fn free(desk: &std::sync::Mutex<Desk>) -> Result<std::sync::MutexGuard<'_, Desk>, String> {
    desk.try_lock().map_err(|_| "a project is still being opened: call wait first".to_string())
}

fn image(bytes: &[u8], kind: &str) -> ContentBlock {
    ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(bytes), kind)
}

/// What went wrong, for the AI to read and put right.
fn wrong(e: &str) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(e.to_string())])
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("kode-emu", env!("CARGO_PKG_VERSION")).with_title("Kode Emu"))
            .with_instructions(
                "An emulator of the Kode Dot, a pocket-sized ESP32-P4 device, with the parts wired to it and what they \
                 move in real physics. Use it to make an invention and to prove that it works before anyone buys or \
                 builds anything. Read guide first; then open the project, test it, and look at the pictures. Say that \
                 it works only after a test has passed, and say what the test did not cover.",
            )
    }

    async fn discover(&self, context: RequestContext<RoleServer>) -> Result<DiscoverResult, ErrorData> {
        self.met(&context);
        Ok(DiscoverResult::from_server_info(self.supported_protocol_versions().into_owned(), self.get_info()))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.met(&context);
        // As tool_handler answers it.
        let hints = context.protocol_version().is_some_and(|v| v >= ProtocolVersion::V_2026_07_28);
        Ok(ListToolsResult {
            result_type: Some(ResultType::COMPLETE),
            tools: Self::tool_router().list_all(),
            meta: None,
            next_cursor: None,
            ttl_ms: hints.then_some(0),
            cache_scope: hints.then_some(CacheScope::Public),
        })
    }
}

/// Until the client goes: its exit code.
pub async fn serve() -> i32 {
    let desk = Arc::new(std::sync::Mutex::new(Desk::default()));
    let (does, mut doing) = tokio::sync::watch::channel(None);
    let (client, mut called) = tokio::sync::watch::channel(String::new());
    let server = Server { desk: desk.clone(), work: Arc::default(), does, client };
    // A client that is quit may only send a signal: the emulator goes too.
    let mut stop = crate::run::stopped();
    let code = tokio::select! {
        ended = async {
            let running = server.serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
            if let Some(c) = running.peer().peer_info() {
                let c = c.client_info.clone();
                running.service().client.send_replace(c.title.unwrap_or(c.name));
            }
            tokio::spawn(async move {
                loop {
                    let (client, does) = (called.borrow_and_update().clone(), *doing.borrow_and_update());
                    let _ = tokio::task::spawn_blocking(move || agent::i_am_here(&client, does)).await;
                    let news = async { tokio::select! { n = doing.changed() => n, n = called.changed() => n } };
                    if let Ok(Err(_)) = tokio::time::timeout(agent::AI_SAYS, news).await {
                        return;
                    }
                }
            });
            running.waiting().await.map_err(|e| e.to_string())
        } => match ended {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("kode-emu mcp: {e}");
                1
            }
        },
        _ = stop.changed() => 0,
    };
    crate::design::close();
    crate::pcb::close();
    // One that is still opening holds the desk; its end is its stdin's, closed as this process goes.
    if let Ok(mut d) = desk.try_lock() {
        d.close();
    }
    code
}
