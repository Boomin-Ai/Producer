// Producer Motion compute scenes. An immutable atlas is built once per device.
// Each draw owns a cleared deposition buffer, and resolves straight RGBA into
// the caller's command buffer. There is no previous frame to replay on seek.
#if defined(PRODUCER_COMPUTE_EFFECTS) || __has_include("producer_effect_code.h")
#include "producer_effect_code.h"
#else
// Standalone CPU/vector unit tests compile without the Cargo build script.
static const char producerWheelMSL[] = "";
#endif

typedef struct {
    float time, width, height, radius;
    float tube, speed, red, green;
    float blue, intensity, particles, spray;
    float shore, sand, waves, wake;
    float reflection, sky, fog, exposure;
    float yaw, elevation, distance, zoom;
    float panX, panY, sway, glow;
    float path, roll, grain, quality, travel;
    float flight, lateral, lift, forward, turn, tilt, lens;
    float weather, machine, stage, altitude, scale, tide;
} MCContact;
_Static_assert(sizeof(MCContact)==184,"Motion contact uniforms");

static inline unsigned mcControl(const MCLayer *p) {
    return p->kind==31 && p->bounds.x>=4.f ? (unsigned)p->bounds.x : 0;
}
static BOOL mcHasEffect(MCFrame f,const MCLayer *p) {
    for (uint i=0;i<f.count;i++) if (mcControl(p+i)) return YES;
    return NO;
}

// Graph-local ordered compute passes. Array inputs are immutable and copied
// during encoding. The scratch slot belongs to the calling mixer's ticket.
typedef struct {
    __unsafe_unretained id<MTLComputePipelineState> kernel;
    MTLSize grid;
    MTLSize group;
    __unsafe_unretained id<MTLTexture> image;
    __unsafe_unretained id<MTLTexture> lookup;
} MCDispatch;
static BOOL mcDispatch(id<MTLCommandBuffer> cb, MCDispatch pass,
                       id<MTLBuffer> field, const void *params, NSUInteger length) {
    if (!pass.kernel || pass.kernel.device!=cb.device) return NO;
    id<MTLComputeCommandEncoder> enc=[cb computeCommandEncoder];
    if (!enc) return NO;
    enc.label=pass.kernel.label;
    [enc setComputePipelineState:pass.kernel];
    if (pass.image) [enc setTexture:pass.image atIndex:0];
    if (pass.lookup) [enc setTexture:pass.lookup atIndex:1];
    if (field) [enc setBuffer:field offset:0 atIndex:1];
    if (params) [enc setBytes:params length:length atIndex:2];
    [enc dispatchThreads:pass.grid threadsPerThreadgroup:pass.group];
    [enc endEncoding];
    return YES;
}

static id<MTLTexture> mcImage(id<MTLDevice> dev,MTLPixelFormat fmt,uint w,uint h,NSString *key) {
    NSMutableDictionary *scratch=key ? producer_motion_scratch() : nil;
    id<MTLTexture> image=key ? scratch[key] : nil;
    if (image && image.device==dev && image.width==w && image.height==h &&
        image.pixelFormat==fmt) return image;
    MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:fmt
        width:w height:h mipmapped:NO];
    d.storageMode=MTLStorageModePrivate;
    d.usage=MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite;
    image=[dev newTextureWithDescriptor:d];
    if (key && image) scratch[key]=image;
    return image;
}

static id<MTLComputePipelineState> mcDeposit,mcShade,mcCoast,mcEvolve,mcResolve;
static id<MTLTexture> mcAtmosphere;
static BOOL mcPrepareContact(void) {
    static dispatch_once_t once;
    dispatch_once(&once,^{
        if (!library || !producerWheelMSL[0]) return;
        NSError *error=nil;
        id<MTLLibrary> lib=[library.device newLibraryWithSource:
            [NSString stringWithUTF8String:producerWheelMSL] options:nil error:&error];
        if (!lib) { NSLog(@"Contact shader: %@",error.localizedDescription); return; }
        mcDeposit=mcKernel(lib,@"particles");
        mcShade=mcKernel(lib,@"draw");
        mcCoast=mcKernel(lib,@"coastalLight");
        mcEvolve=mcKernel(lib,@"evolutionDraw");
        mcResolve=mcKernel(library,@"motion_compute_composite");
        id<MTLComputePipelineState> bake=mcKernel(lib,@"atlas");
        if (!mcDeposit || !mcShade || !bake || !mcResolve) return;
        id<MTLTexture> atlas=mcImage(lib.device,MTLPixelFormatBGRA8Unorm,4096,1024,nil);
        if (!atlas) return;
        id<MTLCommandBuffer> cmd=[motionQueues[0] commandBuffer];
        cmd.label=@"Producer · precompute atmosphere";
        if (!mcDispatch(cmd,(MCDispatch){bake,{4096,1024,1},{16,8,1},atlas,nil},nil,NULL,0)) return;
        producer_gpu_commit(cmd,ProducerGPUMotion);
        [cmd waitUntilCompleted];
        if (cmd.status==MTLCommandBufferStatusCompleted) mcAtmosphere=atlas;
    });
    return mcAtmosphere!=nil;
}

static BOOL mcContactControls(MCFrame f,const MCLayer *layers,MCContact *u,uint *first) {
    // The frontmost opaque scene replaces previous scenes. Collect only its
    // controls. A regular title stacked above this scene is still composited.
    int root=-1;
    for (uint i=0;i<f.count;++i) if (mcControl(layers+i)==4 || mcControl(layers+i)==11) root=(int)i;
    if (root<0) return NO;
    const MCLayer *p=layers+root;
    *u=(MCContact){
        .time=p->time,.width=f.width,.height=f.height,
        .radius=fmaxf(.15f,fminf(1.3f,p->size)),
        .tube=fmaxf(.005f,fminf(.15f,p->width)),.speed=fmaxf(0.f,p->bounds.w),
        .red=p->color.x,.green=p->color.y,.blue=p->color.z,.intensity=p->opacity,
        .shore=1e6f,.sand=1,.waves=1,.wake=1,.reflection=1,
        .sky=1,.fog=1,.exposure=1,.distance=1,.zoom=1,.sway=1,.glow=1,
        .path=p->detail*2,.roll=p->bounds.z*2,.grain=1,.quality=1,
        .panX=p->x/f.width-.5f,.panY=p->y/f.height-.5f };
    // points[0].x holds the integral of a keyed speed curve (row 24).
    u->travel=p->points[0].y==1.f ? p->points[0].x : u->time*u->speed;
    *first=(uint)root+1;
    uint back=(uint)p->points[1].y, span=(uint)p->points[2].x;
    if (back>(uint)root || (span && span<=back)) return NO;
    uint begin=(uint)root-back, end=span ? begin+span : f.count;
    if (end>f.count) return NO;
    for (uint i=begin;i<end;++i) {
        p=layers+i;
        switch(mcControl(p)) {
            case 5: u->shore=p->bounds.w*2.9f; u->sand=p->size;
                u->tide=10*p->bounds.z;u->waves=2*p->width; u->wake=2*p->detail; u->reflection=p->opacity;break;
            case 6: u->particles=p->opacity; u->spray=p->size;break;
            case 7: u->sky=p->size; u->fog=2*p->width; u->exposure=2*p->detail;
                u->glow=p->opacity; u->grain=p->bounds.z*2;
                // Match the inspector's discrete weather swatches to lighting rigs.
                switch (((uint)lroundf(255*p->color.x)<<16) |
                        ((uint)lroundf(255*p->color.y)<<8) | (uint)lroundf(255*p->color.z)) {
                    case 0xffbe84: u->weather=1; break;
                    case 0x6b83c5: u->weather=2; break;
                    case 0x838d99: u->weather=3; break;
                    case 0xb1d9ff: u->weather=4; break;
                }
                break;
            case 8: u->yaw=p->angle; u->elevation=p->y/f.height-.5f;
                u->distance=fmaxf(.5f,p->size);u->zoom=fmaxf(.4f,2*p->width);
                u->sway=2*p->detail;break;
            case 9: u->flight=p->opacity;u->lateral=(p->x/f.width-.5f)*10;
                u->lift=(p->y/f.height-.5f)*10;u->forward=p->bounds.w;
                u->turn=p->angle;u->tilt=(p->detail-.5f)*3.14159265f;
                u->lens=fmaxf(.1f,2*p->width);break;
            case 11: u->machine=1;u->stage=p->detail*5;
                u->altitude=p->bounds.z*10;u->scale=fmaxf(.3f,fminf(p->size,2.f));
                u->path=0; break;
        }
    }
    return YES;
}

static BOOL mcEncodeEffect(MCFrame f,const MCLayer *layers,id<MTLCommandBuffer> cb,
                           id<MTLBuffer> out,id<MTLTexture> liveTarget) {
    MCContact u;
    uint first;
    if (!mcContactControls(f,layers,&u,&first) || !mcPrepareContact() ||
        cb.device!=mcAtmosphere.device) return NO;
    NSUInteger bytes=(NSUInteger)f.width*f.height*4;
    NSMutableDictionary *slot=liveTarget ? nil : producer_motion_scratch();
    NSString *key=f.height>f.width ? @"Producer.Contact.Spray.P" : @"Producer.Contact.Spray.L";
    id<MTLBuffer> field=slot[key];
    if (field.device!=cb.device || field.length<bytes) {
        field=[cb.device newBufferWithLength:bytes options:MTLResourceStorageModePrivate];
        if (!field) return NO;
        if (slot) slot[key]=field;
    }
    float opacity=1.f-layers[first-1].points[1].x;
    MCLayer extras[16];
    uint count=0;
    for (uint i=first;i<f.count;++i) if (!mcControl(layers+i)) extras[count++]=layers[i];
    // The direct write path keeps the mixer buffer as the final storage. Odd
    // widths and nontrivial stacks use a texture and one additional resolve.
    id<MTLTexture> image=nil;
    NSUInteger row=4*f.width;
    MTLPixelFormat format=liveTarget ? MTLPixelFormatBGRA8Unorm : MTLPixelFormatRGBA8Unorm;
    if (opacity==1.f && !count && out && row%[cb.device minimumLinearTextureAlignmentForPixelFormat:format]==0) {
        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
            width:f.width height:f.height mipmapped:NO];
        d.storageMode=out.storageMode;
        d.usage=MTLTextureUsageShaderWrite;
        image=[out newTextureWithDescriptor:d offset:0 bytesPerRow:row];
    }
    BOOL resolve=!image;
    if (resolve) image=mcImage(cb.device,format,f.width,f.height,liveTarget ? nil :
        (f.height>f.width ? @"Producer.Contact.Image.P" : @"Producer.Contact.Image.L"));
    if (!image) return NO;
    id<MTLBlitCommandEncoder> clear=[cb blitCommandEncoder];
    if (!clear) return NO;
    [clear fillBuffer:field range:NSMakeRange(0,bytes) value:0];
    [clear endEncoding];
    if (u.particles>0 && !mcDispatch(cb,(MCDispatch){mcDeposit,{20480,1,1},{128,1,1},nil,nil},
                                     field,&u,sizeof u)) return NO;
    id<MTLTexture> lighting=mcAtmosphere;
    if (u.machine) {
        // Secondary rays are band limited in interactive playback. Render the
        // primary geometry, optical detail and spray at full output resolution.
        // Full-resolution stills and the cinema exporter keep every sample.
        static BOOL cinema;
        static dispatch_once_t once;
        dispatch_once(&once,^{
            const char *mode=getenv("PRODUCER_GRAPH_MODE");
            cinema=mode && !strcmp(mode,"cinema");
        });
        BOOL preview=liveTarget || NSThread.currentThread.threadDictionary[@"Producer.Motion.ActiveScratch"]!=nil;
        uint step=preview && !cinema && MIN(f.width,f.height)>=720 ? 2 : 1;
        uint w=(f.width+step-1)/step, h=(f.height+step-1)/step;
        NSString *cache=f.height>f.width ? @"Producer.Coast.P" : @"Producer.Coast.L";
        lighting=mcImage(cb.device,MTLPixelFormatRGBA16Float,w,h,liveTarget ? nil : cache);
        if (!lighting || !mcDispatch(cb,(MCDispatch){mcCoast,{w,h,1},{16,8,1},lighting,mcAtmosphere},
                                     nil,&u,sizeof u)) return NO;
    }
    if (!mcDispatch(cb,(MCDispatch){u.machine ? mcEvolve : mcShade,{f.width,f.height,1},{16,8,1},image,lighting},
                    field,&u,sizeof u)) return NO;
    if (!resolve) return YES;
    if (count || opacity<1.f) {
        const MCLayer *src=count ? extras : layers;
        id<MTLBuffer> uniforms=[cb.device newBufferWithBytes:src length:sizeof(MCLayer)*(count?count:1)
            options:MTLResourceStorageModeShared];
        if (!uniforms) return NO;
        id<MTLComputeCommandEncoder> c=[cb computeCommandEncoder];
        if (!c) return NO;
        f.count=count;
        [c setComputePipelineState:mcResolve];
        [c setTexture:image atIndex:0];
        [c setBytes:&f length:sizeof f atIndex:0];
        [c setBuffer:uniforms offset:0 atIndex:1];
        [c setBytes:&opacity length:sizeof opacity atIndex:2];
        [c dispatchThreads:MTLSizeMake(f.width,f.height,1) threadsPerThreadgroup:MTLSizeMake(16,8,1)];
        [c endEncoding];
    }
    if (liveTarget && opacity<1.f) {
        if (!liveCompute) return NO;
        MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture=liveTarget;
        pass.colorAttachments[0].loadAction=MTLLoadActionLoad;
        pass.colorAttachments[0].storeAction=MTLStoreActionStore;
        id<MTLRenderCommandEncoder> encoder=[cb renderCommandEncoderWithDescriptor:pass];
        if (!encoder) return NO;
        [encoder setRenderPipelineState:liveCompute];
        [encoder setScissorRect:(MTLScissorRect){0,0,f.width,f.height}];
        [encoder setFragmentTexture:image atIndex:0];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [encoder endEncoding];
        return YES;
    }
    id<MTLBlitCommandEncoder> copy=[cb blitCommandEncoder];
    if (!copy) return NO;
    if (liveTarget) {
        [copy copyFromTexture:image sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0,0,0)
            sourceSize:MTLSizeMake(f.width,f.height,1) toTexture:liveTarget destinationSlice:0
            destinationLevel:0 destinationOrigin:MTLOriginMake(0,0,0)];
    } else {
        [copy copyFromTexture:image sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0,0,0)
            sourceSize:MTLSizeMake(f.width,f.height,1) toBuffer:out destinationOffset:0
            destinationBytesPerRow:row destinationBytesPerImage:bytes];
    }
    [copy endEncoding];
    return YES;
}
