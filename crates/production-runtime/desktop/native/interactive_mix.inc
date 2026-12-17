// At most two in-flight mixes per orientation, sharing the pipeline and
// ordered command queue, with independent textures, uploads and uniforms.
#import <Metal/Metal.h>
#import <CoreVideo/CoreVideo.h>
#include "motion_schedule.h"

typedef struct {
    const uint8_t *bytes;
    uint32_t width, height;
    uint64_t stamp;
    uint32_t rgba;
} ProducerMixSource;
_Static_assert(sizeof(ProducerMixSource) == 32, "Interactive image ABI");

@interface ProducerMixSurface : NSObject {
@public
    BOOL busy;
    NSMutableDictionary *scratch;
    id<MTLCommandQueue> queue;
    id<MTLTexture> textures[16];
    uint64_t stamps[16];
    id<MTLBuffer> uniforms;
    id<MTLBuffer> output;
    id<MTLBuffer> motion;
    uint64_t motionStamp;
    CVPixelBufferPoolRef pool;
    CVMetalTextureCacheRef cache;
    NSUInteger pw,ph;
}
@end
@implementation ProducerMixSurface
- (void)dealloc {
    if(pool) CFRelease(pool);
    if(cache) CFRelease(cache);
}
@end

// This object is retained by the completion block even if a seek drops the
// Rust token. Hold both CoreVideo texture wrappers until the GPU is done.
@interface ProducerMixTicket : NSObject {
@public
    id pixel, yPlane, uvPlane;
    dispatch_semaphore_t finished;
    NSString *error;
    double seconds;
    BOOL success;
}
@end
@implementation ProducerMixTicket
@end

// Telemetry is read by the worker resolving the mix.
static _Thread_local double lastMixSeconds;
double producer_interactive_gpu_seconds(void) { return lastMixSeconds; }

static NSString *mixStartupError;
static _Thread_local char mixRuntimeError[2048];
static id<MTLDevice> mixDevice;
static id<MTLComputePipelineState> mixPipeline, mixNeutralPipeline;
static id<MTLComputePipelineState> mixSurfacePipeline, mixSurfaceNeutral, mixSurfaceGrade;
static id<MTLTexture> mixEmpty;
static ProducerMixSurface *mixSurfaces[2][2];
static dispatch_semaphore_t mixCapacity[2];

static ProducerMixSurface *mixClaim(unsigned view) {
    dispatch_semaphore_wait(mixCapacity[view], DISPATCH_TIME_FOREVER);
    @synchronized(mixSurfaces[view][0]) {
        ProducerMixSurface *slot=mixSurfaces[view][mixSurfaces[view][0]->busy ? 1 : 0];
        slot->busy=YES;
        return slot;
    }
}

static void mixRelease(unsigned view, ProducerMixSurface *slot) {
    @synchronized(mixSurfaces[view][0]) {
        slot->busy=NO;
    }
    dispatch_semaphore_signal(mixCapacity[view]);
}

// Resolve exactly once, off the presentation and audio threads. Cancellation
// only releases the caller's reference and does not wait for a stale frame.
int32_t producer_interactive_finish(void *token, CVPixelBufferRef *result) {
    @autoreleasepool {
        if (!token) return 0;
        ProducerMixTicket *ticket=CFBridgingRelease(token);
        if (!result) return 0;
        dispatch_semaphore_wait(ticket->finished, DISPATCH_TIME_FOREVER);
        if (!ticket->success) {
            snprintf(mixRuntimeError,sizeof(mixRuntimeError),"%s",ticket->error.UTF8String ?: "Command failed");
            return 0;
        }
        lastMixSeconds=ticket->seconds;
        *result=CVPixelBufferRetain((__bridge CVPixelBufferRef)ticket->pixel);
        return 1;
    }
}

static id<MTLTexture> mixTexture(MTLPixelFormat format, NSUInteger width, NSUInteger height) {
    MTLTextureDescriptor *desc =
        [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
                                                         width:width
                                                        height:height
                                                     mipmapped:NO];
    desc.storageMode = MTLStorageModeShared;
    desc.usage = MTLTextureUsageShaderRead;
    return [mixDevice newTextureWithDescriptor:desc];
}

static bool mixReady(const char *source) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        @try {
            id<MTLDevice> device = MTLCreateSystemDefaultDevice();
            if (device == nil) {
                mixStartupError = @"No Metal device";
                return;
            }
            NSError *error = nil;
            id<MTLLibrary> lib = [device newLibraryWithSource:[NSString stringWithUTF8String:source]
                                                     options:nil error:&error];
            MTLFunctionConstantValues *options = [MTLFunctionConstantValues new];
            bool grade = false;
            [options setConstantValue:&grade type:MTLDataTypeBool atIndex:2];
            bool direct = false;
            [options setConstantValue:&direct type:MTLDataTypeBool atIndex:1];
            bool neutral = false;
            [options setConstantValue:&neutral type:MTLDataTypeBool atIndex:0];
            id<MTLFunction> fn = [lib newFunctionWithName:@"interactive_mix"
                                         constantValues:options error:&error];
            if (fn) mixPipeline = [device newComputePipelineStateWithFunction:fn error:&error];
            if (mixPipeline == nil) {
                mixStartupError = error.localizedDescription ?: @"Missing interactive_mix function";
                NSLog(@"Interactive mix unavailable: %@", mixStartupError);
                return;
            }
            // Compile both variants on the warm-up worker. A device declining
            // the single-source specialization still has the general mixer.
            neutral = true;
            [options setConstantValue:&neutral type:MTLDataTypeBool atIndex:0];
            fn = [lib newFunctionWithName:@"interactive_mix" constantValues:options error:&error];
            if (fn) mixNeutralPipeline = [device newComputePipelineStateWithFunction:fn error:&error];
            direct = true;
            [options setConstantValue:&direct type:MTLDataTypeBool atIndex:1];
            fn = [lib newFunctionWithName:@"interactive_mix" constantValues:options error:&error];
            if(fn) mixSurfaceNeutral = [device newComputePipelineStateWithFunction:fn error:&error];
            neutral = false;
            [options setConstantValue:&neutral type:MTLDataTypeBool atIndex:0];
            fn = [lib newFunctionWithName:@"interactive_mix" constantValues:options error:&error];
            if(fn) mixSurfacePipeline = [device newComputePipelineStateWithFunction:fn error:&error];
            grade = true;
            [options setConstantValue:&grade type:MTLDataTypeBool atIndex:2];
            fn = [lib newFunctionWithName:@"interactive_mix" constantValues:options error:&error];
            if (fn) mixSurfaceGrade = [device newComputePipelineStateWithFunction:fn error:&error];
            mixDevice = device;
            for (int i=0; i<2; ++i) {
                id<MTLCommandQueue> queue = [device newCommandQueue];
                if (!queue) return;
                mixCapacity[i] = dispatch_semaphore_create(2);
                for (int j=0; j<2; ++j) {
                    ProducerMixSurface *slot=[ProducerMixSurface new];
                    slot->queue=queue;
                    slot->scratch=[NSMutableDictionary new];
                    mixSurfaces[i][j]=slot;
                }
            }
            mixEmpty = mixTexture(MTLPixelFormatR8Unorm,1,1);
        } @catch (NSException *exception) {
            mixStartupError = exception.reason;
            NSLog(@"Interactive mix unavailable: %@", mixStartupError);
        }
    });
    return mixEmpty != nil;
}

// Caller copies the string on the same thread before the next draw.
const char *producer_interactive_mix_error(void) {
    @autoreleasepool {
        if (mixStartupError) snprintf(mixRuntimeError,sizeof(mixRuntimeError),"%s",mixStartupError.UTF8String);
        return mixRuntimeError[0] ? mixRuntimeError : "Metal resource allocation or ABI mismatch";
    }
}

static bool mixPlane(ProducerMixSurface *s, NSUInteger index, MTLPixelFormat format,
                     NSUInteger w, NSUInteger h, const uint8_t *data, NSUInteger stride, uint64_t stamp) {
    id<MTLTexture> texture = s->textures[index];
    if (texture.width != w || texture.height != h || texture.pixelFormat != format) {
        texture = mixTexture(format,w,h);
        if (!texture) return false;
        s->textures[index] = texture;
    } else if (stamp && s->stamps[index] == stamp) {
        return true;
    }
    // Invalidate before attempting the upload. Failed submissions must
    // never claim a stamp for the previous pixels.
    s->stamps[index] = 0;
    [texture replaceRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0 withBytes:data bytesPerRow:stride];
    s->stamps[index] = stamp;
    return true;
}

// Allocate out of a bounded, private pool. The renderer, display and caches
// can retain this immutable frame independently. Never reuse a live plane.
static id mixDestination(ProducerMixSurface *s, NSUInteger w, NSUInteger h) {
    if(!s->cache && CVMetalTextureCacheCreate(NULL,NULL,mixDevice,NULL,&s->cache))return nil;
    if(!s->pool || s->pw!=w || s->ph!=h){
        if(s->pool){CFRelease(s->pool);s->pool=NULL;}
        NSDictionary *attrs=@{(id)kCVPixelBufferWidthKey:@(w),(id)kCVPixelBufferHeightKey:@(h),
            (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
            (id)kCVPixelBufferMetalCompatibilityKey:@YES,(id)kCVPixelBufferIOSurfacePropertiesKey:@{}};
        if(CVPixelBufferPoolCreate(NULL,NULL,(__bridge CFDictionaryRef)attrs,&s->pool))return nil;
        s->pw=w;s->ph=h;
    }
    CVPixelBufferRef px=NULL;
    NSDictionary *limit=@{(id)kCVPixelBufferPoolAllocationThresholdKey:@56};
    if(CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(NULL,s->pool,(__bridge CFDictionaryRef)limit,&px))return nil;
    CVBufferSetAttachment(px,kCVImageBufferYCbCrMatrixKey,kCVImageBufferYCbCrMatrix_ITU_R_601_4,kCVAttachmentMode_ShouldPropagate);
    CVBufferSetAttachment(px,kCVImageBufferTransferFunctionKey,kCVImageBufferTransferFunction_ITU_R_709_2,kCVAttachmentMode_ShouldPropagate);
    return CFBridgingRelease(px);
}
static id mixView(ProducerMixSurface *s, id pixel, size_t i) {
    CVMetalTextureRef tex=NULL;
    CVPixelBufferRef px=(__bridge CVPixelBufferRef)pixel;
    NSDictionary *attrs=@{(id)kCVMetalTextureUsage:@(MTLTextureUsageShaderWrite|MTLTextureUsageShaderRead)};
    if(CVMetalTextureCacheCreateTextureFromImage(NULL,s->cache,px,(__bridge CFDictionaryRef)attrs,
        i ? MTLPixelFormatRG8Unorm : MTLPixelFormatR8Unorm,
        CVPixelBufferGetWidthOfPlane(px,i),CVPixelBufferGetHeightOfPlane(px,i),i,&tex))return nil;
    return CFBridgingRelease(tex);
}

// Inputs are borrowed for this call. Only copy out on a completed frame, so a
// resource failure or interrupted command can be retried via the normal path.
int32_t producer_interactive_submit(const char *shader, const void *params, size_t len,
                                 const ProducerMixSource *clips, const ProducerMixSource *overlays,
                                 uint8_t *dst, int32_t variant, CVPixelBufferRef *result,
                                 const ProducerMotionJob *motion, void **token) {
    @autoreleasepool {
        mixRuntimeError[0] = 0;
        if (!mixReady(shader)) return 0;
        if (!params) return 1;
        if (token && (!result || dst)) return 0;
        if ((!dst && !result) || !clips || !overlays || len != 36128) return 0;
        const uint32_t *counts = params;
        const NSUInteger w = counts[0], h = counts[1], n = counts[2];
        if (n > 6 || counts[3] > 8 || n > counts[3] || ((w|h)&1) || !w || !h) return 0;
        const NSUInteger bytes = w * h * 3 / 2;
        const unsigned view=h>w;
        ProducerMixSurface *s = mixClaim(view);
        BOOL handedOff=NO;
        @try {
            id __attribute__((objc_precise_lifetime)) pixel=nil, yPlane=nil, uvPlane=nil;
            if(result){
                if(!mixSurfacePipeline || !(pixel=mixDestination(s,w,h))) return 0;
                yPlane=mixView(s,pixel,0);
                uvPlane=mixView(s,pixel,1);
                if(!yPlane || !uvPlane)return 0;
            }
            if (!s->uniforms) {
                s->uniforms = [mixDevice newBufferWithLength:len
                                                           options:MTLResourceStorageModeShared];
            }
            if (!result && s->output.length < bytes) {
                s->output = [mixDevice newBufferWithLength:bytes
                                                          options:MTLResourceStorageModeShared];
            }
            if (!s->uniforms || (!result && !s->output)) return 0;
            // Only layers requested by the draw are read by the shader.
            memcpy(s->uniforms.contents, params, 32 + 4512 * counts[3]);
            for (NSUInteger i=0; i<6; ++i) {
                if (i<n) {
                    ProducerMixSource v = clips[i];
                    NSUInteger iw = v.width, ih = v.height;
                    if (v.rgba) {
                        if (!mixPlane(s,i,MTLPixelFormatRGBA8Unorm,iw,ih,v.bytes,iw*4,v.stamp)) return 0;
                        s->textures[i+6] = nil;
                    } else if (!mixPlane(s,i,MTLPixelFormatR8Unorm,iw,ih,v.bytes,iw,v.stamp) ||
                        !mixPlane(s,i+6,MTLPixelFormatRG8Unorm,iw/2,ih/2,v.bytes+iw*ih,iw,v.stamp)) return 0;
                } else {
                    s->textures[i] = nil;
                    s->textures[i+6] = nil;
                }
            }
            for (NSUInteger i=0; i<4; ++i) {
                ProducerMixSource a = overlays[i];
                if (a.bytes) {
                    if (!mixPlane(s,i+12,MTLPixelFormatRGBA8Unorm,a.width,a.height,a.bytes,a.width*4,a.stamp)) return 0;
                } else {
                    s->textures[i+12] = nil;
                }
            }
            id<MTLCommandBuffer> cb = [s->queue commandBuffer];
            // Slot zero is a full-size straight-alpha Motion image. Keep
            // it GPU-resident across held-frame grade/transform changes.
            // A new sample is only reusable after both encoders succeed.
            uint32_t hasMotion=motion!=NULL;
            if (motion && (!overlays[0].stamp || s->motionStamp!=overlays[0].stamp)) {
                s->motionStamp=0;
                NSUInteger length=w*h*4;
                if (s->motion.length<length) {
                    s->motion=[mixDevice newBufferWithLength:length options:MTLResourceStorageModePrivate];
                }
                if(!s->motion)return 0;
                NSMutableDictionary *thread=NSThread.currentThread.threadDictionary;
                NSString *key=@"Producer.Motion.ActiveScratch";
                id previous=thread[key];
                @try {
                    thread[key]=s->scratch;
                    if(!producer_motion_encode_timeline(cb,s->motion,(uint32_t)w,(uint32_t)h,motion))return 0;
                } @finally {
                    if(previous)thread[key]=previous;
                    else [thread removeObjectForKey:key];
                }
            }
            id<MTLComputeCommandEncoder> enc = [cb computeCommandEncoder];
            if (!enc) return 0;
            // Unknown or unavailable specializations must retain the full grade.
            id<MTLComputePipelineState> pipeline = result ? mixSurfacePipeline : mixPipeline;
            if (variant == 1) {
                pipeline = (result ? mixSurfaceNeutral : mixNeutralPipeline) ?: pipeline;
            } else if (variant == 2 && result && mixSurfaceGrade) {
                pipeline = mixSurfaceGrade;
            }
            [enc setComputePipelineState:pipeline];
            [enc setBuffer:s->uniforms offset:0 atIndex:0];
            [enc setBuffer:motion ? s->motion : s->uniforms offset:0 atIndex:2];
            [enc setBytes:&hasMotion length:sizeof(hasMotion) atIndex:3];
            if(result){
                [enc setTexture:CVMetalTextureGetTexture((__bridge CVMetalTextureRef)yPlane) atIndex:16];
                [enc setTexture:CVMetalTextureGetTexture((__bridge CVMetalTextureRef)uvPlane) atIndex:17];
            } else [enc setBuffer:s->output offset:0 atIndex:1];
            for (NSUInteger i=0; i<16; ++i) [enc setTexture:s->textures[i] ?: mixEmpty atIndex:i];
            [enc dispatchThreads:MTLSizeMake(w/2,h/2,1)
                  threadsPerThreadgroup:MTLSizeMake(16,8,1)];
            [enc endEncoding];
            if(token) {
                ProducerMixTicket *ticket=[ProducerMixTicket new];
                if(!ticket)return 0;
                ticket->pixel=pixel;
                ticket->yPlane=yPlane;
                ticket->uvPlane=uvPlane;
                ticket->finished=dispatch_semaphore_create(0);
                const uint64_t stamp=motion ? overlays[0].stamp : 0;
                [cb addCompletedHandler:^(id<MTLCommandBuffer> done) {
                    ticket->success=done.status==MTLCommandBufferStatusCompleted;
                    if(ticket->success) {
                        ticket->seconds=done.GPUEndTime-done.GPUStartTime;
                        if(stamp)s->motionStamp=stamp;
                    } else {
                        s->motionStamp=0;
                        ticket->error=done.error.localizedDescription;
                    }
                    mixRelease(view,s);
                    dispatch_semaphore_signal(ticket->finished);
                }];
                producer_gpu_commit(cb,ProducerGPUTimeline);
                handedOff=YES;
                *token=(void *)CFBridgingRetain(ticket);
                return 1;
            }
            producer_gpu_commit(cb,ProducerGPUTimeline);
            [cb waitUntilCompleted];
            if (cb.status != MTLCommandBufferStatusCompleted) {
                snprintf(mixRuntimeError,sizeof(mixRuntimeError),"%s",cb.error.localizedDescription.UTF8String ?: "Command failed");
                return 0;
            }
            lastMixSeconds=cb.GPUEndTime-cb.GPUStartTime;
            if(motion)s->motionStamp=overlays[0].stamp;
            if(result)*result=CVPixelBufferRetain((__bridge CVPixelBufferRef)pixel);
            else memcpy(dst,s->output.contents,bytes);
            return 1;
        } @catch (NSException *exception) {
            snprintf(mixRuntimeError,sizeof(mixRuntimeError),"%s",exception.reason.UTF8String ?: "Metal exception");
            return 0;
        } @finally {
            if(!handedOff)mixRelease(view,s);
        }
    }
}

int32_t producer_interactive_mix_scheduled(const char *shader, const void *params, size_t len,
                                 const ProducerMixSource *clips, const ProducerMixSource *overlays,
                                 uint8_t *dst, int32_t neutral, CVPixelBufferRef *result,
                                 const ProducerMotionJob *motion) {
    return producer_interactive_submit(shader,params,len,clips,overlays,dst,neutral,result,motion,NULL);
}

// Keep existing packed pixel checks and callers on their original ABI.
int32_t producer_interactive_mix(const char *shader, const void *params, size_t len,
                                 const ProducerMixSource *clips, const ProducerMixSource *overlays,
                                 uint8_t *dst, int32_t neutral, CVPixelBufferRef *result) {
    return producer_interactive_mix_scheduled(shader,params,len,clips,overlays,dst,neutral,result,NULL);
}
