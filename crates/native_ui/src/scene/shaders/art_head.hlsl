// Shared by the cover looks of ArtWall.svelte (water, frost, mosaic,
// halftone): the cover (A fading into B), noise, the kick and the pointer's
// wipe. The covers are stored top row first; the web version flipped them
// on upload, so `art` flips the y back.

float kickNow() { return uKick * exp(-uKickT * 4.5); }
float kickRing(float2 p, float aspect, float speed, float width) {
    float d = length(p - float2(aspect * 0.5, 0.5));
    float r = uKickT * speed;
    return sin((d - r) * 60.0) * exp(-abs(d - r) * width) * uKick * exp(-uKickT * 1.6);
}

float hash(float2 p) {
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash(i), hash(i + float2(1.0, 0.0)), u.x),
                lerp(hash(i + float2(0.0, 1.0)), hash(i + float2(1.0, 1.0)), u.x), u.y);
}
float2 fitUv(float2 uv, float2 f) { return 0.5 + (uv - 0.5) * f; }
float3 texAt(Texture2D tex, float2 st) { return tex.SampleLevel(sL, float2(st.x, 1.0 - st.y), 0).rgb; }
float3 art(float2 uv) {
    return lerp(texAt(tA, fitUv(uv, uFitA)), texAt(tB, fitUv(uv, uFitB)), uMix);
}
// x: how wiped this spot is (0..1), y: a ripple running out from the wipe.
float2 wipe(float2 p, float aspect, float radius) {
    float clear = 0.0;
    float ring = 0.0;
    [loop] for (int i = 0; i < 40; i++) {
        if (i >= (int)uTrailN) break;
        float3 tr = uTrail[i].xyz;
        float age = tr.z;
        float2 c = float2(tr.x * aspect, 1.0 - tr.y);
        float d = length(p - c);
        float r = radius + age * 0.012;
        float back = 1.0 - smoothstep(uRefill * 0.35, uRefill, age);
        clear = max(clear, (1.0 - smoothstep(r * 0.45, r, d)) * back);
        ring += sin((d - age * 0.16) * 70.0) * exp(-age * 2.2) * exp(-abs(d - r) * 28.0) * 0.5;
    }
    return float2(clear, ring);
}
