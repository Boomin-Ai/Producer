// Shared functions for Metal and the software fallback in motion_compositor.m.
// The sampled layer list is the complete input to a frame. No simulation history,
// texture files, arbitrary shader fragments, or clock outside the project.
#ifdef __METAL_VERSION__
#include <metal_stdlib>
using namespace metal;
#define V2(x,y) float2(x,y)
#define V3(x,y,z) float3(x,y,z)
#define V4(x,y,z,w) float4(x,y,z,w)
#define RGB(c) float3(c)
#define BYTE4(x,y,z,w) uchar4(x,y,z,w)
#define sat(x) saturate(x)
#define MC_DATA constant
#endif

typedef struct { float x, y, size, angle, c, s, span; } MCPose;
typedef struct { uint width, height, count; } MCFrame;
typedef struct {
    float3 color, accent;
    float x, y, size, angle;
    float opacity, width, time, detail;
    float c, s, unit;
    uint seed, kind, stationary;
    float span;
    uint blend, exposure;
    MCPose shutter[4];
    uint vertices, alternate;
    float4 bounds;
    float2 points[64];
    // Local-space edge candidates for the horizontal parity ray and AA.
    // Two words cover 64 segments. The CPU fallback scans every segment.
    uint strips[32][2];
    float stripScale;
} MCLayer;

static inline float sq(float x) { return x*x; }
static inline float smooth01(float x) { x = sat(x); return x*x*(3.f-2.f*x); }
static inline float peak(float x) { return 1.f / (1.f+x*x); }
static inline float max3(float3 c) { return max(c.x,max(c.y,c.z)); }
static inline float3 clampRgb(float3 c) { return V3(sat(c.x), sat(c.y), sat(c.z)); }
static inline uint hash32(uint x) {
    x ^= x >> 16; x *= 0x7feb352du;
    x ^= x >> 15; x *= 0x846ca68bu;
    return x ^ (x >> 16);
}
static inline uint cell(float x, float y, uint seed) {
    return hash32((uint)(int)floor(x)*197411u + (uint)(int)floor(y)*794311u + seed);
}
static inline float lum(uint h) { return (float)(h >> 8) * (1.f/16777216.f); }
static inline float noise2(float2 p, uint seed) {
    float u = smooth01(fract(p.x)), v = smooth01(fract(p.y));
    uint h = (uint)(int)floor(p.x)*197411u + (uint)(int)floor(p.y)*794311u + seed;
    float a = lum(hash32(h)), b = lum(hash32(h+197411u));
    float c = lum(hash32(h+794311u)), d = lum(hash32(h+991722u));
    return mix(mix(a,b,u),mix(c,d,u),v);
}
// Four exact corner hashes per cell. The table is bounded and independent of
// the camera, time and output size. Outside it use the original hash function,
// never a wrapped coordinate, filter or approximation of the animation.
#ifdef __METAL_VERSION__
#define MC_CELLS device const float4 *
#define MC_NO_CELLS nullptr
#else
#define MC_CELLS const float4 *
#define MC_NO_CELLS NULL
#endif
#define MC_CELL_SIDE 512
static inline float mcNoise(float2 p, uint seed, MC_CELLS cells) {
    if (cells && fabs(p.x)<MC_CELL_SIDE/2 && fabs(p.y)<MC_CELL_SIDE/2) {
        int x=(int)floor(p.x)+MC_CELL_SIDE/2, y=(int)floor(p.y)+MC_CELL_SIDE/2;
        float4 v=cells[y*MC_CELL_SIDE+x];
        float tx=smooth01(fract(p.x)), ty=smooth01(fract(p.y));
        return mix(mix(v.x,v.y,tx),mix(v.z,v.w,tx),ty);
    }
    return noise2(p,seed);
}
static inline float turbulence(float2 p, uint seed, MC_CELLS cells) {
    float k=.51f, s=0;
    for (uint i=0;i<7;i++) {
        s += k * mcNoise(p,seed,cells);
        p = V2(1.83f*p.x-.96f*p.y, .96f*p.x+1.83f*p.y);
        k *= .585f;
    }
    return s;
}
// Compute in premultiplied display space. Use a screen blend for emissive light
// so it works over both previously drawn material and a transparent background.
static inline float4 over(float4 dst, float3 color, float a) {
    float3 rgb = dst.xyz*(1.f-a)+clampRgb(color)*a;
    return V4(rgb.x,rgb.y,rgb.z,dst.w+(1.f-dst.w)*a);
}
static inline float4 light(float4 dst, float3 color, float a) {
    float3 src = clampRgb(color)*a;
    float3 rgb = dst.xyz + (RGB(1.f)-dst.xyz)*src;
    return V4(rgb.x,rgb.y,rgb.z,dst.w+(1.f-dst.w)*max3(src));
}
static inline float3 film(float3 radiance) {
    return radiance / (RGB(.43f)+radiance) * 1.055f;
}

// Cell-local point sprites avoid marching a particle list per pixel.
static inline float speck(float2 p,uint seed,float density,float pixel) {
    uint h=cell(p.x,p.y,seed);
    float u=lum(h);
    if (u>density) return 0.f;
    float a=.15f+.70f*((float)((h >> 8) & 255u)*.0039215686f);
    float b=.15f+.70f*((float)(h & 255u)*.0039215686f);
    float2 delta=V2(fract(p.x)-a,fract(p.y)-b);
    float d=dot(delta,delta);
    float q=1.f-u/max(.001f,density);
    float flux=.025f+.12f*sq(q)+.62f*sq(sq(sq(q)));
    return flux * sat(1.f - d / max(.013f,sq(.87f*pixel)));
}
static inline float3 sky(float2 q, MC_DATA MCLayer *p, MC_CELLS cells) {
    float speed = p->time*.009f;
    float2 pos=q*1.25f+V2(speed,0.f);
    float warp=turbulence(pos*3.1f+V2(18.f,3.f),p->seed,cells);
    float nebula=turbulence(pos*7.f+V2(warp*2.f+5.f,-warp*2.f),p->seed,cells);
    float shaft=pos.y+pos.x*.64f+warp*.49f-.28f;
    float clumps=sq(nebula)*nebula*(.46f+1.18f*p->detail);
    float amount=clumps*(.17f*exp2(-sq((shaft+.52f)*5.5f))+.31f*exp2(-sq((shaft-.48f)*4.2f)));
    float3 cold=p->color*p->color, warm=p->accent*p->accent;
    float3 tone=cold*(.20f+.62f*mcNoise(pos*1.7f,p->seed,cells))
                   +mix(cold,warm,.35f)*noise2(pos*3.f,p->seed+191u);
    float3 glow=V3(.0035f,.007f,.019f)+tone*(amount+.02f*sq(nebula))
               +warm*(.058f*sq(nebula)*sat(pos.x+pos.y+.16f));
    glow*=max(.35f,1.f-.48f*sq(pos.x)-.30f*sq(pos.y));
    float s=speck(pos*117.f,p->seed+41u,p->width*.83f,p->unit*135.f);
    float h=speck(pos*51.f,p->seed+362u,p->width*.43f,p->unit*59.f);
    float sh=lum(cell(q.x*1080.f,q.y*1080.f,p->seed));
    return film(glow) + mix(p->color,RGB(1.f),.6f)*(s*.56f+h*.34f) + RGB((sh-.5f)*.007f);
}

static inline float3 fire(float2 d, float core, float halo, float rays,
                          float3 tint, float3 center) {
    float2 v=d/core;
    float v2=dot(v,v);
    float broad=(.029f+halo*.06f)/(1.f+.0032f*v2);
    float inner=1.f/(1.f+.076f*v2);
    float hot=1.f/(1.f+2.1f*v2);
    float x=peak(v.y*14.f)*peak(v.x*.168f);
    float y=peak(v.x*8.f)*peak(v.y*.6f);
    float flare= (x+.32f*y)*rays;
    return tint*(broad+.186f*inner+1.42f*sq(inner)*inner+flare)
           +center*(sq(hot)*13.2f+.24f*flare);
}

// One star with a plume of dust following a flattened ellipse. Opposing
// orbital angles share a centre, but keep independent colors and radii.
static inline float3 trail(float2 uv, MC_DATA MCLayer *p, MCPose pose) {
    float aspect=max(.05f,p->width);
    float2 star=V2(pose.c,pose.s*aspect)*pose.size;
    const float2 rotation=V2(.956305f,-.292372f);
    float2 d=uv-V2(star.x*rotation.x-star.y*rotation.y,star.x*rotation.y+star.y*rotation.x);
    float3 tint=p->color*p->color;
    float3 base=fire(d,.023f,p->width,p->detail*1.17f+.24f,tint,p->accent);
    float2 q=V2(dot(uv,rotation),(-uv.x*rotation.y+uv.y*rotation.x)/aspect);
    float dr=sqrt(dot(q,q))-pose.size;
    if (fabs(dr)<.235f) {
        float theta=atan2(q.y,q.x);
        float a=fract((pose.angle-theta)*.1591549431f)*6.2831853f;
        float spread=.002f+a*(.011f+.009f*p->detail);
        float r=(dr-.0042f*a)/spread;
        float f=peak(r);
        float density=sq(f)*exp2(-a*1.65f);
        float h=lum(cell(q.x*1350.f,q.y*1350.f,p->seed));
        float smoke=density*(.25f+.95f*sq(h))*(.3f+1.6f*p->detail);
        float glints=sq(sq(sq(sq(h))))*peak(r*.52f)*exp2(-a*.69f)*p->detail;
        // Fine parallel filaments split away from the core at different rates.
        float line=dr*142.f-1.4f*a+.62f*sin(5.7f*a+dr*108.f);
        float ribbon=peak((fract(line)-.5f)*14.f)*peak(r*.89f);
        float far=peak((fract(dr*97.f-.8f*sin(theta*2.5f))-.5f)*18.f)*peak((dr-.043f)*17.f);
        float tail=.16f*ribbon*exp2(-a*.92f)+.032f*far;
        base += tint*(smoke + glints*.42f + tail);
    }
    return film(base);
}

static inline float3 burst(float2 q, MC_DATA MCLayer *p, MCPose pose) {
    float2 plane=V2(q.x,q.y/max(.08f,p->width));
    float r=sqrt(dot(plane,plane));
    float radius=r/pose.size;
    float3 a=p->color*p->color, b=p->accent*p->accent;
    float3 glow=RGB(0.f);
    if(radius<1.42f) {
        float theta=atan2(plane.y,plane.x);
        float h=lum(cell(theta*644.f,radius*687.f,p->seed));
        float dust=sq(sq(sq(h)))*peak((radius-.66f)*2.4f);
        float spike=lum(cell(theta*478.f,0.f,p->seed+21u));
        float trailDust=lum(cell(theta*478.f,radius*17.f,p->seed+95u));
        float streak=sq(sq(sq(sq(spike))))*sq(sq(trailDust))*sat(1.55f-radius);
        float angle=theta-.43f*p->time;
        float r0=(radius-.39f)*8.333333f;
        float ring=peak((fract(r0+.5f)-.5f)*22.f)*sat((r0+1.f)*1.2f)*sat(7.f-r0);
        float shells=(sin(angle*5.f+radius*24.f)+1.3f)*.173f*ring;
        float swirl=peak((fract(radius*21.f+1.2f*sin(angle*4.f+radius*20.f))-.5f)*23.f);
        float fog=peak((radius-.57f)*3.6f)*(.03f+.12f*swirl);
        float amount=(.42f*dust+streak*1.1f)*p->detail + fog + shells;
        glow=mix(a,b,sat((radius-.45f)*1.5f))*(amount*sat((1.42f-radius)*4.f));
    }
    float peakLight=exp2(-sq(pose.size*7.5f));
    glow += (a+b*.54f)*((.04f+peakLight*1.33f)/(1.f+dot(q,q)*4.f));
    glow += fire(q,.032f+.024f*peakLight,.68f,.75f,a,RGB(1.f));
    return film(glow);
}

// Woodcut-like contours. Stable surface markings are sampled relative to the
// crest, so ridges retain their grain instead of boiling as their phase moves.
// The ridge silhouette and wave phase are only functions of local x.
// Share these exact samples down a column when the layer has no rotation.
static inline float profile(float x, MC_DATA MCLayer *p) {
    float drift=p->time*.016f;
    if (p->kind == 10) {
        float tx=x+drift;
        float rough=p->detail*(noise2(V2(tx*12.f,0.f),p->seed)-.5f)
                  +p->detail*.37f*(noise2(V2(tx*38.f,0.f),p->seed)-.5f)
                  +p->detail*.095f*(noise2(V2(tx*140.f,0.f),p->seed)-.5f);
        float peak0=1.f-smooth01(fabs(tx)*1.29f);
        return (.62f*peak0+.245f*rough)*p->width;
    }
    return sin(x*11.f+drift*46.f)+.47f*sin(x*23.f-drift*33.f)+.17f*sin(x*53.f+drift*73.f);
}

static inline float4 terrain(float4 dst, float2 pos, float unit, MC_DATA MCLayer *p, float section) {
    float x=pos.x, y=pos.y;
    float drift=p->time*.016f;
    float n=lum(cell(x*1017.f,y*1017.f,p->seed));
    float a=p->opacity;
    if (p->kind == 10) {
        float tx=x+drift;
        float height=section;
        float depth=y+height;
        if (depth < -unit) return dst;
        float seam=tx/(1.f+2.8f*depth);
        float cut=noise2(V2(seam*92.f,depth*3.f),p->seed+18u);
        float ink=noise2(V2(seam*336.f,depth*6.f),p->seed+94u);
        float snow=smooth01((height-depth-p->width*(.51f+.20f*(cut-.51f)+.135f*(ink-.47f)))*61.f);
        float lightSide=.22f*sat(-tx*9.f)*sat(1.f-depth*2.65f);
        float printShade=lightSide*(.75f*cut+.35f*ink)+.07f*cut*p->detail;
        float3 paint=mix(p->color,p->accent,sat(snow+printShade)) + RGB(.032f*(n-.5f));
        return over(dst,paint,a*sat(.5f+depth/unit));
    }
    float phase=section;
    float depth=y+p->width*.036f*phase;
    if (depth < -unit) return dst;
    float frequency=37.f/(1.f+max(0.f,y)*1.57f);
    float row=y*frequency+p->width*(.8f*phase+.72f*sin(y*117.f+4.f*x+drift*28.f));
    float facet=noise2(V2(x*21.f+drift*4.f,row),p->seed+362u);
    float wavelet=noise2(V2(x*42.f+drift*2.f,row*8.f),p->seed);
    float crest=sat((facet+.19f*wavelet-.47f)*5.f)*peak((fract(row)-.5f)*13.f);
    float reflection=peak((x-.052f*phase)/(p->width*.17f+.008f));
    float glint=sat((wavelet-.43f)*4.f)*reflection;
    float tone=.20f*sat(1.f-y*3.f)+p->detail*(.69f*crest+.83f*glint+.07f*wavelet);
    float border=.75f*sat((3.f*unit-depth)/unit);
    float3 ink=mix(p->color,p->accent,sat(tone+border)) + RGB(.033f*(n-.5f));
    return over(dst,ink,a*sat(.5f+depth/unit));
}

// Two softboxes, a black flag and a colored rim reflected across polished steel.
static inline float3 mcChrome(float t, MC_DATA MCLayer *p) {
    float dome=.07f+.44f*smooth01(.5f+t*1.6f);
    float strip=peak((t-.34f)*12.f)+.64f*peak((t+.56f)*25.f);
    float3 body=mix(RGB(.91f),p->color,.59f)*(dome+strip);
    return body*(1.f-.9f*smooth01((t-.53f)*14.f))
           +p->accent*(.91f*peak((t+.31f)*16.f)+.48f*peak((t-.91f)*9.f))
           +RGB(.94f*peak((t-.82f)*38.f));
}

// Polar distance fields for tooth flanks, a swept blade cage and the bore.
// All machined cuts rotate together while reflections stay in studio space.
static inline float4 mcTurbine(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p, MCPose pose) {
    float r=sqrt(dot(pt,pt));
    float bore=min(.52f,max(.09f,p->width));
    if (r>1.f+unit || r<max(.0001f,bore-unit)) return dst;
    float turn=atan2(pt.y,pt.x)*.159154943f;
    float teeth=12.f+floor(p->detail*30.f+.5f);
    float tooth=fabs(fract(turn*teeth+.5f)-.5f);
    float flank=(.17f+(.995f-r)*2.54f-tooth)*5.2f/teeth;
    float outer=min(1.f-r,max(.911f-r,flank));
    float hub=bore+.118f;
    float blade=fract(turn*15.f-.92f*r);
    float opening=min(r-hub,.786f-r);
    float slot=max(-opening,(.274f-fabs(blade-.5f))*r*.38f);
    float edge=min(min(outer,r-bore),slot);
    if(edge < -unit) return dst;
    float incidence=(pt.x*(pose.c*.54f-pose.s*.84f)-pt.y*(pose.s*.54f+pose.c*.84f))/max(.0001f,r);
    float brushed=sin(r*1104.f)*.046f*sat(2.f-410.f*unit);
    float face=2.f*incidence*incidence-1.f;
    float normal=mix(face,blade*1.92f-.93f+.29f*incidence,smooth01(opening*94.f));
    float bevel=1.f-smooth01(edge*60.f);
    float3 steel=mcChrome(normal+brushed,p);
    float bounce=incidence*(edge==outer?1.f:-1.f)+bevel*.89f-.4f;
    steel=mix(steel,mcChrome(bounce,p)+RGB(.14f),bevel);
    // Recessed grooves with a bright lip and etched indexing ticks.
    float line=min(fabs(r-.887f),min(fabs(r-.808f),fabs(r-bore-.038f)));
    float tick=fabs(fract(turn*120.f+.5f)-.5f);
    float lengthMark=.015f+.025f*sat(2.f-fabs(fract(turn*24.f+.5f)-.5f)*12.f);
    float etch=sat((.874f-r)/unit)*sat((r-.874f+lengthMark)/unit)*sat((.096f-tick)*.045f/unit);
    steel*=1.f-.81f*max(etch,peak(line/max(unit,.004f)));
    steel+=RGB(.59f*peak((line-.006f)/max(unit,.0016f))+.55f*peak(edge/max(unit,.002f)));
    float bolt=fabs(fract(turn*10.f+.5f)-.5f)*r*.628319f;
    float hole=sqrt(sq(bolt)+sq(r-bore-.076f));
    steel=mix(steel,RGB(.034f)+p->accent*peak((hole-.022f)*320.f),smooth01((.029f-hole)/unit));
    return over(dst,steel,p->opacity*sat(.5f+edge/unit));
}

// Use the frame projection along the wipe axis so one width curve traverses
// both orientations. Size controls ripple wavelength, never screen coverage.
static inline float4 mcMercury(float4 dst,float2 uv,MC_DATA MCLayer *p, MCPose pose) {
    if (p->width<=0.f) return dst;
    float t=p->time*2.2f;
    float y=uv.y/pose.size;
    float bend=.13f*sin(6.f*y+t)+.047f*sin(19.f*y-t)+.016f*sin(49.f*y+t);
    float d=(2.f*p->width-1.f)*(pose.span+.21f)-uv.x+bend*p->detail;
    if(d < -p->unit && p->width<1.f) return dst;
    float fold=sin(7.f*y+3.f*d+t)+.38f*sin(13.f*d-t+9.f*y);
    float surface=sin(fold*1.78f+4.1f*d+.34f*t+1.68f*peak(16.f*d));
    float3 liquid=mcChrome(surface,p)+RGB(.85f*peak(d*200.f))+p->accent*peak((d-.031f)*128.f);
    return over(dst,liquid,p->opacity*(p->width>=1.f?1.f:sat(.5f+d/p->unit)));
}

// Constant masks let Metal inline only the operations present in the scene.
// In particular the terrain shader should not reserve registers for sky,
// trails and shockwaves on frames where those layers are absent.
enum {
    MC_PAINT = (1u<<0)|(1u<<7)|(1u<<8)|(1u<<9)|(1u<<10)|(1u<<11),
    MC_ORBIT = (1u<<2)|(1u<<4)|(1u<<11),
    MC_SHAPES = (1u<<0)|(1u<<6)|(1u<<7)|(1u<<8)|(1u<<11)|(1u<<14)|(1u<<15)|(1u<<16)|(1u<<17),
    MC_TILES = 32,
    // Keep the original shape kernel specialized for projects without optical layers.
    MC_OPTICAL = MC_SHAPES|(1u<<18)|(1u<<19)|(1u<<20)|(1u<<21)|(1u<<22)|(1u<<23)|(1u<<24),
    MC_COUNT = 32,
    MC_ALL = 0xffffffffu,
};
// For a closed outline, project a shallow extrusion down the screen-space
// light axis. zw store the closest boundary direction for the rolled bevel.
static inline float4 mcEdge(float2 pt,MC_DATA MCLayer *p) {
    float best=1e9f;
    uint closest=0;
    bool inside=false;
    float2 dir=V2(0.f,0.f);
    uint row=(uint)min(31.f,max(0.f,(pt.y-p->bounds.y)*p->stripScale));
    for(uint bank=0;bank<2;bank++) {
        for(uint bits=p->strips[row][bank];bits;bits&=bits-1u) {
#ifdef __METAL_VERSION__
            uint j=bank*32u+ctz(bits);
#else
            uint j=bank*32u+__builtin_ctz(bits);
#endif
            float2 a=p->points[j?j-1u:p->vertices-1u],b=p->points[j];
            float2 edge=b-a,rel=pt-a;
            if ((a.y>pt.y)!=(b.y>pt.y) && rel.x<edge.x*(rel.y/edge.y)) inside=!inside;
            float2 d=rel-edge*sat(dot(rel,edge)/max(dot(edge,edge),1e-14f));
            float r=dot(d,d);
            if (r<best) {best=r;dir=d;closest=j;}
        }
    }
    float dist=(inside?-1.f:1.f)*sqrt(best);
    dir*=dist/(best+.000001f);
    // Smooth normals on the tessellated curves only. Keep deliberate corners sharp.
    uint j=closest,m=p->vertices;
    float2 a=p->points[j?j-1u:m-1u],b=p->points[j],ab=b-a;
    float2 left=a-p->points[(j+m-2u)%m],right=p->points[(j+1u)%m]-b;
    float t=sat(dot(pt-a,ab)/max(dot(ab,ab),1e-12f));
    float2 tangent=ab/sqrt(max(1e-12f,dot(ab,ab)));
    left/=sqrt(max(1e-12f,dot(left,left)));
    right/=sqrt(max(1e-12f,dot(right,right)));
    float2 curve=tangent;
    if(dot(left,tangent)>.75f)curve+=(left-tangent)*(.5f*(1.f-t));
    if(dot(right,tangent)>.75f)curve+=(right-tangent)*(.5f*t);
    float2 normal=V2(-curve.y,curve.x)/sqrt(max(1e-12f,dot(curve,curve)));
    if(fabs(dot(dir,normal))>.84f)dir=dot(dir,normal)<0.f?-normal:normal;
    return V4(dist,0.f,dir.x,dir.y);
}
static inline float3 mcSwatch(uint i,MC_DATA MCLayer *p) {
    float2 pair=p->points[56u+i/2u];
    uint c=(uint)((i&1u)?pair.y:pair.x);
    return V3((float)(c>>16),(float)((c>>8)&255u),(float)(c&255u))*(1.f/255.f);
}
static inline float3 mcProbe(float2 uv,MC_DATA MCLayer *p) {
    float2 r=V2(sat(uv.x),sat(uv.y))*2.999f;
    uint i=(uint)r.x+4u*(uint)r.y;
    float x=smooth01(fract(r.x)),y=smooth01(fract(r.y));
    float3 a=mcSwatch(i,p),b=mcSwatch(i+1u,p),c=mcSwatch(i+4u,p),d=mcSwatch(i+5u,p);
    return mix(mix(a,b,x),mix(c,d,x),y);
}
static inline float4 mcEnamel(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p) {
    float pad=.19f+unit;
    if(pt.x<p->bounds.x-pad || pt.x>p->bounds.z+pad ||
       pt.y<p->bounds.y-pad || pt.y>p->bounds.w+pad) return dst;
    float2 offset=V2(.32f*p->c+p->s,p->c-.32f*p->s)*(.082f*p->width);
    float4 front=mcEdge(pt,p);
    float4 back=mcEdge(pt-offset,p);
    float dist=min(front.x,back.x);
    if (dist>0.f && dist<.10f) {
        // Resolve thin diagonal sides where a projected vertex falls between the two faces.
        for (uint k=1u;k<6u;k++) dist=min(dist,mcEdge(pt-offset*((float)k/6.f),p).x);
    }
    float aa=max(.00025f,unit);
    float cover=smooth01(.5f-dist/aa);
    float occlusion=smooth01(.85f-(back.x-.006f)/(.051f+aa));
    float4 outPixel=over(dst,V3(.028f,.079f,.24f),.16f*p->opacity*occlusion*(1.f-cover));
    if (cover<=0.f) return outPixel;
    float face=smooth01(.5f-front.x/aa);
    float bevel=.007f+.065f*p->detail;
    float edge=sq(sat(1.f+front.x/(bevel*1.32f)));
    float2 slope=front.zw*edge;
    float2 world=V2(p->c*slope.x-p->s*slope.y,p->s*slope.x+p->c*slope.y);
    float2 pos=V2(p->c*pt.x-p->s*pt.y,p->s*pt.x+p->c*pt.y);
    float tilt=p->span;
    float2 n=world*.92f+pos*.45f;
    float2 screen=V2(p->x,p->y)*p->unit;
    float2 uv=V2(.5f+.34f*(screen.x-.68f)+.19f*tilt,.51f+.18f*(screen.y-.6f));
    float3 sky=mcProbe(uv+n*.72f,p);
    float shine=peak(18.f*(n.y+.45f+.23f*n.x))*sat(.85f-.45f*n.x);
    float soft=peak(6.f*(n.y+.23f+.18f*n.x));
    float stripe=peak(23.f*(n.x+.32f*n.y-.59f*tilt+.24f*(screen.x-.7f)));
    float rim=sq(edge);
    float light=sat(.53f-.78f*n.y-.3f*n.x);
    float3 body=p->color*(.65f+.55f*light)+sky*(.018f+.033f*light);
    float3 base=mix(body,sky,.024f+rim*.4f);
    float3 spec=V3(1.f,.995f,.97f)*(.81f*shine+.32f*rim*light+.19f*soft+.19f*stripe);
    if (p->alternate==4u) {
        float horizon=smooth01(11.f*(n.y+.05f));
        base=sky*(1.12f-.83f*horizon+.54f*sat(n.y))+.15f*p->color;
        spec+=RGB(.34f*peak(27.f*(n.y+.07f)));
    } else if (p->alternate==3u) {
        float3 refracted=mcProbe(uv-n*.5f,p);
        base=mix(refracted,p->color,.24f+.23f*edge);
        spec+=sky*rim*.56f;
        cover*=.52f+.48f*sat(edge+shine+stripe);
    }
    float3 side=p->color*(.50f+.24f*light)+sky*(.07f+.13f*light);
    side+=sky*(.105f*peak(5.f*(back.z-.37f))+.19f*stripe);
    return over(outPixel,clampRgb(mix(side,base+spec,face)),p->opacity*cover);
}

// Closest segment distance gives round joins. Half-open parity crossings
// support concave contours, horizontal edges and coincident anchors.
static inline float4 mcPath(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p) {
    if (p->alternate>=2u) return mcEnamel(dst,pt,unit,p);
    float aa=max(unit,p->detail);
    float radius=p->kind==23 ? .5f*p->width : 0.f;
    float margin=.5f*aa+radius;
    float fill=0.f,stroke=0.f;
    if (pt.x>=p->bounds.x-margin && pt.y>=p->bounds.y-margin &&
        pt.x<=p->bounds.z+margin && pt.y<=p->bounds.w+margin) {
        float nearest=1e12f;
        bool inside=false;
#ifdef __METAL_VERSION__
        uint row=uint(clamp((pt.y-p->bounds.y)*p->stripScale,0.f,31.f));
        for(uint bank=0;bank<2;bank++) {
          for(uint bits=p->strips[row][bank];bits;bits&=bits-1u) {
            uint j=bank*32u+ctz(bits);
#else
        for (uint j=0;j<p->vertices;++j) {
#endif
            float2 prev=p->points[j?j-1u:p->vertices-1u];
            float2 cur=p->points[j], seg=cur-prev, rel=pt-prev;
            if ((prev.y>pt.y)!=(cur.y>pt.y) && rel.x<seg.x*(rel.y/seg.y)) inside=!inside;
            float2 d=rel-seg*sat(dot(rel,seg)/max(dot(seg,seg),1e-14f));
            nearest=min(nearest,dot(d,d));
        }
#ifdef __METAL_VERSION__
        }
#endif
        float dist=sqrt(nearest);
        fill=smooth01(.5f+(inside?dist:-dist)/aa);
        if (radius>0.f) stroke=smooth01(.5f+(radius-dist)/aa)-smooth01(.5f+(-radius-dist)/aa);
    }
    if (p->kind==24) return dst*(1.f-p->opacity*(p->alternate?fill:1.f-fill));
    float base=p->alternate ? 0.f : fill*(1.f-stroke);
    float alpha=base+stroke;
    if (alpha<=0.f) return dst;
    float3 ink=(base*p->color+stroke*p->accent)/alpha;
    // Fibres are attached to the drawing, so they travel with the camera.
    // Subpixel hatching is gradually suppressed on distant silhouettes.
    if (p->span>0.f) {
        float2 paper=V2(pt.x+.31f*pt.y,pt.y-.31f*pt.x);
        float wash=noise2(paper*15.f,p->seed);
        float tooth=noise2(paper*V2(96.f,694.f),p->seed+7u);
        float grain=mix(.5f,tooth,sat(2.f-unit*675.f));
        float dry=p->span*(.08f*wash+.22f*sq(grain)+.36f*smooth01((grain-.68f)*4.f));
        ink=mix(ink,V3(.96f,.93f,.83f),dry);
        alpha*=1.f-p->span*.42f*sat(4.f*grain-2.7f);
    }
    return over(dst,ink,p->opacity*alpha);
}
// Pressure. All distances are relative to the lens radius, with one pixel
// supplied in the same units. The drive comes from the sampled score, so
// random access and reverse playback never need a previous simulation step.
static inline float mcConeZ(float r, float push) {
    if (r < .285f) return .04f + .13f*(1.f-sq(r/.285f)) + push;
    if (r < .31f) return .04f + .008f*sin((r-.285f)*125.6637f) + push;
    if (r < .70f) return .04f + .12f*(r-.31f) + push*(.7f-r)/.39f;
    if (r < .727f) return .09f + .003f*cos((r-.70f)*540.f);
    if (r < .85f) return .09f + .069f*sqrt(max(0.f,1.f-sq((r-.7885f)/.0615f)));
    if (r < .882f) return .07f + .02f*sin((r-.85f)*98.17477f);
    if (r < .973f) return .068f + .004f*(r-.88f);
    return r<1.f ? .069f-.046f*sq((r-.973f)/.027f) : .017f;
}
static inline float4 mcSpeaker(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p,MCPose pose) {
    float beat=p->detail, t=p->time;
    float st=sin(p->width),ct=cos(p->width);
    float push=.065f*beat*cos(t*62.831853f);
    float x=pt.x, y=pt.y/ct;
    float3 hot=p->color, cold=p->accent, violet=V3(.37f,.13f,1.f);
    float radial=sqrt(x*x+y*y);
    if (radial>1.6f) return dst;
    if (radial>1.01f) {
        float halo=(.06f+.08f*beat)*peak((radial-1.f)*8.f)*smooth01((1.6f-radial)*3.f);
        return light(dst,(hot*(1.1f+y/radial)+violet*(.54f-.48f*x/radial))*halo,p->opacity);
    }
    // Solve for the tilted surface in lens space. Damping keeps the rolled
    // lip stable near grazing incidence, without a depth texture.
    for(int j=0;j<6;j++) {
        float z=mcConeZ(sqrt(x*x+y*y),push);
        y=.3f*y+.7f*(pt.y+st*(z-.08f))/ct;
    }
    float r=sqrt(x*x+y*y),u=x/max(.00001f,r),v=y/max(.00001f,r);
    float eps=max(.00008333f,unit*.19f);
    float slope=(mcConeZ(r+eps,push)-mcConeZ(r-eps,push))/(2.f*eps);
    float nz=1.f/sqrt(1.f+sq(slope)),nx=-u*slope*nz,ny=-v*slope*nz;
    float A=nx+.19f*sin(t*.84f), B=ny-.4f*st;
    float left=sat(.58f-u*.6f-v*.33f+.3f*sin(t*1.35f)),right=sat(.27f+u*.55f+v*.47f);
    float grazing=1.f-fabs(nz*ct+ny*st);
    float3 lights=cold*((290.f*peak((A+.61f*B+.28f)*12.f)+32.f+120.f*peak((B+.47f)*22.f))*left)
        +hot*((440.f*peak((A-.29f*B-.47f)*16.f)+83.f+120.f*grazing)*right)
        +violet*(40.f*sat(v-u));
    float base=4.f,metal=.1f,glow=0.f;
    float shine=max(.00078f,unit*.48f);
    if(r<.285f){base=11.f;metal=.39f;}
    else if(r<.31f){metal=1.2f;glow=peak((r-.296f)/shine);}
    else if(r<.70f){base=10.f+8.f*(r-.31f);metal=.23f;glow=.4f*peak((r-.31f)*80.f);}
    else if(r<.727f){metal=.56f;glow=.82f*peak((r-.711f)/shine);}
    else if(r<.85f){base=9.f;metal=.39f;}
    else if(r<.882f){base=6.f;metal=1.25f;glow=peak((r-.872f)/shine);}
    else if(r<.973f){base=12.f;metal=.25f;}
    else if(r<1.f){base=7.f;metal=1.1f;}
    else glow=.8f*peak((r-1.005f)*600.f);
    float gr=lum(cell(x*1317.f,y*1317.f,p->seed))-.5f;
    float3 c=V3(.89f,.89f,1.f)*base+lights*metal;
    if(r>.31f && r<.70f){
        float2 weave=V2(x,y)*155.f+700.f;
        float pattern=fabs(fract(((int)(floor(weave.x)+floor(weave.y))%4<2)?weave.x:weave.y)-.5f);
        c*=.76f+(pattern-.25f+.17f*cos(r*1010.f))*sat(1.5f-unit*330.f)+.21f*gr;
    } else if(r>.882f && r<.973f){
        float a=atan2(y,x)*1.27323954f;
        float dx=(a-round(a))*.727f,dy=r-.928f,d=sqrt(dx*dx+dy*dy);
        if(d<.036f){
            float n=(dx*.6f+dy*.8f)/max(d,.0001f);
            float hex=max(fabs(dx),fabs(dy)*.866f+fabs(dx)*.5f);
            c=d>.031f?cold*2.f:hex<.014f?cold*(3.f+6.f*n):c*.66f
                +cold*((peak((d-.028f)*1350.f)+peak((d-.016f)*2900.f))*max(0.f,-n)*170.f)
                +hot*(peak((d-.029f)*690.f)*max(0.f,n)*115.f);
        } else if(fabs(dx)>.064f && fabs(r-.9265f)<.0065f)c*=.38f+.66f*fabs(cos(a*282.74334f));
    } else if(r<.285f){
        c*=.91f+.074f*cos(r*1300.f)*sat(1.5f-unit*410.f)+.16f*gr;
        float xx=pose.c*x-pose.s*y,yy=pose.s*x+pose.c*y;
        float tri=min(xx+.073f,.119f-xx-1.55f*fabs(yy));
        c+=hot*(peak(tri*120.f)*(20.f+beat*45.f));
        c=mix(c,cold*(219.f+gr*20.f)+hot*27.f,sat(.5f+tri/unit));
    }
    float G=glow*(.5f+beat*.65f+.4f*right);
    c+=hot*(G*360.f+peak((r-.711f)*42.f)*beat*34.f)+cold*(G*G*55.f+gr*4.f);
    return over(dst,c/255.f,p->opacity*sat(.5f+(1.01f-radial)/unit));
}

// Line families use a phase recurrence. Cost is bounded by the ribbon
// envelope, independent of path length and output dimensions.
static inline float2 mcPhase(float a){return V2(cos(a),sin(a));}
static inline float2 mcStep(float2 a,float2 b){return V2(a.x*b.x-a.y*b.y,a.x*b.y+a.y*b.x);}
static inline float4 mcFilaments(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    float r=sqrt(dot(pt,pt)),h=p->width,t=p->time;
    float z=r-1.f;
    if((h==0.f && fabs(z)>.64f)||(h==1.f && fabs(pt.y)>.7f))return dst;
    float a=r<.0001f?0.f:atan2(pt.y,pt.x),u=.5f+.17f*pt.x;
    float2 m=mcPhase(5.f*a+2.67f*t),n=mcPhase(3.f*a-4.11f*t),o=mcPhase(8.f*a+1.83f*t);
    float2 b=mcPhase(u*13.f-t*3.9f),d=mcPhase(u*38.f+t*3.6f),e=mcPhase(u*7.f+t*1.8f);
    float aa=max(.00145f,unit), gain=.127f+.098f*p->detail;
    float3 outLight=RGB(0.f);
    for(int j=0;j<32;j++){
        float v=j*(1.f/32.f);
        float ring=.849f+.059f*m.y+.161f*n.x+gain*o.y+.302f*v;
        float wave=(.316f+.19f*p->detail)*(b.y+.46f*d.x)*(.54f+.46f*e.y);
        float distance=mix(r-ring,pt.y-wave,h);
        float k=peak(distance/aa);
        float3 pigment=v<.68f?p->color:p->accent;
        float s=.26f+.25f*sq(sin(a*2.f+2.1f*t+v));
        outLight+=(pigment*s+RGB((j%10==0)?.45f:.037f))*k*k;
        m=mcStep(m,mcPhase(.1875f));n=mcStep(n,mcPhase(-.0625f));o=mcStep(o,mcPhase(.046875f));
        b=mcStep(b,mcPhase(.125f));d=mcStep(d,mcPhase(.1875f));e=mcStep(e,mcPhase(.09375f));
    }
    return light(dst,outLight,p->opacity);
}
static inline float4 mcEmbers(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    pt.y/=cos(p->width);
    float d=dot(pt,pt);
    if(d<.41f||d>14.f)return dst;
    float r=sqrt(d),t=p->time,drive=p->detail;
    float2 uv=pt/(.4f+.6f*r);
    float3 dust=RGB(0.f);
    // Inverse radial advection keeps particles coherent across seeks.
    for(int i=0;i<3;i++){
        float2 q=uv*(1.f-.06f*drive);
        q=mcStep(q,mcPhase(.24f*t+.7f*i));
        float f=68.f-22.f*i;
        float flux=speck(q*f,p->seed+31u*i,.33f,min(.8f,f*unit));
        dust+=(i==1?p->accent:p->color)*flux;
    }
    return light(dst,dust*(.58f+drive*1.62f)*smooth01((r-.65f)*4.f)*smooth01((3.7f-r)*.57f),p->opacity);
}

// Limb scattering and a moving terminator. Width places the sun relative
// to the apparent horizon. All fields share a single rotating surface map.
static inline float mcCloud(float2 uv,uint seed){
    float density=0.f, gain=.53f;
    for(int i=0;i<6;i++){
        density+=noise2(uv,seed)*gain;
        uv=V2(1.86f*uv.x-.97f*uv.y,.97f*uv.x+1.86f*uv.y);
        gain*=.51f;
    }
    return density;
}
static inline float4 mcHorizon(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    float r=sqrt(dot(pt,pt)),edge=r-1.f;
    float t=p->time, heat=p->detail;
    float altitude=(p->width-.5f)*.29f;
    float2 sun=V2(0.f,-1.f-altitude);
    float2 ray=pt-sun;
    float sd=sqrt(dot(ray,ray));
    float3 hot=p->color, cool=p->accent;
    float visibility=smooth01((altitude+.035f)*24.f);
    float incidence=peak(pt.x*2.9f)*sat(-pt.y);
    float3 corona=hot*(.48f+1.21f*heat)+V3(.18f,.08f,.035f);
    float3 c=V3(.007f,.008f,.021f);
    if(edge>0.f){
        float2 skyUV=pt+V2(.003f*t,0.f);
        float dust=mcCloud(skyUV*3.2f,p->seed);
        float path=pt.y+1.42f-.29f*pt.x+.35f*(dust-.47f);
        c+=cool*(.012f+.29f*peak(path*6.f)*sq(dust)) + hot*(.10f*sq(dust)*peak(path*12.f));
        float stars=speck(skyUV*107.f,p->seed,.27f,unit*130.f)
            +speck(skyUV*41.f,p->seed+17u,.12f,unit*78.f);
        c+=V3(.86f,.91f,1.f)*(stars*1.9f);
        float scattering=peak(edge*8.f)*(.085f+.32f*heat);
        c+=cool*scattering;
        c+=corona*((.2f+.97f*incidence)*peak(edge*36.f)+.48f*incidence*peak(edge*9.f));
        c+=V3(1.f,.89f,.68f)*smooth01(.5f+(.031f-sd)/max(.001f,unit));
    } else {
        float nz=sqrt(max(0.f,1.f-r*r));
        float2 uv=V2(atan2(pt.x,max(.0001f,nz))+.055f*t,asin(pt.y));
        float lat=uv.y;
        uv*=V2(2.3f,4.8f);
        float twist=noise2(uv,p->seed);
        uv+=V2(.44f*twist,.66f*twist+.013f*t);
        float terrain=mcCloud(uv,p->seed+9u);
        float2 cloudUV=uv*3.9f+V2(.028f*t,terrain*3.1f);
        float cloud=mcCloud(cloudUV,p->seed);
        float ridges=smooth01((cloud-.29f)*2.55f);
        float relief=sq(ridges)*(.35f+.73f*noise2(cloudUV*39.f,p->seed));
        float glint=peak(pt.x*18.f)*peak(nz*4.f);
        float daylight=smooth01((.07f+.55f*visibility-nz)*1.85f)*sat(-pt.y*1.5f);
        float3 clouds=V3(.55f,.61f,.82f)*(.025f+.19f*terrain+relief*.97f);
        c+=clouds*(.035f+.17f*peak(nz*1.83f))+cool*(.11f*peak(nz*2.6f));
        c+=daylight*((hot+RGB(.18f))*((.09f+relief+.23f*terrain)*(.52f+incidence))+clouds*.33f);
        c+=hot*(glint*(1.2f-.92f*ridges)*visibility);
        float settlements=smooth01(1.f-fabs(terrain-.46f)*23.f);
        float spots=sq(sq(noise2(uv*131.f,p->seed+23u)));
        c+=V3(1.f,.49f,.13f)*(settlements*spots*sq(1.f-ridges)*(1.f-daylight)*1.6f);
        float aurora=edge+.043f+.021f*sin(lat*12.f+twist*6.f-t*.48f)+.021f*terrain;
        c+=cool*(heat*peak(aurora*141.f)*(.3f+.69f*cloud));
    }
    // Hot inner gas, detached high-altitude shell, then lens flare.
    float thin=max(.0016f,unit*.84f);
    float layers=peak(edge/thin)+.44f*peak((edge-.005f)/thin)+.16f*peak((edge-.011f)/thin);
    c+=(cool*.87f+hot*(.32f+incidence))*((.67f+heat)*layers+.32f*peak(edge*76.f));
    float beam=peak(ray.y*412.f)*peak(ray.x*2.4f);
    float flare=(2.f*peak(sd*24.f)+.73f*peak(sd*6.f)+.53f*beam)*visibility;
    c+=corona*flare+V3(1.f,.84f,.68f)*(visibility*peak(sd*46.f)*2.8f);
    return over(dst,c,p->opacity);
}

// Signed distances in object space. +Y points down and +Z faces the lens.
// Form 10..35 is the rounded monoline alphabet. Every glyph has its own pose.
static inline float pmLen(float2 v){return sqrt(dot(v,v));}
static inline float pmLine(float2 v,float2 a,float2 b) {
    float2 e=b-a;
    return pmLen(v-a-e*sat(dot(v-a,e)/max(dot(e,e),.00001f)));
}
static inline float pmBox(float2 v,float x,float y){
    float a=fabs(v.x)-x,b=fabs(v.y)-y;
    return min(max(a,b),0.f)+sqrt(sq(max(0.f,a))+sq(max(0.f,b)));
}
static inline float pmOval(float2 v,float x,float y){
    float2 a=V2(v.x,max(0.f,fabs(v.y)-y));
    return pmLen(a)-x;
}
static inline float pmGlyph(float2 p,uint g){
    const float x=p.x,y=p.y;
    const float2 lt=V2(-.5f,-.7f),lb=V2(-.5f,.7f),rt=V2(.5f,-.7f),rb=V2(.5f,.7f);
    const float left=pmLine(p,lt,lb),right=pmLine(p,rt,rb);
    const float top=pmLine(p,lt,rt),bottom=pmLine(p,lb,rb);
    const float middle=pmLine(p,V2(-.5f,0),V2(.5f,0));
    const float o=fabs(pmOval(p,.5f,.2f));
    float2 cap=V2(x,fabs(y)-.2f);
    const float c=x<0.f?o:(cap.y>=.75f*x?fabs(pmLen(cap)-.5f):pmLen(cap-V2(.4f,.3f)));
    const float bowl=fabs(pmLen(p-V2(.128f,-.326f))-.374f);
    const float hook=min(pmLine(p,lt,V2(.128f,-.7f)),pmLine(p,V2(-.5f,.048f),V2(.128f,.048f)));
    const float stem=pmLine(p,V2(0,-.7f),V2(0,.7f));
    switch(g){
    case 10:return min(pmLine(V2(fabs(x),y),V2(0,-.7f),rb),pmLine(p,V2(-.38f,.37f),V2(.38f,.37f)));
    case 11:return min(left,min(pmLine(V2(x,fabs(y)),V2(-.5f,.7f),V2(.14f,.7f)),
             min(pmLine(p,V2(-.5f,0),V2(.14f,0)),x<.14f?1.f:fabs(pmLen(V2(x-.14f,fabs(y)-.35f))-.35f))));
    case 12:return c;
    case 13:return min(left,min(pmLine(V2(x,fabs(y)),V2(-.5f,.7f),V2(0,.7f)),x<0.f?1.f:o));
    case 14:return min(min(top,bottom),min(left,pmLine(p,V2(-.5f,0),V2(.35f,0))));
    case 15:return min(top,min(left,pmLine(p,V2(-.5f,0),V2(.35f,0))));
    case 16:return min(y<0.f?c:o,pmLine(p,V2(.11f,.1f),V2(.5f,.1f)));
    case 17:return min(middle,min(left,right));
    case 18:return stem;
    case 19:return min(pmLine(p,rt,V2(.5f,.2f)),y>.2f?o:pmLen(p-V2(-.5f,.2f)));
    case 20:return min(left,pmLine(V2(x,fabs(y)),V2(-.5f,0),rb));
    case 21:return min(left,bottom);
    case 22:return min(min(left,right),pmLine(V2(fabs(x),y),rt,V2(0,.12f)));
    case 23:return min(min(left,right),pmLine(p,lt,rb));
    case 24:return o;
    case 25:return min(left,min(hook,x>.128f?bowl:1.f));
    case 26:return min(o,pmLine(p,V2(.18f,.36f),V2(.56f,.78f)));
    case 27:return min(min(left,min(hook,x>.128f?bowl:1.f)),pmLine(p,V2(-.04f,.05f),rb));
    case 28:{
        float capL=pmLine(p,V2(-.13f,-.70f),V2(.395f,-.70f));
        float capR=pmLine(p,V2(.13f,.70f),V2(-.395f,.70f));
        float bar=pmLine(p,V2(-.13f,0),V2(.13f,0));
        float low=x>.13f?fabs(pmLen(p-V2(.13f,.35f))-.35f):1.f;
        float high=x<-.13f?fabs(pmLen(p-V2(-.13f,-.35f))-.35f):1.f;
        return min(bar,min(min(capL,capR),min(low,high)));
    }
    case 29:return min(top,stem);
    case 30:return y>.2f?o:min(left,right);
    case 31:return pmLine(V2(fabs(x),y),rt,V2(0,.7f));
    case 32:return min(pmLine(V2(fabs(x),y),V2(.61f,-.7f),V2(.33f,.7f)),pmLine(V2(fabs(x),y),V2(.33f,.7f),V2(0,.03f)));
    case 33:return min(pmLine(p,lt,rb),pmLine(p,rt,lb));
    case 34:return min(pmLine(V2(fabs(x),y),rt,V2(0,.08f)),pmLine(p,V2(0,.08f),V2(0,.7f)));
    default:return min(min(top,bottom),pmLine(p,rt,lb));
    }
}
static inline float pmSolidDistance(float3 p,uint form,float inflation) {
    if(form==0u)return sqrt(dot(p,p))-1.f;
    float2 q=p.xy;
    float r=.17f+.163f*inflation;
    float h=.10f,d=0.f;
    if(form>=10u){
        d=pmGlyph(q,form);
        r=.166f+.07f*inflation;
        h=.032f+.068f*inflation;
    }else if(form==1u||form==8u){
        // Closest point on the inner triangle, with rounded vertices.
        float2 j=V2(q.x,fabs(q.y));
        float line=pmLine(j,V2(-.48f,.70f),V2(.81f,0));
        d=min(line,pmLine(j,V2(-.48f,0),V2(-.48f,.70f)));
        if(j.x>-.48f && j.y<(.81f-j.x)*.54263566f)d=-d;
        r=.31f;
        h=.116f-.105f*dot(q,q);
    }else if(form==2u||form==3u){
        d=pmBox(q,.74f,form==2u?.74f:1.52f);
        h=.13f;
    }else if(form==4u){
        d=pmLine(V2(fabs(q.x),q.y),V2(.39f,-.32f),V2(0,.39f));
        r=.475f;h=0;
    }else if(form==5u){
        d=fabs(pmLen(q)-.724f); h=0;
    }else if(form==6u){
        float a=atan2(q.x,-q.y);
        a-=floor(a/1.25663706f+.5f)*1.25663706f;
        d=pmLine(V2(sin(a),cos(a))*pmLen(q),V2(0,0),V2(0,.81f));r*=.75f;
    }else{
        d=min(pmLine(q,V2(-.82f,0),V2(.74f,0)),pmLine(V2(q.x,fabs(q.y)),V2(.74f,0),V2(.06f,.66f)));r*=.8f;
    }
    float z=fabs(p.z)-h;
    return sqrt(sq(max(0.f,d))+sq(max(0.f,z)))+min(0.f,max(d,z))-r;
}
static inline float3 pmTurn(float3 q,float2 yaw,float2 pitch){
    float x=q.x*yaw.x-q.z*yaw.y,z=q.z*yaw.x+q.x*yaw.y;
    return V3(x,q.y*pitch.x+z*pitch.y,z*pitch.x-q.y*pitch.y);
}
static inline float3 pmUnit(float3 v){ return v/sqrt(max(dot(v,v),.0000001f)); }
static inline float pmPow4(float x){return sq(sq(x));}
static inline float4 pmShade(float4 dst,float2 xy,float unit,MC_DATA MCLayer *p,MCPose pose){
    uint form=(uint)p->bounds.x;
    float blur=p->bounds.z;
    float bound=(form==3u?2.22f:1.39f)+blur*.14f;
    if(dot(xy,xy)>bound*bound)return dst;
    float yaw=p->bounds.w,pitch=(p->width-.5f)*3.14159f;
    float2 ya=V2(cos(yaw),sin(yaw)),pi2=V2(cos(pitch),sin(pitch));
    float2 screen=V2(xy.x*pose.c-xy.y*pose.s,xy.y*pose.c+xy.x*pose.s);
    float3 start=pmTurn(V3(xy.x,xy.y,bound),ya,pi2);
    float3 ray=pmTurn(V3(0,0,-1),ya,pi2);
    float depth=0.f,edge=unit+blur*.13f,nearest=100.f,at=0.f;
    for(int j=0;j<26;j++){
        float dist=pmSolidDistance(start+depth*ray,form,p->detail);
        if(dist<nearest){nearest=dist;at=depth;}
        if(dist<unit*.14f||depth>2.f*bound||(dist>edge&&dist>nearest+.001f))break;
        depth+=dist*.96f;
    }
    if(nearest>edge)return dst;
    float3 q=start+at*ray;
    float k=.002f+blur*.055f;
    float3 ex=V3(k,0,0),ey=V3(0,k,0),ez=V3(0,0,k);
    float3 normal=pmUnit(V3(pmSolidDistance(q+ex,form,p->detail)-pmSolidDistance(q-ex,form,p->detail),
        pmSolidDistance(q+ey,form,p->detail)-pmSolidDistance(q-ey,form,p->detail),
        pmSolidDistance(q+ez,form,p->detail)-pmSolidDistance(q-ez,form,p->detail)));
    float3 vx=pmTurn(V3(pose.c,-pose.s,0),ya,pi2),vy=pmTurn(V3(pose.s,pose.c,0),ya,pi2);
    float3 n=V3(dot(normal,vx),dot(normal,vy),-dot(normal,ray));
    float nv=sat(n.z),rim=sq(1.f-nv);
    float3 refl=2.f*nv*n-V3(0,0,1);
    float nl=dot(n,V3(-.48f,-.72f,.5f));
    float3 base=mix(p->color,p->accent,smooth01(.45f+.31f*screen.y+.37f*n.y+.09f*n.x));
    float3 bounce=V3(.95f,.36f,.52f)*sq(sat(n.y))*.29f+V3(.25f,.65f,1)*sq(sat(n.x))*.23f;
    float3 col=base*(.54f+.50f*sat(.42f+nl*.75f)) + bounce;
    float key=pmPow4(sat(dot(n,V3(-.345f,-.526f,.776f))));
    float soft=pmPow4(sat(dot(n,V3(.78f,.24f,.578f))));
    float strip=1.f-smooth01((pmBox(refl.xy-V2(-.49f,-.65f),.28f,.041f)-.065f)/(.048f+blur*.21f));
    float kicker=peak((refl.x-.82f)*29.f)*sq(sat(1.f-fabs(refl.y)))*sat(nv*4.f);
    float3 spec=RGB(.13f*key+.61f*pmPow4(pmPow4(key))+.4f*strip)+V3(.48f,.9f,1)*(soft*.39f+kicker);
    float alpha=1.f;
    if(p->bounds.y==1.f){
        float3 behind=dst.xyz/max(.01f,dst.w);
        col=mix(behind,base,.23f+.42f*rim)+(.31f*base+.17f)*peak((nv-.35f)*14.f);
        alpha=.78f+.22f*rim;
    }else if(p->bounds.y==2.f){
        float env=.23f+.67f*smooth01(.5f-4.f*refl.y)+.74f*peak((refl.y-.48f)*7.f);
        col=mix(base,RGB(env),.73f)+bounce*.53f;
    }
    col+=spec*(1.f-.7f*blur)+V3(.57f,.78f,1)*(.47f*rim)+RGB(.3f*peak((nv-.13f)*20.f));
    if(form==1u&&q.z>.14f&&normal.z>0.f){
        float2 f=q.xy+V2(.134f,.008f);
        float2 eye=V2(fabs(f.x)-.214f,f.y+.071f);
        float open=smooth01(p->detail*1.5f);
        float de=pmOval(eye,.022f+.048f*open,.051f*open);
        if(open<.21f)de=pmBox(eye,.06f,.008f)-.018f;
        float shine=sat(.5f+(.022f-pmLen(eye-V2(f.x>0?-.021f:.021f,-.062f)))/edge)*open;
        float blush=peak(sq((fabs(f.x)-.298f)/.087f)+sq((f.y-.088f)/.045f));
        col=mix(col,V3(1,.165f,.22f),.76f*blush);
        float mouth=pmLen(V2(f.x,f.y-.083f))-.094f;
        mouth=max(mouth,.098f-f.y);
        float smile=sat(.5f+(.009f-mouth)/edge);
        float tongue=sat(.5f+(.087f-pmLen(f-V2(.016f,.239f)))/edge);
        float3 ink=V3(.091f,.045f,.156f);
        col=mix(col,ink+RGB(shine+.18f*sat(eye.y*12.f)),sat(.5f-de/edge));
        col=mix(col,mix(ink,V3(1,.2f,.31f),tongue),smile);
    }
    float coverage=sat(.72f+(.16f*unit-nearest)/edge);
    if(nearest<unit*.16f)coverage=mix(1.f,smooth01(nv*2.8f),blur);
    // Filmic shoulder preserves colour through bright reflections.
    float3 excess=V3(max(0.f,col.x-.79f),max(0.f,col.y-.79f),max(0.f,col.z-.79f));
    col-=excess-excess/(RGB(1.f)+excess*4.65f);
    return over(dst,clampRgb(col),alpha*coverage*p->opacity);
}

// Lens samples move across a hexagonal aperture. A crisp layer only costs
// one intersection. Keep the lens inside the per-pose shutter integration.
static inline float4 pmSolid(float4 dst,float2 xy,float unit,MC_DATA MCLayer *p,MCPose pose){
    float radius=p->bounds.z*.126f;
    if(radius<unit*.5f)return pmShade(dst,xy,unit,p,pose);
    if(dot(xy,xy)>(p->bounds.x==3.f?5.76f:2.56f))return dst;
    float4 accum=pmShade(dst,xy,unit,p,pose);
    for(int j=0;j<6;j++){
        float a=(float)j*1.04719755f;
        accum+=pmShade(dst,xy+V2(cos(a),sin(a))*radius,unit,p,pose);
    }
    return accum*(1.f/7.f);
}
// Three parallax strata of lit density lobes. Integrate the chord length of
// each sphere along the viewing ray, then use exponential transmittance.
static inline float4 pmClouds(float4 dst,float2 pt,MC_DATA MCLayer *p){
    float focus=p->bounds.z;
    float2 uv=pt;
    float3 tint=p->color;
    float a=0.f;
    for(int i=0;i<5;i++){
        float2 q=uv*(2.96f-.46f*i)+V2(p->time*(.14f+.056f*i)+i*8.31f,-.264f*i);
        float h=0.f,l=0.f;
        for(int j=-1;j<=1;j++){
            float id=floor(q.x)+j;
            uint k=cell(id,i,p->seed);
            float r=.46f+.26f*lum(k);
            float x=q.x-id-.5f;
            float y=q.y-(lum(hash32(k))-.5f)*.61f;
            float2 d=V2(x,min(y,0.f))/r;
            float z=1.f-dot(d,d);
            float t=sqrt(sat(z));
            float light=sat(.66f*t-.42f*d.x-.72f*d.y-.31f*y);
            float depth=smooth01(.43f+z/(.21f+.78f*focus+.055f*(4-i)))*(.23f+.77f*t);
            h+=depth;l+=depth*(light+.24f*peak((z-.13f)*7.f));
        }
        float f=1.f-exp(-h*(2.8f+i*.77f));
        float lit=sat(l/max(h,.0001f)+.02f-.126f*i);
        float3 scatter=mix(p->accent,p->color,smooth01(lit)) + RGB(.19f*p->detail*pmPow4(lit));
        scatter=mix(scatter,p->color,p->width*(.66f-.15f*i));
        tint=mix(tint,scatter,f);
        a+=f*(1.f-a);
    }
    return over(dst,clampRgb(tint),p->opacity*a);
}
// A deterministic cell is an instance ID. Perspective and phase derive
// from that ID so scrubbing never resimulates a particle history.
static inline float4 pmFlock(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    for(int i=0;i<4;i++){
        float z=1.f+.81f*(3-i);
        float2 v=pt*z+V2(.41f*sin(.94f*p->time+i)+i*13.8f,p->time*(1.21f+.32f*i)+i*.32f);
        uint k=cell(v.x,v.y,p->seed+i*103u);
        if(lum(k)>p->detail)continue;
        float phase=lum(hash32(k))*6.283f;
        float t=phase+p->time*(1.2f+lum(hash32(k+1u))*2.7f);
        float2 q=v-V2(floor(v.x)+.5f+.152f*sin(t),floor(v.y)+.5f+.141f*cos(t+phase));
        float r=(.06f+.206f*p->width)*(.55f+.45f*lum(hash32(k+17u)));
        float blur=p->bounds.z*(.03f+.04f*fabs(2.f-i));
        if(dot(q,q)>sq(r+blur+unit*z))continue;
        float2 b=V2(q.x*cos(t)-q.y*sin(t),q.x*sin(t)+q.y*cos(t));
        b.x/=.25f+.75f*fabs(cos(t*1.7f));
        float d=pmBox(b,.48f*r,.24f*r)-.25f*r;
        float lens=unit*z+blur;
        float3 base=mix(p->color,p->accent,smooth01(.5f+.5f*sin(phase*3.f)));
        float lit=.84f+.19f*sin(t*2.1f);
        float3 color=base*lit+RGB(.85f*peak((d+.05f*r)*13.f/r)*sat(-q.y/r)+pmPow4(sat(sin(t)))*.38f);
        dst=over(dst,clampRgb(color),p->opacity*sat(.52f-d/lens)*r/(r+blur));
    }
    return dst;
}

// Environment layers use the free form channel of the particle kernel. Local
// coordinates use the short edge so a unit keeps the same scale in both views.
// Windows and buildings have a fixed seed. Only light and water move in time.
static inline float4 pmSkyline(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    float t=p->time,water=sat(pt.y/unit+.5f);
    float depth=fabs(pt.y);
    float2 q=pt;
    float3 haze=p->color;
    float blur=p->bounds.z;
    float chop=0.f;
    if(water>0.f){
        float swell=sin(pt.y*37.f-1.8f*t+pt.x*3.f);
        float2 st=V2(pt.x*58.f+t*.86f,pt.y*643.f-3.6f*t+swell);
        chop=noise2(st,p->seed)-.5f;
        q.x+=chop*(.003f+depth*.14f)+swell*.002f;
        depth*=.77f+.58f*chop;
    }
    float3 c=RGB(0);float cover=0.f;
    for(int i=0;i<4;i++){
        float z=(float)i/3.f;
        float freq=26.f-18.f*z;
        float lane=q.x*freq+37.23f*i;
        uint seed=cell(lane,(float)i,p->seed);
        float u=fract(lane)-.5f;
        float shape=lum(hash32(seed+1u));
        float w=.27f+.223f*shape;
        float rise=lum(seed);
        float height=(.052f+(.08f+.51f*p->width)*sq(rise))*(1.05f-.54f*z);
        float aa=max(.00013f,unit+.012f*blur);
        float wall=height-depth;
        float cut=(w-fabs(u))/freq;
        float d=min(cut,wall);
        if(shape>.48f) d=max(d,min((w*.57f-fabs(u))/freq,wall+.016f));
        if(shape>.75f) d=max(d,min((.016f-fabs(u))/freq,wall+.064f));
        float m=sat(.5f+d/aa);
        if(m<=0.f) continue;
        float face=sat(.5f+(u-.15f*shape)/(aa*freq));
        float3 tower=haze*((.68f-.61f*z)*(.81f-.36f*face)+.071f*sat(depth*5.f));
        float2 uv=V2(lane*13.f,depth*(182.f-61.f*z));
        float xw=fabs(fract(uv.x)-.5f),yw=fabs(fract(uv.y)-.5f);
        float pane=sat(.5f+(.274f-xw)/max(.04f,aa*freq*13.f))*sat(.5f+(.24f-yw)/max(.06f,aa*150.f));
        uint win=cell(uv.x,uv.y,seed);
        float prob=lum(win);
        float lit=sat((p->detail-prob)*24.f);
        float3 lamp=mix(p->accent,V3(.48f,.88f,1.f),sq(lum(hash32(seed+3u))));
        float edge=peak(cut*1350.f/(1.f+blur*27.f));
        float floorLight=peak((yw-.41f)*21.f);
        float glass=pane*lit*(.24f+.77f*lum(hash32(win)))+.041f*floorLight;
        float line=shape>.85f?.61f:.071f;
        glass+=line*edge+peak(wall*990.f)*.16f;
        tower+=lamp*(glass+.15f*blur*lit)*(.44f+z*.85f);
        if(shape>.76f) tower+=p->accent*peak(u*66.f)*peak((wall+.055f)*186.f)*(.58f+.38f*sin(3.f*t+shape*25.f));
        c=mix(c,tower,m);
        cover+=m*(1.f-cover);
    }
    float glint=peak(pt.y*470.f)*(.17f+.83f*sq(sin(q.x*175.f)));
    c+=p->accent*glint;
    if(water>0.f){
        float3 pier=haze*(.078f+chop*.12f);
        c=mix(c,pier+c*(.71f+.78f*chop)*peak(depth*3.7f),water);
        cover=max(water,cover);
    }
    return over(dst,clampRgb(c),cover*p->opacity);
}

// Rain moves down in local coordinates. Rotate the layer for crosswind.
// Long exposure near the camera, short low-contrast streaks in the distance.
static inline float4 pmRain(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    float3 sum=RGB(0);
    for(int i=0;i<3;i++){
        float z=1.f+.96f*i;
        float2 v=V2(pt.x*79.f*z,(pt.y-p->time*(1.76f-.37f*i))*7.f*z);
        float jitter=lum(cell(v.x,0.f,p->seed+i*121u));
        v.y+=jitter;
        uint k=cell(v.x,v.y,p->seed+i*779u);
        if(lum(k)>p->detail)continue;
        float x=fract(v.x)-.15f-.7f*lum(hash32(k));
        float y=(fract(v.y)-.5f)/(.029f+.46f*p->width);
        float w=.018f+min(.21f,unit*41.f*z)+p->bounds.z*.17f/z;
        float alpha=sq(sat(1.f-y*y))*peak(x*1.52f/w)*(.047f/w);
        float light=.26f+.84f*sq(lum(hash32(k+8u)));
        sum+=mix(p->color,p->accent,jitter)*alpha*light/z;
    }
    return light(dst,sum,p->opacity);
}

// Analytic dielectric silhouette. Transmission reads the underlying pixel.
// The moving light strips are an environment approximation, not scene ray tracing.
static inline float4 pmLens(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p){
    float r=sqrt(dot(pt,pt)),t=p->time;
    float edge=max(.0001f,unit+.09f*p->bounds.z);
    if(r>1.f+edge)return dst;
    float z=sqrt(sat(1.f-r*r));
    float3 n=V3(pt.x,pt.y,z);
    float3 v=n*(2.f*z)-V3(0,0,1);
    float fres=.028f+.972f*pmPow4(1.f-z)*(1.f-z);
    float bevel=peak((r-.988f)/(edge+.005f));
    float3 behind=dst.xyz/max(.001f,dst.w);
    float3 tint=mix(p->color,p->accent,smooth01(.49f-.53f*pt.y));
    float3 c=mix(behind,tint,p->width*(.28f+.47f*z));
    float drift=.12f*sin(t*.83f);
    float stripe=peak((v.y+.53f+.26f*v.x+drift)*67.f);
    float band=peak((v.y+.59f+.25f*v.x+drift)*12.f);
    float cuts=peak((v.x-.81f)*89.f)*sat(1.f-v.y*1.6f);
    float gleam=pmPow4(pmPow4(sat(dot(n,pmUnit(V3(-.49f+drift,-.67f,.54f))))));
    float3 spec=RGB(.25f*band+.53f*stripe+.92f*cuts+gleam*(.3f+1.6f*pmPow4(gleam)));
    float curve=r-.87f-.088f*pt.x-.044f*sin(3.6f*pt.y+2.6f*t);
    float caustic=peak(curve*48.f)*sat(pt.y*1.7f-.27f);
    spec+=p->accent*(caustic+.24f*peak(curve*11.f));
    spec+=p->color*peak((v.y-.18f*sin(v.x*5.f+t))*12.f)*.42f;
    c+=spec*p->detail*(1.f-.69f*p->bounds.z);
    c+=(.46f*bevel+.63f*fres)*(RGB(.50f)+tint*.74f);
    float alpha=sat(.5f+(1.f-r)/edge)*p->opacity;
    return over(dst,clampRgb(c),alpha*max(dst.w,sat(.14f+.55f*p->width+max3(spec)*p->detail+fres+bevel)));
}

static inline float4 mcPaint(float4 dst, float2 xy, MC_DATA MCLayer *p, uint kinds, MCPose pose) {
    float a = p->opacity;
    if (a<=0.f) return dst;
    if (pose.size<=0.f) return (p->kind==20 || (p->kind==24 && !p->alternate)) ? dst*(1.f-a) : dst;
    float2 uv = (xy-V2(pose.x,pose.y))*p->unit;
    if ((kinds&(1u<<4)) && p->kind==4) return light(dst,trail(uv,p,pose),a);
    float2 local=V2(uv.x*pose.c+uv.y*pose.s,uv.y*pose.c-uv.x*pose.s);
    if ((kinds&(1u<<5)) && p->kind==5) return light(dst,burst(local,p,pose),a);
    float2 pt=local/pose.size;
    float unit=p->unit/pose.size;
    switch (p->kind) {
        case 0:
            return over(dst,mix(p->color,p->accent,sat(.5f+pt.y)),a);
        case 1:
            if (!(kinds&(1u<<1))) return dst;
            return over(dst,sky(pt,p,MC_NO_CELLS),a);
        case 2: {
            if (!(kinds&(1u<<2))) return dst;
            pt.y/=max(.02f,p->width);
            float mask=smooth01((1.f-dot(pt,pt))*1.28f);
            if (mask<=0.f) return dst;
            float2 field=pt+V2(.017f,-.033f)*p->time;
            float s=speck(field*95.f,p->seed,p->detail,unit*94.f);
            float h=speck(field*53.f,p->seed+104u,p->detail,unit*55.f);
            return light(dst,(p->color*s+p->accent*h)*mask,a);
        }
        case 3: {
            if (!(kinds&(1u<<3))) return dst;
            float power=.92f+.08f*sin(p->time*3.f);
            return light(dst,film(fire(local,pose.size,p->width,p->detail,p->color*p->color,p->accent)*power),a);
        }
        case 6: {
            if (!(kinds&(1u<<6))) return dst;
            float distance=1.f-sqrt(dot(pt,pt));
            float alpha=sat(distance/unit+.5f)*sat((p->width-distance)/unit+.5f);
            if (alpha<=0.f) return dst;
            float turn=fract(atan2(pt.y,pt.x)*.159154943f-p->time);
            if (turn>p->detail) return dst;
            return over(dst,mix(p->color,p->accent,turn),a*alpha);
        }
        case 7:
        case 8: {
            if (!(kinds&((1u<<7)|(1u<<8)))) return dst;
            pt.y/=max(p->width,.002f);
            float r=p->kind==7 ? sqrt(dot(pt,pt)) : max(fabs(pt.x),fabs(pt.y));
            if (r>1.f+unit) return dst;
            float texture=p->detail>0.f ? (lum(cell(local.x*964.f,local.y*964.f,p->seed))-.5f)*.126f : 0.f;
            float3 paint=mix(p->color,p->accent,sat(.5f+.5f*pt.y))+RGB(texture*p->detail);
            return over(dst,paint,a*sat(.5f+(1.f-r)/unit));
        }
        case 9:
        case 10:
            if (!(kinds&((1u<<9)|(1u<<10)))) return dst;
            return terrain(dst,pt,unit,p,profile(pt.x,p));
        case 11: {
            float f=lum(cell(pt.x*911.f,pt.y*911.f,p->seed+(uint)(int)floor(p->time*12.f)));
            float k=sat(.5f+(f-.5f)*(.5f+1.9f*p->detail));
            return over(dst,mix(p->color,p->accent,k),a*p->width);
        }
        case 12:
            return (kinds&(1u<<12)) ? mcTurbine(dst,pt,unit,p,pose) : dst;
        case 13:
            return (kinds&(1u<<13)) ? mcMercury(dst,local,p,pose) : dst;
        case 14: {
            if (!(kinds&(1u<<14))) return dst;
            pt.y/=max(.001f,p->width);
            float radius=sqrt(dot(pt,pt));
            float stop=min(.999f,p->detail);
            float blend=smooth01((radius-stop)/max(unit,1.f-stop));
            return over(dst,mix(p->color,p->accent,blend),a);
        }
        case 15: {
            if (!(kinds&(1u<<15)) || p->width<=0.f) return dst;
            if (dot(pt,pt)>sq(1.f+unit)) return dst;
            float sides=3.f+floor(9.f*p->detail+.5f);
            float sector=6.283185307f/sides;
            float theta=dot(pt,pt)>0.f ? atan2(pt.x,-pt.y) : 0.f;
            float normal=(floor(theta/sector)+.5f)*sector;
            float apothem=cos(.5f*sector);
            float depth=apothem-dot(pt,V2(sin(normal),-cos(normal)));
            float mask=sat(.5f+depth/unit);
            if (p->width<1.f) mask*=sat(.5f+(p->width*apothem-depth)/unit);
            return over(dst,mix(p->color,p->accent,sat(.5f+.5f*pt.y)),a*mask);
        }
        case 16: {
            if (!(kinds&(1u<<16)) || p->width<=0.f) return dst;
            // Analytic ballistic flight, with a fixed contact plane and
            // area-preserving compression near impact. Supports reverse seeks.
            float phase=fract(p->time);
            float lift=4.f*phase*(1.f-phase);
            float squash=1.f-.45f*p->detail*smooth01(1.f-lift*4.f);
            pt.y+=lift+p->width*squash;
            pt.x*=squash;
            pt.y/=squash;
            float mask=sat(.5f+(p->width-sqrt(dot(pt,pt)))/unit);
            float shade=sat(.5f+.5f*pt.y/p->width);
            return over(dst,mix(p->color,p->accent,shade),a*mask);
        }
        case 17: {
            if (!(kinds&(1u<<17)) || p->width<=0.f) return dst;
            float r=p->width*p->detail;
            float x=fabs(pt.x)-1.f+r, y=fabs(pt.y)-p->width+r;
            float dist=sqrt(sq(max(x,0.f))+sq(max(y,0.f)))+min(max(x,y),0.f)-r;
            return over(dst,mix(p->color,p->accent,sat(.5f+.5f*pt.x)),a*sat(.5f-dist/unit));
        }
        case 18: {
            // The cubic at time zero has controls (-1,0),(-1/3,1),
            // (1/3,-1),(1,0). Project onto the local tangent for an even
            // stroke, clamp to the trimmed segment, then round both tips.
            if (!(kinds&(1u<<18)) || p->width<=0.f || p->detail<=0.f) return dst;
            float end=2.f*p->detail-1.f;
            float u=min(end,max(-1.f,pt.x));
            float slope=pose.span*(3.f*u*u-1.f);
            float dy=pt.y-pose.span*u*(u*u-1.f);
            u=min(end,max(-1.f,u+(pt.x-u+dy*slope)/(1.f+slope*slope)));
            float d=sqrt(sq(pt.x-u)+sq(pt.y-pose.span*u*(u*u-1.f)));
            float edge=sat(.5f+(.5f*p->width-d)/unit);
            return over(dst,mix(p->color,p->accent,.5f+.5f*u),a*edge);
        }
        case 19: {
            if (!(kinds&(1u<<19)) || p->width<=0.f) return dst;
            float d=sqrt(sq(max(0.f,fabs(pt.x)-1.f))+sq(pt.y))-.5f*p->width;
            float halo=.45f*p->detail;
            if (d>halo+unit) return dst;
            float3 tint=mix(p->color,p->accent,sat(.5f+.5f*pt.x));
            float edge=sat(.5f-d/unit);
            float glow=sq(sat(1.f-d/max(unit,halo)))*p->detail;
            return over(dst,tint,a*max(edge,glow));
        }
        case 25:
            return (kinds&(1u<<25)) ? mcSpeaker(dst,pt,unit,p,pose) : dst;
        case 26:
            return (kinds&(1u<<26)) ? mcFilaments(dst,pt,unit,p) : dst;
        case 27:
            return (kinds&(1u<<27)) ? mcEmbers(dst,pt,unit,p) : dst;
        case 29:
            return (kinds&(1u<<29)) ? pmSolid(dst,pt,unit,p,pose) : dst;
        case 30:
            return (kinds&(1u<<30)) ? pmClouds(dst,pt,p) : dst;
        case 31:
            if (!(kinds&(1u<<31))) return dst;
            if (p->bounds.x==1.f) return pmSkyline(dst,pt,unit,p);
            if (p->bounds.x==2.f) return pmRain(dst,pt,unit,p);
            if (p->bounds.x==3.f) return pmLens(dst,pt,unit,p);
            return pmFlock(dst,pt,unit,p);
        case 28:
            return (kinds&(1u<<28)) ? mcHorizon(dst,pt,unit,p) : dst;
        case 23:
        case 24:
            if (!(kinds&((1u<<23)|(1u<<24)))) return dst;
            return mcPath(dst,pt,unit,p);
        case 20:
        case 21:
        case 22: {
            if (!(kinds&((1u<<20)|(1u<<21)|(1u<<22)))) return dst;
            pt.y/=max(.002f,p->width);
            float r=sqrt(dot(pt,pt));
            float edge=sat(.5f+(1.f-r)/unit);
            if (p->kind==21) {
                if (edge<=0.f) return dst;
                float turns=r>0.f ? atan2(pt.y,pt.x)*.159154943f : 0.f;
                float cycles=1.f+floor(4.f*p->detail+.5f);
                float t=.5f-.5f*cos(turns*cycles*6.283185307f);
                return over(dst,mix(p->color,p->accent,t),a*edge);
            }
            float feather=smooth01((1.f-r+.5f*unit)/max(unit,p->detail));
            // Destination-in on all previous layers in the *same* pass.
            // All four channels are premultiplied. No division at zero.
            if (p->kind==20) return dst*(1.f-a*(1.f-feather));
            return over(dst,mix(p->color,p->accent,sat(r)),a*feather);
        }
        default: return dst;
    }
}
// Both operands are premultiplied. Blend the overlapping coverage only.
// Evaluating a layer over clear first also preserves emissive falloff.
static inline float4 mcBlend(float4 dst, float4 src, uint mode) {
    float alpha=src.w+dst.w*(1.f-src.w);
    float3 d=dst.xyz, s=src.xyz;
    float3 rgb;
    if (mode==1u) {
        rgb=s+d-s*d;
    } else if (mode==3u) {
        rgb=V3(min(alpha,s.x+d.x),min(alpha,s.y+d.y),min(alpha,s.z+d.z));
    } else {
        float3 delta=d*src.w-s*dst.w;
        float3 overlap=mode==2u ? s*d : V3(fabs(delta.x),fabs(delta.y),fabs(delta.z));
        rgb=d*(1.f-src.w)+s*(1.f-dst.w)+overlap;
    }
    return V4(rgb.x,rgb.y,rgb.z,alpha);
}
static inline float4 mcLayerMask(float4 dst, float2 xy, MC_DATA MCLayer *p, uint kinds) {
    // The backdrop stays fixed for this layer's exposure. Do not accumulate
    // samples with source-over: that would change opacity on a static hold.
    float4 base=p->blend ? V4(0.f,0.f,0.f,0.f) : dst;
    float4 sum=V4(0.f,0.f,0.f,0.f);
    uint count=p->exposure ? 4u : 1u;
    for(uint i=0;i<count;i++) {
        MCPose pose={p->x,p->y,p->size,p->angle,p->c,p->s,p->span};
        if (p->exposure) pose=p->shutter[i];
        float4 src=mcPaint(base,xy,p,kinds,pose);
        sum+=p->blend ? mcBlend(dst,src,p->blend) : src;
    }
    return p->exposure ? sum*.25f : sum;
}
static inline float4 mcLayer(float4 dst, float2 xy, MC_DATA MCLayer *p) {
    return mcLayerMask(dst,xy,p,MC_ALL);
}
static inline uchar4 mcFinal(float4 p) {
    if(p.w<.00196f) return BYTE4(0,0,0,0);
    float3 c=clampRgb(p.xyz/p.w)*255.f+RGB(.5f);
    return BYTE4((unsigned char)c.x,(unsigned char)c.y,(unsigned char)c.z,(unsigned char)(255.f*sat(p.w)+.5f));
}
#ifdef __METAL_VERSION__
kernel void motion_columns(constant MCFrame &frame [[buffer(0)]],
                           constant MCLayer *layers [[buffer(1)]],
                           device float *sections [[buffer(2)]],
                           constant uint &mask [[buffer(3)]],
                           uint2 gid [[thread_position_in_grid]]) {
    if(gid.x>=frame.width || gid.y>=frame.count || !(mask & (1u<<gid.y)))return;
    constant MCLayer *p=layers+gid.y;
    float x=(float(gid.x)+.5f-p->x)*p->unit/p->size;
    sections[gid.y*frame.width+gid.x]=profile(x,p);
}

static inline void paintTerrain(constant MCFrame &frame, constant MCLayer *layers,
                                 device uchar4 *out, device const float *sections,
                                 uint mask, uint2 gid, uint kinds) {
    if(gid.x>=frame.width || gid.y>=frame.height)return;
    float2 xy=float2(gid)+.5f;
    // Only skip the underlying layers where an actual opaque foreground
    // surface covers the whole pixel. Preserve the feather and all borders.
    uint first=0;
    for (uint bits=mask;bits;) {
        uint i=31u-clz(bits);
        bits^=1u<<i;
        constant MCLayer *p=layers+i;
        if (p->opacity<1.f) continue;
        float section=sections[i*frame.width+gid.x];
        float depth=(xy.y-p->y)*p->unit/p->size + (p->kind==10 ? section : p->width*.036f*section);
        if (depth>p->unit/p->size) { first=i;break; }
    }
    float4 rgba=float4(0.f);
    for (uint i=first;i<frame.count;++i) {
        constant MCLayer *p=layers+i;
        if(mask & (1u<<i)) {
            float2 pt=(xy-float2(p->x,p->y))*p->unit/p->size;
            rgba=terrain(rgba,pt,p->unit/p->size,p,sections[i*frame.width+gid.x]);
        } else {
            rgba=mcLayerMask(rgba,xy,p,kinds);
        }
    }
    out[gid.y*frame.width+gid.x]=mcFinal(rgba);
}

kernel void motion_terrain(constant MCFrame &frame [[buffer(0)]],
                           constant MCLayer *layers [[buffer(1)]],
                           device uchar4 *out [[buffer(2)]],
                           device const float *sections [[buffer(3)]],
                           constant uint &mask [[buffer(4)]],
                           uint2 gid [[thread_position_in_grid]]) {
    paintTerrain(frame,layers,out,sections,mask,gid,MC_ALL);
}

kernel void motion_print(constant MCFrame &frame [[buffer(0)]],
                         constant MCLayer *layers [[buffer(1)]],
                         device uchar4 *out [[buffer(2)]],
                         device const float *sections [[buffer(3)]],
                         constant uint &mask [[buffer(4)]],
                         uint2 gid [[thread_position_in_grid]]) {
    // All active terrain layers in this specialization have column samples.
    paintTerrain(frame,layers,out,sections,mask,gid,MC_PAINT & ~((1u<<9)|(1u<<10)));
}

// The tile mask contains only conservative exclusions. Evaluate the usual
// shader at full pixel precision, preserving authored order and layer seeds.
kernel void motion_shapes(constant MCFrame &frame [[buffer(0)]],
                          constant MCLayer *layers [[buffer(1)]],
                          device uchar4 *out [[buffer(2)]],
                          constant ushort *tiles [[buffer(3)]],
                          uint2 gid [[thread_position_in_grid]]) {
    if (gid.x>=frame.width || gid.y>=frame.height) return;
    uint2 tile=gid*uint(MC_TILES)/uint2(frame.width,frame.height);
    uint mask=tiles[tile.y*MC_TILES+tile.x];
    float4 rgba=float4(0.f);
    while(mask) {
        uint i=31u-clz(mask & (0u-mask));
        rgba=mcLayerMask(rgba,float2(gid)+.5f,layers+i,MC_SHAPES);
        mask &= mask-1u;
    }
    out[gid.y*frame.width+gid.x]=mcFinal(rgba);
}

kernel void motion_optical(constant MCFrame &frame [[buffer(0)]],
                          constant MCLayer *layers [[buffer(1)]],
                          device uchar4 *out [[buffer(2)]],
                          constant ushort *tiles [[buffer(3)]],
                          uint2 gid [[thread_position_in_grid]]) {
    if (gid.x>=frame.width || gid.y>=frame.height) return;
    uint2 tile=gid*uint(MC_TILES)/uint2(frame.width,frame.height);
    uint mask=tiles[tile.y*MC_TILES+tile.x];
    float4 rgba=float4(0.f);
    while(mask) {
        uint i=31u-clz(mask & (0u-mask));
        rgba=mcLayerMask(rgba,float2(gid)+.5f,layers+i,MC_OPTICAL);
        mask &= mask-1u;
    }
    out[gid.y*frame.width+gid.x]=mcFinal(rgba);
}

kernel void motion_orbit(constant MCFrame &frame [[buffer(0)]],
                         constant MCLayer *layers [[buffer(1)]],
                         device uchar4 *out [[buffer(2)]],
                         device const float4 *skyPixels [[buffer(3)]],
                         uint2 gid [[thread_position_in_grid]]) {
    if(gid.x>=frame.width || gid.y>=frame.height)return;
    uint pixel=gid.y*frame.width+gid.x;
    float4 rgba=skyPixels[pixel];
    for(uint i=1;i<frame.count;++i)
        rgba=mcLayerMask(rgba,float2(gid)+.5f,layers+i,MC_ORBIT);
    out[pixel]=mcFinal(rgba);
}

// Same limited-range integer conversion as producer_world_input. Each
// thread owns one 2x2 block and reads the chroma sample once.
kernel void motion_video(device const uchar *nv [[buffer(0)]],
                         texture2d<float,access::write> color [[texture(0)]],
                         uint2 gid [[thread_position_in_grid]]) {
    uint w=color.get_width(), h=color.get_height();
    uint2 origin=gid*2u;
    if(origin.x>=w || origin.y>=h)return;
    uint c=w*h+gid.y*w+origin.x;
    int u=int(nv[c])-128, v=int(nv[c+1])-128;
    int3 chroma=int3(409*v,-100*u-208*v,516*u);
    for(uint i=0;i<4;++i) {
        uint2 coord=origin+uint2(i&1u,i>>1);
        int l=298*(int(nv[coord.y*w+coord.x])-16)+128;
        int3 rgb=clamp((int3(l)+chroma)>>8,int3(0),int3(255));
        color.write(float4(float3(rgb)*(1.f/255.f),1.f),coord);
    }
}

// Match wrSmoothSilhouettes directly in the sampled geometry texture.
// The mesh shader only writes solid pixels over transparent black.
static inline float4 worldSample(texture2d<float,access::read> world,uint2 xy) {
    float4 c=world.read(xy);
    if(xy.x==0 || xy.y==0 || xy.x+1>=world.get_width() || xy.y+1>=world.get_height()) return c;
    float4 l=world.read(xy-uint2(1,0)), r=world.read(xy+uint2(1,0));
    if(c.a==l.a && c.a==r.a)return c;
    float4 u=world.read(xy-uint2(0,1)), d=world.read(xy+uint2(0,1));
    if(c.a==u.a && c.a==d.a)return c;
    float4 sum=6.f*c+l+r+u+d;
    if(sum.a==0.f)return c;
    return floor(float4(sum.rgb/sum.a,sum.a*.1f)*255.f+.5001f)*(1.f/255.f);
}

// A fixed mode and layer mask let Metal strip unused branches and avoid
// keeping temporary values for the general stack live across the sky loop.
static inline void paintScene(constant MCFrame &frame, constant MCLayer *layers,
                              device uchar4 *out, device float4 *skyPixels,
                              uint skyMode, texture2d<float,access::read> world,
                              uint2 gid, uint kinds) {
    if(gid.x>=frame.width || gid.y>=frame.height)return;
    uint pixel=gid.y*frame.width+gid.x;
    float4 fg=worldSample(world,gid);
    // On the first static draw fill even the pixels behind the geometry.
    // A different camera pose can reveal them on the very next frame.
    if(fg.a>=1.f && skyMode!=2u) {out[pixel]=mcFinal(fg);return;}
    float4 bg=float4(0.f);
    float2 xy=float2(gid)+.5f;
    if (skyMode==1u) {
        bg=skyPixels[pixel];
    } else if (skyMode==2u) {
        bg=mcLayer(bg,xy,layers);
        skyPixels[pixel]=bg;
        if(fg.a>=1.f) {out[pixel]=mcFinal(fg);return;}
    } else if (skyMode==3u) {
        constant MCLayer *p=layers;
        float2 uv=(xy-float2(p->x,p->y))*p->unit;
        float2 pt=float2(uv.x*p->c+uv.y*p->s,uv.y*p->c-uv.x*p->s)/p->size;
        bg=over(bg,sky(pt,p,skyPixels),p->opacity);
    }
    for(uint i=skyMode?1u:0u;i<frame.count;++i)bg=mcLayerMask(bg,xy,layers+i,kinds);
    out[pixel]=mcFinal(over(bg,fg.rgb,fg.a));
}

kernel void motion_scene(constant MCFrame &frame [[buffer(0)]],
                         constant MCLayer *layers [[buffer(1)]],
                         device uchar4 *out [[buffer(2)]],
                         device float4 *skyPixels [[buffer(3)]],
                         constant uint &skyMode [[buffer(4)]],
                         texture2d<float,access::read> world [[texture(0)]],
                         uint2 gid [[thread_position_in_grid]]) {
    paintScene(frame,layers,out,skyPixels,skyMode,world,gid,MC_ALL);
}

kernel void motion_scene_sky(constant MCFrame &frame [[buffer(0)]],
                         constant MCLayer *layers [[buffer(1)]],
                         device uchar4 *out [[buffer(2)]],
                         device float4 *skyPixels [[buffer(3)]],
                         constant uint &skyMode [[buffer(4)]],
                         texture2d<float,access::read> world [[texture(0)]],
                         uint2 gid [[thread_position_in_grid]]) {
    paintScene(frame,layers,out,skyPixels,3u,world,gid,1u<<2);
}

kernel void motion_rgba(constant MCFrame &frame [[buffer(0)]],
                        constant MCLayer *layers [[buffer(1)]],
                        device uchar4 *out [[buffer(2)]],
                        device float4 *skyPixels [[buffer(3)]],
                        constant uint &skyMode [[buffer(4)]],
                        uint2 gid [[thread_position_in_grid]]) {
    if(gid.x>=frame.width || gid.y>=frame.height) return;
    uint pixel=gid.y*frame.width+gid.x;
    float4 rgba=float4(0.f);
    float2 xy=float2(gid)+.5f;
    if (skyMode==1u) rgba=skyPixels[pixel];
    for (uint i=(skyMode==1u ? 1u : 0u);i<frame.count;i++) {
        rgba=mcLayer(rgba,xy,layers+i);
        if (skyMode==2u && i==0u) skyPixels[pixel]=rgba;
    }
    out[pixel]=mcFinal(rgba);
}
#endif
#ifdef __METAL_VERSION__
struct MotionVertex {
    float4 position [[position]];
};
vertex MotionVertex motion_triangle(uint vid [[vertex_id]]) {
    MotionVertex v;
    v.position=float4(vid==1u ? 3.f : -1.f,vid==2u ? 3.f : -1.f,0.f,1.f);
    return v;
}
// Same conservative tile coverage as the offline optical pass. Transparent
// fragments outside the paths don't need to shade or read camera pixels.
fragment float4 motion_optical_overlay(MotionVertex vertexIn [[stage_in]],
                                      constant MCFrame &frame [[buffer(0)]],
                                      constant MCLayer *layers [[buffer(1)]],
                                      constant ushort *tiles [[buffer(2)]]) {
    uint2 tile=uint2(vertexIn.position.xy)*uint(MC_TILES)/uint2(frame.width,frame.height);
    uint mask=tiles[tile.y*MC_TILES+tile.x];
    float4 rgba=float4(0.f);
    while(mask) {
        uint i=31u-clz(mask & (0u-mask));
        rgba=mcLayerMask(rgba,vertexIn.position.xy,layers+i,MC_OPTICAL);
        mask &= mask-1u;
    }
    return rgba;
}
fragment float4 motion_overlay(MotionVertex vertexIn [[stage_in]],
                               constant MCFrame &frame [[buffer(0)]],
                               constant MCLayer *layers [[buffer(1)]]) {
    float4 rgba=float4(0.f);
    for(uint i=0;i<frame.count;i++) rgba=mcLayer(rgba,vertexIn.position.xy,layers+i);
    return rgba;
}
#endif

#ifdef __METAL_VERSION__
fragment float4 motion_compute_overlay(MotionVertex v [[stage_in]],
                                       texture2d<float,access::read> image [[texture(0)]]) {
    float4 p=image.read(uint2(v.position.xy));
    return float4(p.rgb*p.a,p.a);
}
// Ordinary Motion artwork can still be layered above a compute scene.
kernel void motion_compute_composite(constant MCFrame &frame [[buffer(0)]],
                                     constant MCLayer *layers [[buffer(1)]],
                                     texture2d<float,access::read_write> image [[texture(0)]],
                                     constant float &opacity [[buffer(2)]],
                                     uint2 gid [[thread_position_in_grid]]) {
    float4 p=image.read(gid)*opacity;
    for (uint i=0;i<frame.count;i++) p=mcLayer(p,float2(gid)+.5f,layers+i);
    image.write(float4(p.xyz/max(p.w,.00001f),p.w),gid);
}
#endif
