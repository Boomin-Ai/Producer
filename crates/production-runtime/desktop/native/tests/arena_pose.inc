// Bind native graph instances once. Both outputs sample the same game tick.
// Never move a player in order to switch the director's camera.
static NSData *matchRest[2];
enum { MatchHands=30, MatchBalls=31, MatchSpots=67, MatchParts=91 };
static int matchSlot[MatchParts];
static simd_float3 matchOffset[MatchParts];
static void bindMatch(void){
    NSDictionary *world=readStudioJSON(@"world.json");
    NSMutableDictionary *offsets=[NSMutableDictionary dictionary];
    for(NSDictionary *actor in world[@"actors"])if(actor[@"position"])offsets[actor[@"id"]]=actor[@"position"];
    for(unsigned j=0;j<MatchParts;j++){
        NSString *name=j<30?[NSString stringWithFormat:@"%@%d",@[@"body",@"left",@"right"][j%3],j/3]:
            j==MatchHands?@"hands":j<MatchSpots?[NSString stringWithFormat:@"ball%d",j-MatchBalls]:
            [NSString stringWithFormat:@"spot%d",j-MatchSpots];
        NSString *key=[NSString stringWithFormat:@"batch-%@-0",name];
        matchSlot[j]=-1;
        for(unsigned i=0;i<rideObjects.count;i++)if([rideObjects[i][@"id"] isEqual:key])matchSlot[j]=i;
        if(matchSlot[j]<0)fail(@"Missing arena part %@",key);
        if(offsets[name]){
            if(!vectorValid(offsets[name]))fail(@"Invalid arena part offset");
            matchOffset[j]=vector3(offsets[name]);
        }
    }
    for(int k=0;k<2;k++){
        NRGeometry *g=((__bridge NRVisualResources*)caches[k]).passes[ridePass]->geometry;
        if(g->objects.length!=rideObjects.count*sizeof(NRInstance))fail(@"Invalid arena geometry");
        matchRest[k]=g->objects;
        // Cosmetic projectiles and first-person hands don't belong in the directional depth map.
        for(int j=MatchHands;j<MatchParts;j++)g->dynamicCasters&=~(((__uint128_t)1)<<matchSlot[j]);
    }
}
static void matchPlace(NRInstance *instances,int part,simd_float3 target,simd_float3 pivot,float pitch,float yaw,float scale){
    NRInstance *o=instances+matchSlot[part];
    simd_float3 p=(o->position.xyz-matchOffset[part]-pivot)*scale;
    simd_quatf rot=simd_mul(simd_quaternion(yaw,(simd_float3){0,1,0}),simd_quaternion(pitch,(simd_float3){1,0,0}));
    o->position.xyz=target+simd_act(rot,p);
    o->rotation.xyz=(simd_float3){pitch,yaw,0};
    o->size.xyz*=scale;
}
static int matchSubject(void){
    if(matchOwner>=0&&matchState.player[matchOwner].alive)return matchOwner;
    // Stay with a surviving teammate when a player is tagged out.
    int base=matchOwner>=5?5:0;
    for(int team=0;team<2;team++,base=5-base)
        for(int i=base;i<base+5;i++)if(matchState.player[i].alive)return i;
    return 0;
}
static int matchCamera(void){
    return matchView;
}
static void matchPose(NRDraw *d){
    const ArenaSim *s=&matchState;
    int focus=matchSubject(),view=matchCamera();
    const ArenaPlayer *p=s->player+focus;
    float time=s->tick/120.f,pace=hypotf(p->vx,p->vz),step=time*12.f;
    float bob=.004f*pace*sinf(step*2);
    simd_float3 eye={p->x,arena_eye(p)+bob,p->z};
    simd_float3 aim=eye+(simd_float3){sinf(p->yaw)*cosf(p->pitch),sinf(p->pitch),-cosf(p->yaw)*cosf(p->pitch)};
    d->color[3]=67.f;
    if(view==1){
        float a=time*.139f+.34f;
        eye=(simd_float3){sinf(a)*17.f,7.6f+2.f*sinf(time*.2f),cosf(a)*24.f};
        aim=(simd_float3){.18f*p->x,1,.34f*p->z};
        d->color[3]=54;
    }else if(view==2){
        eye=(simd_float3){0,43,1};
        aim=(simd_float3){0,0,0};
        d->color[3]=66;
    }
    for(int i=0;i<3;i++){d->color[i]=eye[i];d->color_to[i]=aim[i];}
    for(int k=0;k<2;k++){
        NRGeometry *g=((__bridge NRVisualResources*)caches[k]).passes[ridePass]->geometry;
        NSMutableData *data=[matchRest[k] mutableCopy];
        NRInstance *inst=data.mutableBytes;
        for(int i=0;i<MatchParts;i++)inst[matchSlot[i]].position.y-=9000;
        // Restore only the active parts so dormant slots are culled.
        const NRInstance *base=matchRest[k].bytes;
        #define PLACE(j,...) do { int index=(j); inst[matchSlot[index]]=base[matchSlot[index]]; matchPlace(inst,index,__VA_ARGS__); }while(0)
        for(int i=0;i<10;i++){
            const ArenaPlayer *q=s->player+i;
            if((!view&&i==focus)||!q->alive)continue;
            float speed=hypotf(q->vx,q->vz),stride=arena_clamp(speed/5.f,0,1);
            float swing=sinf(step+i*2.1f)*.56f*stride;
            float hip=.85f-.68f*q->stance;
            simd_float3 root={q->x,0,q->z};
            simd_float3 upper={0,1.30f,0};
            float reload=q->reload?.34f*sinf((float)M_PI*q->reload/ARENA_RELOAD):0;
            PLACE(i*3,root+upper+(simd_float3){0,hip-.85f+fabsf(swing)*.052f,0},upper,
                  .55f*q->pitch-.09f*stride-reload,-q->yaw,1.f);
            for(int j=0;j<2;j++){
                simd_float3 joint={(j?.115f:-.115f),.85f,0};
                PLACE(i*3+1+j,root+(simd_float3){0,hip,0},(simd_float3){0,joint.y,0},
                      (j?swing:-swing)+q->stance*.88f,-q->yaw,1.f);
            }
        }
        if(!view&&p->alive){
            float reload=p->reload?sinf(M_PI*p->reload/ARENA_RELOAD):0;
            float recoil=expf(-.32f*fmaxf(0,s->tick-p->fireTick));
            // Bring the marker toward the centre for the narrow portrait frustum.
            simd_float3 sway={-.006f*pace*cosf(step)-(k?.085f:0),.5f*bob-.06f*reload,.04f*recoil};
            simd_quatf q=simd_mul(simd_quaternion(-p->yaw,(simd_float3){0,1,0}),simd_quaternion(p->pitch,(simd_float3){1,0,0}));
            PLACE(MatchHands,eye+simd_act(q,sway),(simd_float3){0,0,0},
                  p->pitch+.042f*recoil-.29f*reload-.1f*p->sprinting,-p->yaw-.14f*reload,1.f);
        }
        int used[2]={0,0};
        for(int i=0;i<ARENA_MAX_SHOTS;i++){
            const ArenaShot *b=s->shot+i;
            if(!b->active)continue;
            int team=b->owner/5;
            if(used[team]>=18)continue;
            simd_float3 center={b->x,b->y,b->z};
            if(simd_distance(eye,center)<.6f)continue;
            PLACE(MatchBalls+2*used[team]++ + team,center,(simd_float3){0,0,0},0,0,.056f);
        }
        used[0]=used[1]=0;
        for(int i=0;i<ARENA_MAX_MARKS;i++){
            const ArenaMark *m=&s->mark[(s->markIndex-1-i+ARENA_MAX_MARKS)%ARENA_MAX_MARKS];
            if(!m->active||m->victim>=0)continue;
            int team=m->owner/5;
            if(used[team]>=12)continue;
            simd_float3 n={m->nx,m->ny,m->nz};
            simd_float3 center=(simd_float3){m->x,m->y,m->z}+.009f*n;
            int part=MatchSpots+2*used[team]++ + team;
            PLACE(part,center,(simd_float3){0,0,0},-asinf(arena_clamp(n.y,-1,1)),atan2f(n.x,n.z),.145f);
        }
        #undef PLACE
        g->objects=data;
    }
}
