// Pass 1 adds weighted copies of the cursor into a float target, pass 2 turns the sum into
// premultiplied color. Shapes such as rings, sparks and the caret use a distance field.

cbuffer Frame : register(b0)
{
    float2 origin;      // world position of the top left pixel
    float2 region;      // size of the rendered region in pixels
    float2 sprite_size;
    float2 hotspot;
    float4 tint;        // rgb and amount
    float opacity;
    float reserved;
    float2 padding;     // offset of the region inside of the target
    float4 tint_end;    // rgb at the end of the trail
};

Texture2D source : register(t0);
Texture2DArray cursor : register(t1); // sharp and diffused version
SamplerState sampling : register(s0);

float4 to_clip(float2 world)
{
    float2 uv = (world - origin) / region;
    return float4(uv.x * 2 - 1, 1 - uv.y * 2, 0, 1);
}

float2 corner(uint id) { return float2(id & 1, id >> 1); }

// Cursor copies

struct StampVertex
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation float weight : TEXCOORD1;
    nointerpolation float soft : TEXCOORD2;
    nointerpolation float3 color : TEXCOORD3;
};

StampVertex stamp_vs(uint id : SV_VertexID, float4 stamp : STAMP, float2 extra : SOFT)
{
    StampVertex o;
    float2 uv = corner(id);
    // Scaling around the center keeps a tapered tail on the path of the cursor body.
    float2 world = stamp.xy - hotspot + sprite_size * (0.5 + (uv - 0.5) * stamp.z);
    o.position = to_clip(world);
    o.uv = uv;
    o.weight = stamp.w;
    o.soft = extra.x;
    o.color = lerp(tint.rgb, tint_end.rgb, extra.y);
    return o;
}

float4 stamp_ps(StampVertex i) : SV_Target
{
    float4 texel = lerp(cursor.Sample(sampling, float3(i.uv, 0)), cursor.Sample(sampling, float3(i.uv, 1)), i.soft);
    texel.rgb = lerp(texel.rgb, i.color * texel.a, tint.a);
    return texel * i.weight;
}

// Shapes

struct ShapeVertex
{
    float4 position : SV_Position;
    float2 world : TEXCOORD0;
    nointerpolation float2 center : TEXCOORD1;
    nointerpolation float4 color : TEXCOORD2;
    nointerpolation float3 params : TEXCOORD3; // kind, radius, thickness
};

ShapeVertex shape_vs(uint id : SV_VertexID, float2 center : CENTER, float3 params : PARAMS, float4 color : COLOR)
{
    ShapeVertex o;
    float margin = params.y + params.z + 1.5;
    o.world = center + (corner(id) * 2 - 1) * margin;
    o.position = to_clip(o.world);
    o.center = center;
    o.color = color;
    o.params = params;
    return o;
}

float4 shape_ps(ShapeVertex i) : SV_Target
{
    float coverage;
    float d = length(i.world - i.center);
    if (i.params.x < 0.5) // ring
        coverage = saturate(0.5 + i.params.z * 0.5 - abs(d - i.params.y));
    else
    {
        float t = saturate(1 - d / i.params.y);
        coverage = i.params.x < 1.5
            ? t * t * (3 - 2 * t)                                    // glow
            : saturate(t * t * 0.55 + smoothstep(0.55, 0.85, t));    // spark: a bright core with a halo
    }
    float alpha = i.color.a * coverage;
    return float4(i.color.rgb * alpha, alpha);
}

// The caret smear: a tapered band through a list of cross sections

cbuffer Ribbon : register(b1)
{
    float4 points[28];  // position, radius, distance from the caret
    float4 ribbon_color;
    float softness;     // width of the edge at the tip in pixels
    float ribbon_length;
    float2 forward;     // direction in which the caret moved
};

float4 ribbon_ps(float4 position : SV_Position) : SV_Target
{
    float2 p = position.xy - padding + origin;
    float best = 1e6, closest = 1e6, along = 0;
    [loop] for (uint i = 0; i < 27; i++)
    {
        float4 a = points[i], b = points[i + 1];
        float2 ab = b.xy - a.xy, ap = p - a.xy;
        float at = dot(ap, ab) / max(dot(ab, ab), 1e-4);
        float t = saturate(at);
        float radius = lerp(a.z, b.z, t);
        float center = length(ap - ab * t);
        // Round joints close the outside of a bend. Near the tip they must not get longer than what
        // is left of the band, otherwise a short step would look like a disc.
        float left = (1 - lerp(a.w, b.w, t)) * ribbon_length;
        float d = center - (abs(at - t) < 1e-3 ? radius : min(radius, left * 0.5));
        best = min(best, d);
        // Brightness follows the closest point of the center line, which changes smoothly.
        if (center < closest)
        {
            closest = center;
            along = lerp(a.w, b.w, t);
        }
    }
    // Close to the caret nothing reaches ahead of it, which ends the band with a straight edge. The
    // rest may lie anywhere, for example after a turn.
    float ahead = saturate(1 - dot(p - points[0].xy, forward));
    float reach = max(points[0].z, 1);
    ahead = lerp(ahead, 1, smoothstep(reach * 1.5, reach * 3, along * ribbon_length));
    float soft = 0.7 + softness * along;
    float coverage = smoothstep(soft, -soft, best) * ahead;
    float alpha = ribbon_color.a * coverage * pow(saturate(1 - along), 1.25);
    float noise = frac(52.9829189 * frac(dot(position.xy, float2(0.06711056, 0.00583715)))) - 0.5;
    clip(alpha - 0.002);
    alpha = saturate(alpha + noise / 255);
    return float4(ribbon_color.rgb * alpha, alpha);
}

// Resolve

float4 resolve_vs(uint id : SV_VertexID) : SV_Position
{
    return float4(corner(id) * float2(4, -4) + float2(-1, 1), 0, 1);
}

float4 resolve_ps(float4 position : SV_Position) : SV_Target
{
    // The region can sit anywhere inside of the target, padding holds its offset.
    float4 sum = source.Load(int3(position.xy - padding, 0));
    clip(sum.a - 1e-4);
    float alpha = opacity * (1 - exp(-sum.a));
    float4 color = sum * (alpha / sum.a);
    // Half a step of noise hides the banding of faint gradients in 8 bit.
    float noise = frac(52.9829189 * frac(dot(position.xy, float2(0.06711056, 0.00583715)))) - 0.5;
    color.a = saturate(color.a + noise / 255);
    return float4(min(color.rgb, color.a), color.a);
}
