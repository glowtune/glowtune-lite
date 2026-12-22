// Caustics (the page's LightWall.svelte): the cover seen through slowly
// moving water, with nets of sunlight sliding across it. The whole cover is
// fitted to the height; its sides melt into a soft copy of itself. A dark
// cover is opened up toward its own lively colours instead of going black.
//
// Its own use of the shared uniforms: uFitA.x / uFitB.x = the covers'
// width / height, uLvA.x / uLvB.x = how much to lift each one.
// The covers have mipmaps and are sampled top row first.

static const float TAU = 6.28318530718;

float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

float3 openUp(float3 c, float lift) {
    float l = luma(c);
    float l2 = lerp(l, 0.42 + 0.58 * l, lift);
    float3 scaled = c * (l2 / max(l, 0.06));
    float3 tint = lerp(uC1, uC2, smoothstep(0.0, 0.5, l));
    float3 lit = tint * (l2 / max(luma(tint), 0.25));
    // GLSL's smoothstep(.24, 0, l) runs downward.
    float3 r = lerp(scaled, lit, (1.0 - smoothstep(0.0, 0.24, l)) * lift);
    float lr = luma(r);
    r = lerp(float3(lr, lr, lr), r, 1.0 + 0.25 * lift);
    return saturate(r);
}

float3 artSide(Texture2D s, float2 q, float asp, float lod) {
    float2 uv = float2(0.5 + q.x / asp, 0.5 + q.y);
    float edge = abs(uv.x - 0.5);
    float3 sharp = s.SampleLevel(sL, uv, lod).rgb;
    float3 soft = s.SampleLevel(sL, 0.5 + (uv - 0.5) * 0.55, 6.2).rgb;
    return lerp(sharp, soft, smoothstep(0.47, 0.66, edge));
}

float3 art(float2 q, float lod) {
    float3 b = openUp(artSide(tB, q, uFitB.x, lod), uLvB.x);
    if (uMix >= 0.999) return b;
    float3 a = openUp(artSide(tA, q, uFitA.x, lod), uLvA.x);
    return lerp(a, b, uMix);
}

float h(float2 p, float t) {
    float a = sin(p.x * 2.1 + t * 0.6 + sin(p.y * 1.7 - t * 0.4) * 1.3);
    float b = sin(p.y * 2.4 - t * 0.5 + cos(p.x * 1.9 + t * 0.45) * 1.2);
    float c = sin((p.x + p.y) * 1.6 + t * 0.35);
    return (a + b + c) / 3.0;
}
float2 grad(float2 p, float t) {
    float e = 0.02;
    return float2(h(p + float2(e, 0), t) - h(p - float2(e, 0), t),
                  h(p + float2(0, e), t) - h(p - float2(0, e), t)) / (2.0 * e);
}

// A net of light under rippling water: x = the bright lines, y = the body of
// the cells.
float2 caustic(float2 p, float t) {
    float2 i = p;
    float c = 1.0;
    float inten = 0.005;
    for (int n = 0; n < 5; n++) {
        float tt = t * (1.0 - (3.5 / float(n + 1)));
        i = p + float2(cos(tt - i.x) + sin(tt + i.y), sin(tt - i.y) + cos(tt + i.x));
        c += 1.0 / length(float2(p.x / (sin(i.x + tt) / inten), p.y / (cos(i.y + tt) / inten)));
    }
    c /= 5.0;
    c = 1.17 - pow(abs(c), 1.4);
    return float2(pow(abs(c), 8.0), saturate(c));
}

float4 ps(V i) : SV_Target {
    float2 p = fragCoord(i) / uRes;
    p.y = 1.0 - p.y;
    float asp = uRes.x / uRes.y;
    float2 q = (p - 0.5) * float2(asp, 1.0);
    float t = uTime;
    q.y += 0.02 * sin(t * 0.13);
    float2 g = grad(q * 5.4, t);
    float3 base = art(q + g * (0.011 + 0.008 * uKick), 1.1);
    float2 cs = caustic(q * TAU * 1.15 + 120.0, t * 0.62);
    // The water shades the cover a touch, never into black.
    float3 shaded = lerp(pow(abs(base), 1.22) * 0.92, base, smoothstep(0.1, 0.62, cs.y));
    float3 hl = lerp(float3(1, 1, 1), min(base * 1.25 + 0.18, 1.0), 0.34);
    float k = cs.x * (0.78 + 0.5 * uKick);
    float3 col = 1.0 - (1.0 - shaded) * (1.0 - hl * k);
    col += hl * cs.y * 0.05;
    return float4(saturate(col), 1.0);
}
