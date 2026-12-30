//! Drawing helpers for collapsible Liquid Glass panel & tile settings sections.

use bicktop_core::{
    GLASS_BEVEL_DIP_LIMITS, GLASS_BLUR_SIGMA_LIMITS, GLASS_DISPERSION_LIMITS,
    GLASS_GLARE_INTENSITY_LIMITS, GLASS_TINT_OPACITY_LIMITS, LIQUID_GLASS_RADIUS_LIMITS,
    REFRACTION_STRENGTH_LIMITS, SETTINGS_TINT_COLOR_PRESETS, Settings, TILE_CORNER_RADIUS_LIMITS,
    TILE_GLASS_BEVEL_DIP_LIMITS, TILE_GLASS_BLUR_SIGMA_LIMITS, TILE_GLASS_DISPERSION_LIMITS,
    TILE_GLASS_GLARE_INTENSITY_LIMITS, TILE_GLASS_REFRACTION_LIMITS,
    TILE_GLASS_TINT_OPACITY_LIMITS,
};

use super::pages::{draw_slider, draw_swatches, switch_ctrl};
use super::widgets::draw_collapsible_header;
use super::{ColorPickerTarget, Drawing, SettingsControlId, SettingsLayout, TextRenderer};
use crate::ui::settings_window::layout::SettingsSectionId;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_section_header(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    section: SettingsSectionId,
    collapsed_sections: u32,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    accent_rgb: [u8; 3],
) -> bool {
    let id = SettingsControlId::SectionToggle(section);
    let expanded = (collapsed_sections & section.bit()) == 0;
    if let Some(rect) = layout.control(id) {
        draw_collapsible_header(
            draw,
            text,
            rect,
            section.title(),
            expanded,
            hovered == Some(id),
            pressed == Some(id),
            accent_rgb,
        );
    }
    expanded
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_liquid_theme_sections(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    collapsed_sections: u32,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    if draw_section_header(
        draw,
        text,
        layout,
        SettingsSectionId::LiquidPanelOptics,
        collapsed_sections,
        hovered,
        pressed,
        accent_rgb,
    ) {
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
            SettingsControlId::RefractionSlider,
            settings.refraction_strength,
            REFRACTION_STRENGTH_LIMITS,
            &format!("{:.2}", settings.refraction_strength),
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
    draw_tile_glass_section(
        draw,
        text,
        layout,
        settings,
        accent_rgb,
        collapsed_sections,
        true,
        hovered,
        pressed,
        editing,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_tile_glass_section(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    collapsed_sections: u32,
    draw_corner: bool,
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    if !draw_section_header(
        draw,
        text,
        layout,
        SettingsSectionId::LiquidTileOptics,
        collapsed_sections,
        hovered,
        pressed,
        accent_rgb,
    ) {
        return;
    }
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::TileLiquidGlassSwitch,
        settings.tile_liquid_glass,
        hovered,
        pressed,
        accent_rgb,
    );
    if !settings.tile_liquid_glass {
        return;
    }
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::TileGlassTensionSwitch,
        settings.tile_glass_tension,
        hovered,
        pressed,
        accent_rgb,
    );
    if draw_corner {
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
    }
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassBevelSlider,
        settings.tile_glass_bevel_dip,
        TILE_GLASS_BEVEL_DIP_LIMITS,
        &format!("{} px", settings.tile_glass_bevel_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassRefractionSlider,
        settings.tile_glass_refraction,
        TILE_GLASS_REFRACTION_LIMITS,
        &format!("{:.2}", settings.tile_glass_refraction),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassDispersionSlider,
        settings.tile_glass_dispersion,
        TILE_GLASS_DISPERSION_LIMITS,
        &format!("{:.2}", settings.tile_glass_dispersion),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassBlurSlider,
        settings.tile_glass_blur_sigma,
        TILE_GLASS_BLUR_SIGMA_LIMITS,
        &format!("{} px", settings.tile_glass_blur_sigma.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassGlareSlider,
        settings.tile_glass_glare_intensity,
        TILE_GLASS_GLARE_INTENSITY_LIMITS,
        &format!("{:.2}", settings.tile_glass_glare_intensity),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::TileGlassTintOpacitySlider,
        settings.tile_glass_tint_opacity,
        TILE_GLASS_TINT_OPACITY_LIMITS,
        &format!(
            "{}%",
            (settings.tile_glass_tint_opacity * 100.0).round() as i32
        ),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
}
