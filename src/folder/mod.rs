pub mod dolphin;
pub mod meta;

use crate::folder::dolphin::{FolderSort, SortOrder, SortRole, resolve_dolphin_sort};
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SUPPORTED_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "ico", "qoi", "avif", "jxl", "svg",
];

pub fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| SUPPORTED_EXTS.iter().any(|s| ext.eq_ignore_ascii_case(s)))
        .unwrap_or(false)
}

pub struct FolderListing {
    pub files: Vec<PathBuf>,
    pub current_index: usize,
    #[allow(dead_code)]
    pub sort: FolderSort,
}

struct FileMeta {
    path: PathBuf,
    name_lower: String,
    ext_lower: String,
    size: u64,
    mtime: SystemTime,
    ctime: SystemTime,
    atime: SystemTime,
}

/// Scans the directory containing `target_file` and sorts all supported images
/// following the folder's active Dolphin sort order.
pub fn scan_folder_for_file(target_file: &Path) -> FolderListing {
    let canonical_target = fs::canonicalize(target_file).unwrap_or_else(|_| target_file.to_path_buf());
    let parent = canonical_target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let show_hidden = canonical_target
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.'))
        .unwrap_or(false);

    let sort = resolve_dolphin_sort(&parent);
    let mut items = Vec::new();

    if let Ok(entries) = fs::read_dir(&parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || !is_supported_image(&path) {
                continue;
            }
            let file_name = entry.file_name();
            let name_str = file_name.to_string_lossy();
            if !show_hidden && name_str.starts_with('.') {
                continue;
            }
            let meta = entry.metadata().ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let ctime = meta
                .as_ref()
                .and_then(|m| m.created().ok())
                .unwrap_or(mtime);
            let atime = meta
                .as_ref()
                .and_then(|m| m.accessed().ok())
                .unwrap_or(mtime);

            let ext_lower = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            items.push(FileMeta {
                path: fs::canonicalize(&path).unwrap_or(path),
                name_lower: name_str.to_ascii_lowercase(),
                ext_lower,
                size,
                mtime,
                ctime,
                atime,
            });
        }
    }

    items.sort_by(|a, b| {
        let primary = match sort.role {
            SortRole::Name => natord::compare(&a.name_lower, &b.name_lower),
            SortRole::ModificationTime => a.mtime.cmp(&b.mtime),
            SortRole::CreationTime => a.ctime.cmp(&b.ctime),
            SortRole::AccessTime => a.atime.cmp(&b.atime),
            SortRole::Size => a.size.cmp(&b.size),
            SortRole::Type => a
                .ext_lower
                .cmp(&b.ext_lower)
                .then_with(|| natord::compare(&a.name_lower, &b.name_lower)),
        };

        let ordered = match sort.order {
            SortOrder::Ascending => primary,
            SortOrder::Descending => primary.reverse(),
        };

        // Stable tie-breaker by natural name
        if ordered == Ordering::Equal {
            natord::compare(&a.name_lower, &b.name_lower)
        } else {
            ordered
        }
    });

    let mut files: Vec<PathBuf> = items.into_iter().map(|i| i.path).collect();
    if files.is_empty() {
        files.push(canonical_target.clone());
    }

    let current_index = files
        .iter()
        .position(|p| *p == canonical_target)
        .unwrap_or(0);

    FolderListing {
        files,
        current_index,
        sort,
    }
}
