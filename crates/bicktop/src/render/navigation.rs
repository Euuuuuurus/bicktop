use super::*;

pub(super) const BEST_MATCH_BADGE_WIDTH_DIP: f32 = 116.0;
pub(super) const SEARCH_KIND_BADGE_WIDTH_DIP: f32 = 48.0;

impl<'a> Painter<'a> {
    pub(super) fn draw_nav_shell(&self, model: &RenderModel<'_>) -> Result<(), String> {
        let rail_bounds = rect_from_win(model.geometry.rail);
        self.fill_rect(rail_bounds, NAV_RAIL);
        let border = self.px(1.0).max(1.0);
        self.fill_rect(
            rect(
                rail_bounds.right - border,
                rail_bounds.top,
                rail_bounds.right,
                rail_bounds.bottom,
            ),
            fade(NAV_OUTLINE, 0.58),
        );

        for item in RailItem::ALL {
            let raw_bounds = model.geometry.rail_item_rect(item);
            let bounds = rect_from_win(raw_bounds);
            let view_selected = item.view_mode().is_some_and(|mode| mode == model.view_mode);
            let panel_open = model.nav_panel.button() == Some(item);
            let hovered = model.hovered_rail_item == Some(item);
            let pressed = model.pressed_rail_item == Some(item);
            let active = view_selected || panel_open;
            let hover_incoming = if model.nav_hover_visual_item == Some(item) {
                nav_control_progress(model.nav_hover_elapsed_ms, model.nav_hover_duration_ms)
            } else {
                0.0
            };
            let hover_outgoing = if model.nav_hover_outgoing_item == Some(item) {
                model.nav_hover_outgoing_opacity
            } else {
                0.0
            };
            let hover_progress = hover_incoming.max(hover_outgoing).clamp(0.0, 1.0);
            let press_incoming = if model.nav_press_visual_item == Some(item) {
                nav_control_progress(model.nav_press_elapsed_ms, model.nav_press_duration_ms)
            } else {
                0.0
            };
            let press_outgoing = if model.nav_press_outgoing_item == Some(item) {
                model.nav_press_outgoing_opacity
            } else {
                0.0
            };
            let press_progress = press_incoming.max(press_outgoing).clamp(0.0, 1.0);
            let hover_visible = hover_progress > 0.001;
            let press_visible = press_progress > 0.001;
            if press_visible {
                self.round_rect(
                    bounds,
                    self.px(2.0),
                    fade(NAV_HOVER, NAV_PRESS_OVERLAY_ALPHA * press_progress),
                    fade(NAV_OUTLINE, 0.0),
                    0.0,
                );
            } else if hover_visible {
                self.round_rect(
                    bounds,
                    self.px(2.0),
                    fade(NAV_HOVER, NAV_HOVER_OVERLAY_ALPHA * hover_progress),
                    fade(NAV_OUTLINE, 0.0),
                    0.0,
                );
            } else if active && !hovered && !pressed {
                self.round_rect(
                    bounds,
                    self.px(2.0),
                    fade(NAV_HOVER, 0.06),
                    fade(NAV_OUTLINE, 0.0),
                    0.0,
                );
            }
            if view_selected {
                self.round_rect(
                    rect_from_win(model.geometry.nav_accent_bar(raw_bounds)),
                    self.px(1.0).max(1.0),
                    self.accent,
                    fade(self.accent, 0.0),
                    0.0,
                );
            }
            if model.keyboard_focus_visible
                && model.shell_focus_target == ShellFocusTarget::Rail(item)
            {
                let width = self.px(NAV_FOCUS_RING_DIP).max(1.0);
                let inset = width * 0.5;
                self.round_rect(
                    rect(
                        bounds.left + inset,
                        bounds.top + inset,
                        bounds.right - inset,
                        bounds.bottom - inset,
                    ),
                    self.px(2.0),
                    fade(NAV_FOCUS, 0.0),
                    NAV_FOCUS,
                    width,
                );
            }
            let foreground = if active || hover_visible || press_visible {
                NAV_ICON
            } else {
                NAV_MUTED
            };
            let icon_scale = if model.nav_press_outgoing_item == Some(item) {
                model.nav_press_outgoing_scale
            } else if model.nav_press_visual_item == Some(item) {
                nav_pressed_scale(model.nav_press_elapsed_ms, model.nav_press_duration_ms)
            } else {
                1.0
            };
            self.draw_rail_icon(item, bounds, foreground, icon_scale);
        }

        if model.nav_panel.is_open() {
            let opacity =
                nav_panel_enter_opacity(model.nav_panel_elapsed_ms, model.nav_panel_duration_ms);
            let offset_y = if model.nav_panel == NavPanel::Power {
                nav_power_enter_offset_dip(model.nav_panel_elapsed_ms, model.nav_panel_duration_ms)
            } else {
                nav_panel_enter_offset_dip(model.nav_panel_elapsed_ms, model.nav_panel_duration_ms)
            } * self.scale;
            if opacity > 0.001 {
                self.draw_nav_panel_animated(model, model.nav_panel, opacity, offset_y)?;
            }
        } else if let Some(panel) = model.closing_nav_panel {
            let opacity =
                nav_panel_exit_opacity(model.nav_panel_elapsed_ms, model.nav_panel_duration_ms);
            let offset_y = if panel == NavPanel::Power {
                0.0
            } else {
                nav_panel_exit_offset_dip(model.nav_panel_elapsed_ms, model.nav_panel_duration_ms)
                    * self.scale
            };
            if opacity > 0.001 {
                self.draw_nav_panel_animated(model, panel, opacity, offset_y)?;
            }
        }
        Ok(())
    }

    pub(super) fn draw_rail_icon(
        &self,
        item: RailItem,
        bounds: D2D_RECT_F,
        foreground: D2D1_COLOR_F,
        icon_scale: f32,
    ) {
        let center_x = (bounds.left + bounds.right) * 0.5;
        let center_y = (bounds.top + bounds.bottom) * 0.5;
        if self.text.icon_font_available() {
            let glyph = match item {
                RailItem::Tiles => "\u{E71D}",
                RailItem::List => "\u{E8FD}",
                RailItem::Search => "\u{E721}",
                RailItem::Settings => "\u{E713}",
                RailItem::Power => "\u{E7E8}",
            };
            let side = self.px(20.0);
            if self
                .text_center(
                    glyph,
                    TextSpec::icon(16.0, WEIGHT_NORMAL),
                    foreground,
                    rect(
                        center_x - side * 0.5,
                        center_y - side * 0.5,
                        center_x + side * 0.5,
                        center_y + side * 0.5,
                    ),
                )
                .is_ok()
            {
                return;
            }
        }
        let scale = icon_scale.clamp(0.85, 1.05);
        let stroke = self.px(1.25).max(1.0);
        let strong_stroke = self.px(1.7).max(1.0);
        let transparent = fade(foreground, 0.0);
        match item {
            RailItem::Tiles => {
                let cell = self.px(6.0) * scale;
                let gap = self.px(3.0) * scale;
                let total = cell * 2.0 + gap;
                let left = center_x - total * 0.5;
                let top = center_y - total * 0.5;
                for row in 0..2 {
                    for column in 0..2 {
                        let x = left + column as f32 * (cell + gap);
                        let y = top + row as f32 * (cell + gap);
                        self.round_rect(
                            rect(x, y, x + cell, y + cell),
                            self.px(1.0),
                            fade(foreground, 0.08),
                            foreground,
                            stroke,
                        );
                    }
                }
            }
            RailItem::List => {
                let dot_size = self.px(2.2).max(1.0);
                let left = center_x - self.px(9.0) * scale;
                let right = center_x + self.px(9.0) * scale;
                for offset in [-6.0_f32, 0.0, 6.0] {
                    let y = center_y + self.px(offset) * scale;
                    self.fill_ellipse(left, y, dot_size * 0.5, dot_size * 0.5, foreground);
                    self.line(left + self.px(5.0), y, right, y, foreground, stroke);
                }
            }
            RailItem::Search => {
                let radius = self.px(6.5) * scale;
                let ring_x = center_x - self.px(1.5);
                let ring_y = center_y - self.px(1.5);
                self.ellipse_outline(ring_x, ring_y, radius, radius, foreground, strong_stroke);
                self.line(
                    ring_x + radius * 0.7,
                    ring_y + radius * 0.7,
                    center_x + self.px(8.0) * scale,
                    center_y + self.px(8.0) * scale,
                    foreground,
                    strong_stroke,
                );
            }
            RailItem::Settings => {
                let radius = self.px(7.0) * scale;
                self.ellipse_outline(center_x, center_y, radius, radius, foreground, stroke);
                self.ellipse_outline(
                    center_x,
                    center_y,
                    self.px(2.5) * scale,
                    self.px(2.5) * scale,
                    foreground,
                    stroke,
                );
                for index in 0..8 {
                    let angle = std::f32::consts::TAU * index as f32 / 8.0;
                    let inner = radius + self.px(1.0);
                    let outer = radius + self.px(3.0);
                    self.line(
                        center_x + angle.cos() * inner,
                        center_y + angle.sin() * inner,
                        center_x + angle.cos() * outer,
                        center_y + angle.sin() * outer,
                        foreground,
                        stroke,
                    );
                }
            }
            RailItem::Power => {
                let radius = self.px(8.0) * scale;
                let ring_y = center_y + self.px(1.0);
                self.ellipse_outline(center_x, ring_y, radius, radius, foreground, strong_stroke);
                self.round_rect(
                    rect(
                        center_x - self.px(3.5),
                        ring_y - radius - self.px(2.0),
                        center_x + self.px(3.5),
                        ring_y - radius + self.px(7.0),
                    ),
                    self.px(2.0),
                    NAV_RAIL,
                    transparent,
                    0.0,
                );
                self.line(
                    center_x,
                    ring_y - radius - self.px(3.0),
                    center_x,
                    ring_y - self.px(0.5),
                    foreground,
                    strong_stroke,
                );
            }
        }
    }

    pub(super) fn draw_nav_panel_animated(
        &self,
        model: &RenderModel<'_>,
        panel: NavPanel,
        opacity: f32,
        offset_y: f32,
    ) -> Result<(), String> {
        let Some(raw_bounds) = model.geometry.nav_panel_rect(panel) else {
            return Ok(());
        };
        let bounds = rect_from_win(raw_bounds);
        let clip = rect(
            model.geometry.rail.right as f32,
            0.0,
            model.width as f32,
            model
                .geometry
                .work_area_bottom
                .clamp(0, model.height as i32) as f32,
        );
        if clip.right <= clip.left || clip.bottom <= clip.top {
            return Ok(());
        }
        // SAFETY: The target is live and the clip is popped before returning.
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let moved = offset_y.abs() > 0.01;
        let mut previous = Matrix3x2::identity();
        if moved {
            // SAFETY: The target is live and the transform is restored below.
            unsafe {
                self.target.GetTransform(&mut previous);
            }
            let shift = Matrix3x2::translation(0.0, offset_y);
            let combined = shift * previous;
            // SAFETY: Direct2D transform state is local to this render target.
            unsafe {
                self.target.SetTransform(&combined);
            }
        }
        let result = self.with_opacity(opacity, || self.draw_nav_panel(model, panel, bounds));
        if moved {
            // SAFETY: Restores the transform captured above even on error.
            unsafe {
                self.target.SetTransform(&previous);
            }
        }
        // SAFETY: Balances the PushAxisAlignedClip above.
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        result
    }

    pub(super) fn draw_nav_panel(
        &self,
        model: &RenderModel<'_>,
        panel: NavPanel,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        if panel == NavPanel::Search {
            return self.draw_system_search_panel(model, bounds);
        }
        let radius = self.px(NAV_FLYOUT_RADIUS_DIP);
        self.draw_menu_shadow(bounds, radius, self.scale);
        self.draw_panel_material_surface(model, bounds, radius)?;

        if panel == NavPanel::Search {
            self.draw_search_input(model)?;
        }

        let Some(raw_content) = model.geometry.nav_panel_content_viewport(panel) else {
            return Ok(());
        };
        let content = rect_from_win(raw_content);
        let scroll = match panel {
            NavPanel::Search => model.search_scroll_dip,
            NavPanel::Power | NavPanel::Closed => 0.0,
        };

        // SAFETY: The target is live and this clip is always popped below.
        unsafe {
            self.target
                .PushAxisAlignedClip(&content, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let result = match panel {
            NavPanel::Search => self.draw_search_panel(model, content),
            NavPanel::Power => self.draw_power_panel(model, content),
            NavPanel::Closed => Ok(()),
        };
        // SAFETY: Balances the PushAxisAlignedClip above.
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        result?;
        self.draw_nav_panel_scrollbar(model, panel, scroll);
        Ok(())
    }

    pub(super) fn draw_nav_panel_scrollbar(
        &self,
        model: &RenderModel<'_>,
        panel: NavPanel,
        scroll: f32,
    ) {
        let Some(raw_content) = model.geometry.nav_panel_content_viewport(panel) else {
            return;
        };
        let content = rect_from_win(raw_content);
        let scale = self.scale.max(0.1);
        let content_height = match panel {
            NavPanel::Search => {
                layout_search_rows(model.search_results.as_ref()).content_height_dip
            }
            NavPanel::Power | NavPanel::Closed => return,
        };
        let viewport_height_dip = (content.bottom - content.top).max(0.0) / scale;
        let bounds = (content_height - viewport_height_dip).max(0.0);
        if bounds <= 0.1 {
            return;
        }
        let right = content.right - self.px(1.0);
        let track_width = self.px(3.0).max(1.0);
        let track = rect(
            right - track_width,
            content.top + self.px(4.0),
            right,
            content.bottom - self.px(4.0),
        );
        self.round_rect(
            track,
            track_width * 0.5,
            fade(NAV_MUTED, 0.22),
            fade(NAV_MUTED, 0.0),
            0.0,
        );
        let track_height = (track.bottom - track.top).max(1.0);
        let ratio = (viewport_height_dip / content_height.max(0.1)).clamp(0.0, 1.0);
        let thumb_height = (track_height * ratio).max(self.px(24.0)).min(track_height);
        let progress = if scroll.is_finite() {
            (scroll.max(0.0) / bounds).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_top = track.top + (track_height - thumb_height) * progress;
        self.round_rect(
            rect(track.left, thumb_top, track.right, thumb_top + thumb_height),
            track_width * 0.5,
            fade(NAV_ICON, 0.62),
            fade(NAV_ICON, 0.0),
            0.0,
        );
    }

    pub(super) fn draw_search_input(&self, model: &RenderModel<'_>) -> Result<(), String> {
        let bounds = rect_from_win(model.geometry.nav_search_input_row());
        let focused = model.nav_panel == NavPanel::Search
            && model.keyboard_focus_visible
            && model.shell_focus_target == ShellFocusTarget::SearchInput;
        let effect = if model.settings.run_mode == bicktop_core::RunMode::Desktop {
            bicktop_core::BackgroundEffect::Custom
        } else {
            model.settings.background_effect
        };
        let (input_radius, input_fill, unfocused_outline) = match effect {
            bicktop_core::BackgroundEffect::Liquid => (
                self.px(10.0),
                fade(color(255, 255, 255), 0.14),
                fade(color(210, 240, 255), 0.45),
            ),
            bicktop_core::BackgroundEffect::Acrylic => (
                self.px(model.settings.panel_radius_dip.min(8.0)),
                fade(color(18, 20, 26), 0.56),
                fade(TEXT_PRIMARY, 0.22),
            ),
            bicktop_core::BackgroundEffect::Custom => {
                let rgb = model.settings.background_solid_color.channels();
                (
                    self.px(4.0),
                    fade(color(rgb[0], rgb[1], rgb[2]), 0.88),
                    fade(NAV_OUTLINE, 0.86),
                )
            }
        };
        let outline = if focused {
            match effect {
                bicktop_core::BackgroundEffect::Liquid => fade(color(255, 255, 255), 0.90),
                _ => NAV_FOCUS,
            }
        } else {
            unfocused_outline
        };
        let outline_width = if focused {
            self.px(NAV_FOCUS_RING_DIP).max(1.0)
        } else {
            self.px(1.0).max(1.0)
        };
        self.round_rect(bounds, input_radius, input_fill, outline, outline_width);
        let icon_x = bounds.left + self.px(16.0);
        let icon_y = (bounds.top + bounds.bottom) * 0.5 - self.px(0.5);
        let icon_color = if focused { NAV_ICON } else { NAV_MUTED };
        self.ellipse_outline(
            icon_x - self.px(0.5),
            icon_y - self.px(0.5),
            self.px(3.8),
            self.px(3.8),
            icon_color,
            self.px(1.3).max(1.0),
        );
        self.line(
            icon_x + self.px(2.4),
            icon_y + self.px(2.4),
            icon_x + self.px(6.0),
            icon_y + self.px(6.0),
            icon_color,
            self.px(1.4).max(1.0),
        );
        let text_bounds = rect(
            bounds.left + self.px(28.0),
            bounds.top,
            bounds.right - self.px(9.0),
            bounds.bottom,
        );
        if model.search_query.is_empty() && model.ime_composition.is_empty() {
            self.text_left("搜索已记录的磁贴", BODY, NAV_MUTED, text_bounds)
        } else if model.ime_composition.is_empty() {
            self.text_left(&model.search_query, BODY, NAV_ICON, text_bounds)
        } else {
            let combined = format!("{}{}", model.search_query, model.ime_composition);
            self.text_left(&combined, BODY, NAV_ICON, text_bounds)?;
            // Subtle accent underline showing active inline IME composition.
            let underline_y = text_bounds.bottom - self.px(6.0);
            self.line(
                text_bounds.left,
                underline_y,
                text_bounds.right.min(
                    text_bounds.left + self.px((combined.chars().count() as f32 * 12.0).max(20.0)),
                ),
                underline_y,
                self.accent,
                self.px(1.5).max(1.0),
            );
            Ok(())
        }
    }

    pub(super) fn draw_search_panel(
        &self,
        model: &RenderModel<'_>,
        content: D2D_RECT_F,
    ) -> Result<(), String> {
        let layout = layout_search_rows(model.search_results.as_ref());
        let scale = self.scale.max(0.1);
        let scroll = if model.search_scroll_dip.is_finite() {
            model.search_scroll_dip.max(0.0)
        } else {
            0.0
        };
        for row in &layout.rows {
            let top = content.top + (row.top_dip - scroll) * scale;
            let bottom = top + row.height_dip * scale;
            if bottom <= content.top || top >= content.bottom {
                continue;
            }
            let row_bounds = rect(content.left, top, content.right, bottom);
            match row.kind {
                SearchVisualKind::CalcResult => {
                    self.fill_rect(row_bounds, fade(self.accent, 0.16));
                    self.fill_rect(
                        rect(
                            row_bounds.left,
                            row_bounds.top + self.px(8.0),
                            row_bounds.left + self.px(NAV_ACCENT_BAR_WIDTH_DIP + 1.0).max(2.0),
                            row_bounds.bottom - self.px(8.0),
                        ),
                        self.accent,
                    );
                    self.text_left(
                        &row.title,
                        BODY_BOLD,
                        TEXT_PRIMARY,
                        rect(
                            row_bounds.left + self.px(14.0),
                            row_bounds.top,
                            row_bounds.right - self.px(92.0),
                            row_bounds.bottom,
                        ),
                    )?;
                    self.text_right(
                        "Enter 复制",
                        SMALL,
                        NAV_MUTED,
                        rect(
                            row_bounds.right - self.px(88.0),
                            row_bounds.top,
                            row_bounds.right - self.px(12.0),
                            row_bounds.bottom,
                        ),
                    )?;
                }
                SearchVisualKind::GroupHeader => {
                    self.fill_rect(row_bounds, fade(NAV_SECTION, 0.90));
                    self.fill_rect(
                        rect(
                            row_bounds.left,
                            row_bounds.top + self.px(7.0),
                            row_bounds.left + self.px(NAV_ACCENT_BAR_WIDTH_DIP).max(1.0),
                            row_bounds.bottom - self.px(7.0),
                        ),
                        self.accent,
                    );
                    self.text_left(
                        &row.title,
                        SMALL_BOLD,
                        NAV_MUTED,
                        rect(
                            row_bounds.left + self.px(10.0),
                            row_bounds.top,
                            row_bounds.right - self.px(8.0),
                            row_bounds.bottom,
                        ),
                    )?;
                }
                SearchVisualKind::Empty => {
                    self.text_center(&row.title, BODY, NAV_MUTED, row_bounds)?;
                }
                SearchVisualKind::BestMatch | SearchVisualKind::Entry => {
                    let Some(tile_index) = row.tile_index else {
                        continue;
                    };
                    let Some(tile) = model.tile_board.tiles.get(tile_index) else {
                        continue;
                    };
                    let selected = model.search_selection == row.keyboard_index;
                    let hovered = model.hovered_search_row == row.keyboard_index;
                    let pressed = model.pressed_search_row == row.keyboard_index;
                    if selected || hovered || pressed {
                        let fill = if pressed {
                            fade(NAV_PRESSED, NAV_PRESS_OVERLAY_ALPHA)
                        } else if selected {
                            SURFACE_SELECTED
                        } else {
                            fade(NAV_HOVER, NAV_HOVER_OVERLAY_ALPHA)
                        };
                        let outline = if selected {
                            fade(self.accent, 0.52)
                        } else {
                            fade(NAV_OUTLINE, 0.36)
                        };
                        self.round_rect(
                            row_bounds,
                            self.px(3.5),
                            fill,
                            outline,
                            self.px(1.0).max(1.0),
                        );
                    }
                    let display_dip = row.icon_dip;
                    let side = self.px(display_dip);
                    let icon = rect(
                        row_bounds.left + self.px(8.0),
                        (row_bounds.top + row_bounds.bottom - side) * 0.5,
                        row_bounds.left + self.px(8.0) + side,
                        (row_bounds.top + row_bounds.bottom + side) * 0.5,
                    );
                    let (_, palette_accent) = tile_palette(tile_index);
                    let accent = accent_from_icon(
                        model.icons,
                        &tile.target,
                        tile.kind,
                        display_dip,
                        self.scale,
                        palette_accent,
                    );
                    let title = tile.display_title();
                    self.draw_icon_or_fallback(
                        model.icons,
                        IconDraw {
                            target: &tile.target,
                            kind: tile.kind,
                            title: &title,
                            bounds: icon,
                            accent,
                            display_dip,
                        },
                    )?;
                    let badge_width = self.px(if row.kind == SearchVisualKind::BestMatch {
                        BEST_MATCH_BADGE_WIDTH_DIP
                    } else {
                        SEARCH_KIND_BADGE_WIDTH_DIP
                    });
                    let badge = rect(
                        row_bounds.right - badge_width - self.px(7.0),
                        (row_bounds.top + row_bounds.bottom - self.px(20.0)) * 0.5,
                        row_bounds.right - self.px(7.0),
                        (row_bounds.top + row_bounds.bottom + self.px(20.0)) * 0.5,
                    );
                    self.round_rect(
                        badge,
                        self.px(10.0),
                        fade(NAV_RAIL, 0.86),
                        fade(NAV_OUTLINE, 0.68),
                        self.px(1.0).max(1.0),
                    );
                    let badge_text = if row.kind == SearchVisualKind::BestMatch {
                        format!("最佳匹配 · {}", tile.kind.label())
                    } else {
                        tile.kind.label().to_owned()
                    };
                    self.text_center(&badge_text, SMALL_BOLD, NAV_MUTED, badge)?;
                    let text_left = icon.right + self.px(10.0);
                    let text_right = (badge.left - self.px(8.0)).max(text_left + self.px(1.0));
                    let text_bounds =
                        rect(text_left, row_bounds.top, text_right, row_bounds.bottom);
                    if row.kind == SearchVisualKind::BestMatch {
                        self.text_left(&title, BODY_BOLD, NAV_ICON, text_bounds)?;
                    } else {
                        self.text_left(&title, BODY, NAV_ICON, text_bounds)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw_panel_focus_ring(&self, bounds: D2D_RECT_F) {
        let width = self.px(NAV_FOCUS_RING_DIP).max(1.0);
        let inset = width * 0.5;
        self.round_rect(
            rect(
                bounds.left + inset,
                bounds.top + inset,
                bounds.right - inset,
                bounds.bottom - inset,
            ),
            self.px(3.0),
            fade(NAV_FOCUS, 0.0),
            NAV_FOCUS,
            width,
        );
    }

    pub(super) fn draw_power_panel(
        &self,
        model: &RenderModel<'_>,
        content: D2D_RECT_F,
    ) -> Result<(), String> {
        for (index, command) in PowerCommand::ALL.into_iter().enumerate() {
            let Some(raw_row) = model.geometry.power_menu.row(index) else {
                continue;
            };
            let row_bounds = rect_from_win(raw_row);
            let selected = model.power_selection == index;
            let hovered = model.hovered_power_row == Some(index);
            let pressed = model.pressed_power_row == Some(index);
            let background = if pressed {
                fade(NAV_PRESSED, NAV_PRESS_OVERLAY_ALPHA)
            } else if selected {
                SURFACE_SELECTED
            } else if hovered {
                fade(NAV_HOVER, NAV_HOVER_OVERLAY_ALPHA)
            } else {
                NAV_FLYOUT
            };
            if selected || hovered || pressed {
                self.round_rect(
                    row_bounds,
                    self.px(3.5),
                    background,
                    if selected {
                        fade(self.accent, 0.48)
                    } else {
                        fade(NAV_OUTLINE, 0.38)
                    },
                    self.px(1.0).max(1.0),
                );
            }
            let foreground = if selected || hovered || pressed {
                NAV_ICON
            } else {
                NAV_MUTED
            };
            let side = self.px(18.0);
            let icon = rect(
                row_bounds.left + self.px(8.0),
                (row_bounds.top + row_bounds.bottom - side) * 0.5,
                row_bounds.left + self.px(8.0) + side,
                (row_bounds.top + row_bounds.bottom + side) * 0.5,
            );
            self.draw_power_command_icon(command, icon, foreground, background);
            self.text_left(
                command.label(),
                BODY,
                foreground,
                rect(
                    icon.right + self.px(10.0),
                    row_bounds.top,
                    row_bounds.right - self.px(9.0),
                    row_bounds.bottom,
                ),
            )?;
            if model.keyboard_focus_visible
                && model.shell_focus_target == ShellFocusTarget::PowerRow(index)
            {
                self.draw_panel_focus_ring(row_bounds);
            }
        }
        let _ = content;
        Ok(())
    }
}
