// Exercise the same state preparation and graph sampling used in both outputs,
// even on machines without a Metal device.
static NSDictionary *testRigidBody(NSString *name,NSString *shape,NSArray *position,NSArray *dimensions,float mass){
    return @{@"id":name,@"shape":shape,@"objects":@[name],@"position":position,
        @"dimensions":dimensions,@"velocity":@[@0,@0,@0],@"angularVelocity":@[@0,@0,@0],
        @"mass":@(mass),@"gravity":@0,@"drag":@0,@"friction":@0,@"restitution":@1};
}
static void checkDynamics(void){
    NSArray *size=@[@.5,@.5,@.5], *zero=@[@0,@0,@0];
    NSDictionary *scene=@{@"objects":@[@{@"id":@"cue"},@{@"id":@"red"},@{@"id":@"rail"}],
      @"dynamics":@{@"version":@1,@"duration":@5,@"bodies":@[
        testRigidBody(@"cue",@"sphere",zero,size,1),
        testRigidBody(@"red",@"sphere",@[@2,@0,@0],size,1),
        testRigidBody(@"rail",@"box",@[@4,@0,@0],size,0)],
        @"impulses":@[@{@"time":@.5,@"target":@"cue",@"impulse":@[@2,@0,@0],@"point":@[@0,@.1,@0]}]}};
    NRGeometry *g=[NRGeometry new];
    g->dynamics=prepareDynamics(scene);
    assert(g->dynamics && ((RBPlan *)g->dynamics.bytes)->moving==3);
    NRInstance source[3]={0},a[NR_GEOMETRY_OBJECTS],b[NR_GEOMETRY_OBJECTS];
    source[1].position.x=2;source[2].position.x=4;
    g->objects=[NSData dataWithBytes:source length:sizeof(source)];
    NRShot shot={0};shot.eye.w=1.25;
    sampleSceneGraph(g,&shot,a);
    assert(fabsf(a[0].position.x-1)<.02 && fabsf(a[1].position.x-2.5f)<.02);
    assert(fabsf(a[0].rotation.z+1.5f)<.02);
    shot.eye.w=1.8;sampleSceneGraph(g,&shot,b);
    assert(b[1].position.x<2.55 && b[1].position.x>2.31);
    shot.eye.w=.49;sampleSceneGraph(g,&shot,b);assert(!b[0].position.x);
    shot.eye.w=1.25;sampleSceneGraph(g,&shot,b);
    assert(!memcmp(a,b,sizeof(source)));
    g->dynamics=prepareDynamics(scene);
    sampleSceneGraph(g,&shot,b);assert(!memcmp(a,b,sizeof(source)));
    RBBody ball={.inv=1,.inertia=10,.dims={.5,.5,.5},.friction=.4};
    RBBody floor={.shape=RB_PLANE,.dims={0,1,0},.friction=.4};
    RBPose x={.p={0,.49,0},.v={1,-2,0}},y={0};
    rbContact(&ball,&x,&floor,&y);
    assert(x.p.y==.5f && x.v.x<1 && x.v.y==0 && x.w.z<0);
}

// Supply the compiled GeometryScene of break-shot-live. No texture uploads,
// video frames, GPU or audio devices are needed for this temporal check.
static void checkBreakShot(NSString *file){
    NSDictionary *scene=[NSJSONSerialization JSONObjectWithData:[NSData dataWithContentsOfFile:file] options:0 error:nil];
    NRGeometry *g=[NRGeometry new];g->dynamics=prepareDynamics(scene);assert(g->dynamics);
    RBPlan *p=g->dynamics.mutableBytes;
    assert(p->count==12 && p->end==20*RB_HZ);
    NRInstance source[NR_GEOMETRY_OBJECTS]={0},out[NR_GEOMETRY_OBJECTS];
    for(unsigned i=0;i<p->objects;i++)source[i].position.xyz=vector3(scene[@"objects"][i][@"position"]);
    g->objects=[NSData dataWithBytes:source length:p->objects*sizeof(NRInstance)];
    NSMutableData *frames=[NSMutableData dataWithLength:600*g->objects.length];
    NRShot shot={0};
    for(unsigned i=0;i<600;i++){
        shot.eye.w=i/30.f;sampleSceneGraph(g,&shot,out);
        assert(p->tick==i*4);
        memcpy((char *)frames.mutableBytes+i*g->objects.length,out,g->objects.length);
        for(unsigned j=0;j<p->count;j++)if(p->body[j].inv){
            simd_float3 b=p->current[j].p;
            assert(fabsf(b.z)<4.5f && fabsf(b.x)<2.1f && b.y>.244f);
        }
        if(i==90)assert(p->current[5].p.z<.2f);
        if(i==300)assert(p->current[5].p.y>.3f);
    }
    g->dynamics=prepareDynamics(scene);
    for(int i=599;i>=0;i--){
        shot.eye.w=i/30.f;sampleSceneGraph(g,&shot,out);
        assert(!memcmp((const char *)frames.bytes+i*g->objects.length,out,g->objects.length));
    }
    puts("Break Shot Live, 600 forward and reverse object samples match");
}
