use super::*;

impl App {
    /// Rebuilds the visible icon request set from the current packed canvas.
    /// The request list is bounded by the viewport plus the folder prefetch
    /// margin; off-screen and stale requests are cancelled by `IconService`.
    pub fn sync_visible_icons(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let requests = self.visible_icon_requests();
        self.icons.sync_visible(requests);
    }

    #[must_use]
    pub fn list_geometry(&self) -> ListViewGeometry {
        let bounds = self.geometry().list_bounds;
        ListViewGeometry::new(
            PixelBounds {
                left: bounds.left as f32,
                top: bounds.top as f32,
                right: bounds.right as f32,
                bottom: bounds.bottom as f32,
            },
            self.geometry().scale,
            &self.list_model,
        )
    }

    pub(super) fn visible_list_tile_indices(&self) -> Vec<usize> {
        let geometry = self.list_geometry();
        let margin = FOLDER_PREFETCH_MARGIN_DIP;
        let mut visible = visible_list_tile_indices(
            &geometry.layout,
            geometry.viewport_height_dip,
            self.list_scroll_dip,
            margin,
        );
        visible.extend(visible_list_tile_indices(
            &geometry.layout,
            geometry.viewport_height_dip,
            self.list_scroll_target_dip,
            margin,
        ));
        visible.sort_unstable();
        visible.dedup();
        visible
    }

    pub(super) fn visible_icon_requests(&self) -> Vec<IconRequestSpec> {
        if self.view_mode == ViewMode::List {
            return self
                .visible_list_tile_indices()
                .into_iter()
                .filter_map(|index| self.tile_board.tiles.get(index))
                .map(|tile| {
                    IconRequestSpec::new(
                        &tile.target,
                        tile.kind,
                        icon_pixel_bucket(SMALL_ICON_DIP, self.scale),
                    )
                })
                .collect();
        }
        let geometry = self.geometry();
        let grid = geometry.grid;
        let layout = grid.grouped_layout(&self.tile_board);
        let mut visible = visible_tile_indices(
            &layout.placements,
            self.scroll_dip,
            0.0,
            grid.viewport_height_dip(),
            FOLDER_PREFETCH_MARGIN_DIP,
        );
        visible.extend(visible_tile_indices(
            &layout.placements,
            self.scroll_target_dip,
            0.0,
            grid.viewport_height_dip(),
            FOLDER_PREFETCH_MARGIN_DIP,
        ));
        visible.sort_unstable();
        visible.dedup();
        let mut requests = Vec::with_capacity(visible.len() * 3);
        let mut push = |target: &str, kind: TileSourceKind, display_dip: f32| {
            requests.push(IconRequestSpec::new(
                target,
                kind,
                icon_pixel_bucket(display_dip, self.scale),
            ));
        };
        for index in visible {
            let Some(tile) = self.tile_board.tiles.get(index) else {
                continue;
            };
            let icon_target = tile.custom_icon_path.as_deref().unwrap_or(&tile.target);
            let icon_kind = if tile.custom_icon_path.is_some() {
                TileSourceKind::File
            } else {
                tile.kind
            };
            if tile.kind == TileSourceKind::TileFolder {
                let is_expanded = self.expanded_tile_folder.as_deref() == Some(tile.id.as_str());
                let limit = if is_expanded {
                    tile.folder_children.len()
                } else {
                    9
                };
                for child in tile.folder_children.iter().take(limit) {
                    let c_target = child.custom_icon_path.as_deref().unwrap_or(&child.target);
                    let c_kind = if child.custom_icon_path.is_some() {
                        TileSourceKind::File
                    } else {
                        child.kind
                    };
                    push(
                        c_target,
                        c_kind,
                        if is_expanded {
                            MEDIUM_ICON_DIP
                        } else {
                            MEDIUM_FOLDER_ITEM_ICON_DIP
                        },
                    );
                }
                continue;
            }
            match tile.size {
                TileSize::Small => push(icon_target, icon_kind, SMALL_ICON_DIP),
                TileSize::Medium if tile.kind == TileSourceKind::Folder => {
                    // The folder's own icon supplies the tile accent while the
                    // four preview cells use real child icons.
                    push(icon_target, icon_kind, MEDIUM_ICON_DIP);
                    if let Some(snapshot) = self
                        .folder_snapshots
                        .get(&folder_snapshot_key(Path::new(&tile.target)))
                    {
                        for entry in snapshot.entries.iter().take(MEDIUM_FOLDER_PREVIEW_COUNT) {
                            let target = entry.path.to_string_lossy();
                            push(&target, entry.kind, MEDIUM_FOLDER_ITEM_ICON_DIP);
                        }
                    }
                }
                TileSize::Medium => push(icon_target, icon_kind, MEDIUM_ICON_DIP),
                TileSize::Wide if tile.kind == TileSourceKind::Folder => {
                    push(&tile.target, tile.kind, MEDIUM_ICON_DIP);
                    let Some(placement) = layout
                        .placements
                        .iter()
                        .find(|placement| placement.tile_index == index)
                    else {
                        continue;
                    };
                    let key = folder_snapshot_key(Path::new(&tile.target));
                    if let Some(snapshot) = self.folder_snapshots.get(&key) {
                        let list_layout = FolderListLayout::new(
                            placement.rect.width,
                            placement.rect.height,
                            snapshot.entries.len(),
                        );
                        let scroll = list_layout.clamp_scroll(
                            self.folder_list_scroll.get(&key).copied().unwrap_or(0.0),
                        );
                        let target_scroll = list_layout.clamp_scroll(
                            self.folder_list_scroll_targets
                                .get(&key)
                                .copied()
                                .unwrap_or(scroll),
                        );
                        let mut rows = HashSet::new();
                        for position in [scroll, target_scroll] {
                            let visible_rows = list_layout.visible_rows(position);
                            let start = visible_rows.start.saturating_sub(2);
                            let end = (visible_rows.end + 2).min(snapshot.entries.len());
                            rows.extend(start..end);
                        }
                        let mut rows: Vec<_> = rows.into_iter().collect();
                        rows.sort_unstable();
                        for row in rows {
                            let entry = &snapshot.entries[row];
                            let target = entry.path.to_string_lossy();
                            push(&target, entry.kind, LARGE_FOLDER_ITEM_ICON_DIP);
                        }
                    }
                }
                TileSize::Wide => push(icon_target, icon_kind, MEDIUM_ICON_DIP),
                TileSize::Large if tile.kind == TileSourceKind::Folder => {
                    push(&tile.target, tile.kind, LARGE_HEADER_ICON_DIP);
                    push(&tile.target, tile.kind, LARGE_ICON_DIP);
                    let Some(placement) = layout
                        .placements
                        .iter()
                        .find(|placement| placement.tile_index == index)
                    else {
                        continue;
                    };
                    let key = folder_snapshot_key(Path::new(&tile.target));
                    if let Some(snapshot) = self.folder_snapshots.get(&key) {
                        let list_layout = FolderListLayout::new(
                            placement.rect.width,
                            placement.rect.height,
                            snapshot.entries.len(),
                        );
                        let scroll = list_layout.clamp_scroll(
                            self.folder_list_scroll.get(&key).copied().unwrap_or(0.0),
                        );
                        let target_scroll = list_layout.clamp_scroll(
                            self.folder_list_scroll_targets
                                .get(&key)
                                .copied()
                                .unwrap_or(scroll),
                        );
                        let mut rows = HashSet::new();
                        for position in [scroll, target_scroll] {
                            let visible_rows = list_layout.visible_rows(position);
                            let start = visible_rows.start.saturating_sub(2);
                            let end = (visible_rows.end + 2).min(snapshot.entries.len());
                            rows.extend(start..end);
                        }
                        let mut rows: Vec<_> = rows.into_iter().collect();
                        rows.sort_unstable();
                        for row in rows {
                            let entry = &snapshot.entries[row];
                            let target = entry.path.to_string_lossy();
                            push(&target, entry.kind, LARGE_FOLDER_ITEM_ICON_DIP);
                        }
                    }
                }
                TileSize::Large => {
                    push(icon_target, icon_kind, LARGE_HEADER_ICON_DIP);
                    push(icon_target, icon_kind, LARGE_ICON_DIP);
                }
                TileSize::Custom { cols, rows } => {
                    let min_span = cols.min(rows);
                    let icon_dip = if min_span <= 1 {
                        SMALL_ICON_DIP
                    } else if min_span >= 4 {
                        LARGE_ICON_DIP
                    } else {
                        MEDIUM_ICON_DIP
                    };
                    push(icon_target, icon_kind, icon_dip);
                }
            }
        }
        requests
    }

    /// Drains finished icon jobs on the UI thread and reconciles the visible
    /// set before the next render.
    pub fn poll_icon_results(&mut self) -> usize {
        let accepted = self.icons.poll_results();
        self.sync_visible_icons();
        accepted
    }

    #[must_use]
    pub fn needs_icon_animation(&self) -> bool {
        self.icons.has_pending() && self.icons.animations_enabled()
    }

    pub fn refresh_animation_preference(&mut self) {
        let enabled = system_animations_enabled();
        self.system_animations_enabled = enabled;
        self.icons.set_animations_enabled(enabled);
        self.reset_canvas_motion_state(true, false);
        self.clamp_scroll();
        self.refresh_visible_folder_snapshots();
    }

    #[must_use]
    pub fn geometry(&self) -> UiGeometry {
        let mut geometry = geometry::compute_geometry_with_gaps(
            (self.width, self.height),
            self.scale,
            self.settings.group_units,
            self.settings.tile_scale,
            self.settings.tile_gap_dip,
            self.settings.group_gap_dip,
            (self.work_area_bottom, self.work_area_height),
            self.run_mode,
        );
        geometry.resize_search_panel(self.search_panel_height_dip);
        geometry
    }

    #[must_use]
    pub fn animation_scale(&self) -> f32 {
        self.settings
            .animation_time_scale(self.system_animations_enabled)
    }

    #[must_use]
    pub fn pressed_tile_id(&self) -> Option<&str> {
        self.pressed.as_ref().map(|press| press.tile_id.as_str())
    }

    #[must_use]
    pub fn pressed_tile_elapsed_ms(&self) -> u32 {
        self.pressed.as_ref().map_or(0, |press| press.elapsed_ms)
    }

    #[must_use]
    pub fn hover_progress(&self) -> f32 {
        hover_reveal_progress(
            self.hover_elapsed_ms,
            self.scaled_animation_duration(bicktop_core::tile_ui::HOVER_REVEAL_MS),
        )
    }

    #[must_use]
    pub fn canvas_scrollbar_geometry(&self) -> Option<CanvasScrollbarGeometry> {
        if self.view_mode != ViewMode::Tiles {
            return None;
        }
        let geometry = self.geometry();
        let content = geometry.grid.content_height_dip(&self.tile_board);
        canvas_scrollbar_geometry(&geometry.grid, content)
    }

    #[must_use]
    pub fn canvas_scrollbar_opacity(&self) -> f32 {
        scrollbar_opacity(
            self.scrollbar_idle_ms,
            self.canvas_scrollbar_hovered || self.dragging_canvas_scrollbar.is_some(),
        )
    }

    #[must_use]
    pub fn folder_scrollbar_opacity(&self, key: &str) -> f32 {
        let active = self.folder_scrollbar_hovered_key.as_deref() == Some(key)
            || self.folder_scrollbar_dragging_key().as_deref() == Some(key);
        scrollbar_opacity(
            self.folder_scrollbar_idle_ms
                .get(key)
                .copied()
                .unwrap_or(SCROLLBAR_HIDDEN_IDLE_MS),
            active,
        )
    }

    #[must_use]
    pub fn live_visual_for_tile(&self, tile_id: &str) -> LiveTileVisual {
        let scale = self.animation_scale();
        let clock_ms = (self.live_clock_ms as f64 * f64::from(scale.max(0.0))) as u64;
        let phase = self.live_tile_phases.get(tile_id).copied().flatten();
        live_tile_visual(
            phase,
            clock_ms,
            self.scaled_animation_duration(LIVE_TILE_TRANSITION_MS),
        )
    }
}
