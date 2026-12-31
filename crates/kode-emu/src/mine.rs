//! The person's own library: the parts they have finished in one invention and
//! want for others. It is a folder of theirs, which uninstalling leaves alone,
//! with three files a part:
//!
//! ```text
//! NAME.json  what it is, as a project's own part says it ([`crate::library::Own`])
//! NAME.sc    its design, to be put in another: "path": "own:NAME"
//! NAME.glb   as it is seen
//! ```
//!
//! A project takes a copy of what it uses, so it opens without this folder,
//! and changing a part here changes no invention.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::library::{Own, OWN, OWNS};
use crate::open::{said, Said};

/// The app's name in the person's folders. The app may be called another way one day.
const APP: &str = "KodeEmu";

/// Where they are: the person's choice, or Documents/KodeEmu/Parts.
pub fn folder() -> PathBuf {
    if let Some(chosen) = crate::remember::parts() {
        return chosen;
    }
    match std::env::var_os("KODE_EMU_CACHE").filter(|p| !p.is_empty()) {
        Some(all) => PathBuf::from(all).join("Parts"),
        None => crate::emu::home().join("Documents").join(APP).join("Parts"),
    }
}

/// The file of part @name with @what it ends in; None, @name is no part's or it is not there.
pub fn file(folder: &Path, name: &str, what: &str) -> Option<PathBuf> {
    let at = folder.join(format!("{name}.{what}"));
    (crate::format::tidy(name) && at.is_file()).then_some(at)
}

/// The names of those in @folder, in order. One is there once it has its .json, the last to be written.
pub fn names(folder: &Path) -> Vec<String> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let named = files.filter_map(|f| f.file_name().to_str()?.strip_suffix(".json").map(str::to_string));
    let mut all: Vec<String> = named.filter(|n| crate::format::tidy(n)).collect();
    all.sort();
    all
}

/// Them all, as the library says its own. One that cannot be read is left out, and said in the terminal.
pub fn catalogue(folder: &Path) -> Vec<Value> {
    let read = |name: String| match Own::one(folder, &name, &format!("{name}.json"), &mut vec![]) {
        Ok(part) => Some(part.said(Path::new(""))),
        Err(e) => {
            eprintln!("kode-emu: {}: {e}", folder.display());
            None
        }
    };
    names(folder).into_iter().filter_map(read).collect()
}

/// Them as the guide's rows say them.
pub fn rows(folder: &Path) -> String {
    let row = |p: Value| {
        let pins: Vec<&str> = p["pins"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str()).collect();
        let text = |k: &str| p[k].as_str().unwrap_or("").replace('|', "/");
        format!("| `{}` | {}. {} | {} |\n", text("part"), text("name"), text("summary"), pins.join(", "))
    };
    let rows: String = catalogue(folder).into_iter().map(row).collect();
    if rows.is_empty() {
        return "They have none yet.\n".into();
    }
    format!("| `part` | what it is | its pins |\n|---|---|---|\n{rows}")
}

/// The project in @root asks for part @name and does not have it: a copy, if it is in @folder.
pub fn lend(folder: &Path, name: &str, root: &Path) -> Option<Said> {
    let from = file(folder, name, "json")?;
    let to = root.join(OWNS);
    std::fs::create_dir_all(&to).ok()?;
    std::fs::copy(from, to.join(format!("{name}.json"))).ok()?;
    Some(said!(
        "{0} comes from My parts: the project has its own copy now, in {1}",
        name,
        format!("{OWNS}/{name}.json")
    ))
}

/// Part @id of the project in @root, into @folder: the name it has there. With
/// one called like it there already, it takes its place only with @again.
pub fn keep(folder: &Path, root: &Path, id: &str, again: bool) -> Result<String, Said> {
    let parts = crate::kode_project::read(root, "hardware/parts.json")?;
    let part = parts["parts"].as_array().into_iter().flatten().find(|p| p["id"] == id);
    let part = part.ok_or_else(|| said!("There is no part called {0} in the project", id))?;
    let own = part["part"].as_str().and_then(|p| p.strip_prefix(OWN));
    let (name, is) = match own {
        Some(short) => (short, crate::kode_project::read(root, &format!("{OWNS}/{short}.json"))?),
        None if part["print"].is_object() => {
            // Whoever uses it prints it again: only of what.
            let print = json!({"material": part["print"]["material"]});
            (id, json!({"name": crate::format::words(id), "kind": "mechanical", "print": print}))
        }
        None => return Err(said!("{0} is Kode's: it is in the library already", id)),
    };
    if !crate::format::tidy(name) {
        return Err(said!("{0} would be written in lowercase, with hyphens", name));
    }
    if !again && file(folder, name, "json").is_some() {
        return Err(said!("There is already a part called {0} in My parts", name));
    }
    let wrong = |e: String| said!("{0} could not be saved in My parts: {1}", name, e);
    let io = |e: std::io::Error| wrong(e.to_string());
    std::fs::create_dir_all(folder).map_err(io)?;
    // All of it apart first: what was there stays if something goes wrong.
    let work = folder.join(format!(".{name}-{}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(io)?;
    let made = (|| {
        crate::design::alone(root, id, &work)?;
        let text = serde_json::to_string_pretty(&is).map_err(|e| e.to_string())?;
        std::fs::write(work.join("part.json"), text + "\n").map_err(|e| e.to_string())?;
        ["sc", "glb", "json"].iter().try_for_each(|what| {
            std::fs::rename(work.join(format!("part.{what}")), folder.join(format!("{name}.{what}")))
                .map_err(|e| e.to_string())
        })
    })();
    let _ = std::fs::remove_dir_all(&work);
    made.map(|()| name.to_string()).map_err(wrong)
}

/// Part @name out of @folder, to the Trash. The projects that use it keep their copy.
pub fn forget(folder: &Path, name: &str) -> Result<(), Said> {
    if file(folder, name, "json").is_none() {
        return Err(said!("There is no part called {0} in My parts", name));
    }
    for at in ["json", "sc", "glb"].iter().filter_map(|what| file(folder, name, what)) {
        // Only the Mac has the Trash that this knows.
        let gone =
            if cfg!(target_os = "macos") { crate::uninstall::trash(&at) } else { std::fs::remove_file(&at).is_ok() };
        if !gone {
            return Err(said!("{0} could not be taken out of My parts", name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_lent_as_a_copy_and_what_the_project_has_stays() {
        let t = crate::build::tests::Tmp::new("mine");
        let (mine, root) = (t.0.join("Parts"), t.0.join("lamp"));
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(root.join("hardware")).unwrap();
        let soil = |name: &str| json!({"name": name, "pins": [{"name": "AOUT"}]}).to_string();
        std::fs::write(mine.join("soil.json"), soil("Soil | sensor")).unwrap();
        std::fs::write(mine.join("Not one.json"), "{").unwrap();
        std::fs::write(mine.join("broken.json"), "{").unwrap();
        assert_eq!(names(&mine), ["broken", "soil"]);
        let all = catalogue(&mine);
        assert_eq!((all.len(), &all[0]["part"]), (1, &json!("own:soil")));
        assert!(rows(&mine).ends_with("| `own:soil` | Soil / sensor.  | AOUT |\n"));
        assert!(rows(&t.0.join("nowhere")).starts_with("They have none"));

        assert!(lend(&mine, "../soil", &root).is_none() && lend(&mine, "rain", &root).is_none());
        assert!(lend(&mine, "soil", &root).is_some());
        std::fs::write(mine.join("soil.json"), soil("Another")).unwrap();
        let parts = json!({"parts": [{"id": "soil", "part": "own:soil"}]});
        let own = Own::read(&root, &parts, &mine, &mut vec![]).unwrap();
        assert_eq!(own.part("own:soil").unwrap().title(), "Soil | sensor");

        if cfg!(not(target_os = "macos")) {
            forget(&mine, "soil").unwrap();
            assert!(names(&mine) == ["broken"] && forget(&mine, "soil").is_err());
            assert!(Own::read(&root, &parts, &mine, &mut vec![]).is_ok());
        }
    }

    #[test]
    fn what_cannot_be_kept_is_said_and_leaves_nothing() {
        let t = crate::build::tests::Tmp::new("mine-keep");
        std::fs::create_dir_all(t.0.join("hardware")).unwrap();
        let parts = json!({"parts": [{"id": "servo", "part": "kode:servo"}, {"id": "arm", "print": {"file": "print/arm.3mf"}}]});
        std::fs::write(t.0.join("hardware/parts.json"), parts.to_string()).unwrap();
        let mine = t.0.join("Parts");
        let why = |id: &str| keep(&mine, &t.0, id, false).unwrap_err().to_string();
        assert!(why("servo").contains("is Kode's") && why("leg").contains("no part called leg"));
        assert!(why("arm").contains("could not be saved"));
        assert_eq!(std::fs::read_dir(&mine).unwrap().count(), 0);
    }
}
