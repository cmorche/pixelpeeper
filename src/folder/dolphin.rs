use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortRole {
    Name,
    ModificationTime,
    CreationTime,
    Size,
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderSort {
    pub role: SortRole,
    pub order: SortOrder,
}

impl Default for FolderSort {
    fn default() -> Self {
        Self {
            role: SortRole::Name,
            order: SortOrder::Ascending,
        }
    }
}

/// Resolves KDE Dolphin's active sort settings for `dir` using Dolphin's precedence:
/// 1. Extended attribute `user.kde.fm.viewproperties#1` on `dir`
/// 2. `<dir>/.directory`
/// 3. `~/.local/share/dolphin/view_properties/local/<dir>/.directory`
/// 4. `~/.local/share/dolphin/view_properties/global/.directory`
/// 5. Default fallback: Natural Name, Ascending
pub fn resolve_dolphin_sort(dir: &Path) -> FolderSort {
    // 1. Extended attribute (modern KDE Plasma 6 Dolphin default)
    if let Ok(Some(raw)) = xattr::get(dir, "user.kde.fm.viewproperties#1") {
        if let Ok(text) = std::str::from_utf8(&raw) {
            if let Some(sort) = parse_dolphin_view_props(text) {
                log::debug!("Dolphin sort from xattr on {}: {:?}", dir.display(), sort);
                return sort;
            }
        }
    }

    // 2. In-folder `.directory` file
    let local_dot_dir = dir.join(".directory");
    if let Ok(text) = fs::read_to_string(&local_dot_dir) {
        if let Some(sort) = parse_dolphin_view_props(&text) {
            log::debug!("Dolphin sort from {}: {:?}", local_dot_dir.display(), sort);
            return sort;
        }
    }

    // 3. Per-folder metadata in ~/.local/share/dolphin/view_properties/local/<abs_path>/.directory
    if let Some(data_dir) = dirs::data_local_dir() {
        let trimmed = dir.to_string_lossy();
        let rel = trimmed.trim_start_matches('/');
        let per_folder = data_dir
            .join("dolphin/view_properties/local")
            .join(rel)
            .join(".directory");
        if let Ok(text) = fs::read_to_string(&per_folder) {
            if let Some(sort) = parse_dolphin_view_props(&text) {
                log::debug!("Dolphin sort from {}: {:?}", per_folder.display(), sort);
                return sort;
            }
        }

        // 4. Global Dolphin view properties
        let global_props = data_dir.join("dolphin/view_properties/global/.directory");
        if let Ok(text) = fs::read_to_string(&global_props) {
            if let Some(sort) = parse_dolphin_view_props(&text) {
                log::debug!("Dolphin sort from global props: {:?}", sort);
                return sort;
            }
        }
    }

    FolderSort::default()
}

/// Parses KDE `.directory` / `viewproperties` INI text for `[Dolphin]` SortRole and SortOrder.
pub fn parse_dolphin_view_props(text: &str) -> Option<FolderSort> {
    let mut in_dolphin_section = false;
    let mut role: Option<SortRole> = None;
    let mut order: Option<SortOrder> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_dolphin_section = line.eq_ignore_ascii_case("[Dolphin]");
            continue;
        }
        if !in_dolphin_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("SortRole") {
                role = Some(match val.to_ascii_lowercase().as_str() {
                    "modificationtime" | "date" => SortRole::ModificationTime,
                    "creationtime" => SortRole::CreationTime,
                    "size" => SortRole::Size,
                    "type" | "extension" => SortRole::Type,
                    _ => SortRole::Name,
                });
            } else if key.eq_ignore_ascii_case("SortOrder") {
                order = Some(match val {
                    "1" | "Descending" | "descending" => SortOrder::Descending,
                    _ => SortOrder::Ascending,
                });
            }
        }
    }

    if role.is_some() || order.is_some() {
        Some(FolderSort {
            role: role.unwrap_or(SortRole::Name),
            order: order.unwrap_or(SortOrder::Ascending),
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dolphin_ini() {
        let ini = r#"
[Dolphin]
SortOrder=1
SortRole=modificationtime
Timestamp=2026,12,10,3,50,0
Version=4
"#;
        let parsed = parse_dolphin_view_props(ini).expect("should parse");
        assert_eq!(parsed.role, SortRole::ModificationTime);
        assert_eq!(parsed.order, SortOrder::Descending);
    }

    #[test]
    fn defaults_when_section_missing() {
        let ini = "[Desktop Entry]\nIcon=folder-pictures\n";
        assert!(parse_dolphin_view_props(ini).is_none());
    }
}
