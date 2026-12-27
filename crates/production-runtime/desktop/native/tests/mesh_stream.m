// CPU regression test. Use a byte-backed Metal stand-in to make disk races,
// cancellation and seek fallback deterministic without submitting GPU work.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <CommonCrypto/CommonDigest.h>
#include <assert.h>
#include "../room.h"
#include "../geometry.inc"

@interface TestBytes : NSObject {
@public
    NSMutableData *data;
}
@end
@implementation TestBytes
- (void *)contents { return data.mutableBytes; }
- (NSUInteger)length { return data.length; }
@end

@interface TestEncoder : NSObject {
@public
    NSUInteger draws;
    id<MTLBuffer> buffer;
}
@end
@implementation TestEncoder
- (id<MTLDevice>)device { return (id)self; }
- (id<MTLBuffer>)newBufferWithLength:(NSUInteger)n options:(MTLResourceOptions)options {
    TestBytes *result=[TestBytes new];
    result->data=[NSMutableData dataWithLength:n];
    return (id)result;
}
- (void)setVertexBytes:(const void *)ptr length:(NSUInteger)length atIndex:(NSUInteger)index {}
- (void)setFragmentBytes:(const void *)ptr length:(NSUInteger)length atIndex:(NSUInteger)index {}
- (void)setVertexBuffer:(id<MTLBuffer>)value offset:(NSUInteger)offset atIndex:(NSUInteger)index {
    buffer=value;
}
- (void)drawIndexedPrimitives:(MTLPrimitiveType)type indexCount:(NSUInteger)count
                    indexType:(MTLIndexType)indexType indexBuffer:(id<MTLBuffer>)value
            indexBufferOffset:(NSUInteger)offset {
    assert(type==MTLPrimitiveTypeTriangle && count==3 && indexType==MTLIndexTypeUInt32);
    assert(buffer==value && offset==16);
    draws++;
}
@end

static NRMeshStream *fixture(void){
    NRMeshStream *s=[NRMeshStream new];
    NSString *tmp=[NSTemporaryDirectory() stringByAppendingPathComponent:@"mesh-regression.XXXXXX"];
    char name[PATH_MAX];
    assert([tmp getFileSystemRepresentation:name maxLength:sizeof(name)]);
    s->fd=mkstemp(name);
    assert(s->fd>=0 && unlink(name)==0);
    NRMeshSlab *p=[NRMeshSlab new];
    // A valid non-page-aligned length must never rely on mapping the file.
    uint32_t words[22]={3,3,1,30,0,1,2,0xffffffff,0xff888888,0xff444444};
    int16_t *vertices=(int16_t *)(words+10);
    vertices[8]=8192;vertices[17]=8192;
    vertices[6]=vertices[14]=vertices[22]=32767;
    p->bytes=sizeof(words);
    p->offset=getpagesize();
    p->bounds=(NRIndexPage){{.5f,.5f,0},{.5f,.5f,0},0,3};
    unsigned char hash[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(words,sizeof(words),hash);
    p->expectedHash=[NSData dataWithBytes:hash length:sizeof(hash)];
    assert(pwrite(s->fd,words,sizeof(words),p->offset)==sizeof(words));
    s->slabs=@[p];
    s->bytes=p->offset+p->bytes;
    return s;
}

static NSString *directoryHash(const void *header){
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(header,16384,digest);
    NSMutableString *text=[NSMutableString new];
    for(unsigned i=0;i<sizeof(digest);i++)[text appendFormat:@"%02x",digest[i]];
    return text;
}

static void checkDistrict(void){
    TestEncoder *enc=[TestEncoder new];
    NRMeshStream *source=fixture();
    NRMeshSlab *page=source->slabs.firstObject;
    uint32_t index[4096]={0},words[4096]={0};
    memcpy(index,"PWS1",4);
    index[1]=1;index[2]=32768;
    index[4]=16384;index[5]=16384;index[6]=3;index[7]=3;
    int16_t *b=(int16_t *)(index+8);
    b[3]=8192;b[4]=8192;
    assert(pread(source->fd,words,page->bytes,page->offset)==page->bytes);
    CC_SHA256(words,sizeof(words),(uint8_t *)(index+12));
    assert(pwrite(source->fd,index,sizeof(index),0)==sizeof(index));
    assert(pwrite(source->fd,words,sizeof(words),16384)==sizeof(words));
    NSString *digest=directoryHash(index);
    NRMeshStream *s=openDistrict(source->fd,digest);
    assert(s && s->slabs.count==1 && s->fd!=source->fd);
    NRMeshSlab *slab=s->slabs.firstObject;
    assert(mapMeshSlab(enc.device,s,slab));
    // A plausible index count in the directory must still match the page.
    slab->bounds.count=6;
    assert(!mapMeshSlab(enc.device,s,slab));
    slab->bounds.count=3;
    index[4]=0;
    assert(pwrite(source->fd,index,sizeof(index),0)==sizeof(index));
    assert(!openDistrict(source->fd,digest));
    assert(!openDistrict(source->fd,directoryHash(index)));
    close(source->fd);
    source->fd=-1;
    assert(mapMeshSlab(enc.device,s,slab));
    words[4]=3;
    uint8_t hash[32];CC_SHA256(words,sizeof(words),hash);
    assert(!validDiskSlab(words,sizeof(words),[NSData dataWithBytes:hash length:sizeof(hash)]));
}

static void checkCamera(void){
    NRStreamHistory history={0};
    NRShot shot={.right={1,0,0},.up={0,1,0},.forward={0,0,-1},.projection={1,1,.05f,100}};
    NRFrustum first=meshLookahead(&history,shot,meshFrustum(shot));
    assert(first.d[1]==112.f);
    shot.eye=(simd_float4){0,0,-10,.1};
    NRFrustum exact=meshFrustum(shot);
    NRFrustum next=meshLookahead(&history,shot,exact);
    assert(next.d[1]>exact.d[1]+50 && next.d[1]<exact.d[1]+56);
    for(int i=0;i<6;i++)assert(next.d[i]>=exact.d[i]);
    shot.eye.w=0; // reverse seek
    assert(meshLookahead(&history,shot,exact).d[1]==exact.d[1]+12);
    shot.eye.z=-5000;shot.eye.w=.01; // teleport
    exact=meshFrustum(shot);
    assert(meshLookahead(&history,shot,exact).d[1]==exact.d[1]+12);
}

static void checkBackpressure(void){
    for(int i=0;i<32;i++)assert(meshReserve(4096));
    assert(!meshReserve(4096));
    for(int i=0;i<32;i++)meshRelease(4096);
    for(int i=0;i<4;i++)assert(meshReserve(1024*1024));
    assert(!meshReserve(4096));
    for(int i=0;i<4;i++)meshRelease(1024*1024);
    assert(!__atomic_load_n(&meshReservations,__ATOMIC_RELAXED));
}

static void drain(void){
    dispatch_sync(meshReadQueue(),^{});
    assert(!__atomic_load_n(&meshReservations,__ATOMIC_RELAXED));
}

static void checkReads(void){
    NRMeshStream *s=fixture();
    NRMeshSlab *p=s->slabs.firstObject;
    TestEncoder *enc=[TestEncoder new];
    NRFrustum empty={.d={-1}},all={0};
    NRInstance instance={.size={1,1,1,0}};
    // A queued read executes even when the viewpoint is stationary. Repeated
    // instances in the view cannot schedule duplicates or advance the age.
    dispatch_suspend(meshReadQueue());
    for(int k=0;k<40;k++)assert(drawMeshStream(s,(id)enc,&instance,&empty,&all,1));
    assert(s->prefetches==1 && s->age==1 && s->waiting==p->bytes);
    dispatch_resume(meshReadQueue());
    drain();
    assert(s->ready==p->bytes && !s->waiting && p->resident && !enc->draws);
    assert(drawMeshStream(s,(id)enc,&instance,&all,&all,2));
    assert(!s->ready && s->hits==1 && s->loads==1 && enc->draws==1);
    for(int i=3;i<=15;i++)assert(drawMeshStream(s,(id)enc,&instance,&empty,&empty,i));
    assert(!p->resident && !s->live && s->evictions==1);
    // A seek into a queued page renders immediately, without waiting for IO
    // on the queue. The worker must not overwrite or double-charge the page.
    dispatch_suspend(meshReadQueue());
    assert(drawMeshStream(s,(id)enc,&instance,&empty,&all,16));
    assert(drawMeshStream(s,(id)enc,&instance,&all,&all,17));
    assert(enc->draws==2 && s->loads==2);
    dispatch_resume(meshReadQueue());
    drain();
    assert(!s->waiting && s->cancelled==1 && s->live==p->bytes && s->loads==2);
    // The original Metal bytes remain safe after the source changes. New
    // loads reject corrupted data and short reads, including on the worker.
    uint32_t invalid=999;
    assert(pwrite(s->fd,&invalid,sizeof(invalid),p->offset+16)==4);
    assert(((uint32_t *)enc->buffer.contents)[4]==0);
    assert(!mapMeshSlab(enc.device,s,p));
    for(int i=18;i<=30;i++)assert(drawMeshStream(s,(id)enc,&instance,&empty,&empty,i));
    assert(drawMeshStream(s,(id)enc,&instance,&empty,&all,31));
    drain();
    assert(s->failed==1 && !s->live && !s->waiting && !p->resident);
    assert(!drawMeshStream(s,(id)enc,&instance,&all,&all,32));
    assert(ftruncate(s->fd,p->offset+8)==0);
    assert(!mapMeshSlab(enc.device,s,p));
    p->offset=INT64_MAX;
    assert(!meshRangeValid(s,p));
}

static void checkCancellation(void){
    TestEncoder *enc=[TestEncoder new];
    NRFrustum empty={.d={-1}},all={0};
    NRInstance instance={.size={1,1,1,0}};
    dispatch_suspend(meshReadQueue());
    NRMeshStream *s=fixture();
    assert(drawMeshStream(s,(id)enc,&instance,&empty,&all,1));
    for(int i=2;i<=7;i++)assert(drawMeshStream(s,(id)enc,&instance,&empty,&empty,i));
    __weak NRMeshStream *released;
    @autoreleasepool{
        NRMeshStream *other=fixture();
        released=other;
        assert(drawMeshStream(other,(id)enc,&instance,&empty,&all,1));
    }
    assert(!released);
    dispatch_resume(meshReadQueue());
    drain();
    assert(s->cancelled==1 && !s->loads && !s->waiting);
}

int main(void){@autoreleasepool{
    checkDistrict();
    checkCamera();
    checkBackpressure();
    checkReads();
    checkCancellation();
    puts("Streaming lookahead, pressure, prefetch, seek, eviction, verification and teardown passed");
}}
