use super::*;

impl WallpaperRuntime {
    pub fn new() -> Result<Self, String> {
        Self::new_with_liquid_mode(false, false, false)
    }

    pub(super) fn new_with_liquid_mode(
        _liquid_gpu_enabled: bool,
        _force_fallback: bool,
        _liquid_gpu_diagnostic: bool,
    ) -> Result<Self, String> {
        let (device, d3d_context) = create_d3d11_device()?;
        // SAFETY: The D3D11 device has BGRA support and exposes IDXGIDevice.
        let dxgi = device
            .cast::<IDXGIDevice>()
            .map_err(|error| format!("获取 IDXGIDevice 失败：{error}"))?;
        // SAFETY: `dxgi` is live; null properties select Direct2D defaults.
        let d2d_device = unsafe { D2D1CreateDevice(&dxgi, None) }
            .map_err(|error| format!("创建 Direct2D 设备失败：{error}"))?;
        // SAFETY: Context is created on the UI thread and used only there.
        let d2d_context = unsafe { d2d_device.CreateDeviceContext(Default::default()) }
            .map_err(|error| format!("创建 Direct2D 设备上下文失败：{error}"))?;
        // SAFETY: COM is initialized by the UI caller before WIC creation.
        let wic: IWICImagingFactory = unsafe {
            CoCreateInstance(
                &CLSID_WICImagingFactory,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .map_err(|error| format!("创建 WIC 工厂失败：{error}"))?;
        // SAFETY: Each class identifier is a static GUID and context is live.
        let blur = unsafe { d2d_context.CreateEffect(&CLSID_D2D1GaussianBlur) }
            .map_err(|error| format!("创建高斯模糊效果失败：{error}"))?;
        let brightness = unsafe { d2d_context.CreateEffect(&CLSID_D2D1Brightness) }
            .map_err(|error| format!("创建亮度效果失败：{error}"))?;
        let saturation = unsafe { d2d_context.CreateEffect(&CLSID_D2D1Saturation) }
            .map_err(|error| format!("创建饱和度效果失败：{error}"))?;
        Ok(Self {
            _d3d_device: device,
            _d3d_context: d3d_context,
            context: d2d_context,
            wic,
            blur,
            brightness,
            saturation,
            liquid_fallback: AtomicBool::new(false),
        })
    }

    /// Decodes once so slider samples do not repeat WIC work.
    pub fn decode(&self, source: &WallpaperSource) -> Result<DecodedWallpaper, String> {
        match source {
            WallpaperSource::Synthetic {
                seed,
                width,
                height,
            } => Ok(synthetic_desktop(*seed, *width, *height)),
            WallpaperSource::Desktop {
                path,
                position,
                background,
                ..
            } => {
                let Some(path) = path.as_deref() else {
                    return Ok(solid_desktop(primary_desktop_size(), background.channels()));
                };
                self.decode_file(path, *position, *background, primary_desktop_size())
                    .or_else(|_| Ok(solid_desktop(primary_desktop_size(), background.channels())))
            }
        }
    }

    pub fn liquid_fallback(&self) -> bool {
        self.liquid_fallback
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Applies Direct2D Gaussian blur, brightness, and saturation, then tint
    /// and tiled noise. Output is opaque top-down premultiplied BGRA.
    pub fn render_panel(
        &self,
        decoded: &DecodedWallpaper,
        settings: &Settings,
        panel: PixelRect,
        spec: WallpaperPanelSpec,
    ) -> Result<Vec<u8>, String> {
        let width = panel.width.round().max(1.0) as u32;
        let height = panel.height.round().max(1.0) as u32;
        let source = crop_panel(decoded, panel, width, height);
        self.liquid_fallback
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let effect = if settings.run_mode == bicktop_core::RunMode::Desktop {
            BackgroundEffect::Custom
        } else {
            settings.background_effect
        };
        let (mut sigma, factor, saturation_scale) = effect_render_parameters(effect, spec.sigma);
        if effect == BackgroundEffect::Liquid {
            sigma *= spec.pixel_scale.max(0.0);
        }
        let work_width = width.div_ceil(factor);
        let work_height = height.div_ceil(factor);

        // SAFETY: Runtime interfaces are live, buffers are packed BGRA, and
        // all device-dependent resources remain on the UI thread.
        unsafe {
            let source_bitmap =
                self.bitmap_from_pixels(width, height, &source, D2D1_BITMAP_OPTIONS_NONE)?;
            let reduced = if factor > 1 {
                let bitmap = self.create_target_bitmap(work_width, work_height)?;
                self.context.SetTarget(
                    &bitmap
                        .cast::<windows::Win32::Graphics::Direct2D::ID2D1Image>()
                        .map_err(|error| format!("转换 Direct2D 目标位图失败：{error}"))?,
                );
                self.context.BeginDraw();
                self.context.Clear(Some(&transparent()));
                self.context.DrawBitmap(
                    &source_bitmap,
                    Some(&D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: work_width as f32,
                        bottom: work_height as f32,
                    }),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
                self.context
                    .EndDraw(None, None)
                    .map_err(|error| format!("结束 Direct2D 壁纸绘制失败：{error}"))?;
                Some(bitmap)
            } else {
                None
            };
            let input_image = if let Some(bitmap) = &reduced {
                bitmap
                    .cast::<windows::Win32::Graphics::Direct2D::ID2D1Image>()
                    .map_err(|error| format!("转换 Direct2D 模糊输入失败：{error}"))?
            } else {
                source_bitmap
                    .cast::<windows::Win32::Graphics::Direct2D::ID2D1Image>()
                    .map_err(|error| format!("转换 Direct2D 模糊输入失败：{error}"))?
            };

            self.blur.SetInput(0, &input_image, true);
            set_f32(
                &self.blur,
                prop_index(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0),
                sigma / factor as f32,
            )?;
            set_i32(
                &self.blur,
                prop_index(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0),
                D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0,
            )?;
            set_i32(
                &self.blur,
                prop_index(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0),
                D2D1_BORDER_MODE_HARD.0,
            )?;
            let blur_output = self
                .blur
                .GetOutput()
                .map_err(|error| format!("读取高斯模糊输出失败：{error}"))?;

            self.brightness.SetInput(0, &blur_output, true);
            let brightness = settings.wallpaper_brightness.clamp(-0.8, 0.0);
            let (black, white) = if brightness >= 0.0 {
                ([0.0_f32, brightness], [1.0 - brightness, 1.0_f32])
            } else {
                let amount = -brightness;
                ([amount, 0.0_f32], [1.0_f32, 1.0 - amount])
            };
            set_vector2(
                &self.brightness,
                prop_index(D2D1_BRIGHTNESS_PROP_BLACK_POINT.0),
                black,
            )?;
            set_vector2(
                &self.brightness,
                prop_index(D2D1_BRIGHTNESS_PROP_WHITE_POINT.0),
                white,
            )?;
            let brightness_output = self
                .brightness
                .GetOutput()
                .map_err(|error| format!("读取亮度输出失败：{error}"))?;

            self.saturation.SetInput(0, &brightness_output, true);
            set_f32(
                &self.saturation,
                prop_index(D2D1_SATURATION_PROP_SATURATION.0),
                (settings.wallpaper_saturation * saturation_scale).clamp(0.0, 2.0),
            )?;
            let final_output = self
                .saturation
                .GetOutput()
                .map_err(|error| format!("读取饱和度输出失败：{error}"))?;

            let target = self.create_target_bitmap(width, height)?;
            self.context.SetTarget(
                &target
                    .cast::<windows::Win32::Graphics::Direct2D::ID2D1Image>()
                    .map_err(|error| format!("转换 Direct2D 输出目标失败：{error}"))?,
            );
            self.context.BeginDraw();
            self.context.Clear(Some(&transparent()));
            if factor > 1 {
                self.context.SetTransform(&Matrix3x2::scale(
                    width as f32 / work_width as f32,
                    height as f32 / work_height as f32,
                ));
            }
            self.context.DrawImage(
                &final_output,
                None,
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            if factor > 1 {
                self.context.SetTransform(&Matrix3x2::identity());
            }
            self.context
                .EndDraw(None, None)
                .map_err(|error| format!("结束 Direct2D 壁纸绘制失败：{error}"))?;

            let readback = self.create_target_bitmap_with_options(
                width,
                height,
                D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            )?;
            readback
                .CopyFromBitmap(None, &target, None)
                .map_err(|error| format!("复制 Direct2D 壁纸结果失败：{error}"))?;
            let mapped = readback
                .Map(D2D1_MAP_OPTIONS_READ)
                .map_err(|error| format!("映射 Direct2D 壁纸结果失败：{error}"))?;
            let mut pixels = vec![0_u8; width as usize * height as usize * 4];
            let row_bytes = width as usize * 4;
            for row in 0..height as usize {
                let source_row =
                    slice::from_raw_parts(mapped.bits.add(row * mapped.pitch as usize), row_bytes);
                pixels[row * row_bytes..(row + 1) * row_bytes].copy_from_slice(source_row);
            }
            let _ = readback.Unmap();

            apply_tint_and_noise(
                &mut pixels,
                width,
                height,
                if effect == BackgroundEffect::Liquid {
                    RgbColor::new(0, 0, 0)
                } else {
                    spec.tint
                },
                if effect == BackgroundEffect::Liquid {
                    0.0
                } else {
                    spec.tint_opacity
                },
                if effect.uses_noise() {
                    settings.noise
                } else {
                    0.0
                },
                spec.seed,
            );
            if effect == BackgroundEffect::Liquid {
                let gpu = crate::gfx::liquid_glass_d3d11::apply(
                    &self._d3d_device,
                    &self._d3d_context,
                    &mut pixels,
                    &source,
                    width,
                    height,
                    spec.radius,
                    spec.refraction_strength,
                    spec.pixel_scale,
                    spec.tint
                        .channels()
                        .map(|channel| f32::from(channel) / 255.0),
                    spec.tint_opacity,
                );
                if gpu.is_err() {
                    self.liquid_fallback
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    crate::logging::event("liquid-glass.fallback", &[]);
                    let [red, green, blue] = spec.tint.channels();
                    crate::gfx::liquid_glass::apply_liquid_glass_with_sharp_and_tint(
                        &mut pixels,
                        &source,
                        width,
                        height,
                        spec.radius,
                        spec.refraction_strength,
                        [
                            f32::from(blue) / 255.0,
                            f32::from(green) / 255.0,
                            f32::from(red) / 255.0,
                        ],
                        spec.tint_opacity,
                    );
                }
            }
            Ok(pixels)
        }
    }

    pub(super) fn decode_file(
        &self,
        path: &Path,
        position: WallpaperPosition,
        background: RgbColor,
        desktop: PixelSize,
    ) -> Result<DecodedWallpaper, String> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Path is live NUL-terminated UTF-16 and the factory is live.
        let decoder = unsafe {
            self.wic.CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
        }
        .map_err(|error| format!("WIC 解码壁纸失败：{error}"))?;
        // SAFETY: Decoder is live and frame zero does not own the decoder.
        let frame =
            unsafe { decoder.GetFrame(0) }.map_err(|error| format!("读取壁纸帧失败：{error}"))?;
        let mut original_width = 0_u32;
        let mut original_height = 0_u32;
        // SAFETY: Both pointers are valid output parameters.
        unsafe { frame.GetSize(&mut original_width, &mut original_height) }
            .map_err(|error| format!("读取壁纸尺寸失败：{error}"))?;
        if original_width == 0 || original_height == 0 {
            return Err("壁纸尺寸为空".to_owned());
        }

        let desktop_width = desktop.width.round().max(1.0) as u32;
        let desktop_height = desktop.height.round().max(1.0) as u32;
        let (scaled_width, scaled_height) = match position {
            WallpaperPosition::Stretch => (desktop_width, desktop_height),
            WallpaperPosition::Fill | WallpaperPosition::Span => {
                let scale = (desktop_width as f32 / original_width as f32)
                    .max(desktop_height as f32 / original_height as f32);
                (
                    (original_width as f32 * scale).ceil().max(1.0) as u32,
                    (original_height as f32 * scale).ceil().max(1.0) as u32,
                )
            }
            WallpaperPosition::Fit => {
                let scale = (desktop_width as f32 / original_width as f32)
                    .min(desktop_height as f32 / original_height as f32);
                (
                    (original_width as f32 * scale).round().max(1.0) as u32,
                    (original_height as f32 * scale).round().max(1.0) as u32,
                )
            }
            WallpaperPosition::Center | WallpaperPosition::Tile => {
                let edge = original_width.max(original_height);
                if edge > MAX_DECODED_EDGE {
                    let scale = MAX_DECODED_EDGE as f32 / edge as f32;
                    (
                        (original_width as f32 * scale).round().max(1.0) as u32,
                        (original_height as f32 * scale).round().max(1.0) as u32,
                    )
                } else {
                    (original_width, original_height)
                }
            }
        };

        let frame_source: IWICBitmapSource = frame
            .cast()
            .map_err(|error| format!("读取 WIC 位图源失败：{error}"))?;
        let source: IWICBitmapSource =
            if (scaled_width, scaled_height) != (original_width, original_height) {
                // SAFETY: Scaler is created by the live factory and initialized
                // from the live frame source.
                let scaler = unsafe { self.wic.CreateBitmapScaler() }
                    .map_err(|error| format!("创建 WIC 缩放器失败：{error}"))?;
                // SAFETY: Source, dimensions, and interpolation are valid.
                unsafe {
                    scaler.Initialize(
                        &frame_source,
                        scaled_width,
                        scaled_height,
                        WICBitmapInterpolationModeHighQualityCubic,
                    )
                }
                .map_err(|error| format!("缩放壁纸失败：{error}"))?;
                scaler
                    .cast()
                    .map_err(|error| format!("保留缩放位图失败：{error}"))?
            } else {
                frame_source
            };

        // SAFETY: Converter is created by the live WIC factory.
        let converter = unsafe { self.wic.CreateFormatConverter() }
            .map_err(|error| format!("创建 WIC 格式转换器失败：{error}"))?;
        // SAFETY: PBGRA and no-palette options are valid for conversion.
        unsafe {
            converter.Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
        }
        .map_err(|error| format!("转换壁纸像素格式失败：{error}"))?;
        let stride = scaled_width
            .checked_mul(4)
            .ok_or_else(|| "壁纸行跨度溢出".to_owned())?;
        let byte_len = (stride as usize)
            .checked_mul(scaled_height as usize)
            .ok_or_else(|| "壁纸像素缓冲溢出".to_owned())?;
        let mut pixels = vec![0_u8; byte_len];
        // SAFETY: Buffer length is exactly stride * height and converter is live.
        unsafe { converter.CopyPixels(ptr::null(), stride, &mut pixels) }
            .map_err(|error| format!("读取壁纸像素失败：{error}"))?;
        compose_desktop(
            &pixels,
            scaled_width,
            scaled_height,
            desktop_width,
            desktop_height,
            position,
            background.channels(),
        )
    }

    unsafe fn bitmap_from_pixels(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
        options: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS,
    ) -> Result<ID2D1Bitmap1, String> {
        let properties = bitmap_properties(options);
        // SAFETY: Caller guarantees packed buffer dimensions; Direct2D copies
        // the source pixels before returning this bitmap.
        unsafe {
            self.context
                .CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width, height },
                    Some(pixels.as_ptr().cast()),
                    width.saturating_mul(4),
                    &properties,
                )
                .map_err(|error| format!("上传壁纸像素失败：{error}"))
        }
    }

    pub(super) fn create_target_bitmap(
        &self,
        width: u32,
        height: u32,
    ) -> Result<ID2D1Bitmap1, String> {
        self.create_target_bitmap_with_options(width, height, D2D1_BITMAP_OPTIONS_TARGET)
    }

    pub(super) fn create_target_bitmap_with_options(
        &self,
        width: u32,
        height: u32,
        options: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS,
    ) -> Result<ID2D1Bitmap1, String> {
        let properties = bitmap_properties(options);
        // SAFETY: Null source initializes a device-owned bitmap with the
        // requested dimensions and options.
        unsafe {
            self.context
                .CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width, height },
                    None,
                    0,
                    &properties,
                )
                .map_err(|error| format!("创建 Direct2D 壁纸位图失败：{error}"))
        }
    }
}

/// Deterministic soft-focus scenic gradient used to verify translucent glass
/// against a continuously varying backdrop.
#[must_use]
pub fn synthetic_scenic_desktop(width: u32, height: u32) -> DecodedWallpaper {
    let width = width.max(1);
    let height = height.max(1);
    let mut pixels = vec![0_u8; width as usize * height as usize * 4];
    for y in 0..height {
        let v = y as f32 / height.saturating_sub(1).max(1) as f32;
        for x in 0..width {
            let u = x as f32 / width.saturating_sub(1).max(1) as f32;
            let glow = (-((u - 0.28).powi(2) * 5.0 + (v - 0.34).powi(2) * 6.0)).exp();
            let ridge = ((u * 1.65 + v * 0.72) * std::f32::consts::PI).sin().powi(2);
            let rgb = [
                (28.0 + 44.0 * u + 26.0 * v + 38.0 * glow + 12.0 * ridge).clamp(0.0, 255.0) as u8,
                (44.0 + 42.0 * (1.0 - v) + 34.0 * u + 42.0 * glow + 10.0 * ridge).clamp(0.0, 255.0)
                    as u8,
                (78.0 + 58.0 * (1.0 - u) + 26.0 * v + 22.0 * (1.0 - glow) + 16.0 * ridge)
                    .clamp(0.0, 255.0) as u8,
            ];
            let index = (y as usize * width as usize + x as usize) * 4;
            pixels[index] = rgb[2];
            pixels[index + 1] = rgb[1];
            pixels[index + 2] = rgb[0];
            pixels[index + 3] = 255;
        }
    }
    DecodedWallpaper {
        width,
        height,
        pixels,
    }
}
