use super::*;

impl<'a> Painter<'a> {
    pub(super) fn draw_tile_preview(
        &self,
        model: &RenderModel<'_>,
        _preview: TilePreview,
        _left_right: f32,
    ) -> Result<(), String> {
        let grid = model.geometry.grid;
        let columns = grid.columns;
        let placements = pack(&model.tile_board.tiles, columns);
        let grid_top = grid.grid_top;
        let grid_bottom = grid.grid_bottom;
        let grid_left = grid.grid_left;

        let clip = rect(
            grid.viewport_left,
            grid_top,
            grid.viewport_right,
            grid_bottom,
        );
        // SAFETY: The target is live and the clip is always paired with the
        // PopAxisAlignedClip call below, including error paths.
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let mut draw_result = Ok(());
        let navigation_offset = if model.animation_kind == AnimationKind::Navigation {
            (1.0 - Easing::Standard.apply_clamped(model.animation_progress)) * 8.0 * self.scale
        } else {
            0.0
        };
        for placement in &placements {
            let Some(tile) = model.tile_board.tiles.get(placement.tile_index) else {
                continue;
            };
            let reveal = model.reveal_for(&tile.id, placement.tile_index);
            if reveal.opacity <= 0.001 {
                continue;
            }
            let mut bounds = rect(
                grid_left + placement.rect.x * self.scale,
                grid_top + placement.rect.y * self.scale,
                grid_left + (placement.rect.x + placement.rect.width) * self.scale,
                grid_top + (placement.rect.y + placement.rect.height) * self.scale,
            );
            let offset = reveal.offset_dip * self.scale + navigation_offset;
            bounds.top += offset;
            bounds.bottom += offset;
            if bounds.bottom <= grid_top || bounds.top >= grid_bottom {
                continue;
            }
            let selected = model.selection.is_selected(placement.tile_index);
            let hovered = model.hovered == Some(placement.tile_index);
            draw_result = self.with_opacity(reveal.opacity, || {
                self.draw_preview_tile(
                    tile,
                    placement.tile_index,
                    bounds,
                    selected,
                    hovered,
                    model.tile_color_mode,
                )
            });
            if draw_result.is_err() {
                break;
            }
        }
        // SAFETY: Balances the successful PushAxisAlignedClip above.
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        draw_result?;

        let padding = self.px(22.0);
        let left = grid.viewport_left + padding;
        let right = (grid.viewport_right - padding).max(left + self.px(1.0));
        if placements.is_empty() {
            let center_top = grid_top + (grid_bottom - grid_top) * 0.42;
            self.text_center(
                "暂无磁贴",
                QUIET_HEADING,
                TEXT_MUTED,
                rect(left, center_top, right, center_top + self.px(30.0)),
            )?;
        }

        let content_height = placements
            .iter()
            .map(|placement| placement.rect.y + placement.rect.height)
            .fold(0.0_f32, f32::max)
            * self.scale;
        let viewport_height = (grid_bottom - grid_top).max(1.0);
        if content_height > viewport_height {
            let track_width = self.px(4.0);
            let track_left = (right - self.px(5.0)).max(padding);
            let track = rect(
                track_left,
                grid_top + self.px(4.0),
                track_left + track_width,
                grid_bottom - self.px(4.0),
            );
            self.round_rect(
                track,
                track_width * 0.5,
                fade(OUTLINE, 0.62),
                fade(OUTLINE, 0.0),
                0.0,
            );
            let thumb_height =
                (track.bottom - track.top) * (viewport_height / content_height).clamp(0.16, 1.0);
            let thumb_top = track.top
                + (track.bottom - track.top - thumb_height)
                    * (model.scroll / (content_height - viewport_height).max(1.0)).clamp(0.0, 1.0);
            self.round_rect(
                rect(track.left, thumb_top, track.right, thumb_top + thumb_height),
                track_width * 0.5,
                fade(self.accent, 0.72),
                fade(self.accent, 0.0),
                0.0,
            );
        }

        Ok(())
    }

    pub(super) fn draw_preview_tile(
        &self,
        tile: &Tile,
        index: usize,
        bounds: D2D_RECT_F,
        selected: bool,
        hovered: bool,
        color_mode: TileColorMode,
    ) -> Result<(), String> {
        let (base, accent) = resolve_tile_palette(color_mode, tile, index, None, self.accent);
        let fill = if selected {
            mix_color(base, TEXT_PRIMARY, 0.12)
        } else if hovered {
            mix_color(base, TEXT_PRIMARY, HOVER_BRIGHTNESS)
        } else {
            base
        };
        let outline = if selected {
            self.accent
        } else if hovered {
            fade(TEXT_PRIMARY, 0.35)
        } else {
            fade(TEXT_PRIMARY, 0.08)
        };
        let outline_width = if selected {
            self.px(2.0).max(1.0)
        } else {
            self.px(1.0)
        };
        self.round_rect(
            bounds,
            self.px(bicktop_core::DEFAULT_TILE_CORNER_RADIUS_DIP),
            fill,
            outline,
            outline_width,
        );
        let title = tile.display_title();
        let tile_ink = tile_text_color(base);
        let name_inset = self.px(bicktop_core::tile_style::TILE_NAME_INSET_DIP);
        match tile.size {
            TileSize::Small => {
                let side = self.px(SMALL_ICON_DIP);
                let icon = rect(
                    (bounds.left + bounds.right - side) * 0.5,
                    (bounds.top + bounds.bottom - side) * 0.5,
                    (bounds.left + bounds.right + side) * 0.5,
                    (bounds.top + bounds.bottom + side) * 0.5,
                );
                self.draw_preview_icon(tile.kind, &title, icon, accent)?;
            }
            TileSize::Medium | TileSize::Wide => {
                let display_dip = if tile.size == TileSize::Wide {
                    WIDE_ICON_DIP
                } else {
                    MEDIUM_ICON_DIP
                };
                let side = self.px(display_dip);
                let icon = rect(
                    (bounds.left + bounds.right - side) * 0.5,
                    (bounds.top + bounds.bottom - side) * 0.5,
                    (bounds.left + bounds.right + side) * 0.5,
                    (bounds.top + bounds.bottom + side) * 0.5,
                );
                self.draw_preview_icon(tile.kind, &title, icon, accent)?;
                let title_right = if tile.kind == TileSourceKind::Folder {
                    bounds.right - self.px(bicktop_core::FOLDER_LIST_DETAIL_WIDTH_DIP)
                } else {
                    bounds.right - name_inset
                };
                self.text_left(
                    &title,
                    TextSpec::ui(bicktop_core::tile_style::TILE_NAME_FONT_DIP, WEIGHT_NORMAL),
                    tile_ink,
                    rect(
                        bounds.left + name_inset,
                        bounds.bottom - self.px(30.0),
                        title_right.max(bounds.left + self.px(38.0)),
                        bounds.bottom - name_inset,
                    ),
                )?;
                if tile.kind == TileSourceKind::Folder {
                    self.text_right(
                        &format!("{} 项", preview_item_count(index)),
                        TextSpec::ui(11.0, WEIGHT_NORMAL),
                        fade(tile_ink, 0.78),
                        rect(
                            bounds.right - self.px(bicktop_core::FOLDER_LIST_DETAIL_WIDTH_DIP),
                            bounds.bottom - self.px(30.0),
                            bounds.right - name_inset,
                            bounds.bottom - name_inset,
                        ),
                    )?;
                }
            }
            TileSize::Large | TileSize::Custom { .. } => {
                let display_dip = match tile.size {
                    TileSize::Large => LARGE_ICON_DIP,
                    TileSize::Custom { cols, rows } => {
                        let min_span = cols.min(rows);
                        if min_span <= 1 {
                            SMALL_ICON_DIP
                        } else if min_span >= 4 {
                            LARGE_ICON_DIP
                        } else {
                            MEDIUM_ICON_DIP
                        }
                    }
                    _ => MEDIUM_ICON_DIP,
                };
                let side = self.px(display_dip);
                let big_icon = rect(
                    (bounds.left + bounds.right - side) * 0.5,
                    (bounds.top + bounds.bottom - side) * 0.5,
                    (bounds.left + bounds.right + side) * 0.5,
                    (bounds.top + bounds.bottom + side) * 0.5,
                );
                self.draw_preview_icon(tile.kind, &title, big_icon, accent)?;
                self.text_left(
                    &title,
                    TextSpec::ui(bicktop_core::tile_style::TILE_NAME_FONT_DIP, WEIGHT_NORMAL),
                    tile_ink,
                    rect(
                        bounds.left + name_inset,
                        bounds.bottom - self.px(30.0),
                        bounds.right - name_inset,
                        bounds.bottom - name_inset,
                    ),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn draw_icon_bitmap(
        &self,
        image: &IconPixels,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: image.width,
            height: image.height,
        };
        let pitch = image.width.saturating_mul(4);
        // SAFETY: `image` was validated to contain exactly
        // `width * height * 4` top-down premultiplied BGRA bytes, and the
        // Direct2D target is alive on this UI thread. CreateBitmap copies the
        // source pixels before this call returns.
        let bitmap = unsafe {
            self.target
                .CreateBitmap(size, Some(image.pixels.as_ptr().cast()), pitch, &properties)
        }
        .map_err(|error| format!("创建 Direct2D 图标位图失败：{error}"))?;
        let destination = rect(
            bounds.left.round(),
            bounds.top.round(),
            bounds.right.round(),
            bounds.bottom.round(),
        );
        // SAFETY: The bitmap and target are live, the destination contains
        // finite device-pixel coordinates, and the bitmap is released after
        // the draw command has been recorded.
        unsafe {
            self.target.DrawBitmap(
                &bitmap,
                Some(&destination),
                self.opacity.get().clamp(0.0, 1.0),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        Ok(())
    }

    pub(super) fn draw_icon_or_fallback(
        &self,
        icons: Option<&IconService>,
        draw: IconDraw<'_>,
    ) -> Result<(), String> {
        let IconDraw {
            target,
            kind,
            title,
            bounds,
            accent,
            display_dip,
        } = draw;
        let pixel_size = icon_pixel_bucket(display_dip, self.scale);
        if let Some(image) = visible_icon(icons, target, kind, display_dip, self.scale) {
            let expected = (image.width as usize)
                .checked_mul(image.height as usize)
                .and_then(|pixels| pixels.checked_mul(4));
            if image.width > 0
                && image.height > 0
                && expected.is_some_and(|bytes| bytes == image.pixels.len())
            {
                return self.draw_icon_bitmap(image, bounds);
            }
        }
        let loading = icons.is_some_and(|service| service.is_loading(target, kind, pixel_size));
        let placeholder_accent = if loading {
            let wave = icons.map_or(0.5, IconService::placeholder_wave);
            mix_color(accent, TEXT_PRIMARY, 0.08 + wave * 0.18)
        } else {
            accent
        };
        self.draw_preview_icon(kind, title, bounds, placeholder_accent)
    }

    pub(super) fn draw_preview_icon(
        &self,
        kind: TileSourceKind,
        title: &str,
        bounds: D2D_RECT_F,
        accent: D2D1_COLOR_F,
    ) -> Result<(), String> {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        match kind {
            TileSourceKind::Folder | TileSourceKind::TileFolder => {
                let tab = rect(
                    bounds.left,
                    bounds.top + height * 0.12,
                    bounds.left + width * 0.48,
                    bounds.top + height * 0.31,
                );
                self.round_rect(
                    tab,
                    width * 0.07,
                    fade(accent, 0.96),
                    fade(accent, 0.0),
                    0.0,
                );
                let body = rect(
                    bounds.left,
                    bounds.top + height * 0.25,
                    bounds.right,
                    bounds.bottom,
                );
                self.round_rect(
                    body,
                    width * 0.1,
                    fade(accent, 0.88),
                    fade(TEXT_PRIMARY, 0.28),
                    self.px(1.0),
                );
                self.line(
                    body.left + width * 0.14,
                    body.top + height * 0.45,
                    body.right - width * 0.14,
                    body.top + height * 0.45,
                    fade(TEXT_PRIMARY, 0.58),
                    self.px(1.0),
                );
                self.line(
                    body.left + width * 0.14,
                    body.top + height * 0.62,
                    body.right - width * 0.28,
                    body.top + height * 0.62,
                    fade(TEXT_PRIMARY, 0.38),
                    self.px(1.0),
                );
            }
            TileSourceKind::Application => {
                self.round_rect(
                    bounds,
                    width * 0.2,
                    accent,
                    fade(TEXT_PRIMARY, 0.36),
                    self.px(1.0),
                );
                let glyph = title
                    .chars()
                    .find(|character| character.is_alphanumeric())
                    .map(|character| character.to_uppercase().collect::<String>())
                    .unwrap_or_else(|| "A".to_owned());
                self.text_center(
                    &glyph,
                    TextSpec::ui((height * 0.48).max(11.0), WEIGHT_BOLD),
                    color(9, 25, 38),
                    bounds,
                )?;
            }
            TileSourceKind::File => {
                let page = rect(
                    bounds.left + width * 0.15,
                    bounds.top + height * 0.05,
                    bounds.right - width * 0.13,
                    bounds.bottom - height * 0.04,
                );
                self.round_rect(
                    page,
                    width * 0.08,
                    color(232, 240, 247),
                    fade(TEXT_PRIMARY, 0.45),
                    self.px(1.0),
                );
                let fold = (page.right - page.left) * 0.24;
                self.fill_rect(
                    rect(page.right - fold, page.top, page.right, page.top + fold),
                    fade(accent, 0.84),
                );
                for line in 0..3 {
                    let y = page.top + height * (0.38 + line as f32 * 0.14);
                    self.line(
                        page.left + width * 0.13,
                        y,
                        page.right - width * (if line == 2 { 0.2 } else { 0.12 }),
                        y,
                        fade(color(37, 61, 83), 0.72),
                        self.px(1.0).max(1.0),
                    );
                }
            }
        }
        Ok(())
    }
}
