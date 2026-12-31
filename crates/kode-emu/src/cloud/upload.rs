//! A whole project in the person's own Kode account: its app, its parts and
//! wires, its design and its tests, each file as it is in the folder.
//!
//! It is made and tried, and OFF: the web of Kode does not know yet how a
//! project says its parts here, and would show it with none.

use super::*;

/// What the cloud takes of one project.
const MOST: u64 = 50 << 20;
const MANY: usize = 2000;

/// Whether it can be used. `KODE_EMU_UPLOADS=1`, to try it against a stand-in.
pub fn on() -> bool {
    std::env::var("KODE_EMU_UPLOADS").is_ok_and(|v| v == "1")
}

/// What of the project in @root goes up.
fn whole(root: &Path) -> Result<Files, Failed> {
    if carried(root) {
        return Err(inside().into());
    }
    // It makes the blueprint.json if there is none.
    files(root, "firmware")?;
    let all = under(root, "")?;
    let bytes: u64 = all.values().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum();
    if bytes > MOST || all.len() > MANY {
        return Err(said!("{0} is too big for Kode's cloud: it can have 50 MB and 2,000 files", name(root)).into());
    }
    Ok(all)
}

/// For the person to see before it goes: how much of each kind, in bytes.
pub fn what(root: &Path) -> Result<Value, Said> {
    let mut each = [("firmware", 0), ("hardware", 0), ("rest", 0)];
    for (at, path) in whole(root).map_err(|f| f.why)? {
        let kind = each.iter().position(|(k, _)| at.split('/').next() == Some(k)).unwrap_or(2);
        each[kind].1 += path.metadata().map_or(0, |m| m.len());
    }
    Ok(json!({"ok": true, "firmware": each[0].1, "hardware": each[1].1, "rest": each[2].1}))
}

impl Cloud {
    /// The project in @root as one more revision of its own in the account.
    /// Nothing is put to work with it, and nothing that is only there goes.
    pub fn upload(&self, root: &Path) -> Result<(), Failed> {
        self.account().ok_or_else(signed_out)?;
        let files = whole(root)?;
        let ours = hashed(&files)?;
        let (project, made) = self.project(root)?;
        self.push(root, &project, made, &|k| files.contains_key(k), &files, ours)?;
        Ok(())
    }
}
