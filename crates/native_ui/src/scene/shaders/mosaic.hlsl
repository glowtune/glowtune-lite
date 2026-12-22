// Mosaic: the cover as a wall of tiles; waves of tiles flip over, and the
// tiles under the pointer lift and light up.

float4 ps(V i) : SV_Target {
    float2 vUv = i.uv;
    float aspect = uRes.x / uRes.y;
    float2 p = float2(vUv.x * aspect, vUv.y);
    float2 w = wipe(p, aspect, 0.11);
    float cols = 30.0;
    float2 grid = float2(cols, cols / aspect);
    float2 id = floor(vUv * grid);
    float2 local = frac(vUv * grid) - 0.5;
    float sweep = frac(uTime * 0.07 - (id.x + id.y * 1.4) * 0.012);
    float flip = smoothstep(0.0, 0.06, sweep) * (1.0 - smoothstep(0.06, 0.12, sweep));
    float turn = cos(flip * 3.14159);
    float lift = w.x;
    float scale = 0.92 + lift * 0.1 + kickNow() * 0.05;
    float2 q = local / float2(max(abs(turn), 0.05), 1.0) / scale;
    float inside = step(abs(q.x), 0.5) * step(abs(q.y), 0.5);
    float2 uv = (id + 0.5 + q) / grid;
    float3 col = art(uv);
    float3 back = art((id + 0.5) / grid) * 0.7;
    col = lerp(col, back, step(turn, 0.0));
    float shade = 0.72 + 0.28 * abs(turn) + lift * 0.25 + 0.06 * hash(id);
    col *= shade;
    col += w.y * 0.05;
    float3 gap = float3(0.03, 0.028, 0.04);
    return float4(lerp(gap, col, inside), 1.0);
}
