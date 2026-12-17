#include <metal_stdlib>
using namespace metal;

// Same layout as src/nle/gpu_mix.rs. Video stays in normalized video-range
// Y'CbCr until a filter actually needs RGB. This also preserves out-of-gamut
// colors through unmodified clips.
struct Effect {
    float4 eq, tint;
};

struct Layer {
    float4 source, destination, rotation, flip, reveal;
    float4 grade, shadows, midtones, highlights;
    uint4 flags;
    Effect effects[8];
    float4 curves[256];
};

struct Frame {
    uint4 counts;
    float4 opacity;
    Layer layers[8];
};

// Specialize away the entire grade, curves and effect stack for a plain
// video/graphic composition. Video geometry and transitions still apply.
constant bool neutral [[function_constant(0)]];
constant bool useSurface [[function_constant(1)]];
// One graded camera, with its full geometry, fades and color balance.
// The host excludes curves, effects, graphics and adjustment layers.
constant bool singleGrade [[function_constant(2)]];

static_assert(sizeof(Frame) == 36128, "interactive mix ABI");

inline float3 rgb(float3 v) {
    return saturate(v.xxx + v.y * float3(0.f, -0.344136f, 1.772f)
                          + v.z * float3(1.402f, -0.714136f, 0.f));
}

inline float3 yuv(float3 c) {
    float y = dot(c, float3(0.299f, 0.587f, 0.114f));
    return float3(y, (c.b-y)/1.772f, (c.r-y)/1.402f);
}

inline float3 adjust(float3 v, constant Layer &l, float2 pos, float2 size) {
    // Match grade_at() and creative::effects() order.
    if (l.grade.x != 1.f) v = yuv(saturate(rgb(v) * l.grade.x));
    constexpr float pivot = 111.5f / 219.f;
    // FFmpeg's 8-bit EQ uses Q12 contrast and separately rounds the
    // multiplier and offset. Identity channels bypass the filter entirely.
    if (l.grade.y != 1.f || l.grade.z != 1.f) {
        float3 gain = floor(l.grade.yzz * 4096.f) / 4096.f;
        float3 code = round(v * float3(219.f,224.f,224.f) + float3(16.f,128.f,128.f));
        float3 eq = floor(code * gain) - floor(128.f * gain) + 127.f;
        float3 mapped = (clamp(eq,0.f,255.f) - float3(16.f,128.f,128.f)) / float3(219.f,224.f,224.f);
        v = select(mapped,v,l.grade.yzz == 1.f);
    }
    if (l.flags.x) {
        float3 c = rgb(v);
        // The bundled colorbalance filter uses the sum of the extrema.
        // Its midtone band peaks at code 64 on an 8-bit gray ramp.
        float lum = max(c.r,max(c.g,c.b)) + min(c.r,min(c.g,c.b));
        float lo = saturate((0.333f - lum) * 4.f + 0.5f);
        float hi = saturate((lum - 0.667f) * 4.f + 0.5f);
        float mid = (1.f-lo) * (1.f-hi);
        c += 0.7f * (lo*l.shadows.xyz + mid*l.midtones.xyz + hi*l.highlights.xyz);
        v = yuv(saturate(c));
    }
    if (singleGrade) return v;
    if (l.flags.y & 1u) {
        uint index = uint(round(saturate(v.x) * 219.f));
        v.x = l.curves[index].x;
    }
    if (l.flags.y & 14u) {
        float3 c = rgb(v);
        uint3 index = uint3(round(c * 255.f));
        if (l.flags.y & 2u) c.r = l.curves[index.r].y;
        if (l.flags.y & 4u) c.g = l.curves[index.g].z;
        if (l.flags.y & 8u) c.b = l.curves[index.b].w;
        v = yuv(c);
    }
    for (uint i=0; i<l.flags.z; ++i) {
        constant Effect &fx = l.effects[i];
        v.x = (v.x - pivot) * fx.eq.x + pivot + fx.eq.y * (255.f / 219.f);
        v.yz = v.yz * fx.eq.z + fx.tint.xy;
        if (fx.eq.w != 1.f) {
            float y = saturate((v.x * 219.f + 16.f) / 255.f);
            float gamma = pow(y, 1.f/fx.eq.w);
            v.x += (gamma-y) * (0.65f * 255.f / 219.f);
        }
        if (fx.tint.z > 0.f) {
            float d = length((pos*2.f-1.f)*size) / length(size);
            float k = cos(d*fx.tint.z);
            // Vignette attenuates Y around 0, chroma around neutral.
            float gain = k*k*k*k;
            v *= gain;
            v.x += (gain - 1.f) * (16.f / 219.f);
        }
    }
    return v;
}

// One thread owns one NV12 chroma cell, including all four associated
// luma samples. Composite at luma resolution, downsample chroma only once.
kernel void interactive_mix(
    constant Frame &f [[buffer(0)]],
    device uchar *dst [[buffer(1)]],
    const device uchar4 *motion [[buffer(2)]],
    constant uint &hasMotion [[buffer(3)]],
    array<texture2d<float>, 6> y [[texture(0)]],
    array<texture2d<float>, 6> uv [[texture(6)]],
    array<texture2d<float>, 4> graphics [[texture(12)]],
    texture2d<float, access::write> outY [[texture(16),function_constant(useSurface)]],
    texture2d<float, access::write> outUV [[texture(17),function_constant(useSurface)]],
    uint2 block [[thread_position_in_grid]])
{
    constexpr sampler bilinear(coord::normalized, address::clamp_to_edge, filter::linear);
    const uint2 size = f.counts.xy;
    const uint2 origin = block * 2u;
    const float2 canvas = float2(size);
    float2 chroma = 0.f;
    const uint videos = singleGrade ? 1u : f.counts.z;
    for (uint sub = 0; sub < 4; ++sub) {
        uint2 xy = origin + uint2(sub & 1u, sub >> 1u);
        float2 pixel = float2(xy) + 0.5f;
        float2 normalized = pixel / canvas;
        float3 base = 0.f;
        for (uint i=0; i<videos; ++i) {
            constant Layer &l = f.layers[i];
            float2 pos = normalized;
            float3 src;
            const bool bitmap = (l.flags.w & 4u) != 0u;
            float alpha = l.grade.w;
            if (l.flags.w == 2u) {
                src = float3(y[i].read(xy).r, uv[i].read(block).rg);
            } else {
                pos = (pixel - l.destination.xy) * l.destination.zw;
                if (any(pos < 0.f) || any(pos >= 1.f)) continue;
                if ((l.flags.w & 1u) && dot(pos,l.reveal.xy) + l.reveal.z >= l.reveal.w) continue;
                float2 d = (pos-0.5f) * l.rotation.zw;
                float2 inv = d * l.rotation.x + float2(d.y, -d.x) * l.rotation.y;
                pos = (inv / l.rotation.zw) * l.flip.xy + 0.5f;
                if (any(pos < 0.f) || any(pos >= 1.f)) continue;
                float2 at = l.source.xy + pos * l.source.zw;
                if (bitmap) {
                    float4 rgba = y[i].sample(bilinear,at);
                    if (rgba.a == 0.f) continue;
                    src = yuv(rgba.rgb);
                    alpha *= rgba.a;
                } else {
                    src = float3(y[i].sample(bilinear,at).r, uv[i].sample(bilinear,at).rg);
                }
            }
            if (!bitmap) src = (src * 255.f - float3(16.f,128.f,128.f)) / float3(219.f,224.f,224.f);
            if (!neutral) src = adjust(src,l,pos,l.rotation.zw);
            src = mix(float3(l.flip.w,0.f,0.f),src,l.flip.z);
            base = mix(base,src,alpha);
        }
        if (!neutral && !singleGrade) for (uint i=f.counts.z; i<f.counts.w; ++i) {
            constant Layer &l = f.layers[i];
            base = mix(base,adjust(base,l,normalized,canvas),l.grade.w);
        }
        if (!singleGrade) for (uint i=0; i<4; ++i) {
            if (f.opacity[i] == 0.f) continue;
            // Full-size graphics share the canvas pixel grid. Direct reads
            // preserve the exact texel and avoid unnecessary filtering.
            float4 art;
            if (i==0 && hasMotion) {
                art = float4(motion[xy.y*size.x+xy.x])*(1.f/255.f);
            } else if (graphics[i].get_width() == size.x && graphics[i].get_height() == size.y) {
                art = graphics[i].read(xy);
            } else {
                art = graphics[i].sample(bilinear,normalized);
            }
            if (art.a > 0.f) base = mix(base,yuv(art.rgb),art.a*f.opacity[i]);
        }
        float code = round(saturate(base.x) * 219.f + 16.f);
        if (useSurface) outY.write(float4(code/255.f),xy);
        else dst[xy.y * size.x + xy.x] = uchar(code);
        chroma += base.yz;
    }
    uint index = size.x * (size.y + block.y) + origin.x;
    uchar2 c = uchar2(round(clamp(chroma,-2.f,2.f) * 56.f + 128.f));
    if (useSurface) outUV.write(float4(float2(c)/255.f,0.f,1.f),block);
    else { dst[index] = c.x; dst[index+1] = c.y; }
}
