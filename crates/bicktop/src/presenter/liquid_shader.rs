//! HLSL SM 5.0 shader source, constant-buffer layouts, and runtime compiler
//! for the real-time GPU Liquid Glass renderer.

use std::ffi::c_void;
use std::ptr;

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{Error, HRESULT, s, w};

pub(super) const MAX_GPU_TILES: usize = 64;

pub(super) const LIQUID_GLASS_HLSL: &str = r#"
Texture2D<float4> desktopTex : register(t0);
SamplerState linearSamp : register(s0);

cbuffer GlassParams : register(b0) {
    float4 panelRect;     // xy = panel origin screen px, zw = panel size px
    float4 monitorInfo;   // xy = monitor origin screen px, zw = monitor size px
    float4 optical1;      // x = cornerRadiusPx, y = bevelPx, z = refraction, w = dispersion
    float4 optical2;      // x = blurSigmaPx, y = glareIntensity, z = tileCount, w = unused
    float4 tintColor;     // rgb = tint color, a = panel tintOpacity
    float4 tileOptical1;  // x = tileBevelPx, y = tileRefraction, z = tileDispersion, w = tileBlurPx
    float4 tileOptical2;  // x = tileGlare, y = tileTintOpacity, z = pivotY, w = unused
    float4 motionInfo;    // x = offsetYPx, y = scaleX, z = scaleY, w = opticalBoost
    float4 dragBounds;    // xy = top-left px in panel, zw = size px (0 when inactive)
    float4 dragParams;    // x = cornerRadiusPx, y = tensionMode, z = smoothKPx, w = mergeActive
    float4 flowParams;    // x = active, y = frontU, z = crestU, w = crestSigma
    float4 flowWave;      // x = crestAmp, y = meanG, z = meniscusAmp, w = phase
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

// Smooth interior SDF used for bevel normals so thick bevels (`bevel > radius`)
// bend smoothly around rounded corners without a 45-degree triangular crease.
// For sharp `r <= 0.5` prisms, keeps exact `max(q.x, q.y)` for crisp miters.
float smoothRectSdf(float2 p, float2 c, float2 h, float r) {
    float rr = clamp(r, 0.0, min(h.x, h.y));
    float2 q = abs(p - c) - h + rr;
    float m;
    if (rr > 0.5) {
        float k = max(rr * 0.55, 6.0);
        float s = max(k - abs(q.x - q.y), 0.0);
        m = max(q.x, q.y) + 0.25 * s * s / k;
    } else {
        m = max(q.x, q.y);
    }
    return length(max(q, 0.0)) + min(m, 0.0) - rr;
}

float sminPoly(float a, float b, float k) {
    float kk = max(k, 1e-4);
    float h = max(kk - abs(a - b), 0.0) / kk;
    return min(a, b) - h * h * kk * 0.25;
}

float smaxPoly(float a, float b, float k) {
    return -sminPoly(-a, -b, k);
}

float evalFlowFrontY(float x, float2 pSize) {
    float nx = (x / max(pSize.x, 1.0)) * 2.0 - 1.0;
    float meniscusPx = flowWave.z * pSize.y * 0.042
        * (cos(nx * 1.5707963) - 0.50 + 0.12 * sin(nx * 3.1415926 + flowWave.w * 6.0));
    return (1.0 - flowParams.y) * pSize.y - meniscusPx;
}

float evalPanelSdf(float2 q, float2 pHalf, float2 pSize, float pRad, bool useSmooth) {
    float dP = useSmooth ? smoothRectSdf(q, pHalf, pHalf, pRad) : roundedRectSdf(q, pHalf, pHalf, pRad);
    if (flowParams.x > 0.5 && flowParams.y < 0.999) {
        float frontY = evalFlowFrontY(q.x, pSize);
        float frontCornerK = max(min(pSize.x, pSize.y) * 0.08 * flowWave.z, 1.0);
        return smaxPoly(dP, frontY - q.y, frontCornerK);
    }
    return dP;
}

float evalRepelPair(
    float2 q,
    float2 tC,
    float2 tH,
    float tR,
    float2 dC,
    float2 dH,
    float dR,
    float smoothK,
    bool useSmooth,
    out float repelFactor,
    out bool isDragged
) {
    float td = useSmooth ? smoothRectSdf(q, tC, tH, tR) : roundedRectSdf(q, tC, tH, tR);
    float dd = useSmooth ? smoothRectSdf(q, dC, dH, dR) : roundedRectSdf(q, dC, dH, dR);
    float rTile = smoothstep(smoothK * 1.15, -smoothK * 0.25, dd);
    float rDrag = smoothstep(smoothK * 1.15, -smoothK * 0.25, td);
    float effT = td + rTile * smoothK * 0.34;
    float effD = dd + rDrag * smoothK * 0.26;
    isDragged = (effD <= effT);
    repelFactor = isDragged ? rDrag : rTile;
    return min(effT, effD);
}

float evalTensionPair(
    float2 q,
    float2 tC,
    float2 tH,
    float tR,
    float2 dC,
    float2 dH,
    float dR,
    float smoothK,
    float kMerge,
    float fuseBlend,
    bool useSmooth
) {
    float td = useSmooth ? smoothRectSdf(q, tC, tH, tR) : roundedRectSdf(q, tC, tH, tR);
    float dd = useSmooth ? smoothRectSdf(q, dC, dH, dR) : roundedRectSdf(q, dC, dH, dR);
    float rTile = smoothstep(smoothK * 1.15, -smoothK * 0.25, dd);
    float rDrag = smoothstep(smoothK * 1.15, -smoothK * 0.25, td);
    float effT = td + rTile * smoothK * 0.24;
    float effD = dd + rDrag * smoothK * 0.16;
    float repelled = min(effT, effD);
    float fused = sminPoly(td, dd, kMerge);
    return lerp(repelled, fused, fuseBlend);
}

// Physical 3D squircle surface height & Snell law ray deflection.
// `ior = 1.0 + refraction * 0.45` so high settings match Liquid Glass Studio extremes.
float2 squircleOptics(float t, float refraction) {
    if (t >= 1.0) return float2(0.0, 1.0);
    float tc = clamp(t, 0.0, 1.0);
    float u = 1.0 - tc;
    float u3 = u * u * u;
    float u4 = u * u3;
    float inner = max(1.0 - u4, 0.003);
    float h = pow(inner, 0.25);
    float slope = min(u3 / pow(inner, 0.75), 18.0);
    float thetaI = atan(slope * 1.45);
    float nz = clamp(cos(thetaI), 0.0, 1.0);
    float ior = max(1.0 + max(refraction, 0.0) * 0.45, 1.001);
    float sinT = clamp(sin(thetaI) / ior, -0.999, 0.999);
    float delta = thetaI - asin(sinT);
    float depth = 0.30 + 0.70 * h;
    float mag = clamp(depth * tan(delta) * 0.85, 0.0, 2.2);
    return float2(mag, nz);
}

float3 sampleDesktop5(float2 uv, float blurPx) {
    float2 uvc = clamp(uv, 0.0005, 0.9995);
    if (blurPx <= 0.15) {
        return desktopTex.SampleLevel(linearSamp, uvc, 0).rgb;
    }
    float2 texel = blurPx / max(monitorInfo.zw, float2(1.0, 1.0));
    float3 acc = desktopTex.SampleLevel(linearSamp, uvc, 0).rgb * 0.28;
    acc += desktopTex.SampleLevel(linearSamp, clamp(uvc + float2( texel.x,  0.0), 0.0005, 0.9995), 0).rgb * 0.18;
    acc += desktopTex.SampleLevel(linearSamp, clamp(uvc + float2(-texel.x,  0.0), 0.0005, 0.9995), 0).rgb * 0.18;
    acc += desktopTex.SampleLevel(linearSamp, clamp(uvc + float2( 0.0,  texel.y), 0.0005, 0.9995), 0).rgb * 0.18;
    acc += desktopTex.SampleLevel(linearSamp, clamp(uvc + float2( 0.0, -texel.y), 0.0005, 0.9995), 0).rgb * 0.18;
    return acc;
}

float3 sampleDesktop9(float2 uv, float blurPx) {
    float2 uvc = clamp(uv, 0.0005, 0.9995);
    if (blurPx <= 0.15) {
        return desktopTex.SampleLevel(linearSamp, uvc, 0).rgb;
    }
    float2 texel = blurPx / max(monitorInfo.zw, float2(1.0, 1.0));
    float3 acc = desktopTex.SampleLevel(linearSamp, uvc, 0).rgb * 0.20;
    static const float2 ring[8] = {
        float2( 1.0,  0.0), float2( 0.7071,  0.7071),
        float2( 0.0,  1.0), float2(-0.7071,  0.7071),
        float2(-1.0,  0.0), float2(-0.7071, -0.7071),
        float2( 0.0, -1.0), float2( 0.7071, -0.7071)
    };
    [unroll]
    for (int i = 0; i < 8; ++i) {
        float2 r1 = clamp(uvc + ring[i] * texel * 0.65, 0.0005, 0.9995);
        float2 r2 = clamp(uvc + ring[i] * texel * 1.20, 0.0005, 0.9995);
        acc += (desktopTex.SampleLevel(linearSamp, r1, 0).rgb +
                desktopTex.SampleLevel(linearSamp, r2, 0).rgb) * 0.05;
    }
    return acc;
}

// 6-band physical spectral dispersion with RGB weights summing strictly to (1,1,1)
// so neutral whites stay clean while high-contrast edges split into rich rainbow caustics.
float3 sampleSpectral(float2 basePos, float2 offsetPx, float spread, float blurPx, bool fastSpectral) {
    static const float shifts[6] = { -1.00, -0.58, -0.14, 0.30, 0.72, 1.12 };
    static const float3 weights[6] = {
        float3(0.42, 0.02, 0.00), // Red
        float3(0.38, 0.22, 0.00), // Amber
        float3(0.14, 0.42, 0.06), // Green
        float3(0.02, 0.26, 0.26), // Cyan
        float3(0.00, 0.08, 0.40), // Blue
        float3(0.04, 0.00, 0.28)  // Violet
    };
    float2 monSize = max(monitorInfo.zw, float2(1.0, 1.0));
    float3 acc = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int i = 0; i < 6; ++i) {
        float2 uv = (basePos + offsetPx * (1.0 + shifts[i] * spread) - monitorInfo.xy) / monSize;
        if (fastSpectral) {
            acc += desktopTex.SampleLevel(linearSamp, clamp(uv, 0.0005, 0.9995), 0).rgb * weights[i];
        } else {
            acc += sampleDesktop5(uv, blurPx) * weights[i];
        }
    }
    return acc;
}

float4 ps_main(VSOut input) : SV_Target {
    float2 p = input.pos.xy;
    float2 pSize = max(panelRect.zw, float2(1.0, 1.0));
    float2 pHalf = pSize * 0.5;
    float pRad = clamp(optical1.x, 0.0, min(pHalf.x, pHalf.y));
    bool flowActive = (flowParams.x > 0.5);
    float flowFrontY = flowActive ? evalFlowFrontY(p.x, pSize) : -1e5;
    float d = evalPanelSdf(p, pHalf, pSize, pRad, false);
    if (d >= 0.5) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    // Volume-conserving liquid wave thickness H(u) and analytic slope dH/du.
    float flowThickness = 1.0;
    float flowCrestG = 0.0;
    float flowCrestAmp = 0.0;
    float flowDHdu = 0.0;
    float flowSlopeX = 0.0;
    if (flowActive) {
        float uY = saturate(1.0 - p.y / pSize.y);
        float crestU = flowParams.z;
        float sigma = max(flowParams.w, 0.06);
        flowCrestAmp = saturate(flowWave.x);
        float meanG = flowWave.y;
        float z = (uY - crestU) / sigma;
        flowCrestG = exp(-0.5 * z * z);
        float peakScale = 0.95;
        float deltaH = flowCrestAmp * peakScale * (flowCrestG - meanG);
        flowThickness = clamp(1.0 + deltaH, 0.52, 2.05);
        flowDHdu = -flowCrestAmp * peakScale * flowCrestG * z / sigma;
        float nx = (p.x / pSize.x) * 2.0 - 1.0;
        flowSlopeX = flowWave.z * flowCrestG * flowCrestAmp * 0.35 * sin(nx * 1.5707963);
    }

    float edgeAA = saturate(0.5 - d);
    float insideD = max(-d, 0.0);
    float opticalBoost = saturate(motionInfo.w);
    float baseBevel = optical1.y * (1.0 + 0.28 * opticalBoost);
    float baseRefr = optical1.z * (1.0 + 0.35 * opticalBoost);
    float baseDisp = optical1.w * (1.0 + 0.25 * opticalBoost);
    if (flowActive) {
        baseBevel *= clamp(flowThickness, 0.58, 1.85);
        baseRefr *= clamp(flowThickness * (1.0 + 0.25 * flowCrestAmp * flowCrestG), 0.45, 2.45);
        baseDisp *= clamp(0.65 + 0.55 * flowThickness + 0.30 * abs(flowDHdu) * 0.25, 0.45, 2.6);
    }
    float bevel = clamp(baseBevel, 4.0, max(min(pHalf.x, pHalf.y) - 1.0, 4.0));
    float refraction = max(baseRefr, 0.0);
    float dispersion = clamp(baseDisp, 0.0, 10.0);
    float blurPx = max(optical2.x, 0.0);
    float glareK = clamp(optical2.y, 0.0, 3.0);
    int tileCount = (int)clamp(optical2.z, 0.0, 64.0);

    float eps = 0.75;
    float2 grad = float2(0.0, 0.0);
    float mag = 0.0;
    float nz = 1.0;
    float t = 1.0;
    float localBevel = bevel;
    float localInside = insideD;
    float activeDeflectPx = 0.0;
    float activeDispersion = dispersion;
    float activeBlur = blurPx;
    float activeGlare = glareK;
    float activeTintOpacity = tintColor.a;

    // 1. Panel outer squircle bevel (includes curved meniscus front during Flow).
    if (insideD < bevel) {
        t = clamp(insideD / bevel, 0.0, 1.0);
        float2 opt = squircleOptics(t, refraction);
        mag = opt.x;
        nz = opt.y;
        float gx = evalPanelSdf(p + float2(eps, 0.0), pHalf, pSize, pRad, true)
                 - evalPanelSdf(p - float2(eps, 0.0), pHalf, pSize, pRad, true);
        float gy = evalPanelSdf(p + float2(0.0, eps), pHalf, pSize, pRad, true)
                 - evalPanelSdf(p - float2(0.0, eps), pHalf, pSize, pRad, true);
        float glen = max(length(float2(gx, gy)), 1e-4);
        grad = float2(gx, gy) / glen;
        activeDeflectPx = mag * bevel * (0.95 + 0.65 * refraction);
    }

    // 2. Per-tile convex glass lens droplets with independent optical parameters,
    //    deforming border contour, and soft outer drop shadow.
    float tileFlowScale = flowActive ? lerp(1.0, flowThickness, 0.55) : 1.0;
    float tBevelCfg = max(tileOptical1.x * (1.0 + 0.28 * opticalBoost) * clamp(tileFlowScale, 0.65, 1.75), 4.0);
    float tRefrCfg = max(tileOptical1.y * (1.0 + 0.35 * opticalBoost) * clamp(tileFlowScale, 0.60, 1.90), 0.0);
    float tDispCfg = clamp(tileOptical1.z * (1.0 + 0.25 * opticalBoost) * clamp(tileFlowScale, 0.65, 1.80), 0.0, 10.0);
    float tBlurCfg = max(tileOptical1.w, 0.0);
    float tGlareCfg = clamp(tileOptical2.x, 0.0, 3.0);
    float tTintCfg = clamp(tileOptical2.y, 0.0, 1.0);

    float tileSdf = 1e6;
    float tileAA = 0.0;
    float tileInsideD = 0.0;
    float tileShadow = 0.0;
    float2 tileGrad = float2(0.0, 0.0);
    float tileMag = 0.0;
    float tileNz = 1.0;
    float tileT = 1.0;
    float tileBevel = tBevelCfg;
    float tileDeflectPx = 0.0;
    float tileDisp = tDispCfg;
    float tileBlur = tBlurCfg;
    float tileGlare = tGlareCfg;
    float tileTintOpacity = tTintCfg;

    bool hasDrag = (dragBounds.z > 0.5 && dragBounds.w > 0.5);
    float shadowPad = 9.0;
    if (!hasDrag) {
        for (int i = 0; i < tileCount; ++i) {
            float4 tb = tileBounds[i];
            if (p.x < tb.x - shadowPad || p.y < tb.y - shadowPad || p.x > tb.x + tb.z + shadowPad || p.y > tb.y + tb.w + shadowPad) {
                continue;
            }
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[i].x, 0.0, min(tHalf.x, tHalf.y));
            float td = roundedRectSdf(p, tCenter, tHalf, tRad);
            if (td < tileSdf) {
                tileSdf = td;
                if (td < 0.5) {
                    float tInside = max(-td, 0.0);
                    float locBevel = clamp(tBevelCfg, 4.0, max(min(tHalf.x, tHalf.y) * 0.92, 4.0));
                    tileInsideD = tInside;
                    tileBevel = locBevel;
                    tileAA = saturate(0.5 - td);
                    if (tInside < locBevel) {
                        float tt = clamp(tInside / locBevel, 0.0, 1.0);
                        float2 topt = squircleOptics(tt, tRefrCfg);
                        float tgx = smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                                  - smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
                        float tgy = smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                                  - smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
                        float tglen = max(length(float2(tgx, tgy)), 1e-4);
                        tileMag = topt.x;
                        tileNz = topt.y;
                        tileT = tt;
                        tileGrad = float2(tgx, tgy) / tglen;
                        tileDeflectPx = topt.x * locBevel * (0.95 + 0.65 * tRefrCfg);
                    }
                }
            }
        }
    } else {
        float tensionMode = dragParams.y;
        float smoothK = max(dragParams.z, 6.0);
        float mergeActive = saturate(dragParams.w);
        float pad = (tensionMode > 0.5) ? max(smoothK * 1.6, shadowPad + 12.0) : shadowPad;

        float2 dHalf = dragBounds.zw * 0.5;
        float2 dCenter = dragBounds.xy + dHalf;
        float dRad = clamp(dragParams.x, 0.0, min(dHalf.x, dHalf.y));
        float dragD = roundedRectSdf(p, dCenter, dHalf, dRad);

        float minTileD = 1e6;
        int bestIdx = -1;
        for (int i = 0; i < tileCount; ++i) {
            float4 tb = tileBounds[i];
            if (p.x < tb.x - pad || p.y < tb.y - pad || p.x > tb.x + tb.z + pad || p.y > tb.y + tb.w + pad) {
                continue;
            }
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[i].x, 0.0, min(tHalf.x, tHalf.y));
            float td = roundedRectSdf(p, tCenter, tHalf, tRad);
            if (td < minTileD) {
                minTileD = td;
                bestIdx = i;
            }
        }

        if (tensionMode > 1.5 && bestIdx >= 0) {
            // Mode 2: Tension -> smooth-min metaball fusion with exact deformed normals & border.
            float4 tb = tileBounds[bestIdx];
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[bestIdx].x, 0.0, min(tHalf.x, tHalf.y));

            float2 gapVec = max(abs(tCenter - dCenter) - (tHalf + dHalf), float2(0.0, 0.0));
            float pairGap = length(gapVec);
            float fuseBlend = saturate(smoothstep(smoothK * 0.95, smoothK * 0.15, pairGap) + mergeActive * 0.85);
            float kMerge = smoothK * (0.85 + 0.45 * mergeActive);
            float effectiveD = evalTensionPair(
                p, tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, kMerge, fuseBlend, false
            );
            tileSdf = effectiveD;
            if (effectiveD < 0.5) {
                float fInside = max(-effectiveD, 0.0);
                float neck = fuseBlend
                           * saturate(1.0 - abs(minTileD - dragD) / max(smoothK, 1.0))
                           * saturate(1.0 - max(minTileD, dragD) / max(smoothK, 1.0));
                float minHalf = min(min(tHalf.x, tHalf.y), min(dHalf.x, dHalf.y));
                float effBevel = clamp(tBevelCfg * (1.0 + 0.38 * neck), 4.0, max(minHalf * 0.92, 4.0));
                float effRefr = tRefrCfg * (1.0 + 0.45 * neck);
                float effDisp = clamp(tDispCfg * (1.0 + 0.40 * neck), 0.0, 10.0);
                tileInsideD = fInside;
                tileBevel = effBevel;
                tileDisp = effDisp;
                tileAA = saturate(0.5 - effectiveD);
                if (fInside < effBevel) {
                    float ft = clamp(fInside / effBevel, 0.0, 1.0);
                    float2 fopt = squircleOptics(ft, effRefr);
                    float fgx = evalTensionPair(p + float2(eps, 0.0), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, kMerge, fuseBlend, true)
                              - evalTensionPair(p - float2(eps, 0.0), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, kMerge, fuseBlend, true);
                    float fgy = evalTensionPair(p + float2(0.0, eps), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, kMerge, fuseBlend, true)
                              - evalTensionPair(p - float2(0.0, eps), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, kMerge, fuseBlend, true);
                    float fglen = max(length(float2(fgx, fgy)), 1e-4);
                    tileMag = fopt.x;
                    tileNz = fopt.y;
                    tileT = ft;
                    tileGrad = float2(fgx, fgy) / fglen;
                    tileDeflectPx = fopt.x * effBevel * (0.95 + 0.65 * effRefr);
                }
            }
        } else if (tensionMode > 0.5 && bestIdx >= 0) {
            // Mode 1: Mutual soft repulsion with exact deformed normals & border.
            float4 tb = tileBounds[bestIdx];
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[bestIdx].x, 0.0, min(tHalf.x, tHalf.y));
            float repelFactor = 0.0;
            bool isDragged = false;
            float effectiveD = evalRepelPair(
                p, tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, false, repelFactor, isDragged
            );
            tileSdf = effectiveD;
            if (effectiveD < 0.5) {
                float rInside = max(-effectiveD, 0.0);
                float baseBevelScale = isDragged ? 1.12 : 1.0;
                float baseRefrScale = isDragged ? 1.15 : 1.0;
                float minHalf = isDragged ? min(dHalf.x, dHalf.y) : min(tHalf.x, tHalf.y);
                float effBevel = clamp(
                    tBevelCfg * baseBevelScale * (1.0 + 0.35 * repelFactor),
                    4.0,
                    max(minHalf * 0.92, 4.0)
                );
                float effRefr = tRefrCfg * baseRefrScale * (1.0 + 0.35 * repelFactor);
                tileInsideD = rInside;
                tileBevel = effBevel;
                tileAA = saturate(0.5 - effectiveD);
                if (rInside < effBevel) {
                    float rt = clamp(rInside / effBevel, 0.0, 1.0);
                    float2 ropt = squircleOptics(rt, effRefr);
                    float dummyR = 0.0;
                    bool dummyD = false;
                    float rgx = evalRepelPair(p + float2(eps, 0.0), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, true, dummyR, dummyD)
                              - evalRepelPair(p - float2(eps, 0.0), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, true, dummyR, dummyD);
                    float rgy = evalRepelPair(p + float2(0.0, eps), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, true, dummyR, dummyD)
                              - evalRepelPair(p - float2(0.0, eps), tCenter, tHalf, tRad, dCenter, dHalf, dRad, smoothK, true, dummyR, dummyD);
                    float rglen = max(length(float2(rgx, rgy)), 1e-4);
                    tileMag = ropt.x;
                    tileNz = ropt.y;
                    tileT = rt;
                    tileGrad = float2(rgx, rgy) / rglen;
                    tileDeflectPx = ropt.x * effBevel * (0.95 + 0.65 * effRefr);
                }
            }
        } else if (dragD < 0.5) {
            // Mode 0 or isolated dragged tile.
            tileSdf = dragD;
            float dInside = max(-dragD, 0.0);
            float dBevel = clamp(tBevelCfg * 1.12, 4.0, max(min(dHalf.x, dHalf.y) * 0.92, 4.0));
            float dRefr = tRefrCfg * 1.15;
            tileInsideD = dInside;
            tileBevel = dBevel;
            tileAA = saturate(0.5 - dragD);
            if (dInside < dBevel) {
                float dt = clamp(dInside / dBevel, 0.0, 1.0);
                float2 dopt = squircleOptics(dt, dRefr);
                float dgx = smoothRectSdf(p + float2(eps, 0.0), dCenter, dHalf, dRad)
                          - smoothRectSdf(p - float2(eps, 0.0), dCenter, dHalf, dRad);
                float dgy = smoothRectSdf(p + float2(0.0, eps), dCenter, dHalf, dRad)
                          - smoothRectSdf(p - float2(0.0, eps), dCenter, dHalf, dRad);
                float dglen = max(length(float2(dgx, dgy)), 1e-4);
                tileMag = dopt.x;
                tileNz = dopt.y;
                tileT = dt;
                tileGrad = float2(dgx, dgy) / dglen;
                tileDeflectPx = dopt.x * dBevel * (0.95 + 0.65 * dRefr);
            }
        } else if (bestIdx >= 0) {
            float4 tb = tileBounds[bestIdx];
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[bestIdx].x, 0.0, min(tHalf.x, tHalf.y));
            tileSdf = minTileD;
            if (minTileD < 0.5) {
                float tInside = max(-minTileD, 0.0);
                float locBevel = clamp(tBevelCfg, 4.0, max(min(tHalf.x, tHalf.y) * 0.92, 4.0));
                tileInsideD = tInside;
                tileBevel = locBevel;
                tileAA = saturate(0.5 - minTileD);
                if (tInside < locBevel) {
                    float tt = clamp(tInside / locBevel, 0.0, 1.0);
                    float2 topt = squircleOptics(tt, tRefrCfg);
                    float tgx = smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                              - smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
                    float tgy = smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                              - smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
                    float tglen = max(length(float2(tgx, tgy)), 1e-4);
                    tileMag = topt.x;
                    tileNz = topt.y;
                    tileT = tt;
                    tileGrad = float2(tgx, tgy) / tglen;
                    tileDeflectPx = topt.x * locBevel * (0.95 + 0.65 * tRefrCfg);
                }
            }
        }
    }

    if (tileSdf >= 0.0 && tileSdf < 8.0) {
        tileShadow = smoothstep(8.0, 0.0, tileSdf) * 0.22;
    }
    if (flowActive && flowParams.y < 0.999) {
        float tileWet = smoothstep(-2.0, 14.0, p.y - flowFrontY);
        tileAA *= tileWet;
        tileShadow *= tileWet;
    }

    // 3. Live motion-aware screen sampling + 6-band spectral dispersion.
    float2 mScale = max(motionInfo.yz, float2(0.01, 0.01));
    float pivotY = (tileOptical2.z > 0.001) ? tileOptical2.z : 0.5;
    float2 pivot = float2(pHalf.x, pSize.y * pivotY);
    float2 screenPos = panelRect.xy + pivot + (p - pivot) * mScale + float2(0.0, motionInfo.x);
    float2 monSize = max(monitorInfo.zw, float2(1.0, 1.0));
    float2 waveDeflectPx = float2(0.0, 0.0);
    if (flowActive && flowCrestAmp > 0.002) {
        float waveStrength = clamp(optical1.z * 0.55 + 0.55, 0.4, 2.2) * smoothstep(0.0, 0.25, flowCrestAmp);
        waveDeflectPx = float2(-flowSlopeX * 26.0, flowDHdu * 12.0 * flowThickness) * waveStrength;
    }
    float2 offsetPx = -grad * activeDeflectPx + waveDeflectPx;
    float spread = clamp(activeDispersion * 0.14, 0.0, 1.65);

    float3 col;
    bool fastSpectral = optical2.w > 0.5;
    if (spread > 0.005 && (activeDeflectPx > 0.25 || length(waveDeflectPx) > 0.35)) {
        col = sampleSpectral(screenPos, offsetPx, spread, activeBlur, fastSpectral);
    } else {
        float2 uvG = (screenPos + offsetPx - monitorInfo.xy) / monSize;
        col = fastSpectral ? sampleDesktop5(uvG, activeBlur) : sampleDesktop9(uvG, activeBlur);
    }

    // 4. Subtle crystal tint wash for panel backdrop.
    float tintA = clamp(activeTintOpacity * 0.30, 0.0, 0.45);
    col = lerp(col, tintColor.rgb, tintA);

    // 4b. Rolling wave-crest specular Fresnel caustic & advancing meniscus lip glint.
    if (flowActive && flowCrestAmp > 0.002) {
        float crestHighlight = pow(saturate(abs(flowDHdu) * 0.35 + flowCrestG * 0.65), 1.8)
                             * flowCrestAmp
                             * clamp(0.32 + 0.48 * activeGlare, 0.12, 0.90);
        col = lerp(col, float3(0.95, 0.98, 1.0), saturate(crestHighlight * 0.26));
        if (flowParams.y < 0.999) {
            float meniscusLip = saturate(1.0 - max(p.y - flowFrontY, 0.0) / 14.0) * flowWave.z;
            col = lerp(col, float3(1.0, 1.0, 1.0), meniscusLip * 0.30);
        }
    }

    // 5. Schlick Fresnel grazing reflectance + dual opposing glare (-42° / +138°) for panel.
    if (localInside < localBevel) {
        float fresnel = 0.04 + 0.96 * pow(saturate(1.0 - nz), 4.0);
        float2 L = float2(-0.743145, -0.669131);
        float n2len = sqrt(max(1.0 - nz * nz, 0.0));
        float2 n2 = grad * n2len;
        float dotPos = max(dot(n2, L), 0.0);
        float dotNeg = max(dot(-n2, L), 0.0);
        float falloff = pow(1.0 - t, 1.35);
        float glareLobe = (pow(dotPos, 3.0) + 0.65 * pow(dotNeg, 3.2)) * falloff;
        float lip = saturate(1.0 - localInside / 2.2);
        float whiteGlow = saturate((fresnel * 0.32 + glareLobe * 0.68 + lip * 0.25) * activeGlare);
        col = lerp(col, float3(1.0, 1.0, 1.0), whiteGlow * 0.72);

        if (activeDispersion > 0.01) {
            float side = clamp(grad.x * 0.7071 - grad.y * 0.7071, -1.0, 1.0);
            float3 prism = (side >= 0.0) ? float3(1.0, 0.85, 0.58) : float3(0.56, 0.92, 1.0);
            float pw = pow(1.0 - t, 1.6) * fresnel * min(activeDispersion, 4.0) * 0.14
                     * max(pow(abs(side), 0.7), 0.2);
            col = lerp(col, prism, saturate(pw));
        }

        if (insideD < 1.3) {
            float micro = 0.20 * (1.0 - insideD / 1.3) * saturate(activeGlare * 2.0);
            col = lerp(col, float3(0.04, 0.06, 0.08), micro);
        }
    }

    // 6. Deforming soft drop shadow outside tile contour.
    if (tileShadow > 0.001) {
        col *= (1.0 - tileShadow);
    }

    // 7. Tile glass body + deforming crisp luminous white border along exact SDF contour.
    if (tileAA > 0.001) {
        float2 tOffPx = -tileGrad * tileDeflectPx;
        float tSpread = clamp(tileDisp * 0.14, 0.0, 1.65);
        float3 tileCol;
        if (tSpread > 0.005 && tileDeflectPx > 0.25) {
            tileCol = sampleSpectral(screenPos, tOffPx, tSpread, tileBlur, fastSpectral);
        } else {
            float2 uvT = (screenPos + tOffPx - monitorInfo.xy) / monSize;
            tileCol = fastSpectral ? sampleDesktop5(uvT, tileBlur) : sampleDesktop9(uvT, tileBlur);
        }
        float tTintA = clamp(tileTintOpacity * 0.30, 0.0, 0.45);
        tileCol = lerp(tileCol, tintColor.rgb, tTintA);

        if (tileInsideD < tileBevel) {
            float fresnel = 0.04 + 0.96 * pow(saturate(1.0 - tileNz), 4.0);
            float2 L = float2(-0.743145, -0.669131);
            float n2len = sqrt(max(1.0 - tileNz * tileNz, 0.0));
            float2 n2 = tileGrad * n2len;
            float dotPos = max(dot(n2, L), 0.0);
            float dotNeg = max(dot(-n2, L), 0.0);
            float falloff = pow(1.0 - tileT, 1.35);
            float glareLobe = (pow(dotPos, 3.0) + 0.65 * pow(dotNeg, 3.2)) * falloff;
            float lip = saturate(1.0 - tileInsideD / 2.2);
            float whiteGlow = saturate((fresnel * 0.32 + glareLobe * 0.68 + lip * 0.25) * tileGlare);
            tileCol = lerp(tileCol, float3(1.0, 1.0, 1.0), whiteGlow * 0.72);

            if (tileDisp > 0.01) {
                float side = clamp(tileGrad.x * 0.7071 - tileGrad.y * 0.7071, -1.0, 1.0);
                float3 prism = (side >= 0.0) ? float3(1.0, 0.85, 0.58) : float3(0.56, 0.92, 1.0);
                float pw = pow(1.0 - tileT, 1.6) * fresnel * min(tileDisp, 4.0) * 0.14
                         * max(pow(abs(side), 0.7), 0.2);
                tileCol = lerp(tileCol, prism, saturate(pw));
            }
        }

        // Crisp luminous white rim border following the exact deformed glass contour.
        float rimBorder = saturate(1.0 - tileInsideD / 1.9) * saturate(0.45 + 0.55 * tileGlare);
        tileCol = lerp(tileCol, float3(1.0, 1.0, 1.0), rimBorder * 0.52);

        col = lerp(col, tileCol, tileAA);
    }

    return float4(col * edgeAA, edgeAA);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct GlassParamsCbuf {
    pub panel_rect: [f32; 4],
    pub monitor_info: [f32; 4],
    pub optical1: [f32; 4],
    pub optical2: [f32; 4],
    pub tint_color: [f32; 4],
    pub tile_optical1: [f32; 4],
    pub tile_optical2: [f32; 4],
    pub motion_info: [f32; 4],
    pub drag_bounds: [f32; 4],
    pub drag_params: [f32; 4],
    pub flow_params: [f32; 4],
    pub flow_wave: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct TileRectsCbuf {
    pub bounds: [[f32; 4]; MAX_GPU_TILES],
    pub meta: [[f32; 4]; MAX_GPU_TILES],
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

pub(super) fn compile_hlsl(entry: &[u8], profile: &[u8]) -> Result<ID3DBlob, String> {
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

pub(super) fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlsl_vs_and_ps_compile_cleanly() {
        let vs = compile_hlsl(b"vs_main\0", b"vs_5_0\0").expect("vs_main should compile");
        let ps = compile_hlsl(b"ps_main\0", b"ps_5_0\0").expect("ps_main should compile");
        assert!(!blob_bytes(&vs).is_empty());
        assert!(!blob_bytes(&ps).is_empty());
    }
}
