//! An app's views and data in the person's own Kode account, for whoever
//! chose it: they open from a phone, and a real Kode Dot shares them.
//!
//! Nothing goes up until the person says so. What goes then is the project's
//! blueprint.json and the files it names, as one more revision of the project
//! in the account, and the cloud puts them to work: `POST /projects/ID/apply`.
//! What came of it is kept in the project, `.kode/room.json`.

use super::*;

/// Whether the person chose Kode for them. Until they do, they stay on this computer.
pub fn chosen() -> bool {
    crate::remember::views().as_deref() == Some("kode")
}

pub fn choose(at: &str) -> Result<(), Said> {
    if !["here", "kode"].contains(&at) {
        return Err(said!("Kode Emu can't keep views and data there"));
    }
    crate::remember::view(at).map_err(|e| said!("{0} cannot be written: {1}", "window.json", e))
}

/// A project's room in Kode.
#[derive(Clone, Debug, PartialEq)]
pub struct There {
    pub project: String,
    pub net: String,
    /// Each view's address in Kode, by its name.
    views: Value,
    /// What its files were like as they went up.
    as_was: String,
}

/// Where the project in @root is in Kode, if whoever is signed in published it and wants it there.
pub fn there(root: &Path) -> Option<There> {
    if !chosen() {
        return None;
    }
    let is = json_of(&root.join(".kode/room.json"));
    let who = Cloud::new().who()?;
    let text = |k: &str| is[k].as_str().map(str::to_string);
    let there = There { project: text("project")?, net: text("net")?, views: is["views"].clone(), as_was: text("as")? };
    (is["account"] == who["username"]).then_some(there)
}

impl There {
    /// The address of the view @name.
    pub fn view(&self, name: &str) -> Option<&str> {
        self.views[name].as_str()
    }

    /// Whether the project has changed since.
    pub fn changed(&self, root: &Path) -> bool {
        self.as_was != like(root)
    }
}

/// What the account's pieces of a project are, in its blueprint.json.
const PIECES: [&str; 5] = ["views", "functions", "collections", "components", "agents"];

fn pieces(blueprint: &Value) -> impl Iterator<Item = &Value> {
    PIECES.iter().flat_map(|k| blueprint[k].as_array().into_iter().flatten())
}

/// Something that changes when what goes up does.
fn like(root: &Path) -> String {
    let is = json_of(&root.join("blueprint.json"));
    let files = std::iter::once("blueprint.json").chain(pieces(&is).filter_map(|p| p["file"].as_str()));
    let mut h = Sha256::new();
    for f in files {
        let at = std::fs::metadata(root.join(f)).ok();
        let when = at.as_ref().and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok());
        h.update(format!("{f}\n{:?} {:?}\n", when.map(|w| w.as_nanos()), at.map(|m| m.len())));
    }
    hex(&h.finalize())
}

/// A room is what they all share: a project that says it has none could not go up.
fn with_a_room(root: &Path) -> Result<(), Said> {
    let at = root.join("blueprint.json");
    let text = std::fs::read_to_string(&at).map_err(|e| said!("{0} cannot be read: {1}", "blueprint.json", e))?;
    let is: Value = serde_json::from_str(&text).map_err(|e| said!("{0} cannot be read: {1}", "blueprint.json", e))?;
    if is["networks"].as_array().is_none_or(|n| !n.is_empty()) || pieces(&is).next().is_none() {
        return Ok(());
    }
    // Only that word of it: the rest stays as the person wrote it.
    let empty = |from: usize| {
        let rest = &text[from + "\"networks\"".len()..];
        let open = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('[')?;
        let after = open.trim_start().strip_prefix(']')?;
        Some(format!("{}\"networks\": [{{ \"name\": \"main\" }}]{after}", &text[..from]))
    };
    let new = text.match_indices("\"networks\"").find_map(|(i, _)| empty(i));
    match new {
        Some(new) => std::fs::write(&at, new).map_err(|e| said!("{0} cannot be written: {1}", "blueprint.json", e)),
        None => Ok(()),
    }
}

/// What the project's pieces are made of, on this computer.
fn named(root: &Path) -> Result<Files, Failed> {
    let is = json_of(&root.join("blueprint.json"));
    let mut files = Files::from([("blueprint.json".to_string(), root.join("blueprint.json"))]);
    let base = root.canonicalize().map_err(|e| said!("{0} cannot be read: {1}", name(root), e))?;
    for p in pieces(&is) {
        if let Some(made) = p["entry"].as_str() {
            return Err(said!("{0} has to be built first. Publish this project with the kode command", made).into());
        }
        let Some(file) = p["file"].as_str() else { continue };
        let at = root.join(file).canonicalize().map_err(|e| said!("{0} cannot be read: {1}", file, e))?;
        // Not by a link either: nothing of the person's that is not the project.
        if !at.starts_with(&base) || !at.is_file() {
            return Err(said!("{0} isn't in the project's folder", file).into());
        }
        if at.metadata().is_ok_and(|m| m.len() > MAX_FILE) {
            return Err(said!("{0} is over 10 MB, too big for Kode's cloud", file).into());
        }
        files.insert(file.into(), at);
    }
    Ok(files)
}

/// What the cloud says no with, of what is not an app.
fn no(status: u16, body: &Value) -> Failed {
    let each = body["issues"].as_array().or(body["failed"].as_array());
    let errors: Vec<Value> = each.into_iter().flatten().map(wrong).collect();
    let mut f: Failed = match (status, body["error"].as_str().unwrap_or("")) {
        (_, "cloud_beta") => said!("Kode's cloud is invite-only, and your account isn't on the list yet").into(),
        (_, "insufficient-scope") => said!("Sign out of Kode and sign in again to use your views there").into(),
        (_, "view_limit_reached" | "network_limit_reached") => {
            said!("Your Kode account is full. Delete something you don't use").into()
        }
        (402, _) => said!("Your Kode plan has no usage left").into(),
        (429, _) => said!("Kode's cloud is busy. Try again in a minute").into(),
        (500.., _) => said!("Kode's cloud isn't answering right now. Try again later").into(),
        (_, code) if !errors.is_empty() || body["detail"].is_string() => {
            let all = body["detail"].as_str().unwrap_or("").to_string();
            Failed { log: all, ..said!("Kode's cloud can't accept this project as it is ({0})", code).into() }
        }
        _ => refused(status, body),
    };
    f.errors = errors;
    f
}

/// One piece that the cloud did not take, as the compiler's errors are.
fn wrong(piece: &Value) -> Value {
    let word = |k: &str| piece[k].as_str().filter(|s| !s.is_empty());
    let file = word("source").or(word("file")).or(word("key")).or(word("name")).unwrap_or("blueprint.json");
    let what = [word("error"), word("detail")].into_iter().flatten().collect::<Vec<_>>().join(": ");
    json!({"file": file, "line": 0, "message": what})
}

/// The way into a room: what `POST /networks/join` gives.
#[derive(Clone, Debug)]
pub struct Way {
    pub there: There,
    pub token: String,
    /// For the Kode Dot, and for a page.
    pub broker: String,
    pub wss: String,
    pub role: String,
    pub lane: String,
}

impl Cloud {
    /// The project in @root's views and data, in the account and working.
    pub fn publish(&self, root: &Path) -> Result<(), Failed> {
        if carried(root) {
            return Err(inside().into());
        }
        let who = self.who().ok_or_else(signed_out)?;
        with_a_room(root)?;
        let as_was = like(root);
        let files = named(root)?;
        let ours = hashed(&files)?;
        let (project, made) = self.project(root)?;
        let names: Vec<String> = ours.keys().cloned().collect();
        let revision = self.push(root, &project, made, &|k| names.iter().any(|n| n == k), &files, ours)?;
        let asked = json!({"revision": revision, "activate": true});
        let went = self.call_or(("POST", &format!("/projects/{project}/apply"), Some(asked)), no)?.json();
        let failed = went["failed"].as_array().is_some_and(|f| !f.is_empty());
        if let Some(net) = went["netId"].as_str() {
            let views = went["applied"].as_array().into_iter().flatten().filter(|p| p["kind"] == "view");
            // By its file, as the room has them: the name it got there may be another.
            let own = crate::room::names(root);
            let named = |p: &Value| own.iter().find(|(_, f)| p["file"] == f.as_str()).map(|(n, _)| n.clone());
            let views: serde_json::Map<_, _> = views.filter_map(|p| Some((named(p)?, p["url"].clone()))).collect();
            let as_was = if failed { "" } else { &as_was };
            let kept =
                json!({"account": who["username"], "project": project, "net": net, "views": views, "as": as_was});
            std::fs::write(root.join(".kode/room.json"), format!("{kept:#}\n"))
                .map_err(|e| said!("{0} cannot be written: {1}", ".kode/room.json", e))?;
        }
        if failed {
            return Err(no(422, &went));
        }
        Ok(())
    }

    /// Into the room, as the person: worth 24 hours.
    pub fn way(&self, there: There) -> Result<Way, Failed> {
        let asked = json!({"netId": there.net});
        let is = self.call_or(("POST", "/networks/join", Some(asked)), no)?.json();
        let text = |k: &str| is[k].as_str().map(str::to_string);
        // They go into a page's rules, where a space or a ; would be another rule.
        let line = |k: &str| {
            text(k)
                .filter(|s| s.contains("://") && s.bytes().all(|b| b.is_ascii_graphic() && !b"\"';,<>\\".contains(&b)))
        };
        let way = || {
            Some(Way {
                token: text("token")?,
                broker: line("brokerUrl")?,
                wss: line("wssUrl")?,
                role: text("role").unwrap_or("owner".into()),
                lane: text("lane").unwrap_or_default(),
                there: there.clone(),
            })
        };
        way().ok_or_else(|| unreachable().into())
    }

    /// A page's own question to the cloud, with the page's own key to the room
    /// and never the account's: the browser would not let it ask from here.
    pub fn pass(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Result<(u16, Vec<u8>), Said> {
        let mut c = format!(
            "url = {}\nrequest = {}\nwrite-out = \"\\n%{{http_code}}\"\n{}",
            quoted(&format!("{}{path}", self.api)),
            quoted(method),
            head(None, 60)
        );
        for (k, v) in headers {
            c += &format!("header = {}\n", quoted(&format!("{k}: {v}")));
        }
        if !body.is_empty() {
            c += &format!("data-raw = {}\n", quoted(body));
        }
        answer(curl(&c)?).map(|a| (a.0, a.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(what: &str, blueprint: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kode-emu-views-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("views")).unwrap();
        std::fs::write(root.join("blueprint.json"), blueprint).unwrap();
        std::fs::write(root.join("views/panel.html"), "<p>").unwrap();
        root
    }

    #[test]
    fn a_project_with_no_room_gets_one_and_nothing_else_of_it_changes() {
        let text = "{ \"name\": \"Lamp\",\n  \"networks\" : [ ],\n  \"views\": [{\"file\": \"views/panel.html\"}] }\n";
        let root = project("room", text);
        with_a_room(&root).unwrap();
        let new = std::fs::read_to_string(root.join("blueprint.json")).unwrap();
        assert_eq!(new, text.replace("\"networks\" : [ ]", "\"networks\": [{ \"name\": \"main\" }]"));
        with_a_room(&root).unwrap();
        assert_eq!(new, std::fs::read_to_string(root.join("blueprint.json")).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_what_the_project_names_goes_up_and_nothing_of_out_of_it() {
        let root = project("named", r#"{"views": [{"file": "views/panel.html"}]}"#);
        std::fs::write(root.join("views/notes.txt"), "mine").unwrap();
        let all: Vec<String> = named(&root).unwrap().into_keys().collect();
        assert_eq!(all, ["blueprint.json", "views/panel.html"]);
        let was = like(&root);
        std::fs::write(root.join("views/panel.html"), "<p>more").unwrap();
        assert_ne!(was, like(&root));
        for file in ["../../etc/passwd", "views"] {
            std::fs::write(root.join("blueprint.json"), json!({"views": [{"file": file}]}).to_string()).unwrap();
            assert!(named(&root).unwrap_err().why.to_string().contains("isn't in the project"), "{file}");
        }
        std::os::unix::fs::symlink("/etc/hosts", root.join("views/out.html")).unwrap();
        std::fs::write(root.join("blueprint.json"), r#"{"views": [{"file": "views/out.html"}]}"#).unwrap();
        assert!(named(&root).is_err());
        std::fs::write(root.join("blueprint.json"), r#"{"functions": [{"entry": "functions/a.ts"}]}"#).unwrap();
        assert!(named(&root).unwrap_err().why.to_string().contains("functions/a.ts"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
