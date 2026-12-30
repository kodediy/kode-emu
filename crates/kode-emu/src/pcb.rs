//! What a project's circuit board is made with: Kelvin, a port of KiCad's own
//! engine with a router of its own (tools/get_pcb.sh), which kode-emu carries
//! beside itself as it carries the CAD. An AI works with it through
//! [`crate::mcp`]; a person opens the same files in KiCad.
//!
//! ```text
//! hardware/pcb/<name>.kicad_pro, .kicad_sch, .kicad_pcb   the original
//! hardware/pcb/fab/                                       for the factory, when it is asked for
//! ```
//!
//! It never goes on the network, so a board stays on this computer, and it
//! keeps nothing among the settings of the KiCad there may be.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::design::print_of;
use crate::engine::{Answer, Engine};
use crate::open::name;

const BOARDS: &str = "hardware/pcb";

/// With nothing to do for this long it lets go of the board: while it holds it,
/// KiCad says that another has it open.
const IDLE: Duration = Duration::from_secs(5 * 60);

/// Kelvin on one board.
struct Bench {
    engine: Engine,
    file: PathBuf,
    /// Its files as they were last read or written here.
    print: String,
    used: Instant,
}

/// One that works is kept between one call and the next.
static WORKING: Mutex<Option<Bench>> = Mutex::new(None);

fn working() -> MutexGuard<'static, Option<Bench>> {
    WORKING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Of the three files a board is.
fn prints(file: &Path) -> String {
    ["kicad_pro", "kicad_sch", "kicad_pcb"].map(|x| print_of(&file.with_extension(x))).join(" ")
}

impl Bench {
    fn open(file: &Path) -> Result<Bench, String> {
        let mut run = kelvin()?;
        run.arg("mcp").current_dir(file.parent().expect("it is in hardware/pcb"));
        let mut engine = Engine::start(&mut run, "the board's program")?;
        if file.is_file() {
            engine.tool("open", &json!({"path": file}))?;
        }
        Ok(Bench { engine, file: file.into(), print: prints(file), used: Instant::now() })
    }
}

/// The program, with no network and its settings apart, to be told what to do.
pub(crate) fn kelvin() -> Result<Command, String> {
    let program = crate::engine::beside("KODE_PCB", "kelvin", "pcb")
        .ok_or("this kode-emu has nothing to make boards with beside it (tools/get_pcb.sh fetches it)")?;
    let own = crate::emu::cache_dir().join("pcb");
    let settings = own.join("settings");
    // Where KiCad 10 has the libraries that every board can take from.
    let lists = settings.join("10.0");
    std::fs::create_dir_all(&lists).map_err(|e| format!("{}: {e}", lists.display()))?;
    let libraries = libraries(&own)?;
    for list in ["sym-lib-table", "fp-lib-table"] {
        std::fs::copy(libraries.join(list), lists.join(list)).map_err(|e| format!("{list}: {e}"))?;
    }
    let mut run = Command::new(program);
    run.envs(theirs())
        .env("KELVIN_OFFLINE", "1")
        .env("KICAD_CONFIG_HOME", &settings)
        .env("KICAD_CACHE_HOME", own.join("cache"))
        .env("KELVIN_CACHE_DIR", own.join("kept"))
        .env("KICAD_STOCK_DATA_HOME", libraries);
    Ok(run)
}

/// The paths that the person gave names to in their KiCad, as that of their own
/// library: boards say those names. And its 3D models, which are not carried.
pub(crate) fn theirs() -> Vec<(String, String)> {
    let mut all = vec![];
    let models = "/Applications/KiCad/KiCad.app/Contents/SharedSupport/3dmodels";
    if Path::new(models).is_dir() {
        all.push(("KICAD10_3DMODEL_DIR".into(), models.into()));
    }
    let Some(home) = std::env::home_dir() else { return all };
    let at = home.join(if cfg!(target_os = "macos") { "Library/Preferences/kicad" } else { ".config/kicad" });
    let said = ["11.0", "10.0", "9.0"].iter().find_map(|v| std::fs::read(at.join(v).join("kicad_common.json")).ok());
    all.extend(names(&said.unwrap_or_default()));
    all
}

/// Those of a kicad_common.json.
fn names(common: &[u8]) -> Vec<(String, String)> {
    let said: Value = serde_json::from_slice(common).unwrap_or_default();
    let vars = said["environment"]["vars"].as_object().cloned().unwrap_or_default();
    // Not one of the system's, whatever the file says.
    let fits = |k: &str| !k.is_empty() && k.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    vars.into_iter()
        .filter(|(k, _)| fits(k) && k != "PATH" && !k.starts_with("DYLD_") && !k.starts_with("LD_"))
        .filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))
        .collect()
}

/// KiCad's libraries, unpacked in @own the first time.
fn libraries(own: &Path) -> Result<PathBuf, String> {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let packed = [crate::files::home(), checkout]
        .into_iter()
        .map(|d| d.join("pcb/libraries.tar.xz"))
        .find(|p| p.is_file())
        .ok_or("this kode-emu has no libraries of parts for boards (tools/get_pcb.sh fetches them)")?;
    // Those of another version are another size.
    let size = packed.metadata().map_err(|e| format!("{}: {e}", packed.display()))?.len();
    let at = own.join(format!("libraries-{size}"));
    if at.is_dir() {
        return Ok(at);
    }
    let old = std::fs::read_dir(own).into_iter().flatten().flatten();
    for d in old.filter(|d| d.file_name().to_string_lossy().starts_with("libraries-")) {
        let _ = std::fs::remove_dir_all(d.path());
    }
    let part = own.join(format!(".unpacking-{}", std::process::id()));
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let done = Command::new("tar").arg("-xJf").arg(&packed).arg("-C").arg(&part).output();
    let good = done.as_ref().is_ok_and(|d| d.status.success());
    // Another kode-emu may have been faster.
    if !good || (std::fs::rename(&part, &at).is_err() && !at.is_dir()) {
        let _ = std::fs::remove_dir_all(&part);
        let why = done.map_or_else(|e| e.to_string(), |d| String::from_utf8_lossy(&d.stderr).trim().to_string());
        return Err(format!("the libraries of parts were not unpacked in {}: {why}", own.display()));
    }
    let _ = std::fs::remove_dir_all(&part);
    Ok(at)
}

/// The project's board: the only one, or the one called as the project.
pub(crate) fn original(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join(BOARDS);
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    all.retain(|p| p.extension().is_some_and(|x| x == "kicad_pro"));
    let named = dir.join(format!("{}.kicad_pro", name(root)));
    match all.as_slice() {
        [one] => Ok(one.clone()),
        [] => Ok(named),
        _ if all.contains(&named) => Ok(named),
        _ => Err(format!("{BOARDS} has several boards, and one is the project's: call it {}.kicad_pro", name(root))),
    }
}

/// @args for its tool `do`: on the project's board, made if there is @none, and
/// saved unless they say something of it themselves.
fn on_the_board(args: &Value, file: &Path, none: bool) -> Value {
    let mut args = args.clone();
    let all = args.as_object_mut().expect("it was looked at");
    // One that goes on has its board already.
    if all.contains_key("job") {
        return args;
    }
    all.insert("path".into(), json!(file));
    if none {
        all.insert("create".into(), json!(true));
    }
    let changes = ["code", "dsl", "plan", "setup"].iter().any(|k| all.contains_key(*k));
    if changes && !all.contains_key("preview") {
        all.entry("save").or_insert(json!(true));
    }
    args
}

/// Ends the one there is once it has nothing to do.
fn let_go() {
    loop {
        std::thread::sleep(IDLE / 10);
        let mut on = working();
        if on.as_ref().is_none_or(|b| b.used.elapsed() > IDLE) {
            *on = None;
            return;
        }
    }
}

/// Tool @tool of the program on the board of the project in @root.
pub fn work(root: &Path, tool: &str, args: &Value) -> Result<Answer, String> {
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    if !root.is_dir() {
        return Err(format!("{} is not a project's folder", root.display()));
    }
    if !args.is_object() {
        return Err("what it takes is a JSON object".into());
    }
    if args.get("path").is_some() || args.get("create").is_some() {
        return Err("path and create are not needed here: the project's board is the one open, and it is made with the first change if there is none".into());
    }
    let file = original(&root)?;
    let none = !file.is_file();
    let args = match tool {
        "do" => on_the_board(args, &file, none),
        "search" => args.clone(),
        "open" | "render" if none => {
            return Err(format!("the project has no board yet: tool do makes it, in {BOARDS}"));
        }
        "open" => {
            let mut args = args.clone();
            args["path"] = json!(file);
            args
        }
        "render" => args.clone(),
        _ => return Err(format!("there is no tool {tool}: they are search, do, open and render")),
    };
    let dir = file.parent().expect("it is in hardware/pcb");
    // To look something up there has to be no board, nor its folder.
    let made = !dir.is_dir();
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut on = working();
    let good = |b: &mut Bench| b.file == file && b.print == prints(&file) && b.engine.runs();
    if !on.as_mut().is_some_and(good) {
        // First the one there was ends: it holds its board.
        *on = None;
        *on = Some(Bench::open(&file)?);
        std::thread::spawn(let_go);
    }
    let bench = on.as_mut().expect("just opened");
    let answer = bench.engine.tool(tool, &args);
    bench.print = prints(&file);
    bench.used = Instant::now();
    if none && file.is_file() {
        // KiCad's own history of a board is a repository inside the project's.
        let ignore = dir.join(".gitignore");
        if !ignore.exists() {
            let _ = std::fs::write(ignore, ".history/\n*.kicad_prl\n*.lck\n");
        }
    }
    if made {
        // Only if it is empty.
        let _ = std::fs::remove_dir(dir);
    }
    answer
}

/// `kode-emu pcb`.
pub fn command(project: &Path, tool: &str, args: &str, picture: &Path) -> std::process::ExitCode {
    let done = || -> Result<(), String> {
        let args = serde_json::from_str(args).map_err(|e| format!("what it takes is not JSON: {e}"))?;
        work(project, tool, &args)?.print(picture)
    };
    let done = done();
    // A static is not dropped: the program would be left running.
    drop(working().take());
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kode-emu: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The one that is running, if there is one, ended.
pub fn close() {
    if let Ok(mut b) = WORKING.try_lock() {
        b.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_saved_and_a_look_is_not() {
        let file = Path::new("/p/hardware/pcb/p.kicad_pro");
        let on = |args: Value| on_the_board(&args, file, false);
        assert_eq!(on(json!({"dsl": "check"})), json!({"dsl": "check", "path": file, "save": true}));
        assert_eq!(on(json!({"code": "1", "save": false})), json!({"code": "1", "save": false, "path": file}));
        assert_eq!(on(json!({"code": "1", "preview": true})), json!({"code": "1", "preview": true, "path": file}));
        assert_eq!(on(json!({"undo": "undo"})), json!({"undo": "undo", "path": file}));
        assert_eq!(on(json!({"job": "j1", "wait": 60})), json!({"job": "j1", "wait": 60}));
        assert_eq!(on_the_board(&json!({"setup": {}}), file, true)["create"], json!(true));
    }

    #[test]
    fn the_names_of_a_person_s_kicad_are_taken_and_the_system_s_are_not() {
        let said =
            br#"{"environment": {"vars": {"KODE_LIB": "/lib", "PATH": "/x", "DYLD_INSERT_LIBRARIES": "/y", "A": 1}}}"#;
        assert_eq!(names(said), [("KODE_LIB".to_string(), "/lib".to_string())]);
        assert_eq!(names(br#"{"environment": {"vars": null}}"#), []);
        assert_eq!(names(b""), []);
    }

    #[test]
    fn the_board_is_the_only_one_or_the_one_called_as_the_project() {
        let root = std::env::temp_dir().join(format!("kode-emu-pcb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join(BOARDS);
        std::fs::create_dir_all(&dir).unwrap();
        let named = dir.join(format!("{}.kicad_pro", name(&root)));
        assert_eq!(original(&root), Ok(named.clone()));
        let put = |p: &Path| std::fs::write(p, "").unwrap();
        put(&dir.join("a.kicad_pro"));
        put(&dir.join("a.kicad_pcb"));
        assert_eq!(original(&root), Ok(dir.join("a.kicad_pro")));
        put(&dir.join("b.kicad_pro"));
        assert!(original(&root).unwrap_err().contains("several boards"));
        put(&named);
        assert_eq!(original(&root), Ok(named));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
