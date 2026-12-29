//! Real-time GPU Liquid Glass renderer using `IDXGIOutputDuplication` and a
//! runtime-compiled HLSL SM 5.0 pixel shader (`d3dcompiler_47.dll`).
//!
//! Renders true Liquid Glass Studio optics directly into the swap chain back
//! buffer with zero CPU pixel readback:
//! - Exact SDF rounded-rectangle geometry (supports `radius = 0 px` sharp prisms)
//! - 3D squircle bevel Snell refraction (IOR = 1.50) for panel AND <= 64 tiles
//! - Per-pixel 3-channel RGB chromatic dispersion
//! - Optional 9-tap circular disk frosted blur
//! - Schlick Fresnel grazing reflectance + dual opposing glare (`-42°` / `+138°`)
//! - 1.2 px micro-contrast outer contour so glass edges stay razor sharp
//! - Self-capture prevention via `WDA_EXCLUDEFROMCAPTURE` only while active

use std::ffi::c_void;
use std::ptr;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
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
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use windows::core::{Error, HRESULT, Interface, s, w};

use super::liquid_lens::BackdropMaterial;

const MAX_GPU_TILES: usize = 64;

const LIQUID_GLASS_HLSL: &str = r#"
Texture2D<float4> desktopTex : register(t0);
SamplerState linearSamp : register(s0);

cbuffer GlassParams : register(b0) {
    float4 panelRect;    // xy = panel origin screen px, zw = panel size px
    float4 monitorInfo;  // xy = monitor origin screen px, zw = monitor size px
    float4 optical1;     // x = cornerRadiusPx, y = bevelPx, z = refraction, w = dispersion
    float4 optical2;     // x = blurSigmaPx, y = glareIntensity, z = tileCount, w = tileBevelScale
    float4 tintColor;    // rgb = tint linear/srgb, a = tintOpacity
};

cbuffer TileRects : register(b1) {
    float4 tileBounds[64]; // xy = top-left px in panel, zw = size px
    float4 tileMeta[64];   // x = cornerRadiusPx
};

struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut vs_main(uint vid : SV_VertexID) {
    VSOut o;
    float2 uv = float2((vid << 1) & 2, vid & 2);
    o.uv = uv;
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

float roundedRectSdf(float2 p, float2 c, float2 h, float r) {
    float rr = clamp(r, 0.0, min(h.x, h.y));
    float2 q = abs(p - c) - h + rr;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rr;
}

// Physical 3D squircle surface height & Snell law ray deflection (IOR = 1.50).
float2 squircleOptics(float t) {
    if (t >= 1.0) return float2(0.0, 1.0);
    float tc = clamp(t, 0.0, 1.0);
    float u = 1.0 - tc;
    float u3 = u * u * u;
    float u4 = u * u3;
    float inner = max(1.0 - u4, 0.004);
    float h = pow(inner, 0.25);
    float slope = min(u3 / pow(inner, 0.75), 12.0);
    float thetaI = atan(slope * 1.15);
    float nz = clamp(cos(thetaI), 0.0, 1.0);
    float sinT = clamp(sin(thetaI) / 1.50, -0.999, 0.999);
    float delta = thetaI - asin(sinT);
    float depth = 0.35 + 0.65 * h;
    float mag = clamp(depth * tan(delta) / 1.4, 0.0, 1.0);
    return float2(mag, nz);
}

float3 sampleDesktop(float2 uv, float blurPx) {
    float2 uvc = clamp(uv, 0.0005, 0.9995);
    if (blurPx <= 0.15) {
        return desktopTex.SampleLevel(linearSamp, uvc, 0).rgb;
    }
    float2 texel = blurPx / max(monitorInfo.zw, float2(1.0, 1.0));
    float3 acc = desktopTex.SampleLevel(linearSamp, uvc, 0).rgb * 0.20;
    // 8-tap circular disk around center (9 taps total) for smooth frosted optics.
    static const float2 ring[8] = {
        float2( 1.0,  0.0), float2( 0.7071,  0.7071),
        float2( 0.0,  1.0), float2(-0.7071,  0.7071),
        float2(-1.0,  0.0), float2(-0.7071, -0.7071),
        float2( 0.0, -1.0), float2( 0.7071, -0.7071)
    };
    [unroll]
    for (int i = 0; i < 8; ++i) {
        float2 r1 = clamp(uvc + ring[i] * texel * 0.65, 0.0005, 0.9995);
        float2 r2 = clamp(uvc + ring[i] * texel * 1.15, 0.0005, 0.9995);
        acc += (desktopTex.SampleLevel(linearSamp, r1, 0).rgb +
                desktopTex.SampleLevel(linearSamp, r2, 0).rgb) * 0.05;
    }
    return acc;
}

float4 ps_main(VSOut input) : SV_Target {
    float2 p = input.pos.xy;
    float2 pSize = max(panelRect.zw, float2(1.0, 1.0));
    float2 pHalf = pSize * 0.5;
    float pRad = clamp(optical1.x, 0.0, min(pHalf.x, pHalf.y));
    float d = roundedRectSdf(p, pHalf, pHalf, pRad);
    if (d >= 0.5) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float edgeAA = saturate(0.5 - d);
    float insideD = max(-d, 0.0);
    float bevel = clamp(optical1.y, 4.0, max(min(pHalf.x, pHalf.y) - 1.0, 4.0));
    float refraction = max(optical1.z, 0.0);
    float dispersion = clamp(optical1.w, 0.0, 2.0);
    float blurPx = max(optical2.x, 0.0);
    float glareK = clamp(optical2.y, 0.0, 2.0);
    int tileCount = (int)clamp(optical2.z, 0.0, 64.0);

    float eps = 0.75;
    float2 grad = float2(0.0, 0.0);
    float mag = 0.0;
    float nz = 1.0;
    float t = 1.0;
    float localBevel = bevel;
    float localInside = insideD;
    float activeDeflectPx = 0.0;

    // 1. Panel outer squircle bevel.
    if (insideD < bevel) {
        t = clamp(insideD / bevel, 0.0, 1.0);
        float2 opt = squircleOptics(t);
        mag = opt.x;
        nz = opt.y;
        float gx = roundedRectSdf(p + float2(eps, 0.0), pHalf, pHalf, pRad)
                 - roundedRectSdf(p - float2(eps, 0.0), pHalf, pHalf, pRad);
        float gy = roundedRectSdf(p + float2(0.0, eps), pHalf, pHalf, pRad)
                 - roundedRectSdf(p - float2(0.0, eps), pHalf, pHalf, pRad);
        float glen = max(length(float2(gx, gy)), 1e-4);
        grad = float2(gx, gy) / glen;
        activeDeflectPx = mag * refraction * bevel * 1.65;
    }

    // 2. Per-tile convex glass lens droplets refracting live desktop pixels.
    for (int i = 0; i < tileCount; ++i) {
        float4 tb = tileBounds[i];
        if (p.x < tb.x || p.y < tb.y || p.x > tb.x + tb.z || p.y > tb.y + tb.w) {
            continue;
        }
        float2 tHalf = tb.zw * 0.5;
        float2 tCenter = tb.xy + tHalf;
        float tRad = clamp(tileMeta[i].x, 0.0, min(tHalf.x, tHalf.y));
        float td = roundedRectSdf(p, tCenter, tHalf, tRad);
        if (td >= 0.0) continue;
        float tInside = -td;
        float tBevel = clamp(bevel * optical2.w, 6.0, max(min(tHalf.x, tHalf.y) * 0.42, 6.0));
        if (tInside < tBevel) {
            float tt = clamp(tInside / tBevel, 0.0, 1.0);
            float2 topt = squircleOptics(tt);
            float tgx = roundedRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                      - roundedRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
            float tgy = roundedRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                      - roundedRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
            float tglen = max(length(float2(tgx, tgy)), 1e-4);
            float tDefl = topt.x * refraction * tBevel * 1.55;
            if (topt.x > mag * 0.85) {
                mag = topt.x;
                nz = topt.y;
                t = tt;
                localBevel = tBevel;
                localInside = tInside;
                grad = float2(tgx, tgy) / tglen;
                activeDeflectPx = tDefl;
            }
        }
    }

    // 3. Snell refraction + real 3-channel RGB chromatic dispersion.
    float2 screenPos = panelRect.xy + p;
    float2 monSize = max(monitorInfo.zw, float2(1.0, 1.0));
    float2 offsetPx = -grad * activeDeflectPx;
    float spread = clamp(0.22 * dispersion, 0.0, 0.45);
    float2 uvR = (screenPos + offsetPx * (1.0 - spread) - monitorInfo.xy) / monSize;
    float2 uvG = (screenPos + offsetPx - monitorInfo.xy) / monSize;
    float2 uvB = (screenPos + offsetPx * (1.0 + spread) - monitorInfo.xy) / monSize;

    float3 col;
    if (spread > 0.005 && activeDeflectPx > 0.25) {
        col.r = sampleDesktop(uvR, blurPx).r;
        col.g = sampleDesktop(uvG, blurPx).g;
        col.b = sampleDesktop(uvB, blurPx).b;
    } else {
        col = sampleDesktop(uvG, blurPx);
    }

    // 4. Subtle crystal tint wash across interior.
    float tintA = clamp(tintColor.a * 0.28, 0.0, 0.40);
    col = lerp(col, tintColor.rgb, tintA);

    // 5. Schlick Fresnel grazing reflectance + dual opposing glare (-42° / +138°).
    if (localInside < localBevel) {
        float fresnel = 0.04 + 0.96 * pow(saturate(1.0 - nz), 4.2);
        float2 L = float2(-0.743145, -0.669131);
        float n2len = sqrt(max(1.0 - nz * nz, 0.0));
        float2 n2 = grad * n2len;
        float dotPos = max(dot(n2, L), 0.0);
        float dotNeg = max(dot(-n2, L), 0.0);
        float falloff = pow(1.0 - t, 1.35);
        float glare = (pow(dotPos, 3.0) + 0.65 * pow(dotNeg, 3.2)) * falloff * glareK;
        float lip = saturate(1.0 - localInside / 2.2);
        float whiteGlow = saturate((fresnel * 0.34 + glare * 0.72 + lip * 0.26));
        col = lerp(col, float3(1.0, 1.0, 1.0), whiteGlow * 0.72);

        // Subtle cyan/champagne prismatic rim accent matching physical refraction.
        if (dispersion > 0.01) {
            float side = clamp(grad.x * 0.7071 - grad.y * 0.7071, -1.0, 1.0);
            float3 prism = (side >= 0.0) ? float3(1.0, 0.85, 0.58) : float3(0.56, 0.92, 1.0);
            float pw = pow(1.0 - t, 1.7) * fresnel * dispersion * 0.16 * max(pow(abs(side), 0.7), 0.2);
            col = lerp(col, prism, saturate(pw));
        }

        // Crisp 1.2 px dark micro-contrast outer contour so glass reads cleanly on white.
        if (insideD < 1.3) {
            float micro = 0.20 * (1.0 - insideD / 1.3);
            col = lerp(col, float3(0.04, 0.06, 0.08), micro);
        }
    }

    return float4(col * edgeAA, edgeAA);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct GlassParamsCbuf {
    panel_rect: [f32; 4],
    monitor_info: [f32; 4],
    optical1: [f32; 4],
    optical2: [f32; 4],
    tint_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TileRectsCbuf {
    bounds: [[f32; 4]; MAX_GPU_TILES],
    meta: [[f32; 4]; MAX_GPU_TILES],
}

type D3DCompileFn = unsafe extern "system" fn(
    p_src_data: *const u8,
    src_data_size: usize,
    p_source_name: *const i8,
    p_defines: *const c_void,
    p_include: *const c_void,
    p_entry_point: *const i8,
    p_target: *const i8,
    flags1: u32,
    flags2: u32,
    pp_code: *mut Option<ID3DBlob>,
    pp_error_msgs: *mut Option<ID3DBlob>,
) -> HRESULT;

pub(crate) fn set_window_exclude_from_capture(hwnd: HWND, exclude: bool) -> bool {
    let affinity = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    unsafe { SetWindowDisplayAffinity(hwnd, affinity) }.is_ok()
}

fn compile_hlsl(entry: &[u8], profile: &[u8]) -> Result<ID3DBlob, String> {
    let module = unsafe { LoadLibraryW(w!("d3dcompiler_47.dll")) }
        .map_err(|e| format!("无法加载 d3dcompiler_47.dll：{e}"))?;
    let proc = unsafe { GetProcAddress(module, s!("D3DCompile")) }
        .ok_or_else(|| "d3dcompiler_47.dll 缺少 D3DCompile 导出".to_owned())?;
    let d3d_compile: D3DCompileFn = unsafe { std::mem::transmute(proc) };
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let hr = unsafe {
        d3d_compile(
            LIQUID_GLASS_HLSL.as_ptr(),
            LIQUID_GLASS_HLSL.len(),
            c"liquid_glass.hlsl".as_ptr(),
            ptr::null(),
            ptr::null(),
            entry.as_ptr().cast(),
            profile.as_ptr().cast(),
            1 << 15, // D3DCOMPILE_OPTIMIZATION_LEVEL3
            0,
            &mut code,
            &mut errors,
        )
    };
    if hr.is_err() {
        let msg = errors
            .as_ref()
            .map(|blob| unsafe {
                let ptr = blob.GetBufferPointer().cast::<u8>();
                let len = blob.GetBufferSize();
                String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
            })
            .unwrap_or_else(|| Error::from(hr).to_string());
        return Err(format!("HLSL 编译失败：{msg}"));
    }
    code.ok_or_else(|| "HLSL 编译未返回字节码".to_owned())
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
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
        })
    }

    fn release_duplication(&mut self) {
        self.duplication = None;
        self.desktop_copy = None;
        self.desktop_srv = None;
        self.has_frame = false;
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

    fn acquire_desktop_frame(&mut self) -> Result<bool, String> {
        let Some(dupl) = self.duplication.as_ref() else {
            return Ok(false);
        };
        let timeout_ms = if self.has_frame { 0 } else { 32 };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe { dupl.AcquireNextFrame(timeout_ms, &mut info, &mut resource) } {
            Ok(()) => {
                let res = resource.ok_or_else(|| "AcquireNextFrame 未返回资源".to_owned());
                let copy_res = res.and_then(|r| {
                    let src: ID3D11Texture2D =
                        r.cast().map_err(|e| format!("转换桌面纹理失败：{e}"))?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe { src.GetDesc(&mut desc) };
                    let recreate = self.desktop_copy.as_ref().is_none_or(|tex| {
                        let mut cur = D3D11_TEXTURE2D_DESC::default();
                        unsafe { tex.GetDesc(&mut cur) };
                        cur.Width != desc.Width
                            || cur.Height != desc.Height
                            || cur.Format != desc.Format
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
                });
                let _ = unsafe { dupl.ReleaseFrame() };
                copy_res?;
                Ok(self.has_frame)
            }
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok(self.has_frame),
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

    pub(super) fn render_backdrop(
        &mut self,
        hwnd: HWND,
        panel_insets: (i32, i32),
        swap_chain: &IDXGISwapChain1,
        width: u32,
        height: u32,
        material: &BackdropMaterial,
    ) -> Result<bool, String> {
        self.ensure_duplication(hwnd)?;
        if !self.acquire_desktop_frame()? {
            return Ok(false);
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
                0.45,
            ],
            tint_color: [
                material.tint_rgb[0],
                material.tint_rgb[1],
                material.tint_rgb[2],
                material.tint_opacity,
            ],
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

            // Cleanly unbind RTV & SRV before Direct2D draws overlays or ResizeBuffers runs.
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
/// mode switch or drop.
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

    pub(super) fn try_render(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        swap_chain: &IDXGISwapChain1,
        width: u32,
        height: u32,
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
