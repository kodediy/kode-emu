//! What Kode Emu says to a person, in the language they choose: American
//! English until they do, whatever the computer is in. The texts are in English
//! in the code; `ui/languages/es.json` has each of them in Spanish, and another
//! language is another file there (docs/TRANSLATING.md). A text that a language
//! lacks is said in English.
//!
//! The choice is kept here for all of it: the page, which gets it as a module,
//! and the app's own menus and questions (app/src/mac.rs), which ask
//! `kode-emu language`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::{json, Value};

type Words = BTreeMap<String, String>;

const ENGLISH: &str = "en-US";

fn file(code: &str) -> PathBuf {
    crate::files::home().join("ui/languages").join(format!("{code}.json"))
}

fn words_of(code: &str) -> Words {
    let Ok(text) = std::fs::read(file(code)) else { return Words::new() };
    serde_json::from_slice(&text).unwrap_or_else(|e| {
        eprintln!("kode-emu: {}: {e}", file(code).display());
        Words::new()
    })
}

/// Each language there is, and what it calls itself: how its file says "English".
fn all() -> BTreeMap<String, String> {
    let mut all = BTreeMap::from([(ENGLISH.to_string(), "English".to_string())]);
    for f in std::fs::read_dir(file(ENGLISH).with_file_name("")).into_iter().flatten().flatten() {
        let path = f.path();
        if let (Some(code), true) =
            (path.file_stem().and_then(|s| s.to_str()), path.extension().is_some_and(|x| x == "json"))
        {
            all.extend(words_of(code).remove("English").map(|name| (code.to_string(), name)));
        }
    }
    all
}

fn kept() -> PathBuf {
    crate::emu::kept("language".as_ref())
}

/// The one the person chose; English, if none or if it is not there any more.
fn chosen() -> String {
    let code = std::fs::read_to_string(kept()).unwrap_or_default();
    Some(code.trim().to_string()).filter(|c| all().contains_key(c)).unwrap_or_else(|| ENGLISH.into())
}

pub fn choose(code: &str) -> Result<(), String> {
    if !all().contains_key(code) {
        return Err(format!("there is no language {code}"));
    }
    let at = kept();
    let folder = at.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder.and_then(|()| std::fs::write(&at, code)).map_err(|e| format!("{}: {e}", at.display()))
}

/// @text in the person's language.
pub fn t(text: &str) -> String {
    words_of(&chosen()).remove(text).unwrap_or_else(|| text.into())
}

/// The language, those there are, and the texts in it.
pub fn json() -> Value {
    let language = chosen();
    json!({"words": words_of(&language), "languages": all(), "language": language})
}

/// The same for a page to import, there before the rest of its code runs.
pub fn module() -> String {
    format!("export const {{ language, languages, words }} = {};\n", json())
}

/// `kode-emu language [CODE]`
pub fn command(code: Option<&str>) -> ExitCode {
    if let Some(Err(e)) = code.map(choose) {
        let all: Vec<String> = all().into_keys().collect();
        eprintln!("kode-emu: {e}. There is: {}", all.join(", "));
        return ExitCode::FAILURE;
    }
    println!("{}", json());
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts in quotes that follow each @mark in @source, holes and all.
    fn after(source: &str, mark: &str) -> Vec<String> {
        let mut found = vec![];
        for (i, _) in source.match_indices(mark) {
            // `lost(`, `at(`: another's name, that ends as this one.
            if source[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.') {
                continue;
            }
            let rest = source[i + mark.len()..].trim_start();
            let mut read = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            if let (true, Some(Ok(Value::String(s)))) = (rest.starts_with('"'), read.next()) {
                found.push(s);
            }
        }
        found
    }

    /// All that the program says to a person, as the code has it.
    fn said() -> Vec<String> {
        let home = crate::files::home();
        let read = |p: PathBuf| std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let folder = |f: &str, x: &str| -> Vec<String> {
            let all = std::fs::read_dir(home.join(f)).unwrap().map(|f| f.unwrap().path());
            all.filter(|p| p.extension().is_some_and(|e| e == x)).map(read).collect()
        };
        let mut all = vec![];
        for s in folder("ui", "js").iter().chain(&[read(home.join("app/opening/index.html"))]) {
            all.extend(after(s, "t("));
        }
        for s in folder("app/src", "rs") {
            all.extend(after(&s, "t("));
        }
        for s in folder("crates/kode-emu/src", "rs") {
            let s = s.split("#[cfg(test)]").next().unwrap();
            all.extend(after(s, "said!("));
            all.extend(s.split(".plainly(").skip(1).flat_map(|s| after(&format!("t({s}"), "t(")));
        }
        all.retain(|t| t != "no {0} in {1}"); // said!'s own example
        for part in folder("library", "json") {
            let part: Value = serde_json::from_str(&part).unwrap();
            let figures = part["figures"].as_object().unwrap().values().map(|f| &f["source"]);
            let texts = [&part["name"], &part["summary"], &part["note"]].into_iter().chain(figures);
            all.extend(texts.filter_map(|t| t.as_str().map(str::to_string)));
        }
        all
    }

    fn holes(text: &str) -> Vec<&str> {
        let mut all: Vec<&str> = ["{x}", "{0}", "{1}", "{2}"].iter().flat_map(|h| text.matches(h)).collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn all_that_is_said_is_in_spanish_too() {
        let (es, said) = (words_of("es"), said());
        assert!(said.len() > 250, "{}", said.len());
        let missing: Vec<_> = said.iter().filter(|t| !es.contains_key(*t)).collect();
        assert!(missing.is_empty(), "not in ui/languages/es.json: {missing:#?}");
    }

    #[test]
    fn each_language_has_the_same_texts_with_the_same_holes() {
        let es = words_of("es");
        for (code, name) in all().iter().filter(|(c, _)| *c != ENGLISH) {
            let words = words_of(code);
            assert!(!name.is_empty() && !words.is_empty(), "{code}");
            for (en, it) in &words {
                assert!(es.contains_key(en), "{code}: no text of Kode Emu's is {en:?}");
                assert!(!it.is_empty() && holes(en) == holes(it), "{code}: {en:?} is {it:?}");
            }
        }
    }

    #[test]
    fn no_language_is_chosen_that_is_not_there() {
        assert_eq!(all()[ENGLISH], "English");
        assert_eq!(all()["es"], "Español");
        assert!(choose("xx").is_err() && choose("../es").is_err());
        assert!(module().starts_with("export const { language, languages, words } = {"));
    }
}
