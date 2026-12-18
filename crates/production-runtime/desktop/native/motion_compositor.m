// Producer Motion. A single trusted Metal program receives sampled layer data.
// A software path uses the same formulas when a Metal device is unavailable.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include "motion_schedule.h"
#include "gpu_scheduler.h"
#import <simd/simd.h>
#import <math.h>
#import <stdatomic.h>

typedef simd_float2 float2;
typedef simd_float3 float3;
typedef simd_float4 float4;
typedef simd_uchar4 uchar4;
typedef uint32_t uint;
#define V2(x,y) simd_make_float2(x,y)
#define V3(x,y,z) simd_make_float3(x,y,z)
#define V4(x,y,z,w) simd_make_float4(x,y,z,w)
#define RGB(c) simd_make_float3(c,c,c)
#define BYTE4(x,y,z,w) simd_make_uchar4(x,y,z,w)
#define dot(x,y) simd_dot(x,y)
#define mix(a,b,t) ((a)+((b)-(a))*(t))
#define min(a,b) fminf(a,b)
#define max(a,b) fmaxf(a,b)
#define sat(x) fminf(1.f,fmaxf(0.f,(x)))
#define fract(x) ((x)-floorf(x))
#define MC_DATA const
#include "motion_compositor.metal"
#undef min
#undef max
#undef mix

_Static_assert(sizeof(MCLayer)==96, "Metal layer ABI");
_Static_assert(sizeof(MCFrame)==12, "Metal frame ABI");

// Programs and queues are shared between concurrent seeks and exports. Only
// completed, immutable sky buffers may be reused by another draw.
static id<MTLComputePipelineState> pipeline;
static id<MTLComputePipelineState> terrainColumns, terrainPaint, videoInput, worldPaint;
static id<MTLComputePipelineState> printPaint, orbitPaint, worldSkyPaint, shapePaint;
extern id<MTLTexture> producer_world_encode(id<MTLCommandBuffer>,id<MTLComputePipelineState>,
    const char *,const char *,uint,uint,float,
    const uint8_t *,uint,uint,const uint8_t *,uint,uint);

static id<MTLComputePipelineState> mcKernel(id<MTLLibrary> lib, NSString *name) {
    NSError *error=nil;
    id<MTLFunction> fn=[lib newFunctionWithName:name];
    id<MTLComputePipelineState> kernel=fn ? [lib.device newComputePipelineStateWithFunction:fn error:&error] : nil;
    if(error) NSLog(@"Motion %@ unavailable: %@",name,error.localizedDescription);
    return kernel;
}
static id<MTLCommandQueue> motionQueues[2];
static id<MTLBuffer> skyCache[2], noSky[2];
static MCLayer skyLayer[2];
static MCFrame skySize[2];
static id<MTLLibrary> library;
static id<MTLRenderPipelineState> live;
static atomic_bool hasGPU;
static atomic_bool liveReady;

// Animated worlds cannot reuse a still image of the sky. Share the values
// of the procedural noise lattice instead. Both orientations read the same
// immutable 4 MiB buffer and misses never mutate an in-flight command.
static id<MTLBuffer> mcLattice(id<MTLDevice> device, uint seed) {
    static id<MTLBuffer> cached;
    static uint previous;
    @synchronized(library) {
        if (cached && previous==seed && cached.device==device) return cached;
        id<MTLBuffer> table=[device newBufferWithLength:MC_CELL_SIDE*MC_CELL_SIDE*sizeof(float4)
                                               options:MTLResourceStorageModeShared];
        if (!table) return nil;
        float4 *out=table.contents;
        for (int y=-MC_CELL_SIDE/2; y<MC_CELL_SIDE/2; ++y) {
            uint h=(uint)y*794311u + seed - (MC_CELL_SIDE/2)*197411u;
            float a=lum(hash32(h)), c=lum(hash32(h+794311u));
            for (int x=0; x<MC_CELL_SIDE; ++x) {
                h+=197411u;
                float b=lum(hash32(h)), d=lum(hash32(h+794311u));
                *out++=V4(a,b,c,d);
                a=b; c=d;
            }
        }
        previous=seed;
        cached=table;
        return table;
    }
}

static void prepareProgram(const char *source) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        @try {
            id<MTLDevice> device = MTLCreateSystemDefaultDevice();
            if (!device) return;
            NSError *error = nil;
            library = [device newLibraryWithSource:[NSString stringWithUTF8String:source]
                                          options:nil error:&error];
            id<MTLFunction> fn = [library newFunctionWithName:@"motion_rgba"];
            if (fn) pipeline = [device newComputePipelineStateWithFunction:fn error:&error];
            if (pipeline) {
                terrainColumns=mcKernel(library,@"motion_columns");
                terrainPaint=mcKernel(library,@"motion_terrain");
                printPaint=mcKernel(library,@"motion_print");
                orbitPaint=mcKernel(library,@"motion_orbit");
                shapePaint=mcKernel(library,@"motion_shapes");
                videoInput=mcKernel(library,@"motion_video");
                worldPaint=mcKernel(library,@"motion_scene");
                worldSkyPaint=mcKernel(library,@"motion_scene_sky");
                motionQueues[0] = [device newCommandQueue];
                motionQueues[1] = [device newCommandQueue] ?: motionQueues[0];
                for (int i=0; i<2; ++i)
                    noSky[i] = [device newBufferWithLength:sizeof(float4) options:MTLResourceStorageModePrivate];
            }
            atomic_store(&hasGPU, motionQueues[0] != nil);
            if (error) NSLog(@"Motion shader unavailable: %@", error.localizedDescription);
        } @catch (NSException *exception) {
            NSLog(@"Motion shader unavailable: %@", exception.reason);
        }
    });
}

int producer_motion_has_gpu(void) {
    return atomic_load(&hasGPU);
}

// A successful software draw cannot establish that the interactive kernels
// compiled. The private GPU checks call this after preparing the live pass.
int producer_motion_kernels_ready(void) {
    return atomic_load(&liveReady) && pipeline && terrainColumns && terrainPaint &&
           printPaint && orbitPaint && shapePaint && videoInput && worldPaint && worldSkyPaint && noSky[0] && noSky[1];
}

typedef struct {
    const char *geometry, *scene;
    float seconds;
    const uint8_t *a,*b;
    uint aw,ah,bw,bh;
} MCWorld;

// Compact, per-draw tile membership. A 32x32 grid of 16-bit masks fits
// setBytes. Solid fills, gradients, grain and ballistic motion keep every
// tile. Width is clamped to one; the diagonal covers any rotation of a
// rectangle and the extra two pixels cover the antialias fringe.
static void shapeTiles(MCFrame frame, const MCLayer *layers, uint16_t *tiles) {
    for (uint i=0;i<frame.count;++i) {
        const MCLayer *p=&layers[i];
        if (p->size<=0.f || p->opacity<=0.f) continue;
        int x0=0, y0=0, x1=MC_TILES, y1=MC_TILES;
        if (p->kind==6 || p->kind==7 || p->kind==8 || p->kind==15 || p->kind==17) {
            float r=(p->size/p->unit+2.f)*((p->kind==8 || p->kind==17) ? 1.415f : 1.f);
            float sx=(float)MC_TILES/frame.width, sy=(float)MC_TILES/frame.height;
            x0=(int)floorf(fmaxf(0.f,(p->x-r)*sx));
            y0=(int)floorf(fmaxf(0.f,(p->y-r)*sy));
            x1=(int)ceilf(fminf(MC_TILES,(p->x+r)*sx));
            y1=(int)ceilf(fminf(MC_TILES,(p->y+r)*sy));
        }
        // Project the tile onto the local axes of thin rotating bars. The
        // earlier bounding square alone can cover most of the canvas.
        float tw=(float)frame.width/MC_TILES, th=(float)frame.height/MC_TILES;
        float hx=.5f*(fabsf(p->c)*tw+fabsf(p->s)*th)+2.f;
        float hy=.5f*(fabsf(p->s)*tw+fabsf(p->c)*th)+2.f;
        float radius=p->size/p->unit, aspect=fmaxf(p->width,.002f);
        for (int y=y0;y<y1;++y) for (int x=x0;x<x1;++x) {
            uint16_t *mask=tiles+y*MC_TILES+x;
            if (p->kind==7 || p->kind==8) {
                float dx=(x+.5f)*tw-p->x, dy=(y+.5f)*th-p->y;
                float u=fabsf(dx*p->c+dy*p->s), v=fabsf(dy*p->c-dx*p->s);
                if (u>radius+hx || v>radius*aspect+hy) continue;
                // Remove covered artwork only if even the farthest point
                // lies fully inside the opaque interior, clear of AA.
                if (p->opacity==1.f) {
                    float a=u+hx, b=(v+hy)/aspect;
                    if (p->kind==8 ? fmaxf(a,b)<radius : a*a+b*b<radius*radius)
                        *mask=0;
                }
            }
            *mask|=1u<<i;
        }
    }
}

// Timeline draws encode into the mixer's command buffer. Offline rendering
// owns a separate submission and reads back only after GPU completion.
static BOOL encodeMotion(MCFrame frame, const MCLayer *layers, const MCWorld *world,
                          id<MTLCommandBuffer> command, id<MTLBuffer> results) {
    const unsigned view=frame.height>frame.width;
    id<MTLCommandQueue> queue=motionQueues[view];
    NSUInteger length=(NSUInteger)frame.width*frame.height*4;
    if(!queue || !noSky[view] || command.device!=queue.device ||
       results.device!=queue.device || results.length<length)return NO;
    NSMutableDictionary *scratch=producer_motion_scratch();
    id<MTLComputePipelineState> program=pipeline;
    id<MTLTexture> geometry=nil;
    id<MTLBuffer> sections=nil;
    uint32_t mask=0, kinds=0;
    BOOL allColumns=YES;
    // Ignore invisible operations when picking a kernel, but retain their
    // original positions. Layer indices affect procedural seeds.
    for (uint i=0;i<frame.count;++i) {
        const MCLayer *p=layers+i;
        if (p->size<=0.f || p->opacity<=0.f) continue;
        if (i) kinds|=1u<<p->kind;
        if (p->kind==9 || p->kind==10) {
            if (p->angle==0.f) mask|=1u<<i;
            else allColumns=NO;
        }
    }
    if (world) {
        if (!videoInput || !worldPaint) return NO;
        geometry=producer_world_encode(command,videoInput,world->geometry,world->scene,
                frame.width,frame.height,world->seconds,world->a,world->aw,world->ah,
                world->b,world->bw,world->bh);
        if (!geometry) return NO;
        program=worldPaint;
    } else if (shapePaint && !((kinds|(1u<<layers[0].kind)) & ~MC_SHAPES)) {
        program=shapePaint;
    } else if (terrainColumns && terrainPaint) {
        if (mask) {
            NSUInteger bytes=frame.width*frame.count*sizeof(float);
            sections=scratch[@"Producer.Motion.Sections"];
            if (sections.device!=queue.device || sections.length<bytes) {
                sections=[queue.device newBufferWithLength:bytes options:MTLResourceStorageModePrivate];
                if(sections)scratch[@"Producer.Motion.Sections"]=sections;
            }
            if (sections) {
                id<MTLComputeCommandEncoder> columns=[command computeCommandEncoder];
                if(!columns)return NO;
                [columns setComputePipelineState:terrainColumns];
                [columns setBytes:&frame length:sizeof(frame) atIndex:0];
                [columns setBytes:layers length:sizeof(MCLayer)*frame.count atIndex:1];
                [columns setBuffer:sections offset:0 atIndex:2];
                [columns setBytes:&mask length:sizeof(mask) atIndex:3];
                [columns dispatchThreads:MTLSizeMake(frame.width,frame.count,1)
                    threadsPerThreadgroup:MTLSizeMake(terrainColumns.threadExecutionWidth,1,1)];
                [columns endEncoding];
                BOOL simple=allColumns && !((kinds|(1u<<layers[0].kind)) & ~MC_PAINT);
                program=(simple && printPaint) ? printPaint : terrainPaint;
            }
        }
    }
    // A fixed sky samples fourteen octaves of noise at every pixel. Cache the
    // premultiplied float4 before any dynamic lights, never quantized RGBA8.
    // Concurrent misses use independent buffers, and no lock spans GPU work.
    id<MTLBuffer> sky = nil;
    uint32_t mode = 0;
    if (geometry && layers[0].kind==1 && layers[0].size>0.f && !layers[0].stationary) {
        sky=mcLattice(queue.device,layers[0].seed);
        if (sky) mode=3;
    } else if ((program==pipeline || geometry) && layers[0].kind == 1 && layers[0].stationary && layers[0].opacity == 1.f &&
        length <= 1920u * 1080u * 4u) {
        @synchronized(queue) {
            if (skySize[view].width == frame.width && skySize[view].height == frame.height &&
                !memcmp(&skyLayer[view],layers,sizeof(MCLayer))) {
                sky = skyCache[view];
            }
        }
        if (sky) {
            mode = 1;
            if (!geometry && orbitPaint && !(kinds & ~MC_ORBIT)) program=orbitPaint;
        } else {
            sky = [queue.device newBufferWithLength:length*sizeof(float)
                                             options:MTLResourceStorageModePrivate];
            if (sky) mode = 2;
        }
    }
    // The moving-sky variant does not carry the register cost of the
    // general layer stack (terrain, trails, bursts) in the two HD views.
    if (geometry && mode==3 && worldSkyPaint && !(kinds & ~(1u<<2))) program=worldSkyPaint;
    id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
    if (!encoder) return NO;
    [encoder setComputePipelineState:program];
    [encoder setBytes:&frame length:sizeof(frame) atIndex:0];
    [encoder setBytes:layers length:sizeof(MCLayer)*frame.count atIndex:1];
    [encoder setBuffer:results offset:0 atIndex:2];
    if (geometry) [encoder setTexture:geometry atIndex:0];
    if (program==shapePaint) {
        uint16_t tiles[MC_TILES*MC_TILES]={0};
        shapeTiles(frame,layers,tiles);
        [encoder setBytes:tiles length:sizeof(tiles) atIndex:3];
    } else if (sections) {
        [encoder setBuffer:sections offset:0 atIndex:3];
        [encoder setBytes:&mask length:sizeof(mask) atIndex:4];
    } else {
        [encoder setBuffer:sky ?: noSky[view] offset:0 atIndex:3];
        if (program!=orbitPaint) [encoder setBytes:&mode length:sizeof(mode) atIndex:4];
    }
    NSUInteger w=program.threadExecutionWidth;
    NSUInteger h=MIN(8,program.maxTotalThreadsPerThreadgroup/w);
    [encoder dispatchThreads:MTLSizeMake(frame.width, frame.height, 1)
        threadsPerThreadgroup:MTLSizeMake(w,h,1)];
    [encoder endEncoding];
    if (mode == 2) {
        // This sky buffer is immutable once published. Never make it visible
        // to another GPU queue while this frame is still in flight.
        MCLayer first=layers[0];
        [command addCompletedHandler:^(id<MTLCommandBuffer> finished) {
            if (finished.status != MTLCommandBufferStatusCompleted) return;
            @synchronized(queue) {
                skyLayer[view]=first;
                skySize[view]=frame;
                skyCache[view]=sky;
            }
        }];
    }
    return YES;
}

static BOOL drawGPU(MCFrame frame, const MCLayer *layers, uint8_t *out, const MCWorld *world) {
    const unsigned view = frame.height > frame.width;
    id<MTLCommandQueue> queue = motionQueues[view];
    if (!queue || !noSky[view]) return NO;
    NSUInteger length = (NSUInteger)frame.width * frame.height * 4;
    // drawGPU completes synchronously. Reuse the previous allocation only on
    // this worker, so dual views and a simultaneous export never alias.
    NSMutableDictionary *scratch = NSThread.currentThread.threadDictionary;
    NSString *key = @"Producer.Motion.RGBA";
    id<MTLBuffer> results = scratch[key];
    if (!results || results.device != queue.device || results.length < length) {
        results = [queue.device newBufferWithLength:length options:MTLResourceStorageModeShared];
        if (results && length <= 1920u * 1080u * 4u) scratch[key] = results;
    }
    if (!results) return NO;
    id<MTLCommandBuffer> command=[queue commandBuffer];
    if (!encodeMotion(frame,layers,world,command,results)) return NO;
    producer_gpu_commit(command, ProducerGPUMotion);
    [command waitUntilCompleted];
    if (command.status != MTLCommandBufferStatusCompleted) return NO;
    memcpy(out, results.contents, length);
    return YES;
}

// The high-frequency sky is static at speed zero. Memoize just the last
// background in the software renderer, without introducing temporal state.
static NSData *cachedSky(MCFrame frame, const MCLayer *layer) {
    if (layer->kind != 1 || !layer->stationary || layer->opacity != 1.f ||
        frame.width * frame.height > 4096 * 2160) return nil;
    static NSData *cached;
    static MCFrame previous;
    static MCLayer sky;
    static NSObject *lock;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ lock = [NSObject new]; });
    @synchronized(lock) {
        if (cached && previous.width == frame.width && previous.height == frame.height &&
            !memcmp(&sky, layer, sizeof(sky))) return cached;
        NSMutableData *data = [NSMutableData dataWithLength:sizeof(float4)*frame.width*frame.height];
        float4 *pixels = data.mutableBytes;
        if (!pixels) return nil;
        dispatch_apply(frame.height, DISPATCH_APPLY_AUTO, ^(size_t row) {
            for (uint x=0; x<frame.width; ++x)
                pixels[row*frame.width+x] = mcLayer(V4(0,0,0,0), V2(x+.5f,row+.5f), layer);
        });
        sky = *layer;
        previous = frame;
        cached = data;
        return data;
    }
}

static void drawCPU(MCFrame frame, const MCLayer *layers, uint8_t *out) {
    NSData *sky = cachedSky(frame, layers);
    dispatch_apply(frame.height, DISPATCH_APPLY_AUTO, ^(size_t row) {
        const float4 *background = sky.bytes;
        for (uint x=0; x<frame.width; ++x) {
            size_t offset = row*frame.width+x;
            float4 pixel = background ? background[offset] : V4(0,0,0,0);
            for (uint k=background?1:0; k<frame.count; ++k)
                pixel = mcLayer(pixel, V2(x+.5f,row+.5f), &layers[k]);
            uchar4 rgba = mcFinal(pixel);
            memcpy(out+offset*4, &rgba, 4);
        }
    });
}

// ABI: exactly 16 floats per layer, RGB in display space. Coordinates are
// normalized to the viewport. Radii use the shorter axis. All variable-size
// data is copied into the encoder before this function returns to Rust.
static BOOL materialize(MCFrame frame, uint32_t seed, float seconds,
                        const float *layers, MCLayer *params) {
    if (!layers || !frame.width || !frame.height || !frame.count ||
        frame.count>16 || frame.width>8192 || frame.height>8192 ||
        !isfinite(seconds) || fabsf(seconds)>1e7f) return NO;
    float side = (float)MIN(frame.width, frame.height);
    for (uint32_t i=0; i<frame.count; ++i) {
        MCLayer *p = &params[i];
        const float *v = layers+i*16;
        for (unsigned j=0; j<16; j++) if (!isfinite(v[j]) || fabsf(v[j])>1e6f) return NO;
        if (v[0]<0.f || v[0]>17.f || v[0]!=floorf(v[0]) || v[15]<0.f ||
            fabsf(v[1])>4.f || fabsf(v[2])>4.f || fabsf(v[7])>10.f) return NO;
        p->kind = (uint)v[0];
        p->x = v[1] * frame.width;
        p->y = v[2] * frame.height;
        p->size = v[3]>0.f ? fmaxf(v[3],.25f / side) : 0.f;
        p->opacity = sat(v[5]);
        p->width = sat(v[6]);
        // Preserve zero exactly so static backgrounds have stable cache keys.
        p->stationary = v[7]==0.f;
        p->time = v[7]==0.f ? 0.f : seconds * v[7];
        p->detail = sat(v[8]);
        p->color = clampRgb(V3(v[9],v[10],v[11]));
        p->accent = clampRgb(V3(v[12],v[13],v[14]));
        p->seed = seed + (uint32_t)v[15]*0x7f4a7c15u;
        p->unit = 1.f / side;
        p->angle = v[4] * .01745329252f;
        if (p->kind==4 || p->kind==12 || p->kind==15) p->angle += fmodf(p->time,1.f)*6.283185307f;
        p->c = cosf(p->angle);
        p->s = sinf(p->angle);
        p->span = .5f * (fabsf(p->c)*frame.width + fabsf(p->s)*frame.height) / side;
    }
    return YES;
}

static const MCLayer *visibleMotion(MCFrame *frame, const MCLayer *params) {
    // Materialize all authored layer IDs before culling covered layers.
    for(uint i=frame->count-1;i>0;--i) {
        if(params[i].kind<=1 && params[i].opacity==1.f && params[i].size>0.f) {
            frame->count-=i;
            return params+i;
        }
    }
    return params;
}

BOOL producer_motion_encode_timeline(id<MTLCommandBuffer> command,id<MTLBuffer> output,
                                      uint32_t w,uint32_t h,const ProducerMotionJob *job) {
    if(!job || !job->shader || w>1920 || h>1920)return NO;
    MCFrame frame={w,h,job->count};
    MCLayer params[16]={0};
    if(!materialize(frame,job->seed,job->seconds,job->layers,params))return NO;
    prepareProgram(job->shader);
    if(!job->scene) {
        const MCLayer *layers=visibleMotion(&frame,params);
        return encodeMotion(frame,layers,NULL,command,output);
    }
    if(!job->geometry)return NO;
    MCWorld world={job->geometry,job->scene,job->seconds,job->a,job->b,job->aw,job->ah,job->bw,job->bh};
    return encodeMotion(frame,params,&world,command,output);
}

// Offline draws finish before publishing the caller-owned straight RGBA8 frame.
int producer_motion_render(const char *msl, uint32_t width, uint32_t height,
                           uint32_t seed, float seconds, const float *layers,
                           uint32_t count, uint8_t *out) {
    if (!msl || !out) return 0;
    @autoreleasepool {
        @try {
            MCLayer params[16] = {0};
            MCFrame frame = {width, height, count};
            if (!materialize(frame, seed, seconds, layers, params)) return 0;
            prepareProgram(msl);
            const MCLayer *visible=visibleMotion(&frame,params);
            if (!drawGPU(frame, visible, out, NULL)) drawCPU(frame, visible, out);
            return 1;
        } @catch (NSException *exception) {
            NSLog(@"Motion renderer: %@", exception.reason);
            return 0;
        }
    }
}

// Interactive geometry draws reuse private GPU textures and the exact
// authored camera, only copying one finished layer back to the edit cache.
// The CPU renderer and separate RGBA layers remain the fallbacks.
int producer_motion_interactive_world(const char *msl,const char *geometry,const char *scene,
        uint32_t width,uint32_t height,uint32_t seed,float seconds,const float *layers,
        uint32_t count,const uint8_t *a,uint aw,uint ah,const uint8_t *b,uint bw,uint bh,uint8_t *out) {
    if(!msl || !geometry || !scene || !out || width>1920 || height>1920)return 0;
    @autoreleasepool {
        @try {
            MCLayer params[16]={0};
            MCFrame frame={width,height,count};
            if(!materialize(frame,seed,seconds,layers,params))return 0;
            prepareProgram(msl);
            MCWorld world={geometry,scene,seconds,a,b,aw,ah,bw,bh};
            return drawGPU(frame,params,out,&world);
        } @catch(NSException *exception) {
            NSLog(@"Motion world render: %@",exception.reason);
            return 0;
        }
    }
}

// The Program pass uses premultiplied source-over blending to composite over the
// current Set. Compile and allocate immutable resources off the frame callback.
int producer_motion_prepare_live(const char *msl) {
    if (!msl) return 0;
    @autoreleasepool {
        prepareProgram(msl);
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            @try {
                if (!library) return;
                MTLRenderPipelineDescriptor *desc = [MTLRenderPipelineDescriptor new];
                desc.vertexFunction = [library newFunctionWithName:@"motion_triangle"];
                desc.fragmentFunction = [library newFunctionWithName:@"motion_overlay"];
                if (!desc.vertexFunction || !desc.fragmentFunction) return;
                MTLRenderPipelineColorAttachmentDescriptor *color = desc.colorAttachments[0];
                color.pixelFormat = MTLPixelFormatBGRA8Unorm;
                color.blendingEnabled = YES;
                color.sourceRGBBlendFactor = MTLBlendFactorOne;
                color.sourceAlphaBlendFactor = MTLBlendFactorOne;
                color.destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
                color.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
                NSError *error = nil;
                live = [library.device newRenderPipelineStateWithDescriptor:desc error:&error];
                if (error) NSLog(@"Motion overlay unavailable: %@", error.localizedDescription);
                atomic_store(&liveReady, live != nil);
            } @catch (NSException *exception) {
                NSLog(@"Motion overlay unavailable: %@", exception.reason);
            }
        });
    }
    return atomic_load(&liveReady);
}

// The room owns the command buffer. No commit, wait or CPU readback on Program.
void producer_motion_encode_live(id<MTLCommandBuffer> command, id<MTLTexture> target,
                                 uint32_t seed, float seconds, const float *layers, uint32_t count) {
    if (!atomic_load(&liveReady) || !command || !target ||
        target.device != live.device || target.pixelFormat != MTLPixelFormatBGRA8Unorm) return;
    @try {
        MCLayer params[16] = {0};
        MCFrame frame = {(uint)target.width, (uint)target.height, count};
        if (!materialize(frame, seed, seconds, layers, params)) return;
        MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = target;
        pass.colorAttachments[0].loadAction = MTLLoadActionLoad;
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> encoder = [command renderCommandEncoderWithDescriptor:pass];
        [encoder setRenderPipelineState:live];
        [encoder setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
        [encoder setFragmentBytes:params length:sizeof(MCLayer)*count atIndex:1];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [encoder endEncoding];
    } @catch (NSException *exception) {
        NSLog(@"Motion overlay: %@", exception.reason);
    }
}

#include "fast_overlay.inc"
