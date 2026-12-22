// "Dots" (DotWall.svelte): a field of soft dots in the song's colours over
// the cover, like water seen from above. The page drew every dot on a 2D
// canvas; here the CPU works out each dot (where, how big, how bright, which
// colour) into tD and this pass draws the few dots near each pixel, with the
// page's two soft drop-shadows as a glow. uC1 / uC2 = the two dot colours.
// Pixel coordinates here are from the TOP-left, like the canvas.

Texture2D<float4> tD : register(t3); // per dot: x, y, radius, alpha (< 0: colour 2)

float4 ps(V i) : SV_Target {
    float2 px = i.pos.xy;
    float sp = uSpacing;
    // The page's colours are 25 % toward white; its glow uses the colour itself.
    float3 d1 = saturate((uC1 - 0.25) / 0.75);
    float3 glowNear = lerp(d1, float3(1.0, 1.0, 1.0), 0.2);
    float s1 = 1.5 * uDotScale / 1.0;
    float s2 = 4.5 * uDotScale / 1.0;
    float3 dotC = 0.0;
    float dotA = 0.0;
    float g1 = 0.0;
    float g2 = 0.0;
    int row0 = (int)round(px.y / sp);
    [loop] for (int r = row0 - 2; r <= row0 + 2; r++) {
        int ri = r + 1;
        if (ri < 0 || ri >= (int)uGrid.y) continue;
        // JS: (row % 2) * 0.5, and -1 % 2 is -1 there.
        float off = (r % 2) * 0.5;
        int col0 = (int)round(px.x / sp - off);
        [unroll] for (int dc = -1; dc <= 1; dc++) {
            int ci = col0 + dc + 1;
            if (ci < 0 || ci >= (int)uGrid.x) continue;
            float4 d = tD.Load(int3(ci, ri, 0));
            float alpha = abs(d.w);
            float dist = length(px - d.xy);
            float cov = alpha * saturate(d.z + 0.5 - dist);
            float3 col = d.w < 0.0 ? uC2 : uC1;
            dotC += col * cov;
            dotA += cov;
            float out1 = max(0.0, dist - d.z);
            g1 += alpha * exp(-(out1 * out1) / (2.0 * s1 * s1));
            g2 += alpha * exp(-(out1 * out1) / (2.0 * s2 * s2));
        }
    }
    dotA = saturate(dotA);
    dotC = min(dotC, 1.0);
    g1 = saturate(g1);
    float a2 = saturate(g2) * 0.55;
    // shadow 1 over shadow 2, dots over both (premultiplied).
    float3 c = glowNear * g1 + d1 * a2 * (1.0 - g1);
    float a = g1 + a2 * (1.0 - g1);
    return float4(dotC + c * (1.0 - dotA), dotA + a * (1.0 - dotA));
}
