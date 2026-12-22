// Water: a thin sheet of water runs down the cover; the pointer wipes it
// clear; a kick drops in the middle and rings spread out.

float water(float2 p, float t) {
    float2 q = p * float2(1.0, 0.7);
    float h = noise(q * 3.0 + float2(0.0, t * 0.22)) * 0.55;
    h += noise(q * 6.5 + float2(t * 0.05, t * 0.48) + 3.1) * 0.3;
    h += noise(q * 15.0 + float2(-t * 0.08, t * 0.9) + 7.7) * 0.15;
    return h;
}

float4 ps(V i) : SV_Target {
    float2 vUv = i.uv;
    float aspect = uRes.x / uRes.y;
    float2 p = float2(vUv.x * aspect, vUv.y);
    float2 w = wipe(p, aspect, 0.085);
    float e = 1.5 / uRes.y;
    float h0 = water(p, uTime);
    float h = h0 + w.y * 0.04;
    float2 slope = float2(water(p + float2(e, 0.0), uTime) - h0, water(p + float2(0.0, e), uTime) - h0) / e;
    float wet = 1.0 - w.x;
    float ring = kickRing(p, aspect, 0.5, 16.0);
    float2 away = normalize(p - float2(aspect * 0.5, 0.5) + 1e-4);
    slope += away * ring * 2.6;
    float3 col = art(vUv + slope * 0.0045 * wet + float2(away.x / aspect, away.y) * ring * 0.007 * wet);
    float3 n = normalize(float3(-slope * 0.012, 1.0));
    float3 L = normalize(float3(-0.35, 0.6, 0.72));
    float spec = pow(max(dot(reflect(-L, n), float3(0.0, 0.0, 1.0)), 0.0), 60.0);
    col *= 0.94 + 0.1 * h;
    col += spec * 0.28 * wet + max(ring, 0.0) * 0.1 * wet;
    return float4(col * wet, wet);
}
