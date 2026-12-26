use super::*;

impl App {
    pub fn refresh_current_view(&mut self) -> bool {
        self.resync_desktop_tiles();
        true
    }

    /// Applies changes saved by the independent settings window without
    /// persisting them back through the main window's debounce path.
    pub fn apply_external_settings(&mut self, settings: Settings) {
        if self.settings.run_mode != settings.run_mode {
            // A deliberate persisted mode change supersedes the one-launch CLI override.
            self.launch_mode_override = None;
        }
        self.settings = settings;
        self.settings.sanitize();
        self.settings_pending = false;
        self.refresh_animation_preference();
        self.refresh_metrics();
        self.refresh_list_model();
        self.clamp_scroll();
        self.resize_search_panel_to_content();
        self.refresh_visible_folder_snapshots();
        self.sync_visible_icons();
    }

    /// Polls `settings.json` for direct edits. The atomic store validates each
    /// field independently, so a malformed field cannot take down the shell.
    pub fn reload_settings_if_changed(&mut self) -> bool {
        if self.settings_pending {
            return false;
        }
        match self.store.load() {
            Ok(outcome) => {
                if outcome.settings == self.settings {
                    if let Some(warning) = outcome.warning
                        && self.status_text != warning
                    {
                        self.status_text = warning;
                        self.status_is_error = true;
                        return true;
                    }
                    return false;
                }
                self.apply_external_settings(outcome.settings);
                if let Some(warning) = outcome.warning {
                    self.status_text = warning;
                    self.status_is_error = true;
                } else {
                    self.clear_regular_status();
                }
                true
            }
            Err(error) => {
                self.status_text = format!("热加载设置失败：{error}");
                self.status_is_error = true;
                false
            }
        }
    }

    pub fn persist_settings(&mut self) {
        self.settings_pending = false;
        if let Err(error) = self.store.save(&self.settings) {
            self.status_text = format!("保存设置失败：{error}");
            self.status_is_error = true;
        }
    }

    pub fn persist_tiles(&mut self) {
        if !self.tiles_pending {
            return;
        }
        if self.tile_load_state == TileLoadState::Corrupt {
            self.tiles_pending = false;
            self.status_text =
                "磁贴配置处于损坏保护状态，拒绝覆盖 tiles.json；请先修复或移走该文件".to_owned();
            self.status_is_error = true;
            return;
        }
        self.tiles_pending = false;
        match self.tile_store.save(&self.tile_board) {
            Ok(()) => {
                self.tile_load_state = TileLoadState::Loaded;
            }
            Err(error) => {
                self.status_text = format!("保存磁贴配置失败：{error}");
                self.status_is_error = true;
            }
        }
    }

    pub fn persist_pending(&mut self) {
        if self.settings_pending {
            self.persist_settings();
        }
        self.persist_tiles();
    }

    pub fn resync_desktop_tiles(&mut self) {
        if self.tile_load_state == TileLoadState::Corrupt {
            self.status_text =
                "磁贴配置处于损坏保护状态，拒绝覆盖 tiles.json；请先修复或移走该文件".to_owned();
            self.status_is_error = true;
            return;
        }
        let candidates = match scan_desktop_candidates() {
            Ok(candidates) => candidates,
            Err(error) => {
                self.status_text = format!("重新同步桌面磁贴失败：{error}");
                self.status_is_error = true;
                return;
            }
        };
        let report = merge_desktop_tiles(&mut self.tile_board, &candidates);
        if let Err(error) = self.tile_store.save(&self.tile_board) {
            self.status_text = format!("保存桌面磁贴失败：{error}");
            self.status_is_error = true;
            return;
        }
        self.tile_load_state = TileLoadState::Loaded;
        self.tiles_pending = false;
        self.tile_board = self.tile_board.clone();
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.reconcile_rename_state();
        self.reset_canvas_motion_state(true, false);
        let _ = report;
        self.clear_regular_status();
        self.refresh_visible_folder_snapshots();
    }

    /// Imports file-system paths supplied by an Explorer OLE drop into the
    /// desktop tile group without removing or overwriting existing pins.
    pub fn import_dropped_paths(&mut self, paths: Vec<PathBuf>) -> bool {
        if self.tile_load_state == TileLoadState::Corrupt {
            self.status_text =
                "磁贴配置处于损坏保护状态，拒绝导入；请先修复或移走 tiles.json".to_owned();
            self.status_is_error = true;
            return false;
        }
        if paths.is_empty() {
            self.clear_regular_status();
            return false;
        }

        let total = paths.len();
        let mut invalid = 0usize;
        let mut candidates = Vec::with_capacity(total);
        for path in paths {
            if std::fs::metadata(&path).is_err() {
                invalid += 1;
                continue;
            }
            candidates.push(DesktopTileCandidate::new(
                path.to_string_lossy().into_owned(),
                classify_desktop_target(&path),
                None,
            ));
        }
        if candidates.is_empty() {
            self.status_text = format!("未导入拖入项：{invalid} 项路径不可用");
            self.status_is_error = true;
            return false;
        }

        let report = merge_desktop_tiles(&mut self.tile_board, &candidates);
        let changed = report.added > 0;
        if changed {
            self.tiles_pending = true;
            self.tile_board = self.tile_board.clone();
            self.selection.retain_valid(self.tile_board.tiles.len());
            self.reconcile_rename_state();
            self.reset_canvas_motion_state(true, false);
            self.refresh_visible_folder_snapshots();
        }
        let _ = (report, invalid);
        self.clear_regular_status();
        changed
    }
}
