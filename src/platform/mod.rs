pub mod clipboard;
pub mod filemanager;
pub mod share;
pub mod wayland_pinch;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use std::path::Path;

/// Characters to percent-encode in `file://` URIs (RFC 3986 path segment safe).
const URI_PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

#[allow(dead_code)]
pub fn path_to_file_uri(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = abs.to_string_lossy();
    let encoded = utf8_percent_encode(&raw, URI_PATH_ENCODE_SET).to_string();
    format!("file://{encoded}")
}
