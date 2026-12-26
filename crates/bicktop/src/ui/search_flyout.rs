//! Shared visual-row layout for the Win10-style search flyout.

use bicktop_core::SearchResults;
use bicktop_core::tile_style::{
    NAV_FLYOUT_PADDING_DIP, NAV_FLYOUT_ROW_GAP_DIP, NAV_SEARCH_BEST_MATCH_HEIGHT_DIP,
    NAV_SEARCH_BEST_MATCH_ICON_DIP, NAV_SEARCH_INPUT_HEIGHT_DIP, NAV_SEARCH_RESULT_ICON_DIP,
    NAV_SEARCH_RESULT_ROW_DIP,
};

pub const SEARCH_GROUP_HEADER_DIP: f32 = 32.0;
pub const SEARCH_EMPTY_ROW_DIP: f32 = 64.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchVisualKind {
    CalcResult,
    BestMatch,
    GroupHeader,
    Entry,
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchVisualRow {
    pub kind: SearchVisualKind,
    pub keyboard_index: Option<usize>,
    pub tile_index: Option<usize>,
    pub title: String,
    pub top_dip: f32,
    pub height_dip: f32,
    pub icon_dip: f32,
}

impl SearchVisualRow {
    #[must_use]
    pub fn bottom_dip(&self) -> f32 {
        self.top_dip + self.height_dip
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchVisualLayout {
    pub rows: Vec<SearchVisualRow>,
    pub content_height_dip: f32,
}

impl SearchVisualLayout {
    #[must_use]
    pub fn row_at(&self, y_dip: f32, scroll_dip: f32) -> Option<usize> {
        let y = y_dip + scroll_dip.max(0.0);
        self.rows
            .iter()
            .position(|row| y >= row.top_dip && y < row.bottom_dip())
    }

    #[must_use]
    pub fn keyboard_row_rect(&self, keyboard_index: usize, scroll_dip: f32) -> Option<(f32, f32)> {
        self.rows
            .iter()
            .find(|row| row.keyboard_index == Some(keyboard_index))
            .map(|row| {
                (
                    row.top_dip - scroll_dip.max(0.0),
                    row.bottom_dip() - scroll_dip.max(0.0),
                )
            })
    }
}

/// Build the exact row rhythm consumed by both input hit-testing and drawing.
#[must_use]
pub fn layout_search_rows(results: &SearchResults) -> SearchVisualLayout {
    let mut rows = Vec::new();
    let mut y = 0.0_f32;
    let mut keyboard_index = 0usize;

    if results.has_query() {
        if let Some(calc) = &results.calc_result {
            rows.push(SearchVisualRow {
                kind: SearchVisualKind::CalcResult,
                keyboard_index: None,
                tile_index: None,
                title: format!("= {calc}"),
                top_dip: y,
                height_dip: NAV_SEARCH_BEST_MATCH_HEIGHT_DIP,
                icon_dip: 0.0,
            });
            y += NAV_SEARCH_BEST_MATCH_HEIGHT_DIP;
        }
        if let Some(best) = &results.best_match {
            rows.push(SearchVisualRow {
                kind: SearchVisualKind::BestMatch,
                keyboard_index: Some(keyboard_index),
                tile_index: Some(best.tile_index),
                title: best.title.clone(),
                top_dip: y,
                height_dip: NAV_SEARCH_BEST_MATCH_HEIGHT_DIP,
                icon_dip: NAV_SEARCH_BEST_MATCH_ICON_DIP,
            });
            y += NAV_SEARCH_BEST_MATCH_HEIGHT_DIP;
            keyboard_index += 1;
        }
        for group in &results.groups {
            let entries = group
                .entries
                .iter()
                .filter(|entry| {
                    results
                        .best_match
                        .as_ref()
                        .is_none_or(|best| best.tile_index != entry.tile_index)
                })
                .collect::<Vec<_>>();
            if entries.is_empty() {
                continue;
            }
            rows.push(SearchVisualRow {
                kind: SearchVisualKind::GroupHeader,
                keyboard_index: None,
                tile_index: None,
                title: group.label.to_owned(),
                top_dip: y,
                height_dip: SEARCH_GROUP_HEADER_DIP,
                icon_dip: 0.0,
            });
            y += SEARCH_GROUP_HEADER_DIP;
            for entry in entries {
                rows.push(SearchVisualRow {
                    kind: SearchVisualKind::Entry,
                    keyboard_index: Some(keyboard_index),
                    tile_index: Some(entry.tile_index),
                    title: entry.title.clone(),
                    top_dip: y,
                    height_dip: NAV_SEARCH_RESULT_ROW_DIP,
                    icon_dip: NAV_SEARCH_RESULT_ICON_DIP,
                });
                y += NAV_SEARCH_RESULT_ROW_DIP;
                keyboard_index += 1;
            }
        }
        if rows.is_empty() {
            rows.push(SearchVisualRow {
                kind: SearchVisualKind::Empty,
                keyboard_index: None,
                tile_index: None,
                title: "无匹配磁贴".to_owned(),
                top_dip: 0.0,
                height_dip: SEARCH_EMPTY_ROW_DIP,
                icon_dip: 0.0,
            });
            y = SEARCH_EMPTY_ROW_DIP;
        }
    } else if results.recent.is_empty() {
        rows.push(SearchVisualRow {
            kind: SearchVisualKind::Empty,
            keyboard_index: None,
            tile_index: None,
            title: "暂无最近打开".to_owned(),
            top_dip: 0.0,
            height_dip: SEARCH_EMPTY_ROW_DIP,
            icon_dip: 0.0,
        });
        y = SEARCH_EMPTY_ROW_DIP;
    } else {
        rows.push(SearchVisualRow {
            kind: SearchVisualKind::GroupHeader,
            keyboard_index: None,
            tile_index: None,
            title: "最近打开".to_owned(),
            top_dip: 0.0,
            height_dip: SEARCH_GROUP_HEADER_DIP,
            icon_dip: 0.0,
        });
        y = SEARCH_GROUP_HEADER_DIP;
        for entry in &results.recent {
            rows.push(SearchVisualRow {
                kind: SearchVisualKind::Entry,
                keyboard_index: Some(keyboard_index),
                tile_index: Some(entry.tile_index),
                title: entry.title.clone(),
                top_dip: y,
                height_dip: NAV_SEARCH_RESULT_ROW_DIP,
                icon_dip: NAV_SEARCH_RESULT_ICON_DIP,
            });
            y += NAV_SEARCH_RESULT_ROW_DIP;
            keyboard_index += 1;
        }
    }

    SearchVisualLayout {
        rows,
        content_height_dip: y,
    }
}

#[must_use]
pub fn desired_panel_height_dip(content_height_dip: f32) -> f32 {
    content_height_dip
        + NAV_SEARCH_INPUT_HEIGHT_DIP
        + NAV_FLYOUT_ROW_GAP_DIP
        + NAV_FLYOUT_PADDING_DIP * 2.0
}
