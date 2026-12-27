// Dedicated optimized translation unit. Geometry resources are private to
// this pass, but the camera evaluator and built-in mesh pipeline are shared.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <simd/simd.h>
#import <math.h>
#include "room.h"
#define NRGeometry NRWorldGeometry
#define NRMeshSlab NRWorldMeshSlab
#define NRMeshStream NRWorldMeshStream
#include "geometry.inc"
#define NR_WORLD_SOFTWARE 1
#include "geometry.metal"
#include "motion_world.inc"

// Same limited-range matrix as the private NV12 surface. Convert at the
// source size, once per world input, never with an extra decoder process.
void producer_world_input(const uint8_t *src, uint32_t w, uint32_t h, uint8_t *dst) {
    const uint8_t *uv=src+(size_t)w*h;
    for(uint32_t y=0;y<h;y++) {
        for(uint32_t x=0;x<w;x++) {
            size_t c=(y/2)*w+(x&~1u);
            int u=uv[c]-128,v=uv[c+1]-128,l=298*((int)src[y*w+x]-16)+128;
            uint8_t *p=dst+4*(y*w+x);
            p[0]=(uint8_t)MIN(255,MAX(0,(l+409*v)>>8));
            p[1]=(uint8_t)MIN(255,MAX(0,(l-100*u-208*v)>>8));
            p[2]=(uint8_t)MIN(255,MAX(0,(l+516*u)>>8));
            p[3]=255;
        }
    }
}
