//! Compiling on this computer, with the person's own ESP-IDF: as private and
//! as free as it gets. Which of the two it is, this or Kode's cloud, the person
//! chooses once; until they do, it is this one if there is an ESP-IDF, or the
//! cloud if there is an account.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Here,
    Kode,
}

/// @kept is what the person chose. None: they have to be asked.
fn place_of(kept: Option<&str>, idf: bool, account: bool) -> Option<Place> {
    match kept {
        Some("kode") => Some(Place::Kode),
        _ if idf => Some(Place::Here),
        // Chosen, and it is not installed yet: not a reason to spend from their plan.
        Some(_) => None,
        None => account.then_some(Place::Kode),
    }
}

pub fn place() -> Option<Place> {
    place_of(crate::remember::compiles().as_deref(), crate::build::idf_env().is_ok(), Cloud::new().who().is_some())
}

pub fn choose(at: &str) -> Result<(), Said> {
    if !["here", "kode"].contains(&at) {
        return Err(said!("Kode Emu can't compile there"));
    }
    crate::remember::compile(at).map_err(|e| said!("{0} cannot be written: {1}", "window.json", e))
}

/// For the page: `at`, "here", "kode" or null, and the version of the ESP-IDF there is.
pub fn json() -> Value {
    let at = place().map(|p| if p == Place::Here { "here" } else { "kode" });
    json!({"at": at, "idf": crate::build::idf_env().ok().map(|f| version(&f))})
}

/// The one in `activate_idf_v6.1.1.sh`.
fn version(script: &Path) -> String {
    let name = script.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    name.strip_prefix("activate_idf_v").unwrap_or("6.1").to_string()
}

/// The same as `Cloud::build`, here. The project is copied to be built: nothing
/// is written in it but the app.
pub fn build(root: &Path, app: Option<&str>, step: impl Fn(Step)) -> Result<PathBuf, Failed> {
    if carried(root) {
        return Err(inside().into());
    }
    let app = which(root, app)?;
    let folder = format!("firmware/{app}");
    step(Step("compiling", None));
    let project = root.join(&folder);
    let log = crate::build::log_of(&project);
    // One from before would be taken for this one's.
    let _ = std::fs::remove_file(&log);
    let went = crate::build::build(&project, None);
    let bin = match went {
        Ok(built) => built.app_bin.ok_or_else(unreachable)?,
        Err(e) => {
            let text = std::fs::read(&log).map(|b| plain(&String::from_utf8_lossy(&b))).unwrap_or_default();
            return Err(why(&files(root, &folder).unwrap_or_default(), &folder, &text, &e.0));
        }
    };
    let bytes = std::fs::read(&bin).map_err(|e| said!("{0} cannot be read: {1}", name(&bin), e))?;
    keep(root, &app, &bytes)
}

/// Why it failed, from its @log; or from what @else_ says, if it never came to have one.
fn why(own: &Files, folder: &str, log: &str, else_: &str) -> Failed {
    let mut errors: Vec<Value> = vec![];
    for e in log.lines().filter_map(error) {
        let file = own_file(own, folder, e.0).unwrap_or(e.0);
        let e = json!({"file": file, "line": e.1, "message": e.2});
        if errors.len() < 20 && !errors.contains(&e) {
            errors.push(e);
        }
    }
    let why = if log.contains("too small for binary") {
        said!("The app doesn't fit in the Kode Dot. It can be up to 4 MB")
    } else if errors.is_empty() {
        said!("ESP-IDF couldn't compile the app")
    } else {
        said!("The app has an error")
    };
    let lines: Vec<&str> = if log.trim().is_empty() { else_ } else { log }.trim_end().lines().collect();
    Failed { why, errors, log: lines[lines.len().saturating_sub(40)..].join("\n") }
}

/// The compiler's `FILE:LINE:COLUMN: error: WHAT`.
fn error(line: &str) -> Option<(&str, u64, &str)> {
    let (at, what) = line.split_once(": error: ").or_else(|| line.split_once(": fatal error: "))?;
    let mut parts = at.rsplitn(3, ':');
    let (_, line, file) = (parts.next()?.parse::<u64>().ok()?, parts.next()?.parse().ok()?, parts.next()?);
    Some((file, line, what))
}

/// @log without its colours, which ESP-IDF asks the compiler for even in a file.
fn plain(log: &str) -> String {
    let mut parts = log.split("\x1b[");
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        let end = p.find(|c: char| c.is_ascii_alphabetic()).map_or(p.len(), |i| i + 1);
        out += &p[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_where_the_person_said_or_where_it_can_be() {
        use Place::*;
        for (kept, idf, account, is) in [
            (None, true, true, Some(Here)),
            (None, false, true, Some(Kode)),
            (None, false, false, None),
            (Some("kode"), true, false, Some(Kode)),
            (Some("here"), true, true, Some(Here)),
            (Some("here"), false, true, None),
        ] {
            assert_eq!(place_of(kept, idf, account), is, "{kept:?} {idf} {account}");
        }
        assert_eq!(version("/x/activate_idf_v6.1.1.sh".as_ref()), "6.1.1");
        assert_eq!(version("/x/export.sh".as_ref()), "6.1");
    }

    #[test]
    fn the_compilers_errors_are_found_in_its_log() {
        let own = Files::from([("firmware/lamp/main/lamp.c".to_string(), PathBuf::new())]);
        let log = "[3/9] Building\n/cache/lamp-1/src/main/lamp.c: In function 'app_main':\n\
                   \x1b[01m\x1b[K/cache/lamp-1/src/main/lamp.c:12:3:\x1b[m\x1b[K \x1b[01;31m\x1b[Kerror: \x1b[m\x1b[Kexpected ';'\n\
                   /cache/lamp-1/src/main/lamp.c:2:10: fatal error: x.h: No such file\nninja: build stopped\n";
        let f = why(&own, "firmware/lamp", &plain(log), "");
        assert_eq!(
            f.errors,
            [
                json!({"file": "firmware/lamp/main/lamp.c", "line": 12, "message": "expected ';'"}),
                json!({"file": "firmware/lamp/main/lamp.c", "line": 2, "message": "x.h: No such file"}),
            ]
        );
        assert!(f.log.ends_with("ninja: build stopped"));
        let f = why(&own, "firmware/lamp", "", "no rsync");
        assert!(f.errors.is_empty() && f.log == "no rsync");
    }
}
