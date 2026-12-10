use crate::platform::path_to_file_uri;
use std::io::Read;
use std::path::{Path, PathBuf};
use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, MimeType as PasteMimeType, Seat, get_contents};

/// Manages the stacking `Ctrl+C` clipboard across all PixelPeeper windows.
///
/// - Each `Ctrl+C` appends the current image's `file://` URI to the stack and publishes
///   `text/uri-list` + `x-special/gnome-copied-files` (plus `image/png` when stack len == 1).
/// - Automatically resets the stack if another application overwrote the system clipboard.
/// - `Ctrl+Shift+C` explicitly clears the stack.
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

    /// Appends `path` to the clipboard stack (auto-resetting if external app replaced clipboard)
    /// and updates the Wayland clipboard. Returns the new stack count.
    pub fn push_and_copy(&mut self, path: &Path) -> Result<usize, String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

        // Check if another application took over the clipboard since our last Ctrl+C
        if !self.stack.is_empty() && !self.system_clipboard_matches_ours() {
            log::debug!("External clipboard change detected; resetting PixelPeeper stack");
            self.stack.clear();
            self.last_published_uri_list = None;
        }

        if !self.stack.contains(&canonical) {
            self.stack.push(canonical);
        }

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

        // When copying a single PNG directly, also offer image/png for bitmap paste targets
        if self.stack.len() == 1 {
            if let Some(ext) = self.stack[0].extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("png") {
                    if let Ok(bytes) = std::fs::read(&self.stack[0]) {
                        sources.push(MimeSource {
                            source: Source::Bytes(bytes.into_boxed_slice()),
                            mime_type: MimeType::Specific("image/png".to_string()),
                        });
                    }
                }
            }
        }

        let mut opts = Options::new();
        opts.foreground(false);
        opts.copy_multi(sources)
            .map_err(|e| format!("Wayland clipboard copy failed: {e}"))?;

        self.last_published_uri_list = Some(uri_list);
        Ok(self.stack.len())
    }

    /// Explicitly clears the clipboard stack (`Ctrl+Shift+C`).
    pub fn clear(&mut self) {
        self.stack.clear();
        self.last_published_uri_list = None;
        let _ = wl_clipboard_rs::copy::clear(
            wl_clipboard_rs::copy::ClipboardType::Regular,
            wl_clipboard_rs::copy::Seat::All,
        );
    }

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
}
