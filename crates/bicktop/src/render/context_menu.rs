use super::*;

impl<'a> Painter<'a> {
    pub(super) fn draw_context_menu(
        &self,
        model: &RenderModel<'_>,
        state: &ContextMenuState,
        entering: bool,
    ) -> Result<(), String> {
        let geometry = state.model.geometry(
            state.anchor_dip.0,
            state.anchor_dip.1,
            model.width as f32 / self.scale.max(0.1),
            model.height as f32 / self.scale.max(0.1),
        );
        let duration = if entering {
            model.context_menu_enter_duration_ms
        } else {
            model.context_menu_exit_duration_ms
        };
        let fraction = if duration == 0 {
            1.0
        } else {
            let elapsed = if entering {
                state.age_ms
            } else {
                model.context_menu_exit_elapsed_ms
            };
            (elapsed as f32 / duration as f32).clamp(0.0, 1.0)
        };
        let visibility = if entering {
            Easing::EaseOutCubic.apply_clamped(fraction)
        } else {
            1.0 - Easing::EaseInQuad.apply_clamped(fraction)
        };
        if visibility <= 0.001 {
            return Ok(());
        }
        let content_scale = self.scale.max(0.1);
        let opens_downward = geometry.root.y >= state.anchor_dip.1;
        let direction = if opens_downward { 1.0 } else { -1.0 };
        let travel = if entering { 6.0 } else { 4.0 };
        let offset_y = direction * travel * content_scale * (1.0 - visibility);
        let mut previous = Matrix3x2::identity();
        let moved = offset_y.abs() > 0.01;
        if moved {
            // SAFETY: The render target is live and restored before return.
            unsafe {
                self.target.GetTransform(&mut previous);
                self.target
                    .SetTransform(&(Matrix3x2::translation(0.0, offset_y) * previous));
            }
        }
        let result = self.with_opacity(visibility, || {
            self.draw_context_menu_contents(model, state, geometry)
        });
        if moved {
            // SAFETY: Balances GetTransform above, including on draw failure.
            unsafe {
                self.target.SetTransform(&previous);
            }
        }
        result
    }

    fn draw_context_menu_contents(
        &self,
        model: &RenderModel<'_>,
        state: &ContextMenuState,
        geometry: bicktop_core::MenuGeometry,
    ) -> Result<(), String> {
        self.draw_menu_popup(
            model,
            menu_rect_px(geometry.root, self.scale),
            state.model.entries(),
            &geometry.root_rows,
            state.model.active_root(),
            self.scale,
        )?;
        if let Some(submenu) = geometry.submenu
            && let Some(entries) = state.model.submenu_children(submenu.parent_index)
        {
            let active = (state.model.open_submenu() == Some(submenu.parent_index))
                .then(|| state.model.active_submenu())
                .flatten();
            self.draw_menu_popup(
                model,
                menu_rect_px(submenu.rect, self.scale),
                entries,
                &submenu.rows,
                active,
                self.scale,
            )?;
        }
        Ok(())
    }

    pub(super) fn draw_menu_popup(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
        entries: &[MenuEntry],
        rows: &[Option<bicktop_core::GridRect>],
        active: Option<usize>,
        scale: f32,
    ) -> Result<(), String> {
        let radius = if model.settings.background_effect == BackgroundEffect::Liquid {
            self.px(model.settings.liquid_glass_radius_dip)
        } else {
            MENU_CORNER_RADIUS_DIP * scale
        };
        self.draw_menu_shadow(bounds, radius, scale);
        let liquid = self.draw_liquid_glass_surface(
            model,
            bounds,
            radius,
            fade(OUTLINE_HOVER, 0.92),
            self.px(1.0),
        )?;
        if !liquid {
            self.round_rect(
                bounds,
                radius,
                color(14, 21, 30),
                fade(OUTLINE_HOVER, 0.92),
                self.px(1.0),
            );
        }

        let mut y = bounds.top + MENU_VERTICAL_PADDING_DIP * scale;
        for (index, entry) in entries.iter().enumerate() {
            match entry {
                MenuEntry::Separator => {
                    let separator_height = MENU_SEPARATOR_HEIGHT_DIP * scale;
                    let line_y = y + separator_height * 0.5;
                    let inset = MENU_HORIZONTAL_PADDING_DIP * scale;
                    self.line(
                        bounds.left + inset,
                        line_y,
                        bounds.right - inset,
                        line_y,
                        fade(OUTLINE_HOVER, 0.6),
                        self.px(1.0),
                    );
                    y += separator_height;
                }
                MenuEntry::Action {
                    label,
                    enabled,
                    checked,
                    ..
                } => {
                    let Some(row) = rows.get(index).copied().flatten() else {
                        y += MENU_ROW_HEIGHT_DIP * scale;
                        continue;
                    };
                    let row = menu_rect_px(row, scale);
                    let is_active = active == Some(index) && *enabled;
                    self.draw_menu_row(row, *enabled, is_active, scale);
                    let padding = MENU_HORIZONTAL_PADDING_DIP * scale;
                    let check_width = MENU_CHECK_COLUMN_DIP * scale;
                    if *checked {
                        self.text_center(
                            "✓",
                            SMALL_BOLD,
                            if *enabled {
                                self.accent
                            } else {
                                fade(TEXT_MUTED, 0.6)
                            },
                            rect(
                                row.left + padding,
                                row.top,
                                row.left + padding + check_width,
                                row.bottom,
                            ),
                        )?;
                    }
                    let text_color = if !*enabled {
                        fade(TEXT_MUTED, 0.58)
                    } else if is_active {
                        TEXT_PRIMARY
                    } else {
                        TEXT_SECONDARY
                    };
                    self.text_left(
                        label,
                        BODY,
                        text_color,
                        rect(
                            row.left + padding + check_width,
                            row.top,
                            row.right - padding,
                            row.bottom,
                        ),
                    )?;
                    y += MENU_ROW_HEIGHT_DIP * scale;
                }
                MenuEntry::Submenu { label, enabled, .. } => {
                    let Some(row) = rows.get(index).copied().flatten() else {
                        y += MENU_ROW_HEIGHT_DIP * scale;
                        continue;
                    };
                    let row = menu_rect_px(row, scale);
                    let is_active = active == Some(index) && *enabled;
                    self.draw_menu_row(row, *enabled, is_active, scale);
                    let padding = MENU_HORIZONTAL_PADDING_DIP * scale;
                    let check_width = MENU_CHECK_COLUMN_DIP * scale;
                    let arrow_width = 18.0 * scale;
                    let text_color = if !*enabled {
                        fade(TEXT_MUTED, 0.58)
                    } else if is_active {
                        TEXT_PRIMARY
                    } else {
                        TEXT_SECONDARY
                    };
                    self.text_left(
                        label,
                        BODY,
                        text_color,
                        rect(
                            row.left + padding + check_width,
                            row.top,
                            row.right - padding - arrow_width,
                            row.bottom,
                        ),
                    )?;
                    self.text_center(
                        "›",
                        BODY_BOLD,
                        text_color,
                        rect(
                            row.right - padding - arrow_width,
                            row.top,
                            row.right - padding,
                            row.bottom,
                        ),
                    )?;
                    y += MENU_ROW_HEIGHT_DIP * scale;
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw_menu_shadow(&self, bounds: D2D_RECT_F, radius: f32, scale: f32) {
        for (expand, offset_y, opacity) in [(2.0, 5.0, 0.18), (1.0, 2.5, 0.24)] {
            let expand = expand * scale;
            let shadow = rect(
                bounds.left - expand,
                bounds.top - expand + offset_y * scale,
                bounds.right + expand,
                bounds.bottom + expand + offset_y * scale,
            );
            self.round_rect(
                shadow,
                radius + expand,
                fade(color(0, 0, 0), opacity),
                color(0, 0, 0),
                0.0,
            );
        }
    }

    pub(super) fn draw_menu_row(&self, row: D2D_RECT_F, enabled: bool, active: bool, scale: f32) {
        if active {
            self.round_rect(
                row,
                3.0 * scale,
                fade(SURFACE_SELECTED, 0.98),
                fade(self.accent, 0.28),
                self.px(1.0),
            );
        } else if !enabled {
            self.round_rect(row, 3.0 * scale, fade(SURFACE, 0.18), color(0, 0, 0), 0.0);
        }
    }
}
