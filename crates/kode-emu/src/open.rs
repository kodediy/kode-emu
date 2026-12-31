//! What a person opens: a Kode project's folder, or an app by itself, its
//! `.bin`. All of it is read before anything is touched, so what cannot be
//! opened is said and what was running goes on.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::kode_project::KodeProject;
use crate::parts;

/// Something said to a person: `{0}`, `{1}` in @text stand for @with, so that
/// a page can say it in the person's language (ui/languages/).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: &'static str,
    pub with: Vec<String>,
    /// Said to the person too, in the window, and how: only what changes or
    /// stops what they are about to see. The rest is for the log and for an AI.
    pub plainly: Option<&'static str>,
}

/// `said!("no {0} in {1}", a, b)`: ui/languages/es.json has each of them in Spanish.
macro_rules! said {
    ($text:literal $(, $with:expr)* $(,)?) => {
        $crate::open::Said { text: $text, with: vec![$(($with).to_string()),*], plainly: None }
    };
}
pub(crate) use said;

impl Said {
    pub fn json(&self) -> Value {
        json!({"text": self.text, "with": self.with, "plainly": self.plainly})
    }

    /// The window says it as well, with @words: `{0}` in them is the same.
    pub fn plainly(self, words: &'static str) -> Said {
        Said { plainly: Some(words), ..self }
    }

    /// In the person's language.
    pub fn told(&self) -> String {
        fill(&crate::language::t(self.text), &self.with)
    }
}

/// @text with what goes in each `{0}`.
fn fill(text: &str, with: &[String]) -> String {
    let (mut all, mut left) = (String::new(), text);
    while let Some((before, rest)) = left.split_once('{') {
        let (n, after) = rest.split_once('}').unwrap_or((rest, ""));
        all += before;
        all += n.parse().ok().and_then(|n: usize| with.get(n)).map_or("", String::as_str);
        left = after;
    }
    all + left
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&fill(self.text, &self.with))
    }
}

/// What was opened, ready to run.
#[derive(Debug)]
pub struct Opened {
    pub kode: Option<KodeProject>,
    /// The app, already built; None, a project whose app is not: its table is there all the same.
    pub app: Option<PathBuf>,
    /// The name it gives itself.
    pub title: String,
    /// What there is to know of it: a part left out, one guessed. The window says those that have it [`Said::plainly`].
    pub notes: Vec<Said>,
    /// More of it, with its figures, for the log and for an AI: no window says it.
    pub details: Vec<String>,
}

impl Opened {
    /// The folder with its code: a project's `firmware/`, or the ESP-IDF
    /// project that the app was built in, if it is still there.
    fn code(&self) -> Option<PathBuf> {
        if let Some(k) = &self.kode {
            return Some(k.root().join("firmware"));
        }
        let build = self.app.as_ref()?.parent()?;
        let made = build.file_name().is_some_and(|n| n == "build") && build.join("project_description.json").is_file();
        build.parent().filter(|p| made && p.join("CMakeLists.txt").is_file()).map(Path::to_path_buf)
    }

    /// The app in @bin with its code, if it is still where it was built, and nothing read of it.
    pub fn built(bin: &Path) -> Option<Value> {
        let bin = bin.canonicalize().ok()?;
        if let Some(root) = bin.ancestors().find(|p| KodeProject::is(p)) {
            return Some(
                json!({"title": name(&bin), "kind": "project", "path": root, "app": bin, "code": root.join("firmware")}),
            );
        }
        let by_itself = Opened { kode: None, title: name(&bin), notes: vec![], details: vec![], app: Some(bin) };
        Some(by_itself.about())
    }

    /// What it is, for a page: see `GET /api/open`.
    pub fn about(&self) -> Value {
        let mut about = match &self.kode {
            Some(k) => k.about(),
            None => json!({"title": self.title}),
        };
        about["kind"] = json!(if self.kode.is_some() { "project" } else { "app" });
        about["path"] = json!(self.kode.as_ref().map(KodeProject::root).or(self.app.as_deref()));
        about["app"] = json!(self.app);
        about["code"] = json!(self.code());
        let (plain, more): (Vec<&Said>, Vec<&Said>) = self.notes.iter().partition(|n| n.plainly.is_some());
        about["notes"] = plain.into_iter().map(Said::json).collect();
        about["details"] = more.into_iter().map(ToString::to_string).chain(self.details.iter().cloned()).collect();
        about
    }

    /// The same, as `kode-emu run` takes it.
    pub fn args(&self) -> Vec<std::ffi::OsString> {
        let project = self.kode.as_ref().map(|k| k.root().into());
        let app = self.app.iter().flat_map(|app| ["--app".into(), app.clone().into()]);
        project.into_iter().chain(app).collect()
    }
}

/// A file or a folder by its last name.
pub fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// What a person dropped or picked: a project's folder or anything inside it,
/// an ESP-IDF project already built, or an app's .bin.
pub fn open(path: &Path) -> Result<Opened, Said> {
    if !path.is_absolute() {
        return Err(said!("{0} is not a whole path, from / on", path.display()));
    }
    let path = path.canonicalize().map_err(|_| said!("{0} is not there", path.display()))?;
    let bin = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("bin"));
    if path.is_file() && !bin {
        return Err(said!(
            "{0} is not something to open: it takes a Kode project's folder, or an app's .bin",
            name(&path)
        ));
    }
    // Its own project, for an app inside one: with its parts, not by itself.
    if let Some(root) = path.ancestors().find(|p| KodeProject::is(p)) {
        return project(root, bin.then(|| path.clone()));
    }
    if bin {
        return app(path);
    }
    // An ESP-IDF project: what it built last, if it did.
    match crate::kode_project::idf_build(&path) {
        Some(built) => app(built),
        None if path.join("CMakeLists.txt").is_file() => Err(said!(
            "The app in {0} is not built yet, and Kode Emu does not build it: run idf.py build in that folder and open it again",
            name(&path)
        )),
        None => Err(said!("{0} is not a Kode project: it has no hardware/parts.json", name(&path))),
    }
}

/// An app by itself: the Kode Dot with nothing plugged in.
pub fn app(app: PathBuf) -> Result<Opened, Said> {
    let image = read_app(&app)?;
    Ok(Opened {
        kode: None,
        title: image.title.clone().unwrap_or_else(|| name(&app)),
        notes: notes_of(&image, &app),
        details: vec![],
        app: Some(app),
    })
}

/// The Kode project in @dir, with @app instead of the build found in it.
pub fn project(dir: &Path, app: Option<PathBuf>) -> Result<Opened, Said> {
    let kode = KodeProject::open(dir)
        .unwrap_or_else(|| Err(said!("{0} is not a Kode project: it has no hardware/parts.json", name(dir))))?;
    let (mut notes, mut details) = (kode.notes.clone(), vec![]);
    notes.extend(kode.too_big());
    kode.write_pins();
    let app = match app {
        Some(app) => Some(app),
        // What it is made of can be looked at before there is an app.
        None => {
            let app = kode.app(&mut notes);
            app.map_err(|why| {
                notes.push(why.plainly("Its app is not compiled yet: the pieces are here, but nothing moves"))
            })
            .ok()
        }
    };
    if let Some(app) = &app {
        let image = read_app(app)?;
        notes.extend(notes_of(&image, app));
        if kode.stale(app) {
            notes.push(
                said!("{0} was compiled for other wires than the circuit has now: compile it again", name(app))
                    .plainly("The wires have changed since the app was compiled: something may not work"),
            );
        }
    }
    crate::design::refresh(kode.root(), &kode.turns(), &mut notes);
    notes.extend(kode.not_to_print());
    if let Some(scene) = kode.scene() {
        let wired = parts::wired(&kode.j3);
        let mut world = kode_physics::World::open(&scene, &wired)
            .map_err(|e| said!("How it moves cannot be read (hardware/physics/scene.xml): {0}", e))?;
        let scene = world.scene();
        let moved = |s: &str| {
            ["servos", "motors"].iter().any(|k| scene[k].as_array().is_some_and(|a| a.iter().any(|v| v["part"] == s)))
        };
        for s in wired.servos.iter().chain(wired.motors.iter().map(|m| &m.part)).filter(|s| !moved(s)) {
            notes.push(
                said!("{0} moves nothing: hardware/physics/scene.xml has no motor called like it", kode.id_of(s))
                    .plainly("{0} turns, but it moves no piece"),
            );
        }
        for s in world.blind() {
            notes.push(
                said!("{0} sees nothing: hardware/physics/scene.xml has no site called like it", kode.id_of(&s))
                    .plainly("{0} does not know where it is, so it sees nothing"),
            );
        }
        for s in world.sunk() {
            let mm = |v: f64| format!("{:.1}", v * 1000.0);
            let at = s.at.map(mm).join(", ");
            let [a, b] = s.bodies;
            // Along a joint, it may be where it never goes.
            if s.joint.is_none() {
                notes.push(said!("{0} and {1} may rub or get stuck here, though your design leaves room between them. Your AI has the details, and can look into it", &a, &b)
.plainly("{0} and {1} may rub or get stuck here, though your design leaves room between them. Your AI has the details, and can look into it"));
            }
            let deep = mm(s.deep);
            details.push(match s.joint {
                None => format!("What {a} and {b} touch with are {deep} mm into each other at {at} mm, and the pieces are not: the physics fills a hollow there"),
                Some(j) => {
                    let far = if j.slides { format!("{} mm", mm(j.at)) } else { format!("{:.0} degrees", j.at.to_degrees()) };
                    format!("What {a} and {b} touch with go {deep} mm into each other at {at} mm with {} at {far}, and the pieces do not: the physics fills a hollow there", j.joint)
                }
            });
        }
    }
    let title = kode.title();
    Ok(Opened { kode: Some(kode), app, title, notes, details })
}

fn notes_of(image: &Image, app: &Path) -> Vec<Said> {
    if image.kode {
        return vec![];
    }
    vec![said!(
        "{0} does not say it is a Kode Dot app: if its screen stays black, it was made for another board",
        name(app)
    )
    .plainly("This app may be for another board: if the screen stays black, it is that")]
}

// ---- an app's .bin ----

/// What an app's image says of itself.
#[derive(Debug, PartialEq)]
struct Image {
    title: Option<String>,
    /// Its project's name, ESP-IDF's.
    project: Option<String>,
    /// Made with kode-sdk: it has Kode's manifest.
    kode: bool,
}

fn read_app(app: &Path) -> Result<Image, Said> {
    let image = std::fs::read(app).map_err(|e| said!("{0} cannot be read: {1}", name(app), e))?;
    read_image(&image, &name(app))
}

/// What @app calls its project and itself: the first is its folder's name in a Kode Dot.
pub fn names(app: &Path) -> Result<(String, String), Said> {
    let image = read_app(app)?;
    let project = image.project.unwrap_or_else(|| name(app));
    Ok((project.clone(), image.title.unwrap_or(project)))
}

/// ESP32-P4, as an image's header has it.
const P4: u16 = 18;
/// Where an app's own description goes: after the header and the first
/// segment's, ESP-IDF's (256 bytes) and then Kode's (kode-sdk, kapp_desc.h).
const DESC: usize = 32;
const KODE_DESC: usize = DESC + 256;
/// The room kodeOS has for an app that comes in: app_pending, but its last 4 KB.
const ROOM: usize = 0x5FF000;

/// @b, the .bin called @file, whole and for this board; or why not.
fn read_image(b: &[u8], file: &str) -> Result<Image, Said> {
    let u32_at = |at: usize| b.get(at..at + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    if b.is_empty() {
        return Err(said!("{0} is empty", file));
    }
    let whole_flash = || said!("{0} is a whole flash memory, not an app: open the app's own .bin", file);
    if b[0] != 0xE9 {
        // A P4's flash starts blank: its bootloader is 8 KB in.
        return Err(match b.get(0x2000) {
            Some(0xE9) if b[0] == 0xFF => whole_flash(),
            _ => said!("{0} is not an app: a Kode Dot app's .bin starts in another way", file),
        });
    }
    let cut = || said!("{0} is cut short: copy it or build it again", file);
    let chip = u16::from_le_bytes([*b.get(12).ok_or_else(cut)?, *b.get(13).ok_or_else(cut)?]);
    if chip != P4 {
        let chip = match chip {
            0 => "ESP32",
            2 => "ESP32-S2",
            5 => "ESP32-C3",
            9 => "ESP32-S3",
            12 => "ESP32-C2",
            13 => "ESP32-C6",
            16 => "ESP32-H2",
            23 => "ESP32-C5",
            _ => "?",
        };
        return Err(said!("{0} is for another chip ({1}): the Kode Dot has an ESP32-P4", file, chip));
    }
    // Its segments, one after another, and the byte that adds them up.
    let (mut at, mut sum) = (24, 0xEFu8);
    for _ in 0..b[1] {
        let len = u32_at(at + 4).ok_or_else(cut)? as usize;
        let data = b.get(at + 8..(at + 8).saturating_add(len)).ok_or_else(cut)?;
        sum = data.iter().fold(sum, |s, v| s ^ v);
        at += 8 + len;
    }
    let last = at | 15;
    if *b.get(last).ok_or_else(cut)? != sum {
        return Err(said!("{0} is damaged: copy it or build it again", file));
    }
    if u32_at(DESC) != Some(0xABCD_5432) {
        return Err(said!("{0} is not an app, but another piece of the firmware, as the bootloader is", file));
    }
    if b.len() > ROOM {
        // An app is one image; what follows it is a memory's.
        return Err(if last + 64 < b.len() {
            whole_flash()
        } else {
            said!("{0} does not fit: {1} MB, and an app has 6 MB", file, format!("{:.1}", b.len() as f64 / 1_048_576.0))
        });
    }
    let text = |at: usize| {
        let s = &b.get(at..at + 32)?;
        let s = String::from_utf8_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(32)]).trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    let kode = b.get(KODE_DESC..KODE_DESC + 4) == Some(b"KAPD");
    let project = text(DESC + 48);
    Ok(Image { title: kode.then(|| text(KODE_DESC + 8)).flatten().or_else(|| project.clone()), project, kode })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app of one segment, called @title.
    pub fn an_app(title: &str) -> Vec<u8> {
        let mut data = vec![0u8; 256 + 128];
        data[..4].copy_from_slice(&0xABCD_5432u32.to_le_bytes());
        data[48..54].copy_from_slice(b"an_app");
        data[256..260].copy_from_slice(b"KAPD");
        data[264..264 + title.len()].copy_from_slice(title.as_bytes());
        let mut b = vec![0u8; 24];
        (b[0], b[1], b[12]) = (0xE9, 1, P4 as u8);
        b.extend([0u8; 4]);
        b.extend((data.len() as u32).to_le_bytes());
        let sum = data.iter().fold(0xEF, |s, v| s ^ v);
        b.extend(data);
        b.resize(b.len() | 15, 0);
        b.push(sum);
        b
    }

    #[test]
    fn an_app_has_its_code_only_in_the_folder_it_was_built_in() {
        let all = std::env::temp_dir().join(format!("kode-emu-open-code-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&all);
        let build = all.join("game/build");
        std::fs::create_dir_all(&build).unwrap();
        std::fs::write(all.join("game/CMakeLists.txt"), "project(game)").unwrap();
        std::fs::write(build.join("project_description.json"), r#"{"app_bin": "game.bin"}"#).unwrap();
        for at in [build.join("game.bin"), all.join("game.bin")] {
            std::fs::write(at, an_app("Game")).unwrap();
        }
        let home = all.canonicalize().unwrap();
        let of = |p: &str| open(&all.join(p)).unwrap().about()["code"].clone();
        assert_eq!(of("game"), json!(home.join("game")));
        assert_eq!(of("game.bin"), Value::Null);
        std::fs::remove_dir_all(&all).unwrap();
    }

    fn why(b: &[u8]) -> String {
        read_image(b, "x.bin").unwrap_err().to_string()
    }

    #[test]
    fn an_app_says_its_name_and_what_is_not_one_is_told_apart() {
        let good = an_app("Dimmer");
        assert_eq!(
            read_image(&good, "x.bin"),
            Ok(Image { title: Some("Dimmer".into()), project: Some("an_app".into()), kode: true })
        );
        let with = |at: usize, v: u8| {
            let mut b = good.clone();
            b[at] = v;
            b
        };
        // Not kode-sdk's: a name still, and a word about it.
        let last = good.len() - 1;
        let mut other = with(KODE_DESC, 0);
        other[last] ^= b'K';
        assert_eq!(
            read_image(&other, "x.bin"),
            Ok(Image { title: Some("an_app".into()), project: Some("an_app".into()), kode: false })
        );

        assert!(why(b"").contains("empty"));
        assert!(why(b"PK\x03\x04 a zip").contains("not an app"));
        assert!(why(&with(12, 9)).contains("ESP32-S3"));
        assert!(why(&good[..200]).contains("cut short"));
        assert!(why(&good[..10]).contains("cut short"));
        assert!(why(&with(200, 1)).contains("damaged"));
        let mut boot = with(DESC, 0);
        boot[last] ^= 0x32;
        assert!(why(&boot).contains("bootloader"));
        let mut flash = vec![0xFF; 0x2000];
        flash.extend(&good);
        assert!(why(&flash).contains("whole flash"));
        let mut long = good.clone();
        long.resize(ROOM + 1, 0);
        assert!(why(&long).contains("whole flash"));
    }

    #[test]
    fn what_is_opened_is_the_project_it_is_in_or_the_app_by_itself() {
        let root = std::env::temp_dir().join(format!("kode-emu-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let write = |rel: &str, bytes: &[u8]| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let bin = write("loose.bin", &an_app("Loose"));
        let alone = open(&bin).unwrap();
        assert_eq!((alone.title.as_str(), alone.kode.is_none()), ("Loose", true));
        assert_eq!(alone.args(), ["--app".into(), bin.clone().into_os_string()]);

        assert!(open(Path::new("loose.bin")).unwrap_err().to_string().contains("whole path"));
        assert!(open(&root.join("gone")).unwrap_err().to_string().contains("not there"));
        assert!(open(&write("notes.txt", b"hi")).unwrap_err().to_string().contains("notes.txt"));
        assert!(open(&root).unwrap_err().to_string().contains("not a Kode project"));

        write("idf/CMakeLists.txt", b"project(idf)");
        assert!(open(&root.join("idf")).unwrap_err().to_string().contains("not built"));
        write("idf/build/idf.bin", &an_app("Built"));
        write("idf/build/project_description.json", br#"{"app_bin": "idf.bin"}"#);
        assert_eq!(open(&root.join("idf")).unwrap().title, "Built");

        write("lamp/hardware/parts.json", br#"{"title": "Lamp", "parts": []}"#);
        write("lamp/firmware/lamp/CMakeLists.txt", b"project(lamp)");
        // Its app not compiled yet: its table, and what to do.
        let bare = open(&root.join("lamp")).unwrap();
        assert_eq!((&bare.app, bare.about()["app"].is_null()), (&None, true));
        assert_eq!(bare.args(), [root.join("lamp").into_os_string()]);
        assert!(bare.notes.iter().any(|n| n.to_string().contains("run idf.py build")), "{:?}", bare.notes);
        let built = write("lamp/.kode/artifacts/firmware/lamp/lamp.bin", &an_app("A"));
        for inside in ["lamp", "lamp/hardware", "lamp/firmware/lamp"] {
            let o = open(&root.join(inside)).unwrap();
            assert_eq!((o.title.as_str(), o.app.as_ref()), ("Lamp", Some(&built)), "{inside}");
        }
        let another = write("lamp/other.bin", &an_app("B"));
        let o = open(&another).unwrap();
        assert_eq!((o.title.as_str(), o.app.as_ref()), ("Lamp", Some(&another)), "with its project's parts");
        assert_eq!(o.about()["path"], json!(root.join("lamp")));

        let shade =
            br#"{"version": 1, "title": "Lamp", "parts": [{"id": "shade", "print": {"file": "print/shade.3mf"}}]}"#;
        write("lamp/hardware/parts.json", shade);
        let printed = || {
            open(&root.join("lamp")).unwrap().notes.iter().all(|n| !n.to_string().contains("hardware/print/shade.3mf"))
        };
        assert!(!printed());
        write("lamp/hardware/print/shade.3mf", b"");
        assert!(printed());

        write("lamp/hardware/physics/scene.xml", b"<mujoco><oops/></mujoco>");
        assert!(open(&root.join("lamp")).unwrap_err().to_string().contains("scene.xml"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
