//! Pure wallpaper placement, crop, noise, and contrast calculations shared by
//! the renderer and phase checks. All coordinates are pixels unless noted.

use serde::{Deserialize, Serialize};

use crate::settings::RgbColor;
use crate::tile_board::relative_luminance;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundEffect {
    #[default]
    Custom,
    Acrylic,
    Liquid,
}

impl BackgroundEffect {
    pub const ALL: [Self; 3] = [Self::Custom, Self::Acrylic, Self::Liquid];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Custom => "自定义背景",
            Self::Acrylic => "亚克力",
            Self::Liquid => "液态玻璃",
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Acrylic => "acrylic",
            Self::Liquid => "liquid",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "custom" | "solid" | "image" | "自定义背景" => Some(Self::Custom),
            "acrylic" | "亚克力" => Some(Self::Acrylic),
            "liquid" | "liquid-glass" | "液态玻璃" => Some(Self::Liquid),
            _ => None,
        }
    }

    /// Material-specific starting tint opacity. The editable value remains a
    /// shared setting, so users can still choose any opacity after switching.
    #[must_use]
    pub const fn default_tint_opacity(self) -> f32 {
        match self {
            Self::Custom => 0.0,
            Self::Acrylic => 0.60,
            Self::Liquid => 0.18,
        }
    }

    #[must_use]
    pub const fn uses_noise(self) -> bool {
        matches!(self, Self::Acrylic)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundSource {
    #[default]
    Desktop,
    Image,
    Solid,
}

impl BackgroundSource {
    pub const ALL: [Self; 3] = [Self::Desktop, Self::Image, Self::Solid];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Desktop => "同步桌面壁纸",
            Self::Image => "自选图片",
            Self::Solid => "纯色",
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Image => "image",
            Self::Solid => "solid",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundFit {
    #[default]
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
}

impl BackgroundFit {
    pub const ALL: [Self; 5] = [
        Self::Fill,
        Self::Fit,
        Self::Stretch,
        Self::Center,
        Self::Tile,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fill => "填充",
            Self::Fit => "适应",
            Self::Stretch => "拉伸",
            Self::Center => "居中",
            Self::Tile => "平铺",
        }
    }

    #[must_use]
    pub const fn wallpaper_position(self) -> WallpaperPosition {
        match self {
            Self::Fill => WallpaperPosition::Fill,
            Self::Fit => WallpaperPosition::Fit,
            Self::Stretch => WallpaperPosition::Stretch,
            Self::Center => WallpaperPosition::Center,
            Self::Tile => WallpaperPosition::Tile,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WallpaperPosition {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

impl WallpaperPosition {
    #[must_use]
    pub const fn to_desktop_value(self) -> u32 {
        match self {
            Self::Center => 0,
            Self::Tile => 1,
            Self::Stretch => 2,
            Self::Fit => 3,
            Self::Fill => 4,
            Self::Span => 5,
        }
    }

    #[must_use]
    pub const fn from_desktop_value(value: u32) -> Self {
        match value {
            0 => Self::Center,
            1 => Self::Tile,
            2 => Self::Stretch,
            3 => Self::Fit,
            4 => Self::Fill,
            _ => Self::Span,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelSize {
    pub width: f32,
    pub height: f32,
}

impl PixelSize {
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl PixelRect {
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Placement of the source image on the primary desktop. `draw_rect` is in
/// desktop pixels; a panel is rendered by subtracting its top-left origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallpaperTransform {
    pub position: WallpaperPosition,
    pub source: PixelSize,
    pub desktop: PixelSize,
    pub draw_rect: PixelRect,
    pub scale_x: f32,
    pub scale_y: f32,
}

/// Computes desktop wallpaper placement for the primary monitor. `Span` uses
/// the primary monitor as its scope until multi-monitor virtual-screen bounds
/// are supplied by the platform layer.
#[must_use]
pub fn wallpaper_transform(
    source: PixelSize,
    desktop: PixelSize,
    position: WallpaperPosition,
) -> WallpaperTransform {
    let sw = source.width.max(1.0);
    let sh = source.height.max(1.0);
    let dw = desktop.width.max(1.0);
    let dh = desktop.height.max(1.0);
    let (scale_x, scale_y, tile) = match position {
        WallpaperPosition::Stretch => (dw / sw, dh / sh, false),
        WallpaperPosition::Fit => {
            let scale = (dw / sw).min(dh / sh);
            (scale, scale, false)
        }
        WallpaperPosition::Fill | WallpaperPosition::Span => {
            let scale = (dw / sw).max(dh / sh);
            (scale, scale, false)
        }
        WallpaperPosition::Center => (1.0, 1.0, false),
        WallpaperPosition::Tile => (1.0, 1.0, true),
    };
    let width = sw * scale_x;
    let height = sh * scale_y;
    let (x, y) = if tile {
        (0.0, 0.0)
    } else {
        ((dw - width) * 0.5, (dh - height) * 0.5)
    };
    WallpaperTransform {
        position,
        source: PixelSize::new(sw, sh),
        desktop: PixelSize::new(dw, dh),
        draw_rect: PixelRect::new(x, y, width, height),
        scale_x,
        scale_y,
    }
}

/// Returns the source-image coordinate sampled by a panel pixel. `None` means
/// the panel pixel is outside a non-tiling image and must use the wallpaper
/// background color.
#[must_use]
pub fn wallpaper_source_coordinate(
    transform: WallpaperTransform,
    panel_origin_x: f32,
    panel_origin_y: f32,
    local_x: f32,
    local_y: f32,
) -> Option<(f32, f32)> {
    let desktop_x = panel_origin_x + local_x;
    let desktop_y = panel_origin_y + local_y;
    if transform.position == WallpaperPosition::Tile {
        return Some((
            desktop_x.rem_euclid(transform.source.width),
            desktop_y.rem_euclid(transform.source.height),
        ));
    }
    let rect = transform.draw_rect;
    if desktop_x < rect.x
        || desktop_y < rect.y
        || desktop_x >= rect.x + rect.width
        || desktop_y >= rect.y + rect.height
    {
        return None;
    }
    Some((
        (desktop_x - rect.x) / transform.scale_x,
        (desktop_y - rect.y) / transform.scale_y,
    ))
}

/// Deterministic signed noise in [-1, 1], used for the 128x128 tiled overlay.
#[must_use]
pub fn tiled_noise_sample(x: u32, y: u32, seed: u32) -> f32 {
    let tile_x = x & 127;
    let tile_y = y & 127;
    let mut value = tile_x
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(tile_y.wrapping_mul(0x85EB_CA6B))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE35));
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^= value >> 16;
    (value as f32 / u32::MAX as f32) * 2.0 - 1.0
}

#[must_use]
pub fn contrast_ratio(foreground: [u8; 3], background: [u8; 3]) -> f32 {
    let foreground = relative_luminance(foreground);
    let background = relative_luminance(background);
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

#[must_use]
pub fn effective_background(underlay: RgbColor, tint: RgbColor, opacity: f32) -> RgbColor {
    underlay.mix(tint, opacity)
}

/// Raises foreground contrast to at least `minimum` by moving its channels
/// toward black or white while retaining useful color information.
#[must_use]
pub fn ensure_automatic_contrast(
    foreground: [u8; 3],
    background: [u8; 3],
    enabled: bool,
    minimum: f32,
) -> [u8; 3] {
    if !enabled || contrast_ratio(foreground, background) >= minimum {
        return foreground;
    }
    let black_contrast = contrast_ratio([0, 0, 0], background);
    let white_contrast = contrast_ratio([255, 255, 255], background);
    let target = if black_contrast >= white_contrast {
        [0_u8; 3]
    } else {
        [255_u8; 3]
    };
    let mut low = 0.0_f32;
    let mut high = 1.0_f32;
    let mut best = target;
    for _ in 0..20 {
        let amount = (low + high) * 0.5;
        let candidate = RgbColor::new(foreground[0], foreground[1], foreground[2])
            .mix(RgbColor::new(target[0], target[1], target[2]), amount)
            .channels();
        if contrast_ratio(candidate, background) >= minimum {
            best = candidate;
            high = amount;
        } else {
            low = amount;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{DEFAULT_TINT_COLOR, parse_hex_color};

    fn close(left: f32, right: f32) {
        assert!((left - right).abs() < 0.001, "{left} != {right}");
    }

    #[test]
    fn fill_covers_and_centers() {
        let transform = wallpaper_transform(
            PixelSize::new(400.0, 300.0),
            PixelSize::new(1000.0, 500.0),
            WallpaperPosition::Fill,
        );
        close(transform.scale_x, 2.5);
        close(transform.draw_rect.width, 1000.0);
        close(transform.draw_rect.height, 750.0);
        close(transform.draw_rect.y, -125.0);
    }

    #[test]
    fn fit_contains_and_centers_with_background_bars() {
        let transform = wallpaper_transform(
            PixelSize::new(400.0, 300.0),
            PixelSize::new(1000.0, 500.0),
            WallpaperPosition::Fit,
        );
        close(transform.scale_x, 1.666_666_7);
        close(transform.draw_rect.x, 166.666_67);
        close(transform.draw_rect.height, 500.0);
        assert!(wallpaper_source_coordinate(transform, 0.0, 0.0, 5.0, 200.0).is_none());
        assert!(wallpaper_source_coordinate(transform, 0.0, 0.0, 500.0, 200.0).is_some());
    }

    #[test]
    fn stretch_uses_independent_scales() {
        let transform = wallpaper_transform(
            PixelSize::new(400.0, 300.0),
            PixelSize::new(1000.0, 500.0),
            WallpaperPosition::Stretch,
        );
        close(transform.scale_x, 2.5);
        close(transform.scale_y, 1.666_666_7);
        close(transform.draw_rect.width, 1000.0);
        close(transform.draw_rect.height, 500.0);
    }

    #[test]
    fn centered_image_preserves_native_size() {
        let transform = wallpaper_transform(
            PixelSize::new(400.0, 300.0),
            PixelSize::new(1000.0, 500.0),
            WallpaperPosition::Center,
        );
        close(transform.draw_rect.x, 300.0);
        close(transform.draw_rect.y, 100.0);
        close(transform.draw_rect.width, 400.0);
        close(transform.draw_rect.height, 300.0);
    }

    #[test]
    fn tiled_image_wraps_continuously_across_panel_origin() {
        let transform = wallpaper_transform(
            PixelSize::new(128.0, 128.0),
            PixelSize::new(1000.0, 500.0),
            WallpaperPosition::Tile,
        );
        assert_eq!(
            wallpaper_source_coordinate(transform, 25.0, 40.0, 5.0, 7.0),
            Some((30.0, 47.0))
        );
        assert_eq!(
            wallpaper_source_coordinate(transform, 25.0, 40.0, 103.0, 100.0),
            Some((0.0, 12.0))
        );
    }

    #[test]
    fn panel_crop_subtracts_origin_and_preserves_desktop_continuity() {
        let transform = wallpaper_transform(
            PixelSize::new(800.0, 600.0),
            PixelSize::new(1600.0, 900.0),
            WallpaperPosition::Fill,
        );
        let left_last = wallpaper_source_coordinate(transform, 0.0, 0.0, 799.0, 400.0);
        let right_first = wallpaper_source_coordinate(transform, 800.0, 0.0, 0.0, 400.0);
        let (lx, ly) = left_last.unwrap();
        let (rx, ry) = right_first.unwrap();
        close(ly, ry);
        // Adjacent pixel centers differ by exactly half a source pixel after
        // the 2x desktop fill scale; desktop continuity must not introduce a gap.
        assert!((rx - lx - 0.5).abs() < 0.01);
    }

    #[test]
    fn span_falls_back_to_primary_monitor_fill() {
        let fill = wallpaper_transform(
            PixelSize::new(320.0, 200.0),
            PixelSize::new(800.0, 600.0),
            WallpaperPosition::Fill,
        );
        let span = wallpaper_transform(
            PixelSize::new(320.0, 200.0),
            PixelSize::new(800.0, 600.0),
            WallpaperPosition::Span,
        );
        assert_eq!(fill.draw_rect, span.draw_rect);
    }

    #[test]
    fn desktop_position_values_match_windows_contract() {
        assert_eq!(
            WallpaperPosition::from_desktop_value(0),
            WallpaperPosition::Center
        );
        assert_eq!(
            WallpaperPosition::from_desktop_value(1),
            WallpaperPosition::Tile
        );
        assert_eq!(
            WallpaperPosition::from_desktop_value(2),
            WallpaperPosition::Stretch
        );
        assert_eq!(
            WallpaperPosition::from_desktop_value(3),
            WallpaperPosition::Fit
        );
        assert_eq!(
            WallpaperPosition::from_desktop_value(4),
            WallpaperPosition::Fill
        );
        assert_eq!(
            WallpaperPosition::from_desktop_value(5),
            WallpaperPosition::Span
        );
    }

    #[test]
    fn noise_is_deterministic_bounded_and_tiles_every_128_pixels() {
        for y in 0..128 {
            for x in 0..128 {
                let value = tiled_noise_sample(x, y, 17);
                assert!((-1.0..=1.0).contains(&value));
                assert_eq!(value, tiled_noise_sample(x + 128, y + 256, 17));
            }
        }
        assert_ne!(tiled_noise_sample(1, 2, 3), tiled_noise_sample(1, 2, 4));
    }

    #[test]
    fn tint_mix_moves_toward_color_monotonically() {
        let underlay = RgbColor::new(240, 240, 240);
        let tint = parse_hex_color(DEFAULT_TINT_COLOR).unwrap();
        let low = effective_background(underlay, tint, 0.2);
        let high = effective_background(underlay, tint, 0.8);
        assert!(high.r < low.r && low.r < underlay.r);
        assert_eq!(effective_background(underlay, tint, 1.0), tint);
    }

    #[test]
    fn automatic_contrast_reaches_four_point_five_and_respects_switch() {
        let low = [130, 130, 130];
        let background = [140, 140, 140];
        let fixed = ensure_automatic_contrast(low, background, true, 4.5);
        assert!(contrast_ratio(fixed, background) >= 4.5);
        assert_eq!(ensure_automatic_contrast(low, background, false, 4.5), low);
        let already = [250, 250, 250];
        assert_eq!(
            ensure_automatic_contrast(already, [0, 0, 0], true, 4.5),
            already
        );
    }
}
