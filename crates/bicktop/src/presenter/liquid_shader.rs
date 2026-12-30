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
    float4 tileOptical2;  // x = tileGlare, y = tileTintOpacity, zw = unused
    float4 motionInfo;    // x = offsetYPx, y = scaleX, z = scaleY, w = opticalBoost
    float4 dragBounds;    // xy = top-left px in panel, zw = size px (0 when inactive)
    float4 dragParams;    // x = cornerRadiusPx, y = tensionMode, z = smoothKPx, w = mergeActive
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
    float d = roundedRectSdf(p, pHalf, pHalf, pRad);
    if (d >= 0.5) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float edgeAA = saturate(0.5 - d);
    float insideD = max(-d, 0.0);
    float opticalBoost = saturate(motionInfo.w);
    float bevel = clamp(optical1.y * (1.0 + 0.28 * opticalBoost), 4.0, max(min(pHalf.x, pHalf.y) - 1.0, 4.0));
    float refraction = max(optical1.z * (1.0 + 0.35 * opticalBoost), 0.0);
    float dispersion = clamp(optical1.w * (1.0 + 0.25 * opticalBoost), 0.0, 10.0);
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

    // 1. Panel outer squircle bevel.
    if (insideD < bevel) {
        t = clamp(insideD / bevel, 0.0, 1.0);
        float2 opt = squircleOptics(t, refraction);
        mag = opt.x;
        nz = opt.y;
        float gx = smoothRectSdf(p + float2(eps, 0.0), pHalf, pHalf, pRad)
                 - smoothRectSdf(p - float2(eps, 0.0), pHalf, pHalf, pRad);
        float gy = smoothRectSdf(p + float2(0.0, eps), pHalf, pHalf, pRad)
                 - smoothRectSdf(p - float2(0.0, eps), pHalf, pHalf, pRad);
        float glen = max(length(float2(gx, gy)), 1e-4);
        grad = float2(gx, gy) / glen;
        activeDeflectPx = mag * bevel * (0.95 + 0.65 * refraction);
    }

    // 2. Per-tile convex glass lens droplets with independent optical parameters.
    float tBevelCfg = max(tileOptical1.x * (1.0 + 0.28 * opticalBoost), 4.0);
    float tRefrCfg = max(tileOptical1.y * (1.0 + 0.35 * opticalBoost), 0.0);
    float tDispCfg = clamp(tileOptical1.z * (1.0 + 0.25 * opticalBoost), 0.0, 10.0);
    float tBlurCfg = max(tileOptical1.w, 0.0);
    float tGlareCfg = clamp(tileOptical2.x, 0.0, 3.0);
    float tTintCfg = clamp(tileOptical2.y, 0.0, 1.0);

    bool hasDrag = (dragBounds.z > 0.5 && dragBounds.w > 0.5);
    if (!hasDrag) {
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
            float tBevel = clamp(tBevelCfg, 4.0, max(min(tHalf.x, tHalf.y) * 0.92, 4.0));
            activeBlur = tBlurCfg;
            activeTintOpacity = tTintCfg;
            activeGlare = tGlareCfg;
            activeDispersion = tDispCfg;
            if (tInside < tBevel) {
                float tt = clamp(tInside / tBevel, 0.0, 1.0);
                float2 topt = squircleOptics(tt, tRefrCfg);
                float tgx = smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                          - smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
                float tgy = smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                          - smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
                float tglen = max(length(float2(tgx, tgy)), 1e-4);
                float tDefl = topt.x * tBevel * (0.95 + 0.65 * tRefrCfg);
                mag = topt.x;
                nz = topt.y;
                t = tt;
                localBevel = tBevel;
                localInside = tInside;
                grad = float2(tgx, tgy) / tglen;
                activeDeflectPx = tDefl;
            }
            break;
        }
    } else {
        float tensionMode = dragParams.y;
        float smoothK = max(dragParams.z, 6.0);
        float mergeActive = saturate(dragParams.w);
        float pad = (tensionMode > 0.5) ? max(smoothK * 1.6, 16.0) : 0.0;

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
            // Mode 2: Tension -> polynomial smooth-min metaball fusion with dynamic neck optics.
            float4 tb = tileBounds[bestIdx];
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[bestIdx].x, 0.0, min(tHalf.x, tHalf.y));

            float closeBlend = (mergeActive > 0.5 || (minTileD < smoothK * 0.65 && dragD < smoothK * 0.65)) ? 1.0 : 0.0;
            float kMerge = smoothK * (0.85 + 0.45 * mergeActive);
            float effectiveD;
            float neck = 0.0;
            if (closeBlend > 0.5) {
                effectiveD = sminPoly(minTileD, dragD, kMerge);
                neck = saturate(1.0 - abs(minTileD - dragD) / max(smoothK, 1.0))
                     * saturate(1.0 - max(minTileD, dragD) / max(smoothK, 1.0));
            } else {
                float repelAmt = smoothstep(smoothK, 0.0, dragD) * smoothK * 0.18;
                float repelledTileD = minTileD + repelAmt;
                effectiveD = min(repelledTileD, dragD);
            }

            if (effectiveD < 0.0) {
                float fInside = -effectiveD;
                float minHalf = min(min(tHalf.x, tHalf.y), min(dHalf.x, dHalf.y));
                float effBevel = clamp(tBevelCfg * (1.0 + 0.38 * neck), 4.0, max(minHalf * 0.92, 4.0));
                float effRefr = tRefrCfg * (1.0 + 0.45 * neck);
                float effDisp = clamp(tDispCfg * (1.0 + 0.40 * neck), 0.0, 10.0);
                activeBlur = tBlurCfg;
                activeTintOpacity = tTintCfg;
                activeGlare = tGlareCfg;
                activeDispersion = effDisp;
                if (fInside < effBevel) {
                    float ft = clamp(fInside / effBevel, 0.0, 1.0);
                    float2 fopt = squircleOptics(ft, effRefr);
                    float fgx, fgy;
                    if (closeBlend > 0.5) {
                        float fxP = sminPoly(
                            smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad),
                            smoothRectSdf(p + float2(eps, 0.0), dCenter, dHalf, dRad),
                            kMerge
                        );
                        float fxM = sminPoly(
                            smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad),
                            smoothRectSdf(p - float2(eps, 0.0), dCenter, dHalf, dRad),
                            kMerge
                        );
                        float fyP = sminPoly(
                            smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad),
                            smoothRectSdf(p + float2(0.0, eps), dCenter, dHalf, dRad),
                            kMerge
                        );
                        float fyM = sminPoly(
                            smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad),
                            smoothRectSdf(p - float2(0.0, eps), dCenter, dHalf, dRad),
                            kMerge
                        );
                        fgx = fxP - fxM;
                        fgy = fyP - fyM;
                    } else if (dragD <= minTileD) {
                        fgx = smoothRectSdf(p + float2(eps, 0.0), dCenter, dHalf, dRad)
                            - smoothRectSdf(p - float2(eps, 0.0), dCenter, dHalf, dRad);
                        fgy = smoothRectSdf(p + float2(0.0, eps), dCenter, dHalf, dRad)
                            - smoothRectSdf(p - float2(0.0, eps), dCenter, dHalf, dRad);
                    } else {
                        fgx = smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                            - smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
                        fgy = smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                            - smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
                    }
                    float fglen = max(length(float2(fgx, fgy)), 1e-4);
                    mag = fopt.x;
                    nz = fopt.y;
                    t = ft;
                    localBevel = effBevel;
                    localInside = fInside;
                    grad = float2(fgx, fgy) / fglen;
                    activeDeflectPx = fopt.x * effBevel * (0.95 + 0.65 * effRefr);
                }
            }
        } else if (dragD < 0.0) {
            // Dragged floating glass lens with slightly enhanced thickness.
            float dInside = -dragD;
            float dBevel = clamp(tBevelCfg * 1.12, 4.0, max(min(dHalf.x, dHalf.y) * 0.92, 4.0));
            float dRefr = tRefrCfg * 1.15;
            activeBlur = tBlurCfg;
            activeTintOpacity = tTintCfg;
            activeGlare = tGlareCfg;
            activeDispersion = tDispCfg;
            if (dInside < dBevel) {
                float dt = clamp(dInside / dBevel, 0.0, 1.0);
                float2 dopt = squircleOptics(dt, dRefr);
                float dgx = smoothRectSdf(p + float2(eps, 0.0), dCenter, dHalf, dRad)
                          - smoothRectSdf(p - float2(eps, 0.0), dCenter, dHalf, dRad);
                float dgy = smoothRectSdf(p + float2(0.0, eps), dCenter, dHalf, dRad)
                          - smoothRectSdf(p - float2(0.0, eps), dCenter, dHalf, dRad);
                float dglen = max(length(float2(dgx, dgy)), 1e-4);
                mag = dopt.x;
                nz = dopt.y;
                t = dt;
                localBevel = dBevel;
                localInside = dInside;
                grad = float2(dgx, dgy) / dglen;
                activeDeflectPx = dopt.x * dBevel * (0.95 + 0.65 * dRefr);
            }
        } else if (bestIdx >= 0) {
            // Mode 1 (repel) or Mode 0 (plain) stationary tile.
            float4 tb = tileBounds[bestIdx];
            float2 tHalf = tb.zw * 0.5;
            float2 tCenter = tb.xy + tHalf;
            float tRad = clamp(tileMeta[bestIdx].x, 0.0, min(tHalf.x, tHalf.y));
            float repelFactor = 0.0;
            float effTd = minTileD;
            if (tensionMode > 0.5 && dragD > 0.0 && minTileD < smoothK) {
                repelFactor = smoothstep(smoothK, 0.0, dragD);
                effTd = minTileD + repelFactor * smoothK * 0.30;
            }
            if (effTd < 0.0) {
                float tInside = -effTd;
                float tBevel = clamp(tBevelCfg * (1.0 + 0.35 * repelFactor), 4.0, max(min(tHalf.x, tHalf.y) * 0.92, 4.0));
                float tRefr = tRefrCfg * (1.0 + 0.35 * repelFactor);
                activeBlur = tBlurCfg;
                activeTintOpacity = tTintCfg;
                activeGlare = tGlareCfg;
                activeDispersion = tDispCfg;
                if (tInside < tBevel) {
                    float tt = clamp(tInside / tBevel, 0.0, 1.0);
                    float2 topt = squircleOptics(tt, tRefr);
                    float tgx = smoothRectSdf(p + float2(eps, 0.0), tCenter, tHalf, tRad)
                              - smoothRectSdf(p - float2(eps, 0.0), tCenter, tHalf, tRad);
                    float tgy = smoothRectSdf(p + float2(0.0, eps), tCenter, tHalf, tRad)
                              - smoothRectSdf(p - float2(0.0, eps), tCenter, tHalf, tRad);
                    float tglen = max(length(float2(tgx, tgy)), 1e-4);
                    mag = topt.x;
                    nz = topt.y;
                    t = tt;
                    localBevel = tBevel;
                    localInside = tInside;
                    grad = float2(tgx, tgy) / tglen;
                    activeDeflectPx = topt.x * tBevel * (0.95 + 0.65 * tRefr);
                }
            }
        }
    }

    // 3. Live motion-aware screen sampling + 6-band spectral dispersion.
    float2 mScale = max(motionInfo.yz, float2(0.01, 0.01));
    float2 screenPos = panelRect.xy + pHalf + (p - pHalf) * mScale + float2(0.0, motionInfo.x);
    float2 monSize = max(monitorInfo.zw, float2(1.0, 1.0));
    float2 offsetPx = -grad * activeDeflectPx;
    float spread = clamp(activeDispersion * 0.14, 0.0, 1.65);

    float3 col;
    bool fastSpectral = optical2.w > 0.5;
    if (spread > 0.005 && activeDeflectPx > 0.25) {
        col = sampleSpectral(screenPos, offsetPx, spread, activeBlur, fastSpectral);
    } else {
        float2 uvG = (screenPos + offsetPx - monitorInfo.xy) / monSize;
        col = fastSpectral ? sampleDesktop5(uvG, activeBlur) : sampleDesktop9(uvG, activeBlur);
    }

    // 4. Subtle crystal tint wash.
    float tintA = clamp(activeTintOpacity * 0.30, 0.0, 0.45);
    col = lerp(col, tintColor.rgb, tintA);

    // 5. Schlick Fresnel grazing reflectance + dual opposing glare (-42° / +138°).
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
