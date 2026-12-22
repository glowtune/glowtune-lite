// "Aurora" (AuroraWall.svelte): sheets of silk waving across the cover, with
// round snowflakes drifting through. uC1 = tint, uKick = kick envelope.

float h(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float2 h2(float2 p) { return float2(h(p), h(p + 17.3)); }
float n(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(h(i), h(i + float2(1, 0)), f.x), lerp(h(i + float2(0, 1)), h(i + float2(1, 1)), f.x), f.y);
}
float fbm(float2 p) {
    float v = 0.0, a = 0.5;
    [unroll] for (int i = 0; i < 3; i++) {
        v += a * n(p);
        p = p * 2.03 + float2(1.7, 9.2);
        a *= 0.5;
    }
    return v;
}
float2 sheet(float2 q, float base, float amp, float width, float speed, float seed) {
    float t = uTime;
    float x = q.x;
    float yc = base + amp * sin(x * 1.25 + t * speed + seed) + amp * 0.45 * sin(x * 2.7 - t * speed * 1.3 + seed * 2.0)
             + 0.06 * (fbm(float2(x * 0.9 + seed, t * 0.03)) - 0.5);
    float d = (q.y - yc) / width;
    float body = exp(-d * d * 1.7);
    float v = d * 2.2 + 0.9 * sin(x * 1.6 + t * speed * 1.7 + seed * 3.0) + 0.7 * fbm(float2(x * 1.8 + seed, d * 0.8 + t * 0.025));
    float s = 0.5 + 0.5 * sin(v * 3.14159);
    float turn = 0.55 + 0.45 * sin(x * 0.8 - t * speed * 0.6 + seed);
    float sheen = (pow(s, 3.0) * 0.55 + pow(s, 26.0) * 0.6) * turn;
    return float2(body, sheen * body);
}
float flakes(float2 p, float cell, float chance, float size) {
    float t = uTime;
    float2 c = floor(p / cell), f = frac(p / cell);
    float r = h(c);
    float2 at = 0.2 + 0.6 * h2(c + 3.1);
    float d = length(f - at) * cell;
    float rad = size * (0.6 + 0.8 * h(c + 9.7));
    return step(1.0 - chance, r) * smoothstep(rad + 0.9, rad - 0.4, d) * (0.6 + 0.4 * sin(t * (1.2 + 2.0 * r) + r * 40.0));
}

float4 ps(V i) : SV_Target {
    float t = uTime;
    float2 fc = fragCoord(i);
    float2 uv = fc / uRes;
    float2 q = float2(uv.x * uRes.x / uRes.y, uv.y);
    float2 a1 = sheet(q, 0.70, 0.07, 0.15, 0.16, 1.3);
    float2 a2 = sheet(q, 0.26, 0.06, 0.12, -0.12, 4.1);
    float2 a3 = sheet(q, 0.48, 0.12, 0.07, 0.09, 7.7) * float2(0.6, 0.5);
    float body = clamp(a1.x + a2.x + a3.x, 0.0, 1.0);
    float sheen = a1.y + a2.y + a3.y;
    float2 fp = fc + float2(8.0 * sin(t * 0.25), t * 9.0);
    float fall = flakes(fp, 26.0, 0.22, 1.3) + 0.7 * flakes(fp * 1.7 + 50.0, 26.0, 0.18, 1.0);
    float frost = flakes(fc + float2(t * 5.0, t * 2.0), 6.0, 0.1, 0.45);
    float snowy = fall * (0.3 + 0.7 * body) * 0.8 + frost * body * 0.7;
    float a = clamp(0.75 * (body * 0.07 + sheen * (0.36 + 0.14 * uKick) + snowy), 0.0, 0.85);
    float3 col = lerp(uC1, float3(1.0, 1.0, 1.0), clamp(sheen * 1.4 + snowy, 0.0, 1.0));
    return float4(col * a, a);
}
