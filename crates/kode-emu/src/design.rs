//! What a project's pieces are drawn with: the CAD, `solidcraft-cli`
//! (tools/get_cad.sh), which kode-emu carries beside itself as it carries
//! MuJoCo. An AI draws with it through [`crate::mcp`], a person in the CAD's
//! own program, and the original is one file either way:
//!
//! ```text
//! hardware/design/<name>.sc         the original
//! hardware/models/<part>.stl, .glb  taken from it: what is touched, what is seen
//! hardware/physics/design.xml       taken from it: weights, joints, what touches
//! hardware/physics/scene.xml        written by hand, and includes design.xml
//! ```
//!
//! What is taken from the design is made again as the project is opened, when
//! the design has changed since. A project whose scene.xml does not include
//! design.xml keeps what it has: its files are somebody's own.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use roxmltree::{Document, Node};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use crate::open::{name, said, Said};

const DESIGNS: &str = "hardware/design";
const MODELS: &str = "hardware/models";
const PHYSICS: &str = "hardware/physics";
/// Counts up when what is made of a design changes: all of them are made again.
const MAKER: u32 = 3;

// ---- the CAD, running -------------------------------------------------------

/// The CAD beside this program, or the one tools/get_cad.sh left in the checkout.
fn program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("KODE_CAD") {
        return Some(p.into());
    }
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/cad/solidcraft-cli");
    [me.with_file_name("solidcraft-cli"), checkout].into_iter().find(|p| p.is_file())
}

/// A picture, or the words of an answer.
pub struct Answer {
    pub said: Value,
    pub pictures: Vec<Vec<u8>>,
}

/// The CAD with one design open. It ends as this is dropped.
struct Cad {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    asked: u64,
    file: PathBuf,
    /// The file as it was last read or written here: another print, and
    /// somebody else has changed it.
    print: String,
}

impl Drop for Cad {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Cad {
    /// With @file open, or a new design that will be @file, of the project in @root.
    fn open(root: &Path, file: &Path) -> Result<Cad, String> {
        let program = program().ok_or("this kode-emu has no CAD beside it (tools/get_cad.sh fetches it)")?;
        let mut run = Command::new(program);
        run.args(["mcp", "--headless", "--structured", "--compact", "--allow-path"]).arg(root);
        let library = library();
        if library.is_dir() {
            run.arg("--allow-path").arg(library);
        }
        let mut child = run
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the CAD did not start: {e}"))?;
        let to = child.stdin.take().expect("piped");
        let from = BufReader::new(child.stdout.take().expect("piped"));
        let mut cad = Cad { child, to, from, asked: 0, file: file.into(), print: String::new() };
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "kode-emu", "version": env!("CARGO_PKG_VERSION")}});
        cad.ask("initialize", &hello)?;
        cad.tell(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        if file.is_file() {
            cad.run("doc.open", json!({"path": file}))?;
            cad.print = print_of(file);
        } else {
            let title = file.file_stem().unwrap_or_default().to_string_lossy();
            cad.run("file.new", json!({"name": title}))?;
        }
        Ok(cad)
    }

    fn tell(&mut self, m: &Value) -> Result<(), String> {
        writeln!(self.to, "{m}").and_then(|()| self.to.flush()).map_err(|e| format!("the CAD has stopped: {e}"))
    }

    fn ask(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        self.tell(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut line = String::new();
        loop {
            line.clear();
            match self.from.read_line(&mut line) {
                Ok(0) => return Err("the CAD has stopped".into()),
                Err(e) => return Err(format!("the CAD has stopped: {e}")),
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
    fn tool(&mut self, tool: &str, args: &Value) -> Result<Answer, String> {
        let r = self.ask("tools/call", &json!({"name": tool, "arguments": args}))?;
        let content = r["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        if r["isError"] == json!(true) {
            let words: Vec<&str> = content.iter().filter_map(|c| c["text"].as_str()).collect();
            return Err(words.join("\n"));
        }
        let picture = |c: &Value| base64::engine::general_purpose::STANDARD.decode(c["data"].as_str()?).ok();
        let mut said = r["structuredContent"]["result"].clone();
        if let Some(notes) = r["structuredContent"].get("notes").filter(|_| said.is_object()) {
            said["notes"] = notes.clone();
        }
        if said.is_null() {
            let words: Vec<&str> = content.iter().filter_map(|c| c["text"].as_str()).collect();
            said = json!(words.join("\n"));
        }
        Ok(Answer { said, pictures: content.iter().filter_map(picture).collect() })
    }

    fn run(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.tool("call_command", &json!({"id": command, "params": params})).map(|a| a.said)
    }

    /// The design written, if it has changed: without what it has worked out,
    /// which any program works out again and is most of its size.
    fn save(&mut self) -> Result<bool, String> {
        let now = self
            .tool("inspect_design", &json!({"bodies": false, "joints": false, "sketches": false, "timeline": false}))?;
        if now.said["dirty"] != json!(true) {
            return Ok(false);
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let file = self.file.clone();
        // It keeps the one before beside it: the project does not need it.
        let before = file.with_extension("sc.bak");
        let theirs = before.exists();
        self.run("file.save", json!({"path": file, "cache": false, "overwrite": true}))?;
        if !theirs {
            let _ = std::fs::remove_file(before);
        }
        self.print = print_of(&self.file);
        Ok(true)
    }
}

/// The one of whoever draws, kept between one call and the next.
static DRAWING: Mutex<Option<Cad>> = Mutex::new(None);

fn drawing() -> MutexGuard<'static, Option<Cad>> {
    DRAWING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The CAD with @file open: the one there was, unless the file has changed under it.
fn with<'a>(on: &'a mut Option<Cad>, root: &Path, file: &Path) -> Result<&'a mut Cad, String> {
    let good = |c: &mut Cad| c.file == file && c.print == print_of(file) && matches!(c.child.try_wait(), Ok(None));
    if !on.as_mut().is_some_and(good) {
        *on = None;
        *on = Some(Cad::open(root, file)?);
    }
    Ok(on.as_mut().expect("just opened"))
}

fn print_of(file: &Path) -> String {
    std::fs::read(file).map(|b| hex(&b)).unwrap_or_default()
}

fn hex(b: &[u8]) -> String {
    Sha1::digest(b).iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

// ---- drawing ----------------------------------------------------------------

/// What would leave the CAD with another design than the project's.
const ELSEWHERE: [&str; 8] = [
    "doc.open",
    "doc.new",
    "file.new",
    "file.save",
    "file.save_as",
    "file.save_all",
    "document.activate",
    "document.close",
];

/// Kode's own things, drawn: `servo.sc` and its like.
fn library() -> PathBuf {
    let at = crate::files::home().join("library");
    at.canonicalize().unwrap_or(at)
}

/// @args with each `"path": "kode:servo"` as that file of @library's, called
/// the same if it has no name: so it is left out of the table and the physics.
fn from_library(args: &mut Value, library: &Path) {
    match args {
        Value::Array(all) => all.iter_mut().for_each(|a| from_library(a, library)),
        Value::Object(all) => {
            let asked = all.get("path").and_then(Value::as_str).filter(|p| p.starts_with(KODES)).map(str::to_string);
            if let Some(what) = asked {
                let file = library.join(format!("{}.sc", &what[KODES.len()..]));
                all.insert("path".into(), json!(file));
                all.entry("name").or_insert(json!(what));
            }
            if let Some(Value::String(script)) = all.get_mut("source") {
                *script = in_script(script, library);
            }
            all.values_mut().for_each(|a| from_library(a, library));
        }
        _ => {}
    }
}

/// The same in a script: `insert_design({path: "kode:servo"})`.
fn in_script(script: &str, library: &Path) -> String {
    static PATH: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let path = PATH.get_or_init(|| {
        regex::Regex::new(r#"(["']?)path["']?\s*:\s*["'`]kode:([a-z0-9-]+)["'`]"#).expect("a good pattern")
    });
    let named = |at: usize, end: usize| {
        let from = script[..at].rfind('{').unwrap_or(0);
        let to = script[end..].find('}').map_or(script.len(), |n| end + n);
        let name = regex::Regex::new(r#"\bname["']?\s*:"#).expect("a good pattern");
        name.is_match(&script[from..to])
    };
    let put = |c: &regex::Captures| {
        let all = c.get(0).expect("it is all of it");
        let name = if named(all.start(), all.end()) { String::new() } else { format!(r#", name: "{KODES}{}""#, &c[2]) };
        format!("path: {}{name}", json!(library.join(format!("{}.sc", &c[2]))))
    };
    path.replace_all(script, put).into_owned()
}

/// Tool @tool of the CAD on Kode's own @part, to look at it and measure it:
/// nothing is kept, neither there nor in the project.
fn draw_kodes(part: &str, tool: &str, args: &Value) -> Result<Answer, String> {
    let short = part.strip_prefix(KODES).unwrap_or(part);
    let from = library().join(format!("{short}.sc"));
    if !short.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || !from.is_file() {
        let mut drawn: Vec<String> = std::fs::read_dir(library())
            .into_iter()
            .flatten()
            .filter_map(|f| f.ok()?.file_name().to_str()?.strip_suffix(".sc").map(|n| format!("{KODES}{n}")))
            .collect();
        drawn.sort();
        return Err(format!("{part} is not drawn in Kode's library, only {}", drawn.join(", ")));
    }
    let at = Work(std::env::temp_dir().join(format!("kode-emu-part-{}", std::process::id())));
    std::fs::create_dir_all(&at.0).map_err(|e| e.to_string())?;
    let root = at.0.canonicalize().map_err(|e| e.to_string())?;
    let copy = root.join(format!("{short}.sc"));
    std::fs::copy(&from, &copy).map_err(|e| format!("{}: {e}", from.display()))?;
    Cad::open(&root, &copy)?.tool(tool, args)
}

/// Tool @tool of the CAD on the design of the project in @root, and the design
/// saved if that changed it.
pub fn draw(root: &Path, tool: &str, args: &Value) -> Result<Answer, String> {
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    if !root.is_dir() {
        return Err(format!("{} is not a project's folder", root.display()));
    }
    let steps = args["commands"].as_array().into_iter().flatten().filter_map(|c| c["command"].as_str());
    let mut asked = steps.chain(args["id"].as_str()).chain(args["command"].as_str());
    if let Some(c) = asked.find(|c| ELSEWHERE.contains(c)) {
        return Err(format!(
            "{c} is not needed here: the project's design is the one open, and each change to it is saved"
        ));
    }
    if ["open", "save", "new_design"].contains(&tool) {
        return Err(format!(
            "{tool} is not needed here: the project's design is the one open, and each change to it is saved"
        ));
    }
    if let Some(part) = args["in"].as_str() {
        let mut args = args.clone();
        args.as_object_mut().expect("it has a part in it").remove("in");
        return draw_kodes(part, tool, &args);
    }
    let file = match original(&root)? {
        Some(f) => f,
        None => root.join(DESIGNS).join(format!("{}.sc", name(&root))),
    };
    let mut on = drawing();
    let cad = with(&mut on, &root, &file)?;
    let mut args = args.clone();
    from_library(&mut args, &library());
    let mut answer = cad.tool(tool, &args);
    // A tool can fail and leave the design changed, and says so.
    let saved = cad.save();
    if let Ok(a) = &mut answer {
        if saved? && a.said.is_object() {
            a.said["saved"] = json!(file.strip_prefix(&root).unwrap_or(&file));
        }
    }
    answer
}

/// The project's design: the one its design.xml was made from, or the only one.
fn original(root: &Path) -> Result<Option<PathBuf>, String> {
    let dir = root.join(DESIGNS);
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    all.retain(|p| p.extension().is_some_and(|x| x == "sc"));
    all.sort();
    if let [one] = all.as_slice() {
        return Ok(Some(one.clone()));
    }
    let made = std::fs::read_to_string(root.join(PHYSICS).join("design.xml")).unwrap_or_default();
    let from = made.split("made from ../design/").nth(1).and_then(|r| r.split(", ").next()).map(|f| dir.join(f));
    let named = dir.join(format!("{}.sc", name(root)));
    match from.into_iter().chain([named]).find(|p| all.contains(p)) {
        Some(p) => Ok(Some(p)),
        None if all.is_empty() => Ok(None),
        None => Err(format!("{DESIGNS} has several designs, and one is the original: call it {}.sc", name(root))),
    }
}

/// `kode-emu design`: its exit code.
pub fn command(project: &Path, tool: Option<&str>, args: &str, picture: &Path) -> std::process::ExitCode {
    let done = || -> Result<(), String> {
        let Some(tool) = tool else {
            let kode = crate::kode_project::KodeProject::open(project)
                .ok_or_else(|| format!("{} is not a Kode project: it has no hardware/parts.json", project.display()))?
                .map_err(|e| e.to_string())?;
            let mut notes = vec![];
            refresh(kode.root(), &kode.turns(), &mut notes);
            for n in notes {
                eprintln!("kode-emu: {n}");
            }
            return Ok(());
        };
        let args = serde_json::from_str(args).map_err(|e| format!("what it takes is not JSON: {e}"))?;
        let answer = draw(project, tool, &args)?;
        match answer.said.as_str() {
            Some(s) => println!("{s}"),
            None => println!("{:#}", answer.said),
        }
        for p in &answer.pictures {
            std::fs::write(picture, p).map_err(|e| format!("{}: {e}", picture.display()))?;
            eprintln!("kode-emu: a picture in {}", picture.display());
        }
        Ok(())
    };
    let done = done();
    // A static is not dropped: the CAD would be left running.
    drop(drawing().take());
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kode-emu: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The CAD, if there is one running, ended.
pub fn close() {
    if let Ok(mut d) = DRAWING.try_lock() {
        d.take();
    }
}

// ---- what is taken from it ----------------------------------------------------

/// Which of a project's parts turns what: by the part's id.
#[derive(Default)]
pub struct Turns {
    pub servos: Vec<String>,
    pub motors: Vec<String>,
    /// The printed ones, and the file of each for the slicer, from hardware/.
    pub prints: Vec<(String, String)>,
}

/// What is taken from the design of the project in @root, made again if the
/// design, or who turns it, has changed since. What to know of it goes in @notes.
pub fn refresh(root: &Path, turns: &Turns, notes: &mut Vec<Said>) {
    let scene = root.join(PHYSICS).join("scene.xml");
    let by_hand = std::fs::read_to_string(&scene).ok();
    if by_hand.as_ref().is_some_and(|s| !s.contains("design.xml")) {
        return;
    }
    let file = match original(root) {
        Ok(Some(f)) => f,
        Ok(None) => return,
        Err(e) => {
            return notes.push(
                said!("The pieces were not taken from their design: {0}", e)
                    .plainly("The pieces may not be those of the last design"),
            )
        }
    };
    let elsewhere = by_hand.as_deref().map(actuated).unwrap_or_default();
    let print = hex(format!(
        "{MAKER} {} {:?} {:?} {:?} {elsewhere:?}",
        print_of(&file),
        turns.servos,
        turns.motors,
        turns.prints
    )
    .as_bytes());
    let made = root.join(PHYSICS).join("design.xml");
    // Nor is one of the design's pieces without its file for the slicer.
    let whole = |m: &str| {
        let lost = |(id, file): &&(String, String)| {
            m.contains(&format!(r#"<mesh name="{id}" "#)) && !root.join("hardware").join(file).is_file()
        };
        m.contains(&print) && !turns.prints.iter().any(|p| lost(&p))
    };
    if std::fs::read_to_string(&made).is_ok_and(|m| whole(&m)) {
        return;
    }
    eprintln!("kode-emu: taking the pieces from {}", name(&file));
    // The one that is drawing has it open already; another goes as this ends.
    let mut on = drawing();
    let mut own = None;
    let on = if on.is_some() { &mut *on } else { &mut own };
    match with(on, root, &file).and_then(|cad| take(cad, root, turns, &elsewhere, &print)) {
        Ok(more) => {
            notes.extend(more.into_iter().map(|w| said!("In the design: {0}", w)));
            if by_hand.is_none() {
                if let Err(e) = std::fs::write(&scene, SCENE) {
                    notes.push(
                        said!("The pieces were not taken from their design: {0}", e)
                            .plainly("The pieces may not be those of the last design"),
                    );
                }
            }
        }
        Err(e) => notes.push(
            said!("The pieces were not taken from their design: {0}", e)
                .plainly("The pieces may not be those of the last design"),
        ),
    }
}

/// The scene of a project that has none yet.
const SCENE: &str = r#"<!-- What is on the table. The design's pieces are in design.xml, which Kode Emu makes: change the design, not that.
     What the design does not have goes here: a track, something to pick up. Metres, kg, rad, z up. -->
<mujoco model="scene">
  <include file="design.xml"/>
  <option timestep="0.0005" integrator="implicitfast" cone="elliptic"/>
  <worldbody>
    <geom name="table" type="plane" size="6 6 .01"/>
    <light directional="true" pos="-0.25 -0.45 0.6" dir="0.4 0.7 -1"/>
  </worldbody>
</mujoco>
"#;

/// Where a servo's shortest and longest pulse take a joint with the limits
/// @range: from its lower limit, the 180 degrees that a servo has. A joint that
/// ends before is a stop that the servo pushes on.
fn pulses(range: &str) -> String {
    let ends: Vec<f64> = range.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    match ends[..] {
        [from, to] if (to - from - std::f64::consts::PI).abs() > 0.01 => nums(&[from, from + std::f64::consts::PI]),
        _ => range.into(),
    }
}

/// The actuators a scene written by hand has: the design's leave them alone.
fn actuated(scene: &str) -> BTreeSet<String> {
    let Ok(d) = Document::parse(scene) else { return BTreeSet::new() };
    let all = d.descendants().filter(|n| n.has_tag_name("actuator")).flat_map(|n| n.children());
    all.filter_map(|n| n.attribute("name").map(str::to_string)).collect()
}

/// Everything made anew, or nothing touched. What to know of it.
fn take(
    cad: &mut Cad,
    root: &Path,
    turns: &Turns,
    elsewhere: &BTreeSet<String>,
    print: &str,
) -> Result<Vec<String>, String> {
    let io = |e: std::io::Error| e.to_string();
    // The CAD writes in the project's folder only.
    let work = Work(root.join(DESIGNS).join(format!(".taking-{}", std::process::id())));
    std::fs::create_dir_all(&work.0).map_err(io)?;
    let out = cad.run("file.export_mjcf", json!({"path": work.0.join("d.xml")}))?;
    let components = cad.run("component.list", json!({"bodies": true}))?;
    let joints = cad.run("joint.list", json!({}))?;
    let xml = std::fs::read_to_string(work.0.join("d.xml")).map_err(io)?;
    let xml = joints_called(&xml, &joints);
    let doc = Document::parse(&xml).map_err(|e| e.to_string())?;
    let file = name(&cad.file);
    let mut made = Made::new(&components, &joints, turns, elsewhere);
    let world = doc.descendants().find(|n| n.has_tag_name("worldbody")).ok_or("the CAD wrote no bodies")?;
    made.place(world, &Pose::NONE);

    let models = root.join(MODELS);
    for (to, bodies) in &made.pieces {
        let stl = json!({"path": work.0.join(format!("{to}.stl")), "bodies": bodies, "chord": 0.05, "flat_faces": "compact", "curved_faces": "chord"});
        cad.run("file.export", stl)?;
        // Finer: this one is looked at.
        let glb =
            json!({"path": work.0.join(format!("{to}.glb")), "bodies": bodies, "chord": 0.005, "hierarchy": false});
        cad.run("file.export", glb)?;
        // Finer than the physics', for the slicer.
        if turns.prints.iter().any(|p| p.0 == *to && p.1.ends_with(".3mf")) {
            let print = json!({"path": work.0.join(format!("{to}.3mf")), "bodies": bodies, "chord": 0.01, "flat_faces": "compact", "curved_faces": "chord"});
            cad.run("file.export", print)?;
        }
    }
    // Each on its own core: a piece full of holes takes seconds.
    let stls = made.solid.iter().map(|p| Ok((p.clone(), std::fs::read(work.0.join(format!("{p}.stl"))).map_err(io)?)));
    let stls = stls.collect::<Result<Vec<_>, String>>()?;
    let touches: Vec<_> = std::thread::scope(|on| {
        let all: Vec<_> = stls.iter().map(|(_, stl)| on.spawn(|| crate::touch::shapes(stl))).collect();
        all.into_iter()
            .map(|t| t.join().map_err(|_| "a piece could not be cut into convex ones"))
            .collect::<Result<_, _>>()
    })?;
    for ((piece, _), touch) in stls.iter().zip(touches) {
        made.shapes.insert(piece.clone(), touch);
        // How it slides, if its material says so.
        let body = cad.tool("measure", &json!({"body": made.pieces[piece][0]}))?.said["bodies"][0].take();
        if let Some(m) = body["material"].as_str() {
            if let Some(f) =
                cad.run("material.inspect", json!({"material": m}))?["contact"]["dynamic_friction"].as_f64()
            {
                made.slides.insert(piece.clone(), f);
            }
        }
    }
    let text = made.design(&doc, &file, print)?;
    std::fs::create_dir_all(&models).map_err(io)?;
    std::fs::create_dir_all(root.join(PHYSICS)).map_err(io)?;
    for to in made.pieces.keys() {
        for x in ["stl", "glb"] {
            std::fs::rename(work.0.join(format!("{to}.{x}")), models.join(format!("{to}.{x}"))).map_err(io)?;
        }
    }
    for (id, file) in &turns.prints {
        let from = work.0.join(format!("{id}.3mf"));
        // Only into the project's own folder for them.
        let inside = Path::new(file).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if from.is_file() && inside {
            let to = root.join("hardware").join(file);
            std::fs::create_dir_all(to.parent().expect("it is in hardware/")).map_err(io)?;
            std::fs::rename(from, to).map_err(io)?;
        }
    }
    for (from, to) in &made.touches {
        std::fs::rename(work.0.join(from), models.join(to)).map_err(io)?;
    }
    std::fs::write(root.join(PHYSICS).join("design.xml"), text).map_err(io)?;

    // The CAD's own warnings, but those of its meshes' shape and what is said another way here.
    let of_mesh = |w: &str| {
        ["smallest angle", "shaping stopped", "triangles lie off", "collision mesh of"].iter().any(|m| w.contains(m))
    };
    let loose = |w: &str| w.contains("fixed where it is") || (w.contains("has no mass") && made.weighs(w));
    let said = out["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut notes: Vec<String> =
        said.filter(|w| !of_mesh(w) && !loose(w) && !made.of_kodes(w)).map(str::to_string).collect();
    notes.append(&mut made.notes);
    Ok(notes)
}

/// A folder of passing files.
struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---- the design as MuJoCo takes it ---------------------------------------------

/// A place and a turn: x' = r x + p, r by rows.
#[derive(Clone, Copy, Debug)]
struct Pose {
    p: [f64; 3],
    r: [[f64; 3]; 3],
}

impl Pose {
    const NONE: Pose = Pose { p: [0.0; 3], r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };

    /// Of an element with `pos` and `xyaxes`, which is how the CAD writes them.
    fn of(n: Node) -> Pose {
        let nums = |a: &str| -> Vec<f64> {
            n.attribute(a).unwrap_or("").split_whitespace().filter_map(|v| v.parse().ok()).collect()
        };
        let mut pose = Pose::NONE;
        if let [x, y, z] = nums("pos")[..] {
            pose.p = [x, y, z];
        }
        if let [a, b, c, d, e, f] = nums("xyaxes")[..] {
            let z = [b * f - c * e, c * d - a * f, a * e - b * d];
            pose.r = [[a, d, z[0]], [b, e, z[1]], [c, f, z[2]]];
        }
        pose
    }

    fn turn(&self, v: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| (0..3).map(|k| self.r[i][k] * v[k]).sum())
    }

    /// This, and in it @o.
    fn then(&self, o: &Pose) -> Pose {
        let p = self.turn(o.p);
        let r = std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| self.r[i][k] * o.r[k][j]).sum()));
        Pose { p: std::array::from_fn(|i| self.p[i] + p[i]), r }
    }

    fn back(&self) -> Pose {
        let r = std::array::from_fn(|i| std::array::from_fn(|j| self.r[j][i]));
        let back = Pose { p: [0.0; 3], r };
        let p = back.turn(self.p);
        Pose { p: p.map(|v| -v), r }
    }
}

impl std::fmt::Display for Pose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = &self.r;
        let axes = [r[0][0], r[1][0], r[2][0], r[0][1], r[1][1], r[2][1]];
        write!(f, r#"pos="{}" xyaxes="{}""#, nums(&self.p), nums(&axes))
    }
}

/// As few digits as say it to a millionth, and no -0.
fn nums(v: &[f64]) -> String {
    let one = |x: &f64| {
        let s = format!("{x:.7}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".to_string()
        } else {
            s.to_string()
        }
    };
    v.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// A name as the CAD writes it in its files: letters, digits and _.
fn plain(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Whether a joint is called as a part: Left Wheel is left-wheel.
fn same(part: &str, joint: &str) -> bool {
    let bare = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    bare(part) == bare(joint)
}

/// How a component's name starts when it is one of Kode's own things.
const KODES: &str = "kode:";

/// What @is finds for a name the CAD wrote, or for it without the _2, _3… that
/// it adds to one another thing has, a joint's or a point's too.
fn found<T>(written: &str, is: impl Fn(&str) -> Option<T>) -> Option<T> {
    let written = plain(written);
    is(&written).or_else(|| {
        let (name, count) = written.rsplit_once('_')?;
        count.parse::<u32>().ok().and_then(|_| is(name))
    })
}

/// @xml with its joints called as in the design, where the CAD writes `servo_door`
/// for servo-door: a scene written by hand goes by that name.
fn joints_called(xml: &str, joints: &Value) -> String {
    let names = joints["joints"].as_array().into_iter().flatten().filter_map(|j| j["name"].as_str());
    let as_drawn: BTreeMap<String, &str> = names.map(|n| (plain(n), n)).collect();
    let Ok(doc) = Document::parse(xml) else { return xml.into() };
    let mut taken = BTreeSet::new();
    let mut new = BTreeMap::new();
    for n in doc.descendants().filter(|n| n.has_tag_name("joint") && n.has_attribute("type")) {
        let Some(written) = n.attribute("name") else { continue };
        let called = found(written, |n| as_drawn.get(n).copied()).filter(|c| !taken.contains(c)).unwrap_or(written);
        taken.insert(called);
        new.insert(written, called);
    }
    let mut out = xml.to_string();
    // From the end, so that what is before stays where it was.
    let says = |tag: &str, a: &str| a.starts_with("joint") || (tag == "joint" && a == "name");
    let nodes: Vec<Node> = doc.descendants().filter(Node::is_element).collect();
    let mut at: Vec<(std::ops::Range<usize>, &str)> = nodes
        .iter()
        .flat_map(|n| n.attributes().filter(|a| says(n.tag_name().name(), a.name())))
        .filter_map(|a| Some((a.range_value(), *new.get(a.value())?)))
        .collect();
    at.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    for (r, called) in at {
        out.replace_range(r, &escaped(called));
    }
    out
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

struct Component {
    name: String,
    /// One of Kode's own things, there to see how the rest fits.
    kodes_own: bool,
    /// Placed once, and there it stays.
    fixed: bool,
    bodies: Vec<String>,
}

struct Made<'a> {
    components: Vec<Component>,
    /// Points of the design marked for a robot: as the CAD writes them, and as they are called.
    frames: BTreeMap<String, String>,
    /// The placements that stay where they are.
    fixed: BTreeSet<String>,
    turns: &'a Turns,
    elsewhere: &'a BTreeSet<String>,
    /// Each piece's file, and the bodies in it.
    pieces: BTreeMap<String, Vec<String>>,
    /// Shapes to touch with: the CAD's file, and the name it is kept with.
    touches: BTreeMap<String, String>,
    /// The pieces that touch as they are, with no simpler shape given in the CAD,
    /// and what each does it with, when its hull will not do.
    solid: BTreeSet<String>,
    shapes: BTreeMap<String, Vec<Vec<[f64; 3]>>>,
    /// The friction of those whose material has one.
    slides: BTreeMap<String, f64>,
    /// Where each mesh is drawn, for the design's own coordinates.
    placed: BTreeMap<String, Pose>,
    /// Bodies that Kode's own things give a weight to, as the CAD writes them.
    weighed: BTreeSet<String>,
    called: BTreeSet<String>,
    notes: Vec<String>,
}

impl<'a> Made<'a> {
    fn new(components: &Value, joints: &Value, turns: &'a Turns, elsewhere: &'a BTreeSet<String>) -> Made<'a> {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let fixed: BTreeSet<i64> = list(&joints["fixed"]).iter().filter_map(Value::as_i64).collect();
        let all = list(&components["components"]);
        // The CAD holds a loose assembly by one of its parts, and calls that fixed too: what is grounded says so.
        let is_fixed =
            |o: &Value| o["grounded"] == json!(true) && o["id"].as_i64().is_none_or(|id| fixed.contains(&id));
        let grounded = all.iter().flat_map(|c| list(&c["occurrences"])).filter(is_fixed);
        let still = grounded.map(|o| plain(&text(&o["name"]))).collect();
        Made {
            components: all
                .iter()
                .map(|c| Component {
                    name: text(&c["name"]),
                    // It, or what it is a piece of: a motor comes in as many.
                    kodes_own: std::iter::successors(Some(c), |c| all.iter().find(|p| p["id"] == c["parent"]))
                        .any(|c| text(&c["name"]).starts_with(KODES)),
                    bodies: list(&c["bodies"]).iter().map(text).collect(),
                    fixed: matches!(&list(&c["occurrences"])[..], [o] if is_fixed(o)),
                })
                .collect(),
            frames: list(&joints["origins"]).iter().map(|o| text(&o["name"])).map(|n| (plain(&n), n)).collect(),
            fixed: still,
            turns,
            elsewhere,
            pieces: BTreeMap::new(),
            touches: BTreeMap::new(),
            solid: BTreeSet::new(),
            shapes: BTreeMap::new(),
            slides: BTreeMap::new(),
            placed: BTreeMap::new(),
            weighed: BTreeSet::new(),
            called: BTreeSet::new(),
            notes: vec![],
        }
    }

    /// Whether the CAD's warning @w is of one of Kode's own things.
    fn of_kodes(&self, w: &str) -> bool {
        let of = |n: &str| w.contains(&format!("`{n}`"));
        self.components.iter().filter(|c| c.kodes_own).any(|c| of(&c.name) || c.bodies.iter().any(|b| of(b)))
    }

    /// Whether the CAD's warning @w, that something has no weight, is of
    /// something that one of Kode's own things gives it to.
    fn weighs(&self, w: &str) -> bool {
        self.weighed.iter().any(|b| w.contains(&format!("`{b}`")))
    }

    /// The component a name of the CAD's files is of: the CAD adds _2, _3… to a name taken.
    fn component(&self, written: &str) -> Option<&Component> {
        // The design itself is called as its file, and a piece in it may be too: that one has the bodies.
        found(written, |n| {
            let called = || self.components.iter().filter(|c| plain(&c.name) == n);
            called().find(|c| !c.bodies.is_empty()).or_else(|| called().next())
        })
    }

    fn design(&mut self, doc: &Document, file: &str, print: &str) -> Result<String, String> {
        let root = doc.root_element();
        let part = |tag: &str| root.children().find(|n| n.has_tag_name(tag));
        let world = part("worldbody").ok_or("the CAD wrote no bodies")?;
        let mut bodies = String::new();
        self.inside(world, 2, &mut bodies);
        let mut asset = String::new();
        for p in self.pieces.keys() {
            let _ = writeln!(asset, r#"    <mesh name="{p}" file="{p}.stl" scale="0.001 0.001 0.001"/>"#);
        }
        for (p, shapes) in &self.shapes {
            for (n, corners) in shapes.iter().enumerate() {
                let corners: Vec<f64> = corners.iter().flatten().map(|v| v * 0.001).collect();
                let _ = writeln!(asset, r#"    <mesh name="{p}-touch-{}" vertex="{}"/>"#, n + 1, nums(&corners));
            }
        }
        for t in self.touches.values() {
            let _ = writeln!(asset, r#"    <mesh name="{0}" file="{0}.stl"/>"#, t.trim_end_matches(".stl"));
        }
        let mut moved = String::new();
        let joints: Vec<Node> =
            doc.descendants().filter(|n| n.has_tag_name("joint") && n.has_attribute("type")).collect();
        let is = |all: &[String], j: &str| all.iter().find(|p| same(p, j)).cloned();
        for j in &joints {
            let written = j.attribute("name").unwrap_or("");
            let called = escaped(written);
            let effort = doc
                .descendants()
                .find(|n| n.has_tag_name("motor") && n.attribute("joint") == Some(written))
                .and_then(|n| n.attribute("ctrlrange"));
            if let Some(p) = is(&self.turns.servos, written).filter(|p| !self.elsewhere.contains(p)) {
                let Some(range) = j.attribute("range") else {
                    self.notes.push(format!("the joint {p} has no limits, and a servo's say where its shortest and its longest pulse take it"));
                    continue;
                };
                let range = pulses(range);
                let force = effort.unwrap_or("-0.1765 0.1765");
                let _ = writeln!(
                    moved,
                    r#"    <position name="{0}" joint="{called}" kp="1.2" ctrlrange="{range}" forcerange="{force}"/>"#,
                    escaped(&p)
                );
            } else if let Some(p) = is(&self.turns.motors, written).filter(|p| !self.elsewhere.contains(p)) {
                let _ = writeln!(moved, r#"    <motor name="{}" joint="{called}"/>"#, escaped(&p));
            }
        }
        // Gears and loops, as the CAD writes them.
        let ties = part("equality").map(|n| format!("  {}\n", &doc.input_text()[n.range()])).unwrap_or_default();
        if !ties.is_empty() && ties.contains("body1") {
            self.notes.push(
                "a loop of joints is held by the bodies' names in the design: give no two pieces the same".into(),
            );
        }
        Ok(format!(
            "<!-- Kode Emu makes this, made from ../design/{file}, {print}: change the design, not this.\n     \
             What else is on the table goes in scene.xml. Metres, kg, rad. -->\n\
             <mujoco>\n  <compiler meshdir=\"../models\" angle=\"radian\" autolimits=\"true\"/>\n  \
             <asset>\n{asset}  </asset>\n  <worldbody>\n{bodies}  </worldbody>\n{ties}  <actuator>\n{moved}  </actuator>\n</mujoco>\n"
        ))
    }

    /// Which pieces there are, and where each is first drawn: the files kept
    /// have the design's own coordinates, not those of the piece.
    fn place(&mut self, at: Node, pose: &Pose) {
        for n in at.children() {
            if n.has_tag_name("body") {
                self.place(n, &pose.then(&Pose::of(n)));
            } else if let Some(mesh) = n.attribute("mesh").filter(|_| n.has_tag_name("geom")) {
                self.placed.entry(mesh.into()).or_insert_with(|| pose.then(&Pose::of(n)));
                let kodes_own = at.attribute("name").and_then(|b| self.component(b)).is_some_and(|c| c.kodes_own);
                let touches = n.attribute("contype") != Some("0");
                if let Some((piece, bodies)) = self.piece(mesh).filter(|_| !kodes_own && !mesh.ends_with("-collision"))
                {
                    self.pieces.insert(piece.clone(), bodies);
                    if touches {
                        self.solid.insert(piece);
                    }
                }
            }
        }
    }

    /// The piece that one of the CAD's meshes draws, and the bodies in it.
    fn piece(&self, mesh: &str) -> Option<(String, Vec<String>)> {
        // The CAD calls them d-<component>.
        let of = mesh.strip_prefix("d-").unwrap_or(mesh);
        let found = if of == "base" && self.component(of).is_none() {
            self.components.first().map(|c| ("base".to_string(), c.bodies.clone()))
        } else {
            self.component(of).map(|c| (of_part(&c.name), c.bodies.clone()))
        };
        found.filter(|(_, b)| !b.is_empty())
    }

    /// What is in @at, body or world, written @deep.
    fn inside(&mut self, at: Node, deep: usize, out: &mut String) {
        // One of Kode's own things, there to see how the rest fits: its site
        // draws it and gives it its weight.
        let kodes_own = at.attribute("name").and_then(|n| self.component(n)).is_some_and(|c| c.kodes_own);
        let pad = "  ".repeat(deep);
        let world = at.has_tag_name("worldbody");
        for n in at.children().filter(Node::is_element) {
            match n.tag_name().name() {
                "body" => {
                    let written = n.attribute("name").unwrap_or("").to_string();
                    // What a motor is made of is of no use here.
                    let empty = |n: Node| !n.descendants().any(|d| d.has_tag_name("joint") || d.has_tag_name("site"));
                    let kodes = |n: Node| {
                        let mut all = n.descendants().filter(|d| d.has_tag_name("body"));
                        all.all(|d| d.attribute("name").and_then(|b| self.component(b)).is_some_and(|c| c.kodes_own))
                    };
                    if empty(n) && kodes(n) {
                        continue;
                    }
                    let fixed = self.fixed.contains(&written) || self.component(&written).is_some_and(|c| c.fixed);
                    let called = self.call(&written);
                    let _ = writeln!(out, r#"{pad}<body name="{}" {}>"#, escaped(&called), Pose::of(n));
                    if world && !fixed {
                        let _ = writeln!(out, "{pad}  <freejoint/>");
                    }
                    self.inside(n, deep + 1, out);
                    let _ = writeln!(out, "{pad}</body>");
                }
                "geom" if kodes_own => {}
                "inertial" if kodes_own => {
                    let _ = writeln!(out, r#"{pad}<inertial pos="0 0 0" mass="1e-6" diaginertia="1e-9 1e-9 1e-9"/>"#);
                }
                "geom" => self.geom(n, &pad, out),
                "joint" => {
                    let called = n.attribute("name").unwrap_or("").to_string();
                    let has = |all: &[String]| all.iter().any(|p| same(p, &called));
                    // What each turns inside, as MAKING.md says it.
                    let usual: &[(&str, &str)] = if has(&self.turns.servos) {
                        &[("damping", "0.01686"), ("armature", "5e-5")]
                    } else if has(&self.turns.motors) {
                        &[("armature", "1.7e-4"), ("frictionloss", ".0094"), ("damping", "1e-5")]
                    } else {
                        &[]
                    };
                    let more: String = usual
                        .iter()
                        .filter(|(a, _)| !n.has_attribute(*a))
                        .fold(String::new(), |s, (a, v)| format!(r#"{s} {a}="{v}""#));
                    let as_is = &n.document().input_text()[n.range()];
                    let _ = writeln!(out, "{pad}{}{more}/>", as_is.trim_end_matches("/>"));
                }
                "site" => {
                    let written = n.attribute("name").unwrap_or("");
                    let called = found(written, |n| self.frames.get(n).cloned()).unwrap_or_else(|| written.into());
                    let kind = called.split('/').next().unwrap_or("");
                    let _ = writeln!(out, r#"{pad}<site name="{}" {} size=".0012"/>"#, escaped(&called), Pose::of(n));
                    if let Some(shapes) = crate::library::part(kind).and_then(crate::library::Part::geoms) {
                        self.weighed.extend(at.attribute("name").map(str::to_string));
                        let shapes = shapes.join(&format!("\n{pad}  "));
                        let part = called.split_once('/').map_or("", |(_, id)| id);
                        let own = self.call(format!("{} {part}", kind.trim_start_matches("kode:")).trim_end());
                        let _ = writeln!(
                            out,
                            "{pad}<body name=\"{}\" {}>\n{pad}  {shapes}\n{pad}</body>",
                            escaped(&own),
                            Pose::of(n)
                        );
                    }
                }
                _ => {
                    let _ = writeln!(out, "{pad}{}", &n.document().input_text()[n.range()]);
                }
            }
        }
    }

    /// A body's name in the design, or as the CAD wrote it when another has it.
    fn call(&mut self, written: &str) -> String {
        let own = self.component(written).map(|c| c.name.trim_start_matches(KODES).to_string());
        let called = own.filter(|n| !self.called.contains(n)).unwrap_or_else(|| written.to_string());
        self.called.insert(called.clone());
        called
    }

    fn geom(&mut self, n: Node, pad: &str, out: &mut String) {
        let look: String = ["rgba", "contype", "conaffinity", "group"]
            .iter()
            .filter_map(|a| n.attribute(*a).map(|v| format!(r#" {a}="{v}""#)))
            .collect();
        let Some(mesh) = n.attribute("mesh") else {
            let _ = writeln!(out, "{pad}{}", &n.document().input_text()[n.range()]);
            return;
        };
        let file = n
            .document()
            .descendants()
            .find(|m| m.has_tag_name("mesh") && m.attribute("name") == Some(mesh))
            .and_then(|m| m.attribute("file"))
            .unwrap_or("")
            .to_string();
        // The CAD calls them d-<component>.stl, and d-<component>-collision.stl.
        let of = mesh.strip_prefix("d-").unwrap_or(mesh);
        if let Some(of) = of.strip_suffix("-collision") {
            let to = format!("{of}-touch");
            let _ = writeln!(out, r#"{pad}<geom type="mesh" mesh="{to}" {}{look}/>"#, Pose::of(n));
            self.touches.insert(file, format!("{to}.stl"));
            return;
        }
        let Some((piece, _)) = self.piece(mesh) else {
            self.notes.push(format!("{of} is not drawn: it has no bodies of its own"));
            return;
        };
        let here = Pose::of(n).then(&self.placed[mesh].back());
        let shapes = self.shapes.get(&piece).filter(|s| !s.is_empty() && n.attribute("contype") != Some("0"));
        // Its own, whatever the other's is.
        let slides =
            self.slides.get(&piece).map(|f| format!(r#" friction="{f} .005 .0001" priority="1""#)).unwrap_or_default();
        let Some(shapes) = shapes else {
            let _ = writeln!(out, r#"{pad}<geom type="mesh" mesh="{piece}" {here}{look}{slides}/>"#);
            return;
        };
        let _ = writeln!(out, r#"{pad}<geom type="mesh" mesh="{piece}" {here}{look} contype="0" conaffinity="0"/>"#);
        for k in 1..=shapes.len() {
            let _ = writeln!(out, r#"{pad}<geom type="mesh" mesh="{piece}-touch-{k}" {here} group="3"{slides}/>"#);
        }
    }
}

/// A component's file: its name, with nothing a file or an XML would not take.
fn of_part(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '-' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_thing_of_kode_s_is_drawn_from_the_library() {
        let insert = |params: Value| json!({"commands": [{"command": "component.insert_design", "params": params}]});
        let mut asked = insert(json!({"path": "kode:servo", "translate": [0, 0, 31]}));
        from_library(&mut asked, Path::new("/library"));
        assert_eq!(asked, insert(json!({"path": "/library/servo.sc", "name": "kode:servo", "translate": [0, 0, 31]})));
        let mut own = insert(json!({"path": "hardware/design/foot.sc"}));
        from_library(&mut own, Path::new("/library"));
        assert_eq!(own, insert(json!({"path": "hardware/design/foot.sc"})));
    }

    #[test]
    fn a_joint_is_called_as_it_is_drawn() {
        let xml = r#"<m><joint name="servo_door" type="hinge"/><joint name="lid_2" type="hinge"/>
          <motor name="servo_door" joint="servo_door"/><equality><joint joint1="lid_2" joint2="servo_door"/></equality></m>"#;
        let drawn = json!({"joints": [{"name": "servo-door"}, {"name": "lid"}]});
        let is = r#"<m><joint name="servo-door" type="hinge"/><joint name="lid" type="hinge"/>
          <motor name="servo_door" joint="servo-door"/><equality><joint joint1="lid" joint2="servo-door"/></equality></m>"#;
        assert_eq!(joints_called(xml, &drawn), is);
    }

    /// A car as the CAD writes it: its frame of two pieces, a wheel, a leg placed twice.
    const CAR: &str = r#"<mujoco><asset>
      <mesh name="d-car" file="d-car.stl"/><mesh name="d-leg" file="d-leg.stl"/></asset>
      <worldbody><body name="car_1" pos="0 0 .01" xyaxes="1 0 0 0 1 0"><inertial pos="0 0 0" mass=".1" diaginertia="1 1 1"/>
        <geom type="mesh" mesh="d-car" pos="0 0 -.01" xyaxes="1 0 0 0 1 0" rgba="1 0 0 1"/>
        <body name="kode_left_wheel" pos="0 .02 0" xyaxes="1 0 0 0 1 0">
          <joint name="left" type="hinge" axis="0 1 0"/><site name="kode_tt_wheel_left_2" pos="0 0 0" xyaxes="1 0 0 0 0 1"/></body>
        <body name="kode_dot" pos="0 0 0" xyaxes="1 0 0 0 1 0"/>
        <body name="leg_1" pos=".03 0 0" xyaxes="1 0 0 0 1 0"><geom type="mesh" mesh="d-leg" pos="0 0 0" xyaxes="1 0 0 0 1 0"/></body>
        <body name="leg_2" pos="-.03 0 0" xyaxes="0 1 0 -1 0 0"><joint name="Lift Arm" type="hinge" range="0 1"/>
          <geom type="mesh" mesh="d-leg" pos="0 0 0" xyaxes="1 0 0 0 1 0"/></body></body></worldbody>
      <actuator><motor name="Lift Arm" joint="Lift Arm" ctrlrange="-.1 .1"/></actuator></mujoco>"#;

    fn car(grounded: bool, elsewhere: &[&str]) -> String {
        let one = |id: i64, name: &str, bodies: Value, placed: Value| json!({"id": id, "name": name, "parent": 0, "bodies": bodies, "occurrences": placed});
        let components = json!({"components": [
            {"id": 0, "name": "car design", "parent": null, "bodies": [], "occurrences": []},
            one(1, "car", json!(["Frame"]), json!([{"id": 11, "name": "car:1", "grounded": grounded}])),
            one(2, "kode:left wheel", json!(["Tyre"]), json!([{"id": 12, "name": "kode:left wheel:1", "grounded": false}])),
            one(3, "kode:dot", json!(["Dot"]), json!([{"id": 13, "name": "kode:dot:1", "grounded": false}])),
            one(4, "leg", json!(["Leg"]), json!([{"id": 14, "name": "leg:1"}, {"id": 15, "name": "leg:2"}])),
        ]});
        let joints = json!({"fixed": [0, 11], "origins": [{"name": "kode:tt-wheel/left"}]});
        let turns = Turns { servos: names(&["lift-arm"]), motors: names(&["left"]), prints: vec![] };
        let elsewhere = names(elsewhere).into_iter().collect();
        let mut made = Made::new(&components, &joints, &turns, &elsewhere);
        let doc = Document::parse(CAR).unwrap();
        made.place(doc.descendants().find(|n| n.has_tag_name("worldbody")).unwrap(), &Pose::NONE);
        assert_eq!(made.pieces.keys().collect::<Vec<_>>(), ["car", "leg"]);
        made.shapes.insert("car".into(), vec![vec![[0.0, 0.0, 1.0]]; 2]);
        made.slides.insert("leg".into(), 0.2);
        let text = made.design(&doc, "car.sc", "abc").unwrap();
        assert!(made.notes.is_empty(), "{:?}", made.notes);
        Document::parse(&text).unwrap();
        text
    }

    #[test]
    fn a_design_becomes_what_the_physics_takes() {
        let text = car(false, &[]);
        let has = |s: &str| assert!(text.contains(s), "{s} is not in\n{text}");
        // By its own name, loose, and touching with the shapes it was cut into.
        has("<body name=\"car\" pos=\"0 0 0.01\" xyaxes=\"1 0 0 0 1 0\">\n      <freejoint/>");
        has(r#"mesh="car" pos="0 0 -0.01" xyaxes="1 0 0 0 1 0" rgba="1 0 0 1" contype="0" conaffinity="0"/>"#);
        has(r#"<mesh name="car-touch-2" vertex="0 0 0.001"/>"#);
        // The file is in the design's coordinates, where the first leg is.
        has(r#"mesh="leg" pos="-0.03 0 -0.01" xyaxes="1 0 0 0 1 0" friction="0.2 .005 .0001" priority="1"/>"#);
        assert_eq!(text.matches(r#"mesh="leg""#).count(), 2);
        // Kode's: a point draws it and weighs it, and its joint has what turns inside.
        has(r#"<site name="kode:tt-wheel/left""#);
        has(r#"mass="0.023""#);
        has(r#"<joint name="left" type="hinge" axis="0 1 0" armature="1.7e-4""#);
        assert!(!text.contains("<body name=\"dot\""), "{text}");
        has(r#"<motor name="left" joint="left"/>"#);
        has(r#"<position name="lift-arm" joint="Lift Arm" kp="1.2" ctrlrange="0 3.1415927" forcerange="-.1 .1"/>"#);
        assert!(!car(true, &[]).contains("freejoint"));
        assert!(!car(true, &["left"]).contains("<motor"));
    }

    #[test]
    fn a_script_takes_kode_s_things_by_name_too() {
        let at = |s: &str| in_script(s, Path::new("/lib"));
        assert_eq!(
            at(r#"component.insert_design({path: "kode:tt-motor", translate: [0,0,1]})"#),
            r#"component.insert_design({path: "/lib/tt-motor.sc", name: "kode:tt-motor", translate: [0,0,1]})"#
        );
        assert_eq!(at("f({name: 'mine', 'path': 'kode:servo'})"), r#"f({name: 'mine', path: "/lib/servo.sc"})"#);
        assert_eq!(at(r#"f({name: "kode:servo/x"})"#), r#"f({name: "kode:servo/x"})"#);
    }

    #[test]
    fn a_scene_by_hand_says_what_it_moves() {
        let scene =
            r#"<mujoco><actuator><motor name="left" joint="a"/><position name="lift" joint="b"/></actuator></mujoco>"#;
        assert_eq!(actuated(scene).into_iter().collect::<Vec<_>>(), ["left", "lift"]);
        Document::parse(SCENE).unwrap();
    }

    #[test]
    fn a_pose_and_back_is_none() {
        let doc = Document::parse(r#"<a pos="1 2 3" xyaxes="0 1 0 0 0 1"/>"#).unwrap();
        let p = Pose::of(doc.root_element());
        assert_eq!(p.turn([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
        assert_eq!(p.then(&p.back()).to_string(), Pose::NONE.to_string());
    }

    #[test]
    fn the_design_is_the_only_one_or_the_one_called_as_the_project() {
        let root = std::env::temp_dir().join(format!("kode-emu-design-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let designs = root.join(DESIGNS);
        std::fs::create_dir_all(&designs).unwrap();
        assert_eq!(original(&root), Ok(None));
        let put = |n: &str| std::fs::write(designs.join(n), "").unwrap();
        put("a.sc");
        assert_eq!(original(&root), Ok(Some(designs.join("a.sc"))));
        put("b.sc");
        assert!(original(&root).unwrap_err().contains("several"));
        std::fs::create_dir_all(root.join(PHYSICS)).unwrap();
        std::fs::write(root.join(PHYSICS).join("design.xml"), "<!-- made from ../design/b.sc, 12: -->").unwrap();
        assert_eq!(original(&root), Ok(Some(designs.join("b.sc"))));
        // A scene of somebody's own is left alone.
        std::fs::write(root.join(PHYSICS).join("scene.xml"), "<mujoco/>").unwrap();
        let mut notes = vec![];
        refresh(&root, &Turns::default(), &mut notes);
        assert!(notes.is_empty());
        for (tool, args) in [
            ("open", json!({})),
            ("call_command", json!({"id": "doc.open"})),
            ("batch", json!({"commands": [{"command": "file.new"}]})),
        ] {
            assert!(draw(&root, tool, &args).is_err_and(|e| e.contains("not needed")), "{tool}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
