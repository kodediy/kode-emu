//! A Kode project: the folder of one invention, as Kode's cloud, its console
//! and its `kode` CLI keep it (<https://api.kode.diy/agents/hardware.md> and
//! `files.md`). kode-emu reads it and never writes in it.
//!
//! ```text
//! my-project/
//!   hardware/parts.json         the parts: which one is the Kode Dot, which a servo
//!   hardware/circuit.json       the wires, pin by pin: what is on J3, and where
//!   hardware/physics/scene.xml  how it moves (MuJoCo's MJCF); kode-emu's proposal
//!   firmware/<app>/             the app, built outside kode-emu
//! ```
//!
//! Two things are not in Kode's contract today: `hardware/physics/`, and a
//! part's `"emulate": "sg90"`, which says which of kode-emu's parts it is.
//! Without `emulate`, a part is taken by its name or its `kind`, and one that
//! is not recognised is said and left out.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::parts::{self, Kind, Plugged};

const PARTS: &str = "hardware/parts.json";
const CIRCUIT: &str = "hardware/circuit.json";
const SCENE: &str = "hardware/physics/scene.xml";

/// What kode-emu takes from the folder.
#[derive(Debug)]
pub struct KodeProject {
    root: PathBuf,
    pub j3: Vec<Plugged>,
    parts: Value,
    /// What a person should know of the reading: a part left out, one guessed.
    pub notes: Vec<String>,
}

impl KodeProject {
    /// @dir as a Kode project; None, when it has no `hardware/parts.json`.
    pub fn open(dir: &Path) -> Option<Result<KodeProject, String>> {
        let root = dir.canonicalize().ok()?;
        root.join(PARTS).is_file().then(|| {
            let parts = read(&root.join(PARTS))?;
            let circuit = if root.join(CIRCUIT).is_file() { read(&root.join(CIRCUIT))? } else { json!({}) };
            let (j3, notes) = wire(&parts, &circuit)?;
            Ok(KodeProject { root, j3, notes, parts })
        })
    }

    /// What was read, on the terminal, with @app the build it runs.
    pub fn say(&self, app: &Path) {
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        eprintln!("kode-emu: the Kode project {name}, with {}", app.display());
        for p in &self.j3 {
            let pins: Vec<String> =
                p.pins.iter().map(|(n, pos)| format!("{n} on IO{}", parts::gpio(*pos).unwrap_or_default())).collect();
            eprintln!("kode-emu:   {}: {}, {}", p.name, p.kind.label, pins.join(", "));
        }
        for n in &self.notes {
            eprintln!("kode-emu:   {n}");
        }
    }

    /// What a page says of it: its title, its summary, and its parts, each
    /// with the name J3 has it by.
    pub fn about(&self) -> Value {
        let folder = self.root.file_name().unwrap_or_default().to_string_lossy();
        let parts: Vec<Value> = self.parts["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                let mut p = p.clone();
                p["j3"] = json!(p["id"].as_str().unwrap_or("").replace('-', "_"));
                p
            })
            .collect();
        json!({
            "title": self.parts["title"].as_str().unwrap_or(&folder),
            "summary": self.parts["summary"],
            "parts": parts,
        })
    }

    /// The MuJoCo scene its servos move, when it has one.
    pub fn scene(&self) -> Option<PathBuf> {
        Some(self.root.join(SCENE)).filter(|p| p.is_file())
    }

    /// The app, already built: the newest of what `kode build` downloaded and
    /// what `idf.py build` made. With several apps, the first by name.
    pub fn app(&self) -> Result<PathBuf, String> {
        let mut apps: Vec<PathBuf> = entries(&self.root.join("firmware"));
        apps.retain(|p| p.join("CMakeLists.txt").is_file());
        apps.sort();
        let app = apps.first().ok_or_else(|| format!("{} has no firmware/<app>", self.root.display()))?;
        let name = app.file_name().unwrap_or_default();
        let mut built = entries(&self.root.join(".kode/artifacts/firmware").join(name));
        built.retain(|p| p.extension().is_some_and(|x| x == "bin"));
        let build = app.join("build");
        if let Some(bin) = read(&build.join("project_description.json")).ok().and_then(|d| {
            let bin = build.join(d["app_bin"].as_str()?);
            bin.is_file().then_some(bin)
        }) {
            built.push(bin);
        }
        built.into_iter().max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok()).ok_or_else(|| {
            let name = name.to_string_lossy();
            format!(
                "firmware/{name} is not built, and kode-emu does not build a Kode project: run \
                 `kode build firmware/{name}`, or `idf.py build` in its folder, or give its .bin with --app"
            )
        })
    }
}

fn read(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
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

/// The J3 pin a board prints as @pin: IO12 on the Kode Dot, GPIO12 on the Maker.
fn header(pin: &str) -> Option<u8> {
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
fn kind_of(part: &Value) -> Result<Option<(&'static Kind, bool)>, String> {
    if let Some(asked) = part["emulate"].as_str() {
        let kind = parts::kind(asked).ok_or_else(|| {
            let known: Vec<&str> = parts::kinds().map(|k| k.id).collect();
            format!("{PARTS}: {} emulates {asked:?}, which kode-emu does not have ({})", part["id"], known.join(", "))
        })?;
        return Ok(Some((kind, false)));
    }
    // By its name, letters and digits only: "KY-040" is ky040.
    let name: String = part["name"].as_str().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect();
    let name = name.to_ascii_lowercase();
    const NAMES: [(&str, &str); 11] = [
        ("sg90", "sg90"),
        ("mg90", "sg90"),
        ("microservo", "sg90"),
        ("sht31", "sht31"),
        ("ssd1306", "ssd1306"),
        ("tmp123", "tmp123"),
        ("mhz19", "mhz19b"),
        ("ky040", "ky040"),
        ("dht22", "dht22"),
        ("ws2812", "ws2812"),
        ("potentiometer", "potentiometer"),
    ];
    if let Some((_, id)) = NAMES.iter().find(|(n, _)| name.contains(n)) {
        return Ok(parts::kind(id).map(|k| (k, true)));
    }
    let id = match part["kind"].as_str() {
        Some("led") => "led",
        Some("button") => "pushbutton",
        _ => return Ok(None),
    };
    Ok(parts::kind(id).map(|k| (k, false)))
}

/// What the parts and their wires put on J3, and what there is to say of it.
fn wire(parts_json: &Value, circuit: &Value) -> Result<(Vec<Plugged>, Vec<String>), String> {
    let list = parts_json["parts"].as_array().ok_or_else(|| format!("{PARTS}: no list of parts"))?;
    let mut by_id: BTreeMap<&str, &Value> = BTreeMap::new();
    for p in list {
        let id = p["id"].as_str().ok_or_else(|| format!("{PARTS}: a part has no id"))?;
        if by_id.insert(id, p).is_some() {
            return Err(format!("{PARTS}: two parts called {id}"));
        }
    }
    // By its model, or by its name: a part need not say a model.
    let is = |id: &str, model: &str, name: &str| {
        let part = by_id[id];
        match part["model"].as_str() {
            Some(m) => m.starts_with(model),
            None => part["name"].as_str().is_some_and(|n| n.to_ascii_lowercase().contains(name)),
        }
    };
    let maker = |id: &str| is(id, "kode:maker", "maker");
    // The boards with J3 on them: one header, whichever of the two is wired.
    let board = |id: &str| is(id, "kode:dot", "kode dot") || maker(id);
    let holes = |id: &str| maker(id) || is(id, "kode:breadboard-", "breadboard");
    // A resistor, not a potentiometer someone calls passive.
    let passive = |id: &str| by_id[id]["kind"] == "passive" && matches!(kind_of(by_id[id]), Ok(None));

    let mut nets = Nets::default();
    // Each part's pins that carry a signal.
    let mut used: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for c in circuit["connections"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let mut ends = vec![];
        for end in ["from", "to"] {
            let said = c[end].as_str().unwrap_or("");
            let (id, pin) = said
                .split_once('.')
                .filter(|(id, pin)| by_id.contains_key(id) && !pin.is_empty())
                .ok_or_else(|| format!("{CIRCUIT}: {end} {said:?} is not a pin of a part in {PARTS}"))?;
            ends.push((id, pin));
        }
        if matches!(c["function"].as_str(), Some("power" | "ground")) || ends.iter().any(|(_, pin)| power(pin)) {
            continue;
        }
        let mut names = vec![];
        for (id, pin) in ends {
            names.push(match (header(pin), strip(pin)) {
                (Some(g), _) if board(id) => format!("J3.{g}"),
                (_, Some(s)) if holes(id) => format!("{id}.{s}"),
                _ if board(id) => return Err(format!("{CIRCUIT}: {id} has no pin {pin} on its header")),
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

    let on_j3 = |id: &str, pin: &str| {
        let net = nets.root(&format!("{id}.{pin}"));
        parts::J3.into_iter().find(|g| nets.root(&format!("J3.{g}")) == net)
    };
    let (mut asked, mut notes) = (vec![], vec![]);
    for (id, pins) in &used {
        let part = by_id[id];
        if passive(id) {
            continue;
        }
        let Some((kind, guessed)) = kind_of(part)? else {
            notes.push(format!("{id}: wired, but kode-emu has no part for it, so its pins stay silent"));
            continue;
        };
        let mut at = serde_json::Map::new();
        for (name, _) in kind.pins {
            // A part of one signal: the pin that reaches J3, whatever it is
            // printed as (a servo's SIG, PWM or S; a button's 1).
            let g =
                pins.iter().filter(|p| p.eq_ignore_ascii_case(name) || kind.pins.len() == 1).find_map(|p| on_j3(id, p));
            if let Some(g) = g {
                at.insert((*name).to_string(), json!(format!("IO{g}")));
            }
        }
        if let Some((missing, _)) = kind.pins.iter().find(|(n, _)| !at.contains_key(*n)) {
            notes.push(format!("{id}: its {missing} reaches no pin of the Kode Dot's header, so it is not plugged in"));
            continue;
        }
        if guessed {
            notes.push(format!(
                "{id}: taken for kode-emu's {} by its name; \"emulate\" in {PARTS} would say it",
                kind.id
            ));
        }
        if part["qty"].as_u64().unwrap_or(1) > 1 {
            notes.push(format!("{id}: {} of them, but the circuit wires one, so one is plugged in", part["qty"]));
        }
        // esp-emu names a part with letters, digits and _.
        asked.push(json!({"name": id.replace('-', "_"), "kind": kind.id, "pins": at}));
    }
    Ok((parts::plan(&json!(asked)).map_err(|e| format!("{CIRCUIT}: {e}"))?, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wired(parts: Value, wires: &[(&str, &str)]) -> Result<(Vec<Plugged>, Vec<String>), String> {
        let c: Vec<Value> = wires.iter().map(|(a, b)| json!({"from": a, "to": b, "function": "digital"})).collect();
        wire(&json!({"parts": parts}), &json!({"connections": c}))
    }

    fn dot_and(part: Value) -> Value {
        json!([{"id": "dot", "name": "Kode Dot", "kind": "board"},
               {"id": "maker", "name": "Maker", "kind": "module", "model": "kode:maker"},
               {"id": "r", "name": "330", "kind": "passive"}, part])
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
            &[("oled.scl", "dot.IO8"), ("oled.SDA", "dot.IO9"), ("dot.IO8", "dot.3V3"), ("dot.IO9", "dot.3V3")],
        )
        .unwrap();
        assert_eq!((parts::gpio(j3[0].pins["SCL"]), parts::gpio(j3[0].pins["SDA"])), (Some(8), Some(9)));
    }

    #[test]
    fn what_it_cannot_emulate_it_says_and_what_is_wrong_it_refuses() {
        let soil = json!({"id": "soil", "name": "Capacitive soil moisture sensor v1.2", "kind": "sensor"});
        let (j3, notes) = wired(dot_and(soil.clone()), &[("soil.AOUT", "maker.GPIO16")]).unwrap();
        assert!(j3.is_empty() && notes[0].starts_with("soil:"), "{notes:?}");
        assert!(wired(dot_and(soil.clone()), &[("soil.AOUT", "dot.IO40")]).unwrap_err().contains("IO40"));
        assert!(wired(dot_and(soil), &[("sail.AOUT", "dot.IO16")]).unwrap_err().contains("sail"));
        let knob = json!({"id": "knob", "name": "Potentiometer", "kind": "sensor"});
        assert!(wired(dot_and(knob), &[("knob.W", "dot.IO8")]).unwrap_err().contains("analog"));
        let odd = json!({"id": "x", "name": "x", "kind": "sensor", "emulate": "lidar"});
        assert!(wired(dot_and(odd), &[("x.TX", "dot.IO8")]).unwrap_err().contains("lidar"));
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
        assert!(p.app().unwrap_err().contains("kode build firmware/arm"));
        write(".kode/artifacts/firmware/arm/arm.bin", "cloud");
        assert!(p.app().unwrap().ends_with(".kode/artifacts/firmware/arm/arm.bin"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        write("firmware/arm/build/my_app.bin", "local");
        write("firmware/arm/build/project_description.json", r#"{"app_bin": "my_app.bin"}"#);
        assert!(p.app().unwrap().ends_with("firmware/arm/build/my_app.bin"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
