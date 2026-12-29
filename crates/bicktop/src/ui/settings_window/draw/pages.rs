use super::*;
use bicktop_core::{
    BACKGROUND_TRANSPARENCY_LIMITS, BLUR_SIGMA_LIMITS, BackgroundEffect, BackgroundFit,
    BackgroundSource, GLASS_BEVEL_DIP_LIMITS, GLASS_BLUR_SIGMA_LIMITS, GLASS_DISPERSION_LIMITS,
    GLASS_GLARE_INTENSITY_LIMITS, GLASS_TINT_OPACITY_LIMITS, GROUP_GAP_LIMITS, GROUP_UNITS_MAX,
    GROUP_UNITS_MIN, LIQUID_GLASS_RADIUS_LIMITS, PANEL_RADIUS_LIMITS, REFRACTION_STRENGTH_LIMITS,
    SETTINGS_BACKGROUND_COLOR_PRESETS, SETTINGS_THEME_COLOR_PRESETS, SETTINGS_TINT_COLOR_PRESETS,
    TILE_CORNER_RADIUS_LIMITS, TILE_GAP_LIMITS, TILE_OPACITY_LIMITS, TILE_SCALE_LIMITS, TileSize,
    WindowShadowLevel,
};

use super::pages_extra::{
    draw_about, draw_config_and_sync, draw_list, draw_mode_and_summon, draw_motion,
    draw_taskbar_host,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_controls(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing_slider: Option<(SettingsControlId, &str)>,
) {
    match layout.page {
        SettingsPage::ModeAndSummon => draw_mode_and_summon(
            draw,
            text,
            layout,
            settings,
            accent_rgb,
            hovered,
            pressed,
            editing_slider,
        ),
        SettingsPage::Theme => draw_theme(
            draw,
            text,
            layout,
            settings,
            accent_rgb,
            hovered,
            pressed,
            editing_slider,
        ),
        SettingsPage::TilesAndLayout => draw_tiles(
            draw,
            text,
            layout,
            settings,
            accent_rgb,
            hovered,
            pressed,
            editing_slider,
        ),
        SettingsPage::Motion => draw_motion(
            draw,
            text,
            layout,
            settings,
            accent_rgb,
            hovered,
            pressed,
            editing_slider,
        ),
        SettingsPage::ListView => {
            draw_list(draw, text, layout, settings, accent_rgb, hovered, pressed)
        }
        SettingsPage::ConfigAndSync => {
            draw_config_and_sync(draw, text, layout, settings, accent_rgb, hovered, pressed)
        }
        SettingsPage::TaskbarHost => {
            draw_taskbar_host(draw, text, layout, settings, accent_rgb, hovered, pressed)
        }
        SettingsPage::About => draw_about(draw, text, layout, accent_rgb, hovered, pressed),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_theme(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::FollowSystemSwitch,
        settings.follow_system_theme,
        hovered,
        pressed,
        accent_rgb,
    );
    draw_swatches(
        draw,
        text,
        layout,
        &SETTINGS_THEME_COLOR_PRESETS,
        settings.theme_color.channels(),
        SettingsControlId::Swatch,
        ColorPickerTarget::Theme,
        hovered,
        pressed,
        accent_rgb,
    );
    let desktop = settings.run_mode == bicktop_core::RunMode::Desktop;
    if !desktop {
        for effect in BackgroundEffect::ALL {
            choice(
                draw,
                text,
                layout,
                settings.background_effect == effect,
                SettingsControlId::BackgroundEffect(effect),
                effect.label(),
                hovered,
                pressed,
                accent_rgb,
            );
        }
    }
    let effect = if desktop {
        BackgroundEffect::Custom
    } else {
        settings.background_effect
    };
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::PanelRadiusSlider,
        settings.panel_radius_dip,
        PANEL_RADIUS_LIMITS,
        &format!("{} px", settings.panel_radius_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    match effect {
        BackgroundEffect::Custom => {
            for source in BackgroundSource::ALL {
                choice(
                    draw,
                    text,
                    layout,
                    settings.background_source == source,
                    SettingsControlId::BackgroundSource(source),
                    source.label(),
                    hovered,
                    pressed,
                    accent_rgb,
                );
            }
            if settings.background_source == BackgroundSource::Image {
                button_ctrl(
                    draw,
                    text,
                    layout,
                    SettingsControlId::ChooseBackgroundImage,
                    "选择图片...",
                    false,
                    hovered,
                    pressed,
                    accent_rgb,
                );
                for fit in BackgroundFit::ALL {
                    choice(
                        draw,
                        text,
                        layout,
                        settings.background_fit == fit,
                        SettingsControlId::BackgroundFit(fit),
                        fit.label(),
                        hovered,
                        pressed,
                        accent_rgb,
                    );
                }
            } else if settings.background_source == BackgroundSource::Solid {
                draw_swatches(
                    draw,
                    text,
                    layout,
                    &SETTINGS_BACKGROUND_COLOR_PRESETS,
                    settings.background_solid_color.channels(),
                    SettingsControlId::BackgroundSolidSwatch,
                    ColorPickerTarget::BackgroundSolid,
                    hovered,
                    pressed,
                    accent_rgb,
                );
            }
            if settings.background_source != BackgroundSource::Solid {
                let dim = (-settings.wallpaper_brightness).clamp(0.0, 1.0);
                draw_slider(
                    draw,
                    text,
                    layout,
                    SettingsControlId::BrightnessSlider,
                    dim,
                    (0.0, 1.0),
                    &format!("{}%", (dim * 100.0).round() as i32),
                    hovered,
                    pressed,
                    accent_rgb,
                    editing,
                );
            }
        }
        BackgroundEffect::Acrylic => {
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::TransparencySlider,
                settings.background_transparency,
                BACKGROUND_TRANSPARENCY_LIMITS,
                &format!(
                    "{}%",
                    (settings.background_transparency * 100.0).round() as i32
                ),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::BlurSlider,
                settings.blur_sigma,
                BLUR_SIGMA_LIMITS,
                &format!("{} px", settings.blur_sigma.round() as i32),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_swatches(
                draw,
                text,
                layout,
                &SETTINGS_TINT_COLOR_PRESETS,
                settings.tint_color.channels(),
                SettingsControlId::TintSwatch,
                ColorPickerTarget::Tint,
                hovered,
                pressed,
                accent_rgb,
            );
        }
        BackgroundEffect::Liquid => {
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::LiquidRadiusSlider,
                settings.liquid_glass_radius_dip,
                LIQUID_GLASS_RADIUS_LIMITS,
                &format!("{} px", settings.liquid_glass_radius_dip.round() as i32),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::RefractionSlider,
                settings.refraction_strength,
                REFRACTION_STRENGTH_LIMITS,
                &format!("{:.2}x", settings.refraction_strength),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::GlassDispersionSlider,
                settings.glass_dispersion,
                GLASS_DISPERSION_LIMITS,
                &format!("{:.2}", settings.glass_dispersion),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::GlassBevelSlider,
                settings.glass_bevel_dip,
                GLASS_BEVEL_DIP_LIMITS,
                &format!("{} px", settings.glass_bevel_dip.round() as i32),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::GlassBlurSlider,
                settings.glass_blur_sigma,
                GLASS_BLUR_SIGMA_LIMITS,
                &format!("{} px", settings.glass_blur_sigma.round() as i32),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::GlassGlareSlider,
                settings.glass_glare_intensity,
                GLASS_GLARE_INTENSITY_LIMITS,
                &format!("{:.2}", settings.glass_glare_intensity),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_slider(
                draw,
                text,
                layout,
                SettingsControlId::TintOpacitySlider,
                settings.glass_tint_opacity,
                GLASS_TINT_OPACITY_LIMITS,
                &format!("{}%", (settings.glass_tint_opacity * 100.0).round() as i32),
                hovered,
                pressed,
                accent_rgb,
                editing,
            );
            draw_swatches(
                draw,
                text,
                layout,
                &SETTINGS_TINT_COLOR_PRESETS,
                settings.glass_tint_color.channels(),
                SettingsControlId::TintSwatch,
                ColorPickerTarget::Tint,
                hovered,
                pressed,
                accent_rgb,
            );
        }
    }
    for level in WindowShadowLevel::ALL {
        choice(
            draw,
            text,
            layout,
            settings.window_shadow == level,
            SettingsControlId::WindowShadow(level),
            level.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tiles(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileScaleSlider,
        settings.tile_scale,
        TILE_SCALE_LIMITS,
        &format!("{:.2}x", settings.tile_scale),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::IconScaleSlider,
        settings.icon_scale,
        bicktop_core::ICON_SCALE_LIMITS,
        &format!("{}%", (settings.icon_scale * 100.0).round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGapSlider,
        settings.tile_gap_dip,
        TILE_GAP_LIMITS,
        &format!("{} px", settings.tile_gap_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::GroupUnitsSlider,
        f32::from(settings.group_units),
        (f32::from(GROUP_UNITS_MIN), f32::from(GROUP_UNITS_MAX)),
        &format!("{} 列", settings.group_units),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::GroupGapSlider,
        settings.group_gap_dip,
        GROUP_GAP_LIMITS,
        &format!("{} px", settings.group_gap_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::CornerSlider,
        settings.tile_corner_radius_dip,
        TILE_CORNER_RADIUS_LIMITS,
        &format!("{} px", settings.tile_corner_radius_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileOpacitySlider,
        settings.tile_opacity,
        TILE_OPACITY_LIMITS,
        &format!("{}%", (settings.tile_opacity * 100.0).round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::TileLiquidGlassSwitch,
        settings.tile_liquid_glass,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::ShowTileLabelsSwitch,
        settings.show_tile_labels,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::AutoContrastSwitch,
        settings.auto_contrast,
        hovered,
        pressed,
        accent_rgb,
    );
    for size in [
        TileSize::Small,
        TileSize::Medium,
        TileSize::Wide,
        TileSize::Large,
    ] {
        button_ctrl(
            draw,
            text,
            layout,
            SettingsControlId::DefaultTileSize(size),
            size.label(),
            settings.default_tile_size == size,
            hovered,
            pressed,
            accent_rgb,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_swatches(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    presets: &[[u8; 3]],
    current: [u8; 3],
    make_id: fn(usize) -> SettingsControlId,
    picker_target: ColorPickerTarget,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
) {
    for (index, rgb) in presets.iter().enumerate() {
        let id = make_id(index);
        if let Some(rect) = layout.control(id) {
            let selected = *rgb == current;
            draw.rounded(
                rect,
                3.0,
                rgba(*rgb, 1.0),
                Some(if selected {
                    white(0.96)
                } else if hovered == Some(id) {
                    white(0.55)
                } else {
                    white(SURFACE_STROKE_ALPHA)
                }),
            );
        }
    }
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::CustomColor(picker_target),
        "自定义颜色...",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
}

pub(super) fn switch_ctrl(
    draw: &Drawing<'_>,
    layout: &SettingsLayout,
    id: SettingsControlId,
    on: bool,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
) {
    if let Some(rect) = layout.control(id) {
        draw_switch(
            draw,
            rect,
            on,
            hovered == Some(id),
            pressed == Some(id),
            accent_rgb,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn button_ctrl(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    id: SettingsControlId,
    label: &str,
    selected: bool,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
) {
    if let Some(rect) = layout.control(id) {
        draw_button(
            draw,
            text,
            rect,
            label,
            selected,
            hovered == Some(id),
            pressed == Some(id),
            accent_rgb,
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn choice(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    selected: bool,
    id: SettingsControlId,
    label: &str,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
) {
    if let Some(rect) = layout.control(id) {
        draw_choice_row(
            draw,
            text,
            rect,
            label,
            selected,
            hovered == Some(id),
            pressed == Some(id),
            accent_rgb,
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_slider(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    id: SettingsControlId,
    value: f32,
    limits: (f32, f32),
    value_text: &str,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
    editing: Option<(SettingsControlId, &str)>,
) {
    let Some(rect) = layout.control(id) else {
        return;
    };
    let active = hovered == Some(id) || pressed == Some(id);
    if let Some((edit_id, buf)) = editing
        && edit_id == id
    {
        draw_slider_control(
            draw, text, layout, rect, id, value, limits.0, limits.1, "", true, accent_rgb,
        );
        if let Some(val_rect) = layout.slider_value(id) {
            draw.rounded(
                DipRect::new(
                    val_rect.x - 4.0,
                    val_rect.y + 6.0,
                    val_rect.width + 8.0,
                    28.0,
                ),
                3.0,
                white(0.10),
                Some(rgba(accent_rgb, 0.95)),
            );
            let display = format!("{buf}|");
            draw.text(
                text,
                &display,
                DipRect::new(val_rect.x, val_rect.y + 10.0, val_rect.width, 20.0),
                12.0,
                WEIGHT_SEMI_BOLD,
                white(0.98),
            );
        }
    } else {
        draw_slider_control(
            draw, text, layout, rect, id, value, limits.0, limits.1, value_text, active, accent_rgb,
        );
    }
}
