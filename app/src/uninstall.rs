//! "Uninstall Kode Emu…", in the app's menu: it asks, and once the app has
//! closed `kode-emu uninstall` takes it all away (crates/kode-emu/src/uninstall.rs).

use std::process::{Command, Stdio};

use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::AppHandle;

use crate::mac::{ask, bundle, words};

/// Under "About" in the app's own menu.
pub fn item(app: &AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
    if let Some(MenuItemKind::Submenu(own)) = menu.items()?.into_iter().next() {
        let name = words("Uninstall Kode Emu…", "Desinstalar Kode Emu…");
        own.insert(&MenuItem::with_id(app, "uninstall", name, true, None::<&str>)?, 1)?;
        own.insert(&PredefinedMenuItem::separator(app)?, 1)?;
    }
    Ok(())
}

pub fn chosen(app: &AppHandle) {
    let Some(me) = bundle() else { return };
    let sure = ask(
        words("Uninstall Kode Emu?", "¿Desinstalar Kode Emu?"),
        words(
            "Kode Emu goes, with all it has kept on this Mac, and the AIs connected to it are disconnected. The app and its microSD card go to the Trash. Your projects stay where they are.",
            "Se quita Kode Emu con todo lo que ha guardado en este Mac, y se desconectan las IA que lo usan. La app y su tarjeta microSD van a la Papelera. Tus proyectos se quedan donde están.",
        ),
        words("Uninstall", "Desinstalar"),
        Some(words("Cancel", "Cancelar")),
    );
    if !sure {
        return;
    }
    use std::os::unix::process::CommandExt;
    let started = Command::new(crate::engine())
        .args(["uninstall", "--yes", "--after", &std::process::id().to_string(), "--app"])
        .arg(me)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    if started.is_ok() {
        crate::update::never(app);
        app.exit(0);
    }
}
