//! Liquid Glass Studio optical rim generator and foreground material overlays.
//!
//! Renders zero-cost cached GPU bitmaps encoding:
//! - Exact SDF squircle 3D surface normals (supports `radius = 0 px` sharp miters)
//! - Schlick Fresnel grazing reflectance
//! - Dual-opposing directional specular glare lobes (`-42°` and `+138°`)
//! - Chromatic prism rim tint (cool ice-cyan vs warm champagne-amber)
//! - 1.2 px outer micro-contrast edge so glass stays razor sharp over light UI

use super::cache::GlassOverlayKey;
use super::*;
use crate::presenter::liquid_lens::{rounded_rect_sdf, squircle_bezel_optics};

/// Generates a premultiplied BGRA optical rim overlay of size `(width, height)`.
/// Interior pixels beyond `bevel_px` remain strictly transparent (`[0, 0, 0, 0]`).
pub(super) fn generate_glass_rim_bgra(
    width: u32,
    height: u32,
    corner_radius_px: f32,
    bevel_px: f32,
    dispersion: f32,
    glare_intensity: f32,
    is_tile: bool,
) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let mut pixels = vec![0_u8; w * h * 4];
    let wf = w as f32;
    let hf = h as f32;
    let cx = wf * 0.5;
    let cy = hf * 0.5;
    let hx = cx;
    let hy = cy;
    let r = corner_radius_px.clamp(0.0, hx.min(hy));
    let bevel = bevel_px.clamp(3.0, 96.0).min((hx.min(hy) - 0.5).max(3.0));
    let band = (bevel + 2.0).ceil() as usize;
    let disp = dispersion.clamp(0.0, 10.0);
    let glare_k = glare_intensity.clamp(0.0, 3.0);
    let eps = 0.75_f32;
    // Primary top-left overhead light at -42° (normalized).
    let lx = -0.743_145_f32;
    let ly = -0.669_131_f32;
    let crest_scale = if is_tile { 0.88 } else { 0.78 };
    let contrast_alpha = if is_tile { 0.24 } else { 0.22 };

    for y in 0..h {
        let in_y_band = y < band || y + band >= h;
        let yf = y as f32 + 0.5;
        let row_offset = y * w * 4;
        for x in 0..w {
            if !in_y_band && x >= band && x + band < w {
                continue;
            }
            let xf = x as f32 + 0.5;
            let d = rounded_rect_sdf(xf, yf, cx, cy, hx, hy, r);
            if d >= 0.5 || -d >= bevel {
                continue;
            }
            let edge_aa = (0.5 - d).clamp(0.0, 1.0);
            let inside_d = (-d).max(0.0);
            let t = (inside_d / bevel).clamp(0.0, 1.0);
            let (_, nz) = squircle_bezel_optics(t);

            // Outward gradient on SDF gives curved rim direction.
            let gx = rounded_rect_sdf(xf + eps, yf, cx, cy, hx, hy, r)
                - rounded_rect_sdf(xf - eps, yf, cx, cy, hx, hy, r);
            let gy = rounded_rect_sdf(xf, yf + eps, cx, cy, hx, hy, r)
                - rounded_rect_sdf(xf, yf - eps, cx, cy, hx, hy, r);
            let len = (gx * gx + gy * gy).sqrt().max(1e-4);
            let n2_len = (1.0 - nz * nz).max(0.0).sqrt();
            let nx = gx / len * n2_len;
            let ny = gy / len * n2_len;

            // Schlick Fresnel grazing reflectance.
            let fresnel = 0.04 + 0.96 * (1.0 - nz).powf(4.2);

            // Dual opposing specular glare lobes (-42° primary, +138° bounce).
            let dot_pos = (nx * lx + ny * ly).max(0.0);
            let dot_neg = (-nx * lx - ny * ly).max(0.0);
            let rim_falloff = (1.0 - t).powf(1.3);
            let glare_lobe = (dot_pos.powf(3.0) + 0.65 * dot_neg.powf(3.2)) * rim_falloff;

            // Subtle crisp outer white specular crest right along the boundary.
            let lip = (1.0 - inside_d / (if is_tile { 2.0 } else { 2.4 })).clamp(0.0, 1.0);
            let white_a = ((fresnel * 0.42 + glare_lobe * 0.85 + lip * 0.34)
                * glare_k
                * crest_scale
                * edge_aa)
                .clamp(0.0, 0.92);

            // Chromatic prism fringe (ice-cyan on top-left vs warm champagne on bottom-right).
            let mut pr = white_a;
            let mut pg = white_a;
            let mut pb = white_a;
            let mut out_a = white_a;

            if disp > 0.01 {
                let side = (gx / len * 0.707 - gy / len * 0.707).clamp(-1.0, 1.0);
                let disp_w = (1.0 - t).powf(1.75) * fresnel * disp * 0.28 * edge_aa;
                let (cr, cg, cb) = if side >= 0.0 {
                    // Warm champagne-amber edge
                    (1.0, 0.84, 0.56)
                } else {
                    // Cool ice-cyan edge
                    (0.56, 0.92, 1.0)
                };
                let strength = disp_w * side.abs().powf(0.7).max(0.25);
                pr += cr * strength;
                pg += cg * strength;
                pb += cb * strength;
                out_a = (out_a + strength * 0.85).clamp(0.0, 0.95);
            }

            // Soft 1.2 px dark micro-contrast edge underneath bright crest.
            let micro = if inside_d < 1.3 {
                contrast_alpha * (1.0 - inside_d / 1.3) * edge_aa * (glare_k * 2.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let inv_w = 1.0 - out_a;
            let final_a = (out_a + micro * inv_w).clamp(0.0, 1.0);
            // Premultiplied RGB stays bounded by final_a.
            let fr = pr.clamp(0.0, final_a);
            let fg = pg.clamp(0.0, final_a);
            let fb = pb.clamp(0.0, final_a);

            let offset = row_offset + x * 4;
            pixels[offset] = (fb * 255.0).round() as u8;
            pixels[offset + 1] = (fg * 255.0).round() as u8;
            pixels[offset + 2] = (fr * 255.0).round() as u8;
            pixels[offset + 3] = (final_a * 255.0).round() as u8;
        }
    }
    pixels
}

pub(super) fn quantize_glass_key(
    w: u32,
    h: u32,
    radius_px: f32,
    bevel_px: f32,
    dispersion: f32,
    glare_intensity: f32,
    is_tile: bool,
) -> GlassOverlayKey {
    GlassOverlayKey {
        w: w.max(1),
        h: h.max(1),
        r_q: (radius_px.clamp(0.0, 200.0) * 2.0).round() as u16,
        bevel_q: (bevel_px.clamp(0.0, 200.0) * 2.0).round() as u16,
        disp_q: (dispersion.clamp(0.0, 10.0) * 100.0).round() as u16,
        glare_q: (glare_intensity.clamp(0.0, 3.0) * 100.0).round() as u16,
        is_tile,
    }
}

impl<'a> Painter<'a> {
    /// Renders the foreground optical overlay over the live system compositor
    /// backdrop. No captured wallpaper or background image is drawn here.
    pub(super) fn draw_system_material_surface(
        &self,
        model: &RenderModel<'_>,
        width: f32,
        height: f32,
    ) -> Result<(), String> {
        let bounds = rect(0.0, 0.0, width, height);
        match model.settings.background_effect {
            BackgroundEffect::Liquid => self.draw_liquid_glass_overlay(model, bounds),
            _ => self.draw_acrylic_overlay(model, bounds),
        }
    }

    fn draw_acrylic_overlay(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let rgb = model.settings.tint_color.channels();
        let alpha = (1.0 - model.settings.background_transparency).clamp(0.0, 1.0);
        let wash = D2D1_COLOR_F {
            r: f32::from(rgb[0]) / 255.0,
            g: f32::from(rgb[1]) / 255.0,
            b: f32::from(rgb[2]) / 255.0,
            a: alpha,
        };
        unsafe {
            self.solid.SetColor(&wash);
            self.target.FillRectangle(&bounds, self.solid);
        }
        let radius = if model.settings.start_fullscreen {
            0.0
        } else {
            self.px(model.settings.panel_radius_dip.max(0.0))
        };
        if radius > 0.5 {
            let stroke = self.px(1.0).max(1.0);
            let inset = stroke * 0.5;
            self.round_rect(
                rect(
                    bounds.left + inset,
                    bounds.top + inset,
                    bounds.right - inset,
                    bounds.bottom - inset,
                ),
                (radius - inset).max(0.0),
                fade(TEXT_PRIMARY, 0.0),
                fade(TEXT_PRIMARY, 0.14),
                stroke,
            );
        }
        Ok(())
    }

    /// Styles floating sub-panels (Search flyout, Power menu, Tile folder drawer)
    /// to harmonize with the active background effect.
    pub(super) fn draw_panel_material_surface(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
        corner_radius_px: f32,
    ) -> Result<(), String> {
        let effect = if model.settings.run_mode == bicktop_core::RunMode::Desktop {
            BackgroundEffect::Custom
        } else {
            model.settings.background_effect
        };
        match effect {
            BackgroundEffect::Liquid => {
                let rgb = model.settings.glass_tint_color.channels();
                let radius = self.px(model.settings.liquid_glass_radius_dip.min(20.0));
                let w = (bounds.right - bounds.left).round().max(1.0) as u32;
                let h = (bounds.bottom - bounds.top).round().max(1.0) as u32;
                let tint = D2D1_COLOR_F {
                    r: f32::from(rgb[0]) / 255.0,
                    g: f32::from(rgb[1]) / 255.0,
                    b: f32::from(rgb[2]) / 255.0,
                    a: (model.settings.glass_tint_opacity * 0.36 + 0.14).clamp(0.14, 0.44),
                };
                self.round_rect(bounds, radius, tint, fade(TEXT_PRIMARY, 0.0), 0.0);
                let bevel = (model.settings.glass_bevel_dip * self.scale * 0.55)
                    .clamp(8.0, (w.min(h) as f32 * 0.38).max(8.0));
                let key = quantize_glass_key(
                    w,
                    h,
                    radius,
                    bevel,
                    model.settings.glass_dispersion,
                    model.settings.glass_glare_intensity,
                    true,
                );
                let bmp = self
                    .resources
                    .get_or_create_glass_overlay(self.target, key, || {
                        generate_glass_rim_bgra(
                            w,
                            h,
                            radius,
                            bevel,
                            model.settings.glass_dispersion,
                            model.settings.glass_glare_intensity,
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
                Ok(())
            }
            BackgroundEffect::Acrylic => {
                let rgb = model.settings.tint_color.channels();
                let alpha = (1.0 - model.settings.background_transparency).clamp(0.32, 0.88);
                let fill = D2D1_COLOR_F {
                    r: f32::from(rgb[0]) / 255.0,
                    g: f32::from(rgb[1]) / 255.0,
                    b: f32::from(rgb[2]) / 255.0,
                    a: alpha,
                };
                let radius = self
                    .px(model.settings.panel_radius_dip.min(14.0))
                    .max(corner_radius_px * 0.5);
                self.round_rect(
                    bounds,
                    radius,
                    fill,
                    fade(TEXT_PRIMARY, 0.18),
                    self.px(1.0).max(1.0),
                );
                Ok(())
            }
            BackgroundEffect::Custom => {
                let rgb = model.settings.background_solid_color.channels();
                let fill = color(
                    rgb[0].saturating_add(14),
                    rgb[1].saturating_add(14),
                    rgb[2].saturating_add(16),
                );
                self.round_rect(
                    bounds,
                    corner_radius_px,
                    fade(fill, 0.96),
                    fade(NAV_OUTLINE, 0.92),
                    self.px(1.0).max(1.0),
                );
                Ok(())
            }
        }
    }

    fn draw_liquid_glass_overlay(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let rgb = model.settings.glass_tint_color.channels();
        let tint_alpha = (model.settings.glass_tint_opacity * 0.32).clamp(0.0, 0.42);
        if tint_alpha > 0.001 {
            let wash = D2D1_COLOR_F {
                r: f32::from(rgb[0]) / 255.0,
                g: f32::from(rgb[1]) / 255.0,
                b: f32::from(rgb[2]) / 255.0,
                a: tint_alpha,
            };
            unsafe {
                self.solid.SetColor(&wash);
                self.target.FillRectangle(&bounds, self.solid);
            }
        }

        let w = (bounds.right - bounds.left).round().max(1.0) as u32;
        let h = (bounds.bottom - bounds.top).round().max(1.0) as u32;
        let radius = if model.settings.start_fullscreen {
            0.0
        } else {
            self.px(model.settings.liquid_glass_radius_dip.max(0.0))
        };
        let bevel = (model.settings.glass_bevel_dip * self.scale).clamp(6.0, 96.0);
        let disp = model.settings.glass_dispersion;
        let glare = model.settings.glass_glare_intensity;
        let key = quantize_glass_key(w, h, radius, bevel, disp, glare, false);
        let bmp = self
            .resources
            .get_or_create_glass_overlay(self.target, key, || {
                generate_glass_rim_bgra(w, h, radius, bevel, disp, glare, false)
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
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_glare_and_dispersion_produce_fully_transparent_rim() {
        let zero = generate_glass_rim_bgra(120, 80, 16.0, 20.0, 0.0, 0.0, true);
        assert!(zero.as_chunks::<4>().0.iter().all(|px| px[3] == 0));
        let lit = generate_glass_rim_bgra(120, 80, 16.0, 20.0, 0.0, 1.0, true);
        assert!(lit.as_chunks::<4>().0.iter().any(|px| px[3] > 20));
    }
}
