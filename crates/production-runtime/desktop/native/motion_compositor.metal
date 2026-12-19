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
    MC_COUNT = 25,
    MC_ALL = (1u<<MC_COUNT)-1u,
};
// Closest segment distance gives round joins. Half-open parity crossings
// support concave contours, horizontal edges and coincident anchors.
static inline float4 mcPath(float4 dst,float2 pt,float unit,MC_DATA MCLayer *p) {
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
    return over(dst,(base*p->color+stroke*p->accent)/alpha,p->opacity*alpha);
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
fragment float4 motion_overlay(MotionVertex vertexIn [[stage_in]],
                               constant MCFrame &frame [[buffer(0)]],
                               constant MCLayer *layers [[buffer(1)]]) {
    float4 rgba=float4(0.f);
    for(uint i=0;i<frame.count;i++) rgba=mcLayer(rgba,vertexIn.position.xy,layers+i);
    return rgba;
}
#endif
