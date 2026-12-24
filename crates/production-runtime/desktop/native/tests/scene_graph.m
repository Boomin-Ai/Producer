// Direct native parity check for camera selection, animation and source response.
// Include the renderer to force each backend independently without a fallback.
#include "../motion_world.m"
#include <assert.h>

static void checkScene(const char *msl,const char *scene,unsigned w,unsigned h,unsigned slot) {
    NRGeometry *g=wrScene(msl,scene,w,h);
    assert(g && g->pipeline && g->plan);
    NRInstance a[64],b[64],c[64];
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
        assert(argc==2);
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
