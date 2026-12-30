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

/// As many as are remembered: the last ones that came.
const AGENTS: usize = 8;

pub fn an_agent_came() {
    agents(|is| (is["agent"] != true).then(|| is["agent"] = json!(true)));
}

/// The AI called @name is here, and @works now or only says so.
pub fn an_agent_is_here(id: Option<&str>, name: &str, works: bool) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    agents(|is| here(is, id, name, works.then_some(now)));
}

/// None, if there is nothing new to write: it is said every few seconds.
fn here(is: &mut Value, id: Option<&str>, name: &str, used: Option<u64>) -> Option<()> {
    let mut all = is["agents"].as_array().cloned().unwrap_or_default();
    let same = |a: &Value| if id.is_some() { a["id"] == json!(id) } else { a["name"] == name };
    let was = all.iter().position(same).map(|i| all.remove(i));
    let before = was.as_ref().and_then(|w| w["used"].as_u64());
    if is["agent"] == true && was.is_some() && used.is_none_or(|now| before.is_some_and(|b| now < b + 60)) {
        return None;
    }
    all.insert(0, json!({"id": id, "name": name, "used": used.or(before)}));
    all.truncate(AGENTS);
    is["agent"] = json!(true);
    is["agents"] = json!(all);
    Some(())
}

/// The AIs that ever came, the last first: `id` if it is one of
/// [`crate::connect`]'s, `name`, and when it was last `used`, in seconds since 1970.
pub fn agents_seen() -> Value {
    json!(read(&kept())["agents"].as_array().cloned().unwrap_or_default())
}

fn agents(change: impl FnOnce(&mut Value) -> Option<()>) {
    // Several may come at once, and each writes the whole file.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = kept();
    let mut is = read(&at);
    if change(&mut is).is_some() {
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

    #[test]
    fn an_ai_is_remembered_with_when_it_was_last_used() {
        let mut is = json!({"sound": false});
        assert!(here(&mut is, None, "Some AI", None).is_some());
        assert!(here(&mut is, None, "Some AI", None).is_none(), "it is there already");
        assert!(here(&mut is, Some("cursor"), "Cursor", Some(1000)).is_some());
        assert!(here(&mut is, Some("cursor"), "Cursor", Some(1030)).is_none(), "not written every time");
        assert!(here(&mut is, None, "Some AI", Some(2000)).is_some());
        assert!(here(&mut is, None, "Some AI", None).is_none(), "nor when it only is there");
        assert_eq!(is["agents"][0], json!({"id": null, "name": "Some AI", "used": 2000}));
        assert_eq!((&is["agents"][1]["used"], &is["agent"], &is["sound"]), (&json!(1000), &json!(true), &json!(false)));
    }
}
