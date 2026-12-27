#include "gpu_scheduler.h"
#include "motion_schedule.h"
// Offscreen Set geometry for timeline clips. Validated built-in meshes only.
// Scene JSON and camera units match GeometryScene. Textures are tightly packed
// straight-alpha RGBA8 frames, supplied by the timeline at the requested PTS.
typedef struct { const uint8_t *rgba; uint32_t w,h; } WorldTexture;
typedef struct {
    simd_float3 p, n;
    simd_float2 uv;
} WorldVertex;
typedef struct {
    WorldVertex v[3];
    simd_float2 lo,hi;
    unsigned instance;
} WorldTriangle;
typedef struct { float depth, u, v; const WorldTriangle *face; } WorldPixel;

static inline simd_float3 wrRotate(simd_float3 v,simd_float3 c,simd_float3 s) {
    simd_float3 a={v.x,c.x*v.y-s.x*v.z,s.x*v.y+c.x*v.z};
    simd_float3 b={c.y*a.x+s.y*a.z,a.y,-s.y*a.x+c.y*a.z};
    return (simd_float3){c.z*b.x-s.z*b.y,s.z*b.x+c.z*b.y,b.z};
}
static inline float wrSat(float v){return fminf(1.f,fmaxf(0.f,v));}
static inline float wrSmooth(float a,float b,float v){float f=wrSat((v-a)/(b-a));return f*f*(3.f-2.f*f);}
static inline float wrRule(float value,float count,float derivative){
    if(count<=0.f)return 0;
    float u=value*count,w=fmaxf(.0001f,derivative*count);
    return (1.f-wrSmooth(.35f*w,1.4f*w,fabsf(u-roundf(u))))*(1.f-wrSmooth(.22f,.65f,w));
}
static inline simd_float4 wrTexel(WorldTexture t,uint x,uint y){
    simd_uchar4 v;
    memcpy(&v,t.rgba+((size_t)y*t.w+x)*4,4);
    return __builtin_convertvector(v,simd_float4)*(1.f/255.f);
}
static inline simd_float4 wrSample(WorldTexture t,simd_float2 uv) {
    float u=fminf(t.w-1.f,fmaxf(0.f,uv.x*t.w-.5f));
    float v=fminf(t.h-1.f,fmaxf(0.f,uv.y*t.h-.5f));
    uint x=(uint)u,y=(uint)v, x1=MIN(x+1,t.w-1), y1=MIN(y+1,t.h-1);
    return simd_mix(simd_mix(wrTexel(t,x,y),wrTexel(t,x1,y),u-x),
                    simd_mix(wrTexel(t,x,y1),wrTexel(t,x1,y1),u-x),v-y);
}
static inline SpillProbe wrSpill(WorldTexture t){
    if(!t.rgba)return (SpillProbe){0};
    return (SpillProbe){spillEnergy(wrSample(t,(simd_float2){.25f,.25f})),spillEnergy(wrSample(t,(simd_float2){.75f,.25f})),
                        spillEnergy(wrSample(t,(simd_float2){.25f,.75f})),spillEnergy(wrSample(t,(simd_float2){.75f,.75f}))};
}
static inline simd_float3 wrShade(NRShot shot, const NRInstance *obj, simd_float3 n,
                   simd_float3 view, simd_float2 uv, simd_float2 deriv, const WorldTexture *inputs,const SpillProbe *probes) {
    simd_float4 video={0};
    if(obj->detail.w>=0.f) {
        WorldTexture t=inputs[obj->detail.w>=.5f];
        if(t.rgba){
            float aspect=(obj->size.x/obj->size.y)/(obj->color.w>0 ? obj->color.w : (float)t.w/t.h);
            video=wrSample(t,.5f+(uv-.5f)*(simd_float2){fminf(aspect,1.f),fminf(1.f/aspect,1.f)});
            if(video.w>=1.f)return video.xyz;
        }
    }
    simd_float3 sun=shot.sun.xyz,base=obj->color.xyz;
    float nl=fmaxf(simd_dot(n,sun),0),nv=wrSat(simd_dot(n,view)),metal=obj->surface.y;
    float engraving=fmaxf(wrRule(uv.x,obj->detail.x,deriv.x),wrRule(uv.y,obj->detail.y,deriv.y));
    simd_float3 h=simd_normalize(sun+view+.00001f);
    float spec=powf(wrSat(simd_dot(h,n)),128.f-123.f*obj->surface.x);
    float rim=powf(1.f-nv,3.2f);
    simd_float3 rgb=base*(shot.ambient.xyz+shot.sunlight.xyz*(.10f+.90f*nl)*(1-.42f*metal))
            +shot.sunlight.xyz*(.17f+(base-.17f)*metal)*spec
            +base*(obj->surface.z+rim*(.35f+metal*.60f))
            +engraving*(base+.10f)*.62f;
    if(obj->rotation.w>.5f && obj->detail.z<=1.f)
        rgb=celestialFinish(rgb,base,n,view,obj->surface.x,metal,obj->surface.z,engraving,(uint)obj->detail.z,shot.eye.w);
    if(obj->reflection.z>0)
        rgb=sourceSpill(rgb,base,n,metal,obj->reflection.z,probes[obj->reflection.x>=.5f]);
    if(obj->reflection.y>0){
        WorldTexture t=inputs[obj->reflection.x>=.5f];
        if(t.rgba){
            simd_float3 r=2*simd_dot(view,n)*n-view;
            simd_float4 reflected=wrSample(t,.5f-.5f*r.xy);
            float gain=obj->reflection.y*(1.f-obj->surface.x)*wrSmooth(-.1f,.25f,r.z);
            rgb=simd_mix(rgb,reflected.xyz,gain*reflected.w);
        }
    }
    return simd_mix(rgb,video.xyz,video.w);
}
static inline WorldVertex wrInterpolate(WorldVertex a,WorldVertex b,float t){
    return (WorldVertex){simd_mix(a.p,b.p,t),simd_mix(a.n,b.n,t),simd_mix(a.uv,b.uv,t)};
}
static inline WorldVertex wrProject(WorldVertex a,simd_float2 half) {
    float z=1.f/a.p.z;
    a.p.xy=half*(1.f+a.p.xy*z);
    a.p.z=z; a.n*=z; a.uv*=z;
    return a;
}

// Clip before perspective division. A camera may pass through a torus or move
// in front of the nearest panel without stretching it across the entire image.
static void wrSubmit(WorldVertex a,WorldVertex b,WorldVertex c,simd_float2 half,
                     NRShot shot,uint instance,NSMutableData *triangles) {
    const float nearZ=shot.projection.z;
    if(a.p.z<nearZ && b.p.z<nearZ && c.p.z<nearZ)return;
    WorldVertex local[4]={a,b,c};int n=3;
    if(a.p.z<nearZ || b.p.z<nearZ || c.p.z<nearZ){
        WorldVertex edges[]={a,b,c,a};n=0;
        for(int i=0;i<3;i++){
            WorldVertex u=edges[i],v=edges[i+1];
            if(u.p.z>=nearZ)local[n++]=u;
            if((u.p.z>=nearZ)!=(v.p.z>=nearZ))
                local[n++]=wrInterpolate(u,v,(nearZ-u.p.z)/(v.p.z-u.p.z));
        }
    }
    for(int i=0;i<n;i++)local[i]=wrProject(local[i],half);
    for(int i=2;i<n;i++){
        simd_float2 u=local[0].p.xy,v=local[i-1].p.xy,w=local[i].p.xy;
        simd_float2 lo=simd_min(u,simd_min(v,w)),hi=simd_max(u,simd_max(v,w));
        if(hi.x<0 || hi.y<0 || lo.x>=2*half.x || lo.y>=2*half.y)continue;
        WorldTriangle face={{local[0],local[i-1],local[i]},lo,hi,instance};
        [triangles appendBytes:&face length:sizeof(face)];
    }
}

static NSData *wrMesh(const NRInstance *obj,uint instance,NRShot shot,simd_float2 half) {
    uint kind=(uint)obj->detail.z;
    simd_float3 r=obj->rotation.xyz;
    simd_float3 c={cosf(r.x),cosf(r.y),cosf(r.z)},s={sinf(r.x),sinf(r.y),sinf(r.z)};
    simd_float3 origin=obj->position.xyz-shot.eye.xyz;
    float rad=simd_reduce_max(obj->size.xyz)*(kind==1?1.f+obj->surface.w:1.42f);
    float depth=simd_dot(origin,shot.forward.xyz);
    if(depth+rad<shot.projection.z)return [NSData data];
    float screen=half.y*shot.projection.y*rad/fmaxf(.05f,depth-rad);
    int w=kind>=2?1:(screen<45?40:screen<160?80:128);
    int h=kind>=2?1:(kind==1 && obj->surface.w<.15f?20:screen<100?24:48);
    WorldVertex row[2][129];
    NSMutableData *triangles=[NSMutableData dataWithCapacity:w*h*2*sizeof(WorldTriangle)];
    for(int y=0;y<=h;y++){
        WorldVertex *curr=row[y&1],*prev=row[!(y&1)];
        float phi=(float)y/h*(float)M_PI*(kind==0?1.f:2.f);
        float sn=sinf(phi),cs=cosf(phi);
        for(int x=0;x<=w;x++){
            WorldVertex p={0};
            p.uv=(simd_float2){(float)x/w,(float)y/h};
            float theta=p.uv.x*(float)(2*M_PI);
            float u=cosf(theta),v=sinf(theta);
            if(kind==0)p.p=p.n=(simd_float3){u*sn,cs,v*sn};
            else if(kind==1){
                p.n=(simd_float3){u*cs,v*cs,sn};
                p.p=(simd_float3){u,v,0}+obj->surface.w*p.n;
            }else{
                p.p=(simd_float3){2*p.uv.x-1,1-2*p.uv.y,0};
                p.n=(simd_float3){0,0,1};
            }
            p.n=simd_normalize(wrRotate(p.n/obj->size.xyz,c,s));
            simd_float3 d=wrRotate(p.p*obj->size.xyz,c,s)+origin;
            p.p=(simd_float3){simd_dot(d,shot.right.xyz)*shot.projection.x,
                           -simd_dot(d,shot.up.xyz)*shot.projection.y,simd_dot(d,shot.forward.xyz)};
            curr[x]=p;
            if(x>0 && y>0){
                wrSubmit(prev[x-1],curr[x-1],prev[x],half,shot,instance,triangles);
                wrSubmit(prev[x],curr[x-1],curr[x],half,shot,instance,triangles);
            }
        }
    }
    return triangles;
}

static inline float wrCross(simd_float2 a,simd_float2 b){return a.x*b.y-a.y*b.x;}
static simd_float2 wrUv(const WorldTriangle *f,simd_float3 w){
    return f->v[0].uv*w.x+f->v[1].uv*w.y+f->v[2].uv*w.z;
}
static inline simd_float3 wrWeights(const WorldTriangle *f,simd_float2 xy) {
    simd_float2 a=f->v[0].p.xy,b=f->v[1].p.xy-a,c=f->v[2].p.xy-a;
    float det=wrCross(b,c),u=wrCross(xy-a,c)/det,v=wrCross(b,xy-a)/det;
    simd_float3 w={1-u-v,u,v};
    simd_float3 z={f->v[0].p.z,f->v[1].p.z,f->v[2].p.z};
    return w/fmaxf(simd_dot(w,z),.00001f);
}

static void wrRaster(const WorldTriangle *f,int top,int bottom,int width,WorldPixel *zbuf,
                     const NRInstance *objects) {
    if(f->lo.y>=bottom || f->hi.y<top)return;
    simd_float2 a=f->v[0].p.xy,b=f->v[1].p.xy-a,c=f->v[2].p.xy-a;
    float det=wrCross(b,c);if(fabsf(det)<1e-6f)return;
    float k=1.f/det;
    int left=(int)fmaxf(0.f,f->lo.x),right=(int)fminf(width-1.f,f->hi.x);
    int low=(int)fmaxf(top,f->lo.y),high=(int)fminf(bottom-1.f,f->hi.y);
    float z=f->v[0].p.z,dz1=f->v[1].p.z-z,dz2=f->v[2].p.z-z;
    BOOL disc=objects[f->instance].detail.z==3.f;
    for(int y=low;y<=high;y++){
        WorldPixel *row=zbuf+(y-top)*width;
        for(int x=left;x<=right;x++){
            simd_float2 p=(simd_float2){x+.5f,y+.5f}-a;
            float u=wrCross(p,c)*k,v=wrCross(b,p)*k;
            if(u<-.000001f || v<-.000001f || u+v>1.000001f)continue;
            float depth=z+u*dz1+v*dz2;
            if(depth<=row[x].depth || depth<.0005f)continue;
            if(disc){
                simd_float2 uv=wrUv(f,(simd_float3){1-u-v,u,v})*(2.f/depth)-1.f;
                if(simd_dot(uv,uv)>1.f)continue;
            }
            row[x]=(WorldPixel){depth,u,v,f};
        }
    }
}

static BOOL wrSoftware(NRGeometry *g,NRShot shot,uint width,uint height,
                       const WorldTexture *inputs,uint8_t *out) {
    NRInstance scratch[NR_GEOMETRY_OBJECTS];
    const NRInstance *obj=sampleSceneGraph(g,&shot,scratch);
    unsigned count=(unsigned)(g->objects.length/sizeof(*obj));
    simd_float2 half={width*.5f,height*.5f};
    shot.sun.xyz=simd_normalize(shot.sun.xyz);
    NSMutableArray<NSData *> *meshes=[NSMutableArray arrayWithCapacity:count];
    unsigned spillSlots=0;
    for(unsigned i=0;i<count;i++) {
        [meshes addObject:wrMesh(obj+i,i,shot,half)];
        if(obj[i].reflection.z>0)spillSlots|=obj[i].reflection.x<.5f ? 1u : 2u;
    }
    SpillProbe taps[2]={0};
    for(unsigned slot=0;slot<2;slot++)if(spillSlots&(1u<<slot))taps[slot]=wrSpill(inputs[slot]);
    const SpillProbe *probes=taps;
    int span=MAX((int)((height+15)/16), 8);
    dispatch_apply((height+span-1)/span, DISPATCH_APPLY_AUTO, ^(size_t strip){
        int top=(int)strip*span,bottom=MIN(top+span,(int)height);
        NSMutableData *buffer=[NSMutableData dataWithLength:sizeof(WorldPixel)*width*(bottom-top)];
        WorldPixel *zbuf=buffer.mutableBytes;
        for(NSData *mesh in meshes){
            const WorldTriangle *faces=mesh.bytes;
            NSUInteger n=mesh.length/sizeof(*faces);
            for(NSUInteger i=0;i<n;i++)wrRaster(faces+i,top,bottom,width,zbuf,obj);
        }
        for(int y=top;y<bottom;y++)for(int x=0;x<(int)width;x++) {
            uint8_t *dest=out+((size_t)y*width+x)*4;
            WorldPixel hit=zbuf[(y-top)*width+x]; const WorldTriangle *f=hit.face;
            if(!f){memset(dest,0,4);continue;}
            simd_float2 xy={x+.5f,y+.5f};
            simd_float2 screen=(xy/half-1.f)/shot.projection.xy;
            simd_float3 view=simd_normalize(-shot.forward.xyz-shot.right.xyz*screen.x+shot.up.xyz*screen.y);
            simd_float3 w=(simd_float3){1-hit.u-hit.v,hit.u,hit.v}/hit.depth;
            simd_float3 n=simd_normalize(f->v[0].n*w.x+f->v[1].n*w.y+f->v[2].n*w.z);
            simd_float2 uv=wrUv(f,w);
            simd_float2 deriv={0};
            const NRInstance *o=obj+f->instance;
            if(o->detail.x>0 || o->detail.y>0){
                simd_float2 x1=wrUv(f,wrWeights(f,xy+(simd_float2){1,0}));
                simd_float2 y1=wrUv(f,wrWeights(f,xy+(simd_float2){0,1}));
                deriv=simd_abs(x1-uv)+simd_abs(y1-uv);
            }
            simd_float3 rgb=wrShade(shot,o,n,view,uv,deriv,inputs,probes);
            simd_float4 rgba=simd_make_float4(simd_clamp(rgb,0.f,1.f),1.f);
            simd_uchar4 v=__builtin_convertvector(rgba*255.f+.5f,simd_uchar4);
            memcpy(dest,&v,4);
        }
    });
    return YES;
}

// The owning draw leases its scratch dictionary through GPU completion.
static id<MTLTexture> wrTexture(id<MTLDevice> device, MTLTextureDescriptor *desc, NSString *key) {
    NSMutableDictionary *scratch=producer_motion_scratch();
    id<MTLTexture> previous=scratch[key];
    if (previous && previous.width==desc.width && previous.height==desc.height &&
        previous.device==device && previous.pixelFormat==desc.pixelFormat &&
        previous.usage==desc.usage && previous.storageMode==desc.storageMode) return previous;
    id<MTLTexture> texture=[device newTextureWithDescriptor:desc];
    if (texture && desc.width*desc.height<=1920u*1080u) scratch[key]=texture;
    return texture;
}

static id<MTLTexture> wrUpload(id<MTLDevice> device,WorldTexture source,NSString *slot) {
    uint32_t clear=0;
    if(!source.rgba)source=(WorldTexture){(const uint8_t *)&clear,1,1};
    MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:source.w height:source.h mipmapped:NO];
    desc.storageMode=MTLStorageModeShared;
    desc.usage=MTLTextureUsageShaderRead;
    id<MTLTexture> texture=wrTexture(device,desc,slot);
    [texture replaceRegion:MTLRegionMake2D(0,0,source.w,source.h) mipmapLevel:0
                  withBytes:source.rgba bytesPerRow:source.w*4];
    return texture;
}

static id<MTLCommandQueue> worldQueue;
static id<MTLSamplerState> worldSampler;
static void wrDevice(void) {
    static dispatch_once_t once;
    dispatch_once(&once,^{
        @try {
            id<MTLDevice> device=MTLCreateSystemDefaultDevice();
            if(!device)return;
            MTLSamplerDescriptor *desc=[MTLSamplerDescriptor new];
            desc.minFilter=desc.magFilter=MTLSamplerMinMagFilterLinear;
            worldSampler=[device newSamplerStateWithDescriptor:desc];
            if(worldSampler)worldQueue=[device newCommandQueue];
        }@catch(NSException *e){NSLog(@"Motion device: %@",e.reason);}
    });
}

// Build just the shared mesh pipeline and grid, with no camera, media or
// render targets. The first real scene will reuse them across worker threads.
void producer_motion_prepare_world(const char *msl) {
    if (!msl) return;
    @autoreleasepool {
        @try {
            wrDevice();
            if (!worldQueue) return;
            NRGraphSpec spec={.geometry="{}",.source=msl,.width=1,.height=1};
            NSError *error=nil;
            (void)prepareGeometry(worldQueue.device,&spec,&error);
        } @catch(NSException *e) {
            NSLog(@"Motion world preparation: %@",e.reason);
        }
    }
}

// Reject only meshes whose entire bounding sphere misses a clip plane.
// Keep partially visible instances, including shots inside a ring.
static BOOL wrVisible(const NRInstance *obj,NRShot shot) {
    simd_float3 delta=obj->position.xyz-shot.eye.xyz;
    float extent=obj->detail.z==0 ? 1.f : obj->detail.z==1 ? 1.f+obj->surface.w : 1.415f;
    float radius=simd_reduce_max(obj->size.xyz)*extent+.002f;
    float z=simd_dot(delta,shot.forward.xyz);
    if (z+radius<shot.projection.z || z-radius>shot.projection.w) return NO;
    float x=shot.projection.x,y=shot.projection.y;
    return fabsf(simd_dot(delta,shot.right.xyz))*x<=z+radius*sqrtf(1.f+x*x) &&
           fabsf(simd_dot(delta,shot.up.xyz))*y<=z+radius*sqrtf(1.f+y*y);
}

// Count only materials visible to this camera when scheduling source uploads.
// The draw loop consumes the exact same mask. This also keeps a portrait-only
// interview panel from forcing an NV12 conversion in the landscape view.
typedef unsigned __int128 WRVisible;
_Static_assert(NR_GEOMETRY_OBJECTS <= 8*sizeof(WRVisible), "World visibility mask too small");
typedef struct { WRVisible visible; unsigned inputs; } WRDrawList;
static WRDrawList wrDrawList(NRGeometry *g,NRShot shot,const NRInstance *obj) {
    WRDrawList list={0};
    for(size_t i=0;i<g->objects.length/sizeof(*obj);++i,++obj) {
        if(!wrVisible(obj,shot)) continue;
        list.visible|=((WRVisible)1)<<i;
        if(obj->reflection.y>0 || obj->reflection.z>0) list.inputs|=obj->reflection.x<.5f ? 1u : 2u;
        if(obj->detail.w>=0) list.inputs|=obj->detail.w<.5f ? 1u : 2u;
    }
    return list;
}

// The geometry pass can feed another GPU pass in the same command buffer.
// Distinct per-orientation scratch also handles one worker alternating views.
static id<MTLTexture> wrEncode(NRGeometry *g,NRShot shot,uint w,uint h,
                              id<MTLCommandBuffer> command,id<MTLTexture> a,id<MTLTexture> b,
                              WRDrawList list,const NRInstance *obj,BOOL readback) {
    id<MTLDevice> device=command.device;
    if(!device || !g->pipeline || !a || !b)return nil;
    MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    desc.usage=MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    desc.storageMode=readback ? MTLStorageModeShared : MTLStorageModePrivate;
    id<MTLTexture> color=wrTexture(device,desc,readback ? @"Producer.Motion.Color" : (h>w ? @"Producer.Motion.World.P" : @"Producer.Motion.World.L"));
    desc.pixelFormat=MTLPixelFormatDepth32Float;
    desc.usage=MTLTextureUsageRenderTarget;
    desc.storageMode=MTLStorageModePrivate;
    // Depth is cleared on load and discarded at the end of this pass. On
    // Apple GPUs it can stay entirely in tile memory even at full resolution.
    if (@available(macOS 11.0,*)) {
        if ([device supportsFamily:MTLGPUFamilyApple1]) desc.storageMode=MTLStorageModeMemoryless;
    }
    NSString *depthSlot=h>w ? @"Producer.Motion.Depth.P" : @"Producer.Motion.Depth.L";
    id<MTLTexture> depth=wrTexture(device,desc,depthSlot);
    if (!depth && desc.storageMode!=MTLStorageModePrivate) {
        desc.storageMode=MTLStorageModePrivate;
        depth=wrTexture(device,desc,depthSlot);
    }
    if(!color || !depth)return nil;
    MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture=color;
    pass.colorAttachments[0].loadAction=MTLLoadActionClear;
    pass.colorAttachments[0].clearColor=MTLClearColorMake(0,0,0,0);
    pass.colorAttachments[0].storeAction=MTLStoreActionStore;
    pass.depthAttachment.texture=depth;
    pass.depthAttachment.clearDepth=1;
    pass.depthAttachment.loadAction=MTLLoadActionClear;
    pass.depthAttachment.storeAction=MTLStoreActionDontCare;
    id<MTLRenderCommandEncoder> enc=[command renderCommandEncoderWithDescriptor:pass];
    if(!enc)return nil;
    [enc setRenderPipelineState:g->pipeline];
    [enc setDepthStencilState:g->depthState];
    [enc setFragmentSamplerState:worldSampler atIndex:0];
    [enc setFragmentTexture:a atIndex:0];
    [enc setFragmentTexture:b atIndex:1];
    [enc setFragmentTexture:b atIndex:2];
    [enc setVertexBuffer:g->grid offset:0 atIndex:0];
    [enc setVertexBytes:&shot length:sizeof(shot) atIndex:1];
    [enc setFragmentBytes:&shot length:sizeof(shot) atIndex:1];
    for(size_t n=0;n<g->objects.length/sizeof(*obj);n++,obj++){
        if(!(list.visible & (((WRVisible)1)<<n)))continue;
        [enc setVertexBytes:obj length:sizeof(*obj) atIndex:2];
        [enc setFragmentBytes:obj length:sizeof(*obj) atIndex:2];
        BOOL flat=obj->detail.z>=2;
        [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:flat?6:g->indexCount
                         indexType:MTLIndexTypeUInt16 indexBuffer:g->indices
                 indexBufferOffset:flat?g->flatIndexOffset:0];
    }
    [enc endEncoding];
    return color;
}

static BOOL wrHardware(NRGeometry *g,NRShot shot,uint w,uint h,
                       const WorldTexture *inputs,uint8_t *out) {
    id<MTLDevice> device=worldQueue.device;
    if(!device || !g->pipeline)return NO;
    NRInstance scratch[NR_GEOMETRY_OBJECTS];
    const NRInstance *obj=sampleSceneGraph(g,&shot,scratch);
    WRDrawList list=wrDrawList(g,shot,obj);
    id<MTLTexture> a=wrUpload(device,(list.inputs&1) ? inputs[0] : (WorldTexture){0},@"Producer.Motion.Input0");
    id<MTLTexture> b=wrUpload(device,(list.inputs&2) ? inputs[1] : (WorldTexture){0},@"Producer.Motion.Input1");
    id<MTLCommandBuffer> command=[worldQueue commandBuffer];
    id<MTLTexture> color=wrEncode(g,shot,w,h,command,a,b,list,obj,YES);
    if(!color)return NO;
    producer_gpu_commit(command, ProducerGPUMotion);
    [command waitUntilCompleted];
    if(command.status!=MTLCommandBufferStatusCompleted)return NO;
    [color getBytes:out bytesPerRow:w*4 fromRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0];
    for(size_t i=0;i<(size_t)w*h*4;i+=4){
        uint8_t r=out[i+2]; out[i+2]=out[i]; out[i]=r;
    }
    return YES;
}

// Resolve silhouette stair steps in premultiplied space. Most of the image,
// including the interview texture, remains an exact copy of the shaded frame.
// Both software and Metal use this same transparent-edge reconstruction.
static void wrSmoothSilhouettes(uint8_t *rgba,uint w,uint h) {
    if(w<3 || h<3 || (uint64_t)w*h>4096*2160)return;
    size_t bytes=(size_t)w*h*4;
    NSData *source=[NSData dataWithBytes:rgba length:bytes];
    dispatch_apply(h-2, DISPATCH_APPLY_AUTO, ^(size_t strip){
        const uint8_t *start=source.bytes;
        for (size_t i=(strip+1)*w+1;i<(strip+2)*w-1;i++){
            const uint8_t *p=start+4*i;
            // Preserve exact flats and axis-aligned edges.
            if ((p[3]==p[-1] && p[3]==p[7]) ||
                (p[3]==p[3-(int)w*4] && p[3]==p[3+w*4])) continue;
            int dx[]={0,-4,4,-(int)w*4,(int)w*4};
            uint total=0;
            simd_float3 sum={0};
            for(int j=0;j<5;j++){
                const uint8_t *k=p+dx[j];
                if(k[3]){
                    uint weight=(j==0?6:1); total+=weight;
                    sum+=(simd_float3){k[0],k[1],k[2]}*(float)weight;
                }
            }
            if(total){
                simd_float4 val=simd_make_float4(sum/total,total*25.5f);
                simd_uchar4 result=__builtin_convertvector(val+.5f,simd_uchar4);
                memcpy(rgba+4*i,&result,4);
            }
        }
    });
}

static NRGeometry *wrScene(const char *msl,const char *scene,uint width,uint height) {
    NRGraphSpec spec={.geometry=scene,.source=msl,.width=width,.height=height};
    wrDevice();
    NSError *error=nil;
    // Geometry and camera keys are immutable. Evaluate the moving camera
    // every frame, but parse the scene only once per continuous shot.
    NSMutableDictionary *scratch=NSThread.currentThread.threadDictionary;
    NSString *sceneSlot=height>width ? @"Producer.Motion.Scene.P" : @"Producer.Motion.Scene.L";
    NSString *geometrySlot=height>width ? @"Producer.Motion.Geometry.P" : @"Producer.Motion.Geometry.L";
    NSData *last=scratch[sceneSlot];
    size_t length=strlen(scene);
    NRGeometry *g=(last && last.length==length && !memcmp(last.bytes,scene,length))
        ? scratch[geometrySlot] : nil;
    if (!g) {
        g=prepareGeometry(worldQueue.device,&spec,&error);
        if(!g && worldQueue)g=prepareGeometry(nil,&spec,&error);
        if (g && length<=1024*1024 && (!worldQueue || g->pipeline)) {
            scratch[sceneSlot]=[NSData dataWithBytes:scene length:length];
            scratch[geometrySlot]=g;
        }
    }
    if(!g||g->keys.length<2*sizeof(NRCameraKey)||!g->objects.length||g->objects.length>NR_GEOMETRY_OBJECTS*sizeof(NRInstance))return nil;
    const NRInstance *objects=g->objects.bytes;
    for(size_t i=0;i<g->objects.length/sizeof(*objects);i++){
        if(objects[i].detail.z>3.f || simd_reduce_min(objects[i].size.xyz)<=0.f)return nil;
    }
    return g;
}

// Convert a borrowed source at its own resolution without an intermediate
// CPU RGBA buffer. Source data is copied before this method returns.
static id<MTLTexture> wrVideo(id<MTLCommandBuffer> cb,id<MTLComputePipelineState> convert,
                              const uint8_t *nv,uint w,uint h,unsigned slot) {
    if(!nv)return wrUpload(cb.device,(WorldTexture){0},@"Producer.Motion.Empty");
    if(!w || !h || (w|h)&1 || w>1920 || h>1920)return nil;
    MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    desc.storageMode=MTLStorageModePrivate;
    desc.usage=MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    id<MTLTexture> texture=wrTexture(cb.device,desc,slot ? @"Producer.Motion.Video1" : @"Producer.Motion.Video0");
    NSString *key=slot ? @"Producer.Motion.NV1" : @"Producer.Motion.NV0";
    NSMutableDictionary *scratch=producer_motion_scratch();
    id<MTLBuffer> buffer=scratch[key];
    NSUInteger length=w*h*3/2;
    if (buffer.device!=cb.device || buffer.length<length) {
        buffer=[cb.device newBufferWithLength:length options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
        if (buffer) scratch[key]=buffer;
    }
    if(!texture || !buffer)return nil;
    memcpy(buffer.contents,nv,length);
    id<MTLComputeCommandEncoder> enc=[cb computeCommandEncoder];
    if(!enc)return nil;
    [enc setComputePipelineState:convert];
    [enc setTexture:texture atIndex:0];
    [enc setBuffer:buffer offset:0 atIndex:0];
    [enc dispatchThreads:MTLSizeMake(w/2,h/2,1) threadsPerThreadgroup:MTLSizeMake(16,8,1)];
    [enc endEncoding];
    return texture;
}

id<MTLTexture> producer_world_encode(id<MTLCommandBuffer> cb, id<MTLComputePipelineState> convert,
    const char *msl,const char *scene,uint w,uint h,float seconds,
    const uint8_t *a,uint aw,uint ah,const uint8_t *b,uint bw,uint bh) {
    NRGeometry *g=wrScene(msl,scene,w,h);
    if(!g || !g->pipeline || g->pipeline.device!=cb.device)return nil;
    NRShot shot=evaluateShot(g,seconds,(float)w/h,YES);
    NRInstance scratch[NR_GEOMETRY_OBJECTS];
    const NRInstance *obj=sampleSceneGraph(g,&shot,scratch);
    WRDrawList list=wrDrawList(g,shot,obj);
    id<MTLTexture> first=wrVideo(cb,convert,(list.inputs&1) ? a : NULL,aw,ah,0);
    id<MTLTexture> second=wrVideo(cb,convert,(list.inputs&2) ? b : NULL,bw,bh,1);
    return wrEncode(g,shot,w,h,cb,first,second,list,obj,NO);
}

int producer_motion_world(const char *msl,const char *scene,uint32_t width,uint32_t height,
                          float seconds,const uint8_t *a,uint32_t aw,uint32_t ah,
                          const uint8_t *b,uint32_t bw,uint32_t bh,uint8_t *out) {
    if(!msl || !scene || !width || !height || width>8192 || height>8192 || !out || !isfinite(seconds)
       || (a && (!aw||!ah||aw>8192||ah>8192)) || (b && (!bw||!bh||bw>8192||bh>8192)))return 0;
    @autoreleasepool {
        @try {
            NRGeometry *g=wrScene(msl,scene,width,height);
            if(!g)return 0;
            WorldTexture sources[2]={{a,aw,ah},{b,bw,bh}};
            NRShot shot=evaluateShot(g,seconds,(float)width/height,YES);
            if(!wrHardware(g,shot,width,height,sources,out) &&
               !wrSoftware(g,shot,width,height,sources,out))return 0;
            wrSmoothSilhouettes(out,width,height);
            return 1;
        } @catch(NSException *e){NSLog(@"Motion world: %@",e.reason);return 0;}
    }
}

// Straight (unassociated) RGBA8 source-over. Keep fully opaque air and video
// fast; only translucent edges require conversion to premultiplied coverage.
int producer_motion_over(uint8_t *dst,const uint8_t *src,uint32_t w,uint32_t h,float opacity) {
    if (!dst || !src || !w || !h || w>8192 || h>8192 || !isfinite(opacity) ||
        opacity<0.f || opacity>1.f) return 0;
    if (opacity==0.f) return 1;
    dispatch_apply(h,DISPATCH_APPLY_AUTO,^(size_t row){
        uint8_t *d=dst+row*w*4;
        const uint8_t *s=src+row*w*4;
        uint x=0;
        if (opacity==1.f) {
            // Test four alpha values per vector on stretches of opaque material.
            for(;x+4<=w;){
                simd_uint4 v;
                memcpy(&v,s+4*x,16);
                simd_uint4 a=v>>24;
                if(simd_reduce_max(a)==0){x+=4;continue;}
                if(simd_reduce_min(a)==255){memcpy(d+4*x,&v,16);x+=4;continue;}
                if(s[4*x+3]!=0 && s[4*x+3]!=255)break;
                if(s[4*x+3])memcpy(d+4*x,s+4*x,4);
                x++;
            }
        }
        d+=x*4;s+=x*4;
        for(;x<w;x++,d+=4,s+=4){
            if (!s[3])continue;
            if (s[3]==255 && opacity==1.f){memcpy(d,s,4);continue;}
            float fg=s[3]*opacity;
            float bg=d[3]*(1.f-fg*(1.f/255.f));
            float alpha=fg+bg;
            if(alpha<.5f){memset(d,0,4);continue;}
            float inv=1.f/alpha;
            for(int i=0;i<3;i++) d[i]=(uint8_t)((fg*s[i]+bg*d[i])*inv+.5f);
            d[3]=(uint8_t)(alpha+.5f);
        }
    });
    return 1;
}
