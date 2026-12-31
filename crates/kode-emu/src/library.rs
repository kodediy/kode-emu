//! Kode's parts, one file each in `library/`: what a project may ask for with
//! `"part": "kode:servo"`. Each says what it is called, the pins it has, the
//! options it is bought with, and its figures with where each comes from. The
//! reading of a project, the design's weights, the guide of an AI and the page
//! all go by it, so nothing of a part is said twice.

use std::path::Path;
use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use crate::parts::{self, Kind};

const PREFIX: &str = "kode:";

/// In the order they are shown.
const FILES: [(&str, &str); 17] = [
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
    ("line-sensor", include_str!("../../../library/line-sensor.json")),
    ("distance-sensor", include_str!("../../../library/distance-sensor.json")),
    ("led", include_str!("../../../library/led.json")),
    ("button", include_str!("../../../library/button.json")),
    ("potentiometer", include_str!("../../../library/potentiometer.json")),
    ("resistor", include_str!("../../../library/resistor.json")),
];

/// One part: its file, read.
#[derive(Debug)]
pub struct Part {
    /// Its name in the library, `servo`: what a project's id begins with.
    pub short: &'static str,
    file: Value,
}

/// Every part.
pub fn all() -> &'static [Part] {
    static ALL: OnceLock<Vec<Part>> = OnceLock::new();
    ALL.get_or_init(|| {
        let read = |(short, text): &(&'static str, &str)| Part {
            short,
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

impl Part {
    /// `kode:servo`.
    pub fn name(&self) -> String {
        format!("{PREFIX}{}", self.short)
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
    fn said(&self, models: &Path) -> Value {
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
        let mut known: Vec<&str> = all().iter().map(|p| p.short).collect();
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
