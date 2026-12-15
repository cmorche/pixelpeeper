use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use crate::platform::path_to_file_uri;
#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
#[cfg(target_os = "linux")]
use wl_clipboard_rs::paste::{ClipboardType, MimeType as PasteMimeType, Seat, get_contents};

/// Manages the stacking `Ctrl+C` clipboard across all PixelPeeper windows.
///
/// - Linux/Wayland: publishes `text/uri-list` + `x-special/gnome-copied-files` (plus `image/png` for single PNGs)
/// - Windows: publishes multi-file `CF_HDROP` via `Set-Clipboard -Path`
/// - Auto-resets when another app replaces the clipboard, or manually via `Ctrl+Shift+C`.
pub struct StackingClipboard {
    stack: Vec<PathBuf>,
    last_published_uri_list: Option<String>,
}

impl StackingClipboard {
    pub fn new() -> Self {
        Self {
            stack: Vec::new(),
            last_published_uri_list: None,
        }
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Appends `path` to the clipboard stack and updates the OS clipboard. Returns new stack count.
    pub fn push_and_copy(&mut self, path: &Path) -> Result<usize, String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

        if !self.stack.is_empty() && !self.system_clipboard_matches_ours() {
            log::debug!("External clipboard change detected; resetting PixelPeeper stack");
            self.stack.clear();
            self.last_published_uri_list = None;
        }

        if !self.stack.contains(&canonical) {
            self.stack.push(canonical);
        }

        #[cfg(target_os = "linux")]
        {
            let uris: Vec<String> = self.stack.iter().map(|p| path_to_file_uri(p)).collect();
            let uri_list = format!("{}\r\n", uris.join("\r\n"));
            let gnome_copied = format!("copy\n{}", uris.join("\n"));

            let mut sources = vec![
                MimeSource {
                    source: Source::Bytes(uri_list.as_bytes().to_vec().into_boxed_slice()),
                    mime_type: MimeType::Specific("text/uri-list".to_string()),
                },
                MimeSource {
                    source: Source::Bytes(gnome_copied.as_bytes().to_vec().into_boxed_slice()),
                    mime_type: MimeType::Specific("x-special/gnome-copied-files".to_string()),
                },
            ];

            if self.stack.len() == 1 {
                let p = &self.stack[0];
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();

                if ext == "png" {
                    if let Ok(bytes) = std::fs::read(p) {
                        sources.push(MimeSource {
                            source: Source::Bytes(bytes.into_boxed_slice()),
                            mime_type: MimeType::Specific("image/png".to_string()),
                        });
                    }
                } else {
                    // Offer native image/jpeg if JPEG, AND always offer image/png so
                    // Signal (Flatpak/Electron), Discord, browsers, and editors paste cleanly.
                    if ext == "jpg" || ext == "jpeg" {
                        if let Ok(bytes) = std::fs::read(p) {
                            sources.push(MimeSource {
                                source: Source::Bytes(bytes.into_boxed_slice()),
                                mime_type: MimeType::Specific("image/jpeg".to_string()),
                            });
                        }
                    }
                    if let Ok(decoded) =
                        crate::image::decode::decode_image_file(p, 16 * 1024 * 1024)
                    {
                        if let Some(frame) = decoded.frames.first() {
                            let mut png_bytes = Vec::new();
                            let encoder = ::image::codecs::png::PngEncoder::new_with_quality(
                                &mut png_bytes,
                                ::image::codecs::png::CompressionType::Fast,
                                ::image::codecs::png::FilterType::Adaptive,
                            );
                            if ::image::ImageEncoder::write_image(
                                encoder,
                                &frame.rgba,
                                decoded.width,
                                decoded.height,
                                ::image::ExtendedColorType::Rgba8,
                            )
                            .is_ok()
                            {
                                sources.push(MimeSource {
                                    source: Source::Bytes(png_bytes.into_boxed_slice()),
                                    mime_type: MimeType::Specific("image/png".to_string()),
                                });
                            }
                        }
                    }
                }
            }

            let mut opts = Options::new();
            opts.foreground(false);
            opts.copy_multi(sources)
                .map_err(|e| format!("Wayland clipboard copy failed: {e}"))?;

            self.last_published_uri_list = Some(uri_list);
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;

            let paths_ps: Vec<String> = self
                .stack
                .iter()
                .map(|p| {
                    let s = p.to_string_lossy();
                    let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
                    format!("'{}'", trimmed.replace('\'', "''"))
                })
                .collect();
            let ps_cmd = format!("Set-Clipboard -Path @({})", paths_ps.join(","));
            let status = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("Windows clipboard copy failed: {e}"))?;
            if !status.success() {
                return Err("Set-Clipboard returned non-zero status".to_string());
            }
            self.last_published_uri_list = Some(paths_ps.join("\n"));
        }

        Ok(self.stack.len())
    }

    /// Explicitly clears the clipboard stack (`Ctrl+Shift+C`).
    pub fn clear(&mut self) {
        self.stack.clear();
        self.last_published_uri_list = None;

        #[cfg(target_os = "linux")]
        {
            let _ = wl_clipboard_rs::copy::clear(
                wl_clipboard_rs::copy::ClipboardType::Regular,
                wl_clipboard_rs::copy::Seat::All,
            );
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", "Set-Clipboard -Value $null"])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }

    #[cfg(target_os = "linux")]
    fn system_clipboard_matches_ours(&self) -> bool {
        let Some(expected) = &self.last_published_uri_list else {
            return false;
        };
        let Ok((mut pipe, _)) = get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            PasteMimeType::Specific("text/uri-list"),
        ) else {
            return false;
        };
        let mut current = String::new();
        if pipe.read_to_string(&mut current).is_err() {
            return false;
        }
        current.trim() == expected.trim()
    }

    #[cfg(not(target_os = "linux"))]
    fn system_clipboard_matches_ours(&self) -> bool {
        self.last_published_uri_list.is_some()
    }
}
