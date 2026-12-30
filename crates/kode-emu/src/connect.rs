//! The AIs on this computer, and `kode-emu mcp` in the settings of the ones a
//! person connects: only when they press, one at a time, with a copy of the
//! settings as they were left beside them, and nothing else in them changed.
//! Settings that cannot be read are left alone and said.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::open::{name, said, Said};

/// What it is called in an AI's settings.
const US: &str = "kode-emu";
/// What the copy of the settings as they were adds to their name.
const BEFORE: &str = ".before-kode-emu";

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// JSON, with the servers in this object, and whether each says that it is started ("type": "stdio").
    Json(&'static str, bool),
    /// Codex's TOML: a table for each server in `mcp_servers`.
    Toml,
}

/// An AI that starts MCP servers itself, and where it keeps them, as its own
/// documentation says (looked up in December 2026).
struct Ai {
    id: &'static str,
    name: &'static str,
    /// From the person's folder, on a Mac and elsewhere.
    settings: [&'static str; 2],
    shape: Shape,
    /// It is installed if any of these is there: from the person's folder, or an app's name.
    signs: &'static [&'static str],
    apps: &'static [&'static str],
    /// It reads its settings as a conversation starts; the others, as they open.
    each_chat: bool,
}

const AIS: [Ai; 6] = [
    Ai {
        id: "claude",
        name: "Claude",
        settings: [
            "Library/Application Support/Claude/claude_desktop_config.json",
            ".config/Claude/claude_desktop_config.json",
        ],
        shape: Shape::Json("mcpServers", false),
        signs: &["Library/Application Support/Claude", ".config/Claude"],
        apps: &["Claude.app"],
        each_chat: false,
    },
    Ai {
        id: "claude-code",
        name: "Claude Code",
        settings: [".claude.json"; 2],
        shape: Shape::Json("mcpServers", true),
        signs: &[".claude.json"],
        apps: &[],
        each_chat: true,
    },
    // One file for the two of them.
    Ai {
        id: "chatgpt",
        name: "ChatGPT, Codex",
        settings: [".codex/config.toml"; 2],
        shape: Shape::Toml,
        signs: &[".codex"],
        apps: &["ChatGPT.app", "Codex.app"],
        each_chat: false,
    },
    Ai {
        id: "antigravity",
        name: "Google Antigravity",
        settings: [".gemini/config/mcp_config.json"; 2],
        shape: Shape::Json("mcpServers", false),
        signs: &[".gemini/antigravity", ".gemini/config"],
        apps: &["Antigravity.app"],
        each_chat: false,
    },
    Ai {
        id: "cursor",
        name: "Cursor",
        settings: [".cursor/mcp.json"; 2],
        shape: Shape::Json("mcpServers", true),
        signs: &[".cursor"],
        apps: &["Cursor.app"],
        each_chat: false,
    },
    Ai {
        id: "vscode",
        name: "VS Code",
        settings: ["Library/Application Support/Code/User/mcp.json", ".config/Code/User/mcp.json"],
        shape: Shape::Json("servers", true),
        signs: &["Library/Application Support/Code/User", ".config/Code/User"],
        apps: &["Visual Studio Code.app"],
        each_chat: false,
    },
];

/// The AI that calls itself @client as it connects, by its id.
fn known(client: &str) -> Option<&'static Ai> {
    let c = client.to_lowercase();
    let id = match () {
        () if c.contains("claude") && c.contains("code") => "claude-code",
        () if c.contains("claude") => "claude",
        () if c.contains("codex") || c.contains("chatgpt") || c.contains("openai") => "chatgpt",
        () if c.contains("antigravity") => "antigravity",
        () if c.contains("cursor") => "cursor",
        () if c.contains("visual studio code") || c.contains("vscode") => "vscode",
        () => return None,
    };
    AIS.iter().find(|a| a.id == id)
}

/// An AI that says it is there: its id here if it is one of these, and a name for a person.
pub fn who(client: &str) -> (Option<&'static str>, String) {
    match known(client) {
        Some(a) => (Some(a.id), a.name.into()),
        None => (None, client.chars().filter(|c| !c.is_control()).take(40).collect()),
    }
}

/// This computer: where its person's settings and its apps are, and the
/// kode-emu their AIs are to start.
pub struct Here {
    home: PathBuf,
    apps: Vec<PathBuf>,
    mac: bool,
    me: PathBuf,
}

impl Here {
    pub fn new() -> Result<Here, Said> {
        let me = std::env::current_exe().and_then(|p| p.canonicalize());
        let me = me.map_err(|e| said!("{0} cannot be read: {1}", "kode-emu", e))?;
        let home = crate::emu::home();
        let mac = cfg!(target_os = "macos");
        let apps = if mac { vec!["/Applications".into(), home.join("Applications")] } else { vec![] };
        Ok(Here { home, apps, mac, me })
    }

    fn settings(&self, ai: &Ai) -> PathBuf {
        self.home.join(ai.settings[usize::from(!self.mac)])
    }

    fn installed(&self, ai: &Ai) -> bool {
        ai.signs.iter().any(|s| self.home.join(s).exists())
            || ai.apps.iter().any(|a| self.apps.iter().any(|d| d.join(a).exists()))
    }

    /// For a page: the AIs there are, whether each is connected, and what to
    /// write in the settings of any other.
    pub fn json(&self) -> Value {
        let ais: Vec<Value> = AIS.iter().filter(|a| self.installed(a)).map(|a| self.ai(a)).collect();
        json!({"ais": ais, "other": {"mcpServers": {US: self.entry(false)}}})
    }

    /// Is any of them connected?
    pub fn any(&self) -> bool {
        AIS.iter().any(|a| self.installed(a) && self.ai(a)["is"] == "on")
    }

    fn ai(&self, ai: &Ai) -> Value {
        let at = self.settings(ai);
        let is = read(&at).and_then(|text| Settings::parse(ai.shape, &text, &at)).map(|s| s.ours());
        let mut said = json!({"id": ai.id, "name": ai.name, "each_chat": ai.each_chat});
        match is {
            Ok(None) => said["is"] = json!("off"),
            // Connected to another kode-emu, or to one that is no longer there.
            Ok(Some(e)) => said["is"] = json!(if self.is_me(&e) { "on" } else { "old" }),
            Err(why) => {
                said["is"] = json!("unknown");
                said["why"] = why.json();
            }
        }
        said
    }

    fn entry(&self, says_type: bool) -> Value {
        let mut e = Map::new();
        if says_type {
            e.insert("type".into(), json!("stdio"));
        }
        e.insert("command".into(), json!(self.me));
        e.insert("args".into(), json!(["mcp"]));
        Value::Object(e)
    }

    fn is_me(&self, e: &Value) -> bool {
        e["command"].as_str().map(Path::new) == Some(&self.me)
            && e["args"] == json!(["mcp"])
            && e["disabled"] != json!(true)
            && e["enabled"] != json!(false)
    }

    /// @id connected, or no longer: how it is then, and the copy of its settings as they were.
    pub fn set(&self, id: &str, on: bool) -> Result<Value, Said> {
        let ai = AIS.iter().find(|a| a.id == id).ok_or_else(|| said!("Kode Emu does not know {0}", id))?;
        // From a disk image, or where a Mac runs a download from, it is gone the next day.
        let me = self.me.to_string_lossy();
        if on && self.mac && (me.starts_with("/Volumes/") || me.contains("/AppTranslocation/")) {
            return Err(said!("Move Kode Emu to the Applications folder first, and open it from there"));
        }
        let at = self.settings(ai);
        let was = read(&at)?;
        let mut s = Settings::parse(ai.shape, &was, &at)?;
        if on {
            let says_type = matches!(ai.shape, Shape::Json(_, true));
            s.put(Some(&self.entry(says_type)), &at)?;
        } else {
            s.put(None, &at)?;
        }
        let copy = write(&at, &was, &s.text()).map_err(|e| said!("{0} cannot be written: {1}", at.display(), e))?;
        let mut said = self.ai(ai);
        said["copy"] = json!(copy);
        Ok(said)
    }

    /// Out of the settings of every AI that starts this one, or one that is
    /// no longer there, and with no copy of them left: what could not be.
    pub fn forget(&self) -> Vec<String> {
        let mut left = vec![];
        for ai in &AIS {
            let at = self.settings(ai);
            let Ok(s) = read(&at).and_then(|t| Settings::parse(ai.shape, &t, &at)) else { continue };
            let ours = s.ours();
            let command = ours.as_ref().and_then(|e| e["command"].as_str()).map(Path::new);
            if command.is_some_and(|c| c == self.me || !c.exists()) {
                if let Err(e) = self.set(ai.id, false) {
                    left.push(e.to_string());
                    continue; // the copy may be needed
                }
            }
            let at = at.canonicalize().unwrap_or(at);
            let _ = std::fs::remove_file(at.with_file_name(format!("{}{BEFORE}", name(&at))));
        }
        left
    }
}

/// The text of settings; empty when there are none yet.
fn read(at: &Path) -> Result<String, Said> {
    match std::fs::read_to_string(at) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(said!("{0} cannot be read: {1}", at.display(), e)),
    }
}

/// @text in place of @was, all of it or nothing, with what was there kept
/// beside it: its path, if there was anything.
fn write(at: &Path, was: &str, text: &str) -> std::io::Result<Option<PathBuf>> {
    if was == text {
        return Ok(None);
    }
    // Where a link leads: a person may keep their settings elsewhere.
    let at = at.canonicalize().unwrap_or_else(|_| at.to_path_buf());
    let dir = at.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(dir)?;
    let beside = |end: &str| dir.join(format!("{}{end}", name(&at)));
    let there = at.exists();
    let copy = beside(BEFORE);
    if there {
        std::fs::copy(&at, &copy)?; // with its permissions: settings hold keys
    }
    let new = beside(&format!(".kode-emu-{}", std::process::id()));
    let made = (|| {
        let mut f = std::fs::File::create(&new)?;
        if there {
            f.set_permissions(std::fs::metadata(&at)?.permissions())?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        // The AI may have written its own since: it is not to be lost.
        if std::fs::read_to_string(&at).unwrap_or_default() != was {
            return Err(std::io::Error::other("it has just changed, try again"));
        }
        std::fs::rename(&new, &at)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    made.map(|()| there.then_some(copy))
}

enum Settings {
    Json(Map<String, Value>, &'static str),
    Toml(Box<toml_edit::DocumentMut>),
}

impl Settings {
    fn parse(shape: Shape, text: &str, at: &Path) -> Result<Settings, Said> {
        let not = || said!("{0} is not as Kode Emu expects, and it leaves it as it is", at.display());
        let s = match shape {
            Shape::Json(within, _) if text.trim().is_empty() => Settings::Json(Map::new(), within),
            Shape::Json(within, _) => Settings::Json(serde_json::from_str(text).map_err(|_| not())?, within),
            Shape::Toml => Settings::Toml(Box::new(text.parse().map_err(|_| not())?)),
        };
        let fits = match &s {
            Settings::Json(all, within) => all.get(*within).is_none_or(Value::is_object),
            Settings::Toml(d) => d.get("mcp_servers").is_none_or(toml_edit::Item::is_table),
        };
        if fits {
            Ok(s)
        } else {
            Err(not())
        }
    }

    /// What they say of kode-emu.
    fn ours(&self) -> Option<Value> {
        match self {
            Settings::Json(all, within) => all.get(*within)?.get(US).cloned(),
            Settings::Toml(d) => {
                let e = d.get("mcp_servers")?.get(US)?;
                let args = e.get("args").and_then(|a| a.as_array());
                Some(json!({
                    "command": e.get("command").and_then(|c| c.as_str()),
                    "args": args.map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>()),
                    "enabled": e.get("enabled").and_then(|c| c.as_bool()),
                }))
            }
        }
    }

    /// @entry for kode-emu, or none; the rest stays.
    fn put(&mut self, entry: Option<&Value>, at: &Path) -> Result<(), Said> {
        match (self, entry) {
            (Settings::Json(all, within), Some(e)) => {
                all.entry(*within).or_insert_with(|| json!({}))[US] = e.clone();
            }
            (Settings::Json(all, within), None) => {
                if let Some(servers) = all.get_mut(*within).and_then(Value::as_object_mut) {
                    servers.shift_remove(US);
                }
            }
            (Settings::Toml(d), Some(e)) => {
                let mut servers = toml_edit::Table::new();
                servers.set_implicit(true);
                let servers = d.entry("mcp_servers").or_insert(toml_edit::Item::Table(servers));
                let servers = servers.as_table_mut();
                let servers = servers
                    .ok_or_else(|| said!("{0} is not as Kode Emu expects, and it leaves it as it is", at.display()))?;
                let mut t = toml_edit::Table::new();
                t["command"] = toml_edit::value(e["command"].as_str().unwrap_or_default());
                t["args"] = toml_edit::value(toml_edit::Array::from_iter(["mcp"]));
                servers.insert(US, toml_edit::Item::Table(t));
            }
            (Settings::Toml(d), None) => {
                if let Some(servers) = d.get_mut("mcp_servers").and_then(|s| s.as_table_mut()) {
                    servers.remove(US);
                }
            }
        }
        Ok(())
    }

    fn text(&self) -> String {
        match self {
            Settings::Json(all, _) => serde_json::to_string_pretty(all).expect("JSON") + "\n",
            Settings::Toml(d) => d.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer of its own for a test, a Mac.
    struct Mac(Here);
    impl Mac {
        fn new(test: &str) -> Mac {
            let home = std::env::temp_dir().join(format!("kode-emu-connect-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(home.join("Applications")).unwrap();
            let me = PathBuf::from("/Applications/Kode Emu.app/Contents/MacOS/kode-emu");
            Mac(Here { apps: vec![home.join("Applications")], home, mac: true, me })
        }
        fn put(&self, at: &str, text: &str) -> PathBuf {
            let at = self.0.home.join(at);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, text).unwrap();
            at
        }
        fn read(&self, at: &str) -> String {
            std::fs::read_to_string(self.0.home.join(at)).unwrap()
        }
        fn ids(&self) -> Vec<String> {
            let j = self.0.json();
            j["ais"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect()
        }
    }
    impl Drop for Mac {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.home);
        }
    }

    #[test]
    fn it_finds_the_ais_there_are_and_touches_nothing() {
        let mac = Mac::new("finds");
        assert!(mac.ids().is_empty());
        std::fs::create_dir_all(mac.0.home.join("Applications/ChatGPT.app")).unwrap();
        mac.put(".cursor/x", "");
        assert_eq!(mac.ids(), ["chatgpt", "cursor"]);
        assert_eq!(mac.0.json()["ais"][0]["is"], "off");
        assert!(!mac.0.home.join(".codex").exists());
    }

    #[test]
    fn every_ai_is_connected_and_disconnected_with_the_rest_of_its_settings_as_they_were() {
        let mac = Mac::new("all");
        for ai in &AIS {
            let at = ai.settings[0];
            let had = match ai.shape {
                Shape::Json(within, _) => {
                    format!("{{\n  \"z\": 0.1234567890123456,\n  \"{within}\": {{\n    \"other\": {{\n      \"command\": \"x\"\n    }}\n  }},\n  \"a\": \"ñ\"\n}}\n")
                }
                Shape::Toml => {
                    "# mine\nmodel = \"m\" # this one\n\n[mcp_servers.other]\ncommand = \"x\"\n\n[tui]\nx = 1\n".into()
                }
            };
            mac.put(at, &had);
            let on = mac.0.set(ai.id, true).unwrap();
            assert_eq!(on["is"], "on", "{}", ai.id);
            let copy = on["copy"].as_str().unwrap();
            assert_eq!(std::fs::read_to_string(copy).unwrap(), had, "{}", ai.id);
            let now = mac.read(at);
            assert!(
                now.contains("other") && now.contains("/Applications/Kode Emu.app/Contents/MacOS/kode-emu"),
                "{now}"
            );
            // Again changes nothing, nor the copy.
            assert_eq!(mac.0.set(ai.id, true).unwrap()["copy"], Value::Null);
            assert_eq!(mac.read(at), now);
            assert_eq!(mac.0.set(ai.id, false).unwrap()["is"], "off");
            assert_eq!(mac.read(at), had, "{}", ai.id);
        }
    }

    #[test]
    fn with_no_settings_yet_it_makes_them() {
        let mac = Mac::new("none");
        for ai in &AIS {
            let on = mac.0.set(ai.id, true).unwrap();
            assert_eq!((&on["is"], &on["copy"]), (&json!("on"), &Value::Null));
        }
        assert_eq!(
            mac.read(".codex/config.toml"),
            "[mcp_servers.kode-emu]\ncommand = \"/Applications/Kode Emu.app/Contents/MacOS/kode-emu\"\nargs = [\"mcp\"]\n"
        );
    }

    #[test]
    fn settings_it_does_not_understand_stay_as_they_are() {
        let mac = Mac::new("broken");
        for (id, at, text) in [
            ("cursor", ".cursor/mcp.json", "{ // a note\n}"),
            ("claude-code", ".claude.json", "{\"mcpServers\": []}"),
            ("chatgpt", ".codex/config.toml", "model = "),
            ("chatgpt", ".codex/config.toml", "mcp_servers = 3\n"),
        ] {
            mac.put(at, text);
            assert!(mac.0.set(id, true).unwrap_err().to_string().contains(at));
            assert_eq!(mac.read(at), text);
            assert!(!mac.0.home.join(format!("{at}{BEFORE}")).exists());
        }
        assert!(mac.0.json()["ais"].as_array().unwrap().iter().all(|a| a["is"] == "unknown"));
        assert!(mac.0.set("nobody", true).is_err());
    }

    #[test]
    fn an_older_kode_emu_is_told_apart_and_replaced() {
        let mac = Mac::new("old");
        mac.put(".cursor/mcp.json", r#"{"mcpServers":{"kode-emu":{"command":"/gone/kode-emu","args":["mcp"]}}}"#);
        assert_eq!(mac.0.json()["ais"][0]["is"], "old");
        assert_eq!(mac.0.set("cursor", true).unwrap()["is"], "on");
    }

    #[test]
    fn it_leaves_no_trace_in_any() {
        let mac = Mac::new("forget");
        let had = "{\n  \"mcpServers\": {\n    \"other\": {}\n  }\n}\n";
        mac.put(".cursor/mcp.json", had);
        mac.0.set("cursor", true).unwrap();
        // Another kode-emu that is there: a person's own checkout.
        let own = mac.put("checkout/kode-emu", "");
        let theirs = json!({"mcpServers": {"kode-emu": {"command": own, "args": ["mcp"]}}}).to_string();
        mac.put(".claude.json", &theirs);
        assert!(mac.0.forget().is_empty());
        assert_eq!((mac.read(".cursor/mcp.json"), mac.read(".claude.json")), (had.into(), theirs));
        assert_eq!(std::fs::read_dir(mac.0.home.join(".cursor")).unwrap().count(), 1);
    }

    #[test]
    fn links_and_permissions_are_kept_and_a_disk_image_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let mut mac = Mac::new("links");
        let real = mac.put("dotfiles/claude.json", "{}");
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = mac.0.home.join(".claude.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let on = mac.0.set("claude-code", true).unwrap();
        assert!(link.is_symlink() && std::fs::read_to_string(&real).unwrap().contains("stdio"));
        for f in [real.as_path(), Path::new(on["copy"].as_str().unwrap())] {
            assert_eq!(std::fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
        }
        mac.0.me = "/Volumes/Kode Emu/Kode Emu.app/Contents/MacOS/kode-emu".into();
        assert!(mac.0.set("claude-code", true).is_err());
    }

    #[test]
    fn an_ai_is_known_by_what_it_calls_itself() {
        for (says, id) in [
            ("claude-ai", "claude"),
            ("claude-code", "claude-code"),
            ("codex-mcp-client", "chatgpt"),
            ("cursor-vscode", "cursor"),
            ("Visual Studio Code", "vscode"),
        ] {
            assert_eq!(who(says).0, Some(id), "{says}");
        }
        assert_eq!(who("some\nother"), (None, "someother".into()));
    }
}
