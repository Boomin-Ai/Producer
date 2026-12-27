// Authored transforms stay immutable. The only mutable data is a seek cache
// owned by each prepared scene. A snapshot is taken at each whole second.
// Only timeline time advances this solver. No wall clock or view state enters.
enum { RB_MAX=32, RB_HZ=120, RB_SPHERE=1, RB_BOX=2, RB_PLANE=3 };
typedef struct {
    simd_float3 origin,dims;
    float inv,inertia,restitution,friction,drag,gravity;
    unsigned shape;
} RBBody;
typedef struct {simd_float3 p,v,w;simd_quatf q;} RBPose;
typedef struct {simd_float3 impulse,point;unsigned body,tick;} RBImpulse;
typedef struct {
    __uint128_t moving;
    unsigned count,objects,events,tick,end;
    int owner[NR_GEOMETRY_OBJECTS];
    RBBody body[RB_MAX];
    RBImpulse event[256];
    RBPose current[RB_MAX];
    BOOL valid[61];
    RBPose saved[];
} RBPlan;
static BOOL rbVector(NSArray *value,simd_float3 *v){
    if(![value isKindOfClass:NSArray.class] || value.count!=3)return NO;
    *v=vector3(value);
    return simd_all(simd_abs(*v)<=1000.f);
}
static NSMutableData *prepareDynamics(NSDictionary *scene){
    NSDictionary *d=scene[@"dynamics"];
    NSArray *bodies=d[@"bodies"], *events=d[@"impulses"], *objects=scene[@"objects"];
    float duration=[d[@"duration"] floatValue];
    if([d[@"version"] intValue]!=1 || !(duration>=.01f&&duration<=60) ||
       !bodies.count || bodies.count>RB_MAX || events.count>256 ||
       !objects.count || objects.count>NR_GEOMETRY_OBJECTS)return nil;
    unsigned end=lroundf(duration*RB_HZ);
    NSMutableData *data=[NSMutableData dataWithLength:sizeof(RBPlan)+(1+end/RB_HZ)*bodies.count*sizeof(RBPose)];
    RBPlan *plan=data.mutableBytes;
    plan->count=bodies.count;plan->end=end;plan->objects=objects.count;
    memset(plan->owner,-1,sizeof(plan->owner));
    NSArray *ids=[bodies valueForKey:@"id"], *names=[objects valueForKey:@"id"];
    for(unsigned i=0;i<bodies.count;i++){
        NSDictionary *b=bodies[i];
        if([ids indexOfObject:b[@"id"]]!=i || ![b[@"objects"] count])return nil;
        RBBody *r=plan->body+i;
        RBPose *s=plan->current+i;
        if(!rbVector(b[@"position"],&r->origin)||!rbVector(b[@"dimensions"],&r->dims)||
           !rbVector(b[@"velocity"],&s->v)||!rbVector(b[@"angularVelocity"],&s->w))return nil;
        s->p=r->origin;s->q=simd_quaternion(0.f,(simd_float3){1,0,0});
        float mass=[b[@"mass"] floatValue];
        if(mass!=0 && !(mass>=.001f&&mass<=10000))return nil;
        r->inv=mass>0?1.f/mass:0;
        if(!r->inv)s->v=s->w=(simd_float3){0};
        if([b[@"shape"] isEqual:@"sphere"]&&r->dims.x>=.005f){
            r->shape=RB_SPHERE;r->inertia=2.5f*r->inv/(r->dims.x*r->dims.x);
        }else if(!mass&&[b[@"shape"] isEqual:@"box"]&&simd_reduce_min(r->dims)>=.005f){
            r->shape=RB_BOX;
        }else if(!mass&&[b[@"shape"] isEqual:@"plane"]&&simd_length(r->dims)>.00001f){
            r->shape=RB_PLANE;r->dims=simd_normalize(r->dims);
        }else return nil;
        r->friction=[b[@"friction"] floatValue];r->restitution=[b[@"restitution"] floatValue];
        r->gravity=[b[@"gravity"] floatValue];r->drag=[b[@"drag"] floatValue];
        if(!(r->friction>=0&&r->friction<=1&&r->restitution>=0&&r->restitution<=1&&
             r->gravity>=0&&r->gravity<=100&&r->drag>=0&&r->drag<=100))return nil;
        for(NSString *name in b[@"objects"]){
            NSUInteger slot=[names indexOfObject:name];
            if(slot>=objects.count||plan->owner[slot]!=-1)return nil;
            plan->owner[slot]=i;
            if(mass)plan->moving|=((__uint128_t)1)<<slot;
        }
    }
    for(NSDictionary *e in events){
        RBImpulse *event=&plan->event[plan->events++];
        NSUInteger index=[ids indexOfObject:e[@"target"]];
        float t=[e[@"time"] floatValue];
        if(index>=plan->count || !plan->body[index].inv || !(t>=0&&t<=duration) ||
           !rbVector(e[@"impulse"],&event->impulse)||!rbVector(e[@"point"],&event->point))return nil;
        event->body=index;event->tick=MIN(lroundf(t*RB_HZ),end-1);
    }
    memcpy(plan->saved,plan->current,plan->count*sizeof(RBPose));plan->valid[0]=YES;
    return data;
}

static inline void rbApply(const RBBody *r,RBPose *s,simd_float3 impulse,simd_float3 point){
    s->v+=impulse*r->inv;
    s->w+=simd_cross(point,impulse)*r->inertia;
}
// A is a movable sphere. Normal points toward B. The fixed-box inside
// case resolves toward the nearest face, breaking ties in XYZ order.
static inline void rbContact(const RBBody *a,RBPose *x,const RBBody *b,RBPose *y){
    simd_float3 n,d=y->p-x->p;
    float depth,r=a->dims.x;
    if(b->shape==RB_PLANE){
        n=-b->dims;depth=r-simd_dot(d,n);
    }else{
        float range=r;
        if(b->shape==RB_BOX)d-=simd_clamp(d,-b->dims,b->dims);
        else range+=b->dims.x;
        float l2=simd_length_squared(d);
        if(l2>range*range)return;
        if(l2>1e-14f){float l=sqrtf(l2);n=d/l;depth=range-l;}
        else if(b->shape==RB_BOX){
            simd_float3 delta=y->p-x->p,overlap=b->dims-simd_abs(delta);
            int k=overlap.x<=overlap.y?0:1;if(overlap.z<overlap[k])k=2;
            n=(simd_float3){0};n[k]=delta[k]>=0?1:-1;depth=r+overlap[k];
        }else {n=(simd_float3){1,0,0};depth=range;}
    }
    if(depth<0)return;
    float inv=a->inv+b->inv;
    x->p-=n*(depth*a->inv/inv);y->p+=n*(depth*b->inv/inv);
    simd_float3 ra=n*r,rb=-n*(b->inv?b->dims.x:0.f);
    simd_float3 dv=y->v+simd_cross(y->w,rb)-x->v-simd_cross(x->w,ra);
    float speed=simd_dot(dv,n);
    if(speed>=0)return;
    float e=-speed>fmaxf(.2f,1.25f*fmaxf(a->gravity,b->gravity)/RB_HZ)?fminf(a->restitution,b->restitution):0;
    float j=-speed*(1.f+e)/inv;
    simd_float3 impulse=n*j,tangent=dv-n*speed;
    float slide=simd_length(tangent);
    if(slide>1e-6f){
        float effective=inv+a->inertia*r*r+b->inertia*simd_length_squared(rb);
        float friction=sqrtf(a->friction*b->friction);
        impulse-=tangent*fminf(1.f/effective,friction*j/slide);
    }
    rbApply(a,x,-impulse,ra);rbApply(b,y,impulse,rb);
}
static inline void rbStep(RBPlan *p){
    for(unsigned i=0;i<p->events;i++){
        RBImpulse *e=p->event+i;
        if(e->tick==p->tick)rbApply(p->body+e->body,p->current+e->body,e->impulse,e->point);
    }
    unsigned steps=1;
    for(unsigned i=0;i<p->count;i++){
        RBBody *a=p->body+i;if(!a->inv)continue;
        float travel=simd_length(p->current[i].v)/(RB_HZ*a->dims.x);
        steps=MAX(steps,(unsigned)fminf(8,ceilf(2*travel)));
    }
    float dt=1.f/(RB_HZ*steps);
    for(unsigned sub=0;sub<steps;sub++){
        for(unsigned i=0;i<p->count;i++){
            RBBody *a=p->body+i;if(!a->inv)continue;
            RBPose *s=p->current+i;
            float damping=expf(-dt*a->drag);
            s->v.y-=dt*a->gravity;s->v*=damping;s->w*=damping;s->p+=s->v*dt;
            float spin=simd_length(s->w);
            if(spin>1e-6f)s->q=simd_normalize(simd_mul(simd_quaternion(spin*dt,s->w/spin),s->q));
        }
        for(unsigned iter=0;iter<4;iter++)for(unsigned i=0;i<p->count;i++){
            RBBody *a=p->body+i;if(!a->inv)continue;
            for(unsigned j=0;j<p->count;j++){
                if(j==i || (j<i&&p->body[j].inv))continue;
                rbContact(a,p->current+i,p->body+j,p->current+j);
            }
        }
    }
    p->tick++;
    if(!(p->tick%RB_HZ)){
        unsigned slot=p->tick/RB_HZ;p->valid[slot]=YES;
        memcpy(p->saved+slot*p->count,p->current,p->count*sizeof(RBPose));
    }
}

static void sampleDynamics(NSMutableData *data,float seconds,NRInstance *out){
    @synchronized(data){
        RBPlan *p=data.mutableBytes;
        unsigned tick=(unsigned)fminf(p->end,floorf(fmaxf(0,seconds)*RB_HZ+.0005f));
        unsigned slot=tick/RB_HZ;
        while(slot&&!p->valid[slot])slot--;
        if(tick<p->tick || p->tick<slot*RB_HZ){
            memcpy(p->current,p->saved+slot*p->count,p->count*sizeof(RBPose));
            p->tick=slot*RB_HZ;
        }
        while(p->tick<tick)rbStep(p);
        for(unsigned i=0;i<p->objects;i++){
            int j=p->owner[i];if(j<0||!p->body[j].inv)continue;
            RBPose *s=p->current+j;NRInstance *o=out+i;
            o->position.xyz=s->p+simd_act(s->q,o->position.xyz-p->body[j].origin);
            simd_quatf x=simd_quaternion(o->rotation.x,(simd_float3){1,0,0});
            simd_quatf y=simd_quaternion(o->rotation.y,(simd_float3){0,1,0});
            simd_quatf z=simd_quaternion(o->rotation.z,(simd_float3){0,0,1});
            simd_float3x3 m=simd_matrix3x3(simd_mul(s->q,simd_mul(z,simd_mul(y,x))));
            o->rotation.xyz=(simd_float3){atan2f(m.columns[1].z,m.columns[2].z),
                asinf(fmaxf(-1,fminf(1,-m.columns[0].z))),atan2f(m.columns[0].y,m.columns[0].x)};
        }
    }
}
