//! Hardware-accelerated Direct2D device context bound directly to the DXGI
//! swap-chain back buffer. Eliminates WIC software rasterization, `CopyPixels`,
//! CPU rounded-corner masking, and per-frame staging-texture uploads.

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory,
    ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1RenderTarget,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface, IDXGISwapChain1};
use windows::core::{Error, Interface};

use crate::gfx::text::TextRenderer;
use crate::render::{BackdropMotion, RenderModel, RenderResources, draw_model_to_target};

pub(super) struct GpuDirect2D {
    _factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    context: ID2D1DeviceContext,
    text: TextRenderer,
    resources: RenderResources,
}

pub(super) enum GpuDrawError {
    Dxgi(Error),
    Render(String),
}

impl GpuDirect2D {
    pub(super) fn new(d3d_device: &ID3D11Device, height: u32) -> Result<Self, String> {
        // SAFETY: Single-threaded D2D1.1 factory on the owning UI thread.
        let factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|error| format!("创建 Direct2D 1.1 工厂失败：{error}"))?;
        let dxgi_device: IDXGIDevice = d3d_device
            .cast()
            .map_err(|error| format!("查询 IDXGIDevice 失败：{error}"))?;
        // SAFETY: `dxgi_device` comes from the live D3D11 device created with BGRA support.
        let d2d_device: ID2D1Device = unsafe { factory.CreateDevice(&dxgi_device) }
            .map_err(|error| format!("创建 Direct2D GPU 设备失败：{error}"))?;
        // SAFETY: Device context lives on the owning UI thread.
        let context: ID2D1DeviceContext =
            unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }
                .map_err(|error| format!("创建 Direct2D 设备上下文失败：{error}"))?;
        // SAFETY: Bicktop computes DIP-to-pixel scaling explicitly in `UiGeometry`.
        unsafe { context.SetDpi(96.0, 96.0) };
        let rt: ID2D1RenderTarget = context
            .cast()
            .map_err(|error| format!("转换 ID2D1RenderTarget 失败：{error}"))?;
        let text = TextRenderer::new()?;
        let resources = RenderResources::new(&rt, height.max(1))?;
        Ok(Self {
            _factory: factory,
            _d2d_device: d2d_device,
            context,
            text,
            resources,
        })
    }

    pub(super) fn resize(&mut self, height: u32) -> Result<(), String> {
        let rt: ID2D1RenderTarget = self
            .context
            .cast()
            .map_err(|error| format!("转换 ID2D1RenderTarget 失败：{error}"))?;
        self.resources.resize_height(&rt, height.max(1))
    }

    /// Renders `model` directly into `swap_chain` buffer 0 on the GPU and
    /// unconditionally detaches the target bitmap before returning so
    /// subsequent `ResizeBuffers` calls never fail with outstanding refs.
    pub(super) fn render_to_swap_chain(
        &mut self,
        d3d_device: &ID3D11Device,
        d3d_context: &ID3D11DeviceContext,
        swap_chain: &IDXGISwapChain1,
        model: &RenderModel<'_>,
        clear_before_draw: bool,
    ) -> Result<BackdropMotion, GpuDrawError> {
        // SAFETY: Buffer 0 is owned by the live swap chain.
        let back_surface: IDXGISurface =
            unsafe { swap_chain.GetBuffer(0) }.map_err(GpuDrawError::Dxgi)?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: `back_surface` shares this device and BGRA8 UNORM format.
        let target_bitmap = unsafe {
            self.context
                .CreateBitmapFromDxgiSurface(&back_surface, Some(&props))
        }
        .map_err(GpuDrawError::Dxgi)?;
        let rt: ID2D1RenderTarget = self.context.cast().map_err(GpuDrawError::Dxgi)?;

        // SAFETY: Paired SetTarget / BeginDraw / EndDraw / SetTarget(None) on UI thread.
        let draw_result = unsafe {
            self.context.SetTarget(&target_bitmap);
            self.context.BeginDraw();
            if clear_before_draw {
                self.context.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
            }
            let res = draw_model_to_target(&rt, &self.text, &mut self.resources, model, true);
            let end_res = self.context.EndDraw(None, None);
            self.context.SetTarget(None);
            (res, end_res)
        };
        drop(target_bitmap);
        drop(back_surface);

        let motion = match draw_result {
            (Ok(motion), Ok(())) => motion,
            (Err(err), _) => return Err(GpuDrawError::Render(err)),
            (Ok(_), Err(err)) => return Err(GpuDrawError::Dxgi(err)),
        };
        dump_frame_if_requested(d3d_device, d3d_context, swap_chain);
        Ok(motion)
    }
}

fn dump_frame_if_requested(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    swap_chain: &IDXGISwapChain1,
) {
    let Some(path_os) = std::env::var_os("BICKTOP_DUMP_FRAME_PATH") else {
        return;
    };
    let path = std::path::PathBuf::from(path_os);
    if path.exists() {
        return;
    }
    let Ok(back_buffer) = (unsafe { swap_chain.GetBuffer::<ID3D11Texture2D>(0) }) else {
        return;
    };
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { back_buffer.GetDesc(&mut desc) };
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Width: desc.Width,
        Height: desc.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    if unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }.is_err() {
        return;
    }
    let Some(staging) = staging else {
        return;
    };
    unsafe { context.CopyResource(&staging, &back_buffer) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.is_err() {
        return;
    }
    let row_bytes = desc.Width as usize * 4;
    let mut pixels = vec![0_u8; row_bytes * desc.Height as usize];
    let src = mapped.pData.cast::<u8>();
    let pitch = mapped.RowPitch as usize;
    for y in 0..desc.Height as usize {
        unsafe {
            std::ptr::copy_nonoverlapping(
                src.add(y * pitch),
                pixels.as_mut_ptr().add(y * row_bytes),
                row_bytes,
            );
        }
    }
    unsafe { context.Unmap(&staging, 0) };
    if let Ok(frame) = crate::render::Frame::from_bgra(desc.Width, desc.Height, pixels) {
        let tmp = path.with_extension("tmp.png");
        if crate::gfx::offscreen::write_png(&frame, &tmp).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}
