// What draws a frame, for `dx12.rs`. The compiled bytes lie beside this file, because a player needs no compiler:
// TANDA_BLESS=1 cargo test -p tanda-window the_shaders_are_those_of_the_text

// From the world to the screen, with depth from 0 to 1. For text, whose places are on the screen already, it changes nothing.
cbuffer Place : register(b0) {
    float4x4 place;
};

Texture2D picture : register(t0);
// The nearest pixel, and outside of the picture it begins again
SamplerState nearest : register(s0);

struct Colored {
    float4 at : SV_Position;
    float3 color : COLOR;
};

Colored color_vs(float3 at : POSITION, float3 color : COLOR) {
    Colored corner;
    corner.at = mul(place, float4(at, 1));
    corner.color = color;
    return corner;
}

float4 color_ps(Colored seen) : SV_Target {
    return float4(seen.color, 1);
}

struct Pictured {
    float4 at : SV_Position;
    float3 color : COLOR;
    float2 uv : TEXCOORD;
    float3 haze : HAZE;
};

Pictured picture_vs(float3 at : POSITION, float3 color : COLOR, float2 uv : TEXCOORD, float3 haze : HAZE) {
    Pictured corner;
    corner.at = mul(place, float4(at, 1));
    corner.color = color;
    corner.uv = uv;
    corner.haze = haze;
    return corner;
}

// The color says what light and fog leave of the picture, and the haze what the fog adds to it.
float4 picture_ps(Pictured seen) : SV_Target {
    return float4(picture.Sample(nearest, seen.uv).rgb * seen.color + seen.haze, 1);
}
