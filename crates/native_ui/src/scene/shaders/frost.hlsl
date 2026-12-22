// Frost: the cover behind frosted glass; the pointer wipes the fog off and it
// grows back; the crystals flash on the kick.

float4 ps(V i) : SV_Target {
    float2 vUv = i.uv;
    float aspect = uRes.x / uRes.y;
    float2 p = float2(vUv.x * aspect, vUv.y);
    float2 w = wipe(p, aspect, 0.075);
    float patchy = noise(p * 9.0 + 4.0) * 0.6 + noise(p * 23.0) * 0.4;
    float cleared = smoothstep(patchy * 0.55, patchy * 0.55 + 0.25, w.x);
    float b = 0.012;
    float3 soft = art(vUv) * 0.28 + art(vUv + float2(b, 0.0)) * 0.18 + art(vUv - float2(b, 0.0)) * 0.18
                + art(vUv + float2(0.0, b * aspect)) * 0.18 + art(vUv - float2(0.0, b * aspect)) * 0.18;
    float3 col = lerp(soft, float3(0.86, 0.9, 0.96), 0.32);
    float n1 = noise(p * 60.0);
    float n2 = noise(p * 140.0 + 7.0);
    float ridge = pow(1.0 - abs(n1 * 2.0 - 1.0), 6.0) * 0.5 + pow(1.0 - abs(n2 * 2.0 - 1.0), 10.0) * 0.4;
    float glint = pow(noise(p * 90.0 + uTime * 0.6), 18.0) * 3.0;
    float flash = 1.0 + kickNow() * 2.2;
    col += (ridge * 0.16 * flash + glint * 0.5 * flash) * float3(0.95, 0.97, 1.0);
    col += kickNow() * 0.05 * float3(0.9, 0.95, 1.0);
    float rim = smoothstep(0.0, 0.25, w.x) * (1.0 - smoothstep(0.25, 0.75, w.x));
    col *= 1.0 - rim * 0.25;
    float a = 1.0 - cleared;
    return float4(col * a, a);
}
