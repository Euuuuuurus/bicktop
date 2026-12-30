//! Optical Liquid Glass tile surface renderer.
//!
//! Renders individual tiles as crystal droplets with:
//! - Soft outer drop shadow
//! - Translucent tinted crystal body
//! - Cached per-size SDF Fresnel + dual-angle glare + prismatic RGB rim bitmap
//! - Win10 Fluent Reveal spotlight + proximity border overlay

use super::liquid_surface::{generate_glass_rim_bgra, quantize_glass_key};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TileGlassParams {
    pub enabled: bool,
    pub refraction: f32,
    pub dispersion: f32,
    pub bevel_dip: f32,
    pub glare_intensity: f32,
    pub tint_opacity: f32,
    pub tint_rgb: [u8; 3],
    pub gpu_backed: bool,
    pub tension_dragging: bool,
}

impl<'a> Painter<'a> {
    pub(super) fn draw_liquid_glass_tile_surface(
        &self,
        visual: CanvasTileVisual<'_>,
        base: D2D1_COLOR_F,
        corner_radius: f32,
        outline: D2D1_COLOR_F,
        outline_width: f32,
        transform_scale: f32,
    ) -> Result<(), String> {
        let bounds = visual.bounds;
        let w = (bounds.right - bounds.left).round().max(1.0) as u32;
        let h = (bounds.bottom - bounds.top).round().max(1.0) as u32;
        let glass = visual.tile_glass;

        // When GPU Liquid Glass tension/fusion drag is active, the HLSL shader
        // owns 100% of the deforming glass body, outer shadow, and white border.
        // Skip all static rectangular D2D layers so only icon & label float on top.
        if glass.tension_dragging {
            return Ok(());
        }

        // For stationary GPU Liquid Glass tiles, the shader already renders the
        // outer shadow, translucent tint, Fresnel glare, and crisp white rim
        // directly from the SDF contour; keep only hover lighting and selection ring.
        if glass.gpu_backed {
            self.draw_tile_hover_lighting(visual, corner_radius, outline_width, transform_scale)?;
            if visual.focused || visual.selected {
                self.round_rect(
                    bounds,
                    corner_radius,
                    fade(TEXT_PRIMARY, 0.0),
                    outline,
                    outline_width,
                );
            }
            return Ok(());
        }

        // 1. Soft outer glass drop shadow so the tile floats above the backdrop.
        let shadow_y = self.px(2.5).max(1.5);
        let shadow_pad = self.px(1.0).max(0.5);
        let shadow_rect = rect(
            bounds.left - shadow_pad,
            bounds.top + shadow_y - shadow_pad,
            bounds.right + shadow_pad,
            bounds.bottom + shadow_y + shadow_pad,
        );
        self.round_rect(
            shadow_rect,
            corner_radius + shadow_pad * 0.5,
            fade(color(0, 0, 0), 0.20),
            fade(TEXT_PRIMARY, 0.0),
            0.0,
        );

        // 2. Translucent crystal body fill mixing tile accent and glass tint.
        let tint_color = color(glass.tint_rgb[0], glass.tint_rgb[1], glass.tint_rgb[2]);
        let hover_boost = if visual.hovered {
            visual.hover_progress.clamp(0.0, 1.0) * 0.08
        } else {
            0.0
        };
        let sel_boost = if visual.selected { 0.12 } else { 0.0 };
        let body_rgb = mix_color(base, tint_color, 0.42);
        let body_alpha =
            (glass.tint_opacity * visual.tile_opacity + hover_boost + sel_boost).clamp(0.03, 0.72);
        self.round_rect(
            bounds,
            corner_radius,
            fade(body_rgb, body_alpha),
            fade(TEXT_PRIMARY, 0.0),
            0.0,
        );

        // 3. Cached per-size SDF Fresnel + glare + chromatic prism rim bitmap.
        let bevel = (glass.bevel_dip * self.scale).clamp(4.0, (w.min(h) as f32 * 0.48).max(4.0));
        let key = quantize_glass_key(
            w,
            h,
            corner_radius,
            bevel,
            glass.dispersion,
            glass.glare_intensity,
            true,
        );
        let bmp = self
            .resources
            .get_or_create_glass_overlay(self.target, key, || {
                generate_glass_rim_bgra(
                    w,
                    h,
                    corner_radius,
                    bevel,
                    glass.dispersion,
                    glass.glare_intensity,
                    true,
                )
            })?;
        unsafe {
            self.target.DrawBitmap(
                &bmp,
                Some(&bounds),
                self.opacity.get().clamp(0.0, 1.0),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }

        // 4. Smooth Win10 Fluent Reveal spotlight + proximity border.
        self.draw_tile_hover_lighting(visual, corner_radius, outline_width, transform_scale)?;

        // 5. Crisp focus/selection ring when active.
        if visual.focused || visual.selected {
            self.round_rect(
                bounds,
                corner_radius,
                fade(TEXT_PRIMARY, 0.0),
                outline,
                outline_width,
            );
        }
        Ok(())
    }
}
