use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortRole {
    Name,
    ModificationTime,
    CreationTime,
    AccessTime,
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

#[cfg(target_os = "linux")]
fn read_xattr_view_props(dir: &Path) -> Option<FolderSort> {
    let raw = xattr::get(dir, "user.kde.fm.viewproperties#1").ok()??;
    let text = std::str::from_utf8(&raw).ok()?;
    parse_dolphin_view_props(text)
}

#[cfg(not(target_os = "linux"))]
fn read_xattr_view_props(_dir: &Path) -> Option<FolderSort> {
    None
}

fn read_dot_directory_props(dir: &Path) -> Option<FolderSort> {
    let text = fs::read_to_string(dir.join(".directory")).ok()?;
    parse_dolphin_view_props(&text)
}

/// Resolves KDE Dolphin's active sort settings for `dir` using Plasma 6 Dolphin's precedence:
/// 1. Extended attribute `user.kde.fm.viewproperties#1` on `dir`
/// 2. `<dir>/.directory`
/// 3. Extended attribute or `.directory` on `~/.local/share/dolphin/view_properties/local/<dir>`
/// 4. Extended attribute or `.directory` on `~/.local/share/dolphin/view_properties/global`
/// 5. Default fallback: Natural Name, Ascending
pub fn resolve_dolphin_sort(dir: &Path) -> FolderSort {
    if let Some(sort) = read_xattr_view_props(dir) {
        log::info!("Dolphin sort from xattr on {}: {:?}", dir.display(), sort);
        return sort;
    }

    if let Some(sort) = read_dot_directory_props(dir) {
        log::info!("Dolphin sort from {}/.directory: {:?}", dir.display(), sort);
        return sort;
    }

    if let Some(data_dir) = dirs::data_local_dir() {
        let trimmed = dir.to_string_lossy();
        let rel = trimmed.trim_start_matches('/');
        let per_folder_dir = data_dir.join("dolphin/view_properties/local").join(rel);

        if let Some(sort) = read_xattr_view_props(&per_folder_dir)
            .or_else(|| read_dot_directory_props(&per_folder_dir))
        {
            log::info!(
                "Dolphin sort from per-folder view_properties {}: {:?}",
                per_folder_dir.display(),
                sort
            );
            return sort;
        }

        let global_dir = data_dir.join("dolphin/view_properties/global");
        if let Some(sort) = read_xattr_view_props(&global_dir)
            .or_else(|| read_dot_directory_props(&global_dir))
        {
            log::info!("Dolphin sort from global view_properties: {:?}", sort);
            return sort;
        }
    }

    FolderSort::default()
}

/// Parses KDE `.directory` / `user.kde.fm.viewproperties#1` INI text for `[Dolphin]` SortRole and SortOrder.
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
                    "accesstime" => SortRole::AccessTime,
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
        let ini = "[Dolphin]\nHeaderColumnWidths=519,70\nSortOrder=1\nSortRole=modificationtime\nVersion=4\n";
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
