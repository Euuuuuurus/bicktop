use super::*;

/// Computes the window rounded-corner radius in device pixels for Start mode.
/// Shared by the CPU WIC mask and the GPU Direct2D geometric mask layer.
#[must_use]
pub(crate) fn window_corner_radius_px(model: &RenderModel<'_>) -> f32 {
    if model.settings.run_mode != bicktop_core::RunMode::Start {
        return 0.0;
    }
    let radius_dip = match model.settings.background_effect {
        BackgroundEffect::Liquid => bicktop_core::DEFAULT_LIQUID_GLASS_RADIUS_DIP,
        BackgroundEffect::Custom | BackgroundEffect::Acrylic if model.settings.start_fullscreen => {
            0.0
        }
        BackgroundEffect::Custom | BackgroundEffect::Acrylic => model.settings.panel_radius_dip,
    };
    radius_dip.max(0.0) * model.scale
}

/// Applies one window-level rounded mask after the complete UI has rendered.
/// Doing this on the final premultiplied frame prevents the rail or an
/// animation layer from painting back into a transparent anti-aliased corner.
/// Only pixels inside the four `radius × radius` corner squares can ever have
/// coverage below 1.0, so interior pixels are skipped completely.
pub(super) fn apply_window_shape_mask(pixels: &mut [u8], model: &RenderModel<'_>) {
    let radius_px = window_corner_radius_px(model);
    if radius_px <= 0.0 {
        return;
    }
    apply_rounded_corner_mask(pixels, model.width, model.height, radius_px);
}

fn apply_rounded_corner_mask(pixels: &mut [u8], width: u32, height: u32, radius_px: f32) {
    let expected = width as usize * height as usize * 4;
    if pixels.len() != expected || radius_px <= 0.0 || width == 0 || height == 0 {
        return;
    }
    let width_f = width as f32;
    let height_f = height as f32;
    let radius = radius_px.clamp(0.0, width_f.min(height_f) * 0.5);
    let half_x = width_f * 0.5;
    let half_y = height_f * 0.5;
    let corner = (radius.ceil() as u32).saturating_add(1);
    let left_end = corner.min(width);
    let right_start = width.saturating_sub(corner).max(left_end);
    let top_end = corner.min(height);
    let bottom_start = height.saturating_sub(corner).max(top_end);
    for y in (0..top_end).chain(bottom_start..height) {
        let py = y as f32 + 0.5 - half_y;
        let qy = py.abs() - (half_y - radius);
        let row_offset = y as usize * width as usize;
        for x in (0..left_end).chain(right_start..width) {
            let px = x as f32 + 0.5 - half_x;
            let qx = px.abs() - (half_x - radius);
            let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let coverage = (0.5 - distance).clamp(0.0, 1.0);
            if coverage >= 0.9999 {
                continue;
            }
            let index = (row_offset + x as usize) * 4;
            for channel in &mut pixels[index..index + 4] {
                *channel = (f32::from(*channel) * coverage).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply_full_frame_reference(pixels: &mut [u8], width: u32, height: u32, radius_px: f32) {
        let width_f = width as f32;
        let height_f = height as f32;
        let radius = radius_px.clamp(0.0, width_f.min(height_f) * 0.5);
        let half_x = width_f * 0.5;
        let half_y = height_f * 0.5;
        for y in 0..height {
            for x in 0..width {
                let px = x as f32 + 0.5 - half_x;
                let py = y as f32 + 0.5 - half_y;
                let qx = px.abs() - (half_x - radius);
                let qy = py.abs() - (half_y - radius);
                let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                let coverage = (0.5 - distance).clamp(0.0, 1.0);
                if coverage >= 0.9999 {
                    continue;
                }
                let index = (y as usize * width as usize + x as usize) * 4;
                for channel in &mut pixels[index..index + 4] {
                    *channel = (f32::from(*channel) * coverage).round() as u8;
                }
            }
        }
    }

    #[test]
    fn corner_fast_path_matches_full_frame_sdf() {
        for (width, height, radius_px) in [(256_u32, 192_u32, 22.5_f32), (16, 16, 12.0)] {
            let mut fast = vec![200_u8; width as usize * height as usize * 4];
            let mut reference = fast.clone();
            apply_rounded_corner_mask(&mut fast, width, height, radius_px);
            apply_full_frame_reference(&mut reference, width, height, radius_px);
            assert_eq!(
                fast, reference,
                "mismatch for {width}x{height} r={radius_px}"
            );
        }
    }
}
