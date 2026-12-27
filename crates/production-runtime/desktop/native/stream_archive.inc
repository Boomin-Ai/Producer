// Indexed on-disk static geometry. An authenticated directory carries page
// digests and bounds. Verify each requested page before Metal can index it.
#include <CommonCrypto/CommonDigest.h>
#include <sys/stat.h>
#include <unistd.h>
static BOOL validDiskSlab(const void *bytes,NSUInteger len,NSData *digest){
    if(len<16 || len>163840 || digest.length!=32)return NO;
    unsigned char hash[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(bytes,(CC_LONG)len,hash);
    if(memcmp(hash,digest.bytes,sizeof hash))return NO;
    const uint32_t *h=bytes;
    if(h[0]<3 || h[0]>6144 || !h[1] || h[1]>6144 || h[1]%3 || h[2]!=1 || h[3]!=30 ||
       16+4*h[1]+20*h[0]>len)return NO;
    for(unsigned i=0;i<h[1];++i)if(h[4+i]>=h[0])return NO;
    return YES;
}

#include "mesh_stream.inc"

static NRMeshStream *openDistrict(int fd,NSString *directory){
    if(fd<0 || ![directory isKindOfClass:NSString.class] || directory.length!=64)return nil;
    struct stat st;
    if(fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_size<32768 || st.st_size>(32<<20))return nil;
    uint32_t header[4096];
    if(pread(fd,header,sizeof header,0)!=sizeof header || memcmp(header,"PWS1",4) ||
       !header[1] || header[1]>255 || header[2]!=st.st_size)return nil;
    unsigned char hash[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(header,sizeof header,hash);
    NSMutableString *hex=[NSMutableString new];
    for(unsigned i=0;i<sizeof hash;++i)[hex appendFormat:@"%02x",hash[i]];
    if(![directory isEqual:hex])return nil;
    NRMeshStream *stream=[NRMeshStream new];
    stream->fd=fcntl(fd,F_DUPFD_CLOEXEC,0);
    if(stream->fd<0)return nil;
    stream->bytes=(NSUInteger)st.st_size;
    NSUInteger next=sizeof header;
    NSMutableArray *slabs=[NSMutableArray new];
    for(unsigned n=0;n<header[1];n++){
        const uint32_t *p=header+4+n*16;
        if(p[0]!=next || !p[1] || p[1]%16384 || p[1]>163840 || next+p[1]>stream->bytes ||
            !p[2] || p[2]>6144 || p[2]%3 || !p[3] || p[3]>6144 || 16+p[2]*4+p[3]*20>p[1])return nil;
        NRMeshSlab *slab=[NRMeshSlab new];
        slab->offset=next;slab->bytes=p[1];next+=p[1];
        const int16_t *bounds=(const int16_t *)(p+4);
        simd_float3 lo={bounds[0],bounds[1],bounds[2]},hi={bounds[3],bounds[4],bounds[5]};
        if(simd_any(lo>hi))return nil;
        slab->bounds=(NRIndexPage){(lo+hi)/16384.f,(hi-lo)/16384.f+.001f,0,p[2]};
        slab->expectedHash=[NSData dataWithBytes:p+8 length:32];
        [slabs addObject:slab];
    }
    if(next!=stream->bytes)return nil;
    stream->slabs=[slabs copy];
    return stream;
}
