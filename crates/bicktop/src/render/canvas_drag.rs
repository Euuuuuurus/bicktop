use super::*;

impl<'a> Painter<'a> {
    pub(super) fn canvas_tile_visual<'m>(
        &self,
        model: &'m RenderModel<'_>,
        _tile: &Tile,
        tile_index: usize,
        bounds: D2D_RECT_F,
        allow_hover: bool,
    ) -> CanvasTileVisual<'m> {
        let incoming = allow_hover && model.hover_visual_tile == Some(tile_index);
        let outgoing = allow_hover && model.hover_outgoing_tile == Some(tile_index);
        let incoming_progress = if incoming {
            model.hover_progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let outgoing_progress = if outgoing {
            model.hover_outgoing_opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let hover_progress = incoming_progress.max(outgoing_progress);
        CanvasTileVisual {
            bounds,
            draw_surface: true,
            draw_content: true,
            draw_icon: true,
            selected: model.selection.is_selected(tile_index),
            focused: model.selection.focused() == Some(tile_index),
            hovered: hover_progress > 0.0,
            hover_progress,
            icons: model.icons,
            corner_radius_dip: model.tile_corner_radius_dip,
            tile_color_mode: model.tile_color_mode,
            tile_opacity: model.settings.tile_opacity,
            global_icon_scale: model.settings.icon_scale,
            show_tile_labels: model.settings.show_tile_labels,
            hover_reveal_intensity: model.settings.hover_reveal_intensity,
            pointer_x: model.pointer_x,
            pointer_y: model.pointer_y,
        }
    }

    pub(super) fn draw_drag_insertion_indicator(&self, bounds: D2D_RECT_F) {
        let inset = self.px(3.0).max(1.0);
        let indicator = rect(
            bounds.left + inset,
            bounds.top + inset,
            bounds.right - inset,
            bounds.bottom - inset,
        );
        self.round_rect(
            indicator,
            self.px(4.0),
            fade(self.accent, 0.12),
            fade(self.accent, 0.90),
            self.px(2.0).max(1.0),
        );
    }

    pub(super) fn draw_accent_drop_bar(&self, bounds: D2D_RECT_F) {
        let height = self.px(4.0).max(1.0);
        let center_y = (bounds.top + bounds.bottom) * 0.5;
        self.fill_rect(
            rect(
                bounds.left,
                center_y - height * 0.5,
                bounds.right,
                center_y + height * 0.5,
            ),
            fade(self.accent, 0.96),
        );
    }

    pub(super) fn draw_tile_lift_shadow(&self, bounds: D2D_RECT_F, radius: f32, strength: f32) {
        let strength = strength.clamp(0.0, 1.0);
        if strength <= 0.001 {
            return;
        }
        for (expand, offset_y, opacity) in [(4.0, 7.0, 0.16), (2.0, 3.0, 0.24)] {
            let expand_px = self.px(expand);
            let shadow = rect(
                bounds.left - expand_px,
                bounds.top - expand_px + self.px(offset_y),
                bounds.right + expand_px,
                bounds.bottom + expand_px + self.px(offset_y),
            );
            self.round_rect(
                shadow,
                radius + expand_px,
                fade(color(0, 0, 0), opacity * strength * self.opacity.get()),
                color(0, 0, 0),
                0.0,
            );
        }
    }

    pub(super) fn draw_tile_hover_lighting(
        &self,
        visual: CanvasTileVisual<'_>,
        corner_radius: f32,
        outline_width: f32,
        transform_scale: f32,
    ) -> Result<(), String> {
        let intensity = visual.hover_reveal_intensity.clamp(0.0, 1.0);
        if !visual.hovered || visual.hover_progress <= 0.001 || intensity <= 0.001 {
            return Ok(());
        }
        let progress = visual.hover_progress.clamp(0.0, 1.0) * intensity;
        let transform_scale = transform_scale.max(0.01);
        let center = Vector2::new(
            (visual.bounds.left + visual.bounds.right) * 0.5,
            (visual.bounds.top + visual.bounds.bottom) * 0.5,
        );
        let pointer = Vector2::new(visual.pointer_x as f32, visual.pointer_y as f32);
        let local_center = Vector2::new(
            center.x + (pointer.x - center.x) / transform_scale,
            center.y + (pointer.y - center.y) / transform_scale,
        );
        let spotlight_radius = (self.px(HOVER_SPOTLIGHT_RADIUS_DIP) / transform_scale).max(1.0);
        // SAFETY: The radial brush belongs to the live render target and all
        // values are finite physical-pixel coordinates.
        unsafe {
            self.hover_spotlight.SetCenter(local_center);
            self.hover_spotlight
                .SetGradientOriginOffset(Vector2::new(0.0, 0.0));
            self.hover_spotlight.SetRadiusX(spotlight_radius);
            self.hover_spotlight.SetRadiusY(spotlight_radius);
            self.hover_spotlight
                .SetOpacity(progress * HOVER_SPOTLIGHT_ALPHA * self.opacity.get().clamp(0.0, 1.0));
        }
        let rounded = D2D1_ROUNDED_RECT {
            rect: visual.bounds,
            radiusX: corner_radius.max(0.0),
            radiusY: corner_radius.max(0.0),
        };
        // SAFETY: The stored factory belongs to the live target and the
        // rounded rectangle contains finite layout coordinates.
        let mask = unsafe { self.factory.CreateRoundedRectangleGeometry(&rounded) }
            .map_err(|error| format!("创建磁贴悬停裁剪几何失败：{error}"))?;
        let mask: ID2D1Geometry = mask
            .cast()
            .map_err(|error| format!("转换磁贴悬停裁剪几何失败：{error}"))?;
        let mut parameters = D2D1_LAYER_PARAMETERS {
            contentBounds: visual.bounds,
            geometricMask: ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        // SAFETY: PushLayer and PopLayer are paired below around the entire
        // drawing closure. The ManuallyDrop mask is released immediately
        // after Direct2D has consumed the parameter structure.
        unsafe {
            self.target.PushLayer(&parameters, self.hover_layer);
            ManuallyDrop::drop(&mut parameters.geometricMask);
        }
        // SAFETY: The spotlight brush and target are live, and this draw is
        // clipped by the rounded mask pushed above.
        unsafe {
            self.target
                .FillRectangle(&visual.bounds, self.hover_spotlight);
        }
        let inset = (outline_width * 0.5).max(self.px(0.5));
        let highlight = rect(
            visual.bounds.left + inset,
            visual.bounds.top + inset,
            visual.bounds.right - inset,
            visual.bounds.bottom - inset,
        );
        self.round_rect(
            highlight,
            (corner_radius - inset).max(0.0),
            fade(TEXT_PRIMARY, 0.0),
            fade(TEXT_PRIMARY, HOVER_EDGE_HIGHLIGHT_ALPHA * progress),
            self.px(HOVER_EDGE_HIGHLIGHT_WIDTH_DIP).max(1.0),
        );
        // SAFETY: Balances the successful PushLayer above.
        unsafe {
            self.target.PopLayer();
        }
        Ok(())
    }

    pub(super) fn draw_lifted_canvas_tile(
        &self,
        tile: &Tile,
        index: usize,
        visual: CanvasTileVisual<'_>,
        scale_factor: f32,
        shadow_strength: f32,
    ) -> Result<(), String> {
        let scaled = (scale_factor - 1.0).abs() > 0.0001;
        let mut previous = Matrix3x2::identity();
        if scaled {
            // SAFETY: The render target is live and the out pointer is valid.
            unsafe {
                self.target.GetTransform(&mut previous);
            }
            let center = Vector2::new(
                (visual.bounds.left + visual.bounds.right) * 0.5,
                (visual.bounds.top + visual.bounds.bottom) * 0.5,
            );
            let scale_transform = Matrix3x2::scale_around(scale_factor, scale_factor, center);
            let combined = scale_transform * previous;
            // SAFETY: Direct2D transform state belongs to this single-threaded
            // target and is restored before this function returns.
            unsafe {
                self.target.SetTransform(&combined);
            }
        }
        self.draw_tile_lift_shadow(
            visual.bounds,
            self.px(visual.corner_radius_dip),
            shadow_strength,
        );
        let result = self.draw_canvas_tile(tile, index, visual, scale_factor);
        if scaled {
            // SAFETY: Restores the transform captured above even if drawing failed.
            unsafe {
                self.target.SetTransform(&previous);
            }
        }
        result
    }
}
