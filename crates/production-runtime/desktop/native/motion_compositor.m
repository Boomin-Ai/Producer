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

_Static_assert(sizeof(MCLayer)==1024, "Metal layer ABI");
_Static_assert(sizeof(MCFrame)==12, "Metal frame ABI");

// Programs and queues are shared between concurrent seeks and exports. Only
// completed, immutable sky buffers may be reused by another draw.
static id<MTLComputePipelineState> pipeline;
static id<MTLComputePipelineState> terrainColumns, terrainPaint, videoInput, worldPaint;
static id<MTLComputePipelineState> printPaint, orbitPaint, worldSkyPaint, shapePaint, opticalPaint;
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
static id<MTLRenderPipelineState> live, liveOptical, liveCompute;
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
                opticalPaint=mcKernel(library,@"motion_optical");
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
           printPaint && orbitPaint && shapePaint && opticalPaint && videoInput && worldPaint && worldSkyPaint && noSky[0] && noSky[1];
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
        if ((!p->exposure && p->size<=0.f && p->kind!=20 && p->kind!=24) || p->opacity<=0.f) continue;
        // Project the entire stroked hull at each shutter sample. An
        // ordinary destination-in mask erases the exterior. An inverted
        // mask leaves all earlier tiles outside its silhouette untouched.
        if (p->kind==23 || p->kind==24) {
            BOOL keepInside=p->kind==24 && !p->alternate;
            // Only clear prior work where every shutter sample discards it.
            // A partial mask still needs the backdrop everywhere.
            if (keepInside && (p->opacity!=1.f || p->blend)) {
                for(int t=0;t<MC_TILES*MC_TILES;t++) tiles[t]|=1u<<i;
                continue;
            }
            for (uint j=0;j<(p->exposure ? 4u : 1u);++j) {
                MCPose q={p->x,p->y,p->size,p->angle,p->c,p->s,p->span};
                if (p->exposure) q=p->shutter[j];
                if (q.size<=0.f) continue;
                float r=q.size/p->unit;
                float mx=.5f*r*(p->bounds.x+p->bounds.z);
                float my=.5f*r*(p->bounds.y+p->bounds.w);
                float cx=q.x+mx*q.c-my*q.s, cy=q.y+mx*q.s+my*q.c;
                float pad=p->alternate>=2 ? .20f*r+1.f : .5f*(fmaxf(1.f,p->detail*r)+(p->kind==23 ? p->width*r : 0.f));
                float dx=.5f*r*(p->bounds.z-p->bounds.x)+pad;
                float dy=.5f*r*(p->bounds.w-p->bounds.y)+pad;
                float hx=fabsf(q.c)*dx+fabsf(q.s)*dy+2.f;
                float hy=fabsf(q.s)*dx+fabsf(q.c)*dy+2.f;
                float sx=(float)MC_TILES/frame.width, sy=(float)MC_TILES/frame.height;
                int x0=(int)floorf(fmaxf(0.f,(cx-hx)*sx));
                int y0=(int)floorf(fmaxf(0.f,(cy-hy)*sy));
                int x1=(int)ceilf(fminf(MC_TILES,(cx+hx)*sx));
                int y1=(int)ceilf(fminf(MC_TILES,(cy+hy)*sy));
                for (int y=y0;y<y1;++y) for (int x=x0;x<x1;++x)
                    tiles[y*MC_TILES+x]|=1u<<i;
            }
            if (keepInside) {
                for(int t=0;t<MC_TILES*MC_TILES;t++)
                    if (!(tiles[t] & (1u<<i))) tiles[t]=0;
            }
            continue;
        }
        // Include the union of the four footprints. A moving opaque shape
        // cannot erase underlying tiles based on its centre pose alone.
        if (p->exposure) {
            for (uint j=0;j<4;++j) {
                MCPose q=p->shutter[j];
                int x0=0, y0=0, x1=MC_TILES, y1=MC_TILES;
                if (p->kind==6 || p->kind==7 || p->kind==8 || p->kind==15 ||
                    (p->kind>=17 && p->kind<=22 && p->kind!=20)) {
                    float r=(q.size/p->unit+2.f)*2.f;
                    float sx=(float)MC_TILES/frame.width, sy=(float)MC_TILES/frame.height;
                    x0=(int)floorf(fmaxf(0.f,(q.x-r)*sx));
                    y0=(int)floorf(fmaxf(0.f,(q.y-r)*sy));
                    x1=(int)ceilf(fminf(MC_TILES,(q.x+r)*sx));
                    y1=(int)ceilf(fminf(MC_TILES,(q.y+r)*sy));
                }
                for (int y=y0;y<y1;++y) for (int x=x0;x<x1;++x)
                    tiles[y*MC_TILES+x]|=1u<<i;
            }
            continue;
        }
        int x0=0, y0=0, x1=MC_TILES, y1=MC_TILES;
        if (p->kind==6 || p->kind==7 || p->kind==8 || p->kind==15 || p->kind==17 ||
            p->kind==18 || p->kind==19 || p->kind==21 || p->kind==22) {
            float r=(p->size/p->unit+2.f)*((p->kind==8 || p->kind==17) ? 1.415f : 1.f);
            // Iris affects the exterior too, so it must keep every tile.
            // Ribbon control hull is inside a square of half extent one.
            if (p->kind==18) r*=1.415f+.5f*p->width;
            if (p->kind==19) r*=1.f+.5f*p->width+.45f*p->detail;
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
            if (p->kind==6) {
                // Annulus. Half a tile diagonal plus two pixels encloses every
                // pixel center and the antialias band, independent of rotation.
                float dx=(x+.5f)*tw-p->x, dy=(y+.5f)*th-p->y;
                float r=sqrtf(dx*dx+dy*dy), pad=.5f*sqrtf(tw*tw+th*th)+2.f;
                if (r>radius+pad || r+pad<radius*(1.f-p->width)) continue;
            } else if (p->kind==20 && p->opacity==1.f) {
                // A full destination-in mask erases earlier work on exterior
                // tiles. Preserve all boundary tiles, even on thin ellipses.
                float dx=(x+.5f)*tw-p->x, dy=(y+.5f)*th-p->y;
                float u=fmaxf(0.f,fabsf(dx*p->c+dy*p->s)-hx);
                float v=fmaxf(0.f,fabsf(dy*p->c-dx*p->s)-hy)/aspect;
                if (u*u+v*v>(radius+2.f)*(radius+2.f)) {
                    *mask=0;
                    continue;
                }
            } else if (p->kind==7 || p->kind==8) {
                float dx=(x+.5f)*tw-p->x, dy=(y+.5f)*th-p->y;
                float u=fabsf(dx*p->c+dy*p->s), v=fabsf(dy*p->c-dx*p->s);
                if (u>radius+hx || v>radius*aspect+hy) continue;
                // Remove covered artwork only if even the farthest point
                // lies fully inside the opaque interior, clear of AA.
                if (p->opacity==1.f && !p->blend) {
                    float a=u+hx, b=(v+hy)/aspect;
                    if (p->kind==8 ? fmaxf(a,b)<radius : a*a+b*b<radius*radius)
                        *mask=0;
                }
            }
            *mask|=1u<<i;
        }
    }
}

#include "motion_compute.inc"

// Timeline draws encode into the mixer's command buffer. Offline rendering
// owns a separate submission and reads back only after GPU completion.
static BOOL encodeMotion(MCFrame frame, const MCLayer *layers, const MCWorld *world,
                          id<MTLCommandBuffer> command, id<MTLBuffer> results) {
    const unsigned view=frame.height>frame.width;
    id<MTLCommandQueue> queue=motionQueues[view];
    NSUInteger length=(NSUInteger)frame.width*frame.height*4;
    if(!queue || !noSky[view] || command.device!=queue.device ||
       results.device!=queue.device || results.length<length)return NO;
    if (mcHasEffect(frame,layers)) {
        if (world) return NO;
        return mcEncodeEffect(frame,layers,command,results,nil);
    }
    // Full vector stacks exceed Metal's inline setBytes limit. The command
    // retains the immutable copy for all passes, including terrain columns.
    id<MTLBuffer> uniforms=[queue.device newBufferWithBytes:layers length:sizeof(MCLayer)*frame.count
                                                  options:MTLResourceStorageModeShared];
    if (!uniforms) return NO;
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
        if ((!p->exposure && p->size<=0.f && p->kind!=20 && p->kind!=24) || p->opacity<=0.f) continue;
        if (i) kinds|=1u<<p->kind;
        if (p->kind==9 || p->kind==10) {
            if (p->angle==0.f && !p->blend && !p->exposure) mask|=1u<<i;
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
    } else if (opticalPaint && !((kinds|(1u<<layers[0].kind)) & ~MC_OPTICAL)) {
        program=opticalPaint;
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
                [columns setBuffer:uniforms offset:0 atIndex:1];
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
    if (geometry && !layers[0].exposure && layers[0].kind==1 && layers[0].size>0.f && !layers[0].stationary) {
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
    [encoder setBuffer:uniforms offset:0 atIndex:1];
    [encoder setBuffer:results offset:0 atIndex:2];
    if (geometry) [encoder setTexture:geometry atIndex:0];
    if (program==shapePaint || program==opticalPaint) {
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

// ABI: exactly 164 floats per layer, RGB in display space. Coordinates are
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
        const float *v = layers+i*164;
        for (unsigned j=0; j<16; j++) if (!isfinite(v[j]) || fabsf(v[j])>1e6f) return NO;
        if (v[0]<0.f || v[0]>=MC_COUNT || v[0]!=floorf(v[0]) || v[15]<0.f ||
            fabsf(v[1])>4.f || fabsf(v[2])>4.f || fabsf(v[7])>10.f) return NO;
        // Frame::overlay resolves each overlapping cue's seed and time.
        // Keep path/mask vertices, shutter samples and the public stride intact.
        const BOOL resolved = v[15] >= 65536.f;
        if (!(v[18] >= 0.f && v[18] <= (resolved ? 131071.f : 1.f) && floorf(v[18]) == v[18])) return NO;
        if (resolved && (v[15] > 131071.f || floorf(v[15]) != v[15])) return NO;
        p->kind = (uint)v[0];
        if (p->kind==23 || p->kind==24) {
            if (!(v[16]>=3.f && v[16]<=64.f && v[16]==floorf(v[16])) ||
                !(v[17]==0.f || v[17]==1.f || (p->kind==23 && v[16]<=56.f &&
                   v[17]>=2.f && v[17]<=4.f && floorf(v[17])==v[17]))) return NO;
            p->vertices=(uint)v[16];
            p->alternate=(uint)v[17];
            p->bounds=V4(4.f,4.f,-4.f,-4.f);
            for (uint k=0;k<p->vertices;k++) {
                float x=v[20+k*2],y=v[21+k*2];
                if (!(fabsf(x)<=4.f && fabsf(y)<=4.f)) return NO;
                p->points[k]=V2(x,y);
                p->bounds=V4(fminf(x,p->bounds.x),fminf(y,p->bounds.y),
                             fmaxf(x,p->bounds.z),fmaxf(y,p->bounds.w));
            }
        }
        p->x = v[1] * frame.width;
        p->y = v[2] * frame.height;
        p->size = v[3]>0.f ? fmaxf(v[3],.25f / side) : 0.f;
        p->opacity = sat(v[5]);
        p->width = sat(v[6]);
        // Preserve zero exactly so static backgrounds have stable cache keys.
        p->stationary = v[7]==0.f;
        float local = resolved && !p->vertices ? v[23] : seconds;
        if (!(fabsf(local) <= 1e7f)) return NO;
        p->time = v[7]==0.f ? 0.f : local * v[7];
        p->detail = sat(v[8]);
        if (p->kind>=29) {
            if (!(v[20]>=0 && v[20]<=35 && v[21]>=0 && v[21]<=2 && v[22]>=0 && v[22]<=1)) return NO;
            p->bounds=V4(v[20],v[21],v[22],v[7]);
            if (p->kind==31 && v[20]>=4.f) {
                if (v[20]>11.f || floorf(v[20])!=v[20]) return NO;
                if ((v[20]==4.f || v[20]==11.f) && v[25]==1.f) {
                    if (!isfinite(v[24]) || fabsf(v[24])>1e8f) return NO;
                    p->points[0]=V2(v[24],1.f);
                }
                if ((v[20]==4.f || v[20]==11.f)) {
                    if (!(v[26]>=0 && v[26]<=1 && v[27]>=0 && v[27]<=15 && v[28]>=0 && v[28]<=16)) return NO;
                    p->points[1]=V2(v[26],v[27]);
                    p->points[2]=V2(v[28],0);
                }
                p->time=local; // travel speed is independent of the camera and water clock
            }
        }
        p->color = clampRgb(V3(v[9],v[10],v[11]));
        p->accent = clampRgb(V3(v[12],v[13],v[14]));
        p->seed = resolved
            ? (((uint32_t)v[18] >> 1) << 16) | ((uint32_t)v[15] & 65535u)
            : seed + (uint32_t)v[15]*0x7f4a7c15u;
        p->unit = 1.f / side;
        p->angle = v[4] * .01745329252f;
        if (p->kind==4 || p->kind==12 || p->kind==15 || p->kind==21) p->angle += fmodf(p->time,1.f)*6.283185307f;
        p->c = cosf(p->angle);
        p->s = sinf(p->angle);
        // Only Mercury and ribbon use span. Evaluate wave phase once per frame.
        p->span = p->kind==18 ? 1.5f*cosf(fmodf(p->time,1.f)*6.283185307f) :
                  .5f * (fabsf(p->c)*frame.width + fabsf(p->s)*frame.height) / side;
        if (p->kind==23) {
            p->span=p->alternate>=2 ? v[7] : sat(v[7]);
            if (p->alternate>=2) {
                // Eight unused XY pairs store a 4x4 reflection map, two RGB24 samples per pair.
                for (uint i=0;i<8;i++) {
                    float a=v[132+2*i],b=v[133+2*i];
                    if (!(a>=0 && a<=16777215.f && b>=0 && b<=16777215.f)) return NO;
                    p->points[56+i]=V2(a,b);
                }
            }
            p->time=0.f;
            p->stationary=true;
        }
        if (v[19]<0.f || v[19]>4.f || v[19]!=floorf(v[19])) return NO;
        p->blend=(uint)v[19];
        p->exposure=(uint)v[18] & 1u;
        if (p->exposure) {
            for (uint j=0;j<4;++j) {
                const float *sample=v+148+j*4;
                if (!(fabsf(sample[0])<=4.f && fabsf(sample[1])<=4.f &&
                      sample[2]>=0.f && sample[2]<=1e6f && fabsf(sample[3])<=1e6f)) return NO;
                MCPose *q=&p->shutter[j];
                q->x=sample[0]*frame.width;
                q->y=sample[1]*frame.height;
                q->size=sample[2]>0.f ? fmaxf(sample[2],.25f/side) : 0.f;
                q->angle=p->angle+(sample[3]-v[4])*.01745329252f;
                q->c=cosf(q->angle);
                q->s=sinf(q->angle);
                q->span=p->kind==13 ?
                    .5f*(fabsf(q->c)*frame.width+fabsf(q->s)*frame.height)/side : p->span;
            }
        }
        if (p->vertices) {
            // A crossing always touches the unpadded row. Distance only
            // affects coverage within the stroke and feather radius. Pad
            // using the smallest pose so that every exposure is covered.
            float r=p->size;
            if (p->exposure) for (uint n=0;n<4;n++) r=fminf(r,p->shutter[n].size);
            float pad=p->alternate>=2 ? .22f : .5f*(fmaxf(p->detail,p->unit/fmaxf(r,p->unit*.25f))
                         +(p->kind==23 ? p->width : 0.f))+.0001f;
            p->stripScale=32.f/fmaxf(.0001f,p->bounds.w-p->bounds.y);
            float y0=p->points[p->vertices-1].y;
            for (uint k=0;k<p->vertices;k++) {
                float y1=p->points[k].y;
                // Winding-neutral bridges connect the counters of compound glyphs.
                // They are topology, not bevels. Exclude both directions from the edge index.
                if (p->alternate>=2) {
                    float2 a=p->points[k?k-1:p->vertices-1],b=p->points[k];
                    bool bridge=false;
                    for (uint j=0;j<p->vertices && !bridge;j++) {
                        float2 c=p->points[j?j-1:p->vertices-1],d=p->points[j];
                        bridge=a.x==d.x && a.y==d.y && b.x==c.x && b.y==c.y;
                    }
                    if (bridge) {y0=y1;continue;}
                }
                int lo=(int)fmaxf(0.f,(fminf(y0,y1)-p->bounds.y-pad)*p->stripScale);
                int hi=(int)fminf(31.f,(fmaxf(y0,y1)-p->bounds.y+pad)*p->stripScale);
                for(int row=lo;row<=hi;row++) p->strips[row][k/32]|=1u<<(k%32);
                y0=y1;
            }
        }
    }
    return YES;
}

static const MCLayer *visibleMotion(MCFrame *frame, const MCLayer *params) {
    if (mcHasEffect(*frame,params)) return params;
    // Materialize all authored layer IDs before culling covered layers.
    for(uint i=frame->count-1;i>0;--i) {
        if(!params[i].blend && !params[i].exposure && params[i].kind<=1 && params[i].opacity==1.f && params[i].size>0.f) {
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
            if (!drawGPU(frame, visible, out, NULL)) {
                if (mcHasEffect(frame,visible)) return 0;
                drawCPU(frame, visible, out);
            }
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
                desc.fragmentFunction=[library newFunctionWithName:@"motion_optical_overlay"];
                if(desc.fragmentFunction) liveOptical=[library.device newRenderPipelineStateWithDescriptor:desc error:nil];
                desc.fragmentFunction=[library newFunctionWithName:@"motion_compute_overlay"];
                if(desc.fragmentFunction) liveCompute=[library.device newRenderPipelineStateWithDescriptor:desc error:nil];
                // This runs on the preparation worker. Never build the atlas
                // or compile a compute pipeline on the Program callback.
                if (live && producerWheelMSL[0]) (void)mcPrepareContact();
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
                                 uint32_t seed, float seconds, const float *layers, uint32_t count, uint32_t divisor) {
    if (!atomic_load(&liveReady) || !command || !target ||
        target.device != live.device || target.pixelFormat != MTLPixelFormatBGRA8Unorm) return;
    @try {
        MCLayer params[16] = {0};
        // Draw the timeline artwork in a bounded station mark. Preserve canvas aspect.
        if (divisor != 1 && divisor != 2 && divisor != 6) return;
        MCFrame frame = {(uint)target.width / divisor, (uint)target.height / divisor, count};
        if (!materialize(frame, seed, seconds, layers, params)) return;
        if (mcHasEffect(frame,params)) {
            mcEncodeEffect(frame,params,command,nil,target);
            return;
        }
        id<MTLBuffer> uniforms=[command.device newBufferWithBytes:params length:sizeof(MCLayer)*count
                                                          options:MTLResourceStorageModeShared];
        if (!uniforms) return;
        MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = target;
        pass.colorAttachments[0].loadAction = MTLLoadActionLoad;
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> encoder = [command renderCommandEncoderWithDescriptor:pass];
        uint32_t kinds=0;
        for(uint i=0;i<count;i++) kinds|=1u<<params[i].kind;
        BOOL tiled=liveOptical && !(kinds & ~MC_OPTICAL);
        [encoder setRenderPipelineState:tiled ? liveOptical : live];
        if(tiled) {
            uint16_t tiles[MC_TILES*MC_TILES]={0};
            shapeTiles(frame,params,tiles);
            [encoder setFragmentBytes:tiles length:sizeof(tiles) atIndex:2];
        }
        if (divisor > 1) [encoder setScissorRect:(MTLScissorRect){0,0,frame.width,frame.height}];
        [encoder setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
        [encoder setFragmentBuffer:uniforms offset:0 atIndex:1];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [encoder endEncoding];
    } @catch (NSException *exception) {
        NSLog(@"Motion overlay: %@", exception.reason);
    }
}

#include "fast_overlay.inc"
