cbuffer LiquidGlassConstants : register(b0)
{
    float4 panel;
    float4 optics;
    float4 tintColor;
};

Texture2D<float4> sharpTexture : register(t0);
Texture2D<float4> blurTexture : register(t1);
SamplerState linearClamp : register(s0);

struct VertexOutput
{
    float4 position : SV_Position;
};

VertexOutput vs(uint vertexId : SV_VertexID)
{
    float2 positions[3] = {
        float2(-1.0, -1.0),
        float2(-1.0,  3.0),
        float2( 3.0, -1.0)
    };
    VertexOutput output;
    output.position = float4(positions[vertexId], 0.0, 1.0);
    return output;
}

float sdRoundedBox(float2 p, float2 b, float r)
{
    float2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float3 saturatedLight(float3 color, float factor)
{
    float luma = dot(color, float3(0.2126, 0.7152, 0.0722));
    return lerp(float3(luma, luma, luma), color, factor);
}

float4 ps(VertexOutput input) : SV_Target
{
    float2 p = input.position.xy;
    float2 panelSize = panel.xy;
    float radius = panel.z;
    float refractionStrength = panel.w;
    float pixelScale = optics.x;
    float2 halfSize = panelSize * 0.5;
    float2 centered = p - halfSize;
    float distanceToEdge = sdRoundedBox(centered, halfSize, radius);
    float coverage = saturate(0.5 - distanceToEdge);
    if (coverage <= 0.0)
    {
        return 0.0;
    }

    float u = saturate(1.0 + distanceToEdge / (1.6 * radius));
    float2 q = abs(centered) - (halfSize - radius);
    float2 gradient;
    if (q.x > 0.0 || q.y > 0.0)
    {
        gradient = normalize(max(q, 0.0) * sign(centered));
    }
    else if (q.x > q.y)
    {
        gradient = float2(centered.x >= 0.0 ? 1.0 : -1.0, 0.0);
    }
    else
    {
        gradient = float2(0.0, centered.y >= 0.0 ? 1.0 : -1.0);
    }

    float sinT = pow(u, 1.5);
    float cosT = sqrt(max(1.0 - sinT * sinT, 0.04));
    float3 N = normalize(float3(gradient * sinT, cosT));
    float3 I = float3(0.0, 0.0, -1.0);
    float baseEta = 1.0 / 1.52;
    float etaR = baseEta * 1.045;
    float etaG = baseEta;
    float etaB = baseEta * 0.955;

    float3 TR = refract(I, N, etaR);
    float3 TG = refract(I, N, etaG);
    float3 TB = refract(I, N, etaB);
    float distance = 1.8 * radius * refractionStrength;
    float2 offsetR = (TR.xy / max(-TR.z, 0.15)) * distance;
    float2 offsetG = (TG.xy / max(-TG.z, 0.15)) * distance;
    float2 offsetB = (TB.xy / max(-TB.z, 0.15)) * distance;
    float rimMix = smoothstep(0.0, 0.35, u);
    float2 uv = p / panelSize;

    float3 blurred = blurTexture.SampleLevel(linearClamp, uv, 0.0).rgb;
    float sharpR = sharpTexture.SampleLevel(linearClamp, (p + offsetR) / panelSize, 0.0).r;
    float sharpG = sharpTexture.SampleLevel(linearClamp, (p + offsetG) / panelSize, 0.0).g;
    float sharpB = sharpTexture.SampleLevel(linearClamp, (p + offsetB) / panelSize, 0.0).b;
    float3 color = lerp(blurred, float3(sharpR, sharpG, sharpB), rimMix);
    color = lerp(color, saturatedLight(color, 1.15) * 1.06, rimMix);

    float fresnel = 0.04 + 0.96 * pow(1.0 - N.z, 4.0);
    float3 R = reflect(I, N);
    float3 L1 = normalize(float3(-0.65, -0.70, 0.30));
    float3 L2 = normalize(float3(0.60, 0.65, 0.45));
    float spec = 0.90 * pow(saturate(dot(R, L1)), 24.0)
               + 0.28 * pow(saturate(dot(R, L2)), 32.0);
    float strokeBand = saturate(1.0 - max(-distanceToEdge, 0.0) / max(1.2 * pixelScale, 0.001));
    float glow = fresnel * 0.22 + spec + strokeBand * 0.04;
    color = saturate(color + glow);
    color = lerp(color, tintColor.rgb, tintColor.a);
    return float4(color * coverage, coverage);
}
