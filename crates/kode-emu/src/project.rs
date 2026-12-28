//! A project: a kode-sdk app and what is wired to it on J3.
//!
//! ```text
//! my-project/
//!   bench.json          what is on J3 and where its pins go
//!   firmware/<app>/     the app, a kode-sdk ESP-IDF project (CMakeLists.txt, main/)
//! ```
//!
//! `bench.json` is one list, in the window's own terms: each part is a kind
//! kode-emu has (Espressif's parts, or its own LED) and the J3 position each
//! of its pins goes on (`"EXP6"`, or the Maker's silkscreen, `"GPIO13"`):
//!
//! ```json
//! { "parts": [
//!     { "name": "button", "kind": "pushbutton", "pins": { "A": "EXP6" } },
//!     { "name": "led", "kind": "led", "pins": { "A": "EXP4" } } ] }
//! ```
//!
//! It is where J3 starts: the window plugs parts in and out from there. A
//! page may read and write the app's files (`api/project`), and run it again.

use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use crate::parts::{self, Plugged};

pub const BENCH: &str = "bench.json";
/// The largest file a page opens or saves.
pub const MAX_FILE: usize = 512 * 1024;

#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    /// The app the Kode Dot runs: `firmware/<app>`.
    pub app: PathBuf,
}

impl Project {
    /// @dir as a project: a `bench.json` or a `firmware/` folder with one
    /// app in it (the first, by name, when there are several). None: not one,
    /// an ESP-IDF project of its own, as `kode-emu run` takes it too.
    pub fn open(dir: &Path) -> Option<Project> {
        let root = dir.canonicalize().ok()?;
        let mut apps: Vec<PathBuf> = std::fs::read_dir(root.join("firmware"))
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.join("CMakeLists.txt").is_file())
            .collect();
        apps.sort();
        let app = apps.into_iter().next()?;
        Some(Project { root, app })
    }

    /// The project's name: its folder's.
    pub fn name(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// What `bench.json` plugs into J3; nothing without one.
    pub fn bench(&self) -> Result<Vec<Plugged>, String> {
        let path = self.root.join(BENCH);
        if path.is_file() {
            read_bench(&path)
        } else {
            Ok(vec![])
        }
    }

    /// The app's files a page lists, relative to the project: text a
    /// person edits, not the build's.
    pub fn files(&self) -> Vec<String> {
        let mut out = vec![];
        walk(&self.app, &mut out);
        let mut rel: Vec<String> = out
            .iter()
            .filter_map(|p| p.strip_prefix(&self.root).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect();
        rel.sort();
        rel
    }

    /// @rel inside the app's folder, or None: no way up, nothing outside it.
    pub fn path(&self, rel: &str) -> Option<PathBuf> {
        let rel = Path::new(rel);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        let p = self.root.join(rel);
        p.starts_with(&self.app).then_some(p)
    }

    pub fn read(&self, rel: &str) -> Result<String, String> {
        let p = self.path(rel).ok_or("not one of the app's files")?;
        let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_FILE {
            return Err("too big to open here".into());
        }
        String::from_utf8(bytes).map_err(|_| "not text".into())
    }

    pub fn write(&self, rel: &str, text: &str) -> Result<(), String> {
        let p = self.path(rel).ok_or("not one of the app's files")?;
        if text.len() > MAX_FILE {
            return Err("too big to save here".into());
        }
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, text).map_err(|e| e.to_string())
    }

    /// What the page is told of it.
    pub fn json(&self) -> Value {
        let app = self.app.strip_prefix(&self.root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        json!({"name": self.name(), "app": app, "files": self.files()})
    }
}

/// What the bench file at @path plugs into J3.
pub fn read_bench(path: &Path) -> Result<Vec<Plugged>, String> {
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| said(&e))?;
    let j: Value = serde_json::from_str(&text).map_err(|e| said(&e))?;
    parts::plan(&j["parts"]).map_err(|e| said(&e))
}

/// The text files under @dir, the build's folders and hidden ones left out.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.')
            || matches!(name.as_str(), "build" | "managed_components" | "sdkconfig" | "sdkconfig.old")
        {
            continue;
        }
        if p.is_dir() {
            walk(&p, out);
        } else if text_file(&name) {
            out.push(p);
        }
    }
}

fn text_file(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "c" | "h" | "cpp" | "hpp" | "txt" | "md" | "yml" | "yaml" | "json" | "csv" | "defaults" | "cmake"
    ) || name == "CMakeLists.txt"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of its own for each test, gone when it is dropped.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!("kode-emu-project-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project(bench: Option<&str>) -> (Tmp, Project) {
        let t = Tmp::new();
        let app = t.path().join("firmware/blink");
        std::fs::create_dir_all(app.join("main")).unwrap();
        std::fs::create_dir_all(app.join("build")).unwrap();
        std::fs::write(app.join("CMakeLists.txt"), "project(blink)\n").unwrap();
        std::fs::write(app.join("main/blink.c"), "void app_main(void) {}\n").unwrap();
        std::fs::write(app.join("build/blink.bin"), [0u8, 1, 2]).unwrap();
        if let Some(b) = bench {
            std::fs::write(t.path().join(BENCH), b).unwrap();
        }
        let p = Project::open(t.path()).unwrap();
        (t, p)
    }

    #[test]
    fn a_project_is_its_app_and_its_bench() {
        let (_t, p) = project(Some(
            r#"{"parts": [{"name": "led", "kind": "led", "pins": {"A": "GPIO11"}, "at": [60, 0, -20]}]}"#,
        ));
        assert!(p.app.ends_with("firmware/blink"));
        let bench = p.bench().unwrap();
        assert_eq!(bench[0].pins["A"], 4, "GPIO11 is EXP4");
        assert_eq!(p.files(), ["firmware/blink/CMakeLists.txt", "firmware/blink/main/blink.c"], "not the build's");
    }

    #[test]
    fn without_a_bench_nothing_is_plugged_in_and_a_bad_one_says_why() {
        let (_t, p) = project(None);
        assert!(p.bench().unwrap().is_empty());
        let (_t, p) = project(Some(r#"{"parts": [{"name": "k", "kind": "potentiometer", "pins": {"W": "EXP1"}}]}"#));
        assert!(p.bench().unwrap_err().contains("analog"));
    }

    #[test]
    fn the_code_tab_reaches_the_app_s_files_and_nothing_else() {
        let (t, p) = project(None);
        assert_eq!(p.read("firmware/blink/main/blink.c").unwrap(), "void app_main(void) {}\n");
        p.write("firmware/blink/main/blink.c", "// changed\n").unwrap();
        assert_eq!(std::fs::read_to_string(t.path().join("firmware/blink/main/blink.c")).unwrap(), "// changed\n");
        assert!(p.read("bench.json").is_err(), "outside the app");
        assert!(p.read("firmware/blink/../../x").is_err(), "a way up");
        assert!(p.write("/etc/passwd", "x").is_err());
    }

    #[test]
    fn a_folder_with_no_app_is_not_a_project() {
        let t = Tmp::new();
        assert!(Project::open(t.path()).is_none());
    }
}
