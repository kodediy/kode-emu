//! A folder's files, such as a project's code: every one a person finds, for
//! the window to show. Only read, and nothing outside that folder.

use std::path::{Component, Path};

use serde_json::{json, Value};

/// The largest file that is shown.
const MAX_FILE: u64 = 4 << 20;
/// Past these many files, the rest are not listed.
const MOST: usize = 5000;
/// Folders that tools make again: a build's thousands of files, and git's own.
const MADE: [&str; 6] = [".git", "build", "managed_components", "node_modules", "target", "__pycache__"];

/// The folder's name and its files, each relative to it, by name.
pub fn list(root: &Path) -> Value {
    let mut files = vec![];
    walk(root, "", &mut files);
    json!({"name": root.file_name().map(|n| n.to_string_lossy()), "files": files})
}

fn walk(dir: &Path, at: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        // A link is not followed: it may go out of the folder, or round.
        let Ok(kind) = e.file_type() else { continue };
        if out.len() >= MOST || name == ".DS_Store" {
            continue;
        }
        if kind.is_dir() && !MADE.contains(&name.as_str()) {
            walk(&e.path(), &format!("{at}{name}/"), out);
        } else if kind.is_file() {
            out.push(format!("{at}{name}"));
        }
    }
}

/// Why a file is not shown.
#[derive(Debug, PartialEq, Eq)]
pub enum Not {
    There,
    Small,
    Text,
}

/// The file @rel of @root and what it is: a picture, or text.
pub fn read(root: &Path, rel: &str) -> Result<(&'static str, Vec<u8>), Not> {
    if Path::new(rel).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(Not::There);
    }
    let root = root.canonicalize().map_err(|_| Not::There)?;
    let path = root.join(rel).canonicalize().map_err(|_| Not::There)?;
    let about = path.metadata().map_err(|_| Not::There)?;
    if !path.starts_with(&root) || !about.is_file() {
        return Err(Not::There);
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let picture = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    };
    if about.len() > MAX_FILE {
        // One that is not text is not said to be too big: smaller, it would not be shown either.
        return Err(if picture.is_some() || begins_as_text(&path) { Not::Small } else { Not::Text });
    }
    let bytes = std::fs::read(&path).map_err(|_| Not::There)?;
    match picture {
        Some(kind) => Ok((kind, bytes)),
        None if !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok() => Ok(("text/plain; charset=utf-8", bytes)),
        None => Err(Not::Text),
    }
}

fn begins_as_text(path: &Path) -> bool {
    use std::io::Read;
    let mut first = [0; 1024];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut first)).unwrap_or(0);
    !first[..n].contains(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_s_files_are_seen_and_nothing_outside_it() {
        let all = std::env::temp_dir().join(format!("kode-emu-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&all);
        let root = all.join("lamp");
        for (path, what) in [
            ("lamp/firmware/lamp/main/lamp.c", &b"int main;\n"[..]),
            ("lamp/firmware/lamp/build/lamp.bin", b"\0"),
            ("lamp/.git/HEAD", b"ref"),
            ("lamp/hardware/lamp.glb", b"glTF\0\0"),
            ("lamp/icon.png", b"\x89PNG\0"),
            ("lamp/README.md", b"# Lamp\n"),
            ("secret.txt", b"no"),
        ] {
            let path = all.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, what).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(all.join("secret.txt"), root.join("link.txt")).unwrap();
        assert_eq!(
            list(&root),
            json!({"name": "lamp", "files": ["README.md", "firmware/lamp/main/lamp.c", "hardware/lamp.glb", "icon.png"]})
        );
        assert_eq!(read(&root, "README.md").unwrap().1, b"# Lamp\n");
        assert_eq!(read(&root, "icon.png").unwrap().0, "image/png");
        assert_eq!(read(&root, "hardware/lamp.glb"), Err(Not::Text));
        for out in ["../secret.txt", "firmware/../../secret.txt", "link.txt", "/etc/passwd", "nothing", "firmware", ""]
        {
            assert_eq!(read(&root, out), Err(Not::There), "{out}");
        }
        std::fs::remove_dir_all(&all).unwrap();
    }
}
