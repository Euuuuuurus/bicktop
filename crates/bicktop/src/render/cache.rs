use super::*;

pub(super) const MAX_RECYCLED_FRAME_BYTES: usize = 64 * 1024 * 1024;

thread_local! {
    pub(super) static RENDER_CACHE: RefCell<Option<RenderCache>> = const { RefCell::new(None) };
}

pub(super) struct RenderResources {
    pub(super) factory: ID2D1Factory,
    pub(super) solid: ID2D1SolidColorBrush,
    pub(super) left_bg: ID2D1LinearGradientBrush,
    pub(super) hover_spotlight: ID2D1RadialGradientBrush,
    pub(super) hover_layer: ID2D1Layer,
    pub(super) start_layer: ID2D1Layer,
    pub(super) wallpaper_bitmap: Option<(u64, ID2D1Bitmap)>,
}

impl RenderResources {
    fn new(target: &ID2D1RenderTarget, height: u32) -> Result<Self, String> {
        let initial = color(0, 0, 0);
        // SAFETY: `target` is live and `initial` is a valid color value.
        let solid = unsafe { target.CreateSolidColorBrush(&initial, None) }
            .map_err(|error| format!("创建 Direct2D 实色画刷失败：{error}"))?;
        let left_bg = gradient_brush(target, BG_LEFT_TOP, BG_LEFT_BOTTOM, height as f32)?;
        // SAFETY: The render target is live and exposes its factory.
        let factory = unsafe { target.GetFactory() }
            .map_err(|error| format!("读取 Direct2D 工厂失败：{error}"))?;
        let spotlight_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color(255, 255, 255),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: fade(color(255, 255, 255), 0.0),
            },
        ];
        // SAFETY: The stops are contiguous and belong to this target.
        let spotlight_collection = unsafe {
            target.CreateGradientStopCollection(
                &spotlight_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
        }
        .map_err(|error| format!("创建悬停光斑渐变失败：{error}"))?;
        let spotlight_properties = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: Vector2::new(0.0, 0.0),
            gradientOriginOffset: Vector2::new(0.0, 0.0),
            radiusX: 1.0,
            radiusY: 1.0,
        };
        // SAFETY: Properties and stop collection belong to the same live target.
        let hover_spotlight = unsafe {
            target.CreateRadialGradientBrush(&spotlight_properties, None, &spotlight_collection)
        }
        .map_err(|error| format!("创建悬停光斑画刷失败：{error}"))?;
        // SAFETY: Target-sized layers are owned by this single-threaded target.
        let hover_layer = unsafe { target.CreateLayer(None) }
            .map_err(|error| format!("创建磁贴裁剪图层失败：{error}"))?;
        let start_layer = unsafe { target.CreateLayer(None) }
            .map_err(|error| format!("创建开始模式动画图层失败：{error}"))?;
        Ok(Self {
            factory,
            solid,
            left_bg,
            hover_spotlight,
            hover_layer,
            start_layer,
            wallpaper_bitmap: None,
        })
    }

    pub(super) fn sync_wallpaper(
        &mut self,
        target: &ID2D1RenderTarget,
        model: &RenderModel<'_>,
    ) -> Result<(), String> {
        let Some(background) = model
            .wallpaper
            .as_deref()
            .filter(|_| !model.system_material)
        else {
            self.wallpaper_bitmap = None;
            return Ok(());
        };
        if self
            .wallpaper_bitmap
            .as_ref()
            .is_some_and(|(generation, _)| *generation == background.generation)
        {
            return Ok(());
        }
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: The pixel buffer is tightly packed BGRA and stays live for CreateBitmap.
        let bitmap = unsafe {
            target.CreateBitmap(
                D2D_SIZE_U {
                    width: background.width,
                    height: background.height,
                },
                Some(background.pixels.as_ptr().cast()),
                background.width.saturating_mul(4),
                &properties,
            )
        }
        .map_err(|error| format!("上传壁纸背景失败：{error}"))?;
        self.wallpaper_bitmap = Some((background.generation, bitmap));
        Ok(())
    }
}

pub(super) struct RenderCache {
    pub(super) surface: RenderSurface,
    pub(super) text: TextRenderer,
    pub(super) resources: RenderResources,
    pub(super) recycled_pixels: Vec<u8>,
    // Declared last so device resources drop before the COM apartment reference.
    _com: ComGuard,
}

impl RenderCache {
    pub(super) fn new(width: u32, height: u32) -> Result<Self, String> {
        let com = ComGuard::new();
        let surface = RenderSurface::new(width, height)?;
        let text = TextRenderer::new()?;
        let resources = RenderResources::new(surface.target(), height)?;
        Ok(Self {
            surface,
            text,
            resources,
            recycled_pixels: Vec::new(),
            _com: com,
        })
    }
}

pub(crate) fn shutdown_render_cache() {
    RENDER_CACHE.with(|slot| {
        *slot.borrow_mut() = None;
    });
}
