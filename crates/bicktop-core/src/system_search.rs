//! Full system-level search model, ranking, actions, and history persistence.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::collation::search_initials;
use crate::search::evaluate_expression;
use crate::system_settings_catalog::SYSTEM_SETTINGS_CATALOG;
use crate::tile_board::{TileBoard, TileSourceKind};

pub const SEARCH_HISTORY_LIMIT: usize = 25;
pub const SYS_SEARCH_GROUP_LIMIT: usize = 6;
pub const SYS_SEARCH_CATEGORY_LIMIT: usize = 30;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum SysSearchCategory {
    #[default]
    All,
    Apps,
    Documents,
    Web,
    Settings,
    Folders,
    Photos,
}

impl SysSearchCategory {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Apps,
        Self::Documents,
        Self::Web,
        Self::Settings,
        Self::Folders,
        Self::Photos,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Apps => "应用",
            Self::Documents => "文档",
            Self::Web => "Web",
            Self::Settings => "设置",
            Self::Folders => "文件夹",
            Self::Photos => "照片",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SysSearchKind {
    DesktopApp,
    UwpApp,
    SystemSetting,
    BicktopSetting,
    Document,
    Folder,
    Photo,
    WebSearch,
    StoreSearch,
    Calculator,
}

impl SysSearchKind {
    #[must_use]
    pub const fn type_label(self) -> &'static str {
        match self {
            Self::DesktopApp | Self::UwpApp => "应用",
            Self::SystemSetting => "系统设置",
            Self::BicktopSetting => "Bicktop 设置",
            Self::Document => "文档",
            Self::Folder => "文件夹",
            Self::Photo => "照片",
            Self::WebSearch => "Web 搜索",
            Self::StoreSearch => "Microsoft Store",
            Self::Calculator => "计算器",
        }
    }

    #[must_use]
    pub const fn category(self) -> SysSearchCategory {
        match self {
            Self::DesktopApp | Self::UwpApp | Self::StoreSearch => SysSearchCategory::Apps,
            Self::SystemSetting | Self::BicktopSetting => SysSearchCategory::Settings,
            Self::Document | Self::Calculator => SysSearchCategory::Documents,
            Self::Folder => SysSearchCategory::Folders,
            Self::Photo => SysSearchCategory::Photos,
            Self::WebSearch => SysSearchCategory::Web,
        }
    }

    #[must_use]
    pub const fn group_order(self) -> u8 {
        match self {
            Self::Calculator => 0,
            Self::DesktopApp | Self::UwpApp => 1,
            Self::SystemSetting | Self::BicktopSetting => 2,
            Self::Document => 3,
            Self::Folder => 4,
            Self::Photo => 5,
            Self::WebSearch => 6,
            Self::StoreSearch => 7,
        }
    }

    #[must_use]
    pub const fn group_label(self) -> &'static str {
        match self {
            Self::Calculator => "计算",
            Self::DesktopApp | Self::UwpApp => "应用",
            Self::SystemSetting | Self::BicktopSetting => "设置",
            Self::Document => "文档",
            Self::Folder => "文件夹",
            Self::Photo => "照片",
            Self::WebSearch => "Web 搜索",
            Self::StoreSearch => "Microsoft Store",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SysSearchAction {
    Open,
    RunAsAdmin,
    OpenFileLocation,
    PinToStart,
    UnpinFromStart,
    PinToTaskbar,
    AppSettings,
    RateAndReview,
    Share,
    CopyPath,
    Uninstall,
}

impl SysSearchAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "打开",
            Self::RunAsAdmin => "以管理员身份运行",
            Self::OpenFileLocation => "打开文件位置",
            Self::PinToStart => "固定到“开始”屏幕",
            Self::UnpinFromStart => "从“开始”屏幕取消固定",
            Self::PinToTaskbar => "固定到任务栏",
            Self::AppSettings => "应用设置",
            Self::RateAndReview => "打分并评价",
            Self::Share => "共享",
            Self::CopyPath => "复制路径",
            Self::Uninstall => "卸载",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SysSearchItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub target: String,
    pub kind: SysSearchKind,
    #[serde(default)]
    pub keywords: String,
    #[serde(default)]
    pub package_family: Option<String>,
    #[serde(default)]
    pub file_location: Option<String>,
    #[serde(default)]
    pub modified_ms: u64,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

impl SysSearchItem {
    #[must_use]
    pub fn is_runnable_file(&self) -> bool {
        let lower = self.target.to_lowercase();
        lower.ends_with(".exe")
            || lower.ends_with(".msi")
            || lower.ends_with(".bat")
            || lower.ends_with(".cmd")
            || lower.ends_with(".ps1")
            || lower.ends_with(".lnk")
    }
}

#[must_use]
pub fn available_actions(item: &SysSearchItem, is_pinned: bool) -> Vec<SysSearchAction> {
    let pin = if is_pinned {
        SysSearchAction::UnpinFromStart
    } else {
        SysSearchAction::PinToStart
    };
    match item.kind {
        SysSearchKind::DesktopApp => vec![
            SysSearchAction::Open,
            SysSearchAction::RunAsAdmin,
            SysSearchAction::OpenFileLocation,
            pin,
            SysSearchAction::PinToTaskbar,
            SysSearchAction::Uninstall,
        ],
        SysSearchKind::UwpApp => {
            let mut list = vec![
                SysSearchAction::Open,
                SysSearchAction::RunAsAdmin,
                pin,
                SysSearchAction::PinToTaskbar,
                SysSearchAction::AppSettings,
            ];
            if item.package_family.is_some() {
                list.push(SysSearchAction::RateAndReview);
            }
            list.push(SysSearchAction::Share);
            list.push(SysSearchAction::Uninstall);
            list
        }
        SysSearchKind::Document | SysSearchKind::Photo => {
            let mut list = vec![SysSearchAction::Open, SysSearchAction::OpenFileLocation];
            if item.is_runnable_file() {
                list.push(SysSearchAction::RunAsAdmin);
            }
            list.push(pin);
            list.push(SysSearchAction::CopyPath);
            list
        }
        SysSearchKind::Folder => vec![
            SysSearchAction::Open,
            SysSearchAction::OpenFileLocation,
            pin,
            SysSearchAction::CopyPath,
        ],
        SysSearchKind::SystemSetting
        | SysSearchKind::BicktopSetting
        | SysSearchKind::WebSearch
        | SysSearchKind::StoreSearch => vec![SysSearchAction::Open, SysSearchAction::CopyPath],
        SysSearchKind::Calculator => vec![SysSearchAction::CopyPath],
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecentSearchEntry {
    pub item: SysSearchItem,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecentSearchHistory {
    pub entries: Vec<RecentSearchEntry>,
}

impl RecentSearchHistory {
    #[must_use]
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn record(&mut self, item: SysSearchItem, now_ms: u64) {
        self.entries.retain(|e| e.item.id != item.id);
        self.entries.insert(
            0,
            RecentSearchEntry {
                item,
                timestamp_ms: now_ms,
            },
        );
        self.entries.truncate(SEARCH_HISTORY_LIMIT);
    }

    pub fn remove_id(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.item.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[must_use]
pub fn format_relative_time_zh(entry_ms: u64, now_ms: u64) -> String {
    if entry_ms == 0 || now_ms <= entry_ms {
        return "刚刚".to_owned();
    }
    let diff_secs = (now_ms - entry_ms) / 1000;
    if diff_secs < 60 {
        "刚刚".to_owned()
    } else if diff_secs < 3600 {
        format!("{} 分钟前", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("{} 小时前", diff_secs / 3600)
    } else if diff_secs < 86_400 * 30 {
        format!("{} 天前", diff_secs / 86_400)
    } else if diff_secs < 86_400 * 365 {
        format!("{} 个月前", (diff_secs / (86_400 * 30)).max(1))
    } else {
        format!("{} 年前", (diff_secs / (86_400 * 365)).max(1))
    }
}

#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SysSearchGroup {
    pub label: &'static str,
    pub order: u8,
    pub items: Vec<SysSearchItem>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SysSearchResults {
    pub query: String,
    pub category: SysSearchCategory,
    pub calc_result: Option<String>,
    pub best_match: Option<SysSearchItem>,
    pub groups: Vec<SysSearchGroup>,
    pub recent: Vec<RecentSearchEntry>,
}

impl SysSearchResults {
    #[must_use]
    pub fn has_query(&self) -> bool {
        !self.query.trim().is_empty()
    }

    #[must_use]
    pub fn flattened_items(&self) -> Vec<&SysSearchItem> {
        if !self.has_query() {
            return self.recent.iter().map(|r| &r.item).collect();
        }
        let mut out = Vec::new();
        let best_id = self.best_match.as_ref().map(|b| b.id.as_str());
        if let Some(best) = &self.best_match {
            out.push(best);
        }
        for group in &self.groups {
            for item in &group.items {
                if Some(item.id.as_str()) != best_id {
                    out.push(item);
                }
            }
        }
        out
    }

    #[must_use]
    pub fn item_at(&self, index: Option<usize>) -> Option<&SysSearchItem> {
        index.and_then(|i| self.flattened_items().into_iter().nth(i))
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.flattened_items().len()
    }
}

fn match_score(item: &SysSearchItem, query_lower: &str, query_compact: &str) -> Option<u16> {
    let title_lower = item.title.to_lowercase();
    let title_compact: String = title_lower.chars().filter(|c| !c.is_whitespace()).collect();
    let initials = search_initials(&item.title);
    let kw_lower = item.keywords.to_lowercase();

    let base = if title_lower == query_lower || title_compact == query_compact {
        0
    } else if initials == query_compact && !initials.is_empty() {
        10
    } else if title_lower.starts_with(query_lower) || title_compact.starts_with(query_compact) {
        20
    } else if initials.starts_with(query_compact) && !initials.is_empty() {
        30
    } else if title_lower.contains(query_lower) || title_compact.contains(query_compact) {
        45
    } else if initials.contains(query_compact) && !initials.is_empty() {
        60
    } else if !kw_lower.is_empty() && kw_lower.contains(query_lower) {
        70
    } else {
        return None;
    };

    let kind_bias = match item.kind {
        SysSearchKind::DesktopApp | SysSearchKind::UwpApp => 0,
        SysSearchKind::SystemSetting | SysSearchKind::BicktopSetting => 4,
        SysSearchKind::Document => 8,
        SysSearchKind::Folder => 10,
        SysSearchKind::Photo => 12,
        _ => 15,
    };
    Some(base + kind_bias)
}

#[must_use]
pub fn builtin_settings_items() -> Vec<SysSearchItem> {
    SYSTEM_SETTINGS_CATALOG
        .iter()
        .map(|entry| SysSearchItem {
            id: entry.id.to_owned(),
            title: entry.title.to_owned(),
            subtitle: entry.subtitle.to_owned(),
            target: entry.target.to_owned(),
            kind: SysSearchKind::SystemSetting,
            keywords: entry.keywords.to_owned(),
            package_family: None,
            file_location: None,
            modified_ms: 0,
            size_bytes: None,
        })
        .collect()
}

#[must_use]
pub fn query_system_search(
    catalog: &[SysSearchItem],
    board: &TileBoard,
    history: &RecentSearchHistory,
    query: &str,
    category: SysSearchCategory,
    now_ms: u64,
) -> SysSearchResults {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let mut recent = history.entries.clone();
        if recent.is_empty() {
            let mut opened: Vec<_> = board
                .tiles
                .iter()
                .filter(|t| t.last_opened_unix_ms.is_some_and(|ts| ts > 0))
                .collect();
            opened.sort_by_key(|a| std::cmp::Reverse(a.last_opened_unix_ms));
            for tile in opened.into_iter().take(12) {
                let kind = match tile.kind {
                    TileSourceKind::Application => SysSearchKind::DesktopApp,
                    TileSourceKind::Folder | TileSourceKind::TileFolder => SysSearchKind::Folder,
                    TileSourceKind::File => SysSearchKind::Document,
                };
                recent.push(RecentSearchEntry {
                    item: SysSearchItem {
                        id: format!("tile:{}", tile.id),
                        title: tile.display_title(),
                        subtitle: kind.type_label().to_owned(),
                        target: tile.target.clone(),
                        kind,
                        keywords: String::new(),
                        package_family: None,
                        file_location: Some(tile.target.clone()),
                        modified_ms: 0,
                        size_bytes: None,
                    },
                    timestamp_ms: tile.last_opened_unix_ms.unwrap_or(0),
                });
            }
        }
        let _ = now_ms;
        return SysSearchResults {
            query: String::new(),
            category,
            recent,
            ..SysSearchResults::default()
        };
    }

    let query_lower = trimmed.to_lowercase();
    let query_compact: String = query_lower.chars().filter(|c| !c.is_whitespace()).collect();
    let calc_result = evaluate_expression(trimmed);

    let mut seen_targets = HashSet::new();
    let mut scored: Vec<(u16, SysSearchItem)> = Vec::new();
    let recency_ids: HashSet<&str> = history.entries.iter().map(|e| e.item.id.as_str()).collect();

    // Match indexed system catalog + static Windows settings.
    for item in catalog {
        if category != SysSearchCategory::All && item.kind.category() != category {
            continue;
        }
        if let Some(mut score) = match_score(item, &query_lower, &query_compact) {
            if recency_ids.contains(item.id.as_str()) {
                score = score.saturating_sub(8);
            }
            if seen_targets.insert(item.target.to_lowercase()) {
                scored.push((score, item.clone()));
            }
        }
    }

    // Always include pinned Bicktop tiles if not already present.
    for tile in &board.tiles {
        let kind = match tile.kind {
            TileSourceKind::Application => {
                if tile.target.to_lowercase().starts_with("shell:") {
                    SysSearchKind::UwpApp
                } else {
                    SysSearchKind::DesktopApp
                }
            }
            TileSourceKind::Folder | TileSourceKind::TileFolder => SysSearchKind::Folder,
            TileSourceKind::File => SysSearchKind::Document,
        };
        if category != SysSearchCategory::All && kind.category() != category {
            continue;
        }
        let key = tile.target.to_lowercase();
        if seen_targets.contains(&key) {
            continue;
        }
        let candidate = SysSearchItem {
            id: format!("tile:{}", tile.id),
            title: tile.display_title(),
            subtitle: kind.type_label().to_owned(),
            target: tile.target.clone(),
            kind,
            keywords: String::new(),
            package_family: None,
            file_location: Some(tile.target.clone()),
            modified_ms: 0,
            size_bytes: None,
        };
        if let Some(score) = match_score(&candidate, &query_lower, &query_compact) {
            seen_targets.insert(key);
            scored.push((score, candidate));
        }
    }

    scored.sort_by(|(sa, ia), (sb, ib)| {
        sa.cmp(sb)
            .then_with(|| ib.modified_ms.cmp(&ia.modified_ms))
            .then_with(|| ia.title.cmp(&ib.title))
    });

    let mut best_match = if let Some(calc) = &calc_result {
        Some(SysSearchItem {
            id: format!("calc:{trimmed}"),
            title: format!("= {calc}"),
            subtitle: format!("计算器 · {trimmed}"),
            target: calc.clone(),
            kind: SysSearchKind::Calculator,
            keywords: String::new(),
            package_family: None,
            file_location: None,
            modified_ms: 0,
            size_bytes: None,
        })
    } else {
        scored.first().map(|(_, item)| item.clone())
    };

    let per_group_cap = if category == SysSearchCategory::All {
        SYS_SEARCH_GROUP_LIMIT
    } else {
        SYS_SEARCH_CATEGORY_LIMIT
    };

    let mut groups: Vec<SysSearchGroup> = Vec::new();
    let best_id = best_match.as_ref().map(|b| b.id.clone());
    for (_, item) in scored {
        if best_id.as_deref() == Some(item.id.as_str()) && category == SysSearchCategory::All {
            continue;
        }
        let order = item.kind.group_order();
        let label = item.kind.group_label();
        if let Some(group) = groups.iter_mut().find(|g| g.label == label) {
            if group.items.len() < per_group_cap {
                group.items.push(item);
            }
        } else {
            groups.push(SysSearchGroup {
                label,
                order,
                items: vec![item],
            });
        }
    }

    // Add Web Search and Microsoft Store entries (matching Win11 Search screenshots).
    let encoded_query = url_encode(trimmed);
    if category == SysSearchCategory::All || category == SysSearchCategory::Web {
        let web_item = SysSearchItem {
            id: format!("web:{trimmed}"),
            title: format!("搜索 Web：{trimmed}"),
            subtitle: "Web 搜索 · 使用默认浏览器".to_owned(),
            target: format!("https://www.bing.com/search?q={encoded_query}"),
            kind: SysSearchKind::WebSearch,
            keywords: String::new(),
            package_family: None,
            file_location: None,
            modified_ms: 0,
            size_bytes: None,
        };
        if best_match.is_none() && category == SysSearchCategory::Web {
            best_match = Some(web_item.clone());
        }
        groups.push(SysSearchGroup {
            label: "Web 搜索",
            order: SysSearchKind::WebSearch.group_order(),
            items: vec![web_item],
        });
    }
    if category == SysSearchCategory::All || category == SysSearchCategory::Apps {
        groups.push(SysSearchGroup {
            label: "Microsoft Store",
            order: SysSearchKind::StoreSearch.group_order(),
            items: vec![SysSearchItem {
                id: format!("store:{trimmed}"),
                title: format!("在 Microsoft Store 中搜索：{trimmed}"),
                subtitle: "Microsoft Store".to_owned(),
                target: format!("ms-windows-store://search/?query={encoded_query}"),
                kind: SysSearchKind::StoreSearch,
                keywords: String::new(),
                package_family: None,
                file_location: None,
                modified_ms: 0,
                size_bytes: None,
            }],
        });
    }

    groups.sort_by(|a, b| a.order.cmp(&b.order).then(Ordering::Equal));

    SysSearchResults {
        query: trimmed.to_owned(),
        category,
        calc_result,
        best_match,
        groups,
        recent: Vec::new(),
    }
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_time_formats_chinese_buckets() {
        let now = 10_000_000_000_u64;
        assert_eq!(format_relative_time_zh(now - 5_000, now), "刚刚");
        assert_eq!(format_relative_time_zh(now - 5 * 60_000, now), "5 分钟前");
        assert_eq!(
            format_relative_time_zh(now - 2 * 3_600_000, now),
            "2 小时前"
        );
        assert_eq!(format_relative_time_zh(now - 4 * 86_400_000, now), "4 天前");
    }

    #[test]
    fn available_actions_match_win11_context_by_kind() {
        let uwp = SysSearchItem {
            id: "uwp:chatgpt".to_owned(),
            title: "ChatGPT".to_owned(),
            subtitle: "应用".to_owned(),
            target: "shell:AppsFolder\\OpenAI.ChatGPT!App".to_owned(),
            kind: SysSearchKind::UwpApp,
            keywords: String::new(),
            package_family: Some("OpenAI.ChatGPT".to_owned()),
            file_location: None,
            modified_ms: 0,
            size_bytes: None,
        };
        let actions = available_actions(&uwp, true);
        assert!(actions.contains(&SysSearchAction::RunAsAdmin));
        assert!(actions.contains(&SysSearchAction::UnpinFromStart));
        assert!(actions.contains(&SysSearchAction::PinToTaskbar));
        assert!(actions.contains(&SysSearchAction::AppSettings));
        assert!(actions.contains(&SysSearchAction::RateAndReview));
        assert!(actions.contains(&SysSearchAction::Share));
        assert!(actions.contains(&SysSearchAction::Uninstall));

        let desktop = SysSearchItem {
            kind: SysSearchKind::DesktopApp,
            package_family: None,
            ..uwp
        };
        let d_actions = available_actions(&desktop, false);
        assert!(d_actions.contains(&SysSearchAction::OpenFileLocation));
        assert!(d_actions.contains(&SysSearchAction::PinToStart));
    }

    #[test]
    fn query_ranks_apps_calc_settings_and_web() {
        let mut catalog = builtin_settings_items();
        catalog.push(SysSearchItem {
            id: "app:pcl".to_owned(),
            title: "Plain Craft Launcher 2".to_owned(),
            subtitle: "应用".to_owned(),
            target: "C:\\Apps\\PCL2.exe".to_owned(),
            kind: SysSearchKind::DesktopApp,
            keywords: String::new(),
            package_family: None,
            file_location: Some("C:\\Apps\\PCL2.exe".to_owned()),
            modified_ms: 100,
            size_bytes: None,
        });
        let board = TileBoard::default();
        let history = RecentSearchHistory::default();

        let res = query_system_search(&catalog, &board, &history, "pl", SysSearchCategory::All, 0);
        assert_eq!(
            res.best_match.as_ref().map(|i| i.title.as_str()),
            Some("Plain Craft Launcher 2")
        );
        assert!(res.groups.iter().any(|g| g.label == "Web 搜索"));
        assert!(res.groups.iter().any(|g| g.label == "Microsoft Store"));

        let calc = query_system_search(
            &catalog,
            &board,
            &history,
            "12*(3+4)",
            SysSearchCategory::All,
            0,
        );
        assert_eq!(calc.calc_result.as_deref(), Some("84"));

        let settings = query_system_search(
            &catalog,
            &board,
            &history,
            "lanya",
            SysSearchCategory::Settings,
            0,
        );
        assert!(settings.best_match.is_some());
    }
}
