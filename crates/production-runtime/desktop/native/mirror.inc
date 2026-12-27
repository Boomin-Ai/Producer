// One opt-in horizontal receiver per scene. Only moving meshes need a
// second draw. The distant streets and sky remain in the lighting probe.
static BOOL encodeMirror(NRGeometry *g, NRShot *shot, const NRInstance *instances,
                         id<MTLCommandBuffer> cmd, id<MTLTexture> __strong *color,
                         id<MTLTexture> __strong *depth, unsigned width, unsigned height) {
    shot->mirror=0;
    if(!g->mirrorSlot || !g->dynamicCasters)return YES;
    const NRInstance *receiver=&instances[g->mirrorSlot-1];
    if(fabsf(receiver->rotation.x)+fabsf(receiver->rotation.z)>.001f)return YES;
    float level=receiver->position.y+receiver->size.y*g->mirrorLocal;
    if(shot->eye.y<=level)return YES;
    __uint128_t visible=0;
    for(__uint128_t bits=g->dynamicCasters;bits;bits&=bits-1){
        unsigned i=firstCaster(bits);
        if(i+1==g->mirrorSlot)continue;
        const NRInstance *o=&instances[i];
        float r=simd_reduce_max(simd_abs(o->size.xyz))*g->radii[i];
        if(r>8 || o->position.y+r<=level || simd_distance(o->position.xyz,shot->eye.xyz)>26+r)continue;
        visible|=((__uint128_t)1)<<i;
    }
    if(!visible)return YES;
    unsigned w=(width+1)/2,h=(height+1)/2;
    if(!*color || !*depth || (*color).width!=w || (*color).height!=h){
        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
        d.usage=MTLTextureUsageRenderTarget|MTLTextureUsageShaderRead;
        d.storageMode=MTLStorageModePrivate;
        *color=[cmd.device newTextureWithDescriptor:d];
        d.pixelFormat=MTLPixelFormatDepth32Float;
        d.usage=MTLTextureUsageRenderTarget;
        if([cmd.device supportsFamily:MTLGPUFamilyApple1])d.storageMode=MTLStorageModeMemoryless;
        *depth=[cmd.device newTextureWithDescriptor:d];
        if(!*depth && d.storageMode==MTLStorageModeMemoryless){
            d.storageMode=MTLStorageModePrivate;
            *depth=[cmd.device newTextureWithDescriptor:d];
        }
        if(!*color || !*depth)return NO;
    }
    shot->mirror=(simd_float4){level,1,1.f/width,1.f/height};
    NRShot reflected=*shot;
    reflected.eye.y=2*level-shot->eye.y;
    reflected.forward.y*=-1;reflected.up.y*=-1;reflected.right.y*=-1;
    MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture=*color;
    pass.colorAttachments[0].loadAction=MTLLoadActionClear;
    pass.colorAttachments[0].clearColor=MTLClearColorMake(0,0,0,0);
    pass.colorAttachments[0].storeAction=MTLStoreActionStore;
    pass.depthAttachment.texture=*depth;
    pass.depthAttachment.loadAction=MTLLoadActionClear;
    pass.depthAttachment.clearDepth=1;
    pass.depthAttachment.storeAction=MTLStoreActionDontCare;
    id<MTLRenderCommandEncoder> enc=[cmd renderCommandEncoderWithDescriptor:pass];
    if(!enc)return NO;
    [enc setRenderPipelineState:g->mirrorPipeline];
    [enc setDepthStencilState:g->depthState];
    [enc setVertexBytes:&reflected length:sizeof(reflected) atIndex:1];
    [enc setFragmentBytes:&reflected length:sizeof(reflected) atIndex:1];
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
