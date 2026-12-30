//! "Uninstall Kode Emu…", in the app's menu: it asks, and once the app has
//! closed `kode-emu uninstall` takes it all away (crates/kode-emu/src/uninstall.rs).

use std::process::{Command, Stdio};

use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::AppHandle;

use crate::mac::{ask, bundle, t};

/// Under "About" in the app's own menu.
pub fn item(app: &AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
    if let Some(MenuItemKind::Submenu(own)) = menu.items()?.into_iter().next() {
        let name = t("Uninstall Kode Emu…");
        own.insert(&MenuItem::with_id(app, "uninstall", name, true, None::<&str>)?, 1)?;
        own.insert(&PredefinedMenuItem::separator(app)?, 1)?;
    }
    Ok(())
}

pub fn chosen(app: &AppHandle) {
    let Some(me) = bundle() else { return };
    let sure = ask(
        &t("Uninstall Kode Emu?"),
        &t("This removes Kode Emu and everything it has saved on this Mac, and disconnects the AIs that use it. The app and its microSD card go to the Trash. Your projects stay where they are."),
        &t("Uninstall"),
        Some(&t("Cancel")),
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
