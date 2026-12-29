use super::*;

impl<'a> Painter<'a> {
    pub(super) fn draw_canvas_tile(
        &self,
        tile: &Tile,
        index: usize,
        visual: CanvasTileVisual<'_>,
        transform_scale: f32,
    ) -> Result<(), String> {
        let CanvasTileVisual {
            bounds,
            draw_surface,
            draw_content,
            draw_icon,
            selected,
            focused,
            hovered,
            hover_progress,
            icons,
            corner_radius_dip,
            tile_color_mode,
            tile_opacity,
            global_icon_scale,
            show_tile_labels,
            tile_glass,
            ..
        } = visual;
        let effective_icon_scale = (global_icon_scale * tile.icon_scale_factor()).clamp(0.30, 3.0);
        let (icon_ox_frac, icon_oy_frac) = tile.icon_offset_frac();
        let tile_w = (bounds.right - bounds.left).max(1.0);
        let tile_h = (bounds.bottom - bounds.top).max(1.0);
        let icon_rect_for = |base_dip: f32| {
            let scaled_dip = base_dip * effective_icon_scale;
            let side = self.px(scaled_dip).max(4.0);
            let cx = (bounds.left + bounds.right) * 0.5 + icon_ox_frac * tile_w;
            let cy = (bounds.top + bounds.bottom) * 0.5 + icon_oy_frac * tile_h;
            (
                rect(
                    cx - side * 0.5,
                    cy - side * 0.5,
                    cx + side * 0.5,
                    cy + side * 0.5,
                ),
                scaled_dip,
            )
        };
        let icon_target = tile.custom_icon_path.as_deref().unwrap_or(&tile.target);
        let icon_kind = if tile.custom_icon_path.is_some() {
            TileSourceKind::File
        } else {
            tile.kind
        };
        let header_icon_dip = match tile.size {
            TileSize::Small => SMALL_ICON_DIP,
            TileSize::Medium => MEDIUM_ICON_DIP,
            TileSize::Wide => WIDE_ICON_DIP,
            TileSize::Large => LARGE_HEADER_ICON_DIP,
            TileSize::Custom { cols, rows } => {
                let min_span = cols.min(rows);
                if min_span <= 1 {
                    SMALL_ICON_DIP
                } else if min_span >= 4 {
                    LARGE_HEADER_ICON_DIP
                } else {
                    MEDIUM_ICON_DIP
                }
            }
        };
        let icon_accent = (tile.custom_color.is_none() && tile.color_override.is_none())
            .then(|| {
                visible_icon(icons, icon_target, icon_kind, header_icon_dip, self.scale)
                    .map(|image| color(image.accent[0], image.accent[1], image.accent[2]))
            })
            .flatten();
        let (base, accent) =
            resolve_tile_palette(tile_color_mode, tile, index, icon_accent, self.accent);
        let hover_progress = if hovered {
            hover_progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let base_fill = if selected {
            mix_color(
                base,
                TEXT_PRIMARY,
                0.14 + hover_progress * (HOVER_BRIGHTNESS * 0.5),
            )
        } else {
            mix_color(base, TEXT_PRIMARY, HOVER_BRIGHTNESS * hover_progress)
        };
        let fill = fade(base_fill, tile_opacity);
        let outline = if focused {
            TEXT_PRIMARY
        } else if selected {
            self.accent
        } else {
            mix_color(
                fade(TEXT_PRIMARY, 0.08),
                fade(TEXT_PRIMARY, HOVER_BORDER_ALPHA),
                hover_progress,
            )
        };
        let outline_width = if selected {
            self.px(2.0).max(1.0)
        } else {
            self.px(1.0)
        };
        let corner_radius = self.px(corner_radius_dip);
        if draw_surface {
            if tile_glass.enabled {
                self.draw_liquid_glass_tile_surface(
                    visual,
                    base,
                    corner_radius,
                    outline,
                    outline_width,
                    transform_scale,
                )?;
            } else {
                self.round_rect(bounds, corner_radius, fill, fade(TEXT_PRIMARY, 0.0), 0.0);
                self.draw_tile_hover_lighting(
                    visual,
                    corner_radius,
                    outline_width,
                    transform_scale,
                )?;
                self.round_rect(
                    bounds,
                    corner_radius,
                    fade(TEXT_PRIMARY, 0.0),
                    outline,
                    outline_width,
                );
            }
        }
        if !draw_content {
            return Ok(());
        }
        let title = tile.display_title();
        let tile_ink = if tile_glass.enabled {
            TEXT_PRIMARY
        } else {
            tile_text_color(base)
        };
        let _ = index;
        if tile.kind == TileSourceKind::TileFolder {
            let count = tile.folder_children.len();
            let cols = if count <= 4 { 2usize } else { 3usize };
            let pad = self.px(10.0);
            let cell_gap = self.px(4.0);
            let label_space = if show_tile_labels { self.px(24.0) } else { pad };
            let area_w = (bounds.right - bounds.left - pad * 2.0).max(8.0);
            let area_h = (bounds.bottom - bounds.top - pad - label_space).max(8.0);
            let cell_size = ((area_w - cell_gap * (cols as f32 - 1.0)) / cols as f32)
                .min((area_h - cell_gap * (cols as f32 - 1.0)) / cols as f32)
                .max(4.0);
            let total_w = cell_size * cols as f32 + cell_gap * (cols as f32 - 1.0);
            let origin_x = (bounds.left + bounds.right - total_w) * 0.5;
            let origin_y = bounds.top + pad;
            let max_items = cols * cols;
            if draw_icon {
                for (i, child) in tile.folder_children.iter().take(max_items).enumerate() {
                    let r = i / cols;
                    let c = i % cols;
                    let cx = origin_x + c as f32 * (cell_size + cell_gap);
                    let cy = origin_y + r as f32 * (cell_size + cell_gap);
                    let cell = rect(cx, cy, cx + cell_size, cy + cell_size);
                    self.round_rect(
                        cell,
                        self.px(2.0),
                        fade(TEXT_PRIMARY, 0.12),
                        fade(TEXT_PRIMARY, 0.0),
                        0.0,
                    );
                    let c_target = child.custom_icon_path.as_deref().unwrap_or(&child.target);
                    let c_kind = if child.custom_icon_path.is_some() {
                        TileSourceKind::File
                    } else {
                        child.kind
                    };
                    let inset = (cell_size * 0.14).max(1.0);
                    let icon_rect = rect(
                        cell.left + inset,
                        cell.top + inset,
                        cell.right - inset,
                        cell.bottom - inset,
                    );
                    self.draw_icon_or_fallback(
                        icons,
                        IconDraw {
                            target: c_target,
                            kind: c_kind,
                            title: &child.display_title(),
                            bounds: icon_rect,
                            accent,
                            display_dip: bicktop_core::FOLDER_MEDIUM_ITEM_ICON_DIP,
                        },
                    )?;
                }
            }
            if show_tile_labels {
                let inset = self.px(bicktop_core::tile_style::TILE_NAME_INSET_DIP);
                self.text_left(
                    &title,
                    TextSpec::ui(bicktop_core::tile_style::TILE_NAME_FONT_DIP, WEIGHT_NORMAL),
                    tile_ink,
                    rect(
                        bounds.left + inset,
                        bounds.bottom - self.px(28.0),
                        bounds.right - inset,
                        bounds.bottom - inset,
                    ),
                )?;
            }
            return Ok(());
        }
        match tile.size {
            TileSize::Small => {
                if !draw_icon {
                    return Ok(());
                }
                let (icon, scaled_dip) = icon_rect_for(SMALL_ICON_DIP);
                unsafe {
                    self.target
                        .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let res = self.draw_icon_or_fallback(
                    icons,
                    IconDraw {
                        target: icon_target,
                        kind: icon_kind,
                        title: &title,
                        bounds: icon,
                        accent,
                        display_dip: scaled_dip,
                    },
                );
                unsafe {
                    self.target.PopAxisAlignedClip();
                }
                res
            }
            TileSize::Medium | TileSize::Wide => {
                let display_dip = if tile.size == TileSize::Wide {
                    WIDE_ICON_DIP
                } else {
                    MEDIUM_ICON_DIP
                };
                let (icon, scaled_dip) = icon_rect_for(display_dip);
                if draw_icon {
                    unsafe {
                        self.target
                            .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    let res = self.draw_icon_or_fallback(
                        icons,
                        IconDraw {
                            target: icon_target,
                            kind: icon_kind,
                            title: &title,
                            bounds: icon,
                            accent,
                            display_dip: scaled_dip,
                        },
                    );
                    unsafe {
                        self.target.PopAxisAlignedClip();
                    }
                    res?;
                }
                if show_tile_labels {
                    let inset = self.px(bicktop_core::tile_style::TILE_NAME_INSET_DIP);
                    let label_rect = rect(
                        bounds.left + inset,
                        bounds.bottom - self.px(30.0),
                        bounds.right - inset,
                        bounds.bottom - inset,
                    );
                    if tile_glass.enabled {
                        let sh = self.px(1.0).max(1.0);
                        self.text_left(
                            &title,
                            TextSpec::ui(
                                bicktop_core::tile_style::TILE_NAME_FONT_DIP,
                                WEIGHT_NORMAL,
                            ),
                            fade(color(0, 0, 0), 0.55),
                            rect(
                                label_rect.left + sh,
                                label_rect.top + sh,
                                label_rect.right + sh,
                                label_rect.bottom + sh,
                            ),
                        )?;
                    }
                    self.text_left(
                        &title,
                        TextSpec::ui(bicktop_core::tile_style::TILE_NAME_FONT_DIP, WEIGHT_NORMAL),
                        tile_ink,
                        label_rect,
                    )?;
                }
                Ok(())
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
                let (icon, scaled_dip) = icon_rect_for(display_dip);
                if draw_icon {
                    unsafe {
                        self.target
                            .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    let res = self.draw_icon_or_fallback(
                        icons,
                        IconDraw {
                            target: icon_target,
                            kind: icon_kind,
                            title: &title,
                            bounds: icon,
                            accent,
                            display_dip: scaled_dip,
                        },
                    );
                    unsafe {
                        self.target.PopAxisAlignedClip();
                    }
                    res?;
                }
                if show_tile_labels {
                    let inset = self.px(bicktop_core::tile_style::TILE_NAME_INSET_DIP);
                    let label_rect = rect(
                        bounds.left + inset,
                        bounds.bottom - self.px(30.0),
                        bounds.right - inset,
                        bounds.bottom - inset,
                    );
                    if tile_glass.enabled {
                        let sh = self.px(1.0).max(1.0);
                        self.text_left(
                            &title,
                            TextSpec::ui(
                                bicktop_core::tile_style::TILE_NAME_FONT_DIP,
                                WEIGHT_NORMAL,
                            ),
                            fade(color(0, 0, 0), 0.55),
                            rect(
                                label_rect.left + sh,
                                label_rect.top + sh,
                                label_rect.right + sh,
                                label_rect.bottom + sh,
                            ),
                        )?;
                    }
                    self.text_left(
                        &title,
                        TextSpec::ui(bicktop_core::tile_style::TILE_NAME_FONT_DIP, WEIGHT_NORMAL),
                        tile_ink,
                        label_rect,
                    )?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn draw_canvas_tile_shifted(
        &self,
        tile: &Tile,
        index: usize,
        visual: CanvasTileVisual<'_>,
        offset_y: f32,
    ) -> Result<(), String> {
        if offset_y.abs() <= 0.01 {
            return self.draw_canvas_tile(tile, index, visual, 1.0);
        }
        let mut previous = Matrix3x2::identity();
        // SAFETY: The render target is live and the out pointer is valid.
        unsafe {
            self.target.GetTransform(&mut previous);
        }
        let combined = Matrix3x2::translation(0.0, offset_y) * previous;
        // SAFETY: This single-threaded target restores the captured transform
        // before returning, including on an error path.
        unsafe {
            self.target.SetTransform(&combined);
        }
        let result = self.draw_canvas_tile(tile, index, visual, 1.0);
        // SAFETY: Restores the transform captured immediately above.
        unsafe {
            self.target.SetTransform(&previous);
        }
        result
    }

    pub(super) fn draw_canvas_tile_size_transition(
        &self,
        tile: &Tile,
        from_tile: &Tile,
        index: usize,
        visual: CanvasTileVisual<'_>,
        transition: SizeTransitionVisual,
    ) -> Result<(), String> {
        let surface = CanvasTileVisual {
            draw_surface: true,
            draw_content: false,
            ..visual
        };
        self.draw_canvas_tile(tile, index, surface, 1.0)?;

        let clip = visual.bounds;
        // SAFETY: The target is live and the clip is paired with the Pop call
        // below on every result path.
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let mut result = Ok(());
        if transition.old_content_alpha > 0.001 {
            let old_visual = CanvasTileVisual {
                draw_surface: false,
                draw_content: true,
                draw_icon: false,
                ..visual
            };
            result = self.with_opacity(transition.old_content_alpha, || {
                self.draw_canvas_tile_shifted(from_tile, index, old_visual, 0.0)
            });
        }
        if result.is_ok() && transition.new_content_alpha > 0.001 {
            let new_visual = CanvasTileVisual {
                draw_surface: false,
                draw_content: true,
                draw_icon: false,
                ..visual
            };
            let offset_y = transition.new_content_offset_dip * self.scale;
            result = self.with_opacity(transition.new_content_alpha, || {
                self.draw_canvas_tile_shifted(tile, index, new_visual, offset_y)
            });
        }
        // SAFETY: Balances the successful PushAxisAlignedClip above.
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        result.as_ref()?;

        let icon_target = tile.custom_icon_path.as_deref().unwrap_or(&tile.target);
        let icon_kind = if tile.custom_icon_path.is_some() {
            TileSourceKind::File
        } else {
            tile.kind
        };
        let icon_dip = transition.from_icon_dip
            + (transition.to_icon_dip - transition.from_icon_dip) * transition.progress;
        let icon_accent = (tile.custom_color.is_none() && tile.color_override.is_none())
            .then(|| {
                visible_icon(visual.icons, icon_target, icon_kind, icon_dip, self.scale)
                    .map(|image| color(image.accent[0], image.accent[1], image.accent[2]))
            })
            .flatten();
        let (_, accent) = resolve_tile_palette(
            visual.tile_color_mode,
            tile,
            index,
            icon_accent,
            self.accent,
        );
        let side = self.px(icon_dip);
        let bounds = visual.bounds;
        let icon = rect(
            (bounds.left + bounds.right - side) * 0.5,
            (bounds.top + bounds.bottom - side) * 0.5,
            (bounds.left + bounds.right + side) * 0.5,
            (bounds.top + bounds.bottom + side) * 0.5,
        );
        let title = tile.display_title();
        self.draw_icon_or_fallback(
            visual.icons,
            IconDraw {
                target: icon_target,
                kind: icon_kind,
                title: &title,
                bounds: icon,
                accent,
                display_dip: icon_dip,
            },
        )
    }

    pub(super) fn draw_rename_overlay(
        &self,
        tile_bounds: D2D_RECT_F,
        text: &str,
    ) -> Result<(), String> {
        let tile_width = (tile_bounds.right - tile_bounds.left).max(1.0);
        let tile_height = (tile_bounds.bottom - tile_bounds.top).max(1.0);
        let width = (tile_width - self.px(16.0))
            .clamp(self.px(132.0), self.px(260.0))
            .min(self.px(280.0));
        let height = self.px(30.0);
        let center_x = (tile_bounds.left + tile_bounds.right) * 0.5;
        let left = center_x - width * 0.5;
        let top = if tile_height >= self.px(62.0) {
            tile_bounds.bottom - height - self.px(8.0)
        } else {
            (tile_bounds.top + tile_bounds.bottom - height) * 0.5
        };
        let bounds = rect(left, top, left + width, top + height);
        self.round_rect(
            bounds,
            self.px(4.0),
            color(10, 17, 25),
            self.accent,
            self.px(2.0),
        );
        self.text_left(
            &format!("{text}|"),
            TextSpec::ui(12.0, WEIGHT_SEMI_BOLD),
            TEXT_PRIMARY,
            rect(
                bounds.left + self.px(10.0),
                bounds.top + self.px(5.0),
                bounds.right - self.px(10.0),
                bounds.bottom - self.px(5.0),
            ),
        )
    }
}
