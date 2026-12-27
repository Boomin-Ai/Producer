// Direct native parity check for camera selection, animation and source response.
// Include the renderer to force each backend independently without a fallback.
#include "../motion_world.m"
#include <assert.h>
#include "rigid_body.inc"
#include "../graph_quality.inc"

static void checkQuality(void){
    NRQuality q={.mode=NRLive};
    for(int i=0;i<3;i++)qualitySample(&q,32);
    assert(q.desired==0);
    qualitySample(&q,19); // isolated pressure must not change scale
    for(int i=0;i<12;i++)qualitySample(&q,32);
    assert(q.desired==3);
    for(int i=0;i<119;i++)qualitySample(&q,12);
    assert(q.desired==3);
    qualitySample(&q,12);
    assert(q.desired==2);
    q.mode=NRStudio;q.desired=0;
    for(int i=0;i<24;i++)qualitySample(&q,32);
    assert(q.desired==1);
    q.mode=NRCinema;q.desired=0;
    for(int i=0;i<24;i++)qualitySample(&q,32);
    assert(q.desired==0);
    assert(qualityExtent(1920,0)==1920 && qualityExtent(1920,1)==1680);
    assert(qualityExtent(1080,2)==810 && qualityExtent(1920,3)==1200);
    assert(qualityExtent(128,3)==128);
}

static void checkStream(void){
    // Two independently mapped pages with nonsequential and repeated vertices.
    id<MTLDevice> device=MTLCreateSystemDefaultDevice();
    const unsigned n=12288,v=6000;
    id<MTLBuffer> clip=[device newBufferWithLength:16+n*4+20*v options:MTLResourceStorageModeShared];
    uint32_t *h=clip.contents,*indices=h+4,*colors=indices+n;
    int16_t *pose=(int16_t *)(colors+v);
    h[0]=v;h[1]=n;h[2]=1;h[3]=30;
    for(unsigned i=0;i<v;i++){
        colors[i]=0xff001200+i;
        for(int k=0;k<8;k++)pose[8*i+k]=(int16_t)(i+k);
    }
    for(unsigned i=0;i<n;i++)indices[i]=(v-1-(i*7)%3000)-(i<6144?3000:0);
    NRMeshStream *s=packMeshStream(clip);
    assert(s && s->slabs.count==2);
    unsigned read=0;
    for(NRMeshSlab *part in s->slabs){
        part->resident=mapMeshSlab(device,s,part);
        assert(part->resident);
        s->live+=part->bytes;
        const uint32_t *p=part->resident.contents,*rgb=p+4+p[1];
        assert(p[0]==3000 && p[1]==6144 && p[2]==1 && p[3]==30);
        for(unsigned i=0;i<p[1];i++,read++){
            unsigned index=p[4+i],src=indices[read];
            assert(index<p[0] && rgb[index]==colors[src]);
            assert(memcmp(rgb+p[0]+index*4,pose+src*8,16)==0);
        }
    }
    assert(read==n);
    NRFrustum behind={.d={-1,-1,-1,-1,-1,-1}};
    NRInstance instance={.size={1,1,1,0}};
    for(int k=0;k<32;k++)assert(drawMeshStream(s,nil,&instance,&behind,&behind,1));
    assert(s->age==1 && s->live==s->bytes && !s->evictions);
    for(int i=2;i<=13;i++)assert(drawMeshStream(s,nil,&instance,&behind,&behind,i));
    assert(!s->live && s->evictions==2);
    NRMeshSlab *last=s->slabs.lastObject;
    id<MTLBuffer> reloaded=mapMeshSlab(device,s,last);
    assert(reloaded && ((const uint32_t *)reloaded.contents)[0]==3000);
    h[2]=2;
    assert(!packMeshStream(clip));
    puts("Page remap, repeated instances, eviction, reload and animated bypass passed");
}

static void checkVisibility(void){
    NRShot shot={.forward={0,0,-1,0},.projection={1,1,.04,100}};
    NRInstance p={.position={0,0,-2,0},.size={1,1,1,0},.detail={0,0,2,-1}};
    simd_float3 center={0,0,-4};
    assert(hiddenByPanel(shot,center,.5,&p));
    assert(!hiddenByPanel(shot,(simd_float3){1.75,0,-4},.5,&p));
    assert(!hiddenByPanel(shot,(simd_float3){0,0,-2.2},.5,&p));
    p.rotation.x=.1;
    assert(!hiddenByPanel(shot,center,.5,&p));
    p.rotation.x=0;p.detail.w=0;
    assert(!hiddenByPanel(shot,center,.5,&p));

    // A large island and a tiny island. Each has 250 copies of its triangle.
    id<MTLDevice> device=MTLCreateSystemDefaultDevice();
    id<MTLBuffer> clip=[device newBufferWithLength:16+1500*4+6*20 options:MTLResourceStorageModeShared];
    uint32_t *header=clip.contents;
    memset(header,0,clip.length);
    header[0]=6;header[1]=1500;header[2]=1;
    for(int i=0;i<1500;i++)header[4+i]=i%6;
    int16_t *v=(int16_t *)(header+4+1500+6);
    v[8]=8192;v[17]=8192;v[32]=64;v[41]=64;
    float diameter=0;
    id<MTLBuffer> reduced=meshCoarse(device,clip,&diameter);
    assert(reduced.length==750*4 && diameter>0 && diameter<.034);
    for(int i=0;i<750;i++)assert(((uint32_t*)reduced.contents)[i]==i%3);
    header[2]=2;
    assert(!meshCoarse(device,clip,&diameter));
}

// Exercise a high slot independently from the lower 64 bits. This catches
// both a truncated visibility mask and stale scratch storage during scrubs.
static void checkObjectCapacity(void){
    NRGeometry *g=[NRGeometry new];
    NSMutableArray *objects=[NSMutableArray new];
    NRInstance base[NR_GEOMETRY_OBJECTS]={0},scratch[NR_GEOMETRY_OBJECTS];
    for(unsigned i=0;i<NR_GEOMETRY_OBJECTS;i++){
        [objects addObject:@{@"id": [NSString stringWithFormat:@"obj-%u",i]}];
        base[i].position.z=-20;
        base[i].size=(simd_float4){1,1,1,0};
        base[i].detail.w=-1;
    }
    const unsigned last=NR_GEOMETRY_OBJECTS-1;
    base[last].detail.w=1;
    g->objects=[NSData dataWithBytes:base length:sizeof(base)];
    NSDictionary *scene=@{@"objects":objects,@"graph":@{
        @"version":@1,@"duration":@1,@"nodes":@[@{@"id":@"tick",@"op":@"time"}],
        @"bindings":@[@{@"target":objects[last][@"id"],@"signal":@"tick",@"property":@"z",@"from":@2,@"to":@6}]}};
    g->plan=prepareSceneGraph(scene);
    assert(g->plan);
    NRShot shot={.eye={0,0,0,.5f},.forward={0,0,1,0},.right={1,0,0,0},.up={0,1,0,0},.projection={1,1,.01f,100}};
    const NRInstance *visible=sampleSceneGraph(g,&shot,scratch);
    assert(visible[last].position.z==4 && visible[0].position.z==-20);
    WRDrawList list=wrDrawList(g,shot,visible);
    assert(list.inputs==2 && list.visible==((WRVisible)1<<last));
    [objects addObject:@{@"id":@"overflow"}];
    assert(!prepareSceneGraph(scene));
}

static void checkScene(const char *msl,const char *scene,unsigned w,unsigned h,unsigned slot) {
    NRGeometry *g=wrScene(msl,scene,w,h);
    assert(g && g->pipeline && g->plan);
    NRInstance a[NR_GEOMETRY_OBJECTS],b[NR_GEOMETRY_OBJECTS],c[NR_GEOMETRY_OBJECTS];
    NRShot start=evaluateShot(g,0,(float)w/h,YES);
    NRShot mid=evaluateShot(g,1,(float)w/h,YES);
    NRShot loop=evaluateShot(g,6,(float)w/h,YES);
    assert(fabsf(start.eye.z-(w>h?4.7f:6.9f))<.001f);
    // A layout progress of zero holds the opening view at a live time of 1s.
    NRDraw draw={.kind=5,.accent={2,0,1,0}};
    NRCameraBasis home=graphCameraBasis(&draw);
    assert(simd_length(home.right-(simd_float4){1,0,0,tanf((float)M_PI/9)})<1e-6f);
    assert(simd_length(home.up-(simd_float4){0,1,0,0})<1e-6f);
    NRShot held=graphShot(g,(float)w/h,&draw,home);
    assert(simd_length(held.eye.xyz-start.eye.xyz)<1e-6f && held.eye.w==1.f);
    draw.color[0]=2;draw.color[1]=1;draw.color[2]=3;draw.color[3]=90;
    draw.color_to[0]=2;draw.color_to[1]=1;
    NRCameraBasis basis=graphCameraBasis(&draw);
    NRShot manual=graphShot(g,(float)w/h,&draw,basis);
    assert(simd_length(manual.eye-(simd_float4){2,1,3,1})<1e-6f);
    assert(simd_length(manual.forward.xyz-(simd_float3){0,0,-1})<1e-6f);
    assert(fabsf(manual.projection.x-(float)h/w)<1e-6f && fabsf(manual.projection.y-1)<1e-6f);
    assert(fabsf(manual.projection.y*basis.right.w-1)<1e-6f);
    // The two outputs have independent side planes. Keep objects that
    // straddle a plane, including a pose scaled non-uniformly by the graph.
    NRInstance tile={.size={1,1,1,0},.position={12,1,-7,0}};
    assert(graphMeshVisible(manual,&tile,.25f)==(w>h));
    tile.position.x=2+10*(float)w/h+.15f;
    assert(graphMeshVisible(manual,&tile,.25f));
    tile.position.x+=10;
    assert(!graphMeshVisible(manual,&tile,.25f));
    tile.size.y=80;
    assert(graphMeshVisible(manual,&tile,.25f));
    tile.size.y=1;
    tile.position=(simd_float4){2,1,5,0};
    assert(!graphMeshVisible(manual,&tile,.25f));
    tile.position.z=3-manual.projection.w-1;
    assert(!graphMeshVisible(manual,&tile,.25f));
    assert(graphMeshVisible(manual,&tile,0)); // Unbounded procedural draws
    for(int i=0;i<2;i++){
        draw.color_to[0]=i?2:4;draw.color_to[1]=3;draw.color_to[2]=i?3:5;
        basis=graphCameraBasis(&draw);
        assert(fabsf(simd_length(basis.right.xyz)-1)<1e-6f && fabsf(simd_length(basis.up.xyz)-1)<1e-6f);
        assert(simd_length(simd_cross(basis.right.xyz,basis.forward.xyz)-basis.up.xyz)<1e-6f);
        assert(fabsf(simd_dot(basis.right.xyz,basis.forward.xyz))<1e-6f);
    }
    sampleSceneGraph(g,&manual,c);
    sampleSceneGraph(g,&mid,b);
    assert(!memcmp(b,c,g->objects.length));
    sampleSceneGraph(g,&start,a);
    sampleSceneGraph(g,&loop,c);
    assert(!memcmp(a,c,g->objects.length));
    assert(b[0].surface.z>a[0].surface.z+.3f && mid.sunlight.z>start.sunlight.z);
    assert(fabsf(b[2].rotation.z-(float)M_PI/3)<.001f);
    assert(((const NRInstance*)g->objects.bytes)[2].rotation.z==0);
    uint8_t red[]={255,0,0,255},blue[]={0,0,255,255};
    WorldTexture video[2]={0};
    video[slot]=(WorldTexture){red,1,1};
    size_t bytes=w*h*4;
    uint8_t *gpu=malloc(bytes),*cpu=malloc(bytes),*after=malloc(bytes);
    assert(gpu && cpu && after);
    NRShot shot=evaluateShot(g,1,(float)w/h,YES);
    assert(wrHardware(g,shot,w,h,video,gpu));
    assert(wrSoftware(g,shot,w,h,video,cpu));
    video[slot].rgba=blue;
    assert(wrHardware(g,shot,w,h,video,after));
    unsigned changed=0,other=0;
    for(size_t i=0;i<bytes;i+=4){
        if(abs(gpu[i]-after[i])>30 && abs(gpu[i+2]-after[i+2])>30)changed++;
        if(abs(gpu[i]-cpu[i])>16||abs(gpu[i+2]-cpu[i+2])>16)other++;
    }
    assert(changed>w*h/500);
    assert(other<w*h/20);
    printf("%ux%u, %u %s pixels changed, %u CPU/Metal outliers of %u pixels\n",w,h,changed,slot?"spill":"reflection",other,w*h);
    // A disconnected or transparent input cannot light the material.
    uint8_t hidden[]={255,255,255,0};
    video[slot].rgba=hidden;
    assert(wrHardware(g,shot,w,h,video,after));
    video[slot].rgba=NULL;
    assert(wrHardware(g,shot,w,h,video,cpu));
    assert(!memcmp(after,cpu,bytes));
    assert(memcmp(after,gpu,bytes)!=0);
    video[slot].rgba=red;
    assert(wrHardware(g,evaluateShot(g,0,(float)w/h,YES),w,h,video,after));
    assert(memcmp(after,gpu,bytes)!=0);
    assert(wrHardware(g,shot,w,h,video,after));
    assert(!memcmp(after,gpu,bytes));
    free(after);free(cpu);free(gpu);
}

int main(int argc,char **argv) {
    @autoreleasepool {
        checkDynamics();
        if(argc>=2 && !strcmp(argv[1],"--physics")){
            if(argc==3)checkBreakShot(@(argv[2]));
            return 0;
        }
        assert(argc==2);
        checkQuality();checkVisibility();
        checkStream();checkObjectCapacity();
        NSString *shader=[NSString stringWithContentsOfFile:@"geometry.metal" encoding:NSUTF8StringEncoding error:nil];
        NSDictionary *design=[NSJSONSerialization JSONObjectWithData:[NSData dataWithContentsOfFile:@(argv[1])] options:NSJSONReadingMutableContainers error:nil];
        NSDictionary *scene=design[@"materials"][@"display"][@"scene"];
        // Remove direct video so a color response can only come from reflections.
        [scene[@"objects"][0] removeObjectForKey:@"input"];
        for(unsigned slot=0;slot<2;slot++){
            // Slot 0 exercises the legacy material. Slot 1 requests light alone.
            if(slot) for(NSMutableDictionary *o in scene[@"objects"])
                if(o[@"reflection"])o[@"reflection"]=@{@"input":@1,@"strength":@0,@"spill":@1};
            NSData *data=[NSJSONSerialization dataWithJSONObject:scene options:0 error:nil];
            NSString *json=[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
            checkScene(shader.UTF8String,json.UTF8String,480,270,slot);
            checkScene(shader.UTF8String,json.UTF8String,270,480,slot);
        }
    }
    return 0;
}
