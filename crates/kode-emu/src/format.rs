//! A project's format, from version 1 on: what each part is, its library says
//! ([`crate::library`]), so a line of parts.json only calls it and picks its
//! options. It is read here into what the rest of kode-emu goes by, which is
//! how a project with no version, an earlier one, is still written.

use serde_json::{json, Value};

use crate::library::{self, Own, Part};
use crate::open::{said, Said};

/// The one written today. It goes up only when an earlier kode-emu would read
/// a project wrong.
const VERSION: u64 = 1;

/// Whether @parts has this format, and not the one with no version.
pub fn is(parts: &Value) -> bool {
    parts["version"].is_u64()
}

/// @parts and @circuit as the rest of kode-emu takes them, with what there is
/// to say of them. What is not in Kode's library is in @own. A project with no version comes back as it is.
pub fn read(parts: Value, circuit: &Value, own: &Own) -> Result<(Value, Vec<Said>), Said> {
    let mut notes = vec![];
    let mut parts = parts;
    if parts["version"].is_null() {
        if !lines(&parts, "parts").any(|p| p["part"].is_string()) {
            return Ok((parts, notes));
        }
        notes.push(said!("hardware/parts.json does not say its version: it is taken for {0}", VERSION));
        parts["version"] = json!(VERSION);
    }
    match parts["version"].as_u64() {
        Some(v) if v > VERSION => {
            return Err(said!("This project has version {0} of the format, and this Kode Emu reads up to {1}: get the newest Kode Emu", v, VERSION));
        }
        Some(1..) => {}
        _ => return Err(said!("The version in hardware/parts.json has to be a whole number, such as {0}", VERSION)),
    }
    unknown("hardware/parts.json", &parts, &["version", "title", "summary", "parts"], &mut notes);
    unknown("hardware/circuit.json", circuit, &["connections"], &mut notes);
    for (i, c) in lines(circuit, "connections").enumerate() {
        unknown(&format!("circuit.json, {}", i + 1), c, &["from", "to", "note"], &mut notes);
    }
    for p in parts["parts"].as_array_mut().into_iter().flatten() {
        let id = p["id"].as_str().ok_or_else(|| said!("A part in hardware/parts.json has no id"))?.to_string();
        unknown(&id, p, &["id", "part", "print", "options", "qty"], &mut notes);
        let asked = p["part"].as_str().map(str::to_string);
        match (asked, p["print"].is_object()) {
            (Some(asked), false) => {
                let of = own.part(&asked).ok_or_else(|| {
                    let known: Vec<String> = library::all().iter().map(Part::name).collect();
                    said!("{0} is a {1}, which is not in Kode's library. It has: {2}. Another one is described in the project, as own:name in hardware/own-parts/name.json", id, asked, known.join(", "))
                })?;
                if !called_as(&id, &of.short) {
                    notes.push(said!("{0} would be called {1}, or {1}- and which of them it is", id, of.short));
                }
                fill(p, &id, of, &mut notes);
            }
            (None, true) => {
                if !tidy(&id) {
                    notes.push(said!("{0} would be written in lowercase, with hyphens", id));
                }
                p["name"] = json!(words(&id));
                p["kind"] = json!("accessory");
            }
            _ => return Err(said!("{0} has to say either part or print, and only one of them", id)),
        }
    }
    Ok((parts, notes))
}

/// @p with what its part of the library is.
fn fill(p: &mut Value, id: &str, of: &Part, notes: &mut Vec<Said>) {
    let mut options = json!({});
    for (name, o) in of.options() {
        options[name] = o["default"].clone();
    }
    for (name, asked) in p["options"].as_object().into_iter().flatten() {
        let Some(o) = of.options().get(name) else {
            notes.push(said!("{0} has no option called {1}", id, name));
            continue;
        };
        let values = o["values"].as_array().map(Vec::as_slice).unwrap_or_default();
        if values.contains(asked) {
            options[name] = asked.clone();
        } else {
            let values: Vec<String> = values.iter().map(library::value).collect();
            notes.push(said!(
                "{0} cannot be {1}. It can be: {2}",
                id,
                format!("{name} {}", library::value(asked)),
                values.join(", ")
            ));
        }
    }
    p["options"] = options;
    p["part"] = json!(of.name());
    p["model"] = json!(of.name());
    p["name"] = json!(of.title());
    p["kind"] = json!(of.kind());
    p["emulate"] = json!(of.acts_as().map(|k| k.id));
}

fn lines<'a>(of: &'a Value, list: &str) -> impl Iterator<Item = &'a Value> {
    of[list].as_array().into_iter().flatten()
}

/// @id as a person reads it: lift-arm is Lift arm.
pub fn words(id: &str) -> String {
    let mut words = id.replace('-', " ");
    if let Some(first) = words.get(..1).map(str::to_uppercase) {
        words.replace_range(..1, &first);
    }
    words
}

/// What of @it is none of @known: said, for it does nothing.
pub fn unknown(place: &str, it: &Value, known: &[&str], notes: &mut Vec<Said>) {
    let odd: Vec<&str> =
        it.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).filter(|k| !known.contains(k)).collect();
    if !odd.is_empty() {
        notes.push(said!("{0}: {1} is not in the format, and does nothing", place, odd.join(", ")));
    }
}

/// Lowercase letters, digits, and hyphens between them.
pub fn tidy(id: &str) -> bool {
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    id.split('-').all(word)
}

/// Whether @id is @part's name, or begins with it: servo, servo-door.
fn called_as(id: &str, part: &str) -> bool {
    tidy(id) && id.strip_prefix(part).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(parts: Value) -> Vec<String> {
        read(json!({"version": 1, "parts": parts}), &json!({}), &Own::default())
            .unwrap()
            .1
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_part_is_what_the_library_says() {
        let asked = json!({"version": 1, "parts": [
            {"id": "servo-door", "part": "kode:servo"},
            {"id": "led", "part": "kode:led", "options": {"color": "green"}},
            {"id": "resistor", "part": "kode:resistor"},
            {"id": "lift-arm", "print": {"file": "print/lift-arm.3mf"}}]});
        let (read, notes) = read(asked, &json!({}), &Own::default()).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let p = &read["parts"];
        assert_eq!((&p[0]["emulate"], &p[0]["name"]), (&json!("sg90"), &json!("Micro servo")));
        assert_eq!((&p[1]["options"]["color"], &p[2]["options"]["ohms"]), (&json!("green"), &json!(330)));
        assert_eq!((&p[2]["emulate"], &p[2]["kind"]), (&Value::Null, &json!("passive")));
        assert_eq!(p[3]["name"], "Lift arm");
    }

    #[test]
    fn what_does_not_fit_the_format_is_said() {
        let said = |p: Value| notes(json!([p])).join("; ");
        assert_eq!(
            said(json!({"id": "door", "part": "kode:servo"})),
            "door would be called servo, or servo- and which of them it is"
        );
        assert!(said(json!({"id": "servo2", "part": "kode:servo"})).contains("would be called"));
        assert!(said(json!({"id": "Lift_arm", "print": {}})).contains("lowercase"));
        assert!(said(json!({"id": "servo", "part": "kode:servo", "notes": "x"})).contains("notes is not in the format"));
        assert_eq!(
            said(json!({"id": "led", "part": "kode:led", "options": {"color": "pink", "size": 5}})),
            "led cannot be color pink. It can be: red, green, blue, yellow, white; led has no option called size"
        );
        let wrong =
            |p: Value| read(json!({"version": 1, "parts": [p]}), &json!({}), &Own::default()).unwrap_err().to_string();
        assert!(wrong(json!({"id": "x", "part": "kode:lidar"})).contains("kode:dot, kode:maker"));
        assert!(wrong(json!({"id": "x"})).contains("either"));
        assert!(wrong(json!({"id": "x", "part": "kode:led", "print": {}})).contains("either"));
    }

    #[test]
    fn a_version_is_read_or_said() {
        let v = |v: Value| {
            read(json!({"version": v, "parts": []}), &json!({}), &Own::default()).map(|_| ()).map_err(|e| e.to_string())
        };
        assert!(v(json!(1)).is_ok());
        assert!(v(json!(2)).unwrap_err().contains("newest Kode Emu"));
        assert!(v(json!("1")).is_err() && v(json!(1.5)).is_err() && v(json!(0)).is_err());
        let old = json!({"parts": [{"id": "x", "name": "x", "kind": "sensor", "notes": "x"}]});
        let (same, notes) = read(old.clone(), &json!({}), &Own::default()).unwrap();
        assert!(same == old && notes.is_empty() && !is(&same));
        let (new, notes) =
            read(json!({"parts": [{"id": "dot", "part": "kode:dot"}]}), &json!({}), &Own::default()).unwrap();
        assert!(is(&new) && notes.len() == 1);
    }
}
