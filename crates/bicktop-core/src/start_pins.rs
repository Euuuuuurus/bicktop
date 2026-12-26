//! Read-only sync of Windows "Pin to Start" entries exported through
//! `Export-StartLayout`. System layout is never modified.

use std::collections::HashSet;
use std::path::Path;

use serde_json::Value;

use crate::tile_board::{
    Tile, TileBoard, TileGroup, TileSize, TileSourceKind, normalize_target_key, stable_tile_id,
};

pub const START_PINS_GROUP_ID: &str = "start-pins";
pub const START_PINS_GROUP_TITLE: &str = "开始固定项";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartPinnedItem {
    pub stable_id: String,
    pub target: String,
    pub title: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StartPinSyncReport {
    pub added: usize,
    pub existing: usize,
    pub marked_missing: usize,
}

impl StartPinSyncReport {
    #[must_use]
    pub const fn changed(self) -> bool {
        self.added > 0 || self.marked_missing > 0
    }
}

/// Parses `Export-StartLayout` JSON into stable start-pin records. Unknown or
/// malformed entries are skipped individually so one bad entry cannot discard
/// the remaining pinned list.
pub fn parse_start_layout(bytes: &[u8]) -> Result<Vec<StartPinnedItem>, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| format!("开始布局 JSON 无效：{error}"))?;
    let list = value
        .get("pinnedList")
        .and_then(Value::as_array)
        .ok_or_else(|| "开始布局缺少 pinnedList 数组".to_owned())?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for entry in list {
        let Some(object) = entry.as_object() else {
            continue;
        };
        let parsed = if let Some(link) = object.get("desktopAppLink").and_then(Value::as_str) {
            let expanded = expand_windows_environment(link);
            Some((
                normalize_target_key(&expanded),
                expanded,
                Path::new(link)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(str::to_owned),
            ))
        } else if let Some(app_id) = object.get("packagedAppId").and_then(Value::as_str) {
            Some((
                normalize_target_key(app_id),
                format!("shell:AppsFolder\\{app_id}"),
                Some(start_app_title(app_id)),
            ))
        } else if let Some(app_id) = object.get("desktopAppId").and_then(Value::as_str) {
            let target = if app_id.to_ascii_lowercase().starts_with("shell:") {
                app_id.to_owned()
            } else {
                format!("shell:AppsFolder\\{app_id}")
            };
            Some((
                normalize_target_key(&target),
                target,
                Some(start_app_title(app_id)),
            ))
        } else if let Some(secondary) = object.get("secondaryTile") {
            parse_secondary_tile(secondary)
        } else {
            None
        };
        let Some((source_key, target, title)) = parsed else {
            continue;
        };
        if target.trim().is_empty() {
            continue;
        }
        let stable_id = start_pin_stable_id(&source_key);
        if !seen.insert(stable_id.clone()) {
            continue;
        }
        items.push(StartPinnedItem {
            stable_id,
            target,
            title,
        });
    }
    Ok(items)
}

fn parse_secondary_tile(value: &Value) -> Option<(String, String, Option<String>)> {
    if let Some(target) = value.as_str() {
        let target = expand_windows_environment(target);
        let title = Path::new(target.as_str())
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned);
        return Some((normalize_target_key(&target), target, title));
    }
    let object = value.as_object()?;
    for key in ["desktopAppLink", "desktopAppId", "packagedAppId"] {
        if let Some(raw) = object.get(key).and_then(Value::as_str) {
            let target = if key == "desktopAppLink" {
                expand_windows_environment(raw)
            } else if raw.to_ascii_lowercase().starts_with("shell:") {
                raw.to_owned()
            } else {
                format!("shell:AppsFolder\\{raw}")
            };
            return Some((
                normalize_target_key(&target),
                target,
                Some(start_app_title(raw)),
            ));
        }
    }
    None
}

#[must_use]
pub fn start_pin_stable_id(source_key: &str) -> String {
    stable_tile_id(&format!("start-pin:{source_key}"))
}

fn start_app_title(app_id: &str) -> String {
    app_id
        .split('!')
        .next()
        .unwrap_or(app_id)
        .split('_')
        .next()
        .unwrap_or(app_id)
        .to_owned()
}

fn expand_windows_environment(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            output.push_str(&rest[start..]);
            return output;
        };
        let variable = &after[..end];
        if variable.is_empty() {
            output.push_str("%%");
        } else if let Ok(expanded) = std::env::var(variable) {
            output.push_str(&expanded);
        } else {
            output.push('%');
            output.push_str(variable);
            output.push('%');
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// Merges pinned entries into `board`. Existing tiles keep their user-selected
/// group, size, color, and ordering. Missing entries are marked, never deleted.
pub fn sync_start_pinned_tiles(
    board: &mut TileBoard,
    items: &[StartPinnedItem],
) -> StartPinSyncReport {
    if !board
        .groups
        .iter()
        .any(|group| group.id == START_PINS_GROUP_ID)
    {
        board.groups.push(TileGroup {
            id: START_PINS_GROUP_ID.to_owned(),
            title: START_PINS_GROUP_TITLE.to_owned(),
            collapsed: false,
        });
    }
    let system_ids: HashSet<&str> = items.iter().map(|item| item.stable_id.as_str()).collect();
    let mut report = StartPinSyncReport::default();
    for item in items {
        let normalized = normalize_target_key(&item.target);
        let existing = board.tiles.iter().position(|tile| {
            tile.start_pin_id.as_deref() == Some(item.stable_id.as_str())
                || tile.id == item.stable_id
                || normalize_target_key(&tile.target) == normalized
        });
        if let Some(index) = existing {
            let tile = &mut board.tiles[index];
            if tile.start_pin_id.is_none() {
                tile.start_pin_id = Some(item.stable_id.clone());
            }
            tile.start_pin_missing = false;
            report.existing += 1;
        } else {
            let mut tile = Tile::new(
                TileSourceKind::Application,
                item.target.clone(),
                TileSize::Medium,
                START_PINS_GROUP_ID,
            );
            tile.id = item.stable_id.clone();
            tile.title_override = item.title.clone();
            tile.start_pin_id = Some(item.stable_id.clone());
            board.tiles.push(tile);
            report.added += 1;
        }
    }
    for tile in &mut board.tiles {
        let Some(id) = tile.start_pin_id.as_deref() else {
            continue;
        };
        if !system_ids.contains(id) && !tile.start_pin_missing {
            tile.start_pin_missing = true;
            report.marked_missing += 1;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile_board::TileBoard;

    #[test]
    fn parses_real_export_shape_and_deduplicates_stable_ids() {
        let json = br#"{
            "pinnedList": [
                {"desktopAppLink":"C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Tool.lnk"},
                {"desktopAppLink":"C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Tool.lnk"},
                {"packagedAppId":"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"},
                {"desktopAppId":"shell:AppsFolder\\Contoso.App!Main"},
                {"secondaryTile":{"desktopAppLink":"C:\\Tools\\Helper.lnk"}},
                {"unrelated":true}
            ]
        }"#;
        let items = parse_start_layout(json).expect("parse layout");
        assert_eq!(items.len(), 4);
        assert!(items[0].target.ends_with("Tool.lnk"));
        assert_eq!(
            items[1].target,
            "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        );
        assert_eq!(
            items[1].title.as_deref(),
            Some("Microsoft.WindowsCalculator")
        );
        assert_eq!(items[2].target, "shell:AppsFolder\\Contoso.App!Main");
        assert!(items[3].target.ends_with("Helper.lnk"));
        assert!(items.iter().all(|item| item.stable_id.len() >= 16));
    }

    #[test]
    fn parse_rejects_missing_pinned_list() {
        assert!(parse_start_layout(br#"{"version":1}"#).is_err());
        assert!(parse_start_layout(b"not json").is_err());
    }

    #[test]
    fn sync_preserves_user_size_group_and_marks_removed_pins() {
        let mut board = TileBoard::default();
        let first = StartPinnedItem {
            stable_id: start_pin_stable_id("first"),
            target: "shell:AppsFolder\\First.App!Main".to_owned(),
            title: Some("First".to_owned()),
        };
        let second = StartPinnedItem {
            stable_id: start_pin_stable_id("second"),
            target: "shell:AppsFolder\\Second.App!Main".to_owned(),
            title: Some("Second".to_owned()),
        };
        let mut existing = Tile::new(
            TileSourceKind::Application,
            first.target.clone(),
            TileSize::Large,
            "custom",
        );
        board.groups.push(TileGroup {
            id: "custom".to_owned(),
            title: "我的分组".to_owned(),
            collapsed: false,
        });
        existing.group = "custom".to_owned();
        existing.size = TileSize::Large;
        board.tiles.push(existing);

        let report = sync_start_pinned_tiles(&mut board, &[first.clone(), second.clone()]);
        assert_eq!(report.added, 1);
        assert_eq!(report.existing, 1);
        assert_eq!(board.tiles.len(), 2);
        assert_eq!(board.tiles[0].group, "custom");
        assert_eq!(board.tiles[0].size, TileSize::Large);
        assert_eq!(
            board.tiles[0].start_pin_id.as_deref(),
            Some(first.stable_id.as_str())
        );
        assert_eq!(board.tiles[1].group, START_PINS_GROUP_ID);
        assert_eq!(
            board
                .groups
                .iter()
                .find(|group| group.id == START_PINS_GROUP_ID)
                .unwrap()
                .title,
            START_PINS_GROUP_TITLE
        );

        let report = sync_start_pinned_tiles(&mut board, std::slice::from_ref(&second));
        assert_eq!(report.marked_missing, 1);
        assert_eq!(board.tiles.len(), 2);
        assert!(board.tiles[0].start_pin_missing);
        assert!(board.tiles[0].display_title().contains("已取消固定"));

        let report = sync_start_pinned_tiles(&mut board, &[first, second]);
        assert_eq!(report.added, 0);
        assert_eq!(report.marked_missing, 0);
        assert!(!board.tiles[0].start_pin_missing);
    }
}
