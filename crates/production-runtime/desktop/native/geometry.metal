#ifndef NR_WORLD_SOFTWARE
#include <metal_stdlib>
using namespace metal;

struct Shot {
    float4 eye, right, up, forward;
    float4 projection; // horizontal and vertical focal scales, near, far
    float4 sun, sunlight, ambient;
    float4 shadowU, shadowV, shadowZ, lampUV, actorU, actorV, actorZ, mirror;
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
    uint instance [[flat]];
#ifdef NR_SURFACES
    uint finish [[flat]];
    float3 plane;
#endif
};
float3 rotate_xyz(float3 v, float3 r) {
    if(all(r==0.))return v;
    float3 c=cos(r), s=sin(r);
    float3 a=float3(v.x, c.x*v.y-s.x*v.z, s.x*v.y+c.x*v.z);
    float3 b=float3(c.y*a.x+s.y*a.z, a.y, -s.y*a.x+c.y*a.z);
    return float3(c.z*b.x-s.z*b.y,s.z*b.x+c.z*b.y,b.z);
}
#ifdef NR_SURFACES
static inline float3 shadowCoord(float3 p,constant Shot &s) {
    float4 h=float4(p,1.);
    return float3(dot(s.shadowU,h),dot(s.shadowV,h),dot(s.shadowZ,h));
}
vertex float4 shadow_vertex(uint index [[vertex_id]],device const uint *header [[buffer(0)]],
                            constant Shot &shot [[buffer(1)]],constant Instance &obj [[buffer(2)]]) {
    uint count=header[0],frames=header[2];
    device const short *poses=reinterpret_cast<device const short *>(header+4+header[1]+count)+8*index;
    float time=frames==1?0.:fmod(max(0.,shot.eye.w+obj.position.w)*float(header[3]),float(frames));
    device const short *v=poses+8*count*uint(time);
    device const short *w=poses+8*count*((uint(time)+1)%frames);
    float3 p=mix(float3(v[0],v[1],v[2]),float3(w[0],w[1],w[2]),fract(time))*(obj.size.xyz/8192.);
    float3 q=shadowCoord(rotate_xyz(p,obj.rotation.xyz)+obj.position.xyz,shot);
    return float4(q.x*2.-1.,1.-q.y*2.,q.z,1.);
}
#endif
vertex Vertex mesh_vertex(uint index [[vertex_id]],device const float2 *grid [[buffer(0)]],
                          constant Shot &shot [[buffer(1)]],constant Instance *objects [[buffer(2)]],uint iid [[instance_id]]) {
    constant Instance &obj=objects[iid];
    bool custom=obj.detail.z==4;
    bool clip=obj.detail.z==5;
    float2 uv=(custom||clip)?float2(0):grid[index];
    float u=uv.x*6.2831853, v=uv.y*6.2831853;
    float3 p,n;
    uint mesh=uint(obj.detail.z);
    Vertex out;out.instance=iid;
#ifdef NR_SURFACES
    out.finish=0;out.plane=float3(0);
#endif
    out.albedoMetal=float4(obj.color.rgb,obj.surface.y);out.emissionRough=float4(0,0,0,obj.surface.x);
    if(clip){
        device const uint *header=reinterpret_cast<device const uint *>(grid);
        uint count=header[0],indices=header[1],frames=header[2],fps=header[3],id=index;
        device const uchar4 *colors=reinterpret_cast<device const uchar4 *>(header+4+indices);
        device const short *poses=reinterpret_cast<device const short *>(colors+count);
        float time=frames==1 ? 0.0 : fmod(max(0.0,shot.eye.w+obj.position.w)*float(fps),float(frames));
        uint frame=uint(time);
        device const short *a=poses+8*(frame*count+id);
        device const short *b=a;
        p=float3(a[0],a[1],a[2]);
        n=float3(a[4],a[5],a[6]);
        if(frames>1){
            b=poses+8*(((frame+1)%frames)*count+id);
            p=mix(p,float3(b[0],b[1],b[2]),fract(time));
            n=mix(n,float3(b[4],b[5],b[6]),fract(time));
        }
        p*=1./8192.;
        n+=float3(1e-5);
        out.albedoMetal=float4(pow(float3(colors[id].rgb)/255.0,float3(2.2))*obj.color.rgb,obj.surface.y);
        float emission=obj.surface.z;
#ifdef NR_SURFACES
        if(a[3]>=1 && a[3]<=13){
            out.finish=uint(a[3]);
            emission+=max(0.,mix(float(a[7]),float(b[7]),fract(time)))*(2./32767.);
            // Anchor the projection in the rest pose so that walls and panels
            // retain the same details while the camera or object moves.
            device const short *rest=poses+8*id;
            float3 local=float3(rest[0],rest[1],rest[2])*(obj.size.xyz/8192.);
            float3 normal=normalize(float3(rest[4],rest[5],rest[6])/obj.size.xyz+float3(1.e-6));
            float3 tangent=abs(normal.y)>.85 ? float3(1,0,0) : normalize(float3(normal.z,0,-normal.x));
            float3 bitangent=cross(normal,tangent);
            // Organic surfaces use object-space coordinates in metres. A
            // projected tangent basis flips at the poles of a round head.
            out.plane=out.finish>=11 ? local : float3(dot(local,tangent),dot(local,bitangent),dot(local,normal));
        }
#endif
        out.emissionRough=float4(out.albedoMetal.xyz*emission,obj.surface.x);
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
#ifdef NR_SURFACES
// Surface variation stays in the geometry pass. The two live input slots
// remain available for graphics and reflected video, including on lit clips.
static inline float cellNoise(float2 cell,float seed){
    uint2 key=uint2(int2(floor(cell)));
    return celestialHash(key.x*197411u+key.y*794311u+uint(int(round(seed*5.)))*9719u);
}
static inline float2 pitchOr(float2 pitch,float2 fallback){
    return max(select(fallback,pitch,pitch>0.),float2(.01));
}
// Integrate narrow rules over a pixel and resolve to the mean at distance.
static inline float2 grooves(float2 uv,float2 width,float2 dx) {
    float2 edge=abs(fract(uv+.5)-.5);
    float2 w=max(dx,.0001);
    float2 cover=saturate((width-edge)/w+.5)-saturate((-width-edge)/w+.5);
    return mix(cover,2.*width,smoothstep(.35,.95,w));
}
static inline float3 surfaceEnvironment(texture2d<float> probe,constant Shot &s,float3 r,float rough) {
    if(s.ambient.w<.5)return s.ambient.rgb*(.55+.9*saturate(r.y+.3));
    constexpr sampler env(coord::normalized,s_address::repeat,t_address::clamp_to_edge,filter::linear,mip_filter::linear);
    float2 uv=float2(.5+atan2(r.x,r.z)/6.2831853,acos(clamp(r.y,-1.,1.))/3.14159265);
    return probe.sample(env,uv,level(rough*float(probe.get_num_mip_levels()-1))).rgb;
}
static inline float fifth(float x){float q=x*x;return q*q*x;}

static inline float3 shadeSurface(Vertex in,constant Shot &s,constant Instance &o,
        texture2d<float> probe,depth2d<float> shadow,texture2d<float> lamps,depth2d<float> actors,texture2d<float> reflected,
        thread float3 &n,float3 view,float3 l) {
    float3 albedo=in.albedoMetal.rgb;
    float3 glow=in.emissionRough.rgb*2.4;
    float rough=in.emissionRough.w,metal=in.albedoMetal.w;
    float night=1.-smoothstep(.24,.86,s.sunlight.g);
    float2 p=in.plane.xy;
    float2 dp=fwidth(p);
    float pixel=max(dp.x,dp.y);
    float nearDetail=1.-smoothstep(.012,.14,pixel);
    float occlusion=1.;
    float coat=0.;
    if(in.finish==2 || in.finish==3 || in.finish==6 || in.finish==10){
        bool brick=in.finish==2,window=in.finish==3;
        float2 period=pitchOr(o.detail.xy,brick?float2(.26,.085):window?float2(1.8,3.4):float2(1.2));
        float2 uv=p/period,dx=dp/period;
        if(brick)uv.x+=fract(floor(uv.y)*.5);
        float resolve=1.-smoothstep(.34,1.15,max(dx.x,dx.y));
        float seed=in.plane.z;
        float cell=cellNoise(uv,seed);
        float2 width=brick?float2(.021,.058):window?float2(.042,.107):float2(.005);
        float2 lines=grooves(uv,width,dx);
        float face=(1.-lines.x)*(1.-lines.y);
        if(window && abs(n.y)<.8){
            float row=cellNoise(float2(floor(uv.x*.25),floor(uv.y)),seed+18.);
            float dice=cellNoise(uv,seed+41.);
            float warmth=cellNoise(uv,seed+73.);
            // Recesses, spandrels and vertical glazing bars have different
            // reflectance. Rooms share some variation across the same floor.
            float mullion=grooves(uv+.5,float2(.012,.004),dx).x;
            face*=1.-mullion*.76;
            float shade=mix(1.,.56+.32*row+.46*cell,resolve);
            albedo*=mix(.32,shade,face);
            coat=face*.82;
            rough=mix(.54,clamp(rough*.63,.07,.33),face);
            occlusion*=.7+.3*face;
            float inset=.72+.28*smoothstep(.12,.27,fract(uv.y));
            float occupancy=step(.6,.74*dice+.26*row);
            float3 lamp=mix(float3(1.,.54,.21),float3(.56,.8,1.),smoothstep(.52,.93,warmth));
            float3 rooms=lamp*(.2+1.18*cell*cell)*inset*occupancy;
            // Subpixel rooms merge to their expected energy, limiting shimmer
            // in the skyline without requiring temporal accumulation.
            glow+=night*face*mix(float3(.128,.098,.072),rooms,resolve);
            glow*=.28+.72*face;
            n=normalize(n+.008*face*resolve*float3(cell-.5,dice-.5,warmth-.5));
        }else if(brick){
            float3 mortar=mix(albedo,float3(.26,.225,.19),.59);
            albedo=mix(mortar,albedo*(1.+resolve*(cell-.5)*.43),face);
            occlusion*=.68+.32*face;
        }else{
            occlusion*=.45+.55*face;
            albedo*=1.+.115*resolve*(cell-.5);
            rough+=.22*(1.-face);
        }
    }
    if(in.finish==2 || in.finish==4 || in.finish==5 || in.finish==8){
        bool wet=in.finish==5;
        float size=in.finish==8?.22:wet?2.6:1.25;
        float2 st=p/pitchOr(o.detail.xy,float2(size));
        float broad=celestialNoise(st.x,st.y)-.5;
        float fine=celestialNoise(st.x*6.,st.y*6.)-.5;
        float fineWeight=1.-smoothstep(.045,.25,pixel/size);
        float grain=(cellNoise(p*38.,in.plane.z)-.5)*nearDetail*(1.-smoothstep(.01,.045,pixel));
        albedo*=1.+.21*broad+.23*fine*fineWeight+.37*grain;
        rough+=.16*grain;
        if(wet){
            coat=.16+.84*smoothstep(-.24,.18,broad+.32*fine*fineWeight);
            rough=mix(rough,max(.075,rough*.31),coat);
            albedo*=1.-.34*coat;
        }
        if(in.finish==8){
            albedo*=1.+.4*broad;
            glow+=albedo*.17*s.sunlight.rgb*saturate(dot(-n,l));
        }
        n=normalize(n+float3(grain,.24*fine*fineWeight,-grain)*.12);
    }
    if(in.finish==7){
        float2 st=p/pitchOr(o.detail.xy,float2(3.5,1.7));
        float t=s.eye.w;
        float crest=sin(6.28*st.y+1.3*st.x+t*1.26);
        float ripple=sin(st.x*18.4-st.y*12.2+crest+t*1.92);
        float swell=sin(st.x*3.1+st.y*4.4-t*.83);
        float detail=1.-smoothstep(.04,.36,pixel);
        n=normalize(n+float3(.055*swell+.029*ripple*detail,0,.049*crest+.062*detail*ripple));
        coat=1.;
    }
    // Multi-scale wear belongs to the material. Use the rest projection
    // to retain the same marks on a moving platform and in both cameras.
    if(o.rotation.w>.5 && (in.finish==4 || in.finish==6) && pixel<.10){
        float patch=celestialNoise(p.x*1.18+13.,p.y*1.18-1.9);
        float streak=celestialNoise(p.x*8.6-p.y*.12,p.y*.78+7.);
        float grainWeight=1.-smoothstep(.004,.019,pixel);
        float aggregate=cellNoise(p*86.,in.plane.z)-.5;
        float pits=(aggregate+.5)*grainWeight+.5*(1.-grainWeight);
        float crust=smoothstep(.55,.74,patch*.55+streak*.26+.19*pits);
        float patina=(.22+crust*.78)*nearDetail;
        float2 scuff=float2(p.x+.043*p.y,p.y-.043*p.x);
        float cut=(1.-smoothstep(.002,.012,pixel))*smoothstep(.85,.97,cellNoise(scuff*float2(117.,4.),1.));
        if(in.finish==4){
            // Dry pores, abraded aggregate and darker damp depressions.
            float pore=smoothstep(.89,.99,pits);
            float damp=smoothstep(.61,.86,streak*.23+.77*patch)*nearDetail;
            albedo*=1.-.32*patina-.42*pore-.22*damp;
            albedo=mix(albedo,float3(.32,.257,.18),.19*cut+.15*crust*pore);
            rough=clamp(rough+.16*pore-.25*damp,.2,.95);
            coat+=.16*damp;
            n=normalize(n+float3(.04,.018,-.09)*(pits-.5));
        }else{
            // Oxide breaks up the reflection. Exposed scratches stay bright.
            float oxide=crust*nearDetail;
            float line=cut*smoothstep(.3,.77,patch);
            albedo=mix(albedo,float3(.14,.04,.018)*(.42+.68*pits),oxide*.62);
            albedo*=.94+.17*(streak-.5);
            albedo+=float3(.135,.105,.081)*line;
            metal=clamp(metal*(1.-.83*oxide)+.28*line,0.,1.);
            rough+=.32*oxide+.13*(pits-.5)-.19*line;
            n=normalize(n+float3(-.025,.056,.012)*((pits-.5)+line));
        }
    }
    // Separate the fine coat from the actual silhouette strands. Anchor
    // texture to the undeformed rest mesh and filter it before minification.
    if(in.finish==11){
        float3 root=in.plane;
        float2 fibres=float2(root.x+.34*root.y+.05*sin(root.z*8.),root.y-.27*root.x+.18*root.z);
        float2 cells=fibres*float2(305.,56.);
        float2 fw=fwidth(cells);
        float w=1.-smoothstep(.28,1.16,max(fw.x,fw.y));
        float strand=cellNoise(cells,0.)-.5;
        float clump=cellNoise(cells*.36,12.)-.5;
        float weave=w*strand+.52*clump*(1.-smoothstep(.7,2.5,max(fw.x,fw.y)));
        albedo*=1.+.27*weave;
        n=normalize(n+float3(.115,-.052,.084)*weave);
        rough=clamp(.84+.14*weave,.66,.96);
        metal=0.;
    }else if(in.finish==12){
        // Clear aqueous interface over a dark iris. The probe and light
        // are evaluated from the actual moving view vector below.
        rough=.095;
        metal=0.;
    }else if(in.finish==13){
        rough=.56;
        metal=0.;
    }
    rough=clamp(rough,.065,1.);
    float3 q=shadowCoord(in.world,s);
    constexpr sampler pcf(coord::normalized,address::clamp_to_edge,filter::linear,compare_func::less_equal);
    float key=shadow.sample_compare(pcf,q.xy,q.z);
    if(any(q<0.) || any(q>1.))key=1.;
    if(any(s.actorU.xyz!=0.)){
        float4 p4=float4(in.world,1.);
        float3 a=float3(dot(p4,s.actorU),dot(p4,s.actorV),dot(p4,s.actorZ));
        float3 edge=abs(a-.5);
        float fade=1.-smoothstep(.41,.50,max(max(edge.x,edge.y),edge.z));
        key=min(key,mix(1.,actors.sample_compare(pcf,a.xy,a.z-.000035),fade));
    }
    float3 h=normalize(l+view+float3(.00001));
    float nv=saturate(dot(n,view)),nl=saturate(dot(n,l)),nh=saturate(dot(n,h));
    float3 reflection=reflect(-view,n);
    float3 env=surfaceEnvironment(probe,s,reflection,rough);
    env*=mix(2.1,1.3,night)*(.42+.58*key);
    if(in.finish==5)env*=.52;
    float3 irradiance=float3(0.);
    if(s.lampUV.x>0.){
        constexpr sampler lightSampler(coord::normalized,address::clamp_to_zero,filter::linear);
        float4 patch=lamps.sample(lightSampler,in.world.xz*s.lampUV.xy+s.lampUV.zw,level(0.));
        float height=patch.w/max(.0001,patch.x+patch.y+patch.z)-in.world.y;
        irradiance=patch.rgb*(.32+.68*saturate(n.y))*(1.-smoothstep(0.,8.,-height))/(1.+.008*height*height);
        env+=irradiance*coat*1.9;
    }
    if(in.finish==10 && n.y>.95 && s.mirror.y>0 && abs(in.world.y-s.mirror.x)<.06){
        constexpr sampler blur(coord::normalized,address::clamp_to_zero,filter::linear);
        float2 uv=in.clip.xy*s.mirror.zw;
        float2 dx=float2(s.mirror.z,0.)*(1.+4.*rough);
        float2 dy=float2(0.,s.mirror.w)*(2.+12.*rough);
        float4 r=reflected.sample(blur,uv,level(0.))*.36;
        r+=.16*(reflected.sample(blur,uv+dx,level(0.))+reflected.sample(blur,uv-dx,level(0.))+
                 reflected.sample(blur,uv+dy,level(0.))+reflected.sample(blur,uv-dy,level(0.)));
        env=env*(1.-.84*r.a)+.74*r.rgb;
    }
    // GGX distribution, Smith masking and Schlick Fresnel. Keep radiance
    // linear through the light sum, including the high-intensity emitters.
    float3 f0=mix(float3(.04+.115*coat),albedo,metal);
    if(in.finish==12)f0=float3(.025);
    if(in.finish==11)f0=float3(.012);
    float3 fresnel=f0+(1.-f0)*fifth(1.-saturate(dot(view,h)));
    float a=max(.145,rough);
    float a2=a*a*a*a;
    float d=1.+nh*nh*(a2-1.);
    float k=(rough+1.)*(rough+1.)*.125;
    float mask=.25/(mix(k,1.,nl)*mix(k,1.,nv));
    float3 direct=fresnel*(a2/(3.141593*d*d))*mask;
    float3 indirect=f0+(max(float3(1.-rough),f0)-f0)*fifth(1.-nv);
    float3 fill=s.ambient.rgb*(.79+.21*n.y)*(.84+.16*key)+irradiance;
    float3 sun=s.sunlight.rgb*(nl*key);
    float3 diffuse=albedo*(1.-metal)*((1.-indirect)*fill+(1.-fresnel)*sun);
    float3 rgb=occlusion*(diffuse+direct*sun+env*indirect)+glow;
    if(in.finish==11){
        // A broad retroreflective sheen at the edge of the pelt, plus
        // wrapped diffuse light from the roots of the shorter hairs.
        float edge=pow(1.-nv,2.6);
        float back=saturate(dot(l,-view));
        float wrap=saturate((dot(n,l)+.38)/1.38);
        float3 light=fill+s.sunlight.rgb*key*wrap;
        rgb+=albedo*((wrap-nl)*key*.49*s.sunlight.rgb+.19*edge*light);
        rgb+=sqrt(albedo)*s.sunlight.rgb*(.39*edge*back*(.27+.73*key));
    }else if(in.finish==12){
        // Keep a visible highlight at the scale of a small eye even
        // when the GGX peak is narrower than a single pixel.
        rgb+=env*(.038+.16*fifth(1.-nv))+.78*sun*pow(nh,230.);
    }else if(in.finish==13){
        // Thin back-lit ear tissue. An inexpensive transmission term,
        // without requiring a thickness map or a screen-space blur.
        float transmitted=saturate(dot(-l,view));
        float edge=pow(1.-nv,1.7);
        rgb+=albedo*float3(1.,.33,.19)*s.sunlight.rgb*
             ((.09+.48*transmitted)*(.36+.64*edge)*(.41+.59*key));
    }
    // Compress highlights toward the peak channel to keep saturated signs
    // and lamp colours distinct on the 8-bit graph attachment.
    float peak=max(rgb.r,max(rgb.g,rgb.b));
    return sqrt(saturate(rgb/(.69+mix(rgb,float3(peak),.43))));
}
fragment float4 mesh_mirror(Vertex in [[stage_in]],constant Shot &shot [[buffer(1)]]) {
    if(in.world.y<shot.mirror.x+.003 || in.finish==10)discard_fragment();
    float key=saturate(dot(normalize(in.normal),normalize(shot.sun.xyz)));
    return float4(in.albedoMetal.rgb*(.2+shot.ambient.rgb+key*shot.sunlight.rgb)+in.emissionRough.rgb,1.);
}
#endif

fragment float4 mesh_surface(Vertex in [[stage_in]],constant Shot &shot [[buffer(1)]],
#ifdef NR_SURFACES
             depth2d<float> shadow [[texture(3)]],texture2d<float> lamps [[texture(4)]],depth2d<float> actors [[texture(5)]],texture2d<float> reflected [[texture(6)]],
#endif
             constant Instance *objects [[buffer(2)]],texture2d<float> first [[texture(0)]],
             texture2d<float> second [[texture(1)]],texture2d<float> environmentMap [[texture(2)]],sampler linear_sample [[sampler(0)]]) {
    constant Instance &obj=objects[in.instance];
    uint kind=uint(obj.detail.z);
    float2 xy=2*in.uv-1;
#ifndef NR_OPAQUE
    if(kind==3 && dot(xy,xy)>1) discard_fragment();
#endif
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
#ifdef NR_SURFACES
    if(in.finish>0)rgb=shadeSurface(in,shot,obj,environmentMap,shadow,lamps,actors,reflected,n,view,l);
    else
#endif
    if(kind==4 || kind==5) {
        float metal=in.albedoMetal.w, rough=clamp(in.emissionRough.w,0.04,1.);
        bool detailed=kind==5 && obj.rotation.w>0.5;
        if(detailed){
            // Band-limit grain on rough nonmetal surfaces as the camera pulls away.
            float3 coord=in.world*84.;
            float grain=rough*(1.-metal)*(1.-smoothstep(.5,3.,length(fwidth(coord))));
            float3 slope=sin(coord.yzx+sin(coord.zxy*1.71));
            n=normalize(n+.085*grain*slope);
            rough=clamp(rough+.055*grain*slope.x,.04,1.);
            nl=saturate(dot(n,l));nv=saturate(dot(n,view));
        }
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
        if(detailed){
            float3 f0=mix(float3(.04),c,metal);
            float3 fresnel=f0+(1.-f0)*pow(1.-saturate(dot(view,h)),5.);
            float nh=saturate(dot(n,h)),a2=pow(max(.14,rough),4.);
            float d=1.+nh*nh*(a2-1.);
            float k=(rough+1.)*(rough+1.)*.125;
            float visibility=.25/(mix(k,1.,nl)*mix(k,1.,nv));
            float3 direct=fresnel*(a2/(3.141593*d*d))*visibility;
            float3 indirect=f0+(max(float3(1.-rough),f0)-f0)*pow(1.-nv,5.);
            rgb=c*(1.-metal)*((1.-indirect)*shot.ambient.rgb+(1.-fresnel)*nl*shot.sunlight.rgb)
                +direct*nl*shot.sunlight.rgb+environment*indirect+in.emissionRough.rgb;
        }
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
#ifdef NR_SURFACES
        float day=smoothstep(.24,.86,shot.sunlight.g);
        float3 moon=mix(float3(.24,.2,.31),float3(.2,.295,.44),sqrt(forwardGlow));
        horizon=mix(moon,horizon,day);
        float3 sky=surfaceEnvironment(environmentMap,shot,normalize(float3(-view.x,.07,-view.z)),.54);
        if(shot.ambient.w>.5)horizon=mix(horizon,sqrt(sky),.28);
        // Forward scatter peaks toward a low key light, then falls off rapidly.
        float dusk=day*(1.-smoothstep(.16,.53,l.y));
        float scatter=dusk*forwardGlow*(.54+.46*forwardGlow*forwardGlow);
        horizon=mix(horizon,float3(1.,.77,.46),scatter);
        mist=1.-(1.-mist)*exp(-min(range,100.)*.009*scatter);
        rgb+=float3(.15,.076,.024)*scatter*scatter*smoothstep(4.,55.,range);
#endif
        rgb=mix(rgb,horizon,mist);
    }
    return float4(rgb,1);
}

#endif
