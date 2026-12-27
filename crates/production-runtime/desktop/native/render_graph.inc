// Prepared only on the control lane. Scratch targets belong to a renderer and
// its command queue; preview and program never share writable graph textures.
#include "geometry.inc"

@interface NRFragmentPass : NSObject {
@public
    id<MTLRenderPipelineState> pipeline;
    NRGeometry *geometry;
    NRStreamHistory streamHistory[2];
    uint32_t width,height;
    uint64_t groups;
    int32_t inputs[2];
    float params[4];
}
@end
@implementation NRFragmentPass
@end

@interface NRVisualResources : NSObject
@property(nonatomic,copy) NSArray<id<MTLTexture>> *images;
@property(nonatomic,copy) NSArray<NRFragmentPass*> *passes;
@end
@implementation NRVisualResources
@end

// Resolve the same sources encodeGraphs can sample, before mapping any
// CoreVideo planes. Include intermediate passes, masked layer captures, and
// operator-positioned video drawn over a terminal graph.
static unsigned liveInputMask(const NRDraw *draws,size_t count,NRVisualResources *resources) {
    unsigned direct=0, graph=0;
    uint64_t groups=0;
    BOOL terminal=NO;
    for(size_t i=0;i<count;i++) {
        const NRDraw *d=draws+i;
        if(d->kind==1 && d->source<8) direct |= 1u<<d->source;
        if(d->kind!=4 && d->kind!=5)continue;
        if(d->reserved>d->source || d->source>=resources.passes.count)return 0xffu;
        if(d->kind==5){
            terminal=YES;
            if(d->group && d->group<64)groups |= 1ull<<d->group;
        }
        for(uint32_t slot=d->reserved;slot<=d->source;slot++) {
            NRFragmentPass *pass=resources.passes[slot];
            if(pass->groups){groups |= pass->groups;continue;}
            for(int k=0;k<2;k++){
                int idx=pass->inputs[k];
                if(idx>=0 && idx<8)graph |= ((uint32_t)d->accent[1]) & (1u<<idx);
            }
        }
    }
    if(!terminal)return direct | graph;
    for(size_t i=0;i<count;i++){
        const NRDraw *d=draws+i;
        if(d->kind==1 && d->source<8 &&
           (d->group==UINT32_MAX || (d->group<64 && (groups & (1ull<<d->group)))))
            graph |= 1u<<d->source;
    }
    return graph;
}

static id<MTLRenderPipelineState> fragmentPipeline(id<MTLDevice> device,NSString *source,
                                                    NSString *entry,NSError **error) {
    static NSCache *cache;
    static dispatch_once_t once;
    dispatch_once(&once,^{cache=[NSCache new];cache.countLimit=128;});
    NSArray *key=@[@(device.registryID),source,entry];
    id<MTLRenderPipelineState> cached=[cache objectForKey:key];
    if(cached)return cached;
    NSString *vertex=@"\nusing namespace metal;\nvertex float4 producer_fullscreen(uint i [[vertex_id]]) {"
        "return float4(i==1?3.0:-1.0,i==2?3.0:-1.0,0.0,1.0);}";
    id<MTLLibrary> library=[device newLibraryWithSource:[source stringByAppendingString:vertex] options:nil error:error];
    if(!library)return nil;
    MTLRenderPipelineDescriptor *descriptor=[MTLRenderPipelineDescriptor new];
    descriptor.vertexFunction=[library newFunctionWithName:@"producer_fullscreen"];
    descriptor.fragmentFunction=[library newFunctionWithName:entry];
    descriptor.colorAttachments[0].pixelFormat=MTLPixelFormatBGRA8Unorm;
    if(!descriptor.vertexFunction||!descriptor.fragmentFunction)return nil;
    cached=[device newRenderPipelineStateWithDescriptor:descriptor error:error];
    if(cached)[cache setObject:cached forKey:key];
    return cached;
}

// Both orientations share immutable pipelines on this room's device. Cache
// failures too, so a shader error leaves the normal clear and live layers
// available without retrying compilation on every frame.
typedef struct { const float *uniforms; BOOL resonance; } NRWorld;
static BOOL prepareWorld(NRRoom *r,const char *source,BOOL resonance) {
    @synchronized(r->_undertowGate) {
        id<MTLRenderPipelineState> __strong *stages = resonance ? r->_resonance : r->_undertow;
        BOOL *attempted = resonance ? &r->_resonanceAttempted : &r->_undertowAttempted;
        if(*attempted)return stages[2]!=nil;
        *attempted=YES;
        NSError *error=nil;
        NSString *code=source ? [NSString stringWithUTF8String:source] : nil;
        id<MTLLibrary> library=code ? [r->_device newLibraryWithSource:code options:nil error:&error] : nil;
        NSArray<NSString *> *names=resonance ? @[@"res_hall",@"res_stage",@"res_glow"] : @[@"ocean",@"medusa",@"snow"];
        for(NSUInteger i=0; library && i<names.count; ++i) {
            MTLRenderPipelineDescriptor *p=[MTLRenderPipelineDescriptor new];
            p.label=names[i];
            p.vertexFunction=[library newFunctionWithName:[names[i] stringByAppendingString:@"_vertex"]];
            p.fragmentFunction=[library newFunctionWithName:[names[i] stringByAppendingString:@"_fragment"]];
            if(!p.vertexFunction || !p.fragmentFunction)break;
            MTLRenderPipelineColorAttachmentDescriptor *color=p.colorAttachments[0];
            color.pixelFormat=MTLPixelFormatBGRA8Unorm;
            color.blendingEnabled=i!=0;
            color.sourceRGBBlendFactor=color.sourceAlphaBlendFactor=MTLBlendFactorOne;
            color.destinationRGBBlendFactor=color.destinationAlphaBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
            if(resonance && i==2){
                color.destinationRGBBlendFactor=MTLBlendFactorOne;
                color.sourceAlphaBlendFactor=MTLBlendFactorZero;
                color.destinationAlphaBlendFactor=MTLBlendFactorOne;
            }
            stages[i]=[r->_device newRenderPipelineStateWithDescriptor:p error:&error];
            if(!stages[i])break;
        }
        if(!stages[2])NSLog(@"Motion world unavailable: %@",error.localizedDescription ?: @"missing shader function");
        return stages[2]!=nil;
    }
}

// Same render target and encoder as the live cameras. The two small inline
// bindings are valid for all three draws and copied before returning to Rust.
static void encodeUndertow(NRRoom *r,id<MTLRenderCommandEncoder> encoder,const float *school) {
    NSUInteger count=isfinite(school[11]) ? (NSUInteger)fminf(16,fmaxf(1,school[11])) : 1;
    [encoder setVertexBytes:school length:36*sizeof(simd_float4) atIndex:0];
    [encoder setFragmentBytes:school length:36*sizeof(simd_float4) atIndex:0];
    [encoder setRenderPipelineState:r->_undertow[0]];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [encoder setRenderPipelineState:r->_undertow[1]];
    // Quads per medusa in undertow.metal: strands, glow, then bell.
    const NSUInteger vertices=6*(34*64 + 1 + 96*20);
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:vertices instanceCount:count];
    [encoder setRenderPipelineState:r->_undertow[2]];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:7000];
}

static void encodeResonance(NRRoom *r,id<MTLRenderCommandEncoder> encoder,const float *data) {
    [encoder setVertexBytes:data length:36*sizeof(simd_float4) atIndex:0];
    [encoder setFragmentBytes:data length:36*sizeof(simd_float4) atIndex:0];
    [encoder setRenderPipelineState:r->_resonance[0]];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [encoder setRenderPipelineState:r->_resonance[1]];
    // An authored world uses seven four-vector layer records. Encode only
    // occupied instances. Mirrors precede the entire stack to preserve order.
    if (data[31] > 0) {
        unsigned layers=(unsigned)fminf(7,data[31]);
        for (unsigned pass=0;pass<2;++pass) {
            if (!pass && data[26]<=0) continue;
            for (unsigned i=0;i<layers;++i) {
                const float *layer=data+32+16*i;
                unsigned count=(unsigned)fminf(800,fmaxf(1,layer[1]));
                unsigned pieces=layer[0]==4 ? 10 : layer[0]==6 ? 4 : 1;
                [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0
                    vertexCount:6*pieces instanceCount:count baseInstance:(pass*7+i)*800];
            }
        }
    } else {
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:6144];
    }
    [encoder setRenderPipelineState:r->_resonance[2]];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:1024];
}
static BOOL encodeLayers(NRRoom *r,id<MTLCommandBuffer> command,id<MTLTexture> target,
                         uint64_t groups,BOOL overlay,const NRDraw *draws,size_t count,NRVisualResources *resources,
                         id<MTLTexture> __strong *live,id<MTLTexture> __strong *graphOutputs,id<MTLTexture> djTitle, NRRehearsalTiming *profile, int profileSlot, const NRWorld *school) {
    uint32_t w=(uint32_t)target.width,h=(uint32_t)target.height;
    MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture=target;
    pass.colorAttachments[0].loadAction=overlay?MTLLoadActionLoad:MTLLoadActionClear;
    pass.colorAttachments[0].storeAction=MTLStoreActionStore;
    pass.colorAttachments[0].clearColor=groups?MTLClearColorMake(0,0,0,0):MTLClearColorMake(.018,.027,.038,1);
        if(profile) [profile attach:pass kind:@"layers" slot:profileSlot];
        NSArray *text=resources.images;
        id<MTLRenderCommandEncoder> encoder=[command renderCommandEncoderWithDescriptor:pass];if(!encoder)return NO;
        if(school){
            if(school->resonance)encodeResonance(r,encoder,school->uniforms);
            else encodeUndertow(r,encoder,school->uniforms);
        }
        id<MTLRenderPipelineState> bound = r->_pipeline;
        [encoder setRenderPipelineState:bound];
        [encoder setFragmentTexture:r->_white atIndex:0];
        for(size_t i=0;i<count;i++) {
            NRDraw d=draws[i];
            // Group UINT32_MAX is outside all authored layer masks. The
            // unmasked overlay pass contains only operator-positioned video.
            if(overlay && !groups && (d.kind!=1 || d.group!=UINT32_MAX))continue;
            if(d.kind==6 || d.kind==5 || (groups && (d.group>=64 || !(groups & (1ull << d.group)))))continue;id<MTLTexture> texture=nil;
            if(d.kind==1){if(d.source>=8||!live[d.source])continue;texture=live[d.source];}
            if(d.kind==1 && d.reserved==1){
                float boxW=d.rect[2]*w, boxH=d.rect[3]*h;
                float fit=fminf(boxW/texture.width,boxH/texture.height);
                float fitW=texture.width*fit,fitH=texture.height*fit;
                d.rect[0]+=(boxW-fitW)/(2*w); d.rect[1]+=(boxH-fitH)/(2*h);
                d.rect[2]=fitW/w; d.rect[3]=fitH/h;
                d.metrics[1]=fitW; d.metrics[2]=fitH;
            }
            if(d.kind==2 && d.source==UINT32_MAX){
                if(!djTitle)continue;
                texture=djTitle;
            } else if(d.kind==2||d.kind==3){
                if(d.source>=text.count)continue;
                texture=text[d.source];
            }
            if(d.kind==4){
                if(d.source>=64 || !graphOutputs[d.source])continue;
                texture=graphOutputs[d.source];d.kind=3;
                // The graph consumed stageLook. Its output is already shaded.
                memset(d.clip_grade,0,sizeof(d.clip_grade));
            }
            // Plain live frames and RGBA surfaces share the exact texture, mask and opacity path.
            BOOL blit = (d.kind == 1 || d.kind == 3) && r->_cameraBlit && d.material[0] == 0 &&
                d.surface[1] == 0 && d.metrics[3] == 0 && d.clip_grade[0] == 0 &&
                d.clip_grade[1] == 0 && d.clip_grade[2] == 0 && d.clip_grade[3] == 0;
            id<MTLRenderPipelineState> pipeline = blit ? r->_cameraBlit : r->_pipeline;
            if (pipeline != bound) {
                [encoder setRenderPipelineState:pipeline];
                bound = pipeline;
            }
            [encoder setVertexBytes:&d length:sizeof(d) atIndex:0];[encoder setFragmentBytes:&d length:sizeof(d) atIndex:0];
            if(texture)[encoder setFragmentTexture:texture atIndex:0];
            [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
        }
        [encoder endEncoding];
    return YES;
}

static BOOL encodeGraphs(NRRoom *r,id<MTLCommandBuffer> command,uint32_t output,id<MTLTexture> destination,
                         const NRDraw *draws,size_t count,NRVisualResources *resources,
                         id<MTLTexture> __strong *live, id<MTLTexture> __strong *results,id<MTLTexture> djTitle, NRRehearsalTiming *profile, const NRWorld *school,id<MTLTexture> audienceMember) {
    @synchronized(r->_commitGate[output]) {
        if(output==0)r->_quality.paired=atomic_load(&r->_quality.desired);
        unsigned tier=r->_privatePreview?0:r->_quality.paired;
        BOOL explicitOutput=NO, movedVideo=NO;
        uint32_t cueGroup=0;
        for(size_t i=0;i<count;i++){
            const NRDraw *draw=&draws[i];
            if(draw->kind==1 && draw->group==UINT32_MAX)movedVideo=YES;
            if(draw->kind!=4 && draw->kind!=5)continue;
            if(draw->kind==5){explicitOutput=YES;cueGroup=draw->group;}
            if(draw->reserved>draw->source || draw->source>=resources.passes.count)return NO;
            NRCameraBasis basis=graphCameraBasis(draw);
            for(uint32_t slot=draw->reserved;slot<=draw->source;slot++){
                NRFragmentPass *p=resources.passes[slot];
                BOOL final=draw->kind==5 && slot==draw->source;
                // Only intermediate geometry. Source video, text, grading,
                // and the final output retain the requested pixel dimensions.
                unsigned scale=(!final && p->geometry && p->width>=256 && p->height>=256)?tier:0;
                unsigned rw=qualityExtent(p->width,scale),rh=qualityExtent(p->height,scale);
                id<MTLTexture> target=final?destination:r->_graphSurfaces[output][slot];
                if(!target || target.width!=rw || target.height!=rh){
                    if(final)return NO;
                    MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:rw height:rh mipmapped:NO];
                    d.storageMode=MTLStorageModePrivate;d.usage=MTLTextureUsageRenderTarget|MTLTextureUsageShaderRead;
                    target=[r->_device newTextureWithDescriptor:d];
                    if(!target)return NO;
                    r->_graphSurfaces[output][slot]=target;
                }
                if(p->groups) {
                    if(!encodeLayers(r,command,target,p->groups,NO,draws,count,resources,live,results,djTitle,profile,(int)slot,NULL))return NO;
                    results[slot]=target;
                    continue;
                }
                MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
                pass.colorAttachments[0].texture=target;
                if(p->geometry) {
                    id<MTLTexture> depth=r->_graphDepth[output];
                    if(!depth || depth.width!=rw || depth.height!=rh){
                        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatDepth32Float width:rw height:rh mipmapped:NO];
                        d.storageMode=MTLStorageModePrivate;d.usage=MTLTextureUsageRenderTarget;
                        // This attachment is cleared and discarded in one pass.
                        // Tile-local depth avoids a full-frame private allocation.
                        if([r->_device supportsFamily:MTLGPUFamilyApple1])d.storageMode=MTLStorageModeMemoryless;
                        depth=[r->_device newTextureWithDescriptor:d];
                        if(!depth && d.storageMode==MTLStorageModeMemoryless){
                            d.storageMode=MTLStorageModePrivate;
                            depth=[r->_device newTextureWithDescriptor:d];
                        }
                        if(!depth)return NO;
                        r->_graphDepth[output]=depth;
                    }
                    pass.depthAttachment.texture=depth;
                    pass.depthAttachment.loadAction=MTLLoadActionClear;
                    pass.depthAttachment.clearDepth=1;
                    pass.depthAttachment.storeAction=MTLStoreActionDontCare;
                    pass.colorAttachments[0].loadAction=MTLLoadActionClear;
                    pass.colorAttachments[0].clearColor=MTLClearColorMake(0,0,0,0);
                } else pass.colorAttachments[0].loadAction=MTLLoadActionDontCare;
                pass.colorAttachments[0].storeAction=MTLStoreActionStore;
                NRShot shot;
                NRInstance scratch[NR_GEOMETRY_OBJECTS];
                const NRInstance *obj=NULL;
                if(p->geometry){
                    shot=graphShot(p->geometry,(float)p->width/p->height,draw,basis);
                    obj=sampleSceneGraph(p->geometry,&shot,scratch);
                    if(!encodeActorShadows(p->geometry,&shot,obj,command,&r->_graphActorShadow[output]))return NO;
                    if(!encodeMirror(p->geometry,&shot,obj,command,&r->_graphMirror[output],&r->_graphMirrorDepth[output],rw,rh))return NO;
                }
                if(profile) [profile attach:pass kind:p->geometry ? @"geometry" : @"fragment" slot:(int)slot];
                id<MTLRenderCommandEncoder> enc=[command renderCommandEncoderWithDescriptor:pass];
                if(!enc)return NO;
                [enc setRenderPipelineState:p->pipeline];
                [enc setFragmentSamplerState:r->_graphSampler atIndex:0];
                for(int k=0;k<2;k++){
                    int idx=p->inputs[k];
                    id<MTLTexture> tex=nil;
                    if(idx<=-2) {
                        // A session-only member temporarily replaces this exact
                        // image input. The authored texture remains immutable.
                        size_t fallback=-(idx+2);
                        tex=audienceMember ?: (fallback<resources.images.count ? resources.images[fallback] : nil);
                    } else if(idx>=0 && idx<8 && (((uint32_t)draw->accent[1])&(1u<<idx)))tex=live[idx];
                    else if(idx>=8 && idx<136 && (size_t)(idx-8)<resources.images.count)tex=resources.images[idx-8];
                    else if(idx>=136 && idx-136<(int)slot)tex=results[idx-136];
                    [enc setFragmentTexture:(tex?:r->_graphEmpty) atIndex:k];
                }
                if(p->geometry) {
                    NRGeometry *g=p->geometry;
                    [enc setDepthStencilState:g->depthState];
                    [enc setVertexBuffer:g->grid offset:0 atIndex:0];
                    [enc setVertexBytes:&shot length:sizeof(shot) atIndex:1];
                    [enc setFragmentBytes:&shot length:sizeof(shot) atIndex:1];
                    [enc setFragmentTexture:(g->environment ?: r->_graphEmpty) atIndex:2];
                    if(g->shadow){
                        [enc setFragmentTexture:g->shadow atIndex:3];
                        [enc setFragmentTexture:(r->_graphActorShadow[output] ?: g->shadow) atIndex:5];
                        [enc setFragmentTexture:(shot.mirror.y>0 ? r->_graphMirror[output] : r->_graphEmpty) atIndex:6];
                        [enc setFragmentTexture:(g->lamps ?: r->_graphEmpty) atIndex:4];
                    }
                    NSUInteger count=g->objects.length/sizeof(*obj);
                    const NRInstance *all=obj;
                    NRFrustum frustum=meshFrustum(shot);
                    NRFrustum upcoming;
                    static uint64_t streamSerial;
                    uint64_t streamPass=__atomic_add_fetch(&streamSerial,1,__ATOMIC_RELAXED);
                    @synchronized(p){
                        upcoming=meshLookahead(&p->streamHistory[output],shot,frustum);
                    }
                    // Keep draw order stable. Only batch adjacent matching topology.
                    for(NSUInteger n=0;n<count;){
                        const NRInstance *first=all+n;
                        if(g->streams[n]){
                            if(!drawMeshStream(g->streams[n],enc,first,&frustum,&upcoming,streamPass)){
                                [enc endEncoding];return NO;
                            }
                            n++;
                            continue;
                        }
                        NSData *pages=g->pages[n];
                        id<MTLBuffer> imported=g->imported[@(n)],lod=nil;
                        NRInstance batch[32];unsigned used=0;
                        do{
                            obj=all+n;
                            if(!graphMeshVisible(shot,obj,g->radii[n])){n++;continue;}
                            float size=simd_reduce_max(obj->size.xyz),radius=g->radii[n]*size;
                            BOOL hidden=NO;
                            if(radius>0)for(unsigned j=0;j<count;j++){
                                if(hiddenByPanel(shot,obj->position.xyz,radius,all+j)){hidden=YES;break;}
                            }
                            if(hidden){n++;continue;}
                            id<MTLBuffer> choice=nil;
                            if(g->coarse[n] && !r->_privatePreview && r->_quality.mode!=NRCinema){
                                float distance=simd_dot(obj->position.xyz-shot.eye.xyz,shot.forward.xyz)-radius;
                                float threshold=(r->_quality.mode==NRStudio?.65f:1.2f)+tier*.55f;
                                if(distance>0 && g->detailDiameter[n]*size*shot.projection.y*rh*.5f < distance*threshold)
                                    choice=g->coarse[n];
                            }
                            if(used && choice!=lod)break;
                            lod=choice;batch[used++]=*obj;n++;
                        }while(n<count && !g->streams[n] && used<32 && all[n].detail.z==first->detail.z && g->imported[@(n)]==imported);
                        if(!used)continue;
                        [enc setVertexBytes:batch length:sizeof(*obj)*used atIndex:2];
                        [enc setFragmentBytes:batch length:sizeof(*obj)*used atIndex:2];
                        [enc setVertexBuffer:(imported ?: g->grid) offset:0 atIndex:0];
                        if(imported){
                            if(pages && used==1 && !lod && simd_all(batch[0].rotation.xyz==0)){
                                const NRIndexPage *ranges=pages.bytes;
                                unsigned total=pages.length/sizeof(*ranges),begin=0,length=0;
                                for(unsigned i=0;i<=total;i++){
                                    if(i<total){
                                        if(meshPageVisible(&frustum,batch,ranges+i)){
                                            if(!length)begin=ranges[i].start;
                                            length+=ranges[i].count;
                                            continue;
                                        }
                                    }
                                    if(length)[enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:length
                                        indexType:MTLIndexTypeUInt32 indexBuffer:imported indexBufferOffset:16+begin*4 instanceCount:1];
                                    length=0;
                                }
                            }else if(first->detail.z==5){
                                [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle
                                    indexCount:lod?lod.length/4:((const uint32_t *)imported.contents)[1]
                                    indexType:MTLIndexTypeUInt32 indexBuffer:(lod?:imported) indexBufferOffset:lod?0:16 instanceCount:used];
                            }else [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:imported.length/64 instanceCount:used];
                            continue;
                        }
                        BOOL flat=first->detail.z>=2;
                        [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle indexCount:flat?6:g->indexCount indexType:MTLIndexTypeUInt16 indexBuffer:g->indices indexBufferOffset:flat?g->flatIndexOffset:0 instanceCount:used];
                    }
                } else {
                    float uniforms[40]={(float)p->width,(float)p->height,draw->accent[2],draw->accent[3]};
                    memcpy(uniforms+4,p->params,sizeof(p->params));
                    uniforms[8]=fmaxf(1.f,draw->surface[3]);
                    uniforms[9]=draw->surface[2];
                    uniforms[10]=fmaxf(1.f,draw->surface[1]);
                    if(draw->kind==5){
                        uniforms[11]=draw->surface[0];
                        uniforms[12]=draw->uv[0];
                        uniforms[13]=draw->uv[1];
                        uniforms[14]=draw->opacity;
                        // WGSL aligns the DJ vec4 to the next sixteen-byte boundary.
                        memcpy(uniforms+16,draw->material,4*sizeof(float));
                    }
                    // Both embedded and terminal graphs share the geometry camera.
                    memcpy(uniforms+20,draw->color,sizeof(draw->color));
                    memcpy(uniforms+24,draw->color_to,sizeof(draw->color_to));
                    memcpy(uniforms+28,&basis.right,sizeof(basis.right));
                    memcpy(uniforms+32,&basis.up,sizeof(basis.up));
                    memcpy(uniforms+36,draw->clip_grade,sizeof(draw->clip_grade));
                    [enc setFragmentBytes:uniforms length:sizeof(uniforms) atIndex:0];
                    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
                }
                [enc endEncoding];
                if(!final)results[slot]=target;
            }
        }
        if(explicitOutput && movedVideo &&
           !encodeLayers(r,command,destination,0,YES,draws,count,resources,live,results,djTitle,profile,-1,NULL))return NO;
        if(cueGroup && cueGroup<64){
            for(size_t i=0;i<count;i++){
                if(draws[i].kind==5 || draws[i].group!=cueGroup)continue;
                if(!encodeLayers(r,command,destination,1ull<<cueGroup,YES,draws,count,resources,live,results,djTitle,profile,-1,NULL))return NO;
                break;
            }
        }
        if(!explicitOutput && !encodeLayers(r,command,destination,0,NO,draws,count,resources,live,results,djTitle,profile,-1,school))return NO;
        for(size_t i=0;i<64;i++)if(!results[i])r->_graphSurfaces[output][i]=nil;
    }
    return YES;
}
