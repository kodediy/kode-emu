//! What the window remembers from one time to the next: what was opened, for
//! its list of recent ones, whether it sounds, and whether an AI was ever
//! connected. The page cannot keep it by
//! itself: the app serves it at another port each time, which for a browser is
//! another site.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// As many as the window lists, and the one that is open.
const RECENT: usize = 7;

fn kept() -> PathBuf {
    crate::emu::kept("window.json".as_ref())
}

fn read(at: &Path) -> Value {
    let is = std::fs::read(at).ok().and_then(|text| serde_json::from_slice(&text).ok());
    is.filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn write(at: &Path, is: &Value) -> std::io::Result<()> {
    at.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(at, is.to_string())
}

/// @about, as `GET /api/open` gives it, is what is open now.
pub fn opened(about: &Value) {
    let at = kept();
    if let Err(e) = write(&at, &with(read(&at), about)) {
        eprintln!("kode-emu: {}: {e}", at.display());
    }
}

fn with(mut is: Value, about: &Value) -> Value {
    let (Some(path), Some(title)) = (about["path"].as_str(), about["title"].as_str()) else { return is };
    let mut all = vec![json!({"path": path, "title": title})];
    all.extend(is["recent"].as_array().into_iter().flatten().filter(|r| r["path"] != path).cloned());
    all.truncate(RECENT);
    is["recent"] = json!(all);
    is
}

/// What was opened before, the last one first, without the one in @now and
/// without those that are not there any more.
pub fn recent(now: Option<&str>) -> Vec<Value> {
    before(&read(&kept()), now)
}

fn before(is: &Value, now: Option<&str>) -> Vec<Value> {
    let there = |r: &&Value| r["path"].as_str().is_some_and(|p| Some(p) != now && Path::new(p).exists());
    is["recent"].as_array().into_iter().flatten().filter(there).cloned().collect()
}

/// Whether the window sounds: yes, until the person says otherwise.
pub fn sounds() -> bool {
    read(&kept())["sound"] != false
}

pub fn sound(on: bool) -> std::io::Result<()> {
    let at = kept();
    let mut is = read(&at);
    is["sound"] = json!(on);
    write(&at, &is)
}

/// Whether an AI was ever connected: the window no longer shows how to.
pub fn agent() -> bool {
    read(&kept())["agent"] == true
}

pub fn an_agent_came() {
    let at = kept();
    let mut is = read(&at);
    if is["agent"] != true {
        is["agent"] = json!(true);
        if let Err(e) = write(&at, &is) {
            eprintln!("kode-emu: {}: {e}", at.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_opened_comes_first_and_once() {
        let here = |n: &str| json!({"path": format!("{}/{n}", env!("CARGO_MANIFEST_DIR")), "title": n});
        let mut is = json!({"sound": false});
        for n in ["src", "Cargo.toml", "gone", "src"] {
            is = with(is, &here(n));
        }
        is = with(is, &json!({"kind": "other"})); // kodeOS alone has no path
        let names = |now| before(&is, now).iter().map(|r| r["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(None), ["src", "Cargo.toml"], "not the one that is gone");
        assert_eq!(names(here("src")["path"].as_str()), ["Cargo.toml"], "nor the one that is open");
        assert_eq!(is["sound"], false, "the rest stays");
        for n in 0..20 {
            is = with(is, &here(&n.to_string()));
        }
        assert_eq!(is["recent"].as_array().unwrap().len(), RECENT);
    }
}
