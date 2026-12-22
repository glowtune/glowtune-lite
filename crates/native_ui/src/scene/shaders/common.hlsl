// Shared by every wallpaper shader: the uniforms (one layout for all looks),
// the textures, and a full-screen triangle.
//
// Coordinates follow the web versions (WebGL): `uv` and `fragCoord` start at
// the BOTTOM-left, so the ported maths stays as it was.

cbuffer U : register(b0) {
    float2 uRes;     // drawing size, px
    float uTime;     // seconds of wallpaper time (stands still while paused)
    float uKick;     // kick strength (meaning per look)
    float3 uC1;      // colours (meaning per look)
    float uMix;      // 0..1: old cover (A) → new cover (B)
    float3 uC2;
    float uRefill;   // seconds until a wiped spot is covered again
    float2 uFitA;    // cover-fit of A / B
    float2 uFitB;
    float2 uLvA;     // ASCII: dark and light points of A / B
    float2 uLvB;
    float2 uCell;    // ASCII: one character, px
    float uNGlyph;   // ASCII: characters in the atlas
    float uCalm;     // 1 = motion on, 0 = still (reduced motion)
    float uSwap;     // ASCII: how far the new cover has typed in
    float uKickT;    // seconds since the kick
    float uHoles;    // Silk: holes in use
    float uTrailN;   // pointer trail points in use
    float2 uGrid;    // Dots: dots across / down (+2 each)
    float uSpacing;  // Dots: px between dots
    float uDotScale; // Dots: px per 1920-wide px
    float4 uHole[4];   // Silk: x, y, w, h (screen fractions, from the top)
    float4 uTrail[40]; // pointer trail: x, y (from the top), age s
};

Texture2D tA : register(t0);
Texture2D tB : register(t1);
Texture2D tG : register(t2);
SamplerState sL : register(s0);

struct V {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

V vs(uint id : SV_VertexID) {
    // (-1,-1), (-1,3), (3,-1): clockwise, so Direct3D doesn't cull it.
    float2 p = float2(id & 2, (id << 1) & 2) * 2.0 - 1.0;
    V o;
    o.pos = float4(p, 0.0, 1.0);
    o.uv = p * 0.5 + 0.5;
    return o;
}

// gl_FragCoord.xy: pixel centre, from the bottom-left.
float2 fragCoord(V i) { return float2(i.pos.x, uRes.y - i.pos.y); }
