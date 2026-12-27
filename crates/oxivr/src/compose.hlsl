// Draws one layer of a LibOVR frame over the whole view of one eye.
//
// `oxivr_core::compose` fills the constants and explains them. `shade` in its tests follows
// `ps_main` line by line, so a change here belongs there too.
//
// Compiled with IEEE strictness: every comparison with NaN is false, and the code relies on it.

cbuffer View : register(b0) {
    float4 view; // tangents: left, right, up, down
};

cbuffer Layer : register(b1) {
    row_major float3x4 ray;
    row_major float3x4 map;
    float4 rect;
    float4 depth_rect;
    float4 projection;
    uint kind;
    uint bottom_left;
    uint distance_from;
    uint solid;
};

Texture2DArray<float4> picture : register(t0);
TextureCubeArray<float4> cube : register(t1);
Texture2DArray<float> depth : register(t2);
Texture2DMSArray<float> depth_ms : register(t3);
Texture2DArray<uint> depth_24 : register(t4); // the upper 8 bits are not depth
SamplerState sampling : register(s0);

struct Pixel {
    float4 position : SV_Position;
    float2 tangent : TANGENT;
};

// One triangle that covers the target.
Pixel vs_main(uint id : SV_VertexID) {
    float2 corner = float2((id << 1) & 2, id & 2);
    Pixel p;
    p.position = float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
    p.tangent = float2(corner.x * (view.x + view.y) - view.x, view.z - corner.y * (view.z + view.w));
    return p;
}

float4 ps_main(Pixel p, out float out_depth : SV_Depth) : SV_Target {
    float3 d = mul((float3x3)ray, float3(p.tangent, -1));
    float3 eye = float3(ray[0].w, ray[1].w, ray[2].w);
    float2 tangent = d.xy / -d.z;
    float2 place = 0.5; // in the viewport, from its top left corner
    float2 uv = 0;      // in the texture
    float t = 0;        // metres along the view axis of the output eye
    bool hit = true;
    switch (kind) {
    case 0: // eye
    case 1: { // octilinear
        place = float2(tangent.x + map[0].x, map[0].z - tangent.y) / map[0].yw;
        hit = -d.z > 0.01;
        uv = rect.xy + place * rect.zw;
        if (kind == 1) {
            float2 ndc = float2(2 * place.x - 1, 1 - 2 * place.y);
            float2 warp = float2(ndc.x < 0 ? map[1].x : map[1].y, ndc.y < 0 ? map[1].w : map[1].z);
            float2 size = float2(ndc.x < 0 ? map[2].x : map[2].y, ndc.y < 0 ? map[2].w : map[2].z);
            ndc /= 1 + dot(abs(ndc), warp);
            uv = rect.xy + map[2].xz + ndc * float2(1, -1) * (1 + warp) * size;
            place = (uv - rect.xy) / rect.zw;
        }
        break;
    }
    case 2: { // matrix
        float3 q = mul(map, float4(d.x, -d.y, -d.z, 1));
        hit = -d.z > 0.01;
        uv = q.xy / q.z;
        place = (uv - rect.xy) / rect.zw;
        break;
    }
    case 3: { // quad
        t = -eye.z / d.z;
        float2 at = eye.xy + t * d.xy;
        hit = t > 0;
        place = float2(at.x / map[0].x + 0.5, 0.5 - at.y / map[0].y);
        uv = rect.xy + place * rect.zw;
        break;
    }
    case 4: { // cylinder, always its far side
        float a = dot(d.xz, d.xz);
        float b = dot(eye.xz, d.xz);
        float c = dot(eye.xz, eye.xz) - map[0].x * map[0].x;
        float root = b * b - a * c;
        t = (sqrt(max(root, 0)) - b) / a;
        float3 at = eye + t * d;
        hit = root >= 0 && t > 0;
        place = float2(atan2(at.x, -at.z) / map[0].y + 0.5, 0.5 - at.y / map[0].z);
        uv = rect.xy + place * rect.zw;
        break;
    }
    }

    // Before the first discard, because the mip level needs all four pixels of a block.
    float4 color;
    if (kind == 5) color = cube.Sample(sampling, float4(d, 0));
    else color = picture.Sample(sampling, float3(uv.x, bottom_left ? 1 - uv.y : uv.y, 0));

    // One by one: min() would drop a NaN and let the pixel through.
    bool inside = hit && place.x > 0 && place.x < 1 && place.y > 0 && place.y < 1;
    if (!inside) discard;
    float edge = min(min(place.x, 1 - place.x), min(place.y, 1 - place.y));
    color = saturate(color) * saturate(500 * edge);

    if (distance_from == 1 || distance_from == 2 || distance_from == 5) {
        float2 at = depth_rect.xy + place * depth_rect.zw;
        if (bottom_left) at.y = 1 - at.y;
        uint w, h, n, s;
        float z;
        if (distance_from == 1) {
            depth.GetDimensions(w, h, n);
            z = depth.Load(int4(at * float2(w, h), 0, 0));
        } else if (distance_from == 2) {
            depth_ms.GetDimensions(w, h, n, s);
            z = depth_ms.Load(int3(at * float2(w, h), 0), s / 2); // like the original
        } else {
            depth_24.GetDimensions(w, h, n);
            z = (depth_24.Load(int4(at * float2(w, h), 0, 0)) & 0xFFFFFF) / 16777215.0;
        }
        t = projection.y / (projection.x - projection.z * z) * projection.w / -d.z;
    }
    // Not saturate(): it makes 0 of NaN, and the scene would hide every panel. NaN means far away.
    out_depth = distance_from == 3 ? 0 : distance_from != 4 && t < 100 ? max(t, 0) / 100 : 1;
    if (solid && color.a <= 0.5) discard;
    return color;
}
