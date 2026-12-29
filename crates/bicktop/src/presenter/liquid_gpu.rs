//! Real-time GPU Liquid Glass renderer using `IDXGIOutputDuplication` and a
//! runtime-compiled HLSL SM 5.0 pixel shader (`d3dcompiler_47.dll`).
//!
//! Renders true Liquid Glass Studio optics directly into the swap chain back
//! buffer with zero CPU pixel readback, live motion-aware refraction sweeps,
//! and lightweight desktop-change polling for video/motion behind idle glass.

use std::ptr;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE,
    D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter,
    IDXGIDevice, IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use windows::core::Interface;

use super::liquid_lens::BackdropMaterial;
use super::liquid_shader::{
    GlassParamsCbuf, MAX_GPU_TILES, TileRectsCbuf, blob_bytes, compile_hlsl,
};
use crate::render::BackdropMotion;

pub(crate) fn set_window_exclude_from_capture(hwnd: HWND, exclude: bool) -> bool {
    let affinity = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    unsafe { SetWindowDisplayAffinity(hwnd, affinity) }.is_ok()
}

pub(super) struct LiveLiquidGlassRenderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb_params: ID3D11Buffer,
    cb_tiles: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend_state: ID3D11BlendState,
    raster_state: ID3D11RasterizerState,
    duplication: Option<IDXGIOutputDuplication>,
    desktop_copy: Option<ID3D11Texture2D>,
    desktop_srv: Option<ID3D11ShaderResourceView>,
    monitor_rect: RECT,
    has_frame: bool,
    fresh_frame_cached: bool,
}

impl LiveLiquidGlassRenderer {
    pub(super) fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
    ) -> Result<Self, String> {
        let vs_blob = compile_hlsl(b"vs_main\0", b"vs_5_0\0")?;
        let ps_blob = compile_hlsl(b"ps_main\0", b"ps_5_0\0")?;

        let mut vs = None;
        unsafe { device.CreateVertexShader(blob_bytes(&vs_blob), None, Some(&mut vs)) }
            .map_err(|e| format!("创建液态玻璃 VS 失败：{e}"))?;
        let vs = vs.ok_or_else(|| "CreateVertexShader 未返回对象".to_owned())?;

        let mut ps = None;
        unsafe { device.CreatePixelShader(blob_bytes(&ps_blob), None, Some(&mut ps)) }
            .map_err(|e| format!("创建液态玻璃 PS 失败：{e}"))?;
        let ps = ps.ok_or_else(|| "CreatePixelShader 未返回对象".to_owned())?;

        let cb_params = create_dynamic_cbuf(device, std::mem::size_of::<GlassParamsCbuf>() as u32)?;
        let cb_tiles = create_dynamic_cbuf(device, std::mem::size_of::<TileRectsCbuf>() as u32)?;

        let samp_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut sampler = None;
        unsafe { device.CreateSamplerState(&samp_desc, Some(&mut sampler)) }
            .map_err(|e| format!("创建采样器失败：{e}"))?;
        let sampler = sampler.ok_or_else(|| "CreateSamplerState 未返回对象".to_owned())?;

        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: false.into(),
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut blend_state = None;
        unsafe { device.CreateBlendState(&blend_desc, Some(&mut blend_state)) }
            .map_err(|e| format!("创建混合状态失败：{e}"))?;
        let blend_state = blend_state.ok_or_else(|| "CreateBlendState 未返回对象".to_owned())?;

        let raster_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let mut raster_state = None;
        unsafe { device.CreateRasterizerState(&raster_desc, Some(&mut raster_state)) }
            .map_err(|e| format!("创建光栅化状态失败：{e}"))?;
        let raster_state =
            raster_state.ok_or_else(|| "CreateRasterizerState 未返回对象".to_owned())?;

        Ok(Self {
            device: device.clone(),
            context: context.clone(),
            vs,
            ps,
            cb_params,
            cb_tiles,
            sampler,
            blend_state,
            raster_state,
            duplication: None,
            desktop_copy: None,
            desktop_srv: None,
            monitor_rect: RECT::default(),
            has_frame: false,
            fresh_frame_cached: false,
        })
    }

    fn release_duplication(&mut self) {
        self.duplication = None;
        self.desktop_copy = None;
        self.desktop_srv = None;
        self.has_frame = false;
        self.fresh_frame_cached = false;
    }

    fn ensure_duplication(&mut self, hwnd: HWND) -> Result<(), String> {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { !GetMonitorInfoW(monitor, &mut mi).as_bool() } {
            return Err("无法获取窗口所在显示器信息".to_owned());
        }
        if self.duplication.is_some()
            && self.monitor_rect.left == mi.rcMonitor.left
            && self.monitor_rect.top == mi.rcMonitor.top
            && self.monitor_rect.right == mi.rcMonitor.right
            && self.monitor_rect.bottom == mi.rcMonitor.bottom
        {
            return Ok(());
        }
        self.release_duplication();

        let dxgi_device: IDXGIDevice = self
            .device
            .cast()
            .map_err(|e| format!("查询 IDXGIDevice 失败：{e}"))?;
        let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter() }
            .map_err(|e| format!("获取 DXGI 适配器失败：{e}"))?;

        let mut matched: Option<(IDXGIOutput, RECT)> = None;
        let mut index = 0_u32;
        while let Ok(output) = unsafe { adapter.EnumOutputs(index) } {
            index += 1;
            if let Ok(desc) = unsafe { output.GetDesc() } {
                let r = desc.DesktopCoordinates;
                if r.left == mi.rcMonitor.left && r.top == mi.rcMonitor.top {
                    matched = Some((output, r));
                    break;
                }
                if matched.is_none() {
                    matched = Some((output, r));
                }
            }
        }
        let (output, rect) = matched.ok_or_else(|| "未找到匹配的 DXGI 显示输出".to_owned())?;
        let output1: IDXGIOutput1 = output
            .cast()
            .map_err(|e| format!("显示输出不支持 IDXGIOutput1：{e}"))?;
        let dupl = unsafe { output1.DuplicateOutput(&self.device) }
            .map_err(|e| format!("创建桌面复制 (DuplicateOutput) 失败：{e}"))?;
        self.duplication = Some(dupl);
        self.monitor_rect = rect;
        Ok(())
    }

    fn copy_acquired_resource(&mut self, resource: IDXGIResource) -> Result<(), String> {
        let src: ID3D11Texture2D = resource
            .cast()
            .map_err(|e| format!("转换桌面纹理失败：{e}"))?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut desc) };
        let recreate = self.desktop_copy.as_ref().is_none_or(|tex| {
            let mut cur = D3D11_TEXTURE2D_DESC::default();
            unsafe { tex.GetDesc(&mut cur) };
            cur.Width != desc.Width || cur.Height != desc.Height || cur.Format != desc.Format
        });
        if recreate {
            let copy_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: desc.SampleDesc,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            unsafe {
                self.device
                    .CreateTexture2D(&copy_desc, None, Some(&mut tex))
            }
            .map_err(|e| format!("创建桌面复制纹理失败：{e}"))?;
            let tex = tex.ok_or_else(|| "CreateTexture2D 未返回纹理".to_owned())?;
            let mut srv = None;
            unsafe {
                self.device
                    .CreateShaderResourceView(&tex, None, Some(&mut srv))
            }
            .map_err(|e| format!("创建桌面 SRV 失败：{e}"))?;
            self.desktop_copy = Some(tex);
            self.desktop_srv = srv;
        }
        if let Some(dst) = self.desktop_copy.as_ref() {
            unsafe { self.context.CopyResource(dst, &src) };
            self.has_frame = true;
        }
        Ok(())
    }

    fn acquire_desktop_frame(&mut self, timeout_ms: u32) -> Result<(bool, bool), String> {
        let Some(dupl) = self.duplication.clone() else {
            return Ok((false, false));
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe { dupl.AcquireNextFrame(timeout_ms, &mut info, &mut resource) } {
            Ok(()) => {
                let updated = !self.has_frame
                    || info.LastPresentTime != 0
                    || info.TotalMetadataBufferSize > 0;
                let copy_res = match resource {
                    Some(res) => self.copy_acquired_resource(res),
                    None => Err("AcquireNextFrame 未返回资源".to_owned()),
                };
                let _ = unsafe { dupl.ReleaseFrame() };
                copy_res?;
                Ok((self.has_frame, updated))
            }
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok((self.has_frame, false)),
            Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                self.release_duplication();
                Err("桌面复制访问丢失".to_owned())
            }
            Err(err) => {
                self.release_duplication();
                Err(format!("桌面帧采集失败：{err}"))
            }
        }
    }

    pub(super) fn poll_desktop_frame_changed(&mut self, hwnd: HWND) -> bool {
        if self.ensure_duplication(hwnd).is_err() {
            return false;
        }
        match self.acquire_desktop_frame(0) {
            Ok((has_frame, updated)) if has_frame && updated => {
                self.fresh_frame_cached = true;
                true
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_backdrop(
        &mut self,
        hwnd: HWND,
        panel_insets: (i32, i32),
        swap_chain: &IDXGISwapChain1,
        width: u32,
        height: u32,
        material: &BackdropMaterial,
        motion: BackdropMotion,
    ) -> Result<bool, String> {
        self.ensure_duplication(hwnd)?;
        if self.fresh_frame_cached && self.has_frame {
            self.fresh_frame_cached = false;
        } else {
            let timeout_ms = if self.has_frame { 0 } else { 32 };
            let (has_frame, _) = self.acquire_desktop_frame(timeout_ms)?;
            if !has_frame {
                return Ok(false);
            }
        }
        let Some(srv) = self.desktop_srv.as_ref() else {
            return Ok(false);
        };

        let mut win_rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err() {
            return Ok(false);
        }
        let panel_origin_x = (win_rect.left + panel_insets.0) as f32;
        let panel_origin_y = (win_rect.top + panel_insets.1) as f32;
        let mon_w = (self.monitor_rect.right - self.monitor_rect.left).max(1) as f32;
        let mon_h = (self.monitor_rect.bottom - self.monitor_rect.top).max(1) as f32;
        let tile_count = material.tile_lenses.len().min(MAX_GPU_TILES);

        let params = GlassParamsCbuf {
            panel_rect: [panel_origin_x, panel_origin_y, width as f32, height as f32],
            monitor_info: [
                self.monitor_rect.left as f32,
                self.monitor_rect.top as f32,
                mon_w,
                mon_h,
            ],
            optical1: [
                material.corner_radius_px.max(0.0),
                material.bevel_px.max(4.0),
                material.refraction.max(0.0),
                material.dispersion.max(0.0),
            ],
            optical2: [
                material.blur_sigma.max(0.0),
                material.glare_intensity.max(0.0),
                tile_count as f32,
                0.0,
            ],
            tint_color: [
                material.tint_rgb[0],
                material.tint_rgb[1],
                material.tint_rgb[2],
                material.tint_opacity,
            ],
            tile_optical1: [
                material.tile_bevel_px.max(4.0),
                material.tile_refraction.max(0.0),
                material.tile_dispersion.max(0.0),
                material.tile_blur_sigma.max(0.0),
            ],
            tile_optical2: [
                material.tile_glare_intensity.max(0.0),
                material.tile_tint_opacity.clamp(0.0, 1.0),
                0.0,
                0.0,
            ],
            motion_info: [motion.offset_y, motion.scale, 0.0, 0.0],
        };
        write_cbuf(&self.context, &self.cb_params, &params)?;

        let mut tiles = TileRectsCbuf {
            bounds: [[0.0; 4]; MAX_GPU_TILES],
            meta: [[0.0; 4]; MAX_GPU_TILES],
        };
        for (i, t) in material.tile_lenses.iter().take(MAX_GPU_TILES).enumerate() {
            tiles.bounds[i] = [t.x, t.y, t.w, t.h];
            tiles.meta[i] = [t.radius_px, 0.0, 0.0, 0.0];
        }
        write_cbuf(&self.context, &self.cb_tiles, &tiles)?;

        let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
            .map_err(|e| format!("获取交换链后台缓冲失败：{e}"))?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe {
            self.device
                .CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))
        }
        .map_err(|e| format!("创建液态玻璃 RTV 失败：{e}"))?;
        let rtv = rtv.ok_or_else(|| "CreateRenderTargetView 未返回对象".to_owned())?;

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        unsafe {
            self.context
                .OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.context
                .OMSetBlendState(Some(&self.blend_state), None, u32::MAX);
            self.context.RSSetState(Some(&self.raster_state));
            self.context.RSSetViewports(Some(&[vp]));
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vs, None);
            self.context.PSSetShader(&self.ps, None);
            self.context.PSSetConstantBuffers(
                0,
                Some(&[Some(self.cb_params.clone()), Some(self.cb_tiles.clone())]),
            );
            self.context
                .PSSetShaderResources(0, Some(&[Some(srv.clone())]));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.context.Draw(3, 0);

            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.PSSetSamplers(0, Some(&[None]));
            self.context.OMSetRenderTargets(None, None);
        }
        drop(rtv);
        drop(back_buffer);
        Ok(true)
    }
}

fn create_dynamic_cbuf(device: &ID3D11Device, byte_width: u32) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buf = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buf)) }
        .map_err(|e| format!("创建常量缓冲失败：{e}"))?;
    buf.ok_or_else(|| "CreateBuffer 未返回对象".to_owned())
}

fn write_cbuf<T: Copy>(
    context: &ID3D11DeviceContext,
    buf: &ID3D11Buffer,
    value: &T,
) -> Result<(), String> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }
        .map_err(|e| format!("映射常量缓冲失败：{e}"))?;
    unsafe {
        ptr::copy_nonoverlapping(
            (value as *const T).cast::<u8>(),
            mapped.pData.cast::<u8>(),
            std::mem::size_of::<T>(),
        );
        context.Unmap(buf, 0);
    }
    Ok(())
}

/// Manages the lifecycle of `LiveLiquidGlassRenderer`, `WDA_EXCLUDEFROMCAPTURE`,
/// and the active `BackdropMaterial` on a `Presenter`, restoring `WDA_NONE` on
/// mode switch, hide, or drop.
pub(super) struct LiveLiquidState {
    hwnd: HWND,
    panel_insets: (i32, i32),
    material: Option<BackdropMaterial>,
    renderer: Option<LiveLiquidGlassRenderer>,
    exclude_from_capture: bool,
    init_failed: bool,
}

impl LiveLiquidState {
    pub(super) fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            panel_insets: (0, 0),
            material: None,
            renderer: None,
            exclude_from_capture: false,
            init_failed: false,
        }
    }

    pub(super) fn set_panel_insets(&mut self, left: i32, top: i32) {
        self.panel_insets = (left, top);
    }

    pub(super) fn set_exclude(&mut self, exclude: bool) {
        if self.exclude_from_capture != exclude {
            set_window_exclude_from_capture(self.hwnd, exclude);
            self.exclude_from_capture = exclude;
        }
    }

    pub(super) fn set_material(&mut self, material: Option<&BackdropMaterial>) {
        let wants_liquid = material.is_some_and(|m| m.is_liquid);
        if !wants_liquid {
            self.set_exclude(false);
            self.renderer = None;
            self.init_failed = false;
        }
        self.material = material.cloned();
    }

    pub(super) fn release_duplication_and_affinity(&mut self) {
        self.set_exclude(false);
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.release_duplication();
        }
    }

    pub(super) fn poll_desktop_changed(&mut self) -> bool {
        if !self.exclude_from_capture || self.material.as_ref().is_none_or(|m| !m.is_liquid) {
            return false;
        }
        self.renderer
            .as_mut()
            .is_some_and(|renderer| renderer.poll_desktop_frame_changed(self.hwnd))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_render(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        swap_chain: &IDXGISwapChain1,
        width: u32,
        height: u32,
        motion: BackdropMotion,
    ) -> bool {
        let Some(material) = self.material.clone() else {
            self.set_exclude(false);
            return false;
        };
        if !material.is_liquid || self.init_failed {
            self.set_exclude(false);
            return false;
        }
        if !self.exclude_from_capture {
            if !set_window_exclude_from_capture(self.hwnd, true) {
                self.init_failed = true;
                crate::logging::event("backdrop.liquid.affinity.failed", &[]);
                return false;
            }
            self.exclude_from_capture = true;
        }
        if self.renderer.is_none() {
            match LiveLiquidGlassRenderer::new(device, context) {
                Ok(r) => self.renderer = Some(r),
                Err(err) => {
                    eprintln!("GPU Liquid Glass shader unavailable: {err}");
                    crate::logging::event("backdrop.liquid.shader.failed", &[]);
                    self.init_failed = true;
                    self.set_exclude(false);
                    return false;
                }
            }
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        match renderer.render_backdrop(
            self.hwnd,
            self.panel_insets,
            swap_chain,
            width,
            height,
            &material,
            motion,
        ) {
            Ok(drawn) => {
                if !drawn {
                    self.set_exclude(false);
                }
                drawn
            }
            Err(err) => {
                eprintln!("GPU Liquid Glass frame failed: {err}");
                crate::logging::event("backdrop.liquid.dupl.failed", &[]);
                self.set_exclude(false);
                false
            }
        }
    }
}

impl Drop for LiveLiquidState {
    fn drop(&mut self) {
        if self.exclude_from_capture {
            set_window_exclude_from_capture(self.hwnd, false);
            self.exclude_from_capture = false;
        }
    }
}
