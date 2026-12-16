//! `kode-emu install` from a GitHub link: the app is cloned into kode-emu's
//! cache, then built and installed as a folder is (kodediy/kode-emu#18).

use std::path::{Path, PathBuf};
use std::process::Command;

/// A repository on GitHub, and the branch or tag a link names.
#[derive(Debug, PartialEq, Eq)]
pub struct Repo {
    pub owner: String,
    pub name: String,
    pub reference: Option<String>,
}

impl Repo {
    pub fn url(&self) -> String {
        format!("https://github.com/{}/{}.git", self.owner, self.name)
    }

    /// Where kode-emu keeps its clone: `<cache>/github/<owner>/<repo>`.
    pub fn dir(&self, cache: &Path) -> PathBuf {
        cache.join("github").join(&self.owner).join(&self.name)
    }
}

/// The repository a link names: `https://github.com/<owner>/<repo>`, with or
/// without `https://`, `.git`, `/tree/<branch or tag>` or a trailing `/`.
/// Anything else is a path, and None.
pub fn parse(arg: &str) -> Option<Repo> {
    let rest = arg.strip_prefix("https://").or_else(|| arg.strip_prefix("http://")).unwrap_or(arg);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.strip_prefix("github.com/")?.trim_end_matches('/');
    let mut parts = rest.splitn(3, '/');
    let owner = parts.next()?;
    let name = parts.next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    // A name is a folder in the cache: only what GitHub allows, never . or ..
    let plain = |s: &str| {
        !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if !plain(owner) || !plain(name) {
        return None;
    }
    let reference = match parts.next() {
        None => None,
        Some(tail) => Some(tail.strip_prefix("tree/").filter(|r| !r.is_empty())?.to_string()),
    };
    Some(Repo { owner: owner.into(), name: name.into(), reference })
}

/// Clones `url` at `reference` (its default branch when None) into `dir`, or,
/// when `dir` already holds the clone, fetches it again and moves to it.
pub fn fetch(url: &str, reference: Option<&str>, dir: &Path) -> Result<(), String> {
    let run = |cmd: &mut Command| -> Result<(), String> {
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("{cmd:?} failed ({s})")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err("no git to clone the app with: install git".into())
            }
            Err(e) => Err(format!("could not run git: {e}")),
        }
    };
    if dir.join(".git").is_dir() {
        let r = reference.unwrap_or("HEAD");
        run(Command::new("git").arg("-C").arg(dir).args(["fetch", "--quiet", "--depth", "1", url, r]))?;
        run(Command::new("git").arg("-C").arg(dir).args(["reset", "--quiet", "--hard", "FETCH_HEAD"]))?;
        run(Command::new("git").arg("-C").arg(dir).args(["clean", "--quiet", "-ffdx"]))?;
        return run(Command::new("git").arg("-C").arg(dir).args([
            "submodule",
            "update",
            "--quiet",
            "--init",
            "--recursive",
            "--depth",
            "1",
        ]));
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
    }
    let _ = std::fs::remove_dir_all(dir);
    let mut clone = Command::new("git");
    clone.args(["clone", "--quiet", "--depth", "1", "--recursive", "--shallow-submodules"]);
    if let Some(r) = reference {
        clone.args(["--branch", r]);
    }
    run(clone.arg(url).arg(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(owner: &str, name: &str, reference: Option<&str>) -> Option<Repo> {
        Some(Repo { owner: owner.into(), name: name.into(), reference: reference.map(Into::into) })
    }

    #[test]
    fn a_github_link_names_its_repository_and_its_branch_or_tag() {
        let template = repo("kodediy", "kode-app-template", None);
        assert_eq!(parse("https://github.com/kodediy/kode-app-template"), template);
        assert_eq!(parse("https://github.com/kodediy/kode-app-template/"), template);
        assert_eq!(parse("https://github.com/kodediy/kode-app-template.git"), template);
        assert_eq!(parse("github.com/kodediy/kode-app-template"), template);
        assert_eq!(parse("http://www.github.com/kodediy/kode-app-template"), template);
        assert_eq!(
            parse("https://github.com/owner/kode-app-x/tree/v1.2.0"),
            repo("owner", "kode-app-x", Some("v1.2.0"))
        );
        assert_eq!(parse("https://github.com/owner/app/tree/feat/x/"), repo("owner", "app", Some("feat/x")));
    }

    #[test]
    fn a_path_or_another_link_stays_a_path() {
        for arg in [
            "./my-app",
            "/Users/me/kode-app-template",
            "my-app",
            "github.com",
            "github.com/kodediy",
            "https://gitlab.com/kodediy/kode-app-template",
            "https://github.com/kodediy/kode-app-template/blob/main/README.md",
            "https://github.com/kodediy/kode-app-template/tree/",
            "https://github.com/../etc",
            "https://github.com/kodediy/..",
            "https://github.com/ko de/app",
        ] {
            assert_eq!(parse(arg), None, "{arg}");
        }
    }

    #[test]
    fn the_clone_lives_in_the_cache_under_owner_and_repository() {
        let r = parse("github.com/kodediy/kode-app-template").unwrap();
        assert_eq!(r.url(), "https://github.com/kodediy/kode-app-template.git");
        assert_eq!(r.dir(Path::new("/c")), Path::new("/c/github/kodediy/kode-app-template"));
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_second_fetch_takes_the_newest_commit_and_a_tag_its_own() {
        let tmp = std::env::temp_dir().join(format!("kode-emu-github-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let work = tmp.join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q"]);
        std::fs::write(work.join("app.txt"), "one").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "one"]);
        git(&work, &["tag", "v1"]);
        let bare = tmp.as_path().join("bare.git");
        git(tmp.as_path(), &["clone", "-q", "--bare", "work", "bare.git"]);
        let url = format!("file://{}", bare.display());
        let clone = tmp.as_path().join("cache/github/o/app");

        fetch(&url, None, &clone).unwrap();
        assert_eq!(std::fs::read_to_string(clone.join("app.txt")).unwrap(), "one");

        std::fs::write(work.join("app.txt"), "two").unwrap();
        git(&work, &["commit", "-q", "-am", "two"]);
        git(&work, &["push", "-q", bare.to_str().unwrap(), "main"]);
        fetch(&url, None, &clone).unwrap();
        assert_eq!(std::fs::read_to_string(clone.join("app.txt")).unwrap(), "two");

        fetch(&url, Some("v1"), &clone).unwrap();
        assert_eq!(std::fs::read_to_string(clone.join("app.txt")).unwrap(), "one");

        let missing = fetch(&url, Some("no-such-branch"), &tmp.as_path().join("other"));
        assert!(missing.is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
