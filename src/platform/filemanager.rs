#[cfg(not(target_os = "windows"))]
use crate::platform::path_to_file_uri;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

/// Record of a trashed file so `Ctrl+Z` can restore it cleanly.
#[derive(Debug, Clone)]
pub struct DeletedRecord {
    pub original_path: PathBuf,
    pub original_index: usize,
    #[cfg(not(target_os = "windows"))]
    pub trash_file: Option<PathBuf>,
    #[cfg(not(target_os = "windows"))]
    pub trash_info: Option<PathBuf>,
}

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

/// Moves `path` to the system Trash / Recycle Bin and returns a `DeletedRecord`
/// that can be undone with `restore_from_trash`.
pub fn move_to_trash(path: &Path, original_index: usize) -> Result<DeletedRecord, String> {
    let original_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let s = original_path.to_string_lossy();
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
            Ok(DeletedRecord {
                original_path,
                original_index,
            })
        } else {
            Err("Failed to move file to Recycle Bin".to_string())
        };
    }

    #[cfg(not(target_os = "windows"))]
    {
        let gio_ok = Command::new("gio")
            .arg("trash")
            .arg(&original_path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        let trashed_ok = if gio_ok {
            true
        } else {
            Command::new("kioclient")
                .args(["move"])
                .arg(&original_path)
                .arg("trash:/")
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };

        if !trashed_ok {
            return Err("Failed to move file to Trash".to_string());
        }

        let (trash_file, trash_info) = find_latest_trash_entry(&original_path);
        Ok(DeletedRecord {
            original_path,
            original_index,
            trash_file,
            trash_info,
        })
    }
}

/// Restores a previously trashed file (`Ctrl+Z`).
pub fn restore_from_trash(record: &DeletedRecord) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let name = record
            .original_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid filename".to_string())?
            .replace('\'', "''");
        let ps = format!(
            "$sh = New-Object -ComObject Shell.Application; $rb = $sh.Namespace(0xa); $item = $rb.Items() | Where-Object {{ $_.Name -eq '{name}' }} | Select-Object -Last 1; if ($item) {{ $item.InvokeVerb('undelete') }} else {{ exit 1 }}"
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
            Err("Failed to restore from Recycle Bin".to_string())
        };
    }

    #[cfg(not(target_os = "windows"))]
    {
        let (trash_file, trash_info) = match (&record.trash_file, &record.trash_info) {
            (Some(f), Some(i)) if f.exists() => (f.clone(), i.clone()),
            _ => {
                let (f, i) = find_latest_trash_entry(&record.original_path);
                (
                    f.ok_or_else(|| "Trashed file not found in Trash".to_string())?,
                    i.ok_or_else(|| "Trash info not found".to_string())?,
                )
            }
        };

        if let Some(parent) = record.original_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        // Rename back (fast O(1) on same filesystem; copy+remove fallback across mounts)
        if std::fs::rename(&trash_file, &record.original_path).is_err() {
            std::fs::copy(&trash_file, &record.original_path)
                .map_err(|e| format!("Failed to restore file: {e}"))?;
            let _ = std::fs::remove_file(&trash_file);
        }
        let _ = std::fs::remove_file(&trash_info);
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn find_latest_trash_entry(original_path: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let Some(data_dir) = dirs::data_local_dir() else {
        return (None, None);
    };
    let info_dir = data_dir.join("Trash/info");
    let files_dir = data_dir.join("Trash/files");

    let target_raw = original_path.to_string_lossy().to_string();
    let target_encoded = path_to_file_uri(original_path)
        .strip_prefix("file://")
        .unwrap_or(&target_raw)
        .to_string();

    let Ok(entries) = std::fs::read_dir(&info_dir) else {
        return (None, None);
    };

    let mut best: Option<(std::time::SystemTime, PathBuf, PathBuf)> = None;
    for entry in entries.flatten() {
        let info_path = entry.path();
        if info_path.extension().and_then(|e| e.to_str()) != Some("trashinfo") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&info_path) else {
            continue;
        };
        let path_val = content
            .lines()
            .find_map(|l| l.strip_prefix("Path="))
            .map(str::trim);
        let Some(p) = path_val else {
            continue;
        };
        if p == target_raw || p == target_encoded {
            if let Some(stem) = info_path.file_stem() {
                let file_path = files_dir.join(stem);
                if file_path.exists() {
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    if best.as_ref().map(|(t, _, _)| mtime >= *t).unwrap_or(true) {
                        best = Some((mtime, file_path, info_path));
                    }
                }
            }
        }
    }

    match best {
        Some((_, f, i)) => (Some(f), Some(i)),
        None => (None, None),
    }
}
