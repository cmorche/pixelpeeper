use crate::platform::path_to_file_uri;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

/// Opens the system file manager (Dolphin on KDE Plasma) with `path` highlighted/selected
/// via the standard `org.freedesktop.FileManager1.ShowItems` D-Bus method (with `dolphin --select` fallback).
pub fn reveal_in_file_manager(path: PathBuf) {
    thread::spawn(move || {
        let uri = path_to_file_uri(&path);
        // Escape single quotes for GVariant string literal
        let escaped_uri = uri.replace('\'', "\\'");
        let gvariant_uris = format!("['{escaped_uri}']");

        let dbus_ok = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.FileManager1",
                "--object-path",
                "/org/freedesktop/FileManager1",
                "--method",
                "org.freedesktop.FileManager1.ShowItems",
                &gvariant_uris,
                "",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        if dbus_ok {
            log::debug!("Revealed {} via FileManager1.ShowItems", path.display());
            return;
        }

        log::debug!("Falling back to dolphin --select for {}", path.display());
        let _ = Command::new("dolphin")
            .arg("--select")
            .arg(&path)
            .spawn();
    });
}
