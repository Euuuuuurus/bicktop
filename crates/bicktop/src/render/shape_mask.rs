use super::*;

/// Applies one window-level rounded mask after the complete UI has rendered.
/// Doing this on the final premultiplied frame prevents the rail or an
/// animation layer from painting back into a transparent anti-aliased corner.
pub(super) fn apply_window_shape_mask(pixels: &mut [u8], model: &RenderModel<'_>) {
    if model.settings.run_mode != bicktop_core::RunMode::Start {
        return;
    }
    let radius_dip = match model.settings.background_effect {
        BackgroundEffect::Liquid => bicktop_core::DEFAULT_LIQUID_GLASS_RADIUS_DIP,
        BackgroundEffect::Custom | BackgroundEffect::Acrylic if model.settings.start_fullscreen => {
            0.0
        }
        BackgroundEffect::Custom | BackgroundEffect::Acrylic => model.settings.panel_radius_dip,
    };
    let expected = model.width as usize * model.height as usize * 4;
    if pixels.len() != expected || radius_dip <= 0.0 {
        return;
    }
    let width = model.width as f32;
    let height = model.height as f32;
    let radius = (radius_dip * model.scale).clamp(0.0, width.min(height) * 0.5);
    let half_x = width * 0.5;
    let half_y = height * 0.5;
    for y in 0..model.height {
        for x in 0..model.width {
            let px = x as f32 + 0.5 - half_x;
            let py = y as f32 + 0.5 - half_y;
            let qx = px.abs() - (half_x - radius);
            let qy = py.abs() - (half_y - radius);
            let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let coverage = (0.5 - distance).clamp(0.0, 1.0);
            if coverage >= 0.9999 {
                continue;
            }
            let index = (y as usize * model.width as usize + x as usize) * 4;
            for channel in &mut pixels[index..index + 4] {
                *channel = (f32::from(*channel) * coverage).round() as u8;
            }
        }
    }
}
