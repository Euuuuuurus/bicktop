use crate::settings::RgbColor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HsvColor {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

#[must_use]
pub fn rgb_to_hsv(color: RgbColor) -> HsvColor {
    let r = f32::from(color.r) / 255.0;
    let g = f32::from(color.g) / 255.0;
    let b = f32::from(color.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta <= f32::EPSILON {
        0.0
    } else if (max - r).abs() <= f32::EPSILON {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= f32::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    HsvColor {
        h: h.rem_euclid(360.0),
        s: if max <= f32::EPSILON {
            0.0
        } else {
            delta / max
        },
        v: max,
    }
}

#[must_use]
pub fn hsv_to_rgb(hsv: HsvColor) -> RgbColor {
    let h = hsv.h.rem_euclid(360.0);
    let s = hsv.s.clamp(0.0, 1.0);
    let v = hsv.v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0).floor() as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    RgbColor::new(
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Adds a custom color to the most-recent list, keeping at most eight unique
/// entries with the newest first.
pub fn push_recent_custom_color(colors: &mut Vec<RgbColor>, color: RgbColor) {
    colors.retain(|existing| *existing != color);
    colors.insert(0, color);
    colors.truncate(8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_hsv_round_trips_primary_and_mixed_colors() {
        for color in [
            RgbColor::new(255, 0, 0),
            RgbColor::new(0, 255, 0),
            RgbColor::new(0, 0, 255),
            RgbColor::new(12, 134, 245),
            RgbColor::new(128, 64, 32),
        ] {
            let round_trip = hsv_to_rgb(rgb_to_hsv(color));
            assert!((i16::from(round_trip.r) - i16::from(color.r)).abs() <= 1);
            assert!((i16::from(round_trip.g) - i16::from(color.g)).abs() <= 1);
            assert!((i16::from(round_trip.b) - i16::from(color.b)).abs() <= 1);
        }
    }

    #[test]
    fn hue_zero_is_red_and_sv_endpoints_are_black_white() {
        assert_eq!(
            hsv_to_rgb(HsvColor {
                h: 0.0,
                s: 1.0,
                v: 1.0
            }),
            RgbColor::new(255, 0, 0)
        );
        assert_eq!(
            hsv_to_rgb(HsvColor {
                h: 220.0,
                s: 0.0,
                v: 1.0
            }),
            RgbColor::new(255, 255, 255)
        );
        assert_eq!(
            hsv_to_rgb(HsvColor {
                h: 220.0,
                s: 1.0,
                v: 0.0
            }),
            RgbColor::new(0, 0, 0)
        );
    }

    #[test]
    fn recent_colors_are_unique_newest_first_and_capped_at_eight() {
        let mut colors = Vec::new();
        for value in 0..10_u8 {
            push_recent_custom_color(&mut colors, RgbColor::new(value, 0, 0));
        }
        assert_eq!(colors.len(), 8);
        assert_eq!(colors[0], RgbColor::new(9, 0, 0));
        push_recent_custom_color(&mut colors, RgbColor::new(3, 0, 0));
        assert_eq!(colors.len(), 8);
        assert_eq!(colors[0], RgbColor::new(3, 0, 0));
        assert_eq!(colors.iter().filter(|color| color.r == 3).count(), 1);
    }
}
