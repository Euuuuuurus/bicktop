use super::*;

impl App {
    #[must_use]
    pub fn tile_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.view_mode != ViewMode::Tiles {
            return None;
        }
        let grid = self.geometry().grid;
        let xf = x as f32;
        let yf = y as f32;
        if xf < grid.viewport_left
            || xf >= grid.viewport_right
            || yf < grid.grid_top
            || yf >= grid.grid_bottom
        {
            return None;
        }
        let x_dip = (xf - grid.grid_left) / grid.scale.max(0.1);
        let y_dip = (yf - grid.grid_top) / grid.scale.max(0.1);
        let layout = self.active_grouped_layout();
        hit_test_placements(&layout.placements, x_dip, y_dip, self.scroll_dip)
    }

    #[must_use]
    pub fn group_header_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.view_mode != ViewMode::Tiles {
            return None;
        }
        let grid = self.geometry().grid;
        let xf = x as f32;
        let yf = y as f32;
        if xf < grid.viewport_left
            || xf >= grid.viewport_right
            || yf < grid.grid_top
            || yf >= grid.grid_bottom
        {
            return None;
        }
        let x_dip = (xf - grid.grid_left) / grid.scale.max(0.1);
        let y_dip = (yf - grid.grid_top) / grid.scale.max(0.1);
        self.active_grouped_layout()
            .group_header_at(x_dip, y_dip, self.scroll_dip)
    }

    #[must_use]
    pub fn list_max_scroll_dip(&self) -> f32 {
        if self.view_mode != ViewMode::List {
            return 0.0;
        }
        self.list_geometry().max_scroll_dip
    }

    #[must_use]
    pub fn list_entry_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.view_mode != ViewMode::List {
            return None;
        }
        self.list_geometry().entry_at(x, y, self.list_scroll_dip)
    }

    pub(super) fn ensure_list_selection_visible(&mut self) {
        if self.view_mode != ViewMode::List {
            return;
        }
        let Some(index) = self.selection.focused() else {
            return;
        };
        let geometry = self.list_geometry();
        let Some(placement) = geometry
            .layout
            .groups
            .iter()
            .flat_map(|group| group.entries.iter())
            .find(|entry| entry.tile_index == index)
        else {
            return;
        };
        let top = placement.rect.y;
        let bottom = top + placement.rect.height;
        let viewport = geometry.viewport_height_dip;
        let mut target = self.list_scroll_target_dip.max(0.0);
        if top < target {
            target = top;
        } else if bottom > target + viewport {
            target = bottom - viewport;
        }
        target = target.clamp(0.0, geometry.max_scroll_dip);
        if (target - self.list_scroll_target_dip).abs() > 0.01 {
            self.list_scroll_target_dip = target;
            if self.animation_scale() <= 0.0 {
                self.list_scroll_dip = target;
            }
        }
    }

    pub(super) fn refresh_list_model(&mut self) {
        self.list_model = build_list_view(
            &self.tile_board,
            self.settings.list_sort_mode,
            self.settings.list_sort_descending,
            unix_time_ms(),
        );
        self.clamp_scroll();
        if self.list_model.sort_mode != ListSortMode::NameInitial {
            self.letter_index_open = false;
        }
        self.sync_visible_icons();
    }

    pub(super) fn close_list_popups(&mut self) -> bool {
        let changed = self.list_sort_open || self.letter_index_open;
        self.list_sort_open = false;
        self.letter_index_open = false;
        self.pressed_list_control = None;
        self.hovered_letter_index = None;
        changed
    }

    pub(super) fn apply_list_sort_mode(&mut self, mode: ListSortMode) -> bool {
        let changed = self.settings.list_sort_mode != mode;
        if changed {
            self.settings.list_sort_mode = mode;
            self.settings_pending = true;
            self.list_scroll_dip = 0.0;
            self.list_scroll_target_dip = 0.0;
            self.refresh_list_model();
        }
        self.list_sort_open = false;
        changed
    }

    pub(super) fn toggle_list_sort_order(&mut self) -> bool {
        self.settings.list_sort_descending = !self.settings.list_sort_descending;
        self.settings_pending = true;
        self.refresh_list_model();
        true
    }

    pub(super) fn jump_to_list_group(&mut self, group_index: usize) -> bool {
        let Some(target) = self.list_geometry().group_scroll_target(group_index) else {
            return false;
        };
        self.list_scroll_target_dip = target;
        if self.animation_scale() <= 0.0 {
            self.list_scroll_dip = target;
        }
        self.selection.clear();
        self.sync_visible_icons();
        true
    }

    pub(super) fn search_max_scroll_dip(&self) -> f32 {
        let geometry = self.geometry();
        let scale = geometry.scale.max(0.1);
        let panel_height =
            (geometry.search_panel.bottom - geometry.search_panel.top).max(0) as f32 / scale;
        let content = layout_search_rows(&self.search_results).content_height_dip;
        let total = desired_panel_height_dip(content);
        (total - panel_height).max(0.0)
    }

    pub(super) fn resize_search_panel_to_content(&mut self) {
        let content = layout_search_rows(&self.search_results).content_height_dip;
        let maximum = (self.work_area_height.max(0) as f32 / self.scale.max(0.1)) * 0.70;
        let target = desired_panel_height_dip(content).clamp(0.0, maximum.max(0.0));
        let current = self.search_panel_height_dip.max(0.0);
        if (target - current).abs() <= 0.01 {
            self.search_panel_height_dip = target;
            self.search_panel_height_target_dip = target;
            self.search_panel_height_from_dip = target;
            self.search_panel_height_elapsed_ms = 0;
            self.search_panel_height_duration_ms = 0;
        } else {
            let duration = self.scaled_animation_duration(NAV_PANEL_LAYOUT_MS);
            self.search_panel_height_from_dip = current;
            self.search_panel_height_target_dip = target;
            self.search_panel_height_elapsed_ms = 0;
            self.search_panel_height_duration_ms = duration;
            if duration == 0 {
                self.search_panel_height_dip = target;
                self.search_panel_height_from_dip = target;
            }
        }
        self.search_max_scroll_dip();
    }

    pub(super) fn search_panel_height_animation_active(&self) -> bool {
        self.search_panel_height_duration_ms > 0
            && self.search_panel_height_elapsed_ms < self.search_panel_height_duration_ms
    }

    pub(super) fn advance_search_panel_height(&mut self, delta_ms: u32) -> bool {
        if !self.search_panel_height_animation_active() {
            return false;
        }
        let duration = self.search_panel_height_duration_ms;
        self.search_panel_height_elapsed_ms = self
            .search_panel_height_elapsed_ms
            .saturating_add(delta_ms)
            .min(duration);
        let progress = if self.search_panel_height_target_dip >= self.search_panel_height_from_dip {
            bicktop_core::nav_view_enter_progress(self.search_panel_height_elapsed_ms, duration)
        } else {
            1.0 - bicktop_core::nav_view_exit_opacity(self.search_panel_height_elapsed_ms, duration)
        };
        self.search_panel_height_dip = self.search_panel_height_from_dip
            + (self.search_panel_height_target_dip - self.search_panel_height_from_dip)
                * progress.clamp(0.0, 1.0);
        if self.search_panel_height_elapsed_ms >= duration {
            self.search_panel_height_dip = self.search_panel_height_target_dip;
            self.search_panel_height_elapsed_ms = 0;
            self.search_panel_height_duration_ms = 0;
        }
        true
    }
}
