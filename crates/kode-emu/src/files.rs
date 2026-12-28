//! Where kode-emu's own files are: the pages (web/, ui/) and the parts (parts/).

use std::path::PathBuf;

/// The folder that holds them: `$KODE_EMU_HOME` (the app says its own
/// Resources), or the checkout this binary was built from.
pub fn home() -> PathBuf {
    match std::env::var_os("KODE_EMU_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")),
    }
}
