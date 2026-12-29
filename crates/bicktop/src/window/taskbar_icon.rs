//! Direct2D anti-aliased vector rendering for the 5 hosted taskbar Start button styles.
//!
//! Renders onto a premultiplied BGRA buffer suitable for `UpdateLayeredWindow`.
//! - On classic Win32 taskbars (native `"Start"` child hidden), the idle canvas
//!   is 100% transparent.
//! - On Windows 11 XAML taskbars, composites cleanly on top of the seamless
//!   reconstructed taskbar backdrop patch from `taskbar_backdrop` so zero blue
//!   native icon leaks underneath and zero opaque box seams appear.

use bicktop_core::TaskbarStartStyle;
use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, ID2D1Factory, ID2D1RenderTarget,
    ID2D1SolidColorBrush,
};
use windows::core::Interface;

use super::taskbar_host::taskbar_backdrop::{
    DetectedIconGeometry, composite_src_over, pill_bounds_for,
};
use crate::gfx::ComGuard;
use crate::gfx::d2d::RenderSurface;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct StartIconSpec {
    pub width: u32,
    pub height: u32,
    pub style: TaskbarStartStyle,
    pub color_rgb: [u8; 3],
    pub light_taskbar: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub icon_cx_10: u16,
    pub icon_cy_10: u16,
    pub icon_side_10: u16,
    pub backdrop_sig: u64,
}

fn rgba(rgb: [u8; 3], alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

pub(super) fn render_start_icon_bgra(
    spec: StartIconSpec,
    backdrop: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    render_start_icon_core(spec, backdrop, false, false)
}

/// Renders a pure premultiplied BGRA bitmap with true `alpha = 0` background
/// for native in-process `WM_PAINT` subclassing of classic Win32 `Start` buttons.
pub(super) fn render_start_icon_bgra_native(
    spec: StartIconSpec,
    full_bleed_hover: bool,
) -> Result<Vec<u8>, String> {
    render_start_icon_core(spec, None, true, full_bleed_hover)
}

fn render_start_icon_core(
    spec: StartIconSpec,
    backdrop: Option<&[u8]>,
    native_mode: bool,
    full_bleed_hover: bool,
) -> Result<Vec<u8>, String> {
    let w = spec.width.max(1);
    let h = spec.height.max(1);

    // Pure transparent hit-catcher leaving the native Start icon completely untouched.
    if spec.style == TaskbarStartStyle::NativeClickOnly {
        let mut pixels = vec![0_u8; (w as usize) * (h as usize) * 4];
        if !native_mode {
            for px in pixels.as_chunks_mut::<4>().0 {
                px[3] = 1;
            }
        }
        return Ok(pixels);
    }

    let cx = f32::from(spec.icon_cx_10) / 10.0;
    let cy = f32::from(spec.icon_cy_10) / 10.0;
    let side = (f32::from(spec.icon_side_10) / 10.0).max(12.0);
    let pill = pill_bounds_for(
        DetectedIconGeometry {
            cx,
            cy,
            side,
            erase: (0, 0, 0, 0),
        },
        w,
        h,
    );

    let _com = ComGuard::new();
    let surface = RenderSurface::new(w, h)?;
    surface.begin_draw();
    let target = surface.target();
    unsafe {
        target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let clear = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        target.Clear(Some(&clear));
    }

    let brush = unsafe { target.CreateSolidColorBrush(&rgba(spec.color_rgb, 1.0), None) }
        .map_err(|e| format!("创建任务栏图标画刷失败：{e}"))?;

    // Subtle hover / press highlight (full-bleed on classic Win10/EP taskbars, pill on Win11).
    if spec.hovered || spec.pressed {
        if full_bleed_hover {
            let full = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w as f32,
                bottom: h as f32,
            };
            let fill_col = if spec.light_taskbar {
                rgba([0, 0, 0], if spec.pressed { 0.10 } else { 0.06 })
            } else {
                rgba([255, 255, 255], if spec.pressed { 0.06 } else { 0.10 })
            };
            unsafe {
                brush.SetColor(&fill_col);
                target.FillRectangle(&full, &brush);
            }
        } else {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pill.0 as f32 + 1.0,
                    top: pill.1 as f32 + 1.0,
                    right: pill.2 as f32,
                    bottom: pill.3 as f32,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            };
            let (fill_col, border_col) = if spec.light_taskbar {
                (
                    rgba([255, 255, 255], if spec.pressed { 0.40 } else { 0.58 }),
                    rgba([0, 0, 0], 0.07),
                )
            } else {
                (
                    rgba([255, 255, 255], if spec.pressed { 0.05 } else { 0.09 }),
                    rgba([255, 255, 255], if spec.pressed { 0.04 } else { 0.08 }),
                )
            };
            unsafe {
                brush.SetColor(&fill_col);
                target.FillRoundedRectangle(&rr, &brush);
                brush.SetColor(&border_col);
                target.DrawRoundedRectangle(&rr, &brush, 1.0, None);
            }
        }
    }

    match spec.style {
        TaskbarStartStyle::Win10Perspective => {
            draw_win10_perspective(target, &brush, cx, cy, side, spec.color_rgb)?;
        }
        TaskbarStartStyle::Win11Default => {
            draw_win11_gradient(target, cx, cy, side)?;
        }
        TaskbarStartStyle::Win11SharpWhite => {
            draw_four_squares(target, &brush, cx, cy, side, spec.color_rgb, 0.0);
        }
        TaskbarStartStyle::BicktopLogo => {
            draw_bicktop_logo(target, &brush, cx, cy, side, spec.color_rgb);
        }
        TaskbarStartStyle::NativeClickOnly => {}
    }

    let mut icon_bgra = surface.finish()?;
    if native_mode {
        return Ok(icon_bgra);
    }
    if let Some(bg) = backdrop
        && bg.len() == icon_bgra.len()
    {
        let mut out = bg.to_vec();
        composite_src_over(&mut out, &icon_bgra);
        return Ok(out);
    }

    // Legacy overlay fallback: ensure clicks anywhere across the entire Start
    // button rect (including far-left margin) hit our overlay.
    for px in icon_bgra.as_chunks_mut::<4>().0 {
        px[3] = px[3].max(1);
    }
    Ok(icon_bgra)
}

fn draw_win10_perspective(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    side: f32,
    rgb: [u8; 3],
) -> Result<(), String> {
    let factory: ID2D1Factory = unsafe { target.GetFactory() }.map_err(|e| e.to_string())?;
    let col = rgba(rgb, 1.0);
    unsafe { brush.SetColor(&col) };

    // Authentic Win10 perspective trapezoid spanning x in [-0.5, +0.5]*side,
    // nudged slightly left (-0.04*side) so its optical center of mass sits dead center.
    let cx = cx - side * 0.04;
    let project = |u: f32, v: f32| -> Vector2 {
        let half_h = (0.35 + 0.15 * u) * side;
        let x = cx + (u - 0.5) * side;
        let y = cy + (v * 2.0 - 1.0) * half_h;
        Vector2::new(x, y)
    };
    let u_gap = 0.046_f32;
    let v_gap = 0.052_f32;
    let u_split = 0.44_f32;
    let quads = [
        (0.0, u_split - u_gap * 0.5, 0.0, 0.5 - v_gap * 0.5),
        (u_split + u_gap * 0.5, 1.0, 0.0, 0.5 - v_gap * 0.5),
        (0.0, u_split - u_gap * 0.5, 0.5 + v_gap * 0.5, 1.0),
        (u_split + u_gap * 0.5, 1.0, 0.5 + v_gap * 0.5, 1.0),
    ];
    for (u0, u1, v0, v1) in quads {
        let geo = unsafe { factory.CreatePathGeometry() }.map_err(|e| e.to_string())?;
        let sink = unsafe { geo.Open() }.map_err(|e| e.to_string())?;
        unsafe {
            sink.BeginFigure(project(u0, v0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(project(u1, v0));
            sink.AddLine(project(u1, v1));
            sink.AddLine(project(u0, v1));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().map_err(|e| e.to_string())?;
            target.FillGeometry(
                &geo.cast::<windows::Win32::Graphics::Direct2D::ID2D1Geometry>()
                    .map_err(|e| e.to_string())?,
                brush,
                None,
            );
        }
    }
    Ok(())
}

fn draw_win11_gradient(
    target: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    side: f32,
) -> Result<(), String> {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba([80, 230, 255], 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 0.55,
            color: rgba([24, 160, 240], 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgba([0, 110, 206], 1.0),
        },
    ];
    let collection = unsafe {
        target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    }
    .map_err(|e| format!("创建 Win11 渐变色标失败：{e}"))?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(cx - side * 0.5, cy - side * 0.5),
        endPoint: Vector2::new(cx + side * 0.5, cy + side * 0.5),
    };
    let brush = unsafe { target.CreateLinearGradientBrush(&props, None, &collection) }
        .map_err(|e| format!("创建 Win11 渐变画刷失败：{e}"))?;
    let gap = (side * 0.09).max(1.5);
    let cell = (side - gap) * 0.5;
    let radius = (cell * 0.14).clamp(1.0, 2.2);
    for r in 0..2 {
        for c in 0..2 {
            let x0 = cx - side * 0.5 + c as f32 * (cell + gap);
            let y0 = cy - side * 0.5 + r as f32 * (cell + gap);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x0,
                    top: y0,
                    right: x0 + cell,
                    bottom: y0 + cell,
                },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                target.FillRoundedRectangle(&rr, &brush);
            }
        }
    }
    Ok(())
}

fn draw_four_squares(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    side: f32,
    rgb: [u8; 3],
    radius: f32,
) {
    let col = rgba(rgb, 1.0);
    unsafe { brush.SetColor(&col) };
    let gap = (side * 0.09).max(1.5);
    let cell = (side - gap) * 0.5;
    for r in 0..2 {
        for c in 0..2 {
            let x0 = cx - side * 0.5 + c as f32 * (cell + gap);
            let y0 = cy - side * 0.5 + r as f32 * (cell + gap);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x0,
                    top: y0,
                    right: x0 + cell,
                    bottom: y0 + cell,
                },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                target.FillRoundedRectangle(&rr, brush);
            }
        }
    }
}

fn draw_bicktop_logo(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    side: f32,
    rgb: [u8; 3],
) {
    let col = rgba(rgb, 1.0);
    unsafe { brush.SetColor(&col) };
    let icon_side = (side.round() as u32).max(14);
    let (_stroke, rects) = crate::logo::logo_rects_px(icon_side);
    let ox = (cx - icon_side as f32 * 0.5).round();
    let oy = (cy - icon_side as f32 * 0.5).round();
    for [x0, y0, x1, y1] in rects {
        let rc = D2D_RECT_F {
            left: ox + x0 as f32,
            top: oy + y0 as f32,
            right: ox + x1 as f32,
            bottom: oy + y1 as f32,
        };
        unsafe {
            target.FillRectangle(&rc, brush);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_render_preserves_transparent_corners_and_full_bleed_hover() {
        let base = StartIconSpec {
            width: 72,
            height: 60,
            style: TaskbarStartStyle::BicktopLogo,
            color_rgb: [244, 246, 250],
            light_taskbar: false,
            hovered: false,
            pressed: false,
            icon_cx_10: 360,
            icon_cy_10: 300,
            icon_side_10: 260,
            backdrop_sig: 0,
        };
        let idle = render_start_icon_bgra_native(base, true).expect("idle native icon");
        assert_eq!(idle.len(), 72 * 60 * 4);
        assert_eq!(idle[3], 0, "top-left corner must stay strictly alpha=0");

        let mut hovered = base;
        hovered.hovered = true;
        let hv = render_start_icon_bgra_native(hovered, true).expect("hover native icon");
        assert!(hv[3] > 0, "full-bleed hover must paint corner pixel");
    }
}
