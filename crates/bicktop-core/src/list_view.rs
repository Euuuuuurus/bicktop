//! Win10 application-list grouping, sorting, and multi-column geometry.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::collation::list_group_for_text;
use crate::tile_board::{GridRect, Tile, TileBoard, TileSourceKind};
use crate::tile_style::{NAV_LIST_COLUMN_WIDTH_DIP, NAV_LIST_GROUP_HEADER_DIP, NAV_LIST_ROW_DIP};
use crate::tiles::natural_name_cmp;

pub const LIST_SORT_MODES: [ListSortMode; 4] = [
    ListSortMode::Type,
    ListSortMode::NameInitial,
    ListSortMode::ModifiedTime,
    ListSortMode::RecentUse,
];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ListSortMode {
    Type,
    #[default]
    NameInitial,
    ModifiedTime,
    RecentUse,
}

impl ListSortMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Type => "类型",
            Self::NameInitial => "名称首字母",
            Self::ModifiedTime => "修改时间",
            Self::RecentUse => "最近使用",
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::NameInitial => "name_initial",
            Self::ModifiedTime => "modified_time",
            Self::RecentUse => "recent_use",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListCategory {
    Application,
    Folder,
    Document,
    Image,
    Media,
    Archive,
    Code,
    Other,
}

impl ListCategory {
    pub const ALL: [Self; 8] = [
        Self::Application,
        Self::Folder,
        Self::Document,
        Self::Image,
        Self::Media,
        Self::Archive,
        Self::Code,
        Self::Other,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Application => "应用",
            Self::Folder => "文件夹",
            Self::Document => "文档",
            Self::Image => "图片",
            Self::Media => "视频与音频",
            Self::Archive => "压缩包",
            Self::Code => "代码",
            Self::Other => "其他",
        }
    }

    #[must_use]
    pub const fn order(self) -> usize {
        match self {
            Self::Application => 0,
            Self::Folder => 1,
            Self::Document => 2,
            Self::Image => 3,
            Self::Media => 4,
            Self::Archive => 5,
            Self::Code => 6,
            Self::Other => 7,
        }
    }

    #[must_use]
    pub fn for_tile(tile: &Tile) -> Self {
        match tile.kind {
            TileSourceKind::Application => return Self::Application,
            TileSourceKind::Folder | TileSourceKind::TileFolder => return Self::Folder,
            TileSourceKind::File => {}
        }
        let extension = Path::new(&tile.target)
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some(
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "tif" | "tiff",
            ) => Self::Image,
            Some(
                "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "wma" | "mp4" | "mkv" | "avi"
                | "mov" | "wmv" | "webm" | "m4v",
            ) => Self::Media,
            Some("zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "cab" | "iso") => {
                Self::Archive
            }
            Some(
                "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "go" | "py" | "js" | "ts" | "tsx" | "jsx"
                | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "md" | "zig" | "psm1"
                | "java" | "kt" | "swift" | "sh" | "bat" | "cmd",
            ) => Self::Code,
            Some(
                "txt" | "rtf" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
                | "log" | "epub",
            ) => Self::Document,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeBucket {
    Today,
    ThisWeek,
    ThisMonth,
    Older,
}

impl TimeBucket {
    pub const ALL: [Self; 4] = [Self::Today, Self::ThisWeek, Self::ThisMonth, Self::Older];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Today => "今天",
            Self::ThisWeek => "本周",
            Self::ThisMonth => "本月",
            Self::Older => "更早",
        }
    }

    #[must_use]
    pub const fn order(self) -> usize {
        match self {
            Self::Today => 0,
            Self::ThisWeek => 1,
            Self::ThisMonth => 2,
            Self::Older => 3,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledAppEntry {
    pub title: String,
    pub target: String,
    pub modified_ms: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListViewEntry {
    pub tile_index: usize,
    pub title: String,
    pub category: ListCategory,
    pub pinned: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListViewGroup {
    pub key: String,
    pub label: String,
    pub entries: Vec<ListViewEntry>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ListViewModel {
    pub sort_mode: ListSortMode,
    pub descending: bool,
    pub groups: Vec<ListViewGroup>,
}

impl ListViewModel {
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.groups.iter().map(|group| group.entries.len()).sum()
    }

    #[must_use]
    pub fn selected_entry(&self, index: Option<usize>) -> Option<(usize, usize)> {
        let mut selected = index?;
        for (group_index, group) in self.groups.iter().enumerate() {
            if selected < group.entries.len() {
                return Some((group_index, selected));
            }
            selected -= group.entries.len();
        }
        None
    }

    /// Alphabet index grid for NameInitial order. Empty groups are disabled.
    #[must_use]
    pub fn letter_index(&self) -> Vec<LetterIndexItem> {
        let mut result = Vec::with_capacity(27);
        for letter in ('A'..='Z').chain(std::iter::once('#')) {
            let group_index = self
                .groups
                .iter()
                .position(|group| group.key == letter.to_string());
            result.push(LetterIndexItem {
                label: letter,
                group_index,
            });
        }
        result
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LetterIndexItem {
    pub label: char,
    pub group_index: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListEntryLayout {
    pub tile_index: usize,
    pub rect: GridRect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListGroupLayout {
    pub group_index: usize,
    pub column: u16,
    pub header: GridRect,
    pub entries: Vec<ListEntryLayout>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListViewLayout {
    pub columns: u16,
    pub column_width_dip: f32,
    pub groups: Vec<ListGroupLayout>,
    pub content_height_dip: f32,
}

impl ListViewLayout {
    #[must_use]
    pub fn header_at(&self, x_dip: f32, y_dip: f32, scroll_dip: f32) -> Option<usize> {
        let y = y_dip + scroll_dip;
        self.groups
            .iter()
            .find(|layout| contains(layout.header, x_dip, y))
            .map(|layout| layout.group_index)
    }

    #[must_use]
    pub fn entry_at(&self, x_dip: f32, y_dip: f32, scroll_dip: f32) -> Option<usize> {
        let y = y_dip + scroll_dip;
        self.groups
            .iter()
            .flat_map(|group| group.entries.iter())
            .find(|entry| contains(entry.rect, x_dip, y))
            .map(|entry| entry.tile_index)
    }
}

fn contains(rect: GridRect, x: f32, y: f32) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

fn day_number(unix_ms: u64) -> i64 {
    (unix_ms / 86_400_000) as i64
}

/// Group a timestamp into Win10 list buckets relative to `now_unix_ms`.
#[must_use]
pub fn time_bucket(timestamp_unix_ms: Option<u64>, now_unix_ms: u64) -> TimeBucket {
    let Some(timestamp) = timestamp_unix_ms else {
        return TimeBucket::Older;
    };
    let day = day_number(timestamp);
    let now_day = day_number(now_unix_ms);
    if day >= now_day {
        return TimeBucket::Today;
    }
    // 1970-01-01 was Thursday; shift so Monday is weekday zero.
    let week_start = now_day - (now_day + 3).rem_euclid(7);
    if day >= week_start {
        return TimeBucket::ThisWeek;
    }
    let (now_year, now_month, _) = civil_from_days(now_day);
    let (year, month, _) = civil_from_days(day);
    if year == now_year && month == now_month {
        TimeBucket::ThisMonth
    } else {
        TimeBucket::Older
    }
}

fn modified_time_for_tile(tile: &Tile) -> Option<u64> {
    let modified = fs::metadata(tile.target.trim()).ok()?.modified().ok()?;
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
}

/// Build the grouped list, reading local file modification times as needed.
#[must_use]
pub fn build_list_view(
    board: &TileBoard,
    mode: ListSortMode,
    descending: bool,
    now_unix_ms: u64,
) -> ListViewModel {
    build_list_view_with_installed_apps(board, &[], mode, descending, now_unix_ms)
}

/// Build the grouped list combining pinned tiles with all unpinned installed
/// Windows & Microsoft Store apps (`tile_index >= board.tiles.len()`).
#[must_use]
pub fn build_list_view_with_installed_apps(
    board: &TileBoard,
    installed_apps: &[InstalledAppEntry],
    mode: ListSortMode,
    descending: bool,
    now_unix_ms: u64,
) -> ListViewModel {
    let modified = board
        .tiles
        .iter()
        .map(modified_time_for_tile)
        .collect::<Vec<_>>();
    build_list_view_with_times_and_apps(
        board,
        installed_apps,
        mode,
        descending,
        now_unix_ms,
        &modified,
    )
}

/// Deterministic variant used by unit tests and PNG scenarios.
#[must_use]
pub fn build_list_view_with_times(
    board: &TileBoard,
    mode: ListSortMode,
    descending: bool,
    now_unix_ms: u64,
    modified_unix_ms: &[Option<u64>],
) -> ListViewModel {
    build_list_view_with_times_and_apps(board, &[], mode, descending, now_unix_ms, modified_unix_ms)
}

fn build_list_view_with_times_and_apps(
    board: &TileBoard,
    installed_apps: &[InstalledAppEntry],
    mode: ListSortMode,
    descending: bool,
    now_unix_ms: u64,
    modified_unix_ms: &[Option<u64>],
) -> ListViewModel {
    let mut buckets: Vec<(String, String, Vec<ListViewEntry>)> = Vec::new();
    let group_keys: Vec<(String, String)> = match mode {
        ListSortMode::Type => ListCategory::ALL
            .iter()
            .map(|category| (category.order().to_string(), category.label().to_owned()))
            .collect(),
        ListSortMode::NameInitial => ('A'..='Z')
            .map(|letter| (letter.to_string(), letter.to_string()))
            .chain(std::iter::once(("#".to_owned(), "#".to_owned())))
            .collect(),
        ListSortMode::ModifiedTime | ListSortMode::RecentUse => TimeBucket::ALL
            .iter()
            .map(|bucket| (bucket.order().to_string(), bucket.label().to_owned()))
            .collect(),
    };
    buckets.extend(
        group_keys
            .into_iter()
            .map(|(key, label)| (key, label, Vec::new())),
    );

    let mut seen_targets = std::collections::HashSet::with_capacity(board.tiles.len());
    let mut seen_titles = std::collections::HashSet::with_capacity(board.tiles.len());
    for (index, tile) in board.tiles.iter().enumerate() {
        let title = tile.display_title();
        seen_targets.insert(crate::normalize_target_key(&tile.target));
        seen_titles.insert(title.trim().to_ascii_lowercase());
        let entry = ListViewEntry {
            tile_index: index,
            title: title.clone(),
            category: ListCategory::for_tile(tile),
            pinned: true,
        };
        let (key, label) = match mode {
            ListSortMode::Type => (
                entry.category.order().to_string(),
                entry.category.label().to_owned(),
            ),
            ListSortMode::NameInitial => {
                let group = list_group_for_text(&title);
                (group.clone(), group)
            }
            ListSortMode::ModifiedTime => {
                let bucket =
                    time_bucket(modified_unix_ms.get(index).copied().flatten(), now_unix_ms);
                (bucket.order().to_string(), bucket.label().to_owned())
            }
            ListSortMode::RecentUse => {
                let bucket = time_bucket(tile.last_opened_unix_ms, now_unix_ms);
                (bucket.order().to_string(), bucket.label().to_owned())
            }
        };
        if let Some((_, stored_label, entries)) = buckets
            .iter_mut()
            .find(|(candidate_key, _, _)| *candidate_key == key)
        {
            if stored_label.is_empty() {
                *stored_label = label;
            }
            entries.push(entry);
        }
    }

    let base_idx = board.tiles.len();
    for (app_idx, app) in installed_apps.iter().enumerate() {
        let trimmed_title = app.title.trim();
        let trimmed_target = app.target.trim();
        if trimmed_title.is_empty() || trimmed_target.is_empty() {
            continue;
        }
        let target_key = crate::normalize_target_key(trimmed_target);
        let title_key = trimmed_title.to_ascii_lowercase();
        if seen_targets.contains(&target_key) || seen_titles.contains(&title_key) {
            continue;
        }
        seen_targets.insert(target_key);
        seen_titles.insert(title_key);
        let entry = ListViewEntry {
            tile_index: base_idx + app_idx,
            title: trimmed_title.to_owned(),
            category: ListCategory::Application,
            pinned: false,
        };
        let (key, label) = match mode {
            ListSortMode::Type => (
                entry.category.order().to_string(),
                entry.category.label().to_owned(),
            ),
            ListSortMode::NameInitial => {
                let group = list_group_for_text(trimmed_title);
                (group.clone(), group)
            }
            ListSortMode::ModifiedTime => {
                let ts = (app.modified_ms > 0).then_some(app.modified_ms);
                let bucket = time_bucket(ts, now_unix_ms);
                (bucket.order().to_string(), bucket.label().to_owned())
            }
            ListSortMode::RecentUse => {
                let bucket = time_bucket(None, now_unix_ms);
                (bucket.order().to_string(), bucket.label().to_owned())
            }
        };
        if let Some((_, stored_label, entries)) = buckets
            .iter_mut()
            .find(|(candidate_key, _, _)| *candidate_key == key)
        {
            if stored_label.is_empty() {
                *stored_label = label;
            }
            entries.push(entry);
        }
    }

    buckets.retain(|(_, _, entries)| !entries.is_empty());
    for (_, _, entries) in &mut buckets {
        entries.sort_by(|left, right| {
            let ordering = natural_name_cmp(&left.title, &right.title)
                .then_with(|| left.tile_index.cmp(&right.tile_index));
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
    }

    if mode == ListSortMode::NameInitial {
        let hash = buckets
            .iter()
            .position(|(key, _, _)| key == "#")
            .map(|index| buckets.remove(index));
        if let Some(item) = hash {
            buckets.insert(0, item);
        }
    }

    ListViewModel {
        sort_mode: mode,
        descending,
        groups: buckets
            .into_iter()
            .map(|(key, label, entries)| ListViewGroup {
                key,
                label,
                entries,
            })
            .collect(),
    }
}

/// Lay groups into as many 280 DIP columns as the canvas supports.
#[must_use]
pub fn layout_list_view(model: &ListViewModel, canvas_width_dip: f32) -> ListViewLayout {
    let canvas_width = canvas_width_dip.max(NAV_LIST_COLUMN_WIDTH_DIP);
    let columns = ((canvas_width / NAV_LIST_COLUMN_WIDTH_DIP).floor() as u16).max(1);
    let mut column_heights = vec![0.0_f32; usize::from(columns)];
    let mut layouts = Vec::with_capacity(model.groups.len());

    for (group_index, group) in model.groups.iter().enumerate() {
        let column = column_heights
            .iter()
            .enumerate()
            .min_by(|(left_index, left), (right_index, right)| {
                left.partial_cmp(right)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left_index.cmp(right_index))
            })
            .map(|(index, _)| index)
            .unwrap_or(0);
        let x = column as f32 * NAV_LIST_COLUMN_WIDTH_DIP;
        let y = column_heights[column];
        let header = GridRect {
            x,
            y,
            width: NAV_LIST_COLUMN_WIDTH_DIP,
            height: NAV_LIST_GROUP_HEADER_DIP,
        };
        let entries = group
            .entries
            .iter()
            .enumerate()
            .map(|(row, entry)| ListEntryLayout {
                tile_index: entry.tile_index,
                rect: GridRect {
                    x,
                    y: y + NAV_LIST_GROUP_HEADER_DIP + row as f32 * NAV_LIST_ROW_DIP,
                    width: NAV_LIST_COLUMN_WIDTH_DIP,
                    height: NAV_LIST_ROW_DIP,
                },
            })
            .collect::<Vec<_>>();
        let height = NAV_LIST_GROUP_HEADER_DIP + group.entries.len() as f32 * NAV_LIST_ROW_DIP;
        column_heights[column] += height;
        layouts.push(ListGroupLayout {
            group_index,
            column: column as u16,
            header,
            entries,
        });
    }

    ListViewLayout {
        columns,
        column_width_dip: NAV_LIST_COLUMN_WIDTH_DIP,
        groups: layouts,
        content_height_dip: column_heights.into_iter().fold(0.0_f32, f32::max),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile_board::TileSize;

    fn tile(kind: TileSourceKind, target: &str, title: &str) -> Tile {
        let mut tile = Tile::new(kind, target, TileSize::Medium, "desktop");
        tile.title_override = Some(title.to_owned());
        tile
    }

    fn sample_board() -> TileBoard {
        TileBoard {
            tiles: vec![
                tile(TileSourceKind::Application, r"C:\apps\zeta.exe", "Zeta"),
                tile(TileSourceKind::Folder, r"C:\Projects", "微信"),
                tile(TileSourceKind::File, r"C:\Docs\report.pdf", "Report"),
                tile(TileSourceKind::File, r"C:\Media\movie.mp4", "Movie"),
                tile(TileSourceKind::File, r"C:\Media\song.mp3", "Song"),
                tile(TileSourceKind::File, r"C:\Code\main.rs", "Main"),
                tile(TileSourceKind::File, r"C:\Other\7-Zip.zip", "7-Zip"),
                tile(TileSourceKind::File, r"C:\Other\mystery.bin", "Mystery"),
            ],
            ..TileBoard::default()
        }
    }

    #[test]
    fn type_sort_uses_fixed_eight_category_order() {
        let model = build_list_view_with_times(
            &sample_board(),
            ListSortMode::Type,
            false,
            1_800_000_000_000,
            &[],
        );
        let labels = model
            .groups
            .iter()
            .map(|group| group.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            vec![
                "应用",
                "文件夹",
                "文档",
                "图片",
                "视频与音频",
                "压缩包",
                "代码",
                "其他"
            ]
            .into_iter()
            .filter(|label| *label != "图片")
            .collect::<Vec<_>>()
        );
        let media = model
            .groups
            .iter()
            .find(|group| group.label == "视频与音频")
            .unwrap();
        assert_eq!(
            media
                .entries
                .iter()
                .map(|entry| entry.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Movie", "Song"]
        );
    }

    #[test]
    fn name_initial_groups_chinese_by_pinyin_and_numbers_as_hash() {
        let model = build_list_view_with_times(
            &sample_board(),
            ListSortMode::NameInitial,
            false,
            1_800_000_000_000,
            &[],
        );
        let labels = model
            .groups
            .iter()
            .map(|group| group.label.as_str())
            .collect::<Vec<_>>();
        assert!(labels.contains(&"W"));
        assert!(labels.contains(&"Z"));
        assert!(labels.contains(&"#"));
        let chinese = model
            .groups
            .iter()
            .find(|group| group.label == "W")
            .unwrap();
        assert_eq!(chinese.entries[0].title, "微信");
        let symbols = model
            .groups
            .iter()
            .find(|group| group.label == "#")
            .unwrap();
        assert_eq!(symbols.entries[0].title, "7-Zip");
    }

    #[test]
    fn modified_time_groups_today_week_month_older() {
        let now = 1_800_000_000_000_u64;
        let now_day = day_number(now);
        let week_start = now_day - (now_day + 3).rem_euclid(7);
        let times = vec![
            Some(now - 60_000),
            Some((week_start.saturating_sub(1).max(0) as u64) * 86_400_000),
            Some((week_start.saturating_sub(10).max(0) as u64) * 86_400_000),
            None,
        ];
        let board = TileBoard {
            tiles: vec![
                tile(TileSourceKind::File, r"C:\a.txt", "A"),
                tile(TileSourceKind::File, r"C:\b.txt", "B"),
                tile(TileSourceKind::File, r"C:\c.txt", "C"),
                tile(TileSourceKind::File, r"C:\d.txt", "D"),
            ],
            ..TileBoard::default()
        };
        let model =
            build_list_view_with_times(&board, ListSortMode::ModifiedTime, false, now, &times);
        assert!(model.groups.iter().any(|group| group.label == "今天"));
        assert!(model.groups.iter().any(|group| group.label == "更早"));
        let older = model
            .groups
            .iter()
            .find(|group| group.label == "更早")
            .unwrap();
        assert!(older.entries.iter().any(|entry| entry.title == "D"));
    }

    #[test]
    fn recent_use_groups_local_timestamps_and_missing_records_are_older() {
        let now = 1_800_000_000_000_u64;
        let mut board = sample_board();
        board.tiles[0].last_opened_unix_ms = Some(now - 1_000);
        board.tiles[1].last_opened_unix_ms = Some(now - 86_400_000 * 2);
        let model = build_list_view(&board, ListSortMode::RecentUse, false, now);
        assert_eq!(model.groups[0].label, "今天");
        assert!(model.groups.iter().any(|group| group.label == "更早"));
    }

    #[test]
    fn descending_only_reverses_entries_inside_each_group() {
        let board = TileBoard {
            tiles: vec![
                tile(TileSourceKind::File, r"C:\b.txt", "Beta"),
                tile(TileSourceKind::File, r"C:\a.txt", "Alpha"),
            ],
            ..TileBoard::default()
        };
        let ascending = build_list_view_with_times(&board, ListSortMode::Type, false, 1, &[]);
        let descending = build_list_view_with_times(&board, ListSortMode::Type, true, 1, &[]);
        assert_eq!(ascending.groups[0].label, descending.groups[0].label);
        assert_eq!(ascending.groups[0].entries[0].title, "Alpha");
        assert_eq!(descending.groups[0].entries[0].title, "Beta");
    }

    #[test]
    fn layout_uses_multiple_columns_and_letter_index_disables_empty_letters() {
        let model = build_list_view_with_times(
            &sample_board(),
            ListSortMode::NameInitial,
            false,
            1_800_000_000_000,
            &[],
        );
        let layout = layout_list_view(&model, 900.0);
        assert_eq!(layout.columns, 3);
        assert_eq!(layout.column_width_dip, 280.0);
        let index = model.letter_index();
        assert_eq!(index.len(), 27);
        assert!(
            index
                .iter()
                .any(|item| item.label == 'W' && item.group_index.is_some())
        );
        assert!(
            index
                .iter()
                .any(|item| item.label == 'A' && item.group_index.is_none())
        );
        assert_eq!(index.last().map(|item| item.label), Some('#'));
    }

    #[test]
    fn installed_apps_merge_and_deduplicate_against_pinned_tiles() {
        let board = sample_board();
        let apps = vec![
            InstalledAppEntry {
                title: "Codex".to_owned(),
                target: "shell:AppsFolder\\OpenAI.Codex_123!App".to_owned(),
                modified_ms: 0,
            },
            // Duplicate by title of an existing pinned tile in sample_board
            InstalledAppEntry {
                title: board.tiles[0].display_title(),
                target: "shell:AppsFolder\\Dup.App!App".to_owned(),
                modified_ms: 0,
            },
        ];
        let model = build_list_view_with_installed_apps(
            &board,
            &apps,
            ListSortMode::NameInitial,
            false,
            1_800_000_000_000,
        );
        let codex = model
            .groups
            .iter()
            .flat_map(|g| g.entries.iter())
            .find(|e| e.title == "Codex")
            .expect("Codex should appear in list view");
        assert!(!codex.pinned);
        assert_eq!(codex.tile_index, board.tiles.len());
        assert_eq!(model.entry_count(), board.tiles.len() + 1);
    }
}
