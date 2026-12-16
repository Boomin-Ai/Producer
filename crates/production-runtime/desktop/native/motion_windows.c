#include <math.h>
#include <stdint.h>
#include <string.h>
typedef float float2 __attribute__((ext_vector_type(2)));
typedef float float3 __attribute__((ext_vector_type(3)));
typedef float float4 __attribute__((ext_vector_type(4)));
typedef unsigned char uchar4 __attribute__((ext_vector_type(4)));
typedef unsigned int uint;
#define BOOL int
#define YES 1
#define NO 0
#define MIN(a,b) ((a)<(b)?(a):(b))
#define V2(x,y) ((float2){x,y})
#define V3(x,y,z) ((float3){x,y,z})
#define V4(x,y,z,w) ((float4){x,y,z,w})
#define RGB(c) ((float3){c,c,c})
#define BYTE4(x,y,z,w) ((uchar4){x,y,z,w})
#define dot(a,b) ((a).x*(b).x+(a).y*(b).y)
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


#include "motion_materialize.inc"
int producer_motion_render(const char *source,uint width,uint height,uint seed,float seconds,
                           const float *layers,uint count,uint8_t *out) {
    MCFrame frame={width,height,count};
    MCLayer params[16]={0};
    if(!out || !materialize(frame, seed, seconds, layers, params)) return 0;
    const MCLayer *visible=visibleMotion(&frame,params);
    for(uint y=0;y<height;y++) for(uint x=0;x<width;x++){
        float4 pixel=V4(0,0,0,0);
        for(uint k=0;k<frame.count;k++)
            pixel=mcLayer(pixel,V2(x+.5f,y+.5f),visible+k);
        uchar4 rgba=mcFinal(pixel);
        memcpy(out+4*(y*width+x),&rgba,4);
    }
    return 1;
}
