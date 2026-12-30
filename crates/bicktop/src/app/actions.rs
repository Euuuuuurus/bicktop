use super::*;

impl App {
    pub(super) fn clear_rename(&mut self) {
        self.rename_state = None;
        self.pending_high_surrogate = None;
    }

    pub(super) fn reconcile_rename_state(&mut self) {
        let still_valid = self
            .rename_state
            .as_ref()
            .is_none_or(|state| match &state.target {
                RenameTarget::Tile { index } => self.tile_board.tiles.get(*index).is_some(),
                RenameTarget::Group { group_id } => self
                    .tile_board
                    .groups
                    .iter()
                    .any(|group| group.id == *group_id),
            });
        if !still_valid {
            self.rename_state = None;
            self.pending_high_surrogate = None;
        }
    }

    pub fn open_entry(&mut self, index: usize, _external: bool) {
        let Some(tile) = self.tile_board.tiles.get(index).cloned() else {
            if let Some((title, target, _, _)) = self.list_item_info(index) {
                let synthetic = Tile {
                    id: String::new(),
                    kind: TileSourceKind::Application,
                    target,
                    title_override: Some(title),
                    size: TileSize::Medium,
                    group: String::new(),
                    color_override: None,
                    custom_color: None,
                    custom_icon_path: None,
                    icon_scale_pct: None,
                    icon_offset_x_pct: 0,
                    icon_offset_y_pct: 0,
                    live_enabled: false,
                    last_opened_unix_ms: None,
                    start_pin_id: None,
                    start_pin_missing: false,
                    grid_col: None,
                    grid_row: None,
                    folder_children: Vec::new(),
                };
                if self.open_with_shell(&synthetic) {
                    self.start_hide_requested = self.run_mode == RunMode::Start;
                }
            }
            return;
        };
        if tile.kind == TileSourceKind::TileFolder {
            let _ = self.toggle_tile_folder(&tile.id);
            return;
        }
        let opened = match default_action_for_kind(tile.kind) {
            TileDefaultAction::OpenInExplorer => self.open_in_explorer(Path::new(&tile.target)),
            TileDefaultAction::OpenWithShell => self.open_with_shell(&tile),
        };
        if opened {
            self.mark_tile_opened(index);
            self.start_hide_requested = self.run_mode == RunMode::Start;
        }
    }

    pub(super) fn mark_tile_opened(&mut self, index: usize) {
        if !self.tile_board.mark_opened(index, unix_time_ms()) {
            return;
        }
        self.tiles_pending = true;
        self.refresh_search_results();
        self.refresh_list_model();
    }

    pub fn open_selected(&mut self) {
        if let Some(index) = self.selected_primary() {
            self.open_entry(index, false);
        } else if let Some(first) = self.tile_board.tiles.first().map(|_| 0) {
            self.selection.click(first, false, false);
            self.open_entry(first, false);
        }
    }

    pub fn select_direction(&mut self, direction: SpatialDirection, extend: bool) -> bool {
        if self.view_mode != ViewMode::Tiles {
            let geometry = self.list_geometry();
            let Some(target) =
                navigation_target(&geometry.layout, self.selection.focused(), direction)
            else {
                return false;
            };
            self.selection.click(target, extend, false);
            self.clear_rename();
            self.ensure_list_selection_visible();
            self.sync_visible_icons();
            return true;
        }
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        if !self
            .selection
            .move_focus(&layout.placements, direction, extend)
        {
            return false;
        }
        self.clear_rename();
        self.ensure_selected_visible();
        self.refresh_visible_folder_snapshots();
        true
    }

    pub fn select_edge(&mut self, end: bool) -> bool {
        let index = if self.view_mode == ViewMode::List {
            edge_target(&self.list_geometry().layout, end)
        } else {
            let count = self.tile_board.tiles.len();
            if count == 0 {
                None
            } else if end {
                Some(count - 1)
            } else {
                Some(0)
            }
        };
        let Some(index) = index else {
            return false;
        };
        self.selection.click(index, false, false);
        self.clear_rename();
        if self.view_mode == ViewMode::List {
            self.ensure_list_selection_visible();
            self.sync_visible_icons();
        } else {
            self.ensure_selected_visible();
            self.refresh_visible_folder_snapshots();
        }
        true
    }

    pub fn select_all(&mut self) -> bool {
        let count = self.tile_board.tiles.len();
        if count == 0 {
            return false;
        }
        self.selection.select_all(count);
        self.clear_rename();
        true
    }

    pub fn clear_selection(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        self.selection.clear();
        self.clear_rename();
        self.pressed = None;
        true
    }

    #[must_use]
    pub fn selected_primary(&self) -> Option<usize> {
        self.selection
            .focused()
            .or_else(|| self.selection.selected_indices().first().copied())
    }

    pub fn ensure_selected_visible(&mut self) {
        if self.view_mode != ViewMode::Tiles {
            self.ensure_list_selection_visible();
            return;
        }
        let Some(index) = self.selection.focused() else {
            return;
        };
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let Some(placement) = layout
            .placements
            .iter()
            .find(|item| item.tile_index == index)
        else {
            return;
        };
        let top = placement.rect.y;
        let bottom = top + placement.rect.height;
        let visible_height = geometry.grid.viewport_height_dip();
        let current_target = self.scroll_target_dip;
        let mut next_target = current_target;
        if top < current_target {
            next_target = top;
        } else if bottom > current_target + visible_height {
            next_target = bottom - visible_height;
        }
        if (next_target - current_target).abs() > 0.01 {
            self.scroll_target_dip = next_target;
            self.clamp_scroll();
            if self.animation_scale() <= 0.0 {
                self.scroll_dip = self.scroll_target_dip;
            }
            self.scrollbar_idle_ms = 0;
        }
    }

    pub fn resize_selected(&mut self, size: TileSize) -> bool {
        let indices = self.selection.selected_indices();
        self.apply_tile_size(&indices, size)
    }

    pub(super) fn apply_tile_size(&mut self, indices: &[usize], size: TileSize) -> bool {
        let grid = self.geometry().grid;
        let affected_groups: Vec<String> = indices
            .iter()
            .filter_map(|&index| self.tile_board.tiles.get(index).map(|t| t.group.clone()))
            .collect();
        let old_board = self.tile_board.clone();
        let old_layout = grid.grouped_layout(&old_board);
        let from_rects = self.size_transition.as_ref().map_or_else(
            || grouped_rect_map(&old_board, &old_layout),
            SizeTransitionState::current_rects,
        );
        for group_id in affected_groups {
            self.tile_board
                .materialize_group_positions(&group_id, grid.columns, grid.tile_gap_dip);
        }
        let changed = resize_tiles(&mut self.tile_board.tiles, indices, size);
        if changed == 0 {
            return false;
        }
        self.clear_rename();
        self.tile_board.tiles = self.tile_board.tiles.clone();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.tiles_pending = true;
        self.reset_canvas_motion_state(true, true);
        let new_layout = self.geometry().grid.grouped_layout(&self.tile_board);
        let affected_ids: Vec<String> = old_board
            .tiles
            .iter()
            .zip(&self.tile_board.tiles)
            .filter(|(old, new)| old.id == new.id && old.size != new.size)
            .map(|(old, _)| old.id.clone())
            .collect();
        let transition_ms =
            self.scaled_animation_duration(bicktop_core::tile_style::SIZE_TRANSITION_MS);
        let other_ms =
            self.scaled_animation_duration(bicktop_core::tile_style::SIZE_TRANSITION_OTHER_TILE_MS);
        self.size_transition = SizeTransitionState::new(
            from_rects,
            grouped_rect_map(&self.tile_board, &new_layout),
            &old_board.tiles,
            &self.tile_board.tiles,
            affected_ids,
            transition_ms,
            other_ms,
        );
        self.refresh_visible_folder_snapshots();
        true
    }

    pub fn push_undo_snapshot(&mut self) {
        const MAX_UNDO_STEPS: usize = 15;
        if self.undo_stack.last() == Some(&self.tile_board) {
            return;
        }
        self.undo_stack.push(self.tile_board.clone());
        if self.undo_stack.len() > MAX_UNDO_STEPS {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn undo_board(&mut self) -> bool {
        let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.tile_board, previous);
        self.redo_stack.push(current);
        self.clear_rename();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reset_canvas_motion_state(false, false);
        self.reset_folder_list_focus();
        self.tiles_pending = true;
        self.status_text = "已撤销（Ctrl+Y 重做）".to_owned();
        self.status_is_error = false;
        true
    }

    pub fn redo_board(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.tile_board, next);
        self.undo_stack.push(current);
        self.clear_rename();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reset_canvas_motion_state(false, false);
        self.reset_folder_list_focus();
        self.tiles_pending = true;
        self.status_text = "已重做（Ctrl+Z 撤销）".to_owned();
        self.status_is_error = false;
        true
    }

    pub fn compact_all_tiles(&mut self) -> bool {
        if !self
            .tile_board
            .tiles
            .iter()
            .any(|tile| tile.grid_col.is_some() || tile.grid_row.is_some())
        {
            return false;
        }
        self.push_undo_snapshot();
        if !self.tile_board.compact_all_positions() {
            return false;
        }
        self.reset_canvas_motion_state(false, false);
        self.tiles_pending = true;
        self.status_text = "已紧凑整理磁贴（Ctrl+Z 撤销）".to_owned();
        self.status_is_error = false;
        true
    }

    pub fn compact_group_tiles(&mut self, group_id: &str) -> bool {
        if !self.tile_board.tiles.iter().any(|tile| {
            tile.group == group_id && (tile.grid_col.is_some() || tile.grid_row.is_some())
        }) {
            return false;
        }
        self.push_undo_snapshot();
        if !self.tile_board.compact_group_positions(group_id) {
            return false;
        }
        self.reset_canvas_motion_state(false, false);
        self.tiles_pending = true;
        self.status_text = "已紧凑整理本组磁贴（Ctrl+Z 撤销）".to_owned();
        self.status_is_error = false;
        true
    }

    pub fn unpin_selected(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let selected = self.selection.selected_indices();
        let removed_label = if selected.len() == 1 {
            self.tile_board
                .tiles
                .get(selected[0])
                .map(|tile| tile.display_title())
                .unwrap_or_default()
        } else {
            format!("{} 个磁贴", selected.len())
        };
        let grid = self.geometry().grid;
        let affected_groups: Vec<String> = selected
            .iter()
            .filter_map(|&index| self.tile_board.tiles.get(index).map(|t| t.group.clone()))
            .collect();
        self.push_undo_snapshot();
        for group_id in affected_groups {
            self.tile_board
                .materialize_group_positions(&group_id, grid.columns, grid.tile_gap_dip);
        }
        for index in selected.into_iter().rev() {
            let _ = unpin_tile(&mut self.tile_board, index);
        }
        self.clear_rename();
        self.tile_board.tiles = self.tile_board.tiles.clone();
        self.tile_board.groups = self.tile_board.groups.clone();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reset_canvas_motion_state(false, false);
        self.reset_folder_list_focus();
        self.tiles_pending = true;
        self.status_text = format!("已取消固定“{removed_label}”（Ctrl+Z 撤销）");
        self.status_is_error = false;
        true
    }

    pub(super) fn begin_rename_tile(&mut self, index: usize) -> bool {
        let Some(tile) = self.tile_board.tiles.get(index) else {
            return false;
        };
        self.rename_state = Some(RenameState {
            target: RenameTarget::Tile { index },
            text: tile.display_title(),
        });
        self.pending_high_surrogate = None;
        self.status_text = "输入新标题 · Enter 保存 · Esc 取消".to_owned();
        self.status_is_error = false;
        true
    }

    pub fn begin_rename_selected(&mut self) -> bool {
        let Some(index) = self.selected_primary() else {
            return false;
        };
        self.begin_rename_tile(index)
    }

    pub fn begin_rename_group(&mut self, group_index: usize) -> bool {
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let Some(group) = layout.groups.get(group_index) else {
            return false;
        };
        self.rename_state = Some(RenameState {
            target: RenameTarget::Group {
                group_id: group.group_id.clone(),
            },
            text: group.title.clone(),
        });
        self.pending_high_surrogate = None;
        self.status_text = "输入新分组标题 · Enter 保存 · Esc 取消".to_owned();
        self.status_is_error = false;
        true
    }

    pub(super) fn begin_rename_group_by_id(&mut self, group_id: &str) -> bool {
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let Some(group_index) = layout
            .groups
            .iter()
            .position(|group| group.group_id == group_id)
        else {
            return false;
        };
        self.begin_rename_group(group_index)
    }

    pub(super) fn toggle_group_header(&mut self, group_index: usize) -> bool {
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let Some(group) = layout.groups.get(group_index) else {
            return false;
        };
        let group_id = group.group_id.clone();
        if !self.tile_board.toggle_group_collapsed(&group_id) {
            return false;
        }
        self.tile_board.groups = self.tile_board.groups.clone();
        self.tiles_pending = true;
        self.reset_canvas_motion_state(false, false);
        self.hovered_group_header = Some(group_index);
        self.reset_folder_list_focus();
        self.refresh_visible_folder_snapshots();
        true
    }

    pub(super) fn toggle_group_by_id(&mut self, group_id: &str) -> bool {
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let Some(group_index) = layout
            .groups
            .iter()
            .position(|group| group.group_id == group_id)
        else {
            return false;
        };
        self.toggle_group_header(group_index)
    }

    pub fn rename_input_char(&mut self, character: char) -> bool {
        if character.is_control() {
            return false;
        }
        let Some(state) = self.rename_state.as_mut() else {
            return false;
        };
        if state.text.chars().count() >= 128 {
            return false;
        }
        state.text.push(character);
        true
    }

    /// Feeds one WM_CHAR UTF-16 code unit into the active rename editor.
    /// Surrogate pairs are combined before inserting into the Rust `String`.
    pub fn rename_input_utf16(&mut self, unit: u16) -> bool {
        if self.rename_state.is_none() {
            self.pending_high_surrogate = None;
            return false;
        }
        decode_utf16_unit(&mut self.pending_high_surrogate, unit)
            .is_some_and(|character| self.rename_input_char(character))
    }

    pub fn rename_backspace(&mut self) -> bool {
        let Some(state) = self.rename_state.as_mut() else {
            self.pending_high_surrogate = None;
            return false;
        };
        backspace_rename_text(&mut self.pending_high_surrogate, &mut state.text)
    }

    pub fn confirm_rename(&mut self) -> bool {
        self.pending_high_surrogate = None;
        let Some(state) = self.rename_state.take() else {
            return false;
        };
        self.clear_regular_status();
        match state.target {
            RenameTarget::Tile { index } => self.rename_tile(index, &state.text),
            RenameTarget::Group { group_id } => self.rename_group_target(&group_id, &state.text),
        }
    }

    pub fn cancel_rename(&mut self) -> bool {
        self.pending_high_surrogate = None;
        let had_rename = self.rename_state.take().is_some();
        if had_rename {
            self.clear_regular_status();
        }
        had_rename
    }

    pub(super) fn rename_tile(&mut self, index: usize, title: &str) -> bool {
        let clean = title.trim().replace('\0', "");
        let Some(tile) = self.tile_board.tiles.get(index) else {
            return false;
        };
        let changed =
            tile.title_override.as_deref() != (!clean.is_empty()).then_some(clean.as_str());
        if let Some(tile) = self.tile_board.tiles.get_mut(index) {
            tile.title_override = (!clean.is_empty()).then_some(clean);
        }
        if changed {
            self.tile_board.tiles = self.tile_board.tiles.clone();
            self.tiles_pending = true;
        }
        true
    }

    pub(super) fn rename_group_target(&mut self, group_id: &str, title: &str) -> bool {
        let clean = title.replace('\0', "");
        let clean = clean.trim();
        let changed = self.tile_board.rename_group(group_id, clean);
        if changed {
            self.tile_board.groups = self.tile_board.groups.clone();
            self.tiles_pending = true;
        }
        true
    }

    pub fn toggle_selected_live(&mut self) -> bool {
        let Some(primary) = self.selected_primary() else {
            return false;
        };
        let target = match self.tile_board.tiles.get(primary) {
            Some(tile) if tile.size != TileSize::Small => !tile.live_enabled,
            _ => return false,
        };
        let selected = self.selection.selected_indices();
        let mut changed = false;
        for index in selected {
            if let Some(tile) = self.tile_board.tiles.get_mut(index)
                && tile.size != TileSize::Small
                && tile.live_enabled != target
            {
                tile.live_enabled = target;
                changed = true;
            }
        }
        if changed {
            self.tile_board.tiles = self.tile_board.tiles.clone();
            self.tiles_pending = true;
            self.live_tile_phases.clear();
            self.dragging_folder_scrollbar = None;
            self.folder_scrollbar_hovered_key = None;
            self.refresh_visible_folder_snapshots();
        }
        changed
    }

    pub fn set_selected_color(&mut self, color_override: Option<u8>) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let clean = color_override.filter(|index| usize::from(*index) < TILE_COLOR_PRESETS.len());
        let selected = self.selection.selected_indices();
        let mut changed = false;
        for index in selected {
            if let Some(tile) = self.tile_board.tiles.get_mut(index)
                && tile.color_override != clean
            {
                tile.color_override = clean;
                changed = true;
            }
        }
        if changed {
            self.tile_board.tiles = self.tile_board.tiles.clone();
            self.tiles_pending = true;
        }
        changed
    }
}
