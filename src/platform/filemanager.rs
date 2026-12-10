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

/// Moves `path` to the system Trash / Recycle Bin (never permanently unlinks).
pub fn move_to_trash(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let s = path.to_string_lossy();
        let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let escaped = trimmed.replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{escaped}', 'OnlyErrorDialogs', 'SendToRecycleBin')"
        );
        let ok = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
        return if ok {
            Ok(())
        } else {
            Err("Failed to move file to Recycle Bin".to_string())
        };
    }

    #[cfg(not(target_os = "windows"))]
    {
        let gio_ok = Command::new("gio")
            .arg("trash")
            .arg(path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if gio_ok {
            return Ok(());
        }
        let kio_ok = Command::new("kioclient")
            .args(["move"])
            .arg(path)
            .arg("trash:/")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if kio_ok {
            return Ok(());
        }
        Err("Failed to move file to Trash".to_string())
    }
}
