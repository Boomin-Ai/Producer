#ifndef NR_WORLD_SOFTWARE
#include <metal_stdlib>
using namespace metal;

struct Shot {
    float4 eye, right, up, forward;
    float4 projection; // horizontal and vertical focal scales, near, far
    float4 sun, sunlight, ambient;
};
struct Instance {
    float4 position, size, rotation, color;
    float4 surface; // roughness, metallic, emission, minor radius
    float4 detail;  // engraving frequency XY, primitive, input slot
    float4 reflection; // source slot, specular strength, diffuse spill
};
struct Vertex {
    float4 clip [[position]];
    float3 world, normal;
    float2 uv;
    float4 albedoMetal, emissionRough;
};
float3 rotate_xyz(float3 v, float3 r) {
    float3 c=cos(r), s=sin(r);
    float3 a=float3(v.x, c.x*v.y-s.x*v.z, s.x*v.y+c.x*v.z);
    float3 b=float3(c.y*a.x+s.y*a.z, a.y, -s.y*a.x+c.y*a.z);
    return float3(c.z*b.x-s.z*b.y,s.z*b.x+c.z*b.y,b.z);
}
vertex Vertex mesh_vertex(uint index [[vertex_id]],device const float2 *grid [[buffer(0)]],
                          constant Shot &shot [[buffer(1)]],constant Instance &obj [[buffer(2)]]) {
    bool custom=obj.detail.z==4;
    bool clip=obj.detail.z==5;
    float2 uv=(custom||clip)?float2(0):grid[index];
    float u=uv.x*6.2831853, v=uv.y*6.2831853;
    float3 p,n;
    uint mesh=uint(obj.detail.z);
    Vertex out;
    out.albedoMetal=float4(obj.color.rgb,obj.surface.y);out.emissionRough=float4(0,0,0,obj.surface.x);
    if(clip){
        device const uint *header=reinterpret_cast<device const uint *>(grid);
        uint count=header[0],indices=header[1],frames=header[2],fps=header[3],id=index;
        device const uchar4 *colors=reinterpret_cast<device const uchar4 *>(header+4+indices);
        device const short *poses=reinterpret_cast<device const short *>(colors+count);
        float time=frames==1 ? 0.0 : fmod(max(0.0,shot.eye.w+obj.position.w)*float(fps),float(frames));
        uint frame=uint(time);
        device const short *a=poses+8*(frame*count+id);
        device const short *b=poses+8*(((frame+1)%frames)*count+id);
        p=mix(float3(a[0],a[1],a[2]),float3(b[0],b[1],b[2]),fract(time))/8192.0;
        n=normalize(mix(float3(a[4],a[5],a[6]),float3(b[4],b[5],b[6]),fract(time))+float3(1e-5));
        out.albedoMetal=float4(pow(float3(colors[id].rgb)/255.0,float3(2.2))*obj.color.rgb,obj.surface.y);
        out.emissionRough=float4(0,0,0,obj.surface.x);
    } else if(custom){
        device const float4 *v=reinterpret_cast<device const float4 *>(grid)+4*index;
        p=v[0].xyz;n=v[1].xyz;out.albedoMetal=v[2];out.emissionRough=float4(v[3].xyz,v[1].w);
    } else if(mesh==0) {
        float a=uv.y*3.14159265;
        n=float3(cos(u)*sin(a),cos(a),sin(u)*sin(a)); p=n;
    } else if(mesh==1) {
        float2 axis=float2(cos(u),sin(u));
        n=float3(axis*cos(v),sin(v));
        p=float3(axis,0)+obj.surface.w*n;
    } else {
        p=float3(uv.x*2-1,1-uv.y*2,0); n=float3(0,0,1);
    }
    out.uv=uv; out.world=rotate_xyz(p*obj.size.xyz,obj.rotation.xyz)+obj.position.xyz;
    out.normal=normalize(rotate_xyz(n/obj.size.xyz,obj.rotation.xyz));
    float3 delta=out.world-shot.eye.xyz;
    float z=dot(delta,shot.forward.xyz);
    float near=shot.projection.z, far=shot.projection.w;
    out.clip=float4(dot(delta,shot.right.xyz)*shot.projection.x,
                    dot(delta,shot.up.xyz)*shot.projection.y,
                    far*(z-near)/(far-near), z);
    return out;
}
float ruling(float coord,float count) {
    float x=coord*count;
    float d=abs(fract(x+0.5)-0.5);
    float w=max(fwidth(x),0.0001);
    return count>0 ? (1-smoothstep(0.35*w,1.4*w,d))*(1-smoothstep(0.22,0.65,w)):0;
}
#endif

// Optional armillary finish, evaluated with the same bounded math in Metal and
// the offline software renderer. No authored code, probes or extra textures.
#ifdef NR_WORLD_SOFTWARE
typedef simd_float3 float3;
#define WR_DOT(a,b) simd_dot(a,b)
#define WR_SINE(x) sinf(x)
#define WR_ABS(x) fabsf(x)
#define WR_FLOOR(x) floorf(x)
#define WR_SAT(x) fminf(1.f,fmaxf(0.f,(x)))
#else
#define WR_DOT(a,b) dot(a,b)
#define WR_SINE(x) sin(x)
#define WR_ABS(x) abs(x)
#define WR_FLOOR(x) floor(x)
#define WR_SAT(x) saturate(x)
#endif

static inline float celestialHash(uint h) {
    h^=h>>16; h*=0x7feb352du; h^=h>>15; h*=0x846ca68bu;
    return (float)((h^(h>>16))>>8)*(1.f/16777216.f);
}
static inline float celestialNoise(float x,float y) {
    float i=WR_FLOOR(x),j=WR_FLOOR(y);
    uint h=(uint)(int)i*197411u+(uint)(int)j*794311u;
    float a=x-i,b=y-j;
    a=a*a*(3.f-2.f*a); b=b*b*(3.f-2.f*b);
    return (celestialHash(h)*(1.f-a)+celestialHash(h+197411u)*a)*(1.f-b)
          +(celestialHash(h+794311u)*(1.f-a)+celestialHash(h+991722u)*a)*b;
}
static inline float celestialStripe(float value,float radius){
    float k=value/radius;
    return 1.f/(1.f+k*k);
}

static inline float3 celestialFinish(float3 lit,float3 base,float3 n,float3 view,
                                   float rough,float metal,float shine,float etch,
                                   uint mesh,float seconds) {
    float nv=WR_SAT(WR_DOT(n,view));
    float fresnel=(1.f-nv)*(1.f-nv);
    float3 cool={.32f,.65f,1.f},amber={1.f,.58f,.23f},ivory={1.f,.88f,.62f};
    if(mesh==0u) {
        if(rough>=.10f) {
            // Fold a low-frequency flow field into alternating planetary bands.
            float h=n.y-.29f*n.x+.15f*n.z;
            float x=n.x+.42f*n.z+.028f*seconds;
            float cloud=celestialNoise(x*5.f,h*9.f);
            h+=.064f*(cloud-.5f)+.027f*WR_SINE(12.f*x+cloud*7.f);
            float grain=celestialNoise(x*39.f,h*134.f);
            float belt=celestialNoise(x*13.f+grain*.28f,h*50.f);
            float fold=celestialNoise(x*3.f,h*23.f+belt*.68f);
            float storm=.37f*fold+.31f*belt+.12f*grain+.2f*cloud;
            float3 air=base.z>base.x ? cool : ivory;
            float cloudbank=WR_SAT((storm-.48f)*3.68f);
            lit=lit*(.40f+.66f*storm)+air*(cloudbank*cloudbank)*(.13f+.12f*nv);
            lit+=air*fresnel*(.18f+.29f*fresnel);
        } else {
            // The silhouetted body of a solar eclipse picks up the corona.
            lit=lit*(.84f+.05f*celestialNoise(n.x*180.f,n.y*180.f));
            lit+=ivory*fresnel*fresnel*.37f+amber*fresnel*.14f;
        }
    } else if(mesh==1u && metal>.50f) {
        float3 r=n*(2.f*WR_DOT(n,view))-view;
        // Analytic reflection cards and a broad sunset horizon. Retain fine
        // etched tick marks even when the brass catches a specular highlight.
        float sky=r.y+.22f*r.x-.10f*r.z;
        float band=.016f+rough*.17f;
        float sun=celestialStripe(sky-.11f,band);
        float bounce=celestialStripe(sky+.43f,band*1.9f);
        float window=celestialStripe(r.x-.47f*r.z+.53f,band*.91f);
        float blue=celestialStripe(sky-.59f,band*3.3f);
        float3 studio=base*(.09f+.32f*(.5f+.5f*sky)) + cool*blue*.29f
            + ivory*(sun*.68f+window*.41f)+amber*bounce*.42f;
        float3 metalColor=lit*(.47f+shine*.10f)+studio*(base+.12f)*(.86f+.5f*fresnel);
        lit=metalColor*(1.f-.37f*etch)+ivory*(etch*.36f+sun*sun*.16f+fresnel*.11f);
    }
    // Soft shoulder on sunlit metal so the filigree survives bright highlights.
    float3 hot=(lit-.68f);
    hot.x=WR_SAT(hot.x);hot.y=WR_SAT(hot.y);hot.z=WR_SAT(hot.z);
    return lit-hot+hot/(1.f+2.5f*hot);
}

// Four broad light lobes from this frame only. No readback, history or
// dependence on output aspect. Alpha gates each tap before interpolation.
#ifdef NR_WORLD_SOFTWARE
typedef simd_float4 SpillTap;
#else
typedef float4 SpillTap;
#endif
typedef struct { float3 tl,tr,bl,br; } SpillProbe;
static inline float3 spillEnergy(SpillTap tap) {
    return tap.xyz*tap.xyz*tap.w;
}
static inline float3 sourceSpill(float3 lit,float3 base,float3 n,float metal,float amount,SpillProbe p) {
    float x=.5f+.4f*n.x, y=.5f-.4f*n.y;
    float3 bounce=((1.f-x)*p.tl+x*p.tr)*(1.f-y)+((1.f-x)*p.bl+x*p.br)*y;
    bounce*=amount*(.55f+.45f*n.z)*(1.f-.42f*metal)*(.6f+.4f*base);
    return (lit+bounce)/(1.f+bounce);
}

#ifndef NR_WORLD_SOFTWARE
static inline SpillProbe sampleSpill(texture2d<float> image,sampler s) {
    SpillProbe p={spillEnergy(image.sample(s,float2(.25,.25))),spillEnergy(image.sample(s,float2(.75,.25))),
                  spillEnergy(image.sample(s,float2(.25,.75))),spillEnergy(image.sample(s,float2(.75,.75)))};
    return p;
}
fragment float4 mesh_surface(Vertex in [[stage_in]],constant Shot &shot [[buffer(1)]],
             constant Instance &obj [[buffer(2)]],texture2d<float> first [[texture(0)]],
             texture2d<float> second [[texture(1)]],texture2d<float> environmentMap [[texture(2)]],sampler linear_sample [[sampler(0)]]) {
    uint kind=uint(obj.detail.z);
    float2 xy=2*in.uv-1;
    if(kind==3 && dot(xy,xy)>1) discard_fragment();
    float3 n=normalize(in.normal),l=normalize(shot.sun.xyz);
    float3 view=normalize(shot.eye.xyz-in.world);
    float nl=max(dot(n,l),0.0), nv=saturate(dot(n,view));
    float3 base=obj.color.rgb;
    float metallic=obj.surface.y;
    float engraving=max(ruling(in.uv.x,obj.detail.x), ruling(in.uv.y,obj.detail.y));
    float3 h=normalize(l+view+float3(0.00001));
    float spec=pow(saturate(dot(h,n)),mix(128.0,5.0,obj.surface.x));
    float rim=pow(1-nv,3.2);
    float3 rgb=base*(shot.ambient.rgb+shot.sunlight.rgb*(0.10+0.90*nl)*(1-0.42*metallic))
        +shot.sunlight.rgb*mix(float3(0.17),base,metallic)*spec
        +base*(obj.surface.z+rim*(0.35+metallic*0.60))
        +engraving*(base+float3(0.10))*0.62;
    if(obj.rotation.w>0.5 && kind<=1)
        rgb=celestialFinish(rgb,base,n,view,obj.surface.x,metallic,obj.surface.z,engraving,kind,shot.eye.w);
    if(kind==4 || kind==5) {
        float metal=in.albedoMetal.w, rough=clamp(in.emissionRough.w,0.04,1.);
        float3 reflection=reflect(-view,n);
        float sky=smoothstep(-0.2,0.8,reflection.y);
        float soft=0.025+rough*0.38;
        float stripe=exp(-abs(reflection.y-0.22)/soft)+0.65*exp(-abs(reflection.x+0.6)/soft);
        float3 environment=mix(float3(.09,.043,.025),float3(.20,.34,.54),sky)
            +float3(1.6,.82,.27)*stripe;
        if(shot.ambient.w>0.5){
            constexpr sampler probeSampler(coord::normalized,s_address::repeat,t_address::clamp_to_edge,filter::linear,mip_filter::linear);
            float2 envUV=float2(.5+atan2(reflection.x,reflection.z)/6.2831853,acos(clamp(reflection.y,-1.,1.))/3.14159265);
            environment=environmentMap.sample(probeSampler,envUV,level(rough*float(environmentMap.get_num_mip_levels()-1))).rgb*2.6;
        }
        float3 c=in.albedoMetal.rgb;
        rgb=c*(shot.ambient.rgb+nl*shot.sunlight.rgb)*(1-metal)+environment*mix(float3(.04),c,metal)+in.emissionRough.rgb;
        rgb=sqrt(saturate(rgb/(0.65+rgb)));
    }
    if(obj.reflection.z>0) {
        SpillProbe p=obj.reflection.x<.5 ? sampleSpill(first,linear_sample) : sampleSpill(second,linear_sample);
        rgb=sourceSpill(rgb,in.albedoMetal.xyz,n,in.albedoMetal.w,obj.reflection.z,p);
    }
    // Project a source onto a virtual plane in the reflected view direction.
    // Transparent and disconnected sources leave the base material untouched.
    if(obj.reflection.y>0) {
        float3 r=reflect(-view,n);
        float2 uv=0.5+float2(-r.x,-r.y)*0.5;
        float4 reflected=obj.reflection.x<0.5 ? first.sample(linear_sample,uv):second.sample(linear_sample,uv);
        float gain=obj.reflection.y*(1.0-obj.surface.x)*smoothstep(-0.1,0.25,r.z);
        rgb=mix(rgb,reflected.rgb,gain*reflected.a);
    }
    if(obj.detail.w>=0) {
        bool a=obj.detail.w<0.5;
        float2 extent=a ? float2(first.get_width(),first.get_height()):float2(second.get_width(),second.get_height());
        float aspect=(obj.size.x/obj.size.y)/(obj.color.w>0 ? obj.color.w : extent.x/extent.y);
        float2 uv=0.5+(in.uv-0.5)*min(float2(aspect,1/aspect),1.0);
        float4 video=a ? first.sample(linear_sample,uv):second.sample(linear_sample,uv);
        rgb=mix(rgb,video.rgb,video.a);
    }
    if(shot.sun.w>0.) {
        float range=length(shot.eye.xyz-in.world);
        float mist=1.-exp(-range*shot.sun.w);
        float forwardGlow=pow(saturate(dot(-view,l)),8.);
        float3 horizon=mix(float3(.59,.735,.84),float3(1.,.839,.635),forwardGlow);
        rgb=mix(rgb,horizon,mist);
    }
    return float4(rgb,1);
}

#endif
