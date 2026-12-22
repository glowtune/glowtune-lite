// "Living cover" smoke (LivingWall.svelte): soft smoke in the song's colours
// rolling across the cover. uC1 / uC2 = the two colours, uKick = envelope.
// The page draws it with mix-blend-mode: screen; here the colour is stored
// as its screen contribution with the mean of it as alpha (over a darker
// picture that is within a few levels of screen).

float h(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float n(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(h(i), h(i + float2(1, 0)), f.x), lerp(h(i + float2(0, 1)), h(i + float2(1, 1)), f.x), f.y);
}
float fbm(float2 p) {
    float v = 0.0, a = 0.5;
    [unroll] for (int i = 0; i < 5; i++) {
        v += a * n(p);
        p = p * 2.02 + float2(1.7, 9.2);
        a *= 0.5;
    }
    return v;
}

float4 ps(V i) : SV_Target {
    float t = uTime;
    float2 uv = fragCoord(i) / uRes;
    float2 p = uv * float2(uRes.x / uRes.y, 1.0) * 1.8;
    float2 q = float2(fbm(p + float2(0.0, t * 0.025)), fbm(p + float2(5.2, 1.3) - t * 0.018));
    float f = fbm(p + 2.4 * q + float2(t * 0.035, -t * 0.012));
    float wisps = smoothstep(0.42, 0.9, f);
    float low = lerp(0.45, 1.0, smoothstep(0.85, 0.05, uv.y));
    float3 col = lerp(uC2, uC1, smoothstep(0.3, 0.8, q.x));
    float a = wisps * low * (0.42 + 0.25 * uKick);
    float3 c = col * a;
    return float4(c, max(dot(c, float3(1.0, 1.0, 1.0) / 3.0), 0.0));
}
