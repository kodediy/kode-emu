//! Where kode-emu's own files are: the pages (web/, ui/) and the parts (parts/).

use std::path::PathBuf;

/// The Resources of the Mac app this binary is in.
fn bundled() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let all = me.parent()?.parent()?.join("Resources");
    all.join("ui/index.html").is_file().then_some(all)
}

/// The folder that holds them: `$KODE_EMU_HOME` (the app says its own
/// Resources), the app's it is in, or the checkout this binary was built from.
pub fn home() -> PathBuf {
    match std::env::var_os("KODE_EMU_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        // Started by an AI, straight from inside the Mac app.
        _ => bundled().unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    }
}
