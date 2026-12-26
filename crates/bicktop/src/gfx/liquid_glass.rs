//! CPU reference for the physical liquid-glass optics. The production path
//! uses the same constants in the Direct2D/D3D shader; this implementation is
//! also the deterministic fallback and acceptance-test oracle.

const RIM_WIDTH_FACTOR: f32 = 1.6;
const BASE_ETA: f32 = 1.0 / 1.52;
const RED_DISPERSION: f32 = 1.045;
const BLUE_DISPERSION: f32 = 0.955;
const REFRACTION_DISTANCE: f32 = 1.8;
const FRESNEL_BASE: f32 = 0.04;
const FRESNEL_GAIN: f32 = 0.96;
const FRESNEL_GLOW: f32 = 0.22;
const RIM_SATURATION: f32 = 1.15;
const RIM_CAUSTIC_GAIN: f32 = 1.06;
const EDGE_STROKE_DIP: f32 = 1.2;

pub(crate) fn apply_liquid_glass(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    radius: f32,
    refraction_strength: f32,
) {
    let sharp = pixels.to_vec();
    apply_liquid_glass_with_sharp(pixels, &sharp, width, height, radius, refraction_strength);
}

pub(crate) fn apply_liquid_glass_with_sharp(
    pixels: &mut [u8],
    sharp: &[u8],
    width: u32,
    height: u32,
    radius: f32,
    refraction_strength: f32,
) {
    apply_liquid_glass_with_sharp_and_tint(
        pixels,
        sharp,
        width,
        height,
        radius,
        refraction_strength,
        [0.0; 3],
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_liquid_glass_with_sharp_and_tint(
    pixels: &mut [u8],
    sharp: &[u8],
    width: u32,
    height: u32,
    radius: f32,
    refraction_strength: f32,
    tint_bgr: [f32; 3],
    tint_opacity: f32,
) {
    let expected = width as usize * height as usize * 4;
    if pixels.len() != expected || sharp.len() != expected || width < 2 || height < 2 {
        return;
    }
    let blurred = pixels.to_vec();
    let radius = radius.clamp(1.0, width.min(height) as f32 * 0.5);
    let strength = sanitize_strength(refraction_strength);
    let tint_opacity = if tint_opacity.is_finite() {
        tint_opacity.clamp(0.0, 0.6)
    } else {
        0.0
    };
    let tint_bgr = tint_bgr.map(|channel| {
        if channel.is_finite() {
            channel.clamp(0.0, 1.0) * 255.0
        } else {
            0.0
        }
    });
    let rim_width = liquid_rim_width(radius);
    let scale = radius / 16.0;
    for y in 0..height {
        for x in 0..width {
            process_pixel(
                pixels,
                &blurred,
                sharp,
                width,
                height,
                x,
                y,
                radius,
                rim_width,
                strength,
                scale,
                tint_bgr,
                tint_opacity,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_pixel(
    pixels: &mut [u8],
    blurred: &[u8],
    sharp: &[u8],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    radius: f32,
    rim_width: f32,
    strength: f32,
    scale: f32,
    tint_bgr: [f32; 3],
    tint_opacity: f32,
) {
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let distance = rounded_rect_sdf(px, py, width as f32, height as f32, radius);
    let coverage = (0.5 - distance).clamp(0.0, 1.0);
    let index = (y as usize * width as usize + x as usize) * 4;
    if coverage <= 0.0 {
        pixels[index..index + 4].fill(0);
        return;
    }
    let depth = (-distance).max(0.0);
    if depth >= rim_width {
        let alpha = pixels[index + 3];
        let factor = coverage * f32::from(alpha) / 255.0;
        for (channel, tint) in pixels[index..index + 3].iter_mut().zip(tint_bgr) {
            let tinted = f32::from(*channel).mul_add(1.0 - tint_opacity, tint * tint_opacity);
            *channel = (tinted * factor).round().clamp(0.0, 255.0) as u8;
        }
        pixels[index + 3] = (255.0 * factor).round() as u8;
        return;
    }

    let gradient = sdf_gradient(px, py, width as f32, height as f32, radius);
    let u = (1.0 - depth / rim_width).clamp(0.0, 1.0);
    let sin_t = u.powf(1.5);
    let cos_t = (1.0 - sin_t * sin_t).max(0.04).sqrt();
    let normal = Vec3::new(gradient.0 * sin_t, gradient.1 * sin_t, cos_t).normalized();
    let incidence = Vec3::new(0.0, 0.0, -1.0);
    let rim_mix = smoothstep(0.0, 0.35, u);

    let etas = [
        BASE_ETA * BLUE_DISPERSION,
        BASE_ETA,
        BASE_ETA * RED_DISPERSION,
    ];
    let mut sampled = [0.0_f32; 3];
    for (channel, eta) in etas.into_iter().enumerate() {
        let transmitted = refract(incidence, normal, eta);
        let distance = REFRACTION_DISTANCE * radius * strength;
        let factor = distance / (-transmitted.z).max(0.15);
        let sample_x = px + transmitted.x * factor;
        let sample_y = py + transmitted.y * factor;
        let blurred_value = sample_bilinear(blurred, width, height, px, py, channel);
        let sharp_value = sample_bilinear(sharp, width, height, sample_x, sample_y, channel);
        sampled[channel] = blurred_value + (sharp_value - blurred_value) * rim_mix;
    }

    if rim_mix > 0.0 {
        let luma = sampled[0] * 0.0722 + sampled[1] * 0.7152 + sampled[2] * 0.2126;
        for value in &mut sampled {
            let saturated = luma + (*value - luma) * RIM_SATURATION;
            *value = (saturated * RIM_CAUSTIC_GAIN)
                .clamp(0.0, 255.0)
                .mul_add(rim_mix, *value * (1.0 - rim_mix));
        }
    }

    let fresnel = FRESNEL_BASE + FRESNEL_GAIN * (1.0 - normal.z).clamp(0.0, 1.0).powi(4);
    let reflected = Vec3::new(
        2.0 * normal.z * normal.x,
        2.0 * normal.z * normal.y,
        2.0 * normal.z * normal.z - 1.0,
    );
    let light_one = Vec3::new(-0.65, -0.70, 0.30).normalized();
    let light_two = Vec3::new(0.60, 0.65, 0.45).normalized();
    let specular = 0.90 * reflected.dot(light_one).max(0.0).powf(24.0)
        + 0.28 * reflected.dot(light_two).max(0.0).powf(32.0);
    let edge_stroke = if depth <= EDGE_STROKE_DIP * scale {
        0.08 * (1.0 - depth / (EDGE_STROKE_DIP * scale).max(0.001))
    } else {
        0.0
    };
    let glow = (fresnel * FRESNEL_GLOW + specular + edge_stroke) * 255.0;
    for value in &mut sampled {
        *value = (*value + (255.0 - *value) * (glow / 255.0).min(1.0)).clamp(0.0, 255.0);
    }
    for (value, tint) in sampled.iter_mut().zip(tint_bgr) {
        *value = value.mul_add(1.0 - tint_opacity, tint * tint_opacity);
    }

    pixels[index] = (sampled[0] * coverage).round().clamp(0.0, 255.0) as u8;
    pixels[index + 1] = (sampled[1] * coverage).round().clamp(0.0, 255.0) as u8;
    pixels[index + 2] = (sampled[2] * coverage).round().clamp(0.0, 255.0) as u8;
    pixels[index + 3] = (coverage * 255.0).round().clamp(0.0, 255.0) as u8;
}

#[derive(Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn normalized(self) -> Self {
        let length = self.dot(self).sqrt().max(f32::EPSILON);
        Self::new(self.x / length, self.y / length, self.z / length)
    }
}

fn refract(incidence: Vec3, normal: Vec3, eta: f32) -> Vec3 {
    let cosine = normal.dot(incidence);
    let discriminant = 1.0 - eta * eta * (1.0 - cosine * cosine);
    let factor = eta * cosine + discriminant.max(0.0).sqrt();
    Vec3::new(
        eta * incidence.x - factor * normal.x,
        eta * incidence.y - factor * normal.y,
        eta * incidence.z - factor * normal.z,
    )
}

fn sanitize_strength(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.5, 1.5)
    } else {
        1.0
    }
}

#[inline]
fn liquid_rim_width(radius: f32) -> f32 {
    radius * RIM_WIDTH_FACTOR
}

fn smoothstep(edge_zero: f32, edge_one: f32, value: f32) -> f32 {
    let t = ((value - edge_zero) / (edge_one - edge_zero)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sdf_gradient(x: f32, y: f32, width: f32, height: f32, radius: f32) -> (f32, f32) {
    let step = 0.25;
    let gx = rounded_rect_sdf(x + step, y, width, height, radius)
        - rounded_rect_sdf(x - step, y, width, height, radius);
    let gy = rounded_rect_sdf(x, y + step, width, height, radius)
        - rounded_rect_sdf(x, y - step, width, height, radius);
    let length = gx.hypot(gy).max(1.0e-5);
    (gx / length, gy / length)
}

#[inline]
fn rounded_rect_sdf(x: f32, y: f32, width: f32, height: f32, radius: f32) -> f32 {
    let qx = (x - width * 0.5).abs() - (width * 0.5 - radius);
    let qy = (y - height * 0.5).abs() - (height * 0.5 - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

#[inline]
fn sample_bilinear(pixels: &[u8], width: u32, height: u32, x: f32, y: f32, channel: usize) -> f32 {
    let fx = (x - 0.5).clamp(0.0, width.saturating_sub(1) as f32);
    let fy = (y - 0.5).clamp(0.0, height.saturating_sub(1) as f32);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let sample = |sx: u32, sy: u32| {
        f32::from(pixels[(sy as usize * width as usize + sx as usize) * 4 + channel])
    };
    let top = sample(x0, y0) * (1.0 - tx) + sample(x1, y0) * tx;
    let bottom = sample(x0, y1) * (1.0 - tx) + sample(x1, y1) * tx;
    top * (1.0 - ty) + bottom * ty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        for y in 0..height {
            for x in 0..width {
                let bright = ((x / 8) + (y / 8)) % 2 == 0;
                let rgb = if bright {
                    [230, 88, 42]
                } else {
                    [30, 156, 224]
                };
                let index = (y as usize * width as usize + x as usize) * 4;
                pixels[index] = rgb[2];
                pixels[index + 1] = rgb[1];
                pixels[index + 2] = rgb[0];
                pixels[index + 3] = 255;
            }
        }
        pixels
    }

    fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let index = (y as usize * width as usize + x as usize) * 4;
        pixels[index..index + 4].try_into().unwrap()
    }

    #[test]
    fn corners_are_transparent_and_center_is_stable() {
        let (width, height) = (128, 96);
        let source = checker(width, height);
        let mut output = source.clone();
        apply_liquid_glass(&mut output, width, height, 16.0, 1.0);
        assert_eq!(pixel(&output, width, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&output, width, 64, 48), pixel(&source, width, 64, 48));
    }

    #[test]
    fn refraction_moves_edge_pixels_and_stays_stable_at_center() {
        let (width, height) = (384, 256);
        let source = checker(width, height);
        let mut output = source.clone();
        apply_liquid_glass(&mut output, width, height, 16.0, 1.0);
        assert_ne!(pixel(&output, width, 192, 1), pixel(&source, width, 192, 1));
        assert_eq!(
            pixel(&output, width, 192, 128),
            pixel(&source, width, 192, 128)
        );
        assert!(liquid_rim_width(16.0) > 25.5);
    }

    #[test]
    fn disabled_strength_changes_rim_only_deterministically() {
        let (width, height) = (96, 72);
        let source = checker(width, height);
        let mut first = source.clone();
        let mut second = source.clone();
        apply_liquid_glass(&mut first, width, height, 12.0, 0.5);
        apply_liquid_glass(&mut second, width, height, 12.0, 0.5);
        assert_eq!(first, second);
        assert_eq!(pixel(&first, width, 48, 36), pixel(&source, width, 48, 36));
    }

    #[test]
    fn tint_is_applied_once_to_premultiplied_output() {
        let (width, height) = (128, 96);
        let source = checker(width, height);
        let mut output = source.clone();
        apply_liquid_glass_with_sharp_and_tint(
            &mut output,
            &source,
            width,
            height,
            16.0,
            1.0,
            [24.0 / 255.0, 48.0 / 255.0, 96.0 / 255.0],
            0.18,
        );
        let center = pixel(&output, width, 64, 48);
        assert!(
            (190..=220).contains(&center[2]),
            "tinted red was {center:?}"
        );
        assert_eq!(center[3], 255);
        assert_eq!(pixel(&output, width, 0, 0), [0, 0, 0, 0]);
        let boundary = pixel(&output, width, 1, 1);
        assert!(boundary[3] < 255, "corner boundary must be antialiased");
        assert!(
            boundary[..3]
                .iter()
                .all(|channel| u16::from(*channel) <= u16::from(boundary[3])),
            "boundary RGB must not exceed premultiplied alpha: {boundary:?}"
        );
    }
}
