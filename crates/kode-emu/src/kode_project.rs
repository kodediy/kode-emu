//! A Kode project: the folder of one invention, as Kode's cloud, its console
//! and its `kode` CLI keep it (<https://api.kode.diy/agents/hardware.md> and
//! `files.md`). kode-emu reads it, and writes in it only what it takes from
//! its design ([`crate::design`]).
//!
//! ```text
//! my-project/
//!   hardware/parts.json         the parts: which one is the Kode Dot, which a servo
//!   hardware/circuit.json       the wires, pin by pin: what is on J3, and where
//!   hardware/design/<name>.sc   its pieces, as the CAD has them; kode-emu's proposal too
//!   hardware/physics/scene.xml  how it moves (MuJoCo's MJCF); kode-emu's proposal
//!   firmware/<app>/             the app, built outside kode-emu
//!   tests/*.json                what must happen when it works (kode-emu's too)
//! ```
//!
//! parts.json says its `version`: each part is then one of Kode's library
//! (`"part": "kode:servo"`), one the project describes itself in
//! `hardware/own-parts/` (`"part": "own:soil-sensor"`, [`library::Own`]) or a
//! printed one ([`crate::format`]). With no
//! version it is an earlier project, in Kode's contract with a part's
//! `"emulate": "sg90"` besides; without that, a part is taken by its name or
//! its `kind`, and one that is not recognised is said and left out.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::open::{name, said, Said};
use crate::parts::{self, Kind, Plugged};
use crate::{format, library, pins};

const PARTS: &str = "hardware/parts.json";
const CIRCUIT: &str = "hardware/circuit.json";
const SCENE: &str = "hardware/physics/scene.xml";
/// What `kode push` leaves out of a project, by its size (Kode's files.md).
const TOO_BIG: u64 = 10_000_000;

/// What kode-emu takes from the folder.
#[derive(Debug)]
pub struct KodeProject {
    root: PathBuf,
    pub j3: Vec<Plugged>,
    parts: Value,
    circuit: Value,
    own: library::Own,
    /// The `pins.h` of its apps; None, a project of before.
    pins: Option<String>,
    /// What a person should know of the reading: a part left out, one guessed.
    pub notes: Vec<Said>,
}

impl KodeProject {
    /// Whether @dir is one: it has its `hardware/parts.json`.
    pub fn is(dir: &Path) -> bool {
        dir.join(PARTS).is_file()
    }

    /// @dir as a Kode project; None, when it is not one.
    pub fn open(dir: &Path) -> Option<Result<KodeProject, Said>> {
        let root = dir.canonicalize().ok()?;
        KodeProject::is(&root).then(|| {
            let parts = read(&root, PARTS)?;
            let circuit = if root.join(CIRCUIT).is_file() { read(&root, CIRCUIT)? } else { json!({}) };
            let mut notes = vec![];
            let own = library::Own::read(&root, &parts, &crate::mine::folder(), &mut notes)?;
            let (parts, more) = format::read(parts, &circuit, &own)?;
            let wired = wire(&parts, &circuit, &own)?;
            notes.extend(more.into_iter().chain(wired.notes));
            Ok(KodeProject { root, j3: wired.j3, notes, pins: wired.pins, parts, circuit, own })
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The pieces whose file for the slicer is not made yet.
    pub fn not_to_print(&self) -> Vec<Said> {
        let all = self.parts["parts"].as_array().into_iter().flatten().filter(|_| format::is(&self.parts));
        all.filter_map(|p| {
            let file = p["print"]["file"].as_str().filter(|f| !self.root.join("hardware").join(f).is_file())?;
            Some(said!(
                "{0} is on the table; its file for the 3D printer is not made yet: hardware/{1}",
                p["id"].as_str().unwrap_or(""),
                file
            ))
        })
        .collect()
    }

    /// Leaves each app its `pins.h`, to be compiled with.
    pub fn write_pins(&self) {
        if let Some(header) = &self.pins {
            entries(&self.root.join("firmware")).iter().for_each(|app| pins::write(app, header));
        }
    }

    /// Whether @app was compiled for other wires than the circuit's.
    pub fn stale(&self, app: &Path) -> bool {
        let image = || std::fs::read(app).unwrap_or_default();
        self.pins.as_ref().is_some_and(|header| pins::stale(&image(), header))
    }

    /// What was read, on the terminal, with @app the build it runs.
    pub fn say(&self, app: Option<&Path>) {
        let app = app.map_or("no app yet".into(), |app| app.display().to_string());
        eprintln!("kode-emu: the Kode project {}, with {app}", name(&self.root));
        for p in &self.j3 {
            let pins: Vec<String> =
                p.pins.iter().map(|(n, pos)| format!("{n} on IO{}", parts::gpio(*pos).unwrap_or_default())).collect();
            eprintln!("kode-emu:   {}: {}, {}", p.name, p.kind.label, pins.join(", "));
        }
    }

    pub fn title(&self) -> String {
        self.parts["title"].as_str().map_or_else(|| name(&self.root), str::to_string)
    }

    /// The part J3 has as @plugged, as parts.json calls it.
    pub fn id_of(&self, plugged: &str) -> String {
        let ids = self.parts["parts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str());
        ids.into_iter().find(|id| on_j3(id) == plugged).unwrap_or(plugged).to_string()
    }

    /// What of it turns something, by the id parts.json gives it.
    pub fn turns(&self) -> crate::design::Turns {
        let wired = parts::wired(&self.j3);
        crate::design::Turns {
            servos: wired.servos.iter().map(|s| self.id_of(s)).collect(),
            smart: wired.smart.iter().map(|(s, _)| self.id_of(s)).collect(),
            motors: wired.motors.iter().map(|m| self.id_of(&m.part)).collect(),
            prints: self.parts["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((p["id"].as_str()?.into(), p["print"]["file"].as_str()?.into())))
                .collect(),
        }
    }

    /// What a page says of it: its title, its summary, its parts, each
    /// with the name J3 has it by, and its wires.
    pub fn about(&self) -> Value {
        let parts: Vec<Value> = self.parts["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                let mut p = p.clone();
                p["j3"] = json!(on_j3(p["id"].as_str().unwrap_or("")));
                p
            })
            .collect();
        json!({
            "title": self.title(),
            "summary": self.parts["summary"],
            "parts": parts,
            // Those that Kode's library does not have, as it says its own.
            "own": self.own.said(),
            "connections": self.circuit["connections"],
            // The cables to have: a leg in the breadboard takes none.
            "wires": self.wires(),
        })
    }

    /// How many of its connections reach a board.
    fn wires(&self) -> usize {
        let list = self.parts["parts"].as_array().map(Vec::as_slice).unwrap_or_default();
        let boards: Vec<&str> = list.iter().filter(|p| board(p)).filter_map(|p| p["id"].as_str()).collect();
        self.circuit["connections"].as_array().map_or(0, |c| c.iter().filter(|c| reaches_one(c, &boards)).count())
    }

    /// The MuJoCo scene its servos move, when it has one.
    pub fn scene(&self) -> Option<PathBuf> {
        Some(self.root.join(SCENE)).filter(|p| p.is_file())
    }

    /// Its tests, by name: what `kode-emu review` plays when given none.
    pub fn tests(&self) -> Vec<PathBuf> {
        let mut tests = entries(&self.root.join("tests"));
        tests.retain(|p| p.extension().is_some_and(|x| x == "json"));
        tests.sort();
        tests
    }

    /// Its files in `hardware/` that Kode's cloud would leave behind.
    pub fn too_big(&self) -> Vec<Said> {
        let mut out = vec![];
        let mut folders = vec![self.root.join("hardware")];
        while let Some(dir) = folders.pop() {
            for p in entries(&dir) {
                // A link may go round, and does not travel either.
                let Ok(m) = p.symlink_metadata() else { continue };
                if m.is_dir() {
                    folders.push(p);
                } else if m.len() > TOO_BIG {
                    let file = p.strip_prefix(&self.root).unwrap_or(&p).display().to_string();
                    out.push(said!("{0} weighs {1} MB, and kode push leaves out what is over 10: whoever gets the project will not have it", file, m.len() / 1_000_000));
                }
            }
        }
        out
    }

    /// The app, already built: the newest of what `kode build` downloaded and
    /// what `idf.py build` made. With several apps, the first by name of those
    /// that are built, and @notes says so.
    pub fn app(&self, notes: &mut Vec<Said>) -> Result<PathBuf, Said> {
        let mut apps: Vec<PathBuf> = entries(&self.root.join("firmware"));
        apps.retain(|p| p.join("CMakeLists.txt").is_file());
        apps.sort();
        let first = apps.first().ok_or_else(|| said!("{0} has no app: nothing in firmware/", name(&self.root)))?;
        let built = |app: &PathBuf| {
            let mut built = entries(&self.root.join(".kode/artifacts/firmware").join(name(app)));
            built.retain(|p| p.extension().is_some_and(|x| x == "bin"));
            built.extend(idf_build(app));
            built.into_iter().max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        };
        let (app, bin) = apps.iter().find_map(|a| Some((a, built(a)?))).ok_or_else(|| {
            said!("The app in firmware/{0} is not built yet, and Kode Emu does not build it: run idf.py build in that folder and open the project again", name(first))
        })?;
        if apps.len() > 1 {
            let others: Vec<String> = apps.iter().filter(|a| *a != app).map(|a| name(a)).collect();
            notes.push(
                said!(
                    "It has several apps, and this is {0}. To try another, open its .bin: {1}",
                    name(app),
                    others.join(", ")
                )
                .plainly("It has several apps, and this is {0}"),
            );
        }
        Ok(bin)
    }
}

/// The app of the project in @root that @bin is, by its folder's name in `firmware/`.
pub fn app_of(root: &Path, bin: &Path) -> Option<String> {
    let inside = bin.strip_prefix(root).ok()?;
    let inside = inside.strip_prefix(".kode/artifacts").unwrap_or(inside).strip_prefix("firmware").ok()?;
    Some(inside.components().next()?.as_os_str().to_string_lossy().into_owned())
}

/// What `idf.py build` left in @app, an ESP-IDF project's folder.
pub fn idf_build(app: &Path) -> Option<PathBuf> {
    let build = app.join("build");
    let said = std::fs::read_to_string(build.join("project_description.json")).ok()?;
    let said: Value = serde_json::from_str(&said).ok()?;
    Some(build.join(said["app_bin"].as_str()?)).filter(|bin| bin.is_file())
}

/// A part's id as esp-emu takes it: letters, digits and _.
fn on_j3(id: &str) -> String {
    id.replace('-', "_")
}

pub fn read(root: &Path, file: &str) -> Result<Value, Said> {
    let text = std::fs::read_to_string(root.join(file)).map_err(|e| said!("{0} cannot be read: {1}", file, e))?;
    serde_json::from_str(&text)
        .map_err(|e| said!("{0} is badly written: line {1}, column {2}", file, e.line(), e.column()))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

/// Whether @part is what @model or @name says. By its model, or by its name: a
/// part need not say a model.
fn is(part: &Value, model: &str, name: &str) -> bool {
    match part["model"].as_str() {
        Some(m) => m.starts_with(model),
        None => part["name"].as_str().is_some_and(|n| n.to_ascii_lowercase().contains(name)),
    }
}

/// The boards with J3 on them: one header, whichever of them is wired.
fn board(part: &Value) -> bool {
    is(part, "kode:dot", "kode dot") || is(part, "kode:maker", "maker") || is(part, "kode:robotics", "robotics")
}

/// Whether the connection @c has an end on one of @boards.
fn reaches_one(c: &Value, boards: &[&str]) -> bool {
    ["from", "to"]
        .iter()
        .any(|e| c[*e].as_str().and_then(|s| s.split_once('.')).is_some_and(|(id, _)| boards.contains(&id)))
}

/// Which wires touch: each pin's group, by the group's first pin.
#[derive(Default)]
struct Nets(BTreeMap<String, String>);

impl Nets {
    fn root(&self, pin: &str) -> String {
        let mut at = pin;
        while let Some(up) = self.0.get(at) {
            at = up;
        }
        at.to_string()
    }
    fn join(&mut self, a: &str, b: &str) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.0.insert(b, a);
        }
    }
}

/// A supply's pin, on a board or on a part: no signal goes through it.
fn power(pin: &str) -> bool {
    matches!(
        pin.to_ascii_uppercase().as_str(),
        "5V" | "3V3" | "3.3V" | "VCC" | "VDD" | "VIN" | "V+" | "GND" | "+" | "-"
    )
}

/// Whether @pin is a ground, by its name.
fn ground(pin: &str) -> bool {
    pin.starts_with("GND") || matches!(pin, "-" | "OUT-" | "VSS" | "GROUND")
}

/// What a part has to be wired to before it works, besides its signals.
struct Feed {
    /// The supply it usually takes, to say it; None, it takes none.
    supply: Option<&'static str>,
    ground: bool,
    /// Any of the two does, and through a resistor too: a button's other leg.
    either: bool,
}

fn feed(kind: &Kind) -> Feed {
    let (supply, ground, either) = match kind.id {
        // On the module's bridge, or a module that plugs in whole.
        "tt_motor" | "robotics" | "ov5640" => (None, false, false),
        "pushbutton" | "ntc_thermistor" => (None, false, true),
        // The encoder's + only feeds its pull-ups, and the chip has its own.
        "led" | "ky040" => (None, true, false),
        "sg90" | "sts3215" | "ws2812" | "mhz19b" => (Some("5V"), true, false),
        _ => (Some("3V3"), true, false),
    };
    Feed { supply, ground, either }
}

/// Every wire, the supply's too: where 5V, 3V3 and GND get to.
#[derive(Default)]
struct Supply {
    /// Metal to metal, and through resistors as well.
    straight: Nets,
    through: Nets,
    pins: BTreeMap<String, BTreeSet<String>>,
}

impl Supply {
    fn join(&mut self, a: &str, b: &str) {
        self.straight.join(a, b);
        self.through.join(a, b);
    }

    /// What @id misses to work, with its signals on the pins @kind has: the
    /// wires to say. Empty, it is fed.
    fn missing(&self, id: &str, kind: &Kind) -> Vec<&'static str> {
        let feed = feed(kind);
        let rails = ["-", "+"].map(|r| self.straight.root(r));
        let mut gpios: BTreeSet<String> =
            parts::J3.into_iter().map(|g| self.straight.root(&format!("J3.{g}"))).collect();
        gpios.retain(|g| !rails.contains(g));
        let signal = |pin: &str| gpios.contains(&self.straight.root(&format!("{id}.{pin}")));
        let reaches = |nets: &Nets, rail: &str| {
            let rail = nets.root(rail);
            // The leg a signal comes in by does not feed it: a pull-up is no supply.
            let pins = self.pins.get(id).into_iter().flatten();
            pins.filter(|p| !signal(p)).any(|p| nets.root(&format!("{id}.{p}")) == rail)
        };
        if feed.either {
            let fed = reaches(&self.through, "-") || reaches(&self.through, "+");
            return if fed { vec![] } else { vec!["GND"] };
        }
        let mut missing = vec![];
        if let Some(supply) = feed.supply.filter(|_| !reaches(&self.straight, "+")) {
            missing.push(supply);
        }
        // A LED's resistor may be on either side of it.
        if feed.ground && !reaches(if kind.id == "led" { &self.through } else { &self.straight }, "-") {
            missing.push("GND");
        }
        missing
    }
}

/// The J3 pin a board prints as @pin: IO12 on the Kode Dot, GPIO12 on the
/// Maker; and for each output of the Robotics' bridge, the input that rules it.
fn header(pin: &str) -> Option<u8> {
    const BRIDGE: [(&str, u8); 4] = [("AOUT1", 20), ("AOUT2", 21), ("BOUT1", 13), ("BOUT2", 14)];
    if let Some((_, g)) = BRIDGE.iter().find(|(n, _)| *n == pin) {
        return Some(*g);
    }
    let g = pin.strip_prefix("GPIO").or_else(|| pin.strip_prefix("IO"))?.parse().ok()?;
    parts::J3.contains(&g).then_some(g)
}

/// A breadboard's hole as the strip of five it belongs to: b5 is 5a, h5 is 5f.
fn strip(pin: &str) -> Option<String> {
    let (row, column) = (pin.chars().next()?, pin.get(1..)?.parse::<u8>().ok()?);
    match row {
        'a'..='e' => Some(format!("{column}a")),
        'f'..='j' => Some(format!("{column}f")),
        _ => None,
    }
}

/// kode-emu's part for this one, and whether it had to be guessed.
fn kind_of(part: &Value) -> Result<Option<(&'static Kind, bool)>, Said> {
    if let Some(asked) = part["emulate"].as_str() {
        let kind = parts::kind(asked).ok_or_else(|| {
            let known: Vec<&str> = parts::kinds().map(|k| k.id).collect();
            said!(
                "{0} asks to be emulated as {1}, which Kode Emu does not have. It has: {2}",
                part["id"].as_str().unwrap_or(""),
                asked,
                known.join(", ")
            )
            .plainly("{0} does nothing: Kode Emu does not have that part yet")
        })?;
        return Ok(Some((kind, false)));
    }
    // Its file says all it does: nothing to guess.
    if part["part"].is_string() {
        return Ok(None);
    }
    // And so with one of Kode's own models.
    if part["model"] == "kode:tt-motor" {
        return Ok(parts::kind("tt_motor").map(|k| (k, false)));
    }
    // By its name, letters and digits only: "KY-040" is ky040.
    let name: String = part["name"].as_str().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect();
    let name = name.to_ascii_lowercase();
    // With whether it is only the nearest that kode-emu has.
    const NAMES: [(&str, &str, bool); 14] = [
        ("sts3215", "sts3215", false),
        ("ttmotor", "tt_motor", false),
        ("vl53l1", "vl53l1x", false),
        ("sg90", "sg90", false),
        ("mg90", "sg90", true),
        ("microservo", "sg90", true),
        ("sht31", "sht31", false),
        ("ssd1306", "ssd1306", false),
        ("tmp123", "tmp123", false),
        ("mhz19", "mhz19b", false),
        ("ky040", "ky040", false),
        ("dht22", "dht22", false),
        ("ws2812", "ws2812", false),
        ("potentiometer", "potentiometer", false),
    ];
    if let Some((_, id, near)) = NAMES.iter().find(|(n, ..)| name.contains(n)) {
        return Ok(parts::kind(id).map(|k| (k, *near)));
    }
    let id = match part["kind"].as_str() {
        Some("led") => "led",
        Some("button") => "pushbutton",
        _ => return Ok(None),
    };
    Ok(parts::kind(id).map(|k| (k, false)))
}

/// The header's analog pins, as the board prints them.
fn analog_pins() -> String {
    let pins: Vec<String> =
        (1..=14).filter(|p| parts::analog(*p)).filter_map(parts::gpio).map(|g| format!("IO{g}")).collect();
    pins.join(", ")
}

/// What the parts and their wires put on J3, and what there is to say of it.
#[derive(Debug)]
struct Wired {
    j3: Vec<Plugged>,
    notes: Vec<Said>,
    pins: Option<String>,
}

fn wire(parts_json: &Value, circuit: &Value, own: &library::Own) -> Result<Wired, Said> {
    let versioned = format::is(parts_json);
    let list = parts_json["parts"].as_array().ok_or_else(|| said!("hardware/parts.json has no list of parts"))?;
    let mut by_id: BTreeMap<&str, &Value> = BTreeMap::new();
    for p in list {
        let id = p["id"].as_str().ok_or_else(|| said!("A part in hardware/parts.json has no id"))?;
        if by_id.insert(id, p).is_some() {
            return Err(said!("Two parts in hardware/parts.json have the same id, {0}", id));
        }
    }
    let maker = |id: &str| is(by_id[id], "kode:maker", "maker");
    let robotics = |id: &str| is(by_id[id], "kode:robotics", "robotics");
    let board = |id: &str| board(by_id[id]);
    let holes = |id: &str| maker(id) || is(by_id[id], "kode:breadboard-", "breadboard");
    // A resistor, not a potentiometer someone calls passive.
    let passive = |id: &str| by_id[id]["kind"] == "passive" && matches!(kind_of(by_id[id]), Ok(None));

    let mut nets = Nets::default();
    let mut supply = Supply::default();
    // Where a wire's end is, for the supply: a rail, a hole or a part's pin.
    let place = |id: &str, pin: &str| -> String {
        let up = pin.to_ascii_uppercase();
        // What feeds others: a board, a battery, or the way out of a converter.
        let source = by_id[id]["kind"] == "power" || by_id[id]["kind"] == "board";
        let out = up.starts_with("OUT") || up.starts_with("VOUT");
        let unknown = matches!(kind_of(by_id[id]), Ok(None)) && !passive(id) && !holes(id);
        let rail = (board(id) && power(pin)) || source || (unknown && out);
        match strip(pin) {
            Some(s) if holes(id) => format!("{id}.{s}"),
            _ if board(id) && header(pin).is_some() => format!("J3.{}", header(pin).unwrap_or(0)),
            _ if rail => if ground(&up) { "-" } else { "+" }.to_string(),
            _ => format!("{id}.{up}"),
        }
    };
    // Each part's pins that carry a signal.
    let mut used: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for c in circuit["connections"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let mut ends = vec![];
        for end in ["from", "to"] {
            let said = c[end].as_str().unwrap_or("");
            let (id, pin) = said
                .split_once('.')
                .filter(|(id, pin)| by_id.contains_key(id) && !pin.is_empty())
                .ok_or_else(|| {
                    said!("A wire goes to {0}, and there is no such part in hardware/parts.json", format!("{said:?}"))
                })?;
            // The library knows the pins of its parts: a wrong one is a slip.
            let known = by_id[id]["part"].as_str().and_then(|p| own.part(p)).map(library::Part::pins);
            if known.is_some_and(|k| !k.iter().any(|n| n.eq_ignore_ascii_case(pin)))
                && !(holes(id) && strip(pin).is_some())
                && !(board(id) && header(pin).is_some())
            {
                return Err(said!("A wire goes to {0} on {1}, which has no such pin", pin, id));
            }
            ends.push((id, pin));
        }
        let [a, b] = [0, 1].map(|i| place(ends[i].0, ends[i].1));
        supply.join(&a, &b);
        for ((id, pin), at) in ends.iter().zip([&a, &b]) {
            supply.pins.entry((*id).to_string()).or_default().insert(pin.to_ascii_uppercase());
            if passive(id) {
                supply.through.join(at, &format!("{id}.through"));
            }
        }
        if matches!(c["function"].as_str(), Some("power" | "ground")) || ends.iter().any(|(_, pin)| power(pin)) {
            continue;
        }
        let mut names = vec![];
        for (id, pin) in ends {
            names.push(match (header(pin), strip(pin)) {
                (Some(g), _) if board(id) => format!("J3.{g}"),
                (_, Some(s)) if holes(id) => format!("{id}.{s}"),
                _ if board(id) => return Err(said!("A wire goes to {0} on {1}, which has no such pin", pin, id)),
                _ => {
                    used.entry(id).or_default().insert(pin);
                    // A resistor on the way: one side is the other.
                    if passive(id) {
                        format!("{id}.through")
                    } else {
                        format!("{id}.{pin}")
                    }
                }
            });
        }
        nets.join(&names[0], &names[1]);
    }

    let reaches = |id: &str, pin: &str| {
        let net = nets.root(&format!("{id}.{pin}"));
        parts::J3.into_iter().find(|g| nets.root(&format!("J3.{g}")) == net)
    };
    let (mut asked, mut notes, mut on_pins) = (vec![], vec![], vec![]);
    // The Robotics plugs in whole, the way that keeps its analog pins.
    if let Some(id) = by_id.keys().find(|id| robotics(id)) {
        asked.push(json!({"name": on_j3(id), "kind": "robotics", "pins": {
            "SCL": "IO8", "SDA": "IO9", "SERVO": "IO11", "NFAULT": "IO12", "BIN1": "IO13", "BIN2": "IO14",
            "AIN2": "IO21", "NSLEEP": "IO19", "AIN1": "IO20",
        }}));
    }
    // A module that plugs in whole, and that the app would find nothing of.
    for (id, p) in by_id.iter().filter(|(id, p)| p["part"].is_string() && p["kind"] == "module" && !board(id)) {
        notes.push(
            said!(
                "Kode Emu only shows {0} so far, a {1}: the app will not notice it",
                id,
                p["name"].as_str().unwrap_or("")
            )
            .plainly("{0} is only to look at: Kode Emu does not make it work yet"),
        );
    }
    // What each pin of the header has: the part, its pin and what kind of line it is.
    let mut taken: BTreeMap<String, (String, &str, parts::Wire)> = BTreeMap::new();
    for (id, pins) in &used {
        let part = by_id[id];
        if passive(id) {
            continue;
        }
        let Some((kind, guessed)) = kind_of(part)? else {
            notes.push(
                said!("{0} is wired, but Kode Emu does not have that part yet: the app will not notice it", id)
                    .plainly("{0} does nothing: Kode Emu does not have that part yet"),
            );
            continue;
        };
        if by_id[id]["kind"] == "module" {
            continue;
        }
        let mut at = serde_json::Map::new();
        for (name, _) in kind.pins {
            // A part of one signal: the pin that reaches J3, whatever it is
            // printed as (a servo's SIG, PWM or S; a button's 1).
            let g = pins
                .iter()
                .filter(|p| p.eq_ignore_ascii_case(name) || kind.pins.len() == 1)
                .find_map(|p| reaches(id, p));
            if let Some(g) = g {
                at.insert((*name).to_string(), json!(format!("IO{g}")));
            }
        }
        if let Some((missing, _)) = kind.pins.iter().find(|(n, _)| !at.contains_key(*n)) {
            notes.push(
                said!("{0} is not plugged in: its {1} pin reaches no pin of the Kode Dot", id, missing)
                    .plainly("{0} does nothing: it is not well plugged in"),
            );
            continue;
        }
        if guessed {
            notes.push(said!("{0} is taken for a {1} by its name", id, kind.label));
        }
        if part["qty"].as_u64().unwrap_or(1) > 1 {
            notes.push(said!("There are {1} of {0}, but the circuit wires one: one is plugged in", id, part["qty"]));
        }
        // Said here by the part's own name, before J3 says it by its positions.
        for (pin, wire) in kind.pins {
            let g = at[*pin].as_str().unwrap_or("").to_string();
            let analog =
                (1..=14).any(|pos| parts::analog(pos) && parts::gpio(pos).is_some_and(|n| g == format!("IO{n}")));
            if *wire == parts::Wire::Analog && !analog {
                return Err(said!(
                    "{0} needs an analog pin and is on {1}. The analog ones are {2}",
                    id,
                    g,
                    analog_pins()
                ));
            }
            if let Some((other, other_pin, other_wire)) = taken.get(&g) {
                // Two parts on one bus: the same line on the same pin.
                if !(matches!(wire, parts::Wire::I2c | parts::Wire::Bus) && *other_wire == *wire && other_pin == pin) {
                    return Err(said!("{0} and {1} are both on {2}: only one can be", other, id, g));
                }
            }
            taken.insert(g, (id.to_string(), *pin, *wire));
        }
        on_pins.push(pins::reached(id, kind, &at));
        let missing = supply.missing(id, kind);
        if !missing.is_empty() {
            notes.push(
                said!("{0} has no power, so it does nothing: wire it to {1}", id, missing.join(", "))
                    .plainly("{0} does nothing: it has no power"),
            );
            continue;
        }
        asked.push(json!({"name": on_j3(id), "kind": kind.id, "pins": at, "id": part["options"]["id"]}));
    }
    let j3 = parts::plan(&json!(asked)).map_err(|e| said!("The circuit does not fit the Kode Dot: {0}", e))?;
    let pins = versioned.then(|| pins::header(&on_pins, by_id.keys().any(|id| robotics(id))));
    Ok(Wired { j3, notes, pins })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wired(parts: Value, wires: &[(&str, &str)]) -> Result<(Vec<Plugged>, Vec<Said>), Said> {
        let c: Vec<Value> = wires.iter().map(|(a, b)| json!({"from": a, "to": b, "function": "digital"})).collect();
        wire(&json!({"parts": parts}), &json!({"connections": c}), &library::Own::default()).map(|w| (w.j3, w.notes))
    }

    fn dot_and(part: Value) -> Value {
        json!([{"id": "dot", "name": "Kode Dot", "kind": "board"},
               {"id": "maker", "name": "Maker", "kind": "module", "model": "kode:maker"},
               {"id": "r", "name": "330", "kind": "passive"}, part])
    }

    #[test]
    fn kode_s_own_motor_needs_no_emulate() {
        let part = |model: &str| json!({"id": "m", "name": "Left", "kind": "actuator", "model": model});
        assert_eq!(kind_of(&part("kode:tt-motor")).unwrap().map(|(k, g)| (k.id, g)), Some(("tt_motor", false)));
        assert!(kind_of(&part("kode:tt-wheel")).unwrap().is_none());
    }

    /// The examples as they were before the format had versions: people have projects like them.
    #[test]
    fn a_project_with_no_version_is_read_as_ever() {
        let was = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/before-versions");
        for (project, j3) in [
            ("dimmer", "knob potentiometer, light led, switch pushbutton"),
            ("servo-arm", "elbow sg90, shoulder sg90"),
            (
                "line-follower",
                "robotics robotics, distance vl53l1x, left tt_motor, lift sg90, line line_sensor, right tt_motor",
            ),
        ] {
            let file = |f: &str| read(&was.join(project), f).unwrap();
            let circuit = file("circuit.json");
            let (parts, notes) = format::read(file("parts.json"), &circuit, &library::Own::default()).unwrap();
            assert!(notes.is_empty() && parts == file("parts.json"), "{project}");
            let w = wire(&parts, &circuit, &library::Own::default()).unwrap();
            let is: Vec<String> = w.j3.iter().map(|p| format!("{} {}", p.name, p.kind.id)).collect();
            assert_eq!((is.join(", ").as_str(), w.pins, w.notes.len()), (j3, None, 0), "{project}");
        }
    }

    #[test]
    fn a_project_of_version_1_goes_by_the_library() {
        let parts = json!({"version": 1, "parts": [
            {"id": "dot", "part": "kode:dot"}, {"id": "maker", "part": "kode:maker"},
            {"id": "servo-door", "part": "kode:servo"}, {"id": "mesh", "part": "kode:mesh"}]});
        let wire = |more: Value| {
            let mut c =
                json!([{"from": "servo-door.5V", "to": "maker.5V"}, {"from": "servo-door.GND", "to": "maker.GND"}]);
            c.as_array_mut().unwrap().push(more);
            let c = json!({"connections": c});
            wire(&format::read(parts.clone(), &c, &library::Own::default())?.0, &c, &library::Own::default())
        };
        let w = wire(json!({"from": "servo-door.SIG", "to": "maker.GPIO12"})).unwrap();
        assert!(w.pins.unwrap().contains("#define SERVO_DOOR_PIN  12\n"));
        assert_eq!((w.j3.len(), w.j3[0].name.as_str(), w.notes.len()), (1, "servo_door", 1), "{:?}", w.notes);
        assert!(w.notes[0].to_string().contains("only shows mesh"));
        let e = wire(json!({"from": "servo-door.PWM", "to": "maker.GPIO12"})).unwrap_err();
        assert_eq!(e.to_string(), "A wire goes to PWM on servo-door, which has no such pin");
    }

    #[test]
    fn a_project_s_own_part_is_as_good_as_the_library_s() {
        let t = crate::build::tests::Tmp::new("project-own");
        std::fs::create_dir_all(t.0.join("hardware/own-parts")).unwrap();
        let put = |f: &str, v: Value| std::fs::write(t.0.join(f), v.to_string()).unwrap();
        put(
            PARTS,
            json!({"version": 1, "parts": [{"id": "dot", "part": "kode:dot"},
            {"id": "tof-front", "part": "own:tof"}, {"id": "soil", "part": "own:soil"}]}),
        );
        put(
            CIRCUIT,
            json!({"connections": [
            {"from": "tof-front.SCL", "to": "dot.IO8"}, {"from": "tof-front.SDA", "to": "dot.IO9"},
            {"from": "tof-front.VCC", "to": "dot.3V3"}, {"from": "tof-front.GND", "to": "dot.GND"},
            {"from": "soil.AOUT", "to": "dot.IO16"}]}),
        );
        let open = || KodeProject::open(&t.0).unwrap();
        assert!(open().unwrap_err().to_string().ends_with("hardware/own-parts/tof.json"));
        let tof = |more: Value| {
            let pins: Vec<Value> =
                ["SCL", "SDA", "VCC", "GND"].iter().map(|n| json!({"name": n, "at": [[0, 0, 0.002]]})).collect();
            let mut it = json!({"name": "Laser", "kind": "sensor", "acts_as": "vl53l1x", "pins": pins});
            it.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            put("hardware/own-parts/tof.json", it);
        };
        tof(json!({}));
        // Called as one Kode Emu knows, but its file does not say it acts as it.
        put("hardware/own-parts/soil.json", json!({"name": "SHT31", "pins": [{"name": "AOUT"}]}));
        let k = open().unwrap();
        assert_eq!((k.j3.len(), k.j3[0].name.as_str(), k.j3[0].kind.id), (1, "tof_front", "vl53l1x"));
        let notes: Vec<String> = k.notes.iter().map(ToString::to_string).collect();
        assert!(notes.len() == 1 && notes[0].starts_with("soil is wired, but"), "{notes:?}");
        let about = k.about();
        assert_eq!((&about["parts"][1]["name"], &about["own"][0]["part"]), (&json!("Laser"), &json!("own:tof")));
        assert_eq!(
            (&about["own"][0]["pins"][0]["at"], &about["own"][1]["pins"][0]["at"]),
            (&json!([[0, 0, 0.002]]), &json!([]))
        );
        assert!(k.pins.as_ref().unwrap().contains("TOF_FRONT_SDA"));
        // What does not fit is said, and the rest goes on.
        tof(json!({"acts_as": "robotics", "kind": "board", "weight": 3}));
        let k = open().unwrap();
        let notes = k.notes.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
        for what in ["weight is not in the format", "cannot be board", "act as robotics", "tof-front is wired, but"] {
            assert!(notes.contains(what), "{what}: {notes}");
        }
        assert!(k.j3.is_empty());
        for (wrong, says) in [
            (json!({"pins": [{"name": "SCL", "at": [[0, 0, 2]]}]}), "in metres"),
            (json!({"pins": [{}]}), "has a name"),
        ] {
            tof(wrong);
            assert!(open().unwrap_err().to_string().contains(says));
        }
        put(PARTS, json!({"version": 1, "parts": [{"id": "x", "part": "own:../parts"}]}));
        assert!(open().unwrap_err().to_string().contains("is not described"));
    }

    #[test]
    fn smart_servos_are_chained_on_one_wire() {
        let parts = json!({"version": 1, "parts": [
            {"id": "dot", "part": "kode:dot"}, {"id": "maker", "part": "kode:maker"},
            {"id": "smart-servo-base", "part": "kode:smart-servo"},
            {"id": "smart-servo-elbow", "part": "kode:smart-servo", "options": {"id": 2}}]});
        let c = json!({"connections": [
            {"from": "smart-servo-base.DATA", "to": "maker.GPIO12"},
            {"from": "smart-servo-base.5V", "to": "maker.5V"}, {"from": "smart-servo-base.GND", "to": "maker.GND"},
            // From the other socket of the first.
            {"from": "smart-servo-elbow.DATA", "to": "smart-servo-base.DATA"},
            {"from": "smart-servo-elbow.5V", "to": "smart-servo-base.5V"},
            {"from": "smart-servo-elbow.GND", "to": "smart-servo-base.GND"}]});
        let own = Default::default();
        let w = wire(&format::read(parts, &c, &own).unwrap().0, &c, &own).unwrap();
        assert!(w.notes.is_empty(), "{:?}", w.notes);
        let pins = w.pins.unwrap();
        assert!(pins.contains("#define SMART_SERVO_BASE_PIN   12\n#define SMART_SERVO_ELBOW_PIN  12\n"), "{pins}");
        let crate::uarts::Talks::Bus { on: 12, servos } = &parts::serial(&w.j3)[0] else { panic!("no bus") };
        let ids: Vec<u8> = servos.iter().map(|s| s.lock().unwrap().id()).collect();
        assert_eq!(ids, [1, 2]);
        // The table has the same two.
        let table = parts::wired(&w.j3).smart;
        assert!(table.iter().zip(servos).all(|((_, a), b)| std::sync::Arc::ptr_eq(a, b)) && table.len() == 2);
    }

    #[test]
    fn a_project_s_tests_and_what_is_too_big_to_travel_are_found() {
        let t = crate::build::tests::Tmp::new("project-extras");
        for d in ["hardware/design", "tests"] {
            std::fs::create_dir_all(t.0.join(d)).unwrap();
        }
        std::fs::write(t.0.join(PARTS), r#"{"parts": []}"#).unwrap();
        for f in ["b.json", "a.json", "notes.txt"] {
            std::fs::write(t.0.join("tests").join(f), "{}").unwrap();
        }
        std::fs::File::create(t.0.join("hardware/design/big.sc")).unwrap().set_len(TOO_BIG + 1).unwrap();
        std::fs::File::create(t.0.join("hardware/design/fits.sc")).unwrap().set_len(TOO_BIG).unwrap();
        let k = KodeProject::open(&t.0).unwrap().unwrap();
        assert_eq!(k.tests().iter().map(|p| name(p)).collect::<Vec<_>>(), ["a.json", "b.json"]);
        let said: Vec<String> = k.too_big().iter().map(ToString::to_string).collect();
        assert!(said.len() == 1 && said[0].starts_with("hardware/design/big.sc weighs 10 MB"), "{said:?}");
    }

    #[test]
    fn a_robot_s_motors_and_sensors_go_through_the_robotics() {
        let parts = json!([
            {"id": "dot", "name": "Kode Dot"}, {"id": "robotics", "name": "Robotics module", "model": "kode:robotics"},
            {"id": "left", "name": "TT motor", "kind": "actuator"},
            {"id": "lift", "name": "Kode micro servo", "emulate": "sg90"},
            {"id": "line", "name": "Line sensor", "emulate": "line_sensor"},
            {"id": "laser", "name": "VL53L1X"}]);
        let wires = [
            ("left.1", "robotics.AOUT1"),
            ("left.2", "robotics.AOUT2"),
            ("lift.SIG", "robotics.GPIO11"),
            ("line.OUT1", "robotics.GPIO16"),
            ("line.OUT2", "robotics.GPIO17"),
            ("line.OUT3", "robotics.GPIO18"),
            ("laser.SCL", "robotics.GPIO8"),
            ("laser.SDA", "robotics.GPIO9"),
            ("lift.5V", "robotics.5V"),
            ("lift.GND", "robotics.GND"),
            ("line.VCC", "robotics.3V3"),
            ("line.GND", "robotics.GND"),
            // One after the other.
            ("laser.VCC", "line.VCC"),
            ("laser.GND", "line.GND"),
        ];
        let (j3, notes) = wired(parts, &wires).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(j3.len(), 5);
        let w = parts::wired(&j3);
        assert_eq!((w.motors[0].part.as_str(), w.motors[0].inputs, w.motors[0].awake), ("left", [20, 21], 19));
        assert_eq!((w.eyes.len(), w.rangers.len(), w.servos.len()), (3, 1, 1));
    }

    #[test]
    fn a_servo_goes_where_its_signal_does_whatever_the_pin_is_called() {
        let servo = json!({"id": "left-arm", "name": "Servo", "kind": "actuator", "emulate": "sg90"});
        let (j3, notes) = wired(
            dot_and(servo),
            &[("left-arm.PWM", "dot.IO12"), ("left-arm.VCC", "dot.5V"), ("dot.GND", "left-arm.GND")],
        )
        .unwrap();
        assert_eq!(j3[0].name, "left_arm");
        assert_eq!(parts::gpio(j3[0].pins["SIG"]), Some(12));
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn a_wire_goes_through_the_breadboard_and_a_resistor() {
        let led = json!({"id": "led", "name": "Red LED", "kind": "led"});
        let (j3, _) = wired(
            dot_and(led),
            &[("led.A", "maker.c9"), ("maker.a9", "r.1"), ("r.2", "maker.GPIO11"), ("led.K", "maker.GND")],
        )
        .unwrap();
        assert_eq!(parts::gpio(j3[0].pins["A"]), Some(11));
    }

    #[test]
    fn the_supply_joins_nothing() {
        let oled = json!({"id": "oled", "name": "OLED SSD1306", "kind": "display"});
        let (j3, _) = wired(
            dot_and(oled),
            &[
                ("oled.scl", "dot.IO8"),
                ("oled.SDA", "dot.IO9"),
                ("dot.IO8", "dot.3V3"),
                ("dot.IO9", "dot.3V3"),
                ("oled.VCC", "dot.3V3"),
                ("oled.GND", "dot.GND"),
            ],
        )
        .unwrap();
        assert_eq!((parts::gpio(j3[0].pins["SCL"]), parts::gpio(j3[0].pins["SDA"])), (Some(8), Some(9)));
    }

    #[test]
    fn a_part_with_no_power_is_not_there_and_says_its_wire() {
        // Whether it is plugged in, and what is said to be missing.
        let try_it = |part: Value, wires: &[(&str, &str)]| {
            let (j3, notes) = wired(dot_and(part), wires).unwrap();
            let no: Vec<&Said> = notes.iter().filter(|n| n.to_string().contains("has no power")).collect();
            assert_eq!(j3.is_empty(), !no.is_empty(), "{notes:?}");
            no.first().map_or(String::new(), |n| n.with[1].clone())
        };
        let servo = || json!({"id": "s", "name": "Servo", "kind": "actuator", "emulate": "sg90"});
        let sig = ("s.SIG", "maker.GPIO12");
        let (five, gnd) = (("s.5V", "maker.5V"), ("maker.GND", "s.GND"));
        assert_eq!(try_it(servo(), &[sig]), "5V, GND");
        assert_eq!(try_it(servo(), &[sig, five]), "GND");
        assert_eq!(try_it(servo(), &[sig, gnd]), "5V");
        assert_eq!(try_it(servo(), &[sig, five, gnd]), "");
        // Whatever its pins are called, and by the breadboard.
        assert_eq!(
            try_it(servo(), &[sig, ("s.red", "maker.a1"), ("maker.e1", "maker.5V"), ("s.brown", "dot.GND")]),
            ""
        );
        assert_eq!(
            try_it(servo(), &[sig, ("s.red", "maker.a1"), ("maker.e2", "maker.5V"), ("s.brown", "dot.GND")]),
            "5V"
        );
        // A pull-up on its signal is no supply.
        let oled = json!({"id": "o", "name": "SSD1306", "kind": "display"});
        let bus = [("o.SCL", "dot.IO8"), ("o.SDA", "dot.IO9"), ("o.SDA", "r.1"), ("r.2", "dot.3V3")];
        assert_eq!(try_it(oled, &bus), "3V3, GND");
        // A LED and a button want only the way back, through a resistor too.
        let led = || json!({"id": "l", "name": "LED", "kind": "led"});
        assert_eq!(try_it(led(), &[("l.A", "maker.GPIO11")]), "GND");
        assert_eq!(try_it(led(), &[("l.A", "maker.GPIO11"), ("l.K", "r.1"), ("r.2", "maker.GND")]), "");
        let button = || json!({"id": "b", "name": "Button", "kind": "button"});
        assert_eq!(try_it(button(), &[("b.1", "maker.GPIO14"), ("b.1", "r.1"), ("r.2", "maker.3V3")]), "GND");
        assert_eq!(try_it(button(), &[("b.1", "maker.GPIO14"), ("b.2", "maker.3V3")]), "");
    }

    #[test]
    fn a_battery_of_its_own_feeds_a_part() {
        let parts = json!([{"id": "dot", "name": "Kode Dot", "kind": "board"},
            {"id": "s", "name": "Servo", "kind": "actuator", "emulate": "sg90"},
            {"id": "pack", "name": "4 x AA", "kind": "power"}]);
        let wires = [("s.SIG", "dot.IO12"), ("s.5V", "pack.+"), ("s.GND", "pack.-"), ("pack.-", "dot.GND")];
        let (j3, notes) = wired(parts, &wires).unwrap();
        assert!(j3.len() == 1 && notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn what_it_cannot_emulate_it_says_and_what_is_wrong_it_refuses() {
        let soil = json!({"id": "soil", "name": "Capacitive soil moisture sensor v1.2", "kind": "sensor"});
        let (j3, notes) = wired(dot_and(soil.clone()), &[("soil.AOUT", "maker.GPIO16")]).unwrap();
        assert!(j3.is_empty() && notes[0].to_string().starts_with("soil "), "{notes:?}");
        assert!(wired(dot_and(soil.clone()), &[("soil.AOUT", "dot.IO40")]).unwrap_err().to_string().contains("IO40"));
        assert!(wired(dot_and(soil), &[("sail.AOUT", "dot.IO16")]).unwrap_err().to_string().contains("sail"));
        let knob = json!({"id": "knob", "name": "Potentiometer", "kind": "sensor"});
        assert!(wired(dot_and(knob), &[("knob.W", "dot.IO8")]).unwrap_err().to_string().contains("analog"));
        let two = json!([{"id": "dot", "name": "Kode Dot", "kind": "board"}, {"id": "a", "name": "LED", "kind": "led"},
                         {"id": "b", "name": "LED", "kind": "led"}]);
        let e = wired(two, &[("a.A", "dot.IO11"), ("b.A", "dot.IO11"), ("a.K", "dot.GND"), ("b.K", "dot.GND")])
            .unwrap_err();
        assert_eq!(e.to_string(), "a and b are both on IO11: only one can be");
        let odd = json!({"id": "x", "name": "x", "kind": "sensor", "emulate": "lidar"});
        assert!(wired(dot_and(odd), &[("x.TX", "dot.IO8")]).unwrap_err().to_string().contains("lidar"));
    }

    #[test]
    fn the_app_is_the_newest_build_and_is_never_made_here() {
        let root = std::env::temp_dir().join(format!("kode-emu-kode-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        assert!(KodeProject::open(&root).is_none());
        write(PARTS, r#"{"parts": []}"#);
        write("firmware/arm/CMakeLists.txt", "project(arm)");
        let p = KodeProject::open(&root).unwrap().unwrap();
        assert!(p.scene().is_none());
        assert!(p.app(&mut vec![]).unwrap_err().to_string().contains("firmware/arm is not built yet"));
        write(".kode/artifacts/firmware/arm/arm.bin", "cloud");
        assert!(p.app(&mut vec![]).unwrap().ends_with(".kode/artifacts/firmware/arm/arm.bin"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        write("firmware/arm/build/my_app.bin", "local");
        write("firmware/arm/build/project_description.json", r#"{"app_bin": "my_app.bin"}"#);
        assert!(p.app(&mut vec![]).unwrap().ends_with("firmware/arm/build/my_app.bin"));
        // Two apps: the first that is built, and it is said.
        write("firmware/aaa/CMakeLists.txt", "project(aaa)");
        let mut notes = vec![];
        assert!(p.app(&mut notes).unwrap().ends_with("firmware/arm/build/my_app.bin"));
        assert_eq!(notes[0].with, ["arm", "aaa"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
