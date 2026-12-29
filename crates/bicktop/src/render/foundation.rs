use super::*;

impl<'a> Painter<'a> {
    pub(super) fn new(
        target: &'a ID2D1RenderTarget,
        text: &'a TextRenderer,
        resources: &'a cache::RenderResources,
        model: &RenderModel<'_>,
    ) -> Self {
        Self {
            target,
            text,
            resources,
            factory: &resources.factory,
            solid: &resources.solid,
            left_bg: &resources.left_bg,
            hover_spotlight: &resources.hover_spotlight,
            hover_layer: &resources.hover_layer,
            start_layer: &resources.start_layer,
            background_bitmap: resources
                .wallpaper_bitmap
                .as_ref()
                .filter(|_| !model.system_material)
                .map(|(_, bitmap)| bitmap),
            accent: resolved_accent(model.settings.as_ref()),
            scale: model.scale,
            opacity: Cell::new(1.0),
        }
    }

    pub(super) fn px(&self, logical: f32) -> f32 {
        (logical * self.scale).round()
    }

    pub(super) fn faded(&self, color: D2D1_COLOR_F) -> D2D1_COLOR_F {
        fade(color, self.opacity.get())
    }

    pub(super) fn with_opacity<T>(&self, opacity: f32, draw: impl FnOnce() -> T) -> T {
        let previous = self.opacity.get();
        let next = (previous * opacity).clamp(0.0, 1.0);
        self.opacity.set(next);
        let result = draw();
        self.opacity.set(previous);
        result
    }

    pub(super) fn fill_rect(&self, bounds: D2D_RECT_F, color: D2D1_COLOR_F) {
        if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
            return;
        }
        let color = self.faded(color);
        // SAFETY: The render target and brush are live. Direct2D records the
        // color before subsequent Draw calls are submitted.
        unsafe {
            self.solid.SetColor(&color);
            self.target.FillRectangle(&bounds, self.solid);
        }
    }

    pub(super) fn round_rect(
        &self,
        bounds: D2D_RECT_F,
        radius: f32,
        fill: D2D1_COLOR_F,
        outline: D2D1_COLOR_F,
        outline_width: f32,
    ) {
        if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
            return;
        }
        let rounded = D2D1_ROUNDED_RECT {
            rect: bounds,
            radiusX: radius.max(0.0),
            radiusY: radius.max(0.0),
        };
        let fill = self.faded(fill);
        // SAFETY: The target and brushes are alive and belong to the same
        // render target. Rounded rectangle values are finite layout pixels.
        unsafe {
            self.solid.SetColor(&fill);
            self.target.FillRoundedRectangle(&rounded, self.solid);
            if outline_width > 0.0 {
                let outline = self.faded(outline);
                self.solid.SetColor(&outline);
                self.target.DrawRoundedRectangle(
                    &rounded,
                    self.solid,
                    outline_width,
                    None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
                );
            }
        }
    }

    /// Draws a rounded liquid-glass popup from the cached wallpaper backdrop
    /// and runs the same deterministic CPU rim pass used by wallpaper panels.
    /// Returns false when the active material or backdrop cannot provide a
    /// glass surface, allowing the caller to use its solid fallback.
    pub(super) fn draw_liquid_glass_surface(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
        radius: f32,
        border: D2D1_COLOR_F,
        border_width: f32,
    ) -> Result<bool, String> {
        let Some(background) = model.wallpaper.as_deref() else {
            return Ok(false);
        };
        if !background.liquid_glass_active {
            return Ok(false);
        }
        let source_left = (bounds.left * 0.5).floor().max(0.0) as u32;
        let source_top = (bounds.top * 0.5).floor().max(0.0) as u32;
        let source_right = (bounds.right * 0.5)
            .ceil()
            .max(0.0)
            .min(background.width as f32) as u32;
        let source_bottom = (bounds.bottom * 0.5)
            .ceil()
            .max(0.0)
            .min(background.height as f32) as u32;
        let width = source_right.saturating_sub(source_left);
        let height = source_bottom.saturating_sub(source_top);
        if width == 0 || height == 0 {
            return Ok(false);
        }
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        for row in 0..height {
            let source_start = ((source_top + row) as usize * background.width as usize
                + source_left as usize)
                * 4;
            let target_start = row as usize * width as usize * 4;
            pixels[target_start..target_start + width as usize * 4].copy_from_slice(
                &background.pixels[source_start..source_start + width as usize * 4],
            );
        }
        crate::gfx::liquid_glass::apply_liquid_glass(
            &mut pixels,
            width,
            height,
            (radius * 0.5).max(1.0),
            1.0,
        );
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: pixels remains live through DrawBitmap and uses tightly
        // packed premultiplied BGRA at the declared stride.
        let bitmap = unsafe {
            self.target.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(pixels.as_ptr().cast()),
                width.saturating_mul(4),
                &properties,
            )
        }
        .map_err(|error| format!("创建液态玻璃弹出层位图失败：{error}"))?;
        // SAFETY: bitmap and target are live on this UI thread.
        unsafe {
            self.target.DrawBitmap(
                &bitmap,
                Some(&bounds),
                self.opacity.get(),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        self.round_rect(bounds, radius, fade(border, 0.0), border, border_width);
        Ok(true)
    }

    pub(super) fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: D2D1_COLOR_F, width: f32) {
        let color = self.faded(color);
        // SAFETY: The target and brush are live and width was clamped by caller.
        unsafe {
            self.solid.SetColor(&color);
            self.target.DrawLine(
                Vector2 { x: x1, y: y1 },
                Vector2 { x: x2, y: y2 },
                self.solid,
                width.max(1.0),
                None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
            );
        }
    }

    pub(super) fn fill_ellipse(
        &self,
        center_x: f32,
        center_y: f32,
        radius_x: f32,
        radius_y: f32,
        color: D2D1_COLOR_F,
    ) {
        if radius_x <= 0.0 || radius_y <= 0.0 {
            return;
        }
        let color = self.faded(color);
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 {
                x: center_x,
                y: center_y,
            },
            radiusX: radius_x,
            radiusY: radius_y,
        };
        // SAFETY: The render target and brush are live and the ellipse radii
        // are positive finite layout pixels.
        unsafe {
            self.solid.SetColor(&color);
            self.target.FillEllipse(&ellipse, self.solid);
        }
    }

    pub(super) fn ellipse_outline(
        &self,
        center_x: f32,
        center_y: f32,
        radius_x: f32,
        radius_y: f32,
        color: D2D1_COLOR_F,
        width: f32,
    ) {
        if radius_x <= 0.0 || radius_y <= 0.0 {
            return;
        }
        let color = self.faded(color);
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 {
                x: center_x,
                y: center_y,
            },
            radiusX: radius_x,
            radiusY: radius_y,
        };
        // SAFETY: The render target and brush are live and the ellipse radii
        // are positive finite layout pixels.
        unsafe {
            self.solid.SetColor(&color);
            self.target.DrawEllipse(
                &ellipse,
                self.solid,
                width.max(1.0),
                None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn text(
        &self,
        value: &str,
        spec: TextSpec,
        color: D2D1_COLOR_F,
        bounds: D2D_RECT_F,
        align: HAlign,
        valign: VAlign,
        wrap: bool,
    ) -> Result<(), String> {
        if value.is_empty() || bounds.right <= bounds.left || bounds.bottom <= bounds.top {
            return Ok(());
        }
        let color = self.faded(color);
        let style = match spec.family {
            FontFamily::Ui => TextStyle::ui(spec.size * self.scale, spec.weight, color),
            FontFamily::Mono => TextStyle::mono(spec.size * self.scale, spec.weight, color),
            FontFamily::Icon => TextStyle::icon(spec.size * self.scale, spec.weight, color),
        }
        .align(align)
        .valign(valign);
        let style = if spec.italic { style.italic() } else { style };
        let style = if wrap { style.wrap() } else { style };
        self.text.draw(
            self.target,
            self.solid,
            value,
            &style,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
        )
    }

    pub(super) fn text_left(
        &self,
        value: &str,
        spec: TextSpec,
        color: D2D1_COLOR_F,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        self.text(
            value,
            spec,
            color,
            bounds,
            HAlign::Left,
            VAlign::Center,
            false,
        )
    }

    pub(super) fn text_right(
        &self,
        value: &str,
        spec: TextSpec,
        color: D2D1_COLOR_F,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        self.text(
            value,
            spec,
            color,
            bounds,
            HAlign::Right,
            VAlign::Center,
            false,
        )
    }

    pub(super) fn text_center(
        &self,
        value: &str,
        spec: TextSpec,
        color: D2D1_COLOR_F,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        self.text(
            value,
            spec,
            color,
            bounds,
            HAlign::Center,
            VAlign::Center,
            false,
        )
    }
}
