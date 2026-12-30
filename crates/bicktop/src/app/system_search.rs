//! App-level integration for Bicktop's Win10-style two-pane system search.

use super::*;
use crate::search_actions::execute_system_search_action;
use crate::ui::system_search_layout::{
    FRect, SYS_SEARCH_PANEL_HEIGHT_DIP, SYS_SEARCH_PANEL_WIDTH_DIP, SysSearchLayout,
    SysSearchRowKind, compute_system_search_layout,
};
use bicktop_core::{SysSearchItem, available_actions, query_system_search};

impl App {
    pub(crate) fn sys_search_panel_rect(&self) -> windows::Win32::Foundation::RECT {
        let g = self.geometry();
        let s = g.scale.max(0.75);
        let left = g.rail.right.min(self.width.max(1));
        let avail_w = (self.width - left).max(1) as f32;
        let avail_h = g.work_area_height.max(g.work_area_bottom).max(1) as f32;
        let w = (SYS_SEARCH_PANEL_WIDTH_DIP * s).min(avail_w).round() as i32;
        let h = (SYS_SEARCH_PANEL_HEIGHT_DIP * s)
            .min(avail_h * 0.90)
            .max(240.0 * s)
            .round() as i32;
        let bottom = g.work_area_bottom.clamp(1, self.height.max(1));
        let top = bottom.saturating_sub(h).max(0);
        windows::Win32::Foundation::RECT {
            left,
            top,
            right: (left + w).min(self.width.max(left + 1)),
            bottom,
        }
    }

    pub(crate) fn sys_search_selected_item(&self) -> Option<&SysSearchItem> {
        self.sys_search_results.item_at(self.sys_search_selected)
    }

    pub(crate) fn sys_search_is_pinned(&self, item: &SysSearchItem) -> bool {
        self.tile_board
            .tiles
            .iter()
            .any(|t| t.target.eq_ignore_ascii_case(&item.target))
    }

    pub(crate) fn sys_search_layout(&self) -> SysSearchLayout {
        let selected = self.sys_search_selected_item();
        let pinned = selected.is_some_and(|it| self.sys_search_is_pinned(it));
        compute_system_search_layout(
            self.sys_search_panel_rect(),
            self.scale,
            &self.sys_search_results,
            selected,
            pinned,
        )
    }

    pub fn refresh_system_search(&mut self) {
        let _ = self.search_service.poll_updates();
        let catalog = self.search_service.snapshot();
        self.sys_search_results = query_system_search(
            &catalog,
            &self.tile_board,
            &self.sys_search_history,
            self.search_input.query(),
            self.sys_search_category,
            unix_time_ms(),
        );
        let count = self.sys_search_results.count();
        self.sys_search_selected = if count == 0 {
            None
        } else if let Some(sel) = self.sys_search_selected {
            Some(sel.min(count - 1))
        } else {
            Some(0)
        };
        let max_scroll = self.sys_search_layout().max_scroll_dip();
        self.sys_search_scroll_dip = self.sys_search_scroll_dip.clamp(0.0, max_scroll);
        self.sync_visible_icons();
    }

    pub fn record_search_history(&mut self, item: SysSearchItem) {
        self.sys_search_history.record(item, unix_time_ms());
        crate::search_service::save_search_history(&self.sys_search_history);
    }

    pub fn poll_search_index(&mut self) -> bool {
        if self.search_service.poll_updates() {
            let apps: Vec<bicktop_core::InstalledAppEntry> = self
                .search_service
                .snapshot()
                .into_iter()
                .filter(|item| {
                    matches!(
                        item.kind,
                        bicktop_core::SysSearchKind::DesktopApp
                            | bicktop_core::SysSearchKind::UwpApp
                    )
                })
                .map(|item| bicktop_core::InstalledAppEntry {
                    title: item.title,
                    target: item.target,
                    modified_ms: item.modified_ms,
                })
                .collect();
            if apps.len() != self.installed_apps.len() || apps != self.installed_apps {
                self.installed_apps = apps;
                self.refresh_list_model();
            }
            if self.nav_panel == NavPanel::Search {
                self.refresh_system_search();
            }
            true
        } else {
            false
        }
    }

    pub(super) fn sys_search_ensure_visible(&mut self) {
        let Some(sel) = self.sys_search_selected else {
            return;
        };
        let layout = self.sys_search_layout();
        let Some((top, bottom)) = layout.keyboard_row_span_dip(sel) else {
            return;
        };
        let vh = layout.list_viewport.height() / layout.scale.max(0.1);
        let max_scroll = layout.max_scroll_dip();
        let mut next = self.sys_search_scroll_dip.clamp(0.0, max_scroll);
        if top < next {
            next = top;
        } else if bottom > next + vh {
            next = bottom - vh;
        }
        self.sys_search_scroll_dip = next.clamp(0.0, max_scroll);
    }

    pub(super) fn handle_sys_search_key(&mut self, key: u16) -> bool {
        if self.sys_search_menu_open {
            if key == VK_ESCAPE.0 {
                self.sys_search_menu_open = false;
                self.sys_search_menu_anchor = None;
                self.sys_search_menu_hovered = None;
                return true;
            }
            let Some(item) = self.sys_search_selected_item().cloned() else {
                self.sys_search_menu_open = false;
                return true;
            };
            let actions = available_actions(&item, self.sys_search_is_pinned(&item));
            if actions.is_empty() {
                self.sys_search_menu_open = false;
                return true;
            }
            match key {
                k if k == VK_UP.0 => {
                    let cur = self.sys_search_menu_hovered.unwrap_or(0);
                    self.sys_search_menu_hovered =
                        Some(if cur == 0 { actions.len() - 1 } else { cur - 1 });
                }
                k if k == VK_DOWN.0 => {
                    let cur = self.sys_search_menu_hovered.unwrap_or(actions.len() - 1);
                    self.sys_search_menu_hovered = Some((cur + 1) % actions.len());
                }
                k if k == VK_RETURN.0 => {
                    let idx = self.sys_search_menu_hovered.unwrap_or(0);
                    if let Some(&action) = actions.get(idx) {
                        self.sys_search_menu_open = false;
                        self.sys_search_menu_anchor = None;
                        execute_system_search_action(self, &item, action);
                    }
                }
                _ => {}
            }
            return true;
        }

        match key {
            k if k == VK_ESCAPE.0 => {
                if !self.search_input.query().is_empty() {
                    let _ = self.search_input.clear();
                    self.sys_search_scroll_dip = 0.0;
                    self.sys_search_selected = None;
                    self.refresh_system_search();
                } else {
                    let _ = self.close_nav_panel();
                }
            }
            k if k == VK_BACK.0 => {
                if self.search_input.backspace() {
                    self.sys_search_scroll_dip = 0.0;
                    self.sys_search_selected = None;
                    self.refresh_system_search();
                }
            }
            k if k == VK_UP.0 => {
                let count = self.sys_search_results.count();
                if count > 0 {
                    let cur = self.sys_search_selected.unwrap_or(0);
                    self.sys_search_selected = Some(if cur == 0 { count - 1 } else { cur - 1 });
                    self.sys_search_ensure_visible();
                    self.sync_visible_icons();
                }
            }
            k if k == VK_DOWN.0 => {
                let count = self.sys_search_results.count();
                if count > 0 {
                    let cur = self.sys_search_selected.unwrap_or(count - 1);
                    self.sys_search_selected = Some((cur + 1) % count);
                    self.sys_search_ensure_visible();
                    self.sync_visible_icons();
                }
            }
            k if k == VK_RETURN.0 => {
                if let Some(item) = self.sys_search_selected_item().cloned() {
                    execute_system_search_action(self, &item, bicktop_core::SysSearchAction::Open);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn handle_sys_search_pointer_move(&mut self, x: i32, y: i32) -> bool {
        let xf = x as f32;
        let yf = y as f32;
        let layout = self.sys_search_layout();
        if self.sys_search_menu_open
            && let Some(item) = self.sys_search_selected_item()
        {
            let actions = available_actions(item, self.sys_search_is_pinned(item));
            let (mr, rows) = layout.action_menu_bounds(&actions, self.sys_search_menu_anchor);
            if mr.contains(xf, yf) {
                self.sys_search_menu_hovered = rows.iter().position(|(_, r)| r.contains(xf, yf));
                return true;
            }
            self.sys_search_menu_hovered = None;
        }
        self.sys_search_hover_clear_query =
            layout.clear_query_btn.is_some_and(|r| r.contains(xf, yf));
        self.sys_search_hover_clear_history =
            layout.clear_history_btn.is_some_and(|r| r.contains(xf, yf));
        self.sys_search_hover_category = layout
            .categories
            .iter()
            .find(|(_, r)| r.contains(xf, yf))
            .map(|(c, _)| *c);
        self.sys_search_hover_open = layout.open_btn.is_some_and(|r| r.contains(xf, yf));
        self.sys_search_hover_options = layout.options_btn.is_some_and(|r| r.contains(xf, yf));
        self.sys_search_hovered_row = layout.row_at_px(xf, yf, self.sys_search_scroll_dip);
        true
    }

    pub(super) fn handle_sys_search_lbutton_down(&mut self, x: i32, y: i32) -> bool {
        let xf = x as f32;
        let yf = y as f32;
        let layout = self.sys_search_layout();

        // Action dropdown takes highest hit priority.
        if self.sys_search_menu_open {
            if let Some(item) = self.sys_search_selected_item().cloned() {
                let actions = available_actions(&item, self.sys_search_is_pinned(&item));
                let (mr, rows) = layout.action_menu_bounds(&actions, self.sys_search_menu_anchor);
                if mr.contains(xf, yf) {
                    if let Some((action, _)) = rows.iter().find(|(_, r)| r.contains(xf, yf)) {
                        self.sys_search_menu_open = false;
                        self.sys_search_menu_anchor = None;
                        execute_system_search_action(self, &item, *action);
                    }
                    return true;
                }
            }
            self.sys_search_menu_open = false;
            self.sys_search_menu_anchor = None;
            self.sys_search_menu_hovered = None;
            return true;
        }

        if !layout.panel.contains(xf, yf) {
            return false;
        }

        if layout.clear_query_btn.is_some_and(|r| r.contains(xf, yf)) {
            let _ = self.search_input.clear();
            self.sys_search_selected = None;
            self.sys_search_scroll_dip = 0.0;
            self.refresh_system_search();
            return true;
        }
        if layout.clear_history_btn.is_some_and(|r| r.contains(xf, yf)) {
            self.sys_search_history.clear();
            crate::search_service::save_search_history(&self.sys_search_history);
            self.refresh_system_search();
            return true;
        }
        if let Some((cat, _)) = layout.categories.iter().find(|(_, r)| r.contains(xf, yf)) {
            self.sys_search_category = *cat;
            self.sys_search_selected = None;
            self.sys_search_scroll_dip = 0.0;
            self.refresh_system_search();
            return true;
        }
        if layout.open_btn.is_some_and(|r| r.contains(xf, yf)) {
            if let Some(item) = self.sys_search_selected_item().cloned() {
                execute_system_search_action(self, &item, bicktop_core::SysSearchAction::Open);
            }
            return true;
        }
        if layout.options_btn.is_some_and(|r| r.contains(xf, yf)) {
            self.sys_search_menu_open = true;
            self.sys_search_menu_anchor = None;
            self.sys_search_menu_hovered = Some(0);
            return true;
        }
        if let Some(row_idx) = layout.row_at_px(xf, yf, self.sys_search_scroll_dip)
            && let Some(row) = layout.rows.get(row_idx).cloned()
        {
            if let SysSearchRowKind::Recent { .. } = row.kind
                && let Some(item) = &row.item
            {
                let rb = layout.row_bounds_px(&row, self.sys_search_scroll_dip);
                if layout.recent_delete_btn_px(rb).contains(xf, yf) {
                    self.sys_search_history.remove_id(&item.id);
                    crate::search_service::save_search_history(&self.sys_search_history);
                    self.refresh_system_search();
                    return true;
                }
            }
            if let Some(flat) = row.flat_index {
                let was_selected = self.sys_search_selected == Some(flat);
                self.sys_search_selected = Some(flat);
                if let Some(item) = row.item
                    && (was_selected || !self.sys_search_results.has_query())
                {
                    execute_system_search_action(self, &item, bicktop_core::SysSearchAction::Open);
                } else {
                    self.sync_visible_icons();
                }
            }
        }
        true
    }

    pub(crate) fn handle_sys_search_rbutton_up(&mut self, x: i32, y: i32) -> bool {
        if self.nav_panel != NavPanel::Search {
            return false;
        }
        let xf = x as f32;
        let yf = y as f32;
        let layout = self.sys_search_layout();
        if !layout.panel.contains(xf, yf) {
            return false;
        }
        if let Some(row_idx) = layout.row_at_px(xf, yf, self.sys_search_scroll_dip)
            && let Some(row) = layout.rows.get(row_idx)
            && let Some(flat) = row.flat_index
        {
            self.sys_search_selected = Some(flat);
            self.sys_search_menu_open = true;
            self.sys_search_menu_anchor = Some((xf, yf));
            self.sys_search_menu_hovered = Some(0);
            return true;
        }
        false
    }

    pub(super) fn handle_sys_search_wheel(&mut self, delta: i32) -> bool {
        let max_scroll = self.sys_search_layout().max_scroll_dip();
        if max_scroll <= 0.5 {
            return true;
        }
        let step = -(delta as f32 / 120.0) * 56.0;
        self.sys_search_scroll_dip = (self.sys_search_scroll_dip + step).clamp(0.0, max_scroll);
        self.sync_visible_icons();
        true
    }

    pub(super) fn append_sys_search_icon_requests(&self, requests: &mut Vec<IconRequestSpec>) {
        if self.nav_panel != NavPanel::Search {
            return;
        }
        let layout = self.sys_search_layout();
        for row in &layout.rows {
            let Some(item) = &row.item else {
                continue;
            };
            let rb = layout.row_bounds_px(row, self.sys_search_scroll_dip);
            if rb.bottom <= layout.list_viewport.top || rb.top >= layout.list_viewport.bottom {
                continue;
            }
            let kind = match item.kind {
                bicktop_core::SysSearchKind::DesktopApp | bicktop_core::SysSearchKind::UwpApp => {
                    TileSourceKind::Application
                }
                bicktop_core::SysSearchKind::Folder => TileSourceKind::Folder,
                bicktop_core::SysSearchKind::Document | bicktop_core::SysSearchKind::Photo => {
                    TileSourceKind::File
                }
                _ => continue,
            };
            let dip = if matches!(row.kind, SysSearchRowKind::BestMatch) {
                32.0
            } else {
                24.0
            };
            requests.push(IconRequestSpec::new(
                &item.target,
                kind,
                icon_pixel_bucket(dip, self.scale),
            ));
        }
        if let Some(item) = self.sys_search_selected_item() {
            let kind = match item.kind {
                bicktop_core::SysSearchKind::DesktopApp | bicktop_core::SysSearchKind::UwpApp => {
                    TileSourceKind::Application
                }
                bicktop_core::SysSearchKind::Folder => TileSourceKind::Folder,
                bicktop_core::SysSearchKind::Document | bicktop_core::SysSearchKind::Photo => {
                    TileSourceKind::File
                }
                _ => return,
            };
            requests.push(IconRequestSpec::new(
                &item.target,
                kind,
                icon_pixel_bucket(64.0, self.scale),
            ));
        }
    }
}

#[allow(dead_code)]
fn _rect_unused(_: FRect) {}
