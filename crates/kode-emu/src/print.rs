//! The project's printed parts on a 3D printer's bed (ui/print.js): kode-slicer
//! makes them into lines, and the file that the printer takes goes to Bambu
//! Connect, or to the person's downloads for the printers that are not Bambu
//! Lab's. A print is always started by a person, there.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use kode_slicer::gcode::{self, Printer, Talk, PLA, PRINTERS};
use kode_slicer::plan::{How, Plan, Use};
use kode_slicer::{mesh, pack, plan, view};
use serde_json::{json, Value};

use crate::open::{said, Said};

/// Where a printer is drawn until the person says which one they have.
const USUAL: &str = "p1s";

/// A part that is printed: its id and its file.
struct Piece {
    id: String,
    file: PathBuf,
}

/// Those of the project that have their file made.
fn pieces(root: &Path) -> Vec<Piece> {
    let hardware = root.join("hardware");
    let text = std::fs::read(hardware.join("parts.json")).unwrap_or_default();
    let is: Value = serde_json::from_slice(&text).unwrap_or_default();
    let all = is["parts"].as_array().into_iter().flatten();
    let one = |p: &Value| {
        let (id, file) = (p["id"].as_str()?, p["print"]["file"].as_str()?);
        // Only what is in the project: another's file is not read because a project names it.
        let inside = Path::new(file).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let file = hardware.join(file);
        let known = file.extension().is_some_and(|x| x == "3mf" || x == "stl");
        (inside && known && file.is_file()).then(|| Piece { id: id.into(), file })
    };
    all.filter_map(one).collect()
}

/// Which files there are and when they were last made: another when any changes. None with nothing to print.
pub fn version(root: &Path) -> Option<String> {
    let all = pieces(root);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    all.iter().for_each(|p| (&p.id, stamp(&p.file)).hash(&mut h));
    (!all.is_empty()).then(|| format!("{:016x}", h.finish()))
}

fn stamp(file: &Path) -> (PathBuf, u64, Option<std::time::SystemTime>) {
    let of = std::fs::metadata(file);
    (file.into(), of.as_ref().map_or(0, |m| m.len()), of.ok().and_then(|m| m.modified().ok()))
}

fn printer(id: &str) -> Option<Printer<'static>> {
    PRINTERS.into_iter().find(|p| p.0 == id).map(|p| p.1)
}

/// What can be printed and where: `pieces`, `printers`, and the `printer` the person chose, null until they do.
pub fn about(root: &Path) -> Value {
    let printers = PRINTERS.map(|(id, p)| {
        json!({"id": id, "name": p.name, "bed": p.bed, "corner_out": p.corner_out, "connect": matches!(p.talk, Talk::Bambu(_))})
    });
    let chosen = crate::remember::printer().filter(|id| printer(id).is_some());
    let pieces: Vec<String> = pieces(root).into_iter().map(|p| p.id).collect();
    json!({"version": version(root), "pieces": pieces, "printers": printers, "printer": chosen, "usual": USUAL})
}

/// What the page asks to see or to print.
pub struct Job {
    pub printer: String,
    /// "try", "use" or "strong".
    pub what: String,
    /// The ids of the parts that go on the bed.
    pub pieces: Vec<String>,
}

/// A part as lines, as it was made last.
struct Made {
    key: (PathBuf, u64, Option<std::time::SystemTime>, String),
    shape: Vec<mesh::Tri>,
    plan: Plan,
}

/// The last ones that were asked for: changing the printer, or printing, does not make them again.
static LAST: Mutex<Vec<Arc<Made>>> = Mutex::new(vec![]);

/// Lets go of them.
pub fn forget() {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).clear();
    crate::memory::give_back();
}

fn how(what: &str) -> Result<How, Said> {
    Ok(How::to(match what {
        "try" => Use::Try,
        "use" => Use::Use,
        "strong" => Use::Strong,
        _ => return Err(said!("There is no such way to print: {0}", what)),
    }))
}

/// The printer, how, and each part by its id.
type OnBed = (Printer<'static>, How, Vec<(String, Arc<Made>)>);

fn make(root: &Path, job: &Job) -> Result<OnBed, Said> {
    let printer = printer(&job.printer).ok_or_else(|| said!("There is no such printer: {0}", job.printer))?;
    let how = how(&job.what)?;
    let wanted: Vec<Piece> = pieces(root).into_iter().filter(|p| job.pieces.contains(&p.id)).collect();
    if wanted.is_empty() {
        return Err(said!("There is nothing on the bed"));
    }
    let key = |p: &Piece| {
        let (file, long, when) = stamp(&p.file);
        (file, long, when, job.what.clone())
    };
    // One at a time: what another page asks for meanwhile is most often the same.
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let was = std::mem::take(&mut *last);
    let one = |p: &Piece| -> Result<Arc<Made>, Said> {
        let key = key(p);
        if let Some(m) = was.iter().find(|m| m.key == key) {
            return Ok(m.clone());
        }
        let wrong = |e: String| said!("{0} cannot be read: {1}", p.id, e);
        let bytes = std::fs::read(&p.file).map_err(|e| wrong(e.to_string()))?;
        let stl = p.file.extension().is_some_and(|x| x == "stl");
        let read = if stl { mesh::read_stl } else { mesh::read_3mf };
        let shape = read(&bytes).map_err(wrong)?;
        let (lo, hi) = mesh::bounds(&shape);
        // The biggest printer has room for a third of this: it is no part, and would take for ever.
        if shape.is_empty() || (0..3).any(|k| !(hi[k] - lo[k]).is_finite() || hi[k] - lo[k] > 1000.0) {
            return Err(said!("{0} does not fit on the bed", p.id));
        }
        let shape = plan::lay(&shape);
        let plan = plan::plan(&shape, &how);
        Ok(Arc::new(Made { key, shape, plan }))
    };
    let made: Vec<Result<_, Said>> = std::thread::scope(|s| {
        let all: Vec<_> = wanted.iter().map(|p| s.spawn(|| one(p))).collect();
        let lost = |id: &str| said!("{0} cannot be read: {1}", id, "its lines could not be made");
        all.into_iter().zip(&wanted).map(|(t, p)| t.join().unwrap_or_else(|_| Err(lost(&p.id)))).collect()
    });
    *last = made.iter().flatten().cloned().collect();
    let made = made.into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok((printer, how, wanted.into_iter().map(|p| p.id).zip(made).collect()))
}

/// The lines of all of them as they go on the bed: how long a head of JSON is (u32, little-endian), the head, and then
/// each piece's as [`view::lines`] has them, one after another. The head has each piece's `id`, `size`, `at` (its
/// corner on the bed), `layers`, `bytes` and `grams`, and of all of them the `height` of a layer, `grams`, `waste`
/// and `seconds`.
pub fn seen(root: &Path, job: &Job) -> Result<Vec<u8>, Said> {
    let (printer, how, made) = make(root, job)?;
    let print = write(&printer, &how, &made)?;
    let lines: Vec<Vec<u8>> = made.iter().map(|(_, m)| view::lines(&m.plan)).collect();
    let pieces = made.iter().zip(&print.places).zip(&lines).map(|(((id, m), at), l)| {
        json!({"id": id, "size": m.plan.size, "at": [at.x, at.y], "layers": m.plan.layers.len(), "bytes": l.len(),
            "grams": view::grams(&m.plan, &PLA)})
    });
    let head = json!({"pieces": pieces.collect::<Vec<_>>(), "height": how.height, "line": how.line,
        "grams": print.grams, "waste": print.waste, "seconds": print.seconds});
    let head = head.to_string().into_bytes();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend(head);
    lines.iter().for_each(|l| out.extend(l));
    drop(lines);
    // Making them took more than they are: most of it is free by now.
    crate::memory::give_back();
    Ok(out)
}

fn write(printer: &Printer, how: &How, made: &[(String, Arc<Made>)]) -> Result<gcode::Print, Said> {
    let plans: Vec<&Plan> = made.iter().map(|m| &m.1.plan).collect();
    // The only thing that it cannot do.
    gcode::write(&plans, how, printer, &PLA)
        .map_err(|_| said!("They don't all fit on this bed. Leave some out and print them later."))
}

/// What the printer takes, and the name of its file, as @title calls it.
fn file(root: &Path, job: &Job, title: &str) -> Result<(Vec<u8>, String, bool), Said> {
    let (printer, how, made) = make(root, job)?;
    let print = write(&printer, &how, &made)?;
    let name = named(title);
    Ok(match printer.talk {
        Talk::Klipper | Talk::Anycubic => (print.gcode.into_bytes(), format!("{name}.gcode"), false),
        Talk::Bambu(_) => {
            let plans: Vec<&Plan> = made.iter().map(|m| &m.1.plan).collect();
            let shapes: Vec<&[mesh::Tri]> = made.iter().map(|m| m.1.shape.as_slice()).collect();
            let all = pack::pack(&print, &plans, &shapes, &how, &printer, &PLA);
            (all.map_err(|e| said!("The file could not be made: {0}", e))?, format!("{name}.gcode.3mf"), true)
        }
    })
}

/// A file's name of @title: letters, numbers and hyphens, which any printer shows.
fn named(title: &str) -> String {
    let all: String = title.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let words: Vec<&str> = all.split('-').filter(|w| !w.is_empty()).collect();
    let name: String = words.join("-").chars().take(60).collect();
    if name.is_empty() {
        "print".into()
    } else {
        name
    }
}

/// Where a job ends up: `{"to": "connect"}`, in Bambu Connect; `{"to": "file", "path", "name"}`, in the person's
/// downloads; or `{"to": "nowhere"}`, as Bambu Connect is not on this computer.
pub fn send(root: &Path, job: &Job, title: &str, as_file: bool) -> Result<Value, Said> {
    let (bytes, name, connect) = file(root, job, title)?;
    let wrong = |e: std::io::Error| said!("The file could not be kept: {0}", e);
    if !connect || as_file {
        let at = free(&crate::emu::home().join("Downloads"), &name);
        at.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(wrong)?;
        std::fs::write(&at, bytes).map_err(wrong)?;
        let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
        return Ok(json!({"to": "file", "path": at, "name": name}));
    }
    // Bambu Connect reads it when the person says so, there: the one before is no longer needed.
    let folder = crate::emu::cache_dir().join("print");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(wrong)?;
    let at = folder.join(&name);
    std::fs::write(&at, bytes).map_err(wrong)?;
    let opened = open(&pack::link(&at.to_string_lossy(), &name));
    Ok(json!({"to": if opened { "connect" } else { "nowhere" }}))
}

/// @name in @folder, or with a number after it if there is one already.
fn free(folder: &Path, name: &str) -> PathBuf {
    let (stem, rest) = name.split_once('.').unwrap_or((name, ""));
    let more = (2..1000).map(|i| folder.join(format!("{stem}-{i}.{rest}")));
    std::iter::once(folder.join(name)).chain(more).find(|p| !p.exists()).unwrap_or_else(|| folder.join(name))
}

/// Whether there was a program for @link. `KODE_EMU_OPEN` is another one to open it with, for the tests.
fn open(link: &str) -> bool {
    let with = std::env::var_os("KODE_EMU_OPEN").filter(|p| !p.is_empty());
    if cfg!(target_os = "macos") && with.is_none() && !awake() {
        return false;
    }
    let usual = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut c = std::process::Command::new(with.unwrap_or_else(|| usual.into()));
    c.arg(link).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c.status().is_ok_and(|s| s.success())
}

/// How long Bambu Connect is left to get ready once its page has started, and the longest it is waited for. It is
/// not known to keep a link that comes before: the ones that started it were lost, those 9 s after it were not.
const SETTLES: Duration = Duration::from_secs(4);
const LONGEST: Duration = Duration::from_secs(12);

/// Starts Bambu Connect if it is closed and waits until it can take a link. False if it is not on this Mac.
fn awake() -> bool {
    let quiet = |program: &str, args: &[&str]| {
        let mut c = std::process::Command::new(program);
        c.args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.status().is_ok_and(|s| s.success())
    };
    let asked = SystemTime::now();
    let started = !quiet("pgrep", &["-x", "Bambu Connect"]);
    if started && !quiet("open", &["-a", "Bambu Connect"]) {
        return false;
    }
    // It says nowhere that it is ready. Its page opens this as it loads, and the file is made again each time.
    let trace =
        crate::emu::home().join("Library/Application Support/Bambu Connect/IndexedDB/file__0.indexeddb.leveldb/LOG");
    loop {
        let page = std::fs::metadata(&trace).and_then(|m| m.modified()).ok();
        if ready(page, started.then_some(asked), SystemTime::now()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Whether Bambu Connect takes links at @now: its page loaded at @page, and we started it at @started, or it was open.
fn ready(page: Option<SystemTime>, started: Option<SystemTime>, now: SystemTime) -> bool {
    let since = |t: SystemTime| now.duration_since(t).unwrap_or_default();
    match (page, started) {
        (_, Some(s)) if since(s) >= LONGEST => true,
        (Some(p), Some(s)) => p >= s && since(p) >= SETTLES,
        (None, Some(_)) => false,
        // A clock put back must not keep the person waiting.
        (Some(p), None) => p > now || since(p) >= SETTLES,
        (None, None) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> PathBuf {
        crate::files::home().join("examples/servo-arm")
    }
    fn job(printer: &str, pieces: &[&str]) -> Job {
        Job { printer: printer.into(), what: "try".into(), pieces: pieces.iter().map(|p| p.to_string()).collect() }
    }

    #[test]
    fn what_is_printed_is_what_the_project_says() {
        let all: Vec<String> = pieces(&arm()).into_iter().map(|p| p.id).collect();
        assert_eq!(all, ["base", "upper-arm", "forearm"]);
        assert!(version(&arm()).is_some());
        assert!(version(&crate::files::home().join("examples/dimmer")).is_none());
    }

    #[test]
    fn a_piece_goes_to_the_page_and_to_the_printer() {
        let all = seen(&arm(), &job("a1-mini", &["forearm"])).unwrap();
        let long = u32::from_le_bytes(all[..4].try_into().unwrap()) as usize;
        let head: Value = serde_json::from_slice(&all[4..4 + long]).unwrap();
        let p = &head["pieces"][0];
        assert_eq!((p["id"].as_str(), head["pieces"].as_array().unwrap().len()), (Some("forearm"), 1));
        assert_eq!(p["bytes"].as_u64().unwrap() as usize, all.len() - 4 - long);
        // The same plastic by its lines as by what the printer is told, but for the line around it.
        let (one, whole) = (p["grams"].as_f64().unwrap(), head["grams"].as_f64().unwrap());
        assert!((0.9..1.01).contains(&(one / whole)), "{one} of {whole}");
        let (bytes, name, connect) = file(&arm(), &job("a1-mini", &["forearm"]), "Servo arm: 2").unwrap();
        assert!(bytes.starts_with(b"PK") && connect);
        assert_eq!(name, "Servo-arm-2.gcode.3mf");
        let (bytes, name, connect) = file(&arm(), &job("voron-350", &["forearm"]), "/../").unwrap();
        assert!(bytes.starts_with(b"; generated by Kode Emu") && !connect);
        assert_eq!(name, "print.gcode");
    }

    #[test]
    fn a_link_waits_until_bambu_connect_has_loaded() {
        let at = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + s);
        // Closed: the trace is from the time before, then from this one.
        assert!(!ready(Some(at(0)), Some(at(100)), at(105)));
        assert!(!ready(Some(at(101)), Some(at(100)), at(103)));
        assert!(ready(Some(at(101)), Some(at(100)), at(105)));
        // No trace, or an old one: not for ever.
        assert!(!ready(None, Some(at(100)), at(111)));
        assert!(ready(None, Some(at(100)), at(112)) && ready(Some(at(0)), Some(at(100)), at(112)));
        // Open for long, or only just.
        assert!(ready(Some(at(0)), None, at(100)) && ready(None, None, at(100)));
        assert!(!ready(Some(at(99)), None, at(100)));
    }

    #[test]
    fn what_cannot_be_printed_is_said() {
        for (printer, pieces) in [("ender", &["base"][..]), ("p1s", &[]), ("p1s", &["servo-elbow"])] {
            assert!(seen(&arm(), &job(printer, pieces)).is_err());
        }
    }
}
