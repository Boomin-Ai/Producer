// Camera-driven paging for large static clips. Preparation creates a private,
// unlinked archive from *validated* bytes, never from an author-provided path.
// A page is itself a complete vertex clip with local indices, in draw order.
// Metal retains encoded buffers until the command completes even on a seek.
#include <sys/mman.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>

@interface NRMeshSlab : NSObject {
@public
    off_t offset;
    NSUInteger bytes;
    NRIndexPage bounds;
    NSData *expectedHash; // Required for externally backed archives
    id<MTLBuffer> resident;
    uint64_t lastUse;
    uint64_t lastWarm;
    BOOL pending,speculative;
}
@end
@implementation NRMeshSlab
@end

@interface NRMeshStream : NSObject {
@public
    int fd;
    NSArray<NRMeshSlab *> *slabs;
    NSUInteger bytes,live,highWater,loads,evictions,prefetches;
    NSUInteger hits,skipped,cancelled,failed,waiting,ready;
    uint64_t lastPass,age;
}
@end
@implementation NRMeshStream
- (instancetype)init { if((self=[super init]))fd=-1;return self; }
- (void)dealloc { if(fd>=0)close(fd); }
@end

// Remap each block independently. Never split a triangle. The bounds use
// the same 1/8192 quantization and rest pose as the Metal vertex program.
static NSData *compactSlab(const uint32_t *h,unsigned first,unsigned count,NRIndexPage *bounds){
    const uint32_t *ix=h+4,*colors=ix+h[1];
    const int16_t *pose=(const int16_t *)(colors+h[0]);
    NSMutableData *scratch=[NSMutableData dataWithLength:(h[0]+count)*sizeof(uint32_t)];
    uint32_t *remap=scratch.mutableBytes,*order=remap+h[0];
    NSMutableData *out=[NSMutableData dataWithLength:16+count*4];
    uint32_t *p=out.mutableBytes;
    simd_float3 lo={INFINITY,INFINITY,INFINITY},hi=-lo;
    unsigned n=0;
    for(unsigned j=0;j<count;j++){
        unsigned src=ix[first+j];
        if(src>=h[0])return nil;
        if(!remap[src]){
            order[n++]=src;
            remap[src]=n;
            const int16_t *v=pose+8*src;
            simd_float3 a={v[0],v[1],v[2]};
            lo=simd_min(lo,a);hi=simd_max(hi,a);
        }
        p[4+j]=remap[src]-1;
    }
    p[0]=n;p[1]=count;p[2]=1;p[3]=h[3];
    [out increaseLengthBy:20*n];
    uint32_t *c=(uint32_t*)out.mutableBytes+4+count;
    int16_t *v=(int16_t *)(c+n);
    for(unsigned i=0;i<n;i++){
        c[i]=colors[order[i]];
        memcpy(v+8*i,pose+8*order[i],16);
    }
    *bounds=(NRIndexPage){(lo+hi)/16384.f,(hi-lo)/16384.f+.001f,0,count};
    return out;
}

static NRMeshStream *packMeshStream(id<MTLBuffer> clip) {
    const uint32_t *h=clip.contents;
    if(h[2]!=1 || h[1]<12288)return nil;
    NRMeshStream *stream=[NRMeshStream new];
    NSMutableArray *list=[NSMutableArray new];
    const size_t page=(size_t)getpagesize();
    NSString *path=[NSTemporaryDirectory() stringByAppendingPathComponent:@"producer-mesh.XXXXXX"];
    char file[PATH_MAX];
    if(![path getFileSystemRepresentation:file maxLength:sizeof(file)])return nil;
    stream->fd=mkstemp(file);
    if(stream->fd<0 || unlink(file))return nil;
    fcntl(stream->fd,F_SETFD,FD_CLOEXEC);
    for(unsigned i=0;i<h[1];i+=6144)@autoreleasepool {
        NRMeshSlab *slab=[NRMeshSlab new];
        NSData *data=compactSlab(h,i,MIN(6144,h[1]-i),&slab->bounds);
        if(!data)return nil;
        slab->offset=stream->bytes;
        slab->bytes=(data.length+page-1)/page*page;
        stream->bytes+=slab->bytes;
        // Avoid pathological expansion from repeated vertices. The original
        // immutable upload is always available if the archive cannot be built.
        if(stream->bytes>clip.length*2)return nil;
        size_t done=0;
        while(done<data.length){
            ssize_t written=pwrite(stream->fd,(const char*)data.bytes+done,data.length-done,slab->offset+done);
            if(written<0&&errno==EINTR)continue;
            if(written<=0)return nil;
            done+=written;
        }
        [list addObject:slab];
    }
    if(ftruncate(stream->fd,stream->bytes))return nil;
    stream->slabs=[list copy];
    return stream;
}

// History affects read-ahead only. A discontinuity or a seek always uses the
// current, exact frustum. Sweep the planes along the camera velocity rather
// than shifting them and accidentally missing the strip immediately ahead.
typedef struct { simd_float4 eye,forward; BOOL valid; } NRStreamHistory;
static NRFrustum meshLookahead(NRStreamHistory *history,NRShot shot,NRFrustum exact) {
    float dt=shot.eye.w-history->eye.w;
    simd_float3 step=shot.eye.xyz-history->eye.xyz;
    simd_float3 offset=0;
    float margin=12.f;
    if(history->valid && dt>=.001f && dt<=.125f &&
       simd_length_squared(step)<=dt*dt*600.f*600.f &&
       simd_dot(shot.forward.xyz,history->forward.xyz)>.9f){
        offset=step*(.42f/dt);
        offset*=fminf(1.f,160.f/fmaxf(1.f,simd_length(offset)));
        float turning=simd_length(shot.forward.xyz-history->forward.xyz)/dt;
        margin+=fminf(32.f,turning*12.f);
    }
    *history=(NRStreamHistory){shot.eye,shot.forward,YES};
    for(unsigned i=0;i<6;i++){
        exact.d[i]+=simd_length(exact.n[i])*margin+fmaxf(0.f,-simd_dot(exact.n[i],offset));
    }
    return exact;
}

// Only immutable, validated clips are admitted. Refuse an invalid extent
// before issuing any read, including an overflow at the end of the archive.
static BOOL meshRangeValid(NRMeshStream *stream,NRMeshSlab *slab){
    return stream->fd>=0 && slab->offset>=0 && slab->bytes>=16 &&
        slab->bytes<=1024*1024 && slab->bytes<=stream->bytes &&
        (uint64_t)slab->offset<=stream->bytes-slab->bytes &&
        slab->bounds.count && !(slab->bounds.count%3) &&
        slab->bounds.count<=(slab->bytes-16)/4;
}
static id<MTLBuffer> readMeshSlab(id<MTLDevice> device,NRMeshStream *stream,NRMeshSlab *slab){
    if(!meshRangeValid(stream,slab))return nil;
    id<MTLBuffer> copy=[device newBufferWithLength:slab->bytes options:MTLResourceStorageModeShared];
    if(!copy)return nil;
    size_t done=0;
    while(done<slab->bytes){
        ssize_t n=pread(stream->fd,(char *)copy.contents+done,slab->bytes-done,slab->offset+done);
        if(n<0 && errno==EINTR)continue;
        if(n<=0)return nil;
        done+=n;
    }
    if(slab->expectedHash &&
       (!validDiskSlab(copy.contents,slab->bytes,slab->expectedHash) ||
        ((const uint32_t *)copy.contents)[1]!=slab->bounds.count))return nil;
    return copy;
}

static id<MTLBuffer> mapMeshSlab(id<MTLDevice> device,NRMeshStream *stream,NRMeshSlab *slab){
    if(!meshRangeValid(stream,slab))return nil;
    size_t page=(size_t)getpagesize();
    if(slab->expectedHash || slab->bytes%page || slab->offset%page)return readMeshSlab(device,stream,slab);
    void *address=mmap(NULL,slab->bytes,PROT_READ|PROT_WRITE,MAP_PRIVATE,stream->fd,slab->offset);
    if(address==MAP_FAILED)return readMeshSlab(device,stream,slab);
    id<MTLBuffer> upload=[device newBufferWithBytesNoCopy:address length:slab->bytes
        options:MTLResourceStorageModeShared deallocator:^(void *p,NSUInteger size){munmap(p,size);}];
    if(!upload){
        upload=[device newBufferWithBytes:address length:slab->bytes options:MTLResourceStorageModeShared];
        munmap(address,slab->bytes);
    }
    return upload;
}

// One utility queue across both orientations and all active scenes. A
// draw never waits on the queue and rejected hints can retry next frame.
// The high word counts jobs, the low word counts bytes. Reserve both or none.
static dispatch_queue_t meshReadQueue(void){
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once,^{
        queue=dispatch_queue_create("dev.producer.mesh.read",
            dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL,QOS_CLASS_UTILITY,0));
    });
    return queue;
}
static uint64_t meshReservations;
static BOOL meshReserve(NSUInteger bytes){
    uint64_t old=__atomic_load_n(&meshReservations,__ATOMIC_RELAXED);
    if(bytes>4*1024*1024 || (old>>32)>=32 || (uint32_t)old>4*1024*1024-bytes)return NO;
    uint64_t next=old+(1ull<<32)+bytes;
    // Contention also defers this hint. Never spin on the playback thread.
    return __atomic_compare_exchange_n(&meshReservations,&old,next,NO,__ATOMIC_RELAXED,__ATOMIC_RELAXED);
}
static void meshRelease(NSUInteger bytes){
    __atomic_fetch_sub(&meshReservations,(1ull<<32)+bytes,__ATOMIC_RELAXED);
}

// All residency metadata is serialized by the archive lock. Never hold it
// across worker IO. A cold draw is allowed to win and use its own mapping.
static void meshPublish(NRMeshStream *s,NRMeshSlab *slab,id<MTLBuffer> buffer,BOOL speculative){
    slab->resident=buffer;
    slab->speculative=speculative;
    if(speculative)s->ready+=slab->bytes;
    s->live+=slab->bytes;
    s->loads++;
    s->highWater=MAX(s->highWater,s->live);
}
static void meshWarm(NRMeshStream *stream,NRMeshSlab *slab,id<MTLDevice> device){
    slab->lastWarm=stream->age;
    if(slab->resident || slab->pending || !device)return;
    if(stream->waiting+stream->ready+slab->bytes>1024*1024 || !meshReserve(slab->bytes)){
        stream->skipped++;
        return;
    }
    stream->waiting+=slab->bytes;
    stream->prefetches++;
    slab->pending=YES;
    __weak NRMeshStream *owner=stream;
    dispatch_async(meshReadQueue(),^{@autoreleasepool{
        NRMeshStream *s=owner;
        if(s){
            BOOL wanted;
            @synchronized(s){
                wanted=!slab->resident && s->age-slab->lastWarm<=4;
            }
            id<MTLBuffer> copy=wanted?readMeshSlab(device,s,slab):nil;
            @synchronized(s){
                slab->pending=NO;
                s->waiting-=slab->bytes;
                if(!wanted || slab->resident || s->age-slab->lastWarm>4)s->cancelled++;
                else if(copy)meshPublish(s,slab,copy,YES);
                else s->failed++;
            }
        }
        meshRelease(slab->bytes);
    }});
}

// Age once per pass, never once per instance. Under memory pressure retain
// the last paired draw. The command buffer retains any evicted GPU resource
// until completion. Never evict a slab used in this pass.
static void meshBeginPass(NRMeshStream *s,uint64_t pass){
    if(pass<=s->lastPass)return;
    s->lastPass=pass;
    s->age++;
    for(NRMeshSlab *slab in s->slabs){
        if(!slab->resident)continue;
        uint64_t age=s->age-(slab->speculative?slab->lastWarm:slab->lastUse);
        if(age<=(slab->speculative?6:s->live>8*1024*1024?2:12))continue;
        if(slab->speculative)s->ready-=slab->bytes;
        slab->speculative=NO;
        s->live-=slab->bytes;
        s->evictions++;
        slab->resident=nil;
    }
}
static BOOL drawMeshStream(NRMeshStream *stream,id<MTLRenderCommandEncoder> enc,
                           const NRInstance *instance,const NRFrustum *visible,const NRFrustum *nearby,uint64_t pass){
    BOOL bound=NO;
    @synchronized(stream){
        meshBeginPass(stream,pass);
        for(NRMeshSlab *slab in stream->slabs){
            if(!meshPageVisible(visible,instance,&slab->bounds)){
                if(meshPageVisible(nearby,instance,&slab->bounds))meshWarm(stream,slab,enc.device);
                continue;
            }
            slab->lastUse=stream->age;
            if(slab->speculative){
                stream->hits++;
                stream->ready-=slab->bytes;
                slab->speculative=NO;
            }
            if(!slab->resident){
                id<MTLBuffer> buffer=mapMeshSlab(enc.device,stream,slab);
                if(!buffer)return NO;
                meshPublish(stream,slab,buffer,NO);
            }
            if(!bound){
                [enc setVertexBytes:instance length:sizeof(*instance) atIndex:2];
                [enc setFragmentBytes:instance length:sizeof(*instance) atIndex:2];
                bound=YES;
            }
            [enc setVertexBuffer:slab->resident offset:0 atIndex:0];
            [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:slab->bounds.count
                             indexType:MTLIndexTypeUInt32 indexBuffer:slab->resident indexBufferOffset:16];
        }
    }
    return YES;
}

// Share an archive across both views where the native upload slots agree.
// Keep animated, rotated or driver-controlled clips on the instanced path.
static void prepareMeshStreams(NRGeometry *g,NSMutableDictionary *buffers,NSMutableDictionary *uploads){
    if(getenv("PRODUCER_DISABLE_MESH_STREAMING"))return;
    const NRInstance *objects=g->objects.bytes;
    const SGPlan *plan=g->plan.bytes;
    __uint128_t dynamic=g->dynamicCasters;
    if(g->dynamics)dynamic|=((const RBPlan *)g->dynamics.bytes)->moving;
    if(plan)for(unsigned i=0;i<plan->drivers;i++){
        const SGDriver *driver=&plan->driver[i];
        if(driver->field<=8)dynamic|=((__uint128_t)1)<<driver->object;
    }
    for(NSUInteger i=0;i<g->objects.length/sizeof(*objects);i++){
        if((dynamic>>i)&1 || objects[i].detail.z!=5 || simd_any(objects[i].rotation.xyz!=0))continue;
        id<MTLBuffer> buf=buffers[@(i)];
        if(!buf||buf.length<196608)continue;
        NSValue *key=[NSValue valueWithNonretainedObject:buf];
        NRMeshStream *stream=uploads[key];
        if(!stream){
            stream=packMeshStream(buf);
            if(!stream)continue;
            uploads[key]=stream;
        }
        g->streams[i]=stream;
        [buffers removeObjectForKey:@(i)];
        g->pages[i]=nil;
        g->coarse[i]=nil;
    }
}
