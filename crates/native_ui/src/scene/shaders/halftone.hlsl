// Halftone: the cover as moving print dots; a slow wave breathes through
// them, the pointer sends ripples, the dots swell on the kick.

float4 ps(V i) : SV_Target {
    float2 vUv = i.uv;
    float aspect = uRes.x / uRes.y;
    float2 p = float2(vUv.x * aspect, vUv.y);
    float2 w = wipe(p, aspect, 0.12);
    float cell = 11.0 / uRes.y;
    float s = sin(0.436), c = cos(0.436);
    // GLSL mat2(c, -s, s, c) * p
    float2 g = float2(c * p.x + s * p.y, -s * p.x + c * p.y) / cell;
    float2 id = floor(g);
    float2 local = frac(g) - 0.5;
    // GLSL mat2(c, s, -s, c) * v
    float2 v = (id + 0.5) * cell;
    float2 centre = float2(c * v.x - s * v.y, s * v.x + c * v.y);
    float2 uv = float2(centre.x / aspect, centre.y);
    float3 col = art(uv);
    float luma = dot(col, float3(0.299, 0.587, 0.114));
    float breathe = 0.5 + 0.5 * sin(length(p - float2(aspect * 0.5, 0.5)) * 9.0 - uTime * 0.9);
    float r = sqrt(luma) * (0.5 + 0.08 * breathe + kickNow() * 0.16) + w.x * 0.18 + w.y * 0.25
            + kickRing(p, aspect, 0.65, 10.0) * 0.06;
    float d = length(local);
    float inked = 1.0 - smoothstep(r - 0.06, r + 0.02, d);
    float3 ink = lerp(float3(luma, luma, luma), col, 1.45);
    float3 paper = float3(0.04, 0.035, 0.05);
    return float4(lerp(paper, saturate(ink), inked), 1.0);
}
