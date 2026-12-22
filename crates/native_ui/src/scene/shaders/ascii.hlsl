// "ASCII cover" (AsciiWall.svelte): the cover typed out in text characters,
// as tall as the screen, its sides fading into a soft copy. Each cover
// texture holds the cover on its left half and a blurred copy on its right
// (stored top row first, like the page's unflipped upload). tG = the marks.

float h(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float n(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(h(i), h(i + float2(1, 0)), f.x), lerp(h(i + float2(0, 1)), h(i + float2(1, 1)), f.x), f.y);
}
float4 artOf(Texture2D tex, float2 uv, float2 scale) {
    float2 f = clamp((uv - 0.5) * (scale / max(scale.x, scale.y)) + 0.5, 0.01, 0.99);
    float3 back = tex.SampleLevel(sL, float2(0.5 + f.x * 0.5, 1.0 - f.y), 0).rgb * 0.6;
    float2 q = (uv - 0.5) * scale + 0.5;
    if (q.x < 0.0 || q.x > 1.0 || q.y < 0.0 || q.y > 1.0) return float4(back, 0.0);
    float3 front = tex.SampleLevel(sL, float2(clamp(q.x, 0.004, 0.996) * 0.5, 1.0 - q.y), 0).rgb;
    float k = smoothstep(0.0, 0.14, q.x) * smoothstep(1.0, 0.86, q.x);
    return float4(lerp(back, front, k), k);
}

float4 ps(V i) : SV_Target {
    float t = uTime;
    float kick = uKick;
    float calm = uCalm;
    float2 px = fragCoord(i);
    float2 id = floor(px / uCell);
    float2 inCell = frac(px / uCell);
    float2 uv = (id + 0.5) * uCell / uRes;
    float2 drift = float2(n(uv * 3.0 + float2(t * 0.07, 0.0)) - 0.5, n(uv * 3.0 + float2(5.2, t * 0.06)) - 0.5) * 0.012 * calm;
    float2 c = (uv - 0.5) * float2(uRes.x / uRes.y, 1.0);
    float x = (length(c) - (1.0 - kick) * 0.95) * 9.0;
    float ring = exp(-(x * x)) * kick;
    uv += drift + normalize(c + 1e-4) * ring * 0.006;
    float r = h(id);
    float at = (1.0 - uv.y) * 0.7 + r * 0.3;
    float done = step(at, uSwap);
    float scramble = (step(at, uSwap + 0.06) - done) * calm;
    float4 got;
    float2 lv;
    // uFitB = the new cover's fit, uFitA the old one's (the page's scaleNew / scaleOld).
    if (done > 0.5) {
        got = artOf(tB, uv, uFitB);
        lv = uLvB;
    } else {
        got = artOf(tA, uv, uFitA);
        lv = uLvA;
    }
    float3 col = got.rgb;
    float lum = lerp(dot(col, float3(0.3, 0.59, 0.11)), max(col.r, max(col.g, col.b)), 0.6);
    float b = pow(smoothstep(lv.x, lv.y, lum), 0.8) * lerp(0.5, 1.0, got.a);
    b += ((n(id * 0.7 + t * 1.3) - 0.5) * 0.07 + ring * 0.35) * calm;
    float g = clamp(floor(b * uNGlyph), 0.0, uNGlyph - 1.0);
    if (scramble > 0.5) g = 3.0 + floor(h(id + floor(t * 20.0)) * (uNGlyph - 3.0));
    float mask = tG.SampleLevel(sL, float2((g + inCell.x) / uNGlyph, 1.0 - inCell.y), 0).a;
    float gray = dot(col, float3(0.33, 0.33, 0.33));
    float3 ink = lerp(col, float3(gray, gray, gray), -0.35);
    ink = ink / max(max(ink.r, ink.g), max(ink.b, 0.25)) * (0.7 + 0.4 * b);
    if (scramble > 0.5) ink = float3(0.85, 0.9, 1.0);
    return float4(ink * mask + col * 0.1 + ring * mask * 0.25, 1.0);
}
