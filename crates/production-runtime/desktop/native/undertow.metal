#include <metal_stdlib>
using namespace metal;

// Frame, eye/FOV, target/count, response controls, then far-to-near
// pairs of (centre, radius) and (pigment, phase). Distances are world units.
struct Scene {
    float4 frame, eye, target, controls;
    float4 school[32];
};
constant float tau = 6.2831853f;

float4 project(float3 p, constant Scene &s) {
    float3 f = normalize(s.target.xyz - s.eye.xyz);
    float3 r = normalize(cross(f, float3(0,1,0)));
    float3 d = p - s.eye.xyz;
    float z = dot(d, f);
    float2 xy = float2(dot(d, r) * s.frame.w / s.frame.z, dot(d, cross(r,f)));
    return float4(xy / tan(s.eye.w * tau / 720.0), z - .01, z);
}

float random01(uint n) {
    n = (n ^ (n >> 16)) * 0x7feb352du;
    n = (n ^ (n >> 15)) * 0x846ca68bu;
    return float(n ^ (n >> 16)) * 2.3283064365e-10;
}

float2 corner(uint v) {
    constexpr float2 coords[] = {{0,0},{1,0},{0,1},{0,1},{1,0},{1,1}};
    return coords[v % 6];
}

struct Ocean {
    float4 clip [[position]];
    float2 uv;
};

vertex Ocean ocean_vertex(uint vid [[vertex_id]]) {
    float2 uv = float2(vid == 1, vid == 2) * 2.;
    return {float4(2.*uv.x-1., 1.-2.*uv.y, 0, 1), uv};
}

fragment half4 ocean_fragment(Ocean in [[stage_in]], constant Scene &s [[buffer(0)]]) {
    float t = s.frame.x;
    float2 q = in.uv - float2(.624 + .034*sin(.165*t), -.078);
    q.x *= max(.86, s.frame.z / s.frame.w);
    float depth = q.y;
    // Sunlight scattered through a rippling surface, along diverging rays.
    float a = q.x / (depth + .36);
    float ripple = t*.096;
    float caustic = sin(17.*a + 2.*sin(5.*a-ripple) + ripple)
                  + .63*sin(41.*a-1.8*ripple) + .43*sin(86.*a + 3.*ripple)
                  + .15*sin(189.*a - 5.*ripple);
    float shafts = exp2(1.08*caustic-2.81 - 1.1*a*a);
    float sun = exp2(-4.9*dot(q,q));
    float haze = exp2(-1.33*q.x*q.x - 3.9*depth*depth);
    float3 water = float3(.007,.021,.078) + float3(.012,.149,.261)*haze;
    water += float3(.026,.38,.325) * sun + float3(.25,.33,.29)*pow(sun,5.);
    water += float3(.21,.46,.48)*shafts*exp2(-2.84*depth)*(1.+.48*s.frame.y);
    float grain = fract(52.982*fract(dot(in.clip.xy,float2(.06711,.00584)))) - .5;
    return half4(half3(water + grain*.013), 1);
}

struct Medusa {
    float4 clip [[position]];
    float2 uv;
    float2 detail;
    half3 tint;
    half light;
    uint part [[flat]];
};

float2 turn(float2 p, float a) {
    return float2(p.x*cos(a)-p.y*sin(a), p.y*cos(a)+p.x*sin(a));
}

vertex Medusa medusa_vertex(uint vid [[vertex_id]], uint id [[instance_id]],
                            constant Scene &s [[buffer(0)]]) {
    float4 pose = s.school[2*id];
    float4 pigment = s.school[2*id+1];
    float t = s.frame.x, phase = pigment.w;
    float beat = t*(2.03 + .21*sin(phase)) + phase;
    float voice = s.frame.y * s.controls.x;
    float pulse = .5 + .5*sin(beat);
    float span = .955 + .059*sin(beat) + voice*.072;
    float roll = .24*sin(phase + .51) + .126*sin(.61*t + phase);
    float pitch = -.25 + .096*sin(phase + .46*t);
    float yaw = .18*t + phase;
    float3 centre = pose.xyz + pose.w*float3(.072*sin(.42*t+phase),
                        .096*sin(.75*t+phase) + .056*sin(beat-1.) + .061*voice,
                        .162*sin(.53*t + phase));
    float3 sight = (s.eye.xyz - centre) / max(.001, distance(centre,s.eye.xyz));
    // Tilt toward the light while keeping a glimpse of the lower rim
    // in both the upper and lower portrait placements.
    pitch += .69*(sight.x*sin(roll)-sight.y*cos(roll));
    float3 p;
    uint q = vid/6;
    float2 uv = corner(vid);
    Medusa out;
    out.tint = half3(pigment.rgb);
    out.light = half((.9 + .19*pulse + .48*s.frame.y*s.controls.y)
                     * clamp(7.2/distance(s.eye.xyz,centre) - .17, .37, 1.));
    out.detail = 0;

    // A single soft, emissive volume behind each translucent animal.
    if (q == 34*64) {
        out.part = 0;
        out.uv = (uv-.5) * float2(5.,4.);
        p = float3(out.uv*span,0.);
    } else if (q < 34*64) {
        // Six folded oral arms and twenty-eight marginal filaments. The
        // contraction wave travels down each strand with a different delay.
        uint strand = q/64;
        float u = (float(q%64) + uv.y)/64.;
        float side = 2.*uv.x-1.;
        bool arm = strand < 6;
        // Keep the same filaments if the camera reorders the school.
        float seed = random01(83*uint((phase+100.)*80.) + strand + 2);
        float root = tau*(arm ? strand/6. : (strand-6)/28.);
        float a = root + yaw;
        float len = arm ? 2.3+1.39*seed : 1.56+2.38*seed;
        float y = u*len;
        float wave = 4.2*y - 1.42*t + 5.*seed + phase;
        float curl = sin(2.3*y - t + phase);
        float lobe = sin(8.*root + .31*sin(beat));
        float frill = sin(24.*root+.38*sin(beat+8.*root));
        float attach = arm ? .22 : 1.+.024*lobe+.017*frill;
        float base = arm ? .16 : -.05+.025*lobe+.012*frill;
        float r = attach*(span-.39*sin(3.14*u)) + .24*u*sin(wave);
        a += .54*sin(2.*y-t+seed*7.)*u;
        float2 xy = r*float2(cos(a), sin(a));
        xy.x += u*(.33*curl + .29*sin(phase - .46*t) + .1*voice);
        xy.y += .24*u*cos(wave*.61);
        float fold = sin(2.35*wave + 1.2*sin(1.5*wave));
        float width = arm ? .087*(1.+.52*fold) : .0055;
        width *= (1.-.8*u)*(1.+.21*voice);
        // Grow subpixel filaments to a pixel and conserve their light.
        float pixel = distance(centre,s.eye.xyz) * 2.*tan(s.eye.w*tau/720.)/(pose.w*s.frame.w);
        float size = max(pixel, width);
        float twist = arm ? .98*sin(wave) : 0.;
        p = float3(xy.x + side*size*cos(twist), -y+base, xy.y + side*size*sin(twist));
        out.uv = float2(side,u);
        out.detail = float2(width/size, fold);
        out.part = arm ? 1 : 2;
    } else {
        // 96 meridians, 17 rings across the dome and 3 along the fluted skirt.
        float2 mesh = float2((q-2177)%96,(q-2177)/96) + uv;
        float a = mesh.x*tau/96.;
        float v = min(1.,mesh.y/17.);
        float edge = max(0.,(mesh.y-17.)/3.);
        float polar = v*1.608;
        float lobe = sin(8.*a + .31*sin(beat));
        float frill = sin(24.*a+.38*sin(beat+8.*a));
        float r = sin(polar)*span*(1.+.024*lobe*v + .017*v*v*frill) - .034*edge;
        float h = (1.-.112*pulse + voice*.062)*cos(polar)
                + v*v*(.025*lobe + .012*frill) - edge*(.069+.037*frill);
        float2 dir = float2(cos(a+yaw),sin(a+yaw));
        p = float3(dir.x*r,h,dir.y*r);
        float3 n = float3(dir.x*sin(polar),cos(polar),dir.y*sin(polar));
        n.yz = turn(n.yz,pitch);
        n.xy = turn(n.xy,roll);
        out.uv = float2(a,v+edge*.15);
        out.detail = float2(dot(n,sight),dot(n,float3(-.23,.87,.43)));
        out.part = 3;
    }
    p.yz = turn(p.yz,pitch);
    p.xy = turn(p.xy,roll);
    out.clip = project(centre + pose.w*p,s);
    return out;
}

fragment half4 medusa_fragment(Medusa in [[stage_in]]) {
    float2 uv = in.uv;
    float3 tint = float3(in.tint);
    float3 warm = mix(tint, float3(1.,.91,.84), .51);
    warm += float3(.08,.095,-.16)*tint.r;
    float light = in.light;
    if (in.part == 0) {
        float bloom = exp2(-1.5*dot(uv,uv));
        float heart = uv.x*uv.x + 13.*uv.y*uv.y;
        float3 c = tint*(.32*bloom + .58*exp2(-2.6*heart)) +
                   warm*.94*exp2(-8.*heart) + 1.22*exp2(-18.*heart);
        return half4(half3(light*c),0);
    }
    if (in.part < 3) {
        float side = abs(uv.x);
        float alpha = in.detail.x * (1.-uv.y*uv.y);
        float sheen = .5+.5*in.detail.y;
        if (in.part == 1) {
            alpha *= smoothstep(.0,.081,uv.y)*(.28 + .21*sheen + .4*smoothstep(.74,.99,side));
        } else {
            alpha *= .87*(1.-smoothstep(.28,1.,side));
        }
        return half4(half3(mix(tint,warm,.47+.53*sheen)*light*alpha), half(.58*alpha));
    }
    float a = uv.x, v = uv.y;
    float facing = in.detail.x;
    float fresnel = exp2(-7.*abs(facing));
    float reflection = pow(saturate(in.detail.y),17.);
    float glint = smoothstep(.56,.9,in.detail.y)*exp2(-88.*abs(facing-.17));
    float seam = abs(sin(4.*a + .18*sin(v*4.+8.*a)));
    float line = clamp(.84*fwidth(seam),.026,.2);
    float vein = (1.-smoothstep(0.,line,seam))*smoothstep(.08,.56,v);
    float rim = exp2(-88.*abs(v-.992));
    float skirt = smoothstep(.99,1.035,v);
    float lace = exp2(-64.*abs(v-1.13));
    float cell = .5+.5*sin(a*24.+2.*sin(v*8.));
    float front = smoothstep(-.08,.24,facing);
    float3 c = tint * (.25+.34*front+.28*fresnel+.13*cell*v*v);
    c += warm*(.18*fresnel + .58*reflection + .48*vein + .85*rim + .85*lace);
    c = mix(c,warm*(.54+.34*cell+.4*lace),skirt);
    float opacity = .28+.32*front+.16*skirt;
    return half4(half3(c*light),half(opacity));
}

struct Snow {
    float4 clip [[position]];
    float2 local;
    half intensity;
};

vertex Snow snow_vertex(uint vid [[vertex_id]], uint id [[instance_id]],
                        constant Scene &s [[buffer(0)]]) {
    float t = s.frame.x;
    float z = random01(id*4+1);
    float x = random01(id*4+2);
    float y = fract(random01(id*4+3) + t*(.012+.008*z));
    float k = random01(id*4+4);
    float3 p = float3((x-.5)*1.32 + .023*sin(t*.43+21.*k+5.*y),
                      (y-.5)*1.38,0.);
    p.x *= s.frame.z/s.frame.w;
    p.xy *= (2.3+9.*z)*2.*tan(s.eye.w*tau/720.);
    p.z = 2.7-9.*z;
    float4 clip = project(p,s);
    float2 uv = corner(vid)*2.-1.;
    float radius = (.0014+.0024*k + .010*exp2(-72.*z))*min(s.frame.z,s.frame.w);
    clip.xy += uv*radius*2./s.frame.zw*clip.w;
    float intensity = (.064+.22*k)*(.64+.36*sin(7.*x+t*1.8+22.*k))*(1.+.71*s.frame.y);
    return {clip,uv,half(intensity*smoothstep(0.,.09,min(y,1.-y)))};
}

fragment half4 snow_fragment(Snow in [[stage_in]]) {
    half d = half(dot(in.local,in.local));
    half glow = .71h*exp2(-16.h*d)+.29h*exp2(-4.8h*d);
    return half4(half3(.61h,.94h,1.h)*glow*in.intensity,0);
}
