//! Physical convex-bezel SDF lens displacement map for Liquid Glass.
//!
//! Replaces isotropic turbulence noise with a rounded-rectangle signed
//! distance field (SDF) squircle bezel profile inspired by Apple Liquid Glass
//! and `bilalgursen/liquid-glass`. The flat center stays crystal clear
//! (neutral R=128, G=128) while the curved perimeter bends live backdrop
//! pixels smoothly inward using Snell's law (IOR ≈ 1.50).

use windows::UI::Composition::{CompositionStretch, CompositionSurfaceBrush, Compositor};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGISwapChain1};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::core::{Error, Interface, Result};

/// Exact signed distance to a centered rounded rectangle.
/// Negative inside, zero on the boundary, positive outside.
#[inline]
pub(crate) fn rounded_rect_sdf(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
) -> f32 {
    let qx = (px - cx).abs() - hx + r;
    let qy = (py - cy).abs() - hy + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

/// Snell-inspired convex squircle bezel displacement magnitude in `[0.0, 1.0]`.
/// `u = 0.0` at the outer rim (strongest refraction), `u = 1.0` where the curved
/// bezel meets the flat crystal-clear interior (zero displacement, C¹ smooth).
#[inline]
fn convex_bezel_refraction(u: f32) -> f32 {
    if u >= 1.0 {
        return 0.0;
    }
    let u = u.clamp(0.0, 1.0);
    // Squircle bezel profile: h(t) = (1 - t^4)^(1/4), where t = 1 - u.
    let t = 1.0 - u;
    let t3 = t * t * t;
    let inner = (1.0 - t * t3).max(0.008);
    let slope = t3 / inner.powf(0.75);
    // Snell's law deflection for glass (n1 = 1.0, n2 = 1.50).
    let n_ratio = 1.0 / 1.50_f32;
    let theta_i = slope.atan();
    let sin_t = (n_ratio * theta_i.sin()).clamp(-0.999, 0.999);
    let deflection = (theta_i - sin_t.asin()).sin();
    // Smooth fade to 0 at u = 1.0 so there is no visible seam on the flat plane.
    let window = (1.0 - u) * (1.0 - u);
    let norm = deflection * 2.15 * window;
    norm.clamp(0.0, 1.0)
}

/// Generates a premultiplied BGRA displacement map where:
/// - `R` encodes horizontal displacement (`128` = neutral)
/// - `G` encodes vertical displacement (`128` = neutral)
/// - `B` = `128`, `A` = `255`
///
/// Only the outer bezel band is computed, keeping generation under ~1.5 ms at 960×640.
pub(crate) fn generate_bezel_displacement_bgra(
    width: u32,
    height: u32,
    corner_radius_px: f32,
) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let mut pixels = vec![0_u8; w * h * 4];
    for px in pixels.as_chunks_mut::<4>().0 {
        *px = [128, 128, 128, 255];
    }

    let wf = w as f32;
    let hf = h as f32;
    let cx = wf * 0.5;
    let cy = hf * 0.5;
    let hx = cx;
    let hy = cy;
    let r = corner_radius_px.clamp(8.0, hx.min(hy));
    let bezel = (r * 1.65).clamp(22.0, 44.0).min(hx.min(hy) - 1.0).max(4.0);
    let band = (bezel + 2.0).ceil() as usize;
    let eps = 0.75_f32;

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
            if d >= 0.0 || -d >= bezel {
                continue;
            }
            let u = (-d / bezel).clamp(0.0, 1.0);
            let mag = convex_bezel_refraction(u);
            if mag <= 0.0005 {
                continue;
            }
            // Inward normal pointing away from nearest outer edge into glass.
            let gx = rounded_rect_sdf(xf + eps, yf, cx, cy, hx, hy, r)
                - rounded_rect_sdf(xf - eps, yf, cx, cy, hx, hy, r);
            let gy = rounded_rect_sdf(xf, yf + eps, cx, cy, hx, hy, r)
                - rounded_rect_sdf(xf, yf - eps, cx, cy, hx, hy, r);
            let len = (gx * gx + gy * gy).sqrt().max(1e-4);
            // Pull backdrop samples toward the center/rim to simulate convex lens magnification.
            let dx = (-gx / len * mag).clamp(-1.0, 1.0);
            let dy = (-gy / len * mag).clamp(-1.0, 1.0);
            let offset = row_offset + x * 4;
            pixels[offset] = 128; // B
            pixels[offset + 1] = (128.0 + dy * 127.0).round().clamp(0.0, 255.0) as u8; // G
            pixels[offset + 2] = (128.0 + dx * 127.0).round().clamp(0.0, 255.0) as u8; // R
            pixels[offset + 3] = 255; // A
        }
    }
    pixels
}

pub(super) struct LensDisplacementSurface {
    _swap_chain: IDXGISwapChain1,
    pub(super) brush: CompositionSurfaceBrush,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) corner_radius_px: f32,
}

impl LensDisplacementSurface {
    pub(super) fn create(
        compositor: &Compositor,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        width: u32,
        height: u32,
        corner_radius_px: f32,
    ) -> Result<Self> {
        let width = width.max(1);
        let height = height.max(1);
        let pixels = generate_bezel_displacement_bgra(width, height, corner_radius_px);
        let swap_chain = super::create_composition_swap_chain(device, width, height)?;

        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: width * 4,
            SysMemSlicePitch: 0,
        };
        let mut src_tex: Option<ID3D11Texture2D> = None;
        // SAFETY: `pixels` outlives CreateTexture2D and matches `width * height * 4`.
        unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut src_tex)) }?;
        let src_tex = src_tex.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))?;
        // SAFETY: Swap chain back buffer 0 exists and matches dimensions/format.
        let back_buffer: ID3D11Resource = unsafe { swap_chain.GetBuffer(0) }?;
        let src_res: ID3D11Resource = src_tex.cast()?;
        // SAFETY: Source and destination match size and DXGI_FORMAT_B8G8R8A8_UNORM.
        unsafe {
            context.CopyResource(&back_buffer, &src_res);
            let _ = swap_chain.Present(0, DXGI_PRESENT(0));
        }

        let interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: `swap_chain` is a composition swap chain on the same compositor thread.
        let comp_surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(&swap_chain) }?;
        let brush = compositor.CreateSurfaceBrushWithSurface(&comp_surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;

        Ok(Self {
            _swap_chain: swap_chain,
            brush,
            width,
            height,
            corner_radius_px,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezel_displacement_keeps_center_neutral_and_refracts_edges_symmetrically() {
        let w = 240;
        let h = 160;
        let pixels = generate_bezel_displacement_bgra(w, h, 20.0);
        let at = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * w + x) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        // Flat center must stay completely neutral (crystal-clear interior).
        assert_eq!(at(w / 2, h / 2), [128, 128, 128, 255]);
        assert_eq!(at(w / 2, h / 3), [128, 128, 128, 255]);
        // Left & right mid-edge pixels refract inward symmetrically (R > 128 on left, R < 128 on right).
        let left = at(2, h / 2);
        let right = at(w - 3, h / 2);
        assert!(
            left[2] > 136,
            "left edge R should deflect inward: {:?}",
            left
        );
        assert!(
            right[2] < 120,
            "right edge R should deflect inward: {:?}",
            right
        );
        assert!(((left[2] as i32 - 128) + (right[2] as i32 - 128)).abs() <= 2);
        // Top & bottom mid-edge pixels refract inward symmetrically (G > 128 on top, G < 128 on bottom).
        let top = at(w / 2, 2);
        let bottom = at(w / 2, h - 3);
        assert!(
            top[1] > 136,
            "top edge G should deflect inward: {:?}",
            top
        );
        assert!(
            bottom[1] < 120,
            "bottom edge G should deflect inward: {:?}",
            bottom
        );
        assert!(((top[1] as i32 - 128) + (bottom[1] as i32 - 128)).abs() <= 2);
    }
}
