use super::*;

impl App {
    pub(super) fn folder_list_context(
        &self,
        tile_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(FolderListLayout, String, f32, f32, f32)> {
        let tile = self.tile_board.tiles.get(tile_index)?;
        if !matches!(tile.size, TileSize::Large | TileSize::Wide)
            || tile.kind != TileSourceKind::Folder
        {
            return None;
        }
        if !self.folder_preview_input_enabled(tile_index) {
            return None;
        }
        let key = folder_snapshot_key(Path::new(&tile.target));
        let snapshot = self.folder_snapshots.get(&key)?;
        let geometry = self.geometry();
        let packed = geometry.grid.grouped_layout(&self.tile_board);
        let placement = packed
            .placements
            .iter()
            .find(|placement| placement.tile_index == tile_index)?;
        let scale = geometry.grid.scale.max(0.1);
        let local_x = (x as f32 - geometry.grid.grid_left) / scale - placement.rect.x;
        let local_y =
            (y as f32 - geometry.grid.grid_top) / scale + self.scroll_dip - placement.rect.y;
        let layout = FolderListLayout::new(
            placement.rect.width,
            placement.rect.height,
            snapshot.entries.len(),
        );
        let scroll = layout.clamp_scroll(self.folder_list_scroll.get(&key).copied().unwrap_or(0.0));
        Some((layout, key, scroll, local_x, local_y))
    }

    pub(super) fn folder_preview_input_enabled(&self, _tile_index: usize) -> bool {
        false
    }

    pub(super) fn folder_list_row_at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let tile_index = self.tile_at(x, y)?;
        let (layout, _key, scroll, local_x, local_y) =
            self.folder_list_context(tile_index, x, y)?;
        if layout.max_scroll() > 0.0 && layout.scrollbar_hit(local_x, local_y) {
            return None;
        }
        layout
            .row_at(local_x, local_y, scroll)
            .map(|row| (tile_index, row))
    }

    pub(crate) fn folder_list_scrollbar_at(
        &self,
        x: i32,
        y: i32,
    ) -> Option<(usize, FolderListLayout, String, f32, f32)> {
        let tile_index = self.tile_at(x, y)?;
        let (layout, key, scroll, local_x, local_y) = self.folder_list_context(tile_index, x, y)?;
        (layout.max_scroll() > 0.0 && layout.scrollbar_hit(local_x, local_y))
            .then_some((tile_index, layout, key, scroll, local_y))
    }

    pub(super) fn folder_list_wheel_target_at(
        &self,
        x: i32,
        y: i32,
    ) -> Option<(FolderListLayout, String, f32)> {
        let tile_index = self.tile_at(x, y)?;
        let (layout, key, _visual_scroll, local_x, local_y) =
            self.folder_list_context(tile_index, x, y)?;
        let target = layout.clamp_scroll(
            self.folder_list_scroll_targets
                .get(&key)
                .copied()
                .or_else(|| self.folder_list_scroll.get(&key).copied())
                .unwrap_or(0.0),
        );
        (local_x >= 0.0
            && local_x <= layout.width
            && local_y >= layout.content_top
            && local_y < layout.content_bottom)
            .then_some((layout, key, target))
    }

    pub(super) fn set_folder_list_scroll_visual(
        &mut self,
        key: &str,
        layout: &FolderListLayout,
        scroll_dip: f32,
    ) -> bool {
        let next = layout.clamp_scroll(scroll_dip);
        let previous =
            layout.clamp_scroll(self.folder_list_scroll.get(key).copied().unwrap_or(0.0));
        if (next - previous).abs() < 0.01 {
            return false;
        }
        if next <= 0.01 {
            self.folder_list_scroll.remove(key);
        } else {
            self.folder_list_scroll.insert(key.to_owned(), next);
        }
        true
    }

    pub(super) fn set_folder_list_scroll_target(
        &mut self,
        key: &str,
        layout: &FolderListLayout,
        scroll_dip: f32,
    ) -> bool {
        let next = layout.clamp_scroll(scroll_dip);
        let previous = layout.clamp_scroll(
            self.folder_list_scroll_targets
                .get(key)
                .copied()
                .unwrap_or(0.0),
        );
        if (next - previous).abs() < 0.01 {
            return false;
        }
        if next <= 0.01 {
            self.folder_list_scroll_targets.remove(key);
        } else {
            self.folder_list_scroll_targets.insert(key.to_owned(), next);
        }
        true
    }

    pub(super) fn set_folder_list_scroll_immediate(
        &mut self,
        key: &str,
        layout: &FolderListLayout,
        scroll_dip: f32,
    ) -> bool {
        let target_changed = self.set_folder_list_scroll_target(key, layout, scroll_dip);
        let visual_changed = self.set_folder_list_scroll_visual(key, layout, scroll_dip);
        target_changed || visual_changed
    }

    pub(super) fn update_folder_scrollbar_drag(&mut self, x: i32, y: i32) -> bool {
        let Some(drag) = self.dragging_folder_scrollbar else {
            return false;
        };
        if !self.folder_preview_input_enabled(drag.tile_index) {
            self.dragging_folder_scrollbar = None;
            self.folder_scrollbar_hovered_key = None;
            return true;
        }
        let Some((layout, key, _scroll, _local_x, local_y)) =
            self.folder_list_context(drag.tile_index, x, y)
        else {
            return false;
        };
        let next = layout.scroll_from_thumb_y(local_y, drag.grab_offset_dip);
        self.folder_scrollbar_idle_ms.insert(key.clone(), 0);
        self.folder_scrollbar_hovered_key = Some(key.clone());
        self.set_folder_list_scroll_immediate(&key, &layout, next)
    }

    pub(super) fn begin_folder_scrollbar_drag(&mut self, x: i32, y: i32) -> bool {
        let Some((tile_index, layout, key, scroll, local_y)) = self.folder_list_scrollbar_at(x, y)
        else {
            return false;
        };
        let Some(thumb) = layout.thumb_rect(scroll) else {
            return false;
        };
        let grab_offset_dip = if local_y >= thumb.y && local_y <= thumb.y + thumb.height {
            local_y - thumb.y
        } else {
            thumb.height * 0.5
        };
        let next = layout.scroll_from_thumb_y(local_y, grab_offset_dip);
        let _ = self.set_folder_list_scroll_immediate(&key, &layout, next);
        self.folder_scrollbar_idle_ms.insert(key.clone(), 0);
        self.folder_scrollbar_hovered_key = Some(key);
        self.dragging_folder_scrollbar = Some(FolderScrollbarDrag {
            tile_index,
            grab_offset_dip,
        });
        self.hovered_folder_row = None;
        self.pressed = None;
        self.rebound = None;
        true
    }

    pub fn is_folder_scrollbar_dragging(&self) -> bool {
        self.dragging_folder_scrollbar.is_some()
    }

    pub(super) fn select_folder_row(&mut self, tile_index: usize, row: usize) -> bool {
        let Some(tile) = self.tile_board.tiles.get(tile_index) else {
            return false;
        };
        let key = folder_snapshot_key(Path::new(&tile.target));
        let Some(entry) = self
            .folder_snapshots
            .get(&key)
            .and_then(|snapshot| snapshot.entries.get(row))
        else {
            return false;
        };
        let entry_target = entry.path.to_string_lossy().into_owned();
        self.selection.click(tile_index, false, false);
        self.selected_folder_row = Some(FolderRowSelection {
            tile_index,
            entry_target,
        });
        self.pressed = None;
        self.rebound = None;
        self.clear_rename();
        true
    }

    pub(super) fn open_folder_row_entry(&mut self, tile_index: usize, row: usize) -> bool {
        let Some(tile) = self.tile_board.tiles.get(tile_index) else {
            return false;
        };
        let key = folder_snapshot_key(Path::new(&tile.target));
        let Some(entry) = self
            .folder_snapshots
            .get(&key)
            .and_then(|snapshot| snapshot.entries.get(row))
            .cloned()
        else {
            return false;
        };
        match default_action_for_kind(entry.kind) {
            TileDefaultAction::OpenInExplorer => self.open_in_explorer(&entry.path),
            TileDefaultAction::OpenWithShell => {
                let target = entry.path.to_string_lossy();
                match self.shell_execute("open", target.as_ref(), None) {
                    Ok(()) => true,
                    Err(error) => {
                        self.status_text = format!("无法打开 {}：{error}", entry.name);
                        self.status_is_error = true;
                        false
                    }
                }
            }
        }
    }

    pub(super) fn reset_folder_list_focus(&mut self) {
        self.hovered_folder_row = None;
        self.selected_folder_row = None;
    }

    pub(super) fn folder_row_index(&self, tile_index: usize, entry_target: &str) -> Option<usize> {
        let tile = self.tile_board.tiles.get(tile_index)?;
        let key = folder_snapshot_key(Path::new(&tile.target));
        self.folder_snapshots
            .get(&key)?
            .entries
            .iter()
            .position(|entry| entry.path.to_string_lossy() == entry_target)
    }

    pub(super) fn folder_row_kind(
        &self,
        tile_index: usize,
        entry_target: &str,
    ) -> Option<TileSourceKind> {
        let row = self.folder_row_index(tile_index, entry_target)?;
        let tile = self.tile_board.tiles.get(tile_index)?;
        let key = folder_snapshot_key(Path::new(&tile.target));
        self.folder_snapshots
            .get(&key)?
            .entries
            .get(row)
            .map(|entry| entry.kind)
    }

    #[must_use]
    pub(super) fn current_folder_revision(&mut self, path: &Path) -> u64 {
        let key = folder_snapshot_key(path);
        *self.folder_read_revisions.entry(key).or_insert(1)
    }

    pub fn refresh_visible_folder_snapshots(&mut self) {
        if self.view_mode != ViewMode::Tiles {
            self.folder_service.sync_desired(
                std::iter::empty::<FolderReadSpec>(),
                std::iter::empty::<FolderWatchSpec>(),
            );
            self.live_tile_phases.clear();
            self.folder_scrollbar_hovered_key = None;
            self.folder_scrollbar_idle_ms.clear();
            self.dragging_folder_scrollbar = None;
            self.canvas_scrollbar_hovered = false;
            self.dragging_canvas_scrollbar = None;
            self.scrollbar_idle_ms = SCROLLBAR_HIDDEN_IDLE_MS;
            self.canvas_scrollbar_had_overflow = false;
            self.sync_visible_icons();
            return;
        }
        let geometry = self.geometry();
        let layout = geometry.grid.grouped_layout(&self.tile_board);
        let mut visible = visible_tile_indices(
            &layout.placements,
            self.scroll_dip,
            0.0,
            geometry.grid.viewport_height_dip(),
            FOLDER_PREFETCH_MARGIN_DIP,
        );
        visible.extend(visible_tile_indices(
            &layout.placements,
            self.scroll_target_dip,
            0.0,
            geometry.grid.viewport_height_dip(),
            FOLDER_PREFETCH_MARGIN_DIP,
        ));
        visible.sort_unstable();
        visible.dedup();
        let mut paths = Vec::new();
        let mut seen = HashSet::new();
        for index in visible {
            if let Some(tile) = self.tile_board.tiles.get(index)
                && tile.kind == TileSourceKind::Folder
            {
                let path = PathBuf::from(&tile.target);
                let key = folder_snapshot_key(&path);
                if seen.insert(key) {
                    paths.push(path);
                }
            }
        }
        let mut reads = HashMap::with_capacity(paths.len());
        let mut watches = HashMap::with_capacity(paths.len());
        for path in paths {
            let key = folder_snapshot_key(&path);
            let sort = TileSortMode::default();
            let revision = self.current_folder_revision(&path);
            reads.insert(
                key.clone(),
                FolderReadSpec {
                    path: path.clone(),
                    sort,
                    revision,
                },
            );
            watches.insert(key, FolderWatchSpec { path, sort });
        }
        self.folder_service
            .sync_desired(reads.into_values(), watches.into_values());
        self.live_tile_phases.clear();

        let layouts = self.folder_list_layouts();
        let scrollbar_keys: HashSet<String> = layouts
            .iter()
            .filter(|(_, layout)| layout.max_scroll() > 0.0)
            .map(|(key, _)| key.clone())
            .collect();
        let preview_scrollbar_keys: HashSet<String> = self
            .tile_board
            .tiles
            .iter()
            .enumerate()
            .filter(|(index, _)| self.folder_preview_input_enabled(*index))
            .filter_map(|(_, tile)| {
                let key = folder_snapshot_key(Path::new(&tile.target));
                scrollbar_keys.contains(&key).then_some(key)
            })
            .collect();
        self.folder_scrollbar_idle_ms
            .retain(|key, _| scrollbar_keys.contains(key));
        for key in &scrollbar_keys {
            self.folder_scrollbar_idle_ms
                .entry(key.clone())
                .or_insert(0);
        }
        let folder_drag_invalid = self.dragging_folder_scrollbar.is_some_and(|drag| {
            let Some(tile) = self.tile_board.tiles.get(drag.tile_index) else {
                return true;
            };
            let key = folder_snapshot_key(Path::new(&tile.target));
            !self.folder_preview_input_enabled(drag.tile_index)
                || !preview_scrollbar_keys.contains(&key)
        });
        if folder_drag_invalid {
            self.dragging_folder_scrollbar = None;
            self.folder_scrollbar_hovered_key = None;
        } else if self
            .folder_scrollbar_hovered_key
            .as_ref()
            .is_some_and(|key| !preview_scrollbar_keys.contains(key))
        {
            self.folder_scrollbar_hovered_key = None;
        }

        let canvas_overflow = self.canvas_scrollbar_geometry().is_some();
        if canvas_overflow && !self.canvas_scrollbar_had_overflow {
            self.reset_scrollbar_idle(None);
        } else if !canvas_overflow {
            self.scrollbar_idle_ms = SCROLLBAR_HIDDEN_IDLE_MS;
            self.canvas_scrollbar_hovered = false;
            self.dragging_canvas_scrollbar = None;
        }
        self.canvas_scrollbar_had_overflow = canvas_overflow;
        self.sync_visible_icons();
    }

    /// Drains background folder reads on the UI thread and applies them to the
    /// visible canvas. Results newer than the current requested revision are
    /// kept; stale results are ignored.
    pub fn poll_folder_results(&mut self) -> usize {
        let results = self.folder_service.poll_results();
        let mut accepted = 0usize;
        for result in results {
            if self.apply_folder_read_result(result) {
                accepted += 1;
            }
        }
        if accepted > 0 {
            self.refresh_visible_folder_snapshots();
        }
        accepted
    }

    pub(super) fn apply_folder_read_result(&mut self, result: FolderReadResult) -> bool {
        if self.view_mode != ViewMode::Tiles {
            return false;
        }
        let key = folder_snapshot_key(&result.path);
        let expected = self
            .folder_read_revisions
            .get(&key)
            .copied()
            .unwrap_or(result.revision);
        if result.revision < expected {
            return false;
        }

        self.folder_snapshots.insert(key, result.snapshot.clone());
        if let Some(issue) = &result.snapshot.issue {
            self.status_text = format!("文件夹预览不可用：{}", issue.label());
            self.status_is_error = true;
            return true;
        }
        true
    }

    pub(super) fn open_with_shell(&mut self, tile: &Tile) -> bool {
        match self.shell_execute("open", &tile.target, None) {
            Ok(()) => true,
            Err(error) => {
                self.status_text = format!("无法打开 {}：{error}", tile.display_title());
                self.status_is_error = true;
                false
            }
        }
    }

    pub(super) fn open_in_explorer(&mut self, target: &Path) -> bool {
        let raw_target = target.to_string_lossy().into_owned();
        let path = raw_target.replace('"', "");
        let parameters = if target.is_dir() {
            format!("\"{path}\"")
        } else {
            format!("/select,\"{path}\"")
        };
        match self.shell_execute_with_target(
            "open",
            "explorer.exe",
            Some(&parameters),
            Some(&raw_target),
        ) {
            Ok(()) => true,
            Err(error) => {
                self.status_text = format!("无法打开所在位置：{error}");
                self.status_is_error = true;
                false
            }
        }
    }

    pub(super) fn shell_execute(
        &mut self,
        verb: &str,
        file: &str,
        parameters: Option<&str>,
    ) -> Result<(), String> {
        self.shell_execute_with_target(verb, file, parameters, None)
    }

    pub(super) fn shell_execute_with_target(
        &mut self,
        verb: &str,
        file: &str,
        parameters: Option<&str>,
        dryrun_target: Option<&str>,
    ) -> Result<(), String> {
        self.last_shell_launch = Some(ShellLaunch {
            verb: verb.to_owned(),
            file: file.to_owned(),
            parameters: parameters.map(str::to_owned),
        });
        if cfg!(test) {
            return Ok(());
        }
        if crate::dryrun::enabled("BICKTOP_OPEN_DRYRUN") {
            return crate::dryrun::append("open", verb, dryrun_target.or(Some(file)));
        }
        if shell_actions_disabled() {
            return Ok(());
        }
        let verb = widen(verb);
        let file = widen(file);
        let parameters = parameters.map(widen);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(u32::MAX),
            fMask: SEE_MASK_FLAG_NO_UI,
            hwnd: self.hwnd,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: parameters
                .as_ref()
                .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: All UTF-16 buffers and `info` remain live for the duration of
        // the call, and ShellExecuteExW does not retain them after returning.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|error| error.to_string())
    }
}
