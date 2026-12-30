//! Desktop wallpaper acquisition, WIC decoding, and Direct2D image effects.
//!
//! Direct3D/Direct2D/WIC objects are created and used only on the UI thread.
//! All geometry and parameter math comes from `bicktop-core`.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;

use bicktop_core::background::{
    BackgroundEffect, BackgroundFit, BackgroundSource, PixelRect, PixelSize, WallpaperPosition,
    effective_background, tiled_noise_sample, wallpaper_source_coordinate, wallpaper_transform,
};
use bicktop_core::{RgbColor, Settings};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, HMODULE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BORDER_MODE_HARD, D2D1_COLOR_F,
    D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Brightness, CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_BRIGHTNESS_PROP_BLACK_POINT,
    D2D1_BRIGHTNESS_PROP_WHITE_POINT, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION,
    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_MAP_OPTIONS_READ, D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_FLOAT,
    D2D1_PROPERTY_TYPE_VECTOR2, D2D1_SATURATION_PROP_SATURATION, D2D1CreateDevice, ID2D1Bitmap1,
    ID2D1DeviceContext, ID2D1Effect,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, SPI_GETDESKWALLPAPER, SystemParametersInfoW,
};
use windows::core::{Interface, PCWSTR};

const MAX_DECODED_EDGE: u32 = 4096;
const BLUR_DOWNSAMPLE_THRESHOLD: f32 = 8.0;
const BLUR_QUARTER_THRESHOLD: f32 = 16.0;
const NOISE_TILE_SIZE: u32 = 128;
const NOISE_LUMA_SCALE: f32 = 0.22;
#[cfg(test)]
const AUTO_CONTRAST_FOREGROUND: [u8; 3] = [235, 243, 251];

/// Stable identity used to validate wallpaper caches and detect slide changes.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct WallpaperSourceKey {
    pub path: Option<PathBuf>,
    pub modified_ns: Option<u128>,
    pub file_len: Option<u64>,
    pub position: i32,
    pub background: [u8; 3],
    pub synthetic_seed: Option<u64>,
}

/// How the wallpaper source should be interpreted by the offscreen pipeline.
#[derive(Clone, Debug, PartialEq)]
pub enum WallpaperSource {
    Desktop {
        path: Option<PathBuf>,
        position: WallpaperPosition,
        raw_position: i32,
        background: RgbColor,
        modified_ns: Option<u128>,
        file_len: Option<u64>,
        warning: Option<String>,
    },
    Synthetic {
        seed: u64,
        width: u32,
        height: u32,
    },
}

impl WallpaperSource {
    #[must_use]
    pub fn key(&self) -> WallpaperSourceKey {
        match self {
            Self::Desktop {
                path,
                raw_position,
                background,
                modified_ns,
                file_len,
                ..
            } => WallpaperSourceKey {
                path: path.clone(),
                modified_ns: *modified_ns,
                file_len: *file_len,
                position: *raw_position,
                background: background.channels(),
                synthetic_seed: None,
            },
            Self::Synthetic { seed, .. } => WallpaperSourceKey {
                path: None,
                modified_ns: None,
                file_len: None,
                position: 4,
                background: [0, 0, 0],
                synthetic_seed: Some(*seed),
            },
        }
    }

    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        match self {
            Self::Desktop { warning, .. } => warning.as_deref(),
            Self::Synthetic { .. } => None,
        }
    }

    #[must_use]
    pub fn synthetic(seed: u64, width: u32, height: u32) -> Self {
        Self::Synthetic {
            seed,
            width: width.max(1),
            height: height.max(1),
        }
    }
}

/// A decoded wallpaper canvas retained for repeated parameter changes.
#[derive(Clone, Debug)]
pub struct DecodedWallpaper {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct WallpaperPanelSpec {
    pub sigma: f32,
    /// Scale from one logical DIP to one pixel in the half-resolution panel.
    pub pixel_scale: f32,
    pub tint: RgbColor,
    pub tint_opacity: f32,
    pub seed: u64,
    pub radius: f32,
    pub refraction_strength: f32,
}

fn effect_render_parameters(effect: BackgroundEffect, sigma: f32) -> (f32, u32, f32) {
    let sigma = sigma.clamp(0.0, 64.0);
    match effect {
        BackgroundEffect::Custom => (0.0, 1, 1.0),
        BackgroundEffect::Acrylic => (sigma, downsample_factor(sigma), 1.0),
        BackgroundEffect::Liquid => (sigma, 1, 1.0),
    }
}

fn downsample_factor(sigma: f32) -> u32 {
    if sigma > BLUR_QUARTER_THRESHOLD {
        4
    } else if sigma > BLUR_DOWNSAMPLE_THRESHOLD {
        2
    } else {
        1
    }
}

impl DecodedWallpaper {
    /// Copies the wallpaper window beginning at `(origin_x, origin_y)` into a
    /// tightly packed opaque BGRA buffer. Coordinates outside the decoded
    /// desktop clamp to its nearest edge, matching the desktop-fill contract.
    #[must_use]
    pub fn cropped_viewport_bgra(
        &self,
        origin_x: i32,
        origin_y: i32,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        let mut output = vec![0_u8; width as usize * height as usize * 4];
        for y in 0..height {
            let source_y =
                (origin_y + y as i32).clamp(0, self.height.saturating_sub(1) as i32) as u32;
            for x in 0..width {
                let source_x =
                    (origin_x + x as i32).clamp(0, self.width.saturating_sub(1) as i32) as u32;
                let source = (source_y as usize * self.width as usize + source_x as usize) * 4;
                let target = (y as usize * width as usize + x as usize) * 4;
                output[target..target + 4].copy_from_slice(&self.pixels[source..source + 4]);
                output[target + 3] = 255;
            }
        }
        output
    }

    #[must_use]
    pub fn downsample(&self, factor: u32) -> Self {
        let factor = factor.max(1);
        let width = self.width.div_ceil(factor).max(1);
        let height = self.height.div_ceil(factor).max(1);
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        for y in 0..height {
            for x in 0..width {
                let mut sums = [0_u32; 4];
                let mut count = 0_u32;
                for sy in y * factor..((y + 1) * factor).min(self.height) {
                    for sx in x * factor..((x + 1) * factor).min(self.width) {
                        let index = (sy as usize * self.width as usize + sx as usize) * 4;
                        for channel in 0..4 {
                            sums[channel] += u32::from(self.pixels[index + channel]);
                        }
                        count += 1;
                    }
                }
                let target = (y as usize * width as usize + x as usize) * 4;
                for channel in 0..4 {
                    pixels[target + channel] = (sums[channel] / count.max(1)) as u8;
                }
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

/// Returns the active desktop wallpaper using `IDesktopWallpaper` (all monitors),
/// `SPI_GETDESKWALLPAPER`, `TranscodedWallpaper`, then solid-color fallbacks.
#[must_use]
pub fn desktop_wallpaper_source(desktop_size: PixelSize) -> WallpaperSource {
    let mut warning = None;
    let mut path: Option<PathBuf> = None;
    let mut position = WallpaperPosition::Fill;
    let mut raw_position = 4;
    let mut background = RgbColor::new(11, 15, 20);

    let accept_file = |candidate: String| -> Option<PathBuf> {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return None;
        }
        let p = PathBuf::from(trimmed);
        p.is_file().then_some(p)
    };

    // SAFETY: COM is initialized by the UI thread; the class is a static GUID.
    let desktop = unsafe {
        CoCreateInstance(
            &DesktopWallpaper,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok()
    .map(|wallpaper: IDesktopWallpaper| {
        // SAFETY: COM task-allocated strings are copied before CoTaskMemFree.
        unsafe {
            if let Ok(raw) = wallpaper.GetWallpaper(PCWSTR::null())
                && !raw.0.is_null()
            {
                let value = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0.cast::<c_void>()));
                path = accept_file(value);
            }
            if path.is_none()
                && let Ok(count) = wallpaper.GetMonitorDevicePathCount()
            {
                for idx in 0..count {
                    let Ok(mon_raw) = wallpaper.GetMonitorDevicePathAt(idx) else {
                        continue;
                    };
                    if mon_raw.0.is_null() {
                        continue;
                    }
                    if let Ok(wp_raw) = wallpaper.GetWallpaper(PCWSTR(mon_raw.0))
                        && !wp_raw.0.is_null()
                    {
                        let value = wp_raw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(wp_raw.0.cast::<c_void>()));
                        if let Some(found) = accept_file(value) {
                            path = Some(found);
                        }
                    }
                    CoTaskMemFree(Some(mon_raw.0.cast::<c_void>()));
                    if path.is_some() {
                        break;
                    }
                }
            }
            if let Ok(value) = wallpaper.GetPosition() {
                raw_position = value.0;
                position = WallpaperPosition::from_desktop_value(value.0.max(0) as u32);
            }
            if let Ok(value) = wallpaper.GetBackgroundColor() {
                background = colorref_to_rgb(value);
            }
            wallpaper
        }
    });

    if path.is_none() {
        if desktop.is_none() {
            warning = Some("IDesktopWallpaper 不可用，已回退 SPI_GETDESKWALLPAPER".to_owned());
        }
        let mut buffer = vec![0_u16; 32_768];
        // SAFETY: SystemParametersInfoW writes at most the supplied buffer.
        let spi = unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                buffer.len() as u32,
                Some(buffer.as_mut_ptr().cast()),
                Default::default(),
            )
        };
        if spi.is_ok() {
            let length = buffer
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(buffer.len());
            if length > 0 {
                path = accept_file(String::from_utf16_lossy(&buffer[..length]));
            }
        }
    }

    if path.is_none()
        && let Some(appdata) = std::env::var_os("APPDATA")
    {
        path = transcoded_wallpaper_fallback_in(Path::new(&appdata));
    }

    if path.is_some() {
        warning = None;
    } else if warning.is_none() {
        warning = Some("无法读取桌面壁纸，已回退纯色背景".to_owned());
    }

    let (modified_ns, file_len) = path
        .as_deref()
        .map(file_metadata_key)
        .unwrap_or((None, None));
    let _ = desktop_size;
    WallpaperSource::Desktop {
        path,
        position,
        raw_position,
        background,
        modified_ns,
        file_len,
        warning,
    }
}

pub(crate) fn transcoded_wallpaper_fallback_in(appdata: &Path) -> Option<PathBuf> {
    let themes = appdata.join("Microsoft").join("Windows").join("Themes");
    for name in ["TranscodedWallpaper", "TranscodedWallpaper.jpg"] {
        let candidate = themes.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn file_metadata_key(path: &Path) -> (Option<u128>, Option<u64>) {
    std::fs::metadata(path)
        .ok()
        .map(|metadata| {
            (
                metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos()),
                Some(metadata.len()),
            )
        })
        .unwrap_or((None, None))
}

/// Settings-only portion of the wallpaper source selector. A change forces a
/// fresh source resolution while unchanged appearance parameters keep caches.
#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperSourceConfig {
    pub source: BackgroundSource,
    pub image_path: String,
    pub fit: BackgroundFit,
    pub solid: RgbColor,
}

impl From<&Settings> for WallpaperSourceConfig {
    fn from(settings: &Settings) -> Self {
        Self {
            source: settings.background_source,
            image_path: settings.background_image_path.clone(),
            fit: settings.background_fit,
            solid: settings.background_solid_color,
        }
    }
}

/// Resolves the effective wallpaper for P4.5's desktop/image/solid selector.
#[must_use]
pub fn wallpaper_source_for_settings(
    settings: &Settings,
    desktop_size: PixelSize,
) -> WallpaperSource {
    match settings.background_source {
        BackgroundSource::Desktop => desktop_wallpaper_source(desktop_size),
        BackgroundSource::Image => {
            let trimmed = settings.background_image_path.trim();
            let path = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
            let (modified_ns, file_len) = path
                .as_deref()
                .map(file_metadata_key)
                .unwrap_or((None, None));
            WallpaperSource::Desktop {
                path,
                position: settings.background_fit.wallpaper_position(),
                raw_position: settings
                    .background_fit
                    .wallpaper_position()
                    .to_desktop_value() as i32,
                background: settings.background_solid_color,
                modified_ns,
                file_len,
                warning: trimmed
                    .is_empty()
                    .then(|| "尚未选择自选背景图片，已使用纯色".to_owned()),
            }
        }
        BackgroundSource::Solid => WallpaperSource::Desktop {
            path: None,
            position: settings.background_fit.wallpaper_position(),
            raw_position: settings
                .background_fit
                .wallpaper_position()
                .to_desktop_value() as i32,
            background: settings.background_solid_color,
            modified_ns: None,
            file_len: None,
            warning: None,
        },
    }
}
fn colorref_to_rgb(value: COLORREF) -> RgbColor {
    let raw = value.0;
    RgbColor::new(
        (raw & 0xff) as u8,
        ((raw >> 8) & 0xff) as u8,
        ((raw >> 16) & 0xff) as u8,
    )
}

/// Direct2D effect runtime used by the wallpaper cache and slider benchmark.
pub struct WallpaperRuntime {
    _d3d_device: ID3D11Device,
    _d3d_context: ID3D11DeviceContext,
    context: ID2D1DeviceContext,
    wic: IWICImagingFactory,
    blur: ID2D1Effect,
    brightness: ID2D1Effect,
    saturation: ID2D1Effect,
    liquid_fallback: AtomicBool,
}

mod runtime;
pub use runtime::synthetic_scenic_desktop;

fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let levels = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let mut device = None;
        let mut feature = D3D_FEATURE_LEVEL::default();
        let mut context = None;
        // SAFETY: Feature-level slice is live and all output pointers are valid.
        let result = unsafe {
            D3D11CreateDevice(
                None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature),
                Some(&mut context),
            )
        };
        if result.is_ok()
            && let (Some(device), Some(context)) = (device, context)
        {
            return Ok((device, context));
        }
    }
    Err("无法创建 D3D11 硬件或 WARP 设备".to_owned())
}

fn bitmap_properties(
    options: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS,
) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: ManuallyDrop::new(None),
    }
}

fn transparent() -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    }
}

fn prop_index(index: i32) -> u32 {
    u32::try_from(index).expect("Direct2D property indices are non-negative")
}

unsafe fn set_f32(effect: &ID2D1Effect, index: u32, value: f32) -> Result<(), String> {
    // SAFETY: Property type and byte length match Direct2D's contract.
    unsafe { effect.SetValue(index, D2D1_PROPERTY_TYPE_FLOAT, &value.to_ne_bytes()) }
        .map_err(|error| format!("设置 Direct2D 浮点属性失败：{error}"))
}

unsafe fn set_i32(effect: &ID2D1Effect, index: u32, value: i32) -> Result<(), String> {
    // SAFETY: Property type and byte length match Direct2D's contract.
    unsafe { effect.SetValue(index, D2D1_PROPERTY_TYPE_ENUM, &value.to_ne_bytes()) }
        .map_err(|error| format!("设置 Direct2D 枚举属性失败：{error}"))
}

unsafe fn set_vector2(effect: &ID2D1Effect, index: u32, value: [f32; 2]) -> Result<(), String> {
    let mut bytes = [0_u8; 8];
    bytes[..4].copy_from_slice(&value[0].to_ne_bytes());
    bytes[4..].copy_from_slice(&value[1].to_ne_bytes());
    // SAFETY: VECTOR2 is exactly two native-endian f32 values.
    unsafe { effect.SetValue(index, D2D1_PROPERTY_TYPE_VECTOR2, &bytes) }
        .map_err(|error| format!("设置 Direct2D 向量属性失败：{error}"))
}

fn primary_desktop_size() -> PixelSize {
    // SAFETY: Constants do not dereference pointers.
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1) as f32;
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1) as f32;
    PixelSize::new(width, height)
}

fn solid_desktop(size: PixelSize, color: [u8; 3]) -> DecodedWallpaper {
    let width = size.width.round().max(1.0) as u32;
    let height = size.height.round().max(1.0) as u32;
    let mut pixels = vec![0_u8; width as usize * height as usize * 4];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[color[2], color[1], color[0], 255]);
    }
    DecodedWallpaper {
        width,
        height,
        pixels,
    }
}

/// Deterministic hard-edged desktop used by PNG scenarios and benchmarks.
#[must_use]
pub fn synthetic_desktop(seed: u64, width: u32, height: u32) -> DecodedWallpaper {
    let width = width.max(1);
    let height = height.max(1);
    let mut pixels = vec![0_u8; width as usize * height as usize * 4];
    let palette = [
        [226, 78, 72],
        [42, 168, 205],
        [243, 188, 62],
        [125, 85, 208],
        [54, 190, 120],
        [238, 111, 166],
    ];
    for y in 0..height {
        let fy = y as f32 / height.max(1) as f32;
        for x in 0..width {
            let fx = x as f32 / width.max(1) as f32;
            let cell_x = ((fx * 7.0).floor() as u64 + seed) % palette.len() as u64;
            let cell_y = ((fy * 5.0).floor() as u64 * 3 + seed / 7) % palette.len() as u64;
            let checker = (((x / 97) + (y / 83) + seed as u32) & 1) as u64;
            let mut rgb = palette[((cell_x + cell_y + checker) % palette.len() as u64) as usize];
            if (x / 41 + y / 53) % 11 == 0 {
                rgb = [245 - rgb[0] / 3, 245 - rgb[1] / 3, 245 - rgb[2] / 3];
            }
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

fn compose_desktop(
    source: &[u8],
    source_width: u32,
    source_height: u32,
    desktop_width: u32,
    desktop_height: u32,
    position: WallpaperPosition,
    background: [u8; 3],
) -> Result<DecodedWallpaper, String> {
    let transform = wallpaper_transform(
        PixelSize::new(source_width as f32, source_height as f32),
        PixelSize::new(desktop_width as f32, desktop_height as f32),
        position,
    );
    let mut desktop = vec![0_u8; desktop_width as usize * desktop_height as usize * 4];
    for pixel in desktop.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[background[2], background[1], background[0], 255]);
    }
    for y in 0..desktop_height {
        for x in 0..desktop_width {
            let Some((sx, sy)) =
                wallpaper_source_coordinate(transform, 0.0, 0.0, x as f32 + 0.5, y as f32 + 0.5)
            else {
                continue;
            };
            let color = sample_bilinear(source, source_width, source_height, sx, sy);
            let index = (y as usize * desktop_width as usize + x as usize) * 4;
            desktop[index] = color[2];
            desktop[index + 1] = color[1];
            desktop[index + 2] = color[0];
            desktop[index + 3] = 255;
        }
    }
    Ok(DecodedWallpaper {
        width: desktop_width,
        height: desktop_height,
        pixels: desktop,
    })
}

fn sample_bilinear(source: &[u8], width: u32, height: u32, x: f32, y: f32) -> [u8; 3] {
    if width == 0 || height == 0 {
        return [0, 0, 0];
    }
    let x = x.rem_euclid(width as f32) - 0.5;
    let y = y.rem_euclid(height as f32) - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let tx = x - x.floor();
    let ty = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [f32; 3] {
        let px = ix.rem_euclid(width as i32) as usize;
        let py = iy.rem_euclid(height as i32) as usize;
        let index = (py * width as usize + px) * 4;
        [
            f32::from(source[index + 2]),
            f32::from(source[index + 1]),
            f32::from(source[index]),
        ]
    };
    let top_left = sample(x0, y0);
    let top_right = sample(x0 + 1, y0);
    let bottom_left = sample(x0, y0 + 1);
    let bottom_right = sample(x0 + 1, y0 + 1);
    let mut output = [0_u8; 3];
    for channel in 0..3 {
        let top = top_left[channel] + (top_right[channel] - top_left[channel]) * tx;
        let bottom = bottom_left[channel] + (bottom_right[channel] - bottom_left[channel]) * tx;
        output[channel] = (top + (bottom - top) * ty).round().clamp(0.0, 255.0) as u8;
    }
    output
}

fn crop_panel(decoded: &DecodedWallpaper, panel: PixelRect, width: u32, height: u32) -> Vec<u8> {
    let mut output = vec![0_u8; width as usize * height as usize * 4];
    for row in 0..height {
        let global_y =
            (panel.y.round() as i64 + i64::from(row)).rem_euclid(i64::from(decoded.height));
        for column in 0..width {
            let global_x =
                (panel.x.round() as i64 + i64::from(column)).rem_euclid(i64::from(decoded.width));
            let source_index = (global_y as usize * decoded.width as usize + global_x as usize) * 4;
            let target_index = (row as usize * width as usize + column as usize) * 4;
            output[target_index..target_index + 4]
                .copy_from_slice(&decoded.pixels[source_index..source_index + 4]);
            output[target_index + 3] = 255;
        }
    }
    output
}

fn apply_tint_and_noise(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    tint: RgbColor,
    tint_opacity: f32,
    noise: f32,
    seed: u64,
) {
    let tint_opacity = tint_opacity.clamp(0.0, 1.0);
    let noise = noise.clamp(0.0, 0.08);
    let noise_tile = (noise > 0.0).then(|| {
        let seed = (seed.wrapping_add(17) & u64::from(u32::MAX)) as u32;
        let mut tile = [0.0_f32; NOISE_TILE_SIZE as usize * NOISE_TILE_SIZE as usize];
        for y in 0..NOISE_TILE_SIZE {
            for x in 0..NOISE_TILE_SIZE {
                tile[(y * NOISE_TILE_SIZE + x) as usize] =
                    tiled_noise_sample(x, y, seed) * noise * NOISE_LUMA_SCALE * 255.0;
            }
        }
        tile
    });
    let workers = if pixels.len() >= 1024 * 1024 {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
    } else {
        1
    };
    let row_bytes = width as usize * 4;
    let rows_per_worker = height.div_ceil(workers as u32).max(1) as usize;
    std::thread::scope(|scope| {
        for (chunk_index, chunk) in pixels.chunks_mut(row_bytes * rows_per_worker).enumerate() {
            let start_y = chunk_index * rows_per_worker;
            let noise_tile = noise_tile.as_ref().map(|tile| &tile[..]);
            scope.spawn(move || {
                apply_tint_and_noise_rows(
                    chunk,
                    width as usize,
                    start_y,
                    tint,
                    tint_opacity,
                    noise_tile,
                );
            });
        }
    });
}

#[inline]
fn apply_tint_and_noise_rows(
    pixels: &mut [u8],
    width: usize,
    start_y: usize,
    tint: RgbColor,
    tint_opacity: f32,
    noise_tile: Option<&[f32]>,
) {
    let rows = pixels.len() / (width * 4);
    for local_y in 0..rows {
        let tile_y = (start_y + local_y) & (NOISE_TILE_SIZE as usize - 1);
        for x in 0..width {
            let index = (local_y * width + x) * 4;
            let base = RgbColor::new(pixels[index + 2], pixels[index + 1], pixels[index]);
            let tinted = effective_background(base, tint, tint_opacity);
            let delta = noise_tile.map_or(0.0, |tile| {
                tile[tile_y * NOISE_TILE_SIZE as usize + (x & (NOISE_TILE_SIZE as usize - 1))]
            });
            let r = (f32::from(tinted.r) + delta).round().clamp(0.0, 255.0) as u8;
            let g = (f32::from(tinted.g) + delta).round().clamp(0.0, 255.0) as u8;
            let b = (f32::from(tinted.b) + delta).round().clamp(0.0, 255.0) as u8;
            pixels[index] = b;
            pixels[index + 1] = g;
            pixels[index + 2] = r;
            pixels[index + 3] = 255;
        }
    }
}

/// Averages an opaque BGRA background for automatic contrast decisions.
#[must_use]
#[cfg(test)]
pub fn average_background(pixels: &[u8]) -> [u8; 3] {
    if pixels.len() < 4 {
        return [0, 0, 0];
    }
    let mut sums = [0_u64; 3];
    let count = (pixels.len() / 4) as u64;
    for pixel in pixels.as_chunks::<4>().0 {
        sums[0] += u64::from(pixel[2]);
        sums[1] += u64::from(pixel[1]);
        sums[2] += u64::from(pixel[0]);
    }
    [
        (sums[0] / count) as u8,
        (sums[1] / count) as u8,
        (sums[2] / count) as u8,
    ]
}

/// Applies the automatic-contrast rule to an overlay foreground.
#[must_use]
#[cfg(test)]
pub fn readable_foreground(background: [u8; 3], auto_contrast: bool) -> [u8; 3] {
    bicktop_core::ensure_automatic_contrast(
        AUTO_CONTRAST_FOREGROUND,
        background,
        auto_contrast,
        4.5,
    )
}

#[cfg(test)]
mod tests;
