#[cfg(not(target_os = "windows"))]
use crate::platform::path_to_file_uri;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

/// Opens the system file manager with `path` highlighted/selected:
/// - Linux/KDE: `org.freedesktop.FileManager1.ShowItems` via `gdbus` (with `dolphin --select` fallback)
/// - Windows: `explorer.exe /select,"<path>"`
pub fn reveal_in_file_manager(path: PathBuf) {
    thread::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer.exe")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }

        #[cfg(not(target_os = "windows"))]
        {
            let uri = path_to_file_uri(&path);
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
        }
    });
}
