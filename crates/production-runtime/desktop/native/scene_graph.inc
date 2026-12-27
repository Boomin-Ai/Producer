// GeometryScene.graph v1. Resolve names only during scene preparation. The
// prepared scene may be shared by concurrent portrait, landscape and seek jobs.
enum { SG_TIME, SG_SINE, SG_KEYS, SG_MULTIPLY, SG_ADD, SG_INVERT };
typedef struct {
    uint16_t op, a, b, curve, first, count;
    float cycles, phase;
} SGNode;
typedef struct { uint16_t signal, object, field; float from, to; } SGDriver;
typedef struct {
    float duration;
    bool looping;
    uint16_t nodes, drivers;
    SGNode node[128];
    SGDriver driver[512];
    simd_float2 keys[];
} SGPlan;

static NSData *prepareSceneGraph(NSDictionary *scene) {
    NSDictionary *graph=scene[@"graph"];
    NSArray *nodes=graph[@"nodes"], *drivers=graph[@"bindings"], *objects=scene[@"objects"];
    if([graph[@"version"] intValue]!=1 || !nodes.count || nodes.count>128 ||
       !drivers.count || drivers.count>512 || !objects.count || objects.count>NR_GEOMETRY_OBJECTS)return nil;
    NSUInteger keys=0;
    for(NSDictionary *n in nodes){
        NSUInteger count=[n[@"keys"] count];
        if(count>128)return nil;
        keys+=count;
    }
    NSMutableData *data=[NSMutableData dataWithLength:sizeof(SGPlan)+keys*sizeof(simd_float2)];
    SGPlan *plan=data.mutableBytes;
    plan->duration=[graph[@"duration"] floatValue];
    plan->looping=[graph[@"looping"] boolValue];
    if(!(plan->duration>=.01f && plan->duration<=600))return nil;
    NSArray *ops=@[@"time",@"sine",@"keys",@"multiply",@"add",@"invert"];
    NSArray *curves=@[@"linear",@"smooth",@"hold"];
    NSMutableDictionary *ids=[NSMutableDictionary new];
    unsigned cursor=0;
    for(NSDictionary *n in nodes){
        NSUInteger op=[ops indexOfObject:n[@"op"]];
        if(op==NSNotFound || !n[@"id"] || ids[n[@"id"]])return nil;
        SGNode *node=&plan->node[plan->nodes];
        node->op=(uint16_t)op;
        if(op==SG_SINE){
            node->cycles=[n[@"cycles"] floatValue];
            node->phase=[n[@"phase"] floatValue];
        } else if(op==SG_KEYS){
            NSUInteger curve=[curves indexOfObject:n[@"curve"]?:@"linear"];
            if(curve==NSNotFound || [n[@"keys"] count]<2)return nil;
            node->curve=(uint16_t)curve;
            node->first=cursor;
            for(NSDictionary *k in n[@"keys"]){
                simd_float2 point={[k[@"seconds"] floatValue],[k[@"value"] floatValue]};
                if(node->count && !(point.x>plan->keys[cursor-1].x))return nil;
                plan->keys[cursor++]=point;
                node->count++;
            }
        } else if(op==SG_ADD || op==SG_MULTIPLY || op==SG_INVERT){
            NSNumber *a=ids[n[@"a"]];
            if(!a)return nil;
            node->a=a.unsignedShortValue;
            if(op!=SG_INVERT){
                NSNumber *b=ids[n[@"b"]];
                if(!b)return nil;
                node->b=b.unsignedShortValue;
            }
        }
        ids[n[@"id"]]=@(plan->nodes);
        plan->nodes++;
    }
    NSArray *fields=@[@"x",@"y",@"z",@"scaleX",@"scaleY",@"scaleZ",@"rotateX",@"rotateY",@"rotateZ",
                      @"red",@"green",@"blue",@"roughness",@"metallic",@"emission",@"tube",
                      @"lightRed",@"lightGreen",@"lightBlue",@"ambientRed",@"ambientGreen",@"ambientBlue"];
    NSArray *names=[objects valueForKey:@"id"];
    for(NSDictionary *b in drivers){
        NSNumber *signal=ids[b[@"signal"]];
        NSUInteger field=[fields indexOfObject:b[@"property"]];
        if(!signal || field==NSNotFound)return nil;
        NSUInteger object=field<16 ? [names indexOfObject:b[@"target"]] : 0;
        if(object>=objects.count)return nil;
        SGDriver *d=&plan->driver[plan->drivers++];
        d->signal=signal.unsignedShortValue;
        d->field=(uint16_t)field;
        d->object=(uint16_t)object;
        d->from=[b[@"from"] floatValue];
        d->to=[b[@"to"] floatValue];
    }
    return data;
}

// A binary search makes an arbitrary scrub just as cheap as sequential play.
static float sgCurve(const simd_float2 *keys, unsigned count, unsigned curve, float t) {
    if(t<=keys[0].x)return keys[0].y;
    if(t>=keys[count-1].x)return keys[count-1].y;
    unsigned lo=0,hi=count-1;
    while(hi-lo>1){
        unsigned mid=(lo+hi)/2;
        if(keys[mid].x<=t)lo=mid;else hi=mid;
    }
    if(curve==2)return keys[lo].y;
    float f=(t-keys[lo].x)/(keys[hi].x-keys[lo].x);
    if(curve==1)f=f*f*(3-2*f);
    return keys[lo].y+(keys[hi].y-keys[lo].y)*f;
}

#include "rigid_body.inc"

static const NRInstance *sampleSceneGraph(NRGeometry *g,NRShot *shot,NRInstance scratch[NR_GEOMETRY_OBJECTS]) {
    if(!g->plan){
        if(!g->dynamics)return g->objects.bytes;
        memcpy(scratch,g->objects.bytes,g->objects.length);
        sampleDynamics(g->dynamics,shot->eye.w,scratch);
        return scratch;
    }
    const SGPlan *plan=g->plan.bytes;
    float t=fmaxf(0,shot->eye.w);
    t=plan->looping ? fmodf(t,plan->duration) : fminf(t,plan->duration);
    float u=t/plan->duration, signal[128];
    for(unsigned i=0;i<plan->nodes;i++){
        const SGNode *n=plan->node+i;
        switch(n->op){
            case SG_TIME: signal[i]=u;break;
            case SG_SINE: signal[i]=.5f+.5f*sinf((float)(2*M_PI)*(n->cycles*u+n->phase));break;
            case SG_KEYS: signal[i]=sgCurve(plan->keys+n->first,n->count,n->curve,t);break;
            case SG_ADD: signal[i]=fminf(1,signal[n->a]+signal[n->b]);break;
            case SG_MULTIPLY: signal[i]=signal[n->a]*signal[n->b];break;
            case SG_INVERT: signal[i]=1-signal[n->a];break;
        }
    }
    memcpy(scratch,g->objects.bytes,g->objects.length);
    for(unsigned i=0;i<plan->drivers;i++){
        const SGDriver *d=plan->driver+i;
        NRInstance *obj=scratch+d->object;
        float f=signal[d->signal],v=(1-f)*d->from+f*d->to;
        unsigned k=d->field;
        if(k<3)obj->position[k]=v;
        else if(k<6)obj->size[k-3]=v;
        else if(k<9)obj->rotation[k-6]=v*(float)(M_PI/180);
        else if(k<12)obj->color[k-9]=v;
        else if(k<16)obj->surface[k-12]=v;
        else if(k<19)shot->sunlight[k-16]=v;
        else shot->ambient[k-19]=v;
    }
    if(g->dynamics)sampleDynamics(g->dynamics,shot->eye.w,scratch);
    return scratch;
}
