// A prepared scene is immutable. Renderers share the scene's grid and pipeline;
// each output owns its depth attachment through NRRoom, just like graph scratch.
#import <simd/simd.h>
typedef struct {
    simd_float4 eye,right,up,forward,projection,sun,sunlight,ambient;
    simd_float4 shadowU,shadowV,shadowZ,lampUV,actorU,actorV,actorZ,mirror;
} NRShot;
typedef struct { simd_float4 position,size,rotation,color,surface,detail,reflection; } NRInstance;
typedef struct { simd_float3 eye,target; float seconds,fov; } NRCameraKey;

@class NRMeshStream;
@interface NRGeometry : NSObject {
@public
    NSData *objects,*keys,*plan;
    NSMutableData *dynamics;
    NSDictionary<NSNumber *, id<MTLBuffer>> *imported;
    id<MTLRenderPipelineState> pipeline,shadowPipeline,mirrorPipeline;
    unsigned mirrorSlot;
    float mirrorLocal;
    id<MTLDepthStencilState> depthState;
    id<MTLBuffer> grid, indices;
    NSUInteger indexCount, flatIndexOffset;
    id<MTLTexture> environment,shadow,lamps;
    __uint128_t dynamicCasters;
    float farClip;
    float radii[NR_GEOMETRY_OBJECTS],detailDiameter[NR_GEOMETRY_OBJECTS];
    id<MTLBuffer> coarse[NR_GEOMETRY_OBJECTS];
    NSData *pages[NR_GEOMETRY_OBJECTS];
    NRMeshStream *streams[NR_GEOMETRY_OBJECTS];
    NRShot light;
}
@end
@implementation NRGeometry
@end

static simd_float3 vector3(NSArray *a) {
    return (simd_float3){[a[0] floatValue],[a[1] floatValue],[a[2] floatValue]};
}
static simd_float4 xyz4(simd_float3 v) { return (simd_float4){v.x,v.y,v.z,0}; }

#include "scene_graph.inc"
#include "mesh_visibility.inc"
#include "stream_archive.inc"

static BOOL prepareMeshPipeline(NRGeometry *geometry,id<MTLDevice> device,
                                const NRGraphSpec *spec,BOOL surfaces,BOOL discs,NSError **error) {
    // Compile the extra bindings and shading work only for opted-in clips.
    // Ordinary meshes and Summit share the original variant.
    static NSMutableDictionary *resources;
    static dispatch_once_t once;
    dispatch_once(&once,^{ resources=[NSMutableDictionary new]; });
    // The offline renderer also uses these immutable camera keys and material
    // values for software draws on machines without a Metal device.
    if(device) @synchronized(resources) {
        NSArray *key=@[@(device.registryID),@(surfaces),@(discs),@(geometry->mirrorSlot!=0)];
        NRGeometry *shared=resources[key];
        if(!shared){
            shared=[NRGeometry new];
            MTLCompileOptions *options=[MTLCompileOptions new];
            // Discard prevents hidden surface removal on tile GPUs. Compile the
            // cutout variant only for scenes with a procedural round panel.
            NSMutableDictionary *macros=[NSMutableDictionary new];
            if(surfaces)macros[@"NR_SURFACES"]=@1;
            if(!discs)macros[@"NR_OPAQUE"]=@1;
            options.preprocessorMacros=macros;
            id<MTLLibrary> lib=[device newLibraryWithSource:[NSString stringWithUTF8String:spec->source] options:options error:error];
            if(!lib)return NO;
            MTLRenderPipelineDescriptor *desc=[MTLRenderPipelineDescriptor new];
            desc.vertexFunction=[lib newFunctionWithName:@"mesh_vertex"];
            desc.fragmentFunction=[lib newFunctionWithName:@"mesh_surface"];
            desc.colorAttachments[0].pixelFormat=MTLPixelFormatBGRA8Unorm;
            desc.depthAttachmentPixelFormat=MTLPixelFormatDepth32Float;
            shared->pipeline=[device newRenderPipelineStateWithDescriptor:desc error:error];
            if(!shared->pipeline)return NO;
            if(geometry->mirrorSlot){
                desc.fragmentFunction=[lib newFunctionWithName:@"mesh_mirror"];
                shared->mirrorPipeline=[device newRenderPipelineStateWithDescriptor:desc error:error];
                if(!shared->mirrorPipeline)return NO;
            }
            if(surfaces){
                desc.vertexFunction=[lib newFunctionWithName:@"shadow_vertex"];
                desc.fragmentFunction=nil;
                desc.colorAttachments[0].pixelFormat=MTLPixelFormatInvalid;
                desc.depthAttachmentPixelFormat=MTLPixelFormatDepth16Unorm;
                shared->shadowPipeline=[device newRenderPipelineStateWithDescriptor:desc error:error];
                if(!shared->shadowPipeline)return NO;
            }
            MTLDepthStencilDescriptor *ds=[MTLDepthStencilDescriptor new];
            ds.depthCompareFunction=MTLCompareFunctionLess;ds.depthWriteEnabled=YES;
            shared->depthState=[device newDepthStencilStateWithDescriptor:ds];
            enum { W=128,H=48 };
            NSMutableData *vertices=[NSMutableData dataWithLength:(W+1)*(H+1)*sizeof(simd_float2)];
            NSMutableData *triangles=[NSMutableData dataWithLength:(W*H*6+6)*sizeof(uint16_t)];
            simd_float2 *v=vertices.mutableBytes; uint16_t *ix=triangles.mutableBytes;
            for(int y=0;y<=H;y++)for(int x=0;x<=W;x++)
                *v++=(simd_float2){(float)x/W,(float)y/H};
            for(int y=0;y<H;y++)for(int x=0;x<W;x++){
                uint16_t a=y*(W+1)+x,b=a+W+1;
                *ix++=a;*ix++=b;*ix++=a+1;*ix++=a+1;*ix++=b;*ix++=b+1;
            }
            uint16_t corners[]={0,H*(W+1),W,W,H*(W+1),H*(W+1)+W};
            memcpy(ix,corners,sizeof(corners));
            shared->indexCount=W*H*6;
            shared->flatIndexOffset=shared->indexCount*sizeof(uint16_t);
            shared->grid=[device newBufferWithBytes:vertices.bytes length:vertices.length options:MTLResourceStorageModeShared];
            shared->indices=[device newBufferWithBytes:triangles.bytes length:triangles.length options:MTLResourceStorageModeShared];
            if(!shared->grid||!shared->indices||!shared->depthState||!shared->pipeline)return NO;
            resources[key]=shared;
        }
        geometry->shadowPipeline=shared->shadowPipeline;
        geometry->mirrorPipeline=shared->mirrorPipeline;
        geometry->pipeline=shared->pipeline;geometry->depthState=shared->depthState;
        geometry->grid=shared->grid;geometry->indices=shared->indices;
        geometry->indexCount=shared->indexCount;geometry->flatIndexOffset=shared->flatIndexOffset;
    }
    return YES;
}

// One 2D irradiance field for many small fixtures. Store weighted height in
// alpha so street lights cannot illuminate the sides of towers all the way up.
typedef struct { simd_float3 center,rgb; float radius; unsigned points; } NRLamp;

static BOOL bakeLamps(NRGeometry *g,id<MTLDevice> device,const NRLamp *lamps,unsigned count) {
    if(!count)return YES;
    enum { W=512 };
    simd_float2 lo=lamps[0].center.xz,hi=lo;
    for(unsigned i=0;i<count;i++){
        lo=simd_min(lo,lamps[i].center.xz-lamps[i].radius);
        hi=simd_max(hi,lamps[i].center.xz+lamps[i].radius);
    }
    simd_float2 scale=1.f/(hi-lo),offset=-lo*scale;
    g->light.lampUV=simd_make_float4(scale,offset);
    simd_half4 *texels=calloc(W*W,sizeof(*texels));
    if(!texels)return NO;
    for(unsigned i=0;i<count;i++){
        const NRLamp *l=&lamps[i];
        simd_float2 center=(l->center.xz*scale+offset)*W-.5f;
        simd_float2 radius=l->radius*scale*W;
        simd_float4 color=simd_make_float4(l->rgb,l->center.y*simd_reduce_add(l->rgb));
        for(int y=MAX(0,(int)(center.y-radius.y));y<=MIN(W-1,center.y+radius.y);y++)
        for(int x=MAX(0,(int)(center.x-radius.x));x<=MIN(W-1,center.x+radius.x);x++){
            simd_float2 d=((simd_float2){x,y}-center)/radius;
            float r2=simd_dot(d,d);
            if(r2>=1.f)continue;
            float falloff=(1.f-r2)*(1.f-r2)/(1.f+6.f*r2);
            simd_float4 v=__builtin_convertvector(texels[y*W+x],simd_float4)+color*falloff;
            texels[y*W+x]=__builtin_convertvector(v,simd_half4);
        }
    }
    MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float width:W height:W mipmapped:NO];
    d.storageMode=MTLStorageModeShared;d.usage=MTLTextureUsageShaderRead;
    g->lamps=[device newTextureWithDescriptor:d];
    [g->lamps replaceRegion:MTLRegionMake2D(0,0,W,W) mipmapLevel:0 withBytes:texels bytesPerRow:W*sizeof(*texels)];
    free(texels);
    return g->lamps!=nil;
}

// Project the complete static set from the key light at preparation time.
// No camera dependency, frame history, per-frame shadow draws or GPU readback.
static BOOL prepareLighting(NRGeometry *g,id<MTLDevice> device,NSError **error){
    const NRInstance *objects=g->objects.bytes;
    const SGPlan *plan=g->plan.bytes;
    __uint128_t moving=g->dynamics ? ((const RBPlan *)g->dynamics.bytes)->moving : 0,casters=0;
    if(plan)for(unsigned i=0;i<plan->drivers;i++){
        const SGDriver *driver=&plan->driver[i];
        if(driver->field<=8)moving|=((__uint128_t)1)<<driver->object;
    }
    simd_float3 z=-simd_normalize(g->light.sun.xyz);
    simd_float3 up=fabsf(z.y)>.99f?(simd_float3){0,0,1}:(simd_float3){0,1,0};
    simd_float3 x=simd_normalize(simd_cross(up,z)),y=simd_cross(z,x);
    simd_float3 lo={INFINITY,INFINITY,INFINITY},hi=-lo;
    enum { maxLamps=512 };
    NRLamp lamps[maxLamps];
    unsigned lampCount=0;
    for(NSUInteger i=0;i<g->objects.length/sizeof(*objects);i++){
        const NRInstance *o=objects+i;
        if(o->detail.z!=5 || g->streams[i])continue;
        const uint32_t *header=g->imported[@(i)].contents;
        if(header[2]>1 || (moving&(((__uint128_t)1)<<i))){
            g->dynamicCasters|=((__uint128_t)1)<<i;
            continue;
        }
        casters|=((__uint128_t)1)<<i;
        const uint8_t *rgb=(const uint8_t *)(header+4+header[1]);
        const int16_t *v=(const int16_t *)(rgb+4*header[0]);
        simd_quatf rx=simd_quaternion(o->rotation.x,(simd_float3){1,0,0});
        simd_quatf ry=simd_quaternion(o->rotation.y,(simd_float3){0,1,0});
        simd_quatf rz=simd_quaternion(o->rotation.z,(simd_float3){0,0,1});
        simd_float3x3 rotation=simd_matrix3x3(simd_mul(rz,simd_mul(ry,rx)));
        NRLamp *lamp=NULL;
        for(unsigned j=0;j<header[0];j++,v+=8,rgb+=4){
            simd_float3 p={v[0],v[1],v[2]};
            p=simd_mul(rotation,p*(o->size.xyz/8192.f))+o->position.xyz;
            simd_float3 q={simd_dot(x,p),simd_dot(y,p),simd_dot(z,p)};
            lo=simd_min(lo,q);hi=simd_max(hi,q);
            if(v[3]!=9)continue;
            float energy=o->surface.z+fmaxf(v[7],0)*(2.f/32767.f);
            if(energy<=0.f)continue;
            // Merge the adjacent vertices of a box, lens or luminous quad.
            if(!lamp || simd_length_squared(p-lamp->center)>4.f){
                if(lampCount>=maxLamps)continue;
                lamp=&lamps[lampCount++];
                *lamp=(NRLamp){.radius=o->detail.x>0?fmaxf(1.f,fminf(64.f,o->detail.x)):13.f};
            }
            simd_float3 tint={rgb[0],rgb[1],rgb[2]};
            tint=tint*tint*o->color.xyz*(energy/(255.f*255.f));
            lamp->points++;
            lamp->center+=(p-lamp->center)/lamp->points;
            lamp->rgb+=(tint-lamp->rgb)/lamp->points;
        }
    }
    if(!bakeLamps(g,device,lamps,lampCount))return NO;
    if(casters){
        lo-=1.f;hi+=1.f;
        g->light.shadowU=simd_make_float4(x,-lo.x)/(hi.x-lo.x);
        g->light.shadowV=simd_make_float4(y,-lo.y)/(hi.y-lo.y);
        g->light.shadowZ=simd_make_float4(z,-lo.z)/(hi.z-lo.z);
    }
    NSUInteger size=casters?2048:1;
    MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatDepth16Unorm width:size height:size mipmapped:NO];
    d.storageMode=MTLStorageModePrivate;d.usage=MTLTextureUsageShaderRead|MTLTextureUsageRenderTarget;
    g->shadow=[device newTextureWithDescriptor:d];
    if(!g->shadow)return NO;
    MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
    pass.depthAttachment.texture=g->shadow;
    pass.depthAttachment.clearDepth=1.;
    pass.depthAttachment.loadAction=MTLLoadActionClear;
    pass.depthAttachment.storeAction=MTLStoreActionStore;
    id<MTLCommandQueue> queue=[device newCommandQueue];
    id<MTLCommandBuffer> cmd=[queue commandBuffer];
    id<MTLRenderCommandEncoder> enc=[cmd renderCommandEncoderWithDescriptor:pass];
    if(!enc)return NO;
    [enc setRenderPipelineState:g->shadowPipeline];
    [enc setDepthStencilState:g->depthState];
    [enc setDepthBias:2.f slopeScale:1.6f clamp:.005f];
    [enc setVertexBytes:&g->light length:sizeof(NRShot) atIndex:1];
    for(unsigned i=0;i<NR_GEOMETRY_OBJECTS;i++)if(casters&(((__uint128_t)1)<<i)){
        id<MTLBuffer> clip=g->imported[@(i)];
        [enc setVertexBuffer:clip offset:0 atIndex:0];
        [enc setVertexBytes:objects+i length:sizeof(NRInstance) atIndex:2];
        [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:((const uint32_t*)clip.contents)[1]
                         indexType:MTLIndexTypeUInt32 indexBuffer:clip indexBufferOffset:16];
    }
    [enc endEncoding];[cmd commit];[cmd waitUntilCompleted];
    if(cmd.status!=MTLCommandBufferStatusCompleted){if(error)*error=cmd.error;return NO;}
    return YES;
}

#include "actor_shadows.inc"
#include "mirror.inc"

static NRGeometry *prepareGeometryWithClips(id<MTLDevice> device,const NRGraphSpec *spec,NSError **error,
                                             NSMutableDictionary *uploads) {
    NSData *data=[NSData dataWithBytes:spec->geometry length:strlen(spec->geometry)];
    NSDictionary *scene=[NSJSONSerialization JSONObjectWithData:data options:0 error:error];
    if(!scene)return nil;
    NRGeometry *geometry=[NRGeometry new];
    if(scene[@"dynamics"] && scene[@"dynamics"]!=NSNull.null){
        geometry->dynamics=prepareDynamics(scene);
        if(!geometry->dynamics)return nil;
    }
    if(scene[@"graph"] && scene[@"graph"]!=NSNull.null){
        geometry->plan=prepareSceneGraph(scene);
        if(!geometry->plan)return nil;
    }
    BOOL surfaces=NO,discs=NO;
    NSMutableData *objects=[NSMutableData data];
    NSMutableDictionary *buffers=[NSMutableDictionary new];
    NSArray *meshes=@[@"sphere",@"torus",@"panel",@"disc",@"glb",@"vertexClip"];
    for(NSDictionary *o in scene[@"objects"]) {
        NRInstance obj={0};
        obj.position=xyz4(vector3(o[@"position"]));obj.size=xyz4(vector3(o[@"scale"]));
        obj.rotation=xyz4(vector3(o[@"rotation"])*(float)(M_PI/180));
        obj.rotation.w=[scene[@"cinematic"] boolValue]?1.f:0.f;
        obj.color=xyz4(vector3(o[@"color"]));
        if([o[@"textureAspect"] isKindOfClass:NSNumber.class])obj.color.w=[o[@"textureAspect"] floatValue];
        obj.surface=(simd_float4){[o[@"roughness"] floatValue],[o[@"metallic"] floatValue],[o[@"emission"] floatValue],[o[@"tube"] floatValue]};
        NSArray *engrave=o[@"engraving"]; NSNumber *slot=o[@"input"];
        obj.detail=(simd_float4){[engrave[0] floatValue],[engrave[1] floatValue],(float)[meshes indexOfObject:o[@"mesh"]],[slot isKindOfClass:NSNumber.class]?slot.floatValue:-1};
        NSDictionary *reflection=o[@"reflection"];
        if([reflection isKindOfClass:NSDictionary.class]){
            obj.reflection.x=[reflection[@"input"] floatValue];
            obj.reflection.y=[reflection[@"strength"] floatValue];
            obj.reflection.z=[reflection[@"spill"] floatValue];
        }
        discs|=[o[@"mesh"] isEqual:@"disc"];
        BOOL clip=[o[@"mesh"] isEqual:@"vertexClip"];
        if(clip && [o[@"streamFd"] isKindOfClass:NSNumber.class]){
            NSUInteger idx=objects.length/sizeof(obj);
            if(idx>=NR_GEOMETRY_OBJECTS || simd_any(obj.rotation.xyz!=0))return nil;
            NSString *directory=o[@"directory"];
            if(![directory isKindOfClass:NSString.class])return nil;
            NSString *key=[@"PWS1/" stringByAppendingString:directory];
            NRMeshStream *stream=uploads[key];
            if(!stream){
                stream=openDistrict([o[@"streamFd"] intValue],directory);
                if(!stream)return nil;
                uploads[key]=stream;
            }
            geometry->streams[idx]=stream;
            surfaces=YES;
            [objects appendBytes:&obj length:sizeof(obj)];
            continue;
        }
        if(clip)obj.position.w=[o[@"phase"] floatValue];
        NSNumber *sharedBuffer=o[@"sharedBuffer"];
        if(clip && sharedBuffer){
            id<MTLBuffer> buffer=buffers[sharedBuffer];
            if(!buffer)return nil;
            buffers[@(objects.length/sizeof(obj))]=buffer;
        } else if(clip && o[@"clipSlot"]){
            NSUInteger slot=[o[@"clipSlot"] unsignedIntegerValue];
            if(!uploads || !spec->clips || slot>=spec->clipCount)return nil;
            NRClipBytes bytes=spec->clips[slot];
            if(!bytes.bytes || bytes.length<16 || bytes.length>NR_GEOMETRY_CLIP_BYTES)return nil;
            NSValue *key=[NSValue valueWithPointer:bytes.bytes];
            id<MTLBuffer> buffer=uploads[key];
            if(!buffer){
                buffer=[device newBufferWithBytes:bytes.bytes length:bytes.length options:MTLResourceStorageModeShared];
                if(!buffer)return nil;
                uploads[key]=buffer;
            }
            buffers[@(objects.length/sizeof(obj))]=buffer;
        } else if (clip || [o[@"mesh"] isEqual:@"glb"]) {
            NSData *bytes=[[NSData alloc] initWithBase64EncodedString:o[@"vertices"] options:0];
            if(!bytes.length || (clip ? bytes.length<16 : bytes.length%64!=0)) return nil;
            id<MTLBuffer> buffer=[device newBufferWithBytes:bytes.bytes length:bytes.length options:MTLResourceStorageModeShared];
            if(!buffer)return nil;
            buffers[@(objects.length/sizeof(obj))]=buffer;
        }
        // Conservative radius in mesh space across every pose. Rotations
        // preserve the sphere and animated scaling is applied at draw time.
        NSUInteger meshSlot=objects.length/sizeof(obj);
        if(meshSlot>=NR_GEOMETRY_OBJECTS)return nil;
        if(clip){
            id<MTLBuffer> clipBuffer = buffers[@(meshSlot)];
            const uint32_t *header=clipBuffer.contents;
            NSUInteger count=header[0], frames=header[2], elements=header[1];
            if(!count||count>65535||!frames||frames>600||elements>300000||
               16+elements*4+count*(4+frames*16)!=clipBuffer.length)return nil;
            if(elements%3)return nil;
            for(NSUInteger j=0;j<elements;j++)if(header[4+j]>=count)return nil;
            const int16_t *poses=(const int16_t *)(header+4+elements+count);
            float r2=0;
            for(NSUInteger v=0;v<count*frames;v++,poses+=8) {
                simd_float3 p={(float)poses[0],(float)poses[1],(float)poses[2]};
                r2=fmaxf(r2,simd_dot(p,p));
                surfaces |= poses[3]>=1 && poses[3]<=13;
                if(poses[3]==10 && poses[5]>0 && frames==1 &&
                   (!geometry->mirrorSlot || geometry->mirrorSlot==meshSlot+1)){
                    float y=p.y/8192.f;
                    if(!geometry->mirrorSlot || y>geometry->mirrorLocal)geometry->mirrorLocal=y;
                    geometry->mirrorSlot=(unsigned)meshSlot+1;
                }
            }
            if(sharedBuffer){
                geometry->coarse[meshSlot]=geometry->coarse[sharedBuffer.unsignedIntegerValue];
                geometry->detailDiameter[meshSlot]=geometry->detailDiameter[sharedBuffer.unsignedIntegerValue];
            }else if(device)geometry->coarse[meshSlot]=meshCoarse(device,clipBuffer,&geometry->detailDiameter[meshSlot]);
            geometry->pages[meshSlot]=sharedBuffer ? geometry->pages[sharedBuffer.unsignedIntegerValue] : meshPages(clipBuffer);
            geometry->radii[meshSlot]=sqrtf(r2)/8192.f+.001f;
        }
        [objects appendBytes:&obj length:sizeof(obj)];
    }
    if(!prepareMeshPipeline(geometry,device,spec,surfaces,discs,error))return nil;
    geometry->objects=objects; geometry->imported=buffers;
    geometry->light.sun=xyz4(vector3(scene[@"lightDirection"]));
    geometry->light.sunlight=xyz4(vector3(scene[@"lightColor"]));
    geometry->light.sun.w=[scene[@"haze"] floatValue];
    geometry->farClip=[scene[@"farClip"] floatValue];
    geometry->light.ambient=xyz4(vector3(scene[@"ambient"]));
    if(surfaces && !prepareLighting(geometry,device,error))return nil;
    if(device)prepareMeshStreams(geometry,buffers,uploads);
    NSDictionary *probe=scene[@"probe"];
    if(probe){
        NSUInteger w=[probe[@"width"] unsignedIntegerValue],h=[probe[@"height"] unsignedIntegerValue];
        NSData *bytes=[[NSData alloc]initWithBase64EncodedString:probe[@"pixels"] options:0];
        if(!w||!h||w>1024||h>512||bytes.length!=w*h*4)return nil;
        MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm_sRGB width:w height:h mipmapped:YES];
        desc.storageMode=MTLStorageModeShared;desc.usage=MTLTextureUsageShaderRead;
        geometry->environment=[device newTextureWithDescriptor:desc];
        if(!geometry->environment)return nil;
        [geometry->environment replaceRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0 withBytes:bytes.bytes bytesPerRow:w*4];
        id<MTLCommandQueue> queue=[device newCommandQueue];
        id<MTLCommandBuffer> cmd=[queue commandBuffer];
        id<MTLBlitCommandEncoder> blit=[cmd blitCommandEncoder];
        [blit generateMipmapsForTexture:geometry->environment];[blit endEncoding];[cmd commit];[cmd waitUntilCompleted];
        if(!cmd || cmd.status!=MTLCommandBufferStatusCompleted)return nil;
        geometry->light.ambient.w=1;
    }
    NSArray *path=scene[@"portraitCamera"];
    if(spec->width>=spec->height || ![path isKindOfClass:NSArray.class])path=scene[@"camera"];
    NSMutableData *keys=[NSMutableData data];
    for(NSDictionary *k in path){
        NRCameraKey key={vector3(k[@"eye"]),vector3(k[@"target"]),[k[@"seconds"] floatValue],[k[@"fov"] floatValue]};
        [keys appendBytes:&key length:sizeof(key)];
    }
    geometry->keys=keys;
    return geometry;
}

// The geometry pipeline and WGSL rays must agree on the camera basis, including
// the fallback axis near a vertical view. Compute it once per graph on the CPU.
typedef struct { simd_float4 right,up,forward; } NRCameraBasis;
static inline NRCameraBasis cameraBasis(simd_float3 eye,simd_float3 aim,float fov) {
    if(fov<=0.f)return (NRCameraBasis){{1,0,0,.363970234f},{0,1,0,0},{0,0,-1,0}};
    simd_float3 delta=aim-eye;
    simd_float3 forward=simd_length_squared(delta)>1e-8f?simd_normalize(delta):(simd_float3){0,0,-1};
    simd_float3 up=fabsf(forward.y)>.999f?(simd_float3){0,0,1}:(simd_float3){0,1,0};
    simd_float3 right=simd_normalize(simd_cross(forward,up));
    NRCameraBasis basis={xyz4(right),xyz4(simd_cross(right,forward)),xyz4(forward)};
    basis.right.w=tanf(fov*(float)(M_PI/360));
    return basis;
}

static inline NRCameraBasis graphCameraBasis(const NRDraw *draw) {
    const float *eye=draw->color,*aim=draw->color_to;
    return cameraBasis((simd_float3){eye[0],eye[1],eye[2]},(simd_float3){aim[0],aim[1],aim[2]},eye[3]);
}

static NRShot cameraShot(NRGeometry *geometry,float seconds,float aspect,simd_float3 eye,NRCameraBasis basis) {
    NRShot shot=geometry->light;
    shot.eye=xyz4(eye);shot.eye.w=seconds;
    shot.forward=basis.forward;shot.right=xyz4(basis.right.xyz);shot.up=basis.up;
    float focal=1/basis.right.w;
    shot.projection=(simd_float4){focal/aspect,focal,.04f,geometry->farClip>0 ? geometry->farClip : 2000.f};
    return shot;
}

static NRShot evaluateShot(NRGeometry *geometry,float seconds,float aspect,BOOL layoutClock) {
    const NRCameraKey *keys=geometry->keys.bytes;
    size_t count=geometry->keys.length/sizeof(*keys);
    // Layout progress has a closed endpoint. A completed camera move holds its last pose.
    float end=keys[count-1].seconds;
    float t=layoutClock ? fminf(fmaxf(seconds,0),end) : fmodf(fmaxf(seconds,0),end);
    size_t i=1;
    while(i<count-1 && t>keys[i].seconds)i++;
    NRCameraKey a=keys[i-1],b=keys[i];
    float u=(t-a.seconds)/(b.seconds-a.seconds);
    // Cubic Hermite motion with tangents in units per second.
    NRCameraKey prev=keys[i>1?i-2:0],next=keys[MIN(count-1,i+1)];
    float dt=b.seconds-a.seconds;
    float h1=u*(1-u)*(1-u)*dt/(b.seconds-prev.seconds);
    float h2=u*u*(u-1)*dt/(next.seconds-a.seconds);
    float f=u*u*(3-2*u);
    simd_float3 eye=a.eye+(b.eye-a.eye)*f+h1*(b.eye-prev.eye)+h2*(next.eye-a.eye);
    simd_float3 aim=a.target+(b.target-a.target)*f+h1*(b.target-prev.target)+h2*(next.target-a.target);
    return cameraShot(geometry,seconds,aspect,eye,cameraBasis(eye,aim,a.fov+(b.fov-a.fov)*f));
}

// Only the camera follows a layout clock or an operator override. Scene
// animation, vertex clips and lighting always advance on the graph's own time.
static inline NRShot graphShot(NRGeometry *geometry,float aspect,const NRDraw *draw,NRCameraBasis basis) {
    const float *eye=draw->color;
    if(eye[3]>0.f) {
        return cameraShot(geometry,draw->accent[2],aspect,(simd_float3){eye[0],eye[1],eye[2]},basis);
    }
    BOOL layout=draw->accent[0]==2.f;
    NRShot shot=evaluateShot(geometry,layout?draw->accent[3]:draw->accent[2],aspect,layout);
    shot.eye.w=draw->accent[2];
    return shot;
}

// Clip whole batches before issuing Metal draws. A different view can
// retain the same tile even when this camera sees nothing of it.
static inline BOOL graphMeshVisible(NRShot shot, const NRInstance *obj, float radius) {
    if(radius<=0.f)return YES;
    float r=radius*simd_reduce_max(obj->size.xyz);
    simd_float3 delta=obj->position.xyz-shot.eye.xyz;
    float z=simd_dot(delta,shot.forward.xyz);
    if(z+r<shot.projection.z || z-r>shot.projection.w)return NO;
    float x=shot.projection.x,y=shot.projection.y;
    return fabsf(simd_dot(delta,shot.right.xyz))*x<=z+r*sqrtf(1.f+x*x) &&
        fabsf(simd_dot(delta,shot.up.xyz))*y<=z+r*sqrtf(1.f+y*y);
}

static NRGeometry *prepareGeometry(id<MTLDevice> device,const NRGraphSpec *spec,NSError **error) {
    return prepareGeometryWithClips(device,spec,error,nil);
}
