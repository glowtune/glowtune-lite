// "Silk" (SilkWall.svelte): sheer silk in the song's colours folding slowly
// around a hole, the cover showing through. uC1 = light, uC2 = shade.

// Corner values from exact whole-number math (a permutation polynomial
// mod 289), so every GPU gets the very same value for the same corner. The
// old frac(x * 456.21) hash came out a hair different on some GPUs, and the
// fold lighting turned the seams between cells into thin lines.
// (floor, not fmod: fmod keeps the sign of negative corners.)
float wrap289(float x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
float perm(float x) { return wrap289((34.0 * x + 1.0) * x); }
float hash(float2 p) {
    return perm(wrap289(perm(wrap289(p.x)) + wrap289(p.y))) * (1.0 / 289.0);
}
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    // Each corner from floor() of its own point, not "i + 1" (as SilkWall).
    float a = hash(i);
    float b = hash(floor(p + float2(1.0, 0.0)));
    float c = hash(floor(p + float2(0.0, 1.0)));
    float d = hash(floor(p + float2(1.0, 1.0)));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}
float fbm(float2 p) {
    float v = 0.0, a = 0.5;
    [unroll] for (int i = 0; i < 4; i++) {
        v += a * noise(p);
        // GLSL mat2(1.6, 1.2, -1.2, 1.6) * p
        p = float2(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y);
        a *= 0.5;
    }
    return v;
}
float cloth(float2 p, float t) {
    float2 q = float2(fbm(p * 0.9 + float2(0.0, t * 0.025)), fbm(p * 0.9 + float2(5.2, -t * 0.02)));
    float2 w = p + 1.8 * q;
    return 0.6 * sin(w.x * 2.6 + w.y * 1.5 + q.y * 6.0) + 0.4 * fbm(w * 1.6 + t * 0.015);
}
float sdbox(float2 p, float2 b, float r) {
    float2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
float smin(float a, float b, float k) {
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return lerp(b, a, h) - k * h * (1.0 - h);
}

float4 ps(V i) : SV_Target {
    float aspect = uRes.x / uRes.y;
    float2 p = float2(i.uv.x * aspect, i.uv.y);
    float t = uTime;

    float e = 2.0 / uRes.y;
    float h = cloth(p, t);
    float hx = cloth(p + float2(e, 0.0), t) - h;
    float hy = cloth(p + float2(0.0, e), t) - h;
    float3 n = normalize(float3(-hx / e * 0.1, -hy / e * 0.1, 1.0));
    float3 L = normalize(float3(-0.45, 0.55, 0.7));
    float diff = saturate(dot(n, L));
    float spec = pow(saturate(dot(reflect(-L, n), float3(0.0, 0.0, 1.0))), 22.0);
    float3 silk = lerp(uC2 * 0.9, uC1, smoothstep(0.3, 1.0, diff)) + spec * 0.2;

    float d = 10.0;
    [loop] for (int k = 0; k < 4; k++) {
        if (k >= (int)uHoles) break;
        float4 hb = uHole[k];
        float2 c = float2((hb.x + hb.z * 0.5) * aspect, 1.0 - (hb.y + hb.w * 0.5));
        float2 b = float2(hb.z * 0.5 * aspect, hb.w * 0.5);
        d = smin(d, sdbox(p - c, b, 0.06), 0.2);
    }
    d -= 0.03;
    d += (fbm(p * 1.8 + float2(h * 0.6, t * 0.03)) - 0.5) * 0.2;

    float silkA = smoothstep(-0.01, 0.09, d);
    float rim = (1.0 - silkA) * smoothstep(-0.22, 0.0, d);
    float sheer = silkA * lerp(0.30, 0.62, smoothstep(0.25, 1.0, diff));
    float a = sheer + rim * 0.55 * (1.0 - silkA);
    return float4(silk * sheer, a);
}
