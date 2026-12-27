// A nonempty mask can have its first set bit in either 64-bit half.
static inline unsigned firstCaster(__uint128_t bits) {
    return (uint64_t)bits ? __builtin_ctzll((uint64_t)bits)
                          : 64u+__builtin_ctzll((uint64_t)(bits>>64));
}

// Render moving casters in a small, camera-local light volume. Reuse the
// attachment per output on its ordered command queue. The wide static map
// remains immutable, even when two views sample different camera poses.
static inline simd_float4 shadowAxis(simd_float3 axis,simd_float3 center,float span) {
    const float step=span/768.f;
    const float offset=rintf(simd_dot(axis,center)/step)*step;
    return simd_make_float4(axis/span,.5f-offset/span);
}

static BOOL encodeActorShadows(NRGeometry *g,NRShot *shot,const NRInstance *instances,
                               id<MTLCommandBuffer> cmd,id<MTLTexture> __strong *target) {
    if(!g->dynamicCasters)return YES;
    simd_float3 z=-simd_normalize(shot->sun.xyz);
    simd_float3 up=fabsf(z.y)>.99f?(simd_float3){0,0,1}:(simd_float3){0,1,0};
    simd_float3 x=simd_normalize(simd_cross(up,z)),y=simd_cross(z,x);
    simd_float3 center=shot->eye.xyz+shot->forward.xyz*10.f;
    __uint128_t visible=0;
    for(__uint128_t candidates=g->dynamicCasters;candidates;candidates&=candidates-1){
        unsigned i=firstCaster(candidates);
        simd_float3 delta=instances[i].position.xyz-center;
        float radius=simd_reduce_max(simd_abs(instances[i].size.xyz))*g->radii[i];
        if(fabsf(simd_dot(delta,x))<=16+radius && fabsf(simd_dot(delta,y))<=16+radius &&
           fabsf(simd_dot(delta,z))<=64+radius)visible|=((__uint128_t)1)<<i;
    }
    if(!visible)return YES;
    if(!*target){
        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatDepth16Unorm width:768 height:768 mipmapped:NO];
        d.storageMode=MTLStorageModePrivate;
        d.usage=MTLTextureUsageShaderRead|MTLTextureUsageRenderTarget;
        *target=[cmd.device newTextureWithDescriptor:d];
        if(!*target)return NO;
    }
    shot->actorU=shadowAxis(x,center,32.f);
    shot->actorV=shadowAxis(y,center,32.f);
    shot->actorZ=shadowAxis(z,center,128.f);
    NRShot light=*shot;
    light.shadowU=shot->actorU;light.shadowV=shot->actorV;light.shadowZ=shot->actorZ;
    MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
    pass.depthAttachment.texture=*target;
    pass.depthAttachment.clearDepth=1;
    pass.depthAttachment.loadAction=MTLLoadActionClear;
    pass.depthAttachment.storeAction=MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc=[cmd renderCommandEncoderWithDescriptor:pass];
    if(!enc)return NO;
    [enc setRenderPipelineState:g->shadowPipeline];
    [enc setDepthStencilState:g->depthState];
    [enc setDepthBias:2.f slopeScale:1.4f clamp:.002f];
    [enc setVertexBytes:&light length:sizeof(light) atIndex:1];
    while(visible){
        unsigned i=firstCaster(visible);
        visible&=visible-1;
        id<MTLBuffer> clip=g->imported[@(i)];
        [enc setVertexBuffer:clip offset:0 atIndex:0];
        [enc setVertexBytes:&instances[i] length:sizeof(NRInstance) atIndex:2];
        [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:((const uint32_t*)clip.contents)[1]
                         indexType:MTLIndexTypeUInt32 indexBuffer:clip indexBufferOffset:16];
    }
    [enc endEncoding];
    return YES;
}
