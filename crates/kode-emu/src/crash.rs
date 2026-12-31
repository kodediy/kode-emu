//! Why an app crashed, out of what the console said of it: esp-emu's report,
//! which has the function and the line when it has the app's ELF, or
//! ESP-IDF's own, which has only the cause.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::open::{said, Said};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    /// As ESP-IDF says it, for an AI: `Load access fault`.
    pub reason: String,
    /// The same, for a person.
    pub why: Said,
    /// The function of the app it was in, or that it was called from.
    pub function: Option<String>,
    /// The file of the app and its line, from the app's own folder.
    pub at: Option<(String, u32)>,
    /// That file from the folder the window shows the code of.
    pub shown: Option<String>,
}

fn re(it: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    it.get_or_init(|| Regex::new(pattern).expect("a pattern of our own"))
}

/// Where the crash that ends @lines begins, and its reason: what is said of an
/// earlier one, before the chip started again, is not of this one.
fn begins<'a>(lines: &[&'a str]) -> Option<(usize, &'a str)> {
    static GURU: OnceLock<Regex> = OnceLock::new();
    let guru = re(&GURU, r"^Guru Meditation Error: Core\s+\d+ panic'ed \((.*?)\)");
    let at = |l: &'a str| -> Option<&'a str> {
        let l = l.trim_start();
        l.strip_prefix("Firmware abort: ")
            .or((l == "Firmware abort:").then_some(""))
            .or_else(|| guru.captures(l).map(|c| c.get(1).map_or("", |m| m.as_str())))
            .or_else(|| l.starts_with("assert failed: ").then_some(l))
            .or_else(|| l.starts_with("abort() was called at PC").then_some(""))
    };
    lines.iter().enumerate().rev().find_map(|(i, l)| Some((i, at(l)?.trim())))
}

/// The last crash that @lines tell of; None, they tell of none.
pub fn read(lines: &[&str], own: &Own) -> Option<Crash> {
    static CHECK: OnceLock<Regex> = OnceLock::new();
    static WHERE: OnceLock<Regex> = OnceLock::new();
    static ASSERT: OnceLock<Regex> = OnceLock::new();
    static FRAME: OnceLock<Regex> = OnceLock::new();
    let (begin, reason) = begins(lines)?;
    let before = &lines[begin.saturating_sub(12)..begin];

    // ESP_ERROR_CHECK says all of it itself, just before it aborts.
    let check = re(&CHECK, r"ESP_ERROR_CHECK failed: esp_err_t \S+ \((\w+)\)");
    if let Some((i, error)) = before.iter().enumerate().rev().find_map(|(i, l)| Some((i, check.captures(l)?))) {
        let after = |start: &str| before[i..].iter().find_map(|l| l.trim().strip_prefix(start));
        let place = after("file: ").and_then(|l| re(&WHERE, r#"^"(.+)" line (\d+)"#).captures(l));
        let place = place.and_then(|c| Some((c[1].to_string(), c[2].parse().ok()?)));
        let call = after("expression: ").unwrap_or("a call");
        let (at, shown) = place.map_or((None, None), |(file, line)| own.or_as_said(&file, line));
        return Some(Crash {
            reason: format!("ESP_ERROR_CHECK failed: {call} gave {}", &error[1]),
            why: said!("something it needs failed ({0})", error[1].to_string()),
            function: after("func: ").map(String::from),
            at,
            shown,
        });
    }

    let frame = re(&FRAME, r"^\s*#\d+\s+0x[0-9a-fA-F]+ in (.+?) \(\) at (.+):(\d+)$");
    let mut frames = lines[begin..].iter().filter_map(|l| {
        let c = frame.captures(l)?;
        let (path, shown) = own.find(&c[2])?;
        Some((c[1].to_string(), (path, c[3].parse().ok()?), shown))
    });
    let assert = re(&ASSERT, r"^assert failed: (\S+) (\S+):(\d+) \((.*)\)$").captures(reason);
    // An assert of the app's own says where; of a library, who called it is looked for.
    let said_in = assert.as_ref().and_then(|c| {
        let (at, shown) = own.find(&c[2])?;
        Some((c[1].to_string(), (at, c[3].parse().ok()?), shown))
    });
    let place = said_in.or_else(|| frames.next());
    let (function, at, shown) = place.map_or((None, None, None), |(f, at, shown)| (Some(f), Some(at), Some(shown)));
    let is = |what: &str| reason.contains(what);
    let (reason, why) = if is("already marked as free") {
        (reason.to_string(), said!("it gave back the same memory twice"))
    } else if is("tlsf") || is("heap") || is("HEAP") {
        (reason.to_string(), said!("it wrote over memory that was not its own"))
    } else if let Some(c) = &assert {
        (reason.to_string(), said!("one of its own checks failed ({0})", c[4].to_string()))
    } else if is("Instruction access fault") || is("Illegal instruction") || is("Instruction address misaligned") {
        (reason.to_string(), said!("it went on to code that is not there"))
    } else if is("access fault") || is("address misaligned") || is("Cache error") {
        (reason.to_string(), said!("it used memory that is not there"))
    } else if is("wdt timeout") {
        (reason.to_string(), said!("it kept the processor busy for too long"))
    } else if is("Stack protection") || is("stack overflow") {
        (reason.to_string(), said!("one of its tasks used up its stack"))
    } else if is("Unknown reason") {
        // esp-emu cannot tell the stack guard's from others with no cause.
        let reason = format!("{reason}: a task that uses up its stack ends like this");
        (reason, said!("probably, one of its tasks used up its stack"))
    } else if matches!(reason, "" | "(no details)") {
        ("abort()".into(), said!("it stopped by itself, with abort()"))
    } else {
        (reason.to_string(), said!("{0}", reason))
    };
    Some(Crash { reason, why, function, at, shown })
}

impl Crash {
    /// For a page, and for an AI.
    pub fn json(&self) -> Value {
        json!({
            "reason": self.reason, "why": self.why.json(), "function": self.function,
            "file": self.at.as_ref().map(|a| &a.0), "line": self.at.as_ref().map(|a| a.1), "shown": self.shown,
        })
    }
}

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)?;
        if let Some(function) = &self.function {
            write!(f, ", in {function}()")?;
        }
        if let Some((file, line)) = &self.at {
            write!(f, " at {file}:{line}")?;
        }
        Ok(())
    }
}

/// The app's own files, and not those of ESP-IDF or of a component it brings.
#[derive(Default)]
pub struct Own {
    /// The app's folder.
    dir: PathBuf,
    /// That folder, from the one the window shows the code of: "lamp/", or "" if it is the same.
    under: String,
    /// Each from the app's folder.
    files: Vec<String>,
}

impl Own {
    /// `code` is the folder the window shows the code of; `app`, the app's in it.
    pub fn of(code: &Path, app: Option<&str>) -> Own {
        let dir = app.map_or(code.to_path_buf(), |a| code.join(a));
        let files = crate::tree::list(&dir)["files"].take();
        let files = files.as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect();
        Own { dir, under: app.map_or(String::new(), |a| format!("{a}/")), files }
    }

    /// @said, whole or only its end, as the app has it and as the window shows
    /// it; None, it is not the app's, or it could be several of its files.
    fn find(&self, said: &str) -> Option<(String, String)> {
        let said = said.trim_start_matches("./");
        let said = Path::new(said).strip_prefix(&self.dir).map_or(said.into(), |p| p.to_string_lossy());
        let ends = |f: &&String| f.strip_suffix(&*said).is_some_and(|b| b.is_empty() || b.ends_with('/'));
        let mut like = self.files.iter().filter(ends);
        let own = like.next().filter(|_| like.next().is_none())?;
        Some((own.clone(), format!("{}{own}", self.under)))
    }

    /// The same; one that is not found, as it was said.
    fn or_as_said(&self, said: &str, line: u32) -> (Option<(String, u32)>, Option<String>) {
        match self.find(said) {
            Some((own, shown)) => (Some((own, line)), Some(shown)),
            None => (Some((said.trim_start_matches("./").to_string(), line)), None),
        }
    }
}

/// The ELF that the app in @bin was made from, if its build is still there:
/// with it, esp-emu says where a crash was.
pub fn elf_of(bin: &Path) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let image = std::fs::read(bin).ok()?;
    // esp_app_desc_t, which begins the image's first segment, has its ELF's SHA-256.
    let said = image.get(0xb0..0xd0).filter(|_| image.get(0x20..0x24) == Some(&0xABCD_5432u32.to_le_bytes()))?;
    let dir = bin.parent()?;
    let built = std::fs::read_to_string(dir.join("project_description.json")).ok();
    let built = built.and_then(|b| serde_json::from_str::<Value>(&b).ok());
    let named = built.and_then(|b| b["app_elf"].as_str().map(|e| dir.join(e)));
    let its = |elf: &PathBuf| std::fs::read(elf).is_ok_and(|e| Sha256::digest(e)[..] == *said);
    [Some(bin.with_extension("elf")), named].into_iter().flatten().find(its)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kode-emu-crash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in files {
            let f = root.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        root
    }

    fn of(text: &str, own: &Own) -> Crash {
        read(&text.lines().collect::<Vec<_>>(), own).expect("a crash")
    }

    /// All as esp-emu 1.7.0 wrote them.
    #[test]
    fn a_crash_says_why_and_where_in_the_app() {
        // Two apps with a file called the same: it is the one that runs.
        let code = folder("where", &["lamp/main/main.c", "other/main/main.c"]);
        let own = &Own::of(&code, Some("lamp"));
        let c = of(
            "app: ready\n[WARN  machine] Firmware abort on hart0: 'Load access fault' (panic_handler)\n\n\
             Firmware abort: Load access fault\nCPU fault at PC=0x4000D610 after 7343963 cycles\nBacktrace:\n  \
             #0  0x4000d610 in why () at main/main.c:26\n  \
             #1  0x40002878 in panic_handler () at components/esp_system/port/panic_handler.c:273",
            own,
        );
        assert_eq!(c.to_string(), "Load access fault, in why() at main/main.c:26");
        assert_eq!(c.shown.as_deref(), Some("lamp/main/main.c"));
        assert_eq!(c.why.text, "it used memory that is not there");

        // Not the library that says it: the first of the app's own.
        let c = of(
            "Firmware abort: (no details)\nBacktrace:\n  #0  0x4ff26e8a in abort () at components/esp_libc/src/abort.c:15\n  \
             #1  0x4000d5c4 in why () at main/main.c:22\n  #5  0x4000d72a in app_main () at main/main.c:37",
            own,
        );
        assert_eq!(c.to_string(), "abort(), in why() at main/main.c:22");

        // An assert has no line of the app in its backtrace, and says it itself.
        let c = of("Firmware abort: assert failed: why main.c:21 (n==99)\nBacktrace:", own);
        assert_eq!(c.to_string(), "assert failed: why main.c:21 (n==99), in why() at main/main.c:21");
        assert_eq!(c.why.to_string(), "one of its own checks failed (n==99)");

        let c = of(
            "ESP_ERROR_CHECK failed: esp_err_t 0x101 (ESP_ERR_NO_MEM) at 0x4000d5e6\nfile: \"./main/main.c\" line 23\n\
             func: why\nexpression: load_it()\n\nFirmware abort: \nBacktrace:",
            own,
        );
        assert_eq!(c.to_string(), "ESP_ERROR_CHECK failed: load_it() gave ESP_ERR_NO_MEM, in why() at main/main.c:23");

        let c = of(
            "Firmware abort: assert failed: tlsf_free tlsf.c:630 (!block_is_free(block) && \"block already marked as free\")",
            own,
        );
        assert_eq!((c.why.text, c.at), ("it gave back the same memory twice", None));
        std::fs::remove_dir_all(&code).unwrap();
    }

    #[test]
    fn with_no_elf_it_says_only_why() {
        let none = Own::default();
        let c = of(
            "app: ready\nGuru Meditation Error: Core  0 panic'ed (Load access fault). Exception was unhandled.",
            &none,
        );
        assert_eq!((c.to_string().as_str(), c.at), ("Load access fault", None));
        assert_eq!(of("abort() was called at PC 0x4ff287f7 on core 0", &none).to_string(), "abort()");
        assert_eq!(read(&["app: ready", "I (30) app: no crash here"], &none), None);
    }

    #[test]
    fn an_app_s_elf_is_the_one_it_was_built_with() {
        use sha2::{Digest, Sha256};
        let dir = folder("elf", &["lamp.elf"]);
        let mut image = vec![0; 256];
        image[0x20..0x24].copy_from_slice(&0xABCD_5432u32.to_le_bytes());
        image[0xb0..0xd0].copy_from_slice(&Sha256::digest("x"));
        std::fs::write(dir.join("lamp.bin"), &image).unwrap();
        assert_eq!(elf_of(&dir.join("lamp.bin")), Some(dir.join("lamp.elf")));
        // Named as its build says, and one of another build.
        std::fs::rename(dir.join("lamp.elf"), dir.join("other.elf")).unwrap();
        assert_eq!(elf_of(&dir.join("lamp.bin")), None);
        std::fs::write(dir.join("project_description.json"), r#"{"app_elf": "other.elf"}"#).unwrap();
        assert_eq!(elf_of(&dir.join("lamp.bin")), Some(dir.join("other.elf")));
        std::fs::write(dir.join("other.elf"), "y").unwrap();
        assert_eq!(elf_of(&dir.join("lamp.bin")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
