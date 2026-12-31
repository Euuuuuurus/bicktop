//! DWM compositor-driven Start open/close animations and rounded-rect
//! `DropShadow` alpha masks hosted inside `WindowsCompositionSurface`.

use std::ptr;

use bicktop_core::StartAnimation;
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::UI::Color;
use windows::UI::Composition::{
    AnimationStopBehavior, CompositionBatchTypes, CompositionEasingFunction,
    CompositionSurfaceBrush, Compositor, ContainerVisual, DropShadow, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DYNAMIC, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGISwapChain1};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Interface, Result};

/// Posted when a compositor scoped animation batch finishes.
pub(crate) const WM_APP_COMPOSITOR_DONE: u32 = WM_APP + 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShadowConfig {
    pub blur_radius_px: f32,
    pub opacity: f32,
    pub offset_y_px: f32,
    pub corner_radius_px: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CompositorMotionParams {
    pub animation: StartAnimation,
    pub opening: bool,
    pub duration_ms: u32,
    pub from_offset_y: f32,
    pub from_scale_x: f32,
    pub from_scale_y: f32,
    pub from_opacity: f32,
    pub to_offset_y: f32,
    pub to_scale_x: f32,
    pub to_scale_y: f32,
    pub to_opacity: f32,
    pub pivot_y: f32,
}

/// Static 1-frame white rounded-rect alpha mask uploaded via a composition
/// swap chain (avoids `CompositionGraphicsDevice` quirks across Windows builds).
pub(super) struct ShadowMaskSurface {
    _swap_chain: IDXGISwapChain1,
    pub(super) brush: CompositionSurfaceBrush,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) corner_radius_px: f32,
}

impl ShadowMaskSurface {
    pub(super) fn create(
        compositor: &Compositor,
        d3d_device: &ID3D11Device,
        d3d_context: &ID3D11DeviceContext,
        width: u32,
        height: u32,
        corner_radius_px: f32,
    ) -> Result<Self> {
        let width = width.max(1);
        let height = height.max(1);
        let (swap_chain, _) = super::create_composition_swap_chain(d3d_device, width, height)?;

        let pixels = build_rounded_mask_bgra(width, height, corner_radius_px);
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
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe { d3d_device.CreateTexture2D(&desc, None, Some(&mut staging)) }?;
        let staging = staging
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { d3d_context.Map(&staging, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }?;
        let row_bytes = width as usize * 4;
        let dst = mapped.pData.cast::<u8>();
        let dst_stride = mapped.RowPitch as usize;
        for row in 0..height as usize {
            unsafe {
                ptr::copy_nonoverlapping(
                    pixels.as_ptr().add(row * row_bytes),
                    dst.add(row * dst_stride),
                    row_bytes,
                );
            }
        }
        unsafe {
            d3d_context.Unmap(&staging, 0);
        }
        let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }?;
        unsafe {
            d3d_context.CopyResource(&back_buffer, &staging);
            let _ = swap_chain.Present(0, DXGI_PRESENT(0));
        }

        let interop: ICompositorInterop = compositor.cast()?;
        let surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(&swap_chain) }?;
        let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        Ok(Self {
            _swap_chain: swap_chain,
            brush,
            width,
            height,
            corner_radius_px,
        })
    }
}

fn build_rounded_mask_bgra(width: u32, height: u32, radius_px: f32) -> Vec<u8> {
    let mut out = vec![255_u8; width as usize * height as usize * 4];
    let wf = width as f32;
    let hf = height as f32;
    let r = radius_px.clamp(0.0, wf.min(hf) * 0.5);
    if r <= 0.5 {
        return out;
    }
    let hx = wf * 0.5;
    let hy = hf * 0.5;
    let corner = (r.ceil() as u32).saturating_add(1);
    let left_end = corner.min(width);
    let right_start = width.saturating_sub(corner).max(left_end);
    let top_end = corner.min(height);
    let bottom_start = height.saturating_sub(corner).max(top_end);
    for y in (0..top_end).chain(bottom_start..height) {
        let py = y as f32 + 0.5 - hy;
        let qy = py.abs() - (hy - r);
        let row_off = y as usize * width as usize;
        for x in (0..left_end).chain(right_start..width) {
            let px = x as f32 + 0.5 - hx;
            let qx = px.abs() - (hx - r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            let v = (cov * 255.0).round() as u8;
            let idx = (row_off + x as usize) * 4;
            out[idx] = v;
            out[idx + 1] = v;
            out[idx + 2] = v;
            out[idx + 3] = v;
        }
    }
    out
}

pub(super) fn configure_drop_shadow(
    shadow_visual: &SpriteVisual,
    drop_shadow: &DropShadow,
    spec: Option<ShadowConfig>,
    mask_brush: Option<&CompositionSurfaceBrush>,
) {
    let Some(spec) = spec else {
        let _ = shadow_visual.SetIsVisible(false);
        let _ = shadow_visual.SetOpacity(0.0);
        return;
    };
    let _ = drop_shadow.SetColor(Color {
        A: 255,
        R: 0,
        G: 0,
        B: 0,
    });
    let _ = drop_shadow.SetBlurRadius(spec.blur_radius_px.clamp(0.0, 100.0));
    let _ = drop_shadow.SetOpacity(spec.opacity.clamp(0.0, 1.0));
    let _ = drop_shadow.SetOffset(Vector3 {
        x: 0.0,
        y: spec.offset_y_px,
        z: 0.0,
    });
    if spec.corner_radius_px > 0.5
        && let Some(brush) = mask_brush
        && let Ok(mask) = brush.cast::<windows::UI::Composition::CompositionBrush>()
    {
        let _ = drop_shadow.SetMask(&mask);
    } else {
        let _ = drop_shadow.SetMask(None);
    }
    let _ = shadow_visual.SetIsVisible(true);
    let _ = shadow_visual.SetOpacity(1.0);
}

pub(super) fn stop_root_animations(
    root: &ContainerVisual,
    base_offset: (f32, f32),
    offset_y: f32,
    scale_x: f32,
    scale_y: f32,
    opacity: f32,
) {
    let _ = root.StopAnimation(&windows::core::HSTRING::from("Offset"));
    let _ = root.StopAnimation(&windows::core::HSTRING::from("Scale"));
    let _ = root.StopAnimation(&windows::core::HSTRING::from("Opacity"));
    let _ = root.SetOffset(Vector3 {
        x: base_offset.0,
        y: base_offset.1 + offset_y,
        z: 0.0,
    });
    let _ = root.SetScale(Vector3 {
        x: scale_x,
        y: scale_y,
        z: 1.0,
    });
    let _ = root.SetOpacity(opacity.clamp(0.0, 1.0));
}

fn time_span_ms(ms: u32) -> TimeSpan {
    TimeSpan {
        duration: i64::from(ms) * 10_000,
    }
}

fn easing_for(compositor: &Compositor, opening: bool) -> Result<CompositionEasingFunction> {
    let (x1, y1, x2, y2) = if opening {
        (0.16, 1.0, 0.30, 1.0)
    } else {
        (0.70, 0.0, 0.84, 0.0)
    };
    compositor
        .CreateCubicBezierEasingFunction(Vector2 { x: x1, y: y1 }, Vector2 { x: x2, y: y2 })?
        .cast()
}

/// Launches independent DWM compositor animations on `root` and posts
/// `WM_APP_COMPOSITOR_DONE(generation)` when the scoped batch finishes.
/// Returns `Ok(true)` if an async animation started, `Ok(false)` if instant.
pub(super) fn start_root_animation(
    compositor: &Compositor,
    root: &ContainerVisual,
    base_offset: (f32, f32),
    panel_size: (u32, u32),
    params: CompositorMotionParams,
    notify_hwnd: HWND,
    generation: usize,
) -> Result<bool> {
    let pivot_y = if params.pivot_y > 0.001 {
        params.pivot_y
    } else {
        0.5
    };
    root.SetCenterPoint(Vector3 {
        x: panel_size.0 as f32 * 0.5,
        y: panel_size.1 as f32 * pivot_y,
        z: 0.0,
    })?;
    if params.animation == StartAnimation::None || params.duration_ms == 0 {
        stop_root_animations(
            root,
            base_offset,
            params.to_offset_y,
            params.to_scale_x,
            params.to_scale_y,
            params.to_opacity,
        );
        return Ok(false);
    }

    // Seed starting values so the very first DWM frame renders at `from_*`.
    stop_root_animations(
        root,
        base_offset,
        params.from_offset_y,
        params.from_scale_x,
        params.from_scale_y,
        params.from_opacity,
    );

    let dur = time_span_ms(params.duration_ms);
    let ease = easing_for(compositor, params.opening)?;
    let batch = compositor.CreateScopedBatch(CompositionBatchTypes::Animation)?;

    let offset_name = windows::core::HSTRING::from("Offset");
    let scale_name = windows::core::HSTRING::from("Scale");
    let opacity_name = windows::core::HSTRING::from("Opacity");

    if params.animation == StartAnimation::Spring && params.opening {
        // Bottom-anchored 3-phase elastic slide: 冲入 (launch stretch) ->
        // 刹车 (braking compression) -> 回正 (elastic settle rebound).
        let launch_ease = compositor.CreateCubicBezierEasingFunction(
            Vector2 { x: 0.18, y: 0.88 },
            Vector2 { x: 0.32, y: 1.0 },
        )?;
        let smooth_ease = compositor.CreateCubicBezierEasingFunction(
            Vector2 { x: 0.42, y: 0.0 },
            Vector2 { x: 0.58, y: 1.0 },
        )?;
        let off_anim = compositor.CreateVector3KeyFrameAnimation()?;
        off_anim.SetDuration(dur)?;
        off_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        off_anim.InsertKeyFrame(
            0.0,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.from_offset_y,
                z: 0.0,
            },
        )?;
        off_anim.InsertKeyFrameWithEasingFunction(
            0.36,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.to_offset_y,
                z: 0.0,
            },
            &launch_ease,
        )?;
        off_anim.InsertKeyFrame(
            1.0,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.to_offset_y,
                z: 0.0,
            },
        )?;
        root.StartAnimation(&offset_name, &off_anim)?;

        let sc_anim = compositor.CreateVector3KeyFrameAnimation()?;
        sc_anim.SetDuration(dur)?;
        sc_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        sc_anim.InsertKeyFrame(
            0.0,
            Vector3 {
                x: 0.996,
                y: 1.008,
                z: 1.0,
            },
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            0.17,
            Vector3 {
                x: 0.975,
                y: 1.052,
                z: 1.0,
            },
            &launch_ease,
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            0.33,
            Vector3 {
                x: 1.000,
                y: 1.000,
                z: 1.0,
            },
            &smooth_ease,
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            0.48,
            Vector3 {
                x: 1.020,
                y: 0.962,
                z: 1.0,
            },
            &smooth_ease,
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            0.75,
            Vector3 {
                x: 0.9955,
                y: 1.009,
                z: 1.0,
            },
            &smooth_ease,
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            1.0,
            Vector3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            &smooth_ease,
        )?;
        root.StartAnimation(&scale_name, &sc_anim)?;

        let op_anim = compositor.CreateScalarKeyFrameAnimation()?;
        op_anim.SetDuration(dur)?;
        op_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        op_anim.InsertKeyFrame(0.0, params.from_opacity.clamp(0.0, 1.0))?;
        op_anim.InsertKeyFrameWithEasingFunction(0.22, 1.0, &launch_ease)?;
        op_anim.InsertKeyFrame(1.0, params.to_opacity.clamp(0.0, 1.0))?;
        root.StartAnimation(&opacity_name, &op_anim)?;
    } else if params.animation == StartAnimation::Spring && !params.opening {
        let whip_ease = compositor.CreateCubicBezierEasingFunction(
            Vector2 { x: 0.55, y: 0.0 },
            Vector2 { x: 0.85, y: 0.35 },
        )?;
        let smooth_ease = compositor.CreateCubicBezierEasingFunction(
            Vector2 { x: 0.42, y: 0.0 },
            Vector2 { x: 0.58, y: 1.0 },
        )?;
        let off_anim = compositor.CreateVector3KeyFrameAnimation()?;
        off_anim.SetDuration(dur)?;
        off_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        off_anim.InsertKeyFrame(
            0.0,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.from_offset_y,
                z: 0.0,
            },
        )?;
        off_anim.InsertKeyFrame(
            0.20,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1,
                z: 0.0,
            },
        )?;
        off_anim.InsertKeyFrameWithEasingFunction(
            1.0,
            Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.to_offset_y,
                z: 0.0,
            },
            &whip_ease,
        )?;
        root.StartAnimation(&offset_name, &off_anim)?;

        let sc_anim = compositor.CreateVector3KeyFrameAnimation()?;
        sc_anim.SetDuration(dur)?;
        sc_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        sc_anim.InsertKeyFrame(
            0.0,
            Vector3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            0.18,
            Vector3 {
                x: 1.012,
                y: 0.976,
                z: 1.0,
            },
            &smooth_ease,
        )?;
        sc_anim.InsertKeyFrameWithEasingFunction(
            1.0,
            Vector3 {
                x: 0.976,
                y: 1.050,
                z: 1.0,
            },
            &whip_ease,
        )?;
        root.StartAnimation(&scale_name, &sc_anim)?;

        let op_anim = compositor.CreateScalarKeyFrameAnimation()?;
        op_anim.SetDuration(dur)?;
        op_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        op_anim.InsertKeyFrame(0.0, params.from_opacity.clamp(0.0, 1.0))?;
        op_anim.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease)?;
        root.StartAnimation(&opacity_name, &op_anim)?;
    } else {
        if (params.from_offset_y - params.to_offset_y).abs() > 0.1 {
            let off_anim = compositor.CreateVector3KeyFrameAnimation()?;
            off_anim.SetDuration(dur)?;
            off_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
            off_anim.InsertKeyFrame(
                0.0,
                Vector3 {
                    x: base_offset.0,
                    y: base_offset.1 + params.from_offset_y,
                    z: 0.0,
                },
            )?;
            off_anim.InsertKeyFrameWithEasingFunction(
                1.0,
                Vector3 {
                    x: base_offset.0,
                    y: base_offset.1 + params.to_offset_y,
                    z: 0.0,
                },
                &ease,
            )?;
            root.StartAnimation(&offset_name, &off_anim)?;
        } else {
            root.SetOffset(Vector3 {
                x: base_offset.0,
                y: base_offset.1 + params.to_offset_y,
                z: 0.0,
            })?;
        }

        if (params.from_scale_x - params.to_scale_x).abs() > 0.0005
            || (params.from_scale_y - params.to_scale_y).abs() > 0.0005
        {
            let sc_anim = compositor.CreateVector3KeyFrameAnimation()?;
            sc_anim.SetDuration(dur)?;
            sc_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
            sc_anim.InsertKeyFrame(
                0.0,
                Vector3 {
                    x: params.from_scale_x,
                    y: params.from_scale_y,
                    z: 1.0,
                },
            )?;
            sc_anim.InsertKeyFrameWithEasingFunction(
                1.0,
                Vector3 {
                    x: params.to_scale_x,
                    y: params.to_scale_y,
                    z: 1.0,
                },
                &ease,
            )?;
            root.StartAnimation(&scale_name, &sc_anim)?;
        } else {
            root.SetScale(Vector3 {
                x: params.to_scale_x,
                y: params.to_scale_y,
                z: 1.0,
            })?;
        }
    }

    if params.animation != StartAnimation::Spring {
        let op_anim = compositor.CreateScalarKeyFrameAnimation()?;
        op_anim.SetDuration(dur)?;
        op_anim.SetStopBehavior(AnimationStopBehavior::SetToFinalValue)?;
        op_anim.InsertKeyFrame(0.0, params.from_opacity.clamp(0.0, 1.0))?;
        op_anim.InsertKeyFrameWithEasingFunction(1.0, params.to_opacity.clamp(0.0, 1.0), &ease)?;
        root.StartAnimation(&opacity_name, &op_anim)?;
    }

    let hwnd_raw = notify_hwnd.0 as isize;
    if hwnd_raw != 0 {
        let handler = TypedEventHandler::new(move |_, _| {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut std::ffi::c_void)),
                    WM_APP_COMPOSITOR_DONE,
                    WPARAM(generation),
                    LPARAM(0),
                );
            }
            Ok(())
        });
        let _ = batch.Completed(&handler);
    }
    batch.End()?;
    Ok(true)
}
