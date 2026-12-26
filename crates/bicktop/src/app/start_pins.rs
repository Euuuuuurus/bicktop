use super::*;

impl App {
    /// Read-only sync of Windows "Pin to Start" entries into the tile board.
    pub fn sync_start_pins(&mut self) -> bool {
        if self.tile_load_state == TileLoadState::Corrupt {
            self.status_text = "磁贴配置处于损坏保护状态，拒绝写入开始固定项".to_owned();
            self.status_is_error = true;
            return true;
        }
        match crate::start_pin_sync::export_start_layout_items() {
            Ok(items) => {
                let report =
                    crate::start_pin_sync::merge_exported_items(&mut self.tile_board, &items);
                self.commit_start_pin_board(report, items.len());
                true
            }
            Err(error) => {
                self.status_text = format!(
                    "Export-StartLayout 不可用：{error}；请在设置中使用“手动选择开始菜单项”"
                );
                self.status_is_error = true;
                true
            }
        }
    }

    /// Fallback import for environments where Export-StartLayout is blocked.
    pub fn import_manual_start_pins(&mut self) -> bool {
        if self.tile_load_state == TileLoadState::Corrupt {
            self.status_text = "磁贴配置处于损坏保护状态，拒绝写入手动固定项".to_owned();
            self.status_is_error = true;
            return true;
        }
        match crate::start_pin_sync::choose_start_menu_shortcuts(self.hwnd) {
            Ok(paths) if paths.is_empty() => false,
            Ok(paths) => {
                let items = crate::start_pin_sync::manual_start_items(&paths);
                let report =
                    crate::start_pin_sync::merge_exported_items(&mut self.tile_board, &items);
                self.commit_start_pin_board(report, items.len());
                true
            }
            Err(error) => {
                self.status_text = format!("无法打开开始菜单程序列表：{error}");
                self.status_is_error = true;
                true
            }
        }
    }

    /// Scans `%APPDATA%\Microsoft\Windows\Start Menu` for `.lnk`/`.url` shortcuts and merges them.
    pub fn sync_user_start_menu(&mut self) -> bool {
        if self.tile_load_state == TileLoadState::Corrupt {
            self.status_text = "磁贴配置处于损坏保护状态，拒绝写入开始菜单项".to_owned();
            self.status_is_error = true;
            return true;
        }
        let paths = match crate::start_pin_sync::scan_user_start_menu_shortcuts() {
            Ok(paths) => paths,
            Err(error) => {
                self.status_text = format!("扫描当前用户开始菜单失败：{error}");
                self.status_is_error = true;
                return true;
            }
        };
        if paths.is_empty() {
            self.status_text = "当前用户开始菜单中未找到快捷方式".to_owned();
            self.status_is_error = false;
            return true;
        }
        self.push_undo_snapshot();
        let report = crate::start_pin_sync::merge_start_menu_shortcuts(
            &mut self.tile_board,
            &paths,
            self.settings.default_tile_size,
        );
        self.tile_board.sanitize();
        if let Err(error) = self.tile_store.save(&self.tile_board) {
            self.status_text = format!("保存开始菜单快捷方式失败：{error}");
            self.status_is_error = true;
            return true;
        }
        self.tile_load_state = TileLoadState::Loaded;
        self.tiles_pending = false;
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reconcile_rename_state();
        self.reset_canvas_motion_state(true, false);
        self.refresh_list_model();
        self.clamp_scroll();
        self.refresh_visible_folder_snapshots();
        self.sync_visible_icons();
        self.status_text = format!(
            "已同步当前用户开始菜单：发现 {} 项，新增 {}，已存在 {}",
            report.discovered, report.added, report.existing
        );
        self.status_is_error = false;
        true
    }

    fn commit_start_pin_board(&mut self, report: bicktop_core::StartPinSyncReport, total: usize) {
        self.tile_board.sanitize();
        if let Err(error) = self.tile_store.save(&self.tile_board) {
            self.status_text = format!("保存开始固定项失败：{error}");
            self.status_is_error = true;
            return;
        }
        self.tile_load_state = TileLoadState::Loaded;
        self.tiles_pending = false;
        self.tile_board = self.tile_board.clone();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reconcile_rename_state();
        self.reset_canvas_motion_state(true, false);
        self.refresh_list_model();
        self.clamp_scroll();
        self.refresh_visible_folder_snapshots();
        self.sync_visible_icons();
        self.status_text = format!(
            "已同步开始固定项：系统 {} 项，新增 {}，已存在 {}，标记取消固定 {}",
            total, report.added, report.existing, report.marked_missing
        );
        self.status_is_error = false;
    }
}
