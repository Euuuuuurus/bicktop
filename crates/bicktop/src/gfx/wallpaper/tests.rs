use super::*;
use bicktop_core::{DEFAULT_TINT_COLOR, parse_hex_color};

#[test]
fn transcoded_wallpaper_fallback_finds_windows_themes_file() {
    let base = std::env::temp_dir().join(format!("bicktop-transcoded-test-{}", std::process::id()));
    let themes = base.join("Microsoft").join("Windows").join("Themes");
    let _ = std::fs::remove_dir_all(&base);
    assert!(transcoded_wallpaper_fallback_in(&base).is_none());
    std::fs::create_dir_all(&themes).expect("create themes dir");
    let fallback = themes.join("TranscodedWallpaper");
    std::fs::write(&fallback, b"fake-jpeg").expect("write fallback");
    assert_eq!(transcoded_wallpaper_fallback_in(&base), Some(fallback));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn synthetic_desktop_is_opaque_deterministic_and_has_sharp_edges() {
    let first = synthetic_desktop(7, 160, 90);
    let second = synthetic_desktop(7, 160, 90);
    assert_eq!(first.pixels, second.pixels);
    assert!(
        first
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255)
    );
    let unique: std::collections::HashSet<_> = first
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    assert!(unique.len() > 8);
}

#[test]
fn crop_panel_uses_desktop_coordinates_for_continuity() {
    let desktop = synthetic_desktop(3, 200, 100);
    let full = crop_panel(&desktop, PixelRect::new(0.0, 0.0, 200.0, 100.0), 200, 100);
    let left = crop_panel(&desktop, PixelRect::new(0.0, 0.0, 100.0, 100.0), 100, 100);
    let right = crop_panel(&desktop, PixelRect::new(100.0, 0.0, 100.0, 100.0), 100, 100);
    for y in 0..100 {
        assert_eq!(&full[y * 800..y * 800 + 400], &left[y * 400..y * 400 + 400]);
        assert_eq!(
            &full[y * 800 + 400..y * 800 + 800],
            &right[y * 400..y * 400 + 400]
        );
    }
}

#[test]
fn cropped_viewport_uses_same_coordinate_wallpaper_pixels() {
    let desktop = synthetic_desktop(0x5044_4C33, 240, 160).downsample(2);
    let origin_x = 13;
    let origin_y = 9;
    let crop = desktop.cropped_viewport_bgra(origin_x, origin_y, 20, 12);
    for y in 0..12 {
        for x in 0..20 {
            let source =
                (((origin_y + y) as u32 * desktop.width + (origin_x + x) as u32) * 4) as usize;
            let target = (y as usize * 20 + x as usize) * 4;
            assert_eq!(
                &crop[target..target + 4],
                &desktop.pixels[source..source + 4]
            );
            assert_eq!(crop[target + 3], 255);
        }
    }
    assert!(
        crop.as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel != &[166, 111, 238, 255])
    );
}

#[test]
fn tint_follows_core_rules() {
    let mut pixels = vec![240, 240, 240, 255];
    let tint = parse_hex_color(DEFAULT_TINT_COLOR).unwrap();
    apply_tint_and_noise(&mut pixels, 1, 1, tint, 1.0, 0.0, 1);
    assert_eq!(pixels, vec![tint.b, tint.g, tint.r, 255]);
}

#[test]
fn liquid_glass_uses_eight_dip_blur_without_global_saturation() {
    assert_eq!(
        effect_render_parameters(BackgroundEffect::Liquid, 8.0),
        (8.0, 1, 1.0)
    );
}

#[test]
fn scenic_synthetic_desktop_is_soft_and_keeps_smooth_adjacent_pixels() {
    let scenic = synthetic_scenic_desktop(128, 80);
    let reference = synthetic_scenic_desktop(128, 80);
    assert_eq!(scenic.pixels, reference.pixels);
    let mut maximum_step = 0_u8;
    for y in 0..scenic.height {
        for x in 1..scenic.width {
            let left = ((y * scenic.width + x - 1) * 4) as usize;
            let right = ((y * scenic.width + x) * 4) as usize;
            for channel in 0..3 {
                maximum_step = maximum_step
                    .max(scenic.pixels[left + channel].abs_diff(scenic.pixels[right + channel]));
            }
        }
    }
    assert!(maximum_step <= 6, "scenic adjacent step was {maximum_step}");
    let unique: std::collections::HashSet<_> = scenic
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    assert!(
        unique.len() > 200,
        "scenic gradient has only {} colors",
        unique.len()
    );
}

#[test]
fn colorref_is_converted_from_bgr_to_rgb() {
    assert_eq!(
        colorref_to_rgb(COLORREF(0x0000_1122)),
        RgbColor::new(34, 17, 0)
    );
}

#[test]
fn average_background_and_auto_contrast_are_stable() {
    let pixels = vec![20, 40, 60, 255, 40, 60, 80, 255];
    assert_eq!(average_background(&pixels), [70, 50, 30]);
    assert_eq!(
        readable_foreground([70, 50, 30], false),
        AUTO_CONTRAST_FOREGROUND
    );
}

fn local_variance(pixels: &[u8], width: u32, height: u32) -> f32 {
    let mut total = 0.0_f64;
    let mut blocks = 0_u64;
    for y in (0..height).step_by(8) {
        for x in (0..width).step_by(8) {
            let mut values = Vec::new();
            for by in y..(y + 8).min(height) {
                for bx in x..(x + 8).min(width) {
                    let index = (by as usize * width as usize + bx as usize) * 4;
                    values.push(
                        0.0722 * f64::from(pixels[index])
                            + 0.7152 * f64::from(pixels[index + 1])
                            + 0.2126 * f64::from(pixels[index + 2]),
                    );
                }
            }
            let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
            let variance = values
                .iter()
                .map(|value| (value - mean).powi(2))
                .sum::<f64>()
                / values.len().max(1) as f64;
            total += variance;
            blocks += 1;
        }
    }
    (total / blocks.max(1) as f64) as f32
}

fn mean_luma(pixels: &[u8]) -> f32 {
    let count = pixels.len() / 4;
    if count == 0 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for pixel in pixels.as_chunks::<4>().0 {
        sum += 0.0722 * f64::from(pixel[0])
            + 0.7152 * f64::from(pixel[1])
            + 0.2126 * f64::from(pixel[2]);
    }
    (sum / count as f64) as f32
}

fn chroma_spread(pixels: &[u8]) -> f32 {
    let count = pixels.len() / 4;
    if count == 0 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for pixel in pixels.as_chunks::<4>().0 {
        let max = pixel[0].max(pixel[1]).max(pixel[2]) as f64;
        let min = pixel[0].min(pixel[1]).min(pixel[2]) as f64;
        sum += max - min;
    }
    (sum / count as f64) as f32
}

fn panel_spec(sigma: f32, tint: RgbColor, tint_opacity: f32, seed: u64) -> WallpaperPanelSpec {
    WallpaperPanelSpec {
        sigma,
        pixel_scale: 1.0,
        tint,
        tint_opacity,
        seed,
        radius: 8.0,
        refraction_strength: 1.0,
    }
}

#[test]
fn direct2d_blur_reduces_local_variance_and_stays_within_slider_budget() {
    let _com = crate::gfx::ComGuard::new();
    let runtime = WallpaperRuntime::new().expect("Direct2D wallpaper runtime");
    let decoded = synthetic_desktop(11, 320, 180);
    let settings = Settings {
        background_effect: bicktop_core::BackgroundEffect::Acrylic,
        ..Settings::default()
    };
    let panel = PixelRect::new(0.0, 0.0, 320.0, 180.0);
    let sharp = runtime
        .render_panel(
            &decoded,
            &settings,
            panel,
            panel_spec(1.0, settings.tint_color, 0.0, 7),
        )
        .expect("sharp wallpaper");
    let blurred = runtime
        .render_panel(
            &decoded,
            &settings,
            panel,
            panel_spec(24.0, settings.tint_color, 0.0, 7),
        )
        .expect("blurred wallpaper");
    assert!(
        local_variance(&blurred, 320, 180) < local_variance(&sharp, 320, 180) * 0.85,
        "larger sigma must lower local variance"
    );

    let start = std::time::Instant::now();
    for _ in 0..4 {
        runtime
            .render_panel(
                &decoded,
                &settings,
                panel,
                panel_spec(20.0, settings.tint_color, settings.tint_opacity, 7),
            )
            .expect("slider benchmark frame");
    }
    let average_ms = start.elapsed().as_secs_f64() * 1000.0 / 4.0;
    assert!(
        average_ms <= 30.0,
        "wallpaper recompute took {average_ms:.2} ms, budget is 30 ms"
    );
}

#[test]
fn direct2d_p4_6_1080p_liquid_glass_recompute_stays_within_budget() {
    let _com = crate::gfx::ComGuard::new();
    let runtime = WallpaperRuntime::new().expect("Direct2D wallpaper runtime");
    let decoded = synthetic_desktop(31, 960, 540);
    let settings = Settings {
        background_effect: bicktop_core::BackgroundEffect::Liquid,
        ..Settings::default()
    };
    let panel = PixelRect::new(0.0, 0.0, 960.0, 540.0);
    let spec = WallpaperPanelSpec {
        sigma: settings.blur_sigma,
        pixel_scale: 0.5,
        tint: settings.tint_color,
        tint_opacity: settings.tint_opacity,
        seed: 44,
        radius: 8.0,
        refraction_strength: 1.0,
    };
    for _ in 0..2 {
        runtime
            .render_panel(&decoded, &settings, panel, spec)
            .expect("warmup liquid glass frame");
    }
    let samples = 20;
    let mut timings = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = std::time::Instant::now();
        runtime
            .render_panel(&decoded, &settings, panel, spec)
            .expect("benchmark liquid glass frame");
        timings.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    let p95_ms = timings[(samples * 95).div_ceil(100) - 1];
    println!("p4.6 1080p liquid-glass recompute: {p95_ms:.2} ms p95 (20 samples)");
    if !cfg!(debug_assertions) {
        assert!(
            p95_ms <= 16.0,
            "1080p liquid-glass recompute p95 took {p95_ms:.2} ms, budget is 16 ms"
        );
    }
}

#[test]
fn direct2d_tint_opacity_moves_pixels_to_tint_color() {
    let _com = crate::gfx::ComGuard::new();
    let runtime = WallpaperRuntime::new().expect("Direct2D wallpaper runtime");
    let decoded = synthetic_desktop(5, 160, 90);
    let settings = Settings {
        wallpaper_brightness: 0.0,
        wallpaper_saturation: 1.0,
        noise: 0.0,
        ..Settings::default()
    };
    let tint = RgbColor::new(18, 42, 66);
    let panel = PixelRect::new(0.0, 0.0, 160.0, 90.0);
    let untinted = runtime
        .render_panel(&decoded, &settings, panel, panel_spec(0.0, tint, 0.0, 3))
        .expect("untinted wallpaper");
    let tinted = runtime
        .render_panel(&decoded, &settings, panel, panel_spec(0.0, tint, 1.0, 3))
        .expect("fully tinted wallpaper");
    let mean = average_background(&tinted);
    assert!((i16::from(mean[0]) - 18).abs() <= 1);
    assert!((i16::from(mean[1]) - 42).abs() <= 1);
    assert!((i16::from(mean[2]) - 66).abs() <= 1);
    assert_ne!(
        average_background(&untinted),
        tint.channels(),
        "zero tint opacity must preserve the wallpaper"
    );
}

#[test]
fn direct2d_brightness_saturation_and_noise_change_expected_statistics() {
    let _com = crate::gfx::ComGuard::new();
    let runtime = WallpaperRuntime::new().expect("Direct2D wallpaper runtime");
    let decoded = synthetic_desktop(13, 160, 90);
    let panel = PixelRect::new(0.0, 0.0, 160.0, 90.0);
    let dark = Settings {
        background_effect: bicktop_core::BackgroundEffect::Acrylic,
        wallpaper_brightness: -0.3,
        wallpaper_saturation: 1.0,
        tint_opacity: 0.0,
        noise: 0.0,
        ..Settings::default()
    };
    let mut bright = dark.clone();
    bright.wallpaper_brightness = 0.3;
    let dark_pixels = runtime
        .render_panel(
            &decoded,
            &dark,
            panel,
            panel_spec(0.0, dark.tint_color, 0.0, 2),
        )
        .expect("dark wallpaper");
    let bright_pixels = runtime
        .render_panel(
            &decoded,
            &bright,
            panel,
            panel_spec(0.0, bright.tint_color, 0.0, 2),
        )
        .expect("bright wallpaper");
    let dark_luma = mean_luma(&dark_pixels);
    let bright_luma = mean_luma(&bright_pixels);
    assert!(
        bright_luma > dark_luma,
        "brightness did not increase luma: dark={dark_luma}, bright={bright_luma}"
    );

    let gray = Settings {
        wallpaper_brightness: 0.0,
        wallpaper_saturation: 0.0,
        ..dark.clone()
    };
    let mut vivid = gray.clone();
    vivid.wallpaper_saturation = 2.0;
    let gray_pixels = runtime
        .render_panel(
            &decoded,
            &gray,
            panel,
            panel_spec(0.0, gray.tint_color, 0.0, 2),
        )
        .expect("gray wallpaper");
    let vivid_pixels = runtime
        .render_panel(
            &decoded,
            &vivid,
            panel,
            panel_spec(0.0, vivid.tint_color, 0.0, 2),
        )
        .expect("vivid wallpaper");
    assert!(chroma_spread(&vivid_pixels) > chroma_spread(&gray_pixels) + 4.0);

    let noisy = Settings {
        noise: 0.08,
        ..gray.clone()
    };
    let clean_pixels = runtime
        .render_panel(
            &decoded,
            &gray,
            panel,
            panel_spec(0.0, gray.tint_color, 0.0, 2),
        )
        .expect("clean wallpaper");
    let noisy_pixels = runtime
        .render_panel(
            &decoded,
            &noisy,
            panel,
            panel_spec(0.0, noisy.tint_color, 0.0, 2),
        )
        .expect("noisy wallpaper");
    assert!(
        local_variance(&noisy_pixels, 160, 90) > local_variance(&clean_pixels, 160, 90),
        "noise must increase local variance"
    );
}

#[test]
fn direct2d_full_panel_recompute_meets_slider_budget() {
    let _com = crate::gfx::ComGuard::new();
    let runtime = WallpaperRuntime::new().expect("Direct2D wallpaper runtime");
    let decoded = synthetic_desktop(17, 640, 400);
    let settings = Settings::default();
    let panel = PixelRect::new(0.0, 0.0, 350.0, 400.0);
    runtime
        .render_panel(
            &decoded,
            &settings,
            panel,
            panel_spec(
                settings.blur_sigma,
                settings.tint_color,
                settings.tint_opacity,
                9,
            ),
        )
        .expect("warmup wallpaper");
    let start = std::time::Instant::now();
    for _ in 0..3 {
        runtime
            .render_panel(
                &decoded,
                &settings,
                panel,
                panel_spec(
                    settings.blur_sigma,
                    settings.tint_color,
                    settings.tint_opacity,
                    9,
                ),
            )
            .expect("full panel wallpaper");
    }
    let average_ms = start.elapsed().as_secs_f64() * 1000.0 / 3.0;
    assert!(
        average_ms <= 30.0,
        "full panel recompute took {average_ms:.2} ms, budget is 30 ms"
    );
}

#[test]
fn background_selector_maps_solid_and_manual_image_sources() {
    let size = PixelSize::new(800.0, 600.0);
    let solid = Settings {
        background_source: bicktop_core::BackgroundSource::Solid,
        background_solid_color: parse_hex_color("#123456").unwrap(),
        background_fit: bicktop_core::BackgroundFit::Tile,
        ..Settings::default()
    };
    let solid_source = wallpaper_source_for_settings(&solid, size);
    match solid_source {
        WallpaperSource::Desktop {
            path,
            position,
            background,
            ..
        } => {
            assert!(path.is_none());
            assert_eq!(position, WallpaperPosition::Tile);
            assert_eq!(background, RgbColor::new(0x12, 0x34, 0x56));
        }
        WallpaperSource::Synthetic { .. } => panic!("solid selector produced synthetic source"),
    }

    let unique = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let image_path = std::env::temp_dir().join(format!(
        "bicktop-background-source-{}-{unique}.png",
        std::process::id()
    ));
    std::fs::write(&image_path, b"fixture").expect("write fixture image");
    let image = Settings {
        background_source: bicktop_core::BackgroundSource::Image,
        background_image_path: image_path.to_string_lossy().into_owned(),
        background_fit: bicktop_core::BackgroundFit::Fit,
        ..Settings::default()
    };
    match wallpaper_source_for_settings(&image, size) {
        WallpaperSource::Desktop {
            path,
            position,
            file_len,
            ..
        } => {
            assert_eq!(path.as_deref(), Some(image_path.as_path()));
            assert_eq!(position, WallpaperPosition::Fit);
            assert_eq!(file_len, Some(7));
        }
        WallpaperSource::Synthetic { .. } => panic!("image selector produced synthetic source"),
    }
    let _ = std::fs::remove_file(image_path);
}

#[test]
fn background_source_config_changes_with_each_manual_field() {
    let base = Settings::default();
    let config = WallpaperSourceConfig::from(&base);
    let mut changed = base.clone();
    changed.background_source = bicktop_core::BackgroundSource::Image;
    assert_ne!(config, WallpaperSourceConfig::from(&changed));
    changed.background_source = bicktop_core::BackgroundSource::Image;
    changed.background_image_path = "C:/image.png".to_owned();
    assert_ne!(config, WallpaperSourceConfig::from(&changed));
}
