//! Shared Win10-style, two-pane system search layout & hit-testing geometry.

use bicktop_core::{
    SysSearchAction, SysSearchCategory, SysSearchItem, SysSearchResults, available_actions,
};

pub const SYS_SEARCH_PANEL_WIDTH_DIP: f32 = 740.0;
pub const SYS_SEARCH_PANEL_HEIGHT_DIP: f32 = 560.0;
pub const SYS_SEARCH_PANEL_PAD_DIP: f32 = 14.0;
pub const SYS_SEARCH_INPUT_HEIGHT_DIP: f32 = 40.0;
pub const SYS_SEARCH_CATEGORY_ROW_HEIGHT_DIP: f32 = 30.0;
pub const SYS_SEARCH_ROW_HEIGHT_DIP: f32 = 44.0;
pub const SYS_SEARCH_BEST_ROW_HEIGHT_DIP: f32 = 56.0;
pub const SYS_SEARCH_HEADER_HEIGHT_DIP: f32 = 28.0;
pub const SYS_SEARCH_SECTION_GAP_DIP: f32 = 8.0;
pub const SYS_SEARCH_MENU_ROW_DIP: f32 = 34.0;
pub const SYS_SEARCH_MENU_WIDTH_DIP: f32 = 216.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl FRect {
    #[must_use]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[must_use]
    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    #[must_use]
    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Debug)]
pub enum SysSearchRowKind {
    Header(&'static str),
    BestMatch,
    Entry,
    Recent { timestamp_ms: u64 },
    Empty(&'static str),
}

#[derive(Clone, Debug)]
pub struct SysSearchRow {
    pub kind: SysSearchRowKind,
    pub flat_index: Option<usize>,
    pub item: Option<SysSearchItem>,
    pub top_dip: f32,
    pub height_dip: f32,
}

impl SysSearchRow {
    #[must_use]
    pub fn bottom_dip(&self) -> f32 {
        self.top_dip + self.height_dip
    }
}

#[derive(Clone, Debug)]
pub struct SysSearchLayout {
    pub panel: FRect,
    pub input: FRect,
    pub clear_query_btn: Option<FRect>,
    pub clear_history_btn: Option<FRect>,
    pub categories: Vec<(SysSearchCategory, FRect)>,
    pub list_viewport: FRect,
    pub preview_pane: Option<FRect>,
    pub open_btn: Option<FRect>,
    pub options_btn: Option<FRect>,
    pub rows: Vec<SysSearchRow>,
    pub content_height_dip: f32,
    pub scale: f32,
}

impl SysSearchLayout {
    #[must_use]
    pub fn max_scroll_dip(&self) -> f32 {
        let vh = self.list_viewport.height() / self.scale.max(0.1);
        (self.content_height_dip - vh).max(0.0)
    }

    #[must_use]
    pub fn row_bounds_px(&self, row: &SysSearchRow, scroll_dip: f32) -> FRect {
        let top = self.list_viewport.top + (row.top_dip - scroll_dip) * self.scale;
        let bottom = top + row.height_dip * self.scale;
        FRect::new(
            self.list_viewport.left,
            top,
            self.list_viewport.right,
            bottom,
        )
    }

    #[must_use]
    pub fn recent_delete_btn_px(&self, row_bounds: FRect) -> FRect {
        let s = self.scale;
        let side = 22.0 * s;
        let right = row_bounds.right - 8.0 * s;
        let cy = (row_bounds.top + row_bounds.bottom) * 0.5;
        FRect::new(right - side, cy - side * 0.5, right, cy + side * 0.5)
    }

    #[must_use]
    pub fn action_menu_bounds(
        &self,
        actions: &[SysSearchAction],
        anchor_override: Option<(f32, f32)>,
    ) -> (FRect, Vec<(SysSearchAction, FRect)>) {
        let s = self.scale;
        let w = SYS_SEARCH_MENU_WIDTH_DIP * s;
        let pad = 6.0 * s;
        let row_h = SYS_SEARCH_MENU_ROW_DIP * s;
        let h = pad * 2.0 + actions.len() as f32 * row_h;
        let (mut left, mut top) = if let Some((ax, ay)) = anchor_override {
            (ax, ay)
        } else if let Some(opt) = self.options_btn {
            (opt.left, opt.bottom + 4.0 * s)
        } else {
            (self.panel.left + pad, self.panel.top + pad)
        };
        if left + w > self.panel.right - 6.0 * s {
            left = (self.panel.right - 6.0 * s - w).max(self.panel.left + 6.0 * s);
        }
        if top + h > self.panel.bottom - 6.0 * s {
            if let Some(opt) = self.options_btn
                && anchor_override.is_none()
            {
                top = (opt.top - 4.0 * s - h).max(self.panel.top + 6.0 * s);
            } else {
                top = (self.panel.bottom - 6.0 * s - h).max(self.panel.top + 6.0 * s);
            }
        }
        let rect = FRect::new(left, top, left + w, top + h);
        let rows = actions
            .iter()
            .enumerate()
            .map(|(i, &a)| {
                let ry = top + pad + i as f32 * row_h;
                (a, FRect::new(left + pad, ry, left + w - pad, ry + row_h))
            })
            .collect();
        (rect, rows)
    }

    #[must_use]
    pub fn row_at_px(&self, x: f32, y: f32, scroll_dip: f32) -> Option<usize> {
        if !self.list_viewport.contains(x, y) {
            return None;
        }
        let y_dip = (y - self.list_viewport.top) / self.scale.max(0.1) + scroll_dip.max(0.0);
        self.rows
            .iter()
            .position(|r| y_dip >= r.top_dip && y_dip < r.bottom_dip())
    }

    #[must_use]
    pub fn keyboard_row_span_dip(&self, flat_index: usize) -> Option<(f32, f32)> {
        self.rows
            .iter()
            .find(|r| r.flat_index == Some(flat_index))
            .map(|r| (r.top_dip, r.bottom_dip()))
    }
}

#[must_use]
pub fn compute_system_search_layout(
    panel_px: windows::Win32::Foundation::RECT,
    scale: f32,
    results: &SysSearchResults,
    selected_item: Option<&SysSearchItem>,
    is_pinned: bool,
) -> SysSearchLayout {
    let s = scale.max(0.75);
    let pad = SYS_SEARCH_PANEL_PAD_DIP * s;
    let panel = FRect::new(
        panel_px.left as f32,
        panel_px.top as f32,
        panel_px.right as f32,
        panel_px.bottom as f32,
    );
    let input_h = SYS_SEARCH_INPUT_HEIGHT_DIP * s;
    let input = FRect::new(
        panel.left + pad,
        panel.top + pad,
        (panel.right - pad).max(panel.left + pad + 1.0),
        panel.top + pad + input_h,
    );
    let clear_query_btn = results.has_query().then(|| {
        let side = 26.0 * s;
        let cy = (input.top + input.bottom) * 0.5;
        FRect::new(
            input.right - side - 6.0 * s,
            cy - side * 0.5,
            input.right - 6.0 * s,
            cy + side * 0.5,
        )
    });

    // Category filter pills
    let cat_top = input.bottom + 10.0 * s;
    let cat_h = SYS_SEARCH_CATEGORY_ROW_HEIGHT_DIP * s;
    let mut categories = Vec::with_capacity(SysSearchCategory::ALL.len());
    let mut cx = input.left;
    for cat in SysSearchCategory::ALL {
        let chars = cat.label().chars().count() as f32;
        let w = (chars * 13.5 + 24.0) * s;
        if cx + w > input.right {
            break;
        }
        categories.push((cat, FRect::new(cx, cat_top, cx + w, cat_top + cat_h)));
        cx += w + 6.0 * s;
    }

    let body_top = cat_top + cat_h + 10.0 * s;
    let body_bottom = (panel.bottom - pad).max(body_top + 1.0);
    let has_query = results.has_query();

    let (list_viewport, preview_pane, open_btn, options_btn) =
        if has_query && selected_item.is_some() && panel.width() >= 480.0 * s {
            let gap = 12.0 * s;
            let usable = (input.right - input.left - gap).max(1.0);
            let left_w = (usable * 0.56).round();
            let list = FRect::new(input.left, body_top, input.left + left_w, body_bottom);
            let preview = FRect::new(list.right + gap, body_top, input.right, body_bottom);
            let btn_h = 34.0 * s;
            let btn_top = preview.top + 188.0 * s;
            let btn_w = ((preview.width() - 32.0 * s - 8.0 * s) * 0.5).max(60.0 * s);
            let bx = preview.left + 16.0 * s;
            let open_b = FRect::new(bx, btn_top, bx + btn_w, btn_top + btn_h);
            let actions = selected_item
                .map(|it| available_actions(it, is_pinned))
                .unwrap_or_default();
            let opt_b = (actions.len() > 1).then(|| {
                FRect::new(
                    open_b.right + 8.0 * s,
                    btn_top,
                    open_b.right + 8.0 * s + btn_w,
                    btn_top + btn_h,
                )
            });
            (list, Some(preview), Some(open_b), opt_b)
        } else {
            (
                FRect::new(input.left, body_top, input.right, body_bottom),
                None,
                None,
                None,
            )
        };

    // Build rows in DIP relative to list_viewport.top
    let mut rows = Vec::new();
    let mut y = 0.0_f32;
    let mut flat_index = 0_usize;
    let clear_history_btn = if !has_query && !results.recent.is_empty() {
        Some(FRect::new(
            list_viewport.right - 56.0 * s,
            list_viewport.top,
            list_viewport.right - 4.0 * s,
            list_viewport.top + SYS_SEARCH_HEADER_HEIGHT_DIP * s,
        ))
    } else {
        None
    };

    if has_query {
        if let Some(best) = &results.best_match {
            rows.push(SysSearchRow {
                kind: SysSearchRowKind::Header("最佳匹配"),
                flat_index: None,
                item: None,
                top_dip: y,
                height_dip: SYS_SEARCH_HEADER_HEIGHT_DIP,
            });
            y += SYS_SEARCH_HEADER_HEIGHT_DIP;
            rows.push(SysSearchRow {
                kind: SysSearchRowKind::BestMatch,
                flat_index: Some(flat_index),
                item: Some(best.clone()),
                top_dip: y,
                height_dip: SYS_SEARCH_BEST_ROW_HEIGHT_DIP,
            });
            y += SYS_SEARCH_BEST_ROW_HEIGHT_DIP + SYS_SEARCH_SECTION_GAP_DIP;
            flat_index += 1;
        }
        let best_id = results.best_match.as_ref().map(|b| b.id.as_str());
        for group in &results.groups {
            let group_items: Vec<&SysSearchItem> = group
                .items
                .iter()
                .filter(|it| Some(it.id.as_str()) != best_id)
                .collect();
            if group_items.is_empty() {
                continue;
            }
            rows.push(SysSearchRow {
                kind: SysSearchRowKind::Header(group.label),
                flat_index: None,
                item: None,
                top_dip: y,
                height_dip: SYS_SEARCH_HEADER_HEIGHT_DIP,
            });
            y += SYS_SEARCH_HEADER_HEIGHT_DIP;
            for item in group_items {
                rows.push(SysSearchRow {
                    kind: SysSearchRowKind::Entry,
                    flat_index: Some(flat_index),
                    item: Some(item.clone()),
                    top_dip: y,
                    height_dip: SYS_SEARCH_ROW_HEIGHT_DIP,
                });
                y += SYS_SEARCH_ROW_HEIGHT_DIP;
                flat_index += 1;
            }
            y += SYS_SEARCH_SECTION_GAP_DIP;
        }
        if rows.is_empty() {
            rows.push(SysSearchRow {
                kind: SysSearchRowKind::Empty("没有找到匹配的结果"),
                flat_index: None,
                item: None,
                top_dip: 0.0,
                height_dip: 80.0,
            });
            y = 80.0;
        }
    } else if results.recent.is_empty() {
        rows.push(SysSearchRow {
            kind: SysSearchRowKind::Empty("输入关键词以搜索应用、设置、文档、文件夹、照片或 Web"),
            flat_index: None,
            item: None,
            top_dip: 0.0,
            height_dip: 96.0,
        });
        y = 96.0;
    } else {
        rows.push(SysSearchRow {
            kind: SysSearchRowKind::Header("最近的搜索"),
            flat_index: None,
            item: None,
            top_dip: y,
            height_dip: SYS_SEARCH_HEADER_HEIGHT_DIP,
        });
        y += SYS_SEARCH_HEADER_HEIGHT_DIP;
        for entry in &results.recent {
            rows.push(SysSearchRow {
                kind: SysSearchRowKind::Recent {
                    timestamp_ms: entry.timestamp_ms,
                },
                flat_index: Some(flat_index),
                item: Some(entry.item.clone()),
                top_dip: y,
                height_dip: SYS_SEARCH_ROW_HEIGHT_DIP,
            });
            y += SYS_SEARCH_ROW_HEIGHT_DIP;
            flat_index += 1;
        }
    }

    SysSearchLayout {
        panel,
        input,
        clear_query_btn,
        clear_history_btn,
        categories,
        list_viewport,
        preview_pane,
        open_btn,
        options_btn,
        rows,
        content_height_dip: y,
        scale: s,
    }
}
