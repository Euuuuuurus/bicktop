use super::*;

pub(super) const TILE_FOLDER_EXPAND_MS: u32 = 220;

impl App {
    #[must_use]
    pub fn tile_folder_expand_progress(&self) -> f32 {
        if self.tile_folder_expand_duration_ms == 0 {
            return 1.0;
        }
        bicktop_core::Easing::EaseOutCubic.apply_clamped(
            self.tile_folder_expand_elapsed_ms as f32 / self.tile_folder_expand_duration_ms as f32,
        )
    }

    /// Computes the active grouped tile layout with any expanded Win10 tile
    /// folder drawer applied, so rendering and pointer hit-testing always share
    /// the exact pushed-down coordinates.
    #[must_use]
    pub fn active_grouped_layout(&self) -> bicktop_core::GroupedLayout {
        let grid = self.geometry().grid;
        let mut layout = grid.grouped_layout(&self.tile_board);
        if let Some(folder_id) = self.expanded_tile_folder.as_deref() {
            bicktop_core::apply_expanded_tile_folder(
                &mut layout,
                &self.tile_board,
                folder_id,
                self.tile_folder_expand_progress(),
                grid.tile_gap_dip,
            );
        }
        layout
    }

    pub(super) fn toggle_tile_folder(&mut self, folder_id: &str) -> bool {
        let exists = self
            .tile_board
            .tiles
            .iter()
            .any(|t| t.id == folder_id && t.kind == TileSourceKind::TileFolder);
        if !exists {
            return false;
        }
        if self.expanded_tile_folder.as_deref() == Some(folder_id) {
            self.expanded_tile_folder = None;
            self.tile_folder_expand_elapsed_ms = 0;
            self.tile_folder_expand_duration_ms = 0;
        } else {
            self.expanded_tile_folder = Some(folder_id.to_owned());
            let dur = self.scaled_animation_duration(TILE_FOLDER_EXPAND_MS);
            self.tile_folder_expand_duration_ms = dur;
            self.tile_folder_expand_elapsed_ms = if dur == 0 { dur } else { 0 };
        }
        self.refresh_visible_folder_snapshots();
        self.sync_visible_icons();
        true
    }

    pub(super) fn collapse_tile_folder(&mut self) -> bool {
        if self.expanded_tile_folder.take().is_some() {
            self.tile_folder_expand_elapsed_ms = 0;
            self.tile_folder_expand_duration_ms = 0;
            true
        } else {
            false
        }
    }

    pub(super) fn dissolve_tile_folder(&mut self, folder_id: &str) -> bool {
        self.push_undo_snapshot();
        if self.tile_board.dissolve_tile_folder(folder_id) {
            if self.expanded_tile_folder.as_deref() == Some(folder_id) {
                let _ = self.collapse_tile_folder();
            }
            self.selection.retain_valid(self.tile_board.tiles.len());
            self.tiles_pending = true;
            self.refresh_visible_folder_snapshots();
            self.sync_visible_icons();
            self.status_text = "已解散磁贴文件夹（Ctrl+Z 撤销）".to_owned();
            self.status_is_error = false;
            true
        } else {
            false
        }
    }

    pub(super) fn create_empty_tile_folder(&mut self) -> bool {
        self.push_undo_snapshot();
        let group_id = bicktop_core::DESKTOP_GROUP_ID.to_owned();
        let id = self.tile_board.create_empty_tile_folder(&group_id);
        self.tiles_pending = true;
        if let Some(index) = self.tile_board.tiles.iter().position(|t| t.id == id) {
            let _ = self.begin_rename_tile(index);
        }
        true
    }

    pub(super) fn extract_folder_child(&mut self, folder_id: &str, child_index: usize) -> bool {
        self.push_undo_snapshot();
        if self
            .tile_board
            .extract_child_from_folder(folder_id, child_index)
        {
            let still_folder = self
                .tile_board
                .tiles
                .iter()
                .any(|t| t.id == folder_id && t.kind == TileSourceKind::TileFolder);
            if !still_folder && self.expanded_tile_folder.as_deref() == Some(folder_id) {
                let _ = self.collapse_tile_folder();
            }
            self.selection.retain_valid(self.tile_board.tiles.len());
            self.tiles_pending = true;
            self.sync_visible_icons();
            self.status_text = "已移出文件夹（Ctrl+Z 撤销）".to_owned();
            self.status_is_error = false;
            true
        } else {
            false
        }
    }

    pub(super) fn open_folder_child(&mut self, folder_id: &str, child_index: usize) -> bool {
        let Some(target) = self
            .tile_board
            .tiles
            .iter()
            .find(|t| t.id == folder_id && t.kind == TileSourceKind::TileFolder)
            .and_then(|f| f.folder_children.get(child_index))
            .map(|c| c.target.clone())
        else {
            return false;
        };
        if let Err(error) = self.shell_execute("open", &target, None) {
            self.status_text = format!("无法打开：{error}");
            self.status_is_error = true;
            return false;
        }
        if self.run_mode == RunMode::Start && !self.import_mode {
            self.start_hide_requested = true;
        }
        true
    }

    /// Hit-test inside the expanded tile folder drawer (collapse button, header, or child tile).
    pub(super) fn hit_test_expanded_drawer(&self, x_px: i32, y_px: i32) -> DrawerHit {
        if self.expanded_tile_folder.is_none() {
            return DrawerHit::None;
        }
        let grid = self.geometry().grid;
        let layout = self.active_grouped_layout();
        let Some(drawer) = layout.expanded_folder else {
            return DrawerHit::None;
        };
        let scale = grid.scale.max(0.1);
        let x_dip = (x_px as f32 - grid.grid_left) / scale;
        let y_dip = (y_px as f32 - grid.grid_top) / scale + self.scroll_dip;
        if !grid_rect_contains(drawer.drawer_rect, x_dip, y_dip) {
            return DrawerHit::None;
        }
        if grid_rect_contains(drawer.collapse_rect, x_dip, y_dip) {
            return DrawerHit::Collapse;
        }
        if grid_rect_contains(drawer.header_rect, x_dip, y_dip) {
            return DrawerHit::Header {
                folder_tile_index: drawer.folder_tile_index,
            };
        }
        for child in &drawer.child_placements {
            if grid_rect_contains(child.rect, x_dip, y_dip) {
                return DrawerHit::Child {
                    folder_id: drawer.folder_tile_id,
                    child_index: child.tile_index,
                };
            }
        }
        DrawerHit::Background
    }
}

pub(super) enum DrawerHit {
    None,
    Collapse,
    Header {
        folder_tile_index: usize,
    },
    Child {
        folder_id: String,
        child_index: usize,
    },
    Background,
}
