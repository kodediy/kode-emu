//! Kode's parts, one file each in `library/`: what a project may ask for with
//! `"part": "kode:servo"`. Each says what it is called, the pins it has, the
//! options it is bought with, and its figures with where each comes from. The
//! reading of a project, the design's weights, the guide of an AI and the page
//! all go by it, so nothing of a part is said twice.
//!
//! What it does not have, a project brings in its own `hardware/own-parts/`, in
//! files like these, and asks for it with `"part": "own:soil-sensor"` ([`Own`]).

use std::path::Path;
use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use crate::open::{said, Said};
use crate::parts::{self, Kind};

const PREFIX: &str = "kode:";
/// Where a project has the parts that are its own, one file each.
pub const OWNS: &str = "hardware/own-parts";
pub const OWN: &str = "own:";
/// What its file may say: the same as Kode's, but what only Kode's need.
const FIELDS: [&str; 8] = ["name", "summary", "kind", "acts_as", "pins", "options", "figures", "print"];
/// What it may be. A board or a module is not its own: the Kode Dot takes them whole.
const SORTS: [&str; 8] = ["sensor", "motor", "light", "input", "passive", "mechanical", "power", "accessory"];

/// In the order they are shown.
const FILES: [(&str, &str); 15] = [
    ("dot", include_str!("../../../library/dot.json")),
    ("maker", include_str!("../../../library/maker.json")),
    ("robotics", include_str!("../../../library/robotics.json")),
    ("camera", include_str!("../../../library/camera.json")),
    ("mesh", include_str!("../../../library/mesh.json")),
    ("fck", include_str!("../../../library/fck.json")),
    ("charging-base", include_str!("../../../library/charging-base.json")),
    ("servo", include_str!("../../../library/servo.json")),
    ("smart-servo", include_str!("../../../library/smart-servo.json")),
    ("tt-motor", include_str!("../../../library/tt-motor.json")),
    ("tt-wheel", include_str!("../../../library/tt-wheel.json")),
    ("led", include_str!("../../../library/led.json")),
    ("button", include_str!("../../../library/button.json")),
    ("potentiometer", include_str!("../../../library/potentiometer.json")),
    ("resistor", include_str!("../../../library/resistor.json")),
];

/// One part: its file, read.
#[derive(Debug)]
pub struct Part {
    /// Its name in the library, `servo`: what a project's id begins with.
    pub short: String,
    prefix: &'static str,
    file: Value,
}

/// Every part.
pub fn all() -> &'static [Part] {
    static ALL: OnceLock<Vec<Part>> = OnceLock::new();
    ALL.get_or_init(|| {
        let read = |(short, text): &(&'static str, &str)| Part {
            short: (*short).to_string(),
            prefix: PREFIX,
            file: serde_json::from_str(text).unwrap_or_else(|e| panic!("library/{short}.json: {e}")),
        };
        FILES.iter().map(read).collect()
    })
}

/// The part a project calls @part: `kode:servo`. `kode:dc-motor` is what the
/// motor was called before it had this name.
pub fn part(part: &str) -> Option<&'static Part> {
    let short = part.strip_prefix(PREFIX)?;
    let short = if short == "dc-motor" { "tt-motor" } else { short };
    all().iter().find(|p| p.short == short)
}

/// The parts that a project describes itself: those of its parts.json, read
/// from its folder.
#[derive(Debug, Default)]
pub struct Own(Vec<Part>);

impl Own {
    /// Those that @parts, a parts.json, asks for, of the project in @root. One
    /// it does not have is copied from @mine, the person's own ([`crate::mine`]).
    pub fn read(root: &Path, parts: &Value, mine: &Path, notes: &mut Vec<Said>) -> Result<Own, Said> {
        let mut own = Own::default();
        for asked in parts["parts"].as_array().into_iter().flatten().filter_map(|p| p["part"].as_str()) {
            let Some(short) = asked.strip_prefix(OWN).filter(|_| own.part(asked).is_none()) else { continue };
            let at = format!("{OWNS}/{short}.json");
            if crate::format::tidy(short) && !root.join(&at).is_file() {
                notes.extend(crate::mine::lend(mine, short, root));
            }
            if !crate::format::tidy(short) || !root.join(&at).is_file() {
                return Err(said!("{0} is not described in the project: it needs its file, {1}", asked, at));
            }
            own.0.push(Own::one(root, short, &at, notes)?);
        }
        Ok(own)
    }

    /// The one called @short, whose file is @at in @root.
    pub fn one(root: &Path, short: &str, at: &str, notes: &mut Vec<Said>) -> Result<Part, Said> {
        let file = checked(crate::kode_project::read(root, at)?, short, at, notes)?;
        Ok(Part { short: short.to_string(), prefix: OWN, file })
    }

    /// The part called @name, the project's or Kode's.
    pub fn part(&self, name: &str) -> Option<&Part> {
        match name.strip_prefix(OWN) {
            Some(short) => self.0.iter().find(|p| p.short == short),
            None => part(name),
        }
    }

    /// Their files, for a page.
    pub fn said(&self) -> Vec<Value> {
        self.0.iter().map(|p| p.said(Path::new(""))).collect()
    }
}

/// @file, which describes the project's own part @short and is at @at, with
/// what it leaves out filled in. What does not fit is said in @notes.
fn checked(mut file: Value, short: &str, at: &str, notes: &mut Vec<Said>) -> Result<Value, Said> {
    crate::format::unknown(at, &file, &FIELDS, notes);
    let Some(is) = file.as_object_mut() else { return Err(said!("{0} is not a part: it has no fields", at)) };
    is.retain(|k, _| FIELDS.contains(&k.as_str()));
    is.insert("part".into(), json!(format!("{OWN}{short}")));
    if !is.get("name").is_some_and(Value::is_string) {
        is.insert("name".into(), json!(crate::format::words(short)));
    }
    if !is.get("options").is_some_and(Value::is_object) {
        is.insert("options".into(), json!({}));
    }
    let pins = is.entry("pins").or_insert(json!([]));
    let good = |p: &Value| p["name"].as_str().is_some_and(|n| !n.is_empty());
    if !pins.as_array().is_some_and(|all| all.iter().all(good)) {
        return Err(said!("{0}: its pins are a list, and each has a name", at));
    }
    // As far as a metre from its middle: it was written in millimetres.
    let places = pins.as_array().into_iter().flatten().filter_map(|p| p["at"].as_array()).flatten();
    if places.filter_map(Value::as_array).flatten().filter_map(Value::as_f64).any(|v| v.abs() >= 1.0) {
        return Err(said!("{0}: where its pins are is said in metres, 0.005 for 5 mm", at));
    }
    let kind = is.get("kind").and_then(Value::as_str).unwrap_or("accessory").to_string();
    if !SORTS.contains(&kind.as_str()) {
        notes.push(said!("{0}: its kind cannot be {1}. It can be: {2}", at, kind, SORTS.join(", ")));
    }
    is.insert("kind".into(), json!(if SORTS.contains(&kind.as_str()) { &kind } else { "accessory" }));
    let acts = is.get("acts_as").and_then(Value::as_str).map(str::to_string);
    if let Some(acts) = acts.filter(|a| !behaviours().any(|k| k == a)) {
        let known: Vec<&str> = behaviours().collect();
        notes.push(said!("{0}: Kode Emu does not know how to act as {1}. It knows: {2}", at, acts, known.join(", ")));
        is.insert("acts_as".into(), Value::Null);
    }
    Ok(file)
}

/// What a part of a project may act as: all but the modules.
fn behaviours() -> impl Iterator<Item = &'static str> {
    let module = |id: &str| all().iter().any(|p| p.kind() == "module" && p.file["acts_as"] == id);
    parts::kinds().map(|k| k.id).filter(move |id| !module(id))
}

impl Part {
    /// `kode:servo`, or `own:soil-sensor`.
    pub fn name(&self) -> String {
        format!("{}{}", self.prefix, self.short)
    }

    /// What people call it.
    pub fn title(&self) -> &str {
        self.file["name"].as_str().unwrap_or("")
    }

    pub fn kind(&self) -> &str {
        self.file["kind"].as_str().unwrap_or("")
    }

    /// Which of kode-emu's parts it is; None, nothing the app would notice.
    pub fn acts_as(&self) -> Option<&'static Kind> {
        self.file["acts_as"].as_str().and_then(parts::kind)
    }

    /// Its pins, once each.
    pub fn pins(&self) -> Vec<&str> {
        let mut pins: Vec<&str> = vec![];
        for p in self.file["pins"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str()) {
            if !pins.contains(&p) {
                pins.push(p);
            }
        }
        pins
    }

    pub fn options(&self) -> &Map<String, Value> {
        self.file["options"].as_object().expect("a part's options")
    }

    /// What it weighs and touches with, in MuJoCo's words and in the frame of
    /// the site that says where it is (docs/MAKING.md).
    pub fn geoms(&self) -> Option<Vec<String>> {
        let shapes = self.file["shapes"].as_array()?;
        let mut kg = self.file["figures"]["weight"]["value"].as_f64().unwrap_or(0.0) / 1000.0;
        let numbers = |v: &Value| {
            let each: Vec<String> = v.as_array().into_iter().flatten().map(ToString::to_string).collect();
            each.join(" ")
        };
        let geom = |s: &Value| {
            let mass = std::mem::take(&mut kg);
            let mut g = format!(
                r#"<geom type="{}" pos="{}" size="{}" mass="{mass}""#,
                s["type"].as_str().unwrap_or("box"),
                numbers(&s["pos"]),
                numbers(&s["size"])
            );
            if s["friction"].is_array() {
                g += &format!(r#" friction="{}""#, numbers(&s["friction"]));
            }
            g += r#" group="3""#;
            // Inside what holds it: it weighs, and touches nothing.
            if s["touches"] == json!(false) {
                g += r#" contype="0" conaffinity="0""#;
            }
            g + "/>"
        };
        Some(shapes.iter().map(geom).collect())
    }

    /// Its file, with where each pin is in its 3D model, in metres: @models is
    /// the folder of the models, which know it for some.
    pub fn said(&self, models: &Path) -> Value {
        let mut said = self.file.clone();
        if let Some(o) = said.as_object_mut() {
            o.remove("shapes");
        }
        let model = self.file["model"].as_str().unwrap_or("").trim_end_matches(".glb");
        let text = std::fs::read_to_string(models.join(format!("{model}.pins.json"))).unwrap_or_default();
        let there: Value = serde_json::from_str(&text).unwrap_or_default();
        for p in said["pins"].as_array_mut().into_iter().flatten() {
            let called = p["in_model"].as_str().or(p["name"].as_str()).unwrap_or("").to_string();
            if p["at"].is_null() {
                p["at"] = there["pins"].get(&called).cloned().unwrap_or_else(|| json!([]));
            }
            if let Some(p) = p.as_object_mut() {
                p.remove("in_model");
            }
        }
        said
    }
}

/// The whole library, for a page: `GET /api/library`.
pub fn catalogue(models: &Path) -> Value {
    json!({"parts": all().iter().map(|p| p.said(models)).collect::<Vec<_>>()})
}

/// The same for the guide, as a table's rows.
pub fn rows() -> String {
    let row = |p: &Part| {
        let options: Vec<String> = p
            .options()
            .iter()
            .map(|(name, o)| {
                let values: Vec<String> = o["values"].as_array().into_iter().flatten().map(value).collect();
                format!("`{name}`: {} ({} if not said)", values.join(", "), value(&o["default"]))
            })
            .collect();
        let shown = if p.file["shown_only"] == json!(true) { " Only shown so far, not simulated." } else { "" };
        let stand_in = if p.file["provisional"] == json!(true) { " (provisional)" } else { "" };
        format!(
            "| `{}` | {}{stand_in}. {}{shown} | {} | {} |\n",
            p.name(),
            p.title(),
            p.file["summary"].as_str().unwrap_or(""),
            p.pins().join(", "),
            options.join("; ")
        )
    };
    all().iter().map(row).collect()
}

/// Where the design of each part that has one is, to be measured.
pub fn designs(folder: &Path) -> String {
    let files = all().iter().map(|p| (p.name(), folder.join(format!("{}.sc", p.short))));
    let there = files.filter(|(_, f)| f.is_file());
    there.map(|(name, f)| format!("- `{name}` is drawn in `{}`.\n", f.display())).collect()
}

/// An option's value as a person reads it: red, 330.
pub fn value(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_is_a_part_and_says_what_it_must() {
        let folder = crate::files::home().join("library");
        let mut there: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|f| f.extension().is_some_and(|x| x == "json"))
            .map(|f| f.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        there.sort();
        let mut known: Vec<&str> = all().iter().map(|p| p.short.as_str()).collect();
        known.sort_unstable();
        assert_eq!(there, known);
        const TYPES: [&str; 9] = ["supply", "ground", "serial", "pwm", "digital", "analog", "i2c", "motor", "passive"];
        for p in all() {
            let f = &p.file;
            assert_eq!(part(f["part"].as_str().unwrap()).unwrap().short, p.short);
            for what in ["name", "summary"] {
                assert!(f[what].as_str().is_some_and(|t| !t.is_empty()), "{}: {what}", p.short);
            }
            assert!(f["provisional"].is_boolean() && !p.kind().is_empty(), "{}", p.short);
            for pin in f["pins"].as_array().unwrap() {
                assert!(TYPES.contains(&pin["type"].as_str().unwrap()), "{}: {pin}", p.short);
            }
            for (name, o) in p.options() {
                assert!(o["values"].as_array().unwrap().contains(&o["default"]), "{}: {name}", p.short);
            }
            // No figure without where it comes from.
            for (name, v) in f["figures"].as_object().unwrap() {
                let origin = ["measured", "datasheet", "estimate"].contains(&v["origin"].as_str().unwrap());
                let source = v["source"].as_str().is_some_and(|s| !s.is_empty());
                assert!(origin && source && v["value"].is_number() && v["unit"].is_string(), "{}: {name}", p.short);
            }
            // What the app would notice has the pins its emulated part goes by. A module plugs in whole.
            if let Some(kind) = p.acts_as().filter(|_| p.kind() != "module") {
                for (pin, _) in kind.pins {
                    assert!(kind.pins.len() == 1 || p.pins().contains(pin), "{}: {pin}", p.short);
                }
            }
            assert!(f["acts_as"].is_null() || p.acts_as().is_some(), "{}", p.short);
        }
    }

    #[test]
    fn the_models_are_there_and_say_where_the_pins_are() {
        let models = crate::files::home().join("web/models");
        let all = catalogue(&models);
        for p in all["parts"].as_array().unwrap() {
            if let Some(m) = p["model"].as_str() {
                assert!(models.join(m).is_file(), "{m}");
                let dot = p["part"] == "kode:dot";
                for pin in p["pins"].as_array().unwrap() {
                    assert!(dot || !pin["at"].as_array().unwrap().is_empty(), "{}: {pin}", p["part"]);
                }
            } else {
                assert_eq!(p["provisional"], true, "{}: shown with no model", p["part"]);
            }
        }
    }

    /// The models are made in another repository, renders-3d, from which tools/models/take.py brings
    /// them, leaving in from.json what each came from. Nothing of theirs is mended here.
    #[test]
    fn the_models_are_as_they_came_and_what_is_made_of_them_is_of_the_same() {
        use sha2::{Digest, Sha256};
        let home = crate::files::home();
        let models = home.join("web/models");
        let hash = |f: &Path| {
            let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect::<String>()
        };
        let from: Value = serde_json::from_slice(&std::fs::read(models.join("from.json")).unwrap()).unwrap();
        let names = std::fs::read_dir(&models).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        let files: Vec<String> = names.collect();
        for name in files.iter().filter_map(|f| f.strip_suffix(".glb")) {
            let came = &from[name];
            for what in ["glb", "pins.json"] {
                let file = models.join(format!("{name}.{what}"));
                assert_eq!(
                    came[what],
                    hash(&file),
                    "{}: not as renders-3d left it: run tools/models/take.py {name}",
                    file.display()
                );
            }
            if let Some(sc) = came["sc"].as_str() {
                let p = all().iter().find(|p| p.file["model"] == format!("{name}.glb")).unwrap();
                let file = home.join(format!("library/{}.sc", p.short));
                assert_eq!(
                    sc,
                    hash(&file),
                    "{}: not as renders-3d left it: run tools/models/take.py {name}",
                    file.display()
                );
            }
            let made_of_it = |end: &str| files.iter().any(|f| f.starts_with(&format!("{name}.")) && f.ends_with(end));
            for (what, there) in [("shade", made_of_it(".shade")), ("astc", made_of_it(".astc.gz"))] {
                assert!(
                    !there || came[what] == came["glb"],
                    "{name}: its {what} is of an older model: run tools/models/take.py {name}"
                );
            }
        }
    }

    /// This repository is public: what has a housing comes with its outside alone, filled with black.
    #[test]
    fn a_housing_shows_nothing_of_its_inside() {
        for name in ["kode-dot", "fck-module", "mesh-module", "charging-base"] {
            let glb = std::fs::read(crate::files::home().join(format!("web/models/{name}.glb"))).unwrap();
            let size = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
            let about: Value = serde_json::from_slice(&glb[20..20 + size]).unwrap();
            let has = |what: &str| about["nodes"].as_array().unwrap().iter().any(|n| n["name"] == what);
            assert!(has("FILL"), "{name}.glb is not its skin alone");
        }
    }

    #[test]
    fn the_weight_is_in_its_first_shape() {
        let servo = part("kode:servo").unwrap().geoms().unwrap();
        assert!(servo[0].contains(r#"mass="0.0134""#) && servo[1].contains(r#"mass="0""#), "{servo:?}");
        assert!(part("kode:dc-motor").unwrap().geoms().unwrap()[0].contains("contype"));
        assert!(part("kode:led").unwrap().geoms().is_none() && part("servo").is_none());
    }
}
