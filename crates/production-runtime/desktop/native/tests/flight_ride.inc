// Dev-only input adapter for Producer's native paired-output world host.
// All AppKit events stay on the main queue. Advance the controller once
// before both submissions, never separately from a camera or output clock.
#include "ride_control.h"
#include "flight_take.inc"
static BOOL riding,rideDemo;
static RideState riderState;
static atomic_uint rideHeld,rideEdges;
static atomic_int rideDrag,ridePitch,rideScroll;
static float rideDistance=3.f;
static RideFrame currentRide={.distance=3.f};
static int rideSlot[2];
static NSData *rideRest[2];
static RideTunnelShape rideTunnel;
static void rideRelease(void){
    atomic_store(&rideHeld,0);atomic_store(&rideEdges,0);
    atomic_store(&rideDrag,0);atomic_store(&ridePitch,0);atomic_store(&rideScroll,0);
}
static void rideEvents(NSWindow *window) {
    [NSNotificationCenter.defaultCenter addObserverForName:NSWindowDidResignKeyNotification object:window queue:nil usingBlock:^(NSNotification *n){rideRelease();}];
    [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskLeftMouseDragged|NSEventMaskScrollWheel handler:^NSEvent *(NSEvent *e){
        if(!window.keyWindow||e.window!=window)return e;
        if(e.type==NSEventTypeScrollWheel){
            if(e.modifierFlags&(NSEventModifierFlagCommand|NSEventModifierFlagControl))return e;
            double delta=e.scrollingDeltaY*(e.hasPreciseScrollingDeltas?8.:165.);
            atomic_fetch_add(&rideScroll,(int)lrint(fmax(-850.,fmin(850.,delta))));
            return nil;
        }
        if(e.type==NSEventTypeLeftMouseDragged){
            atomic_fetch_add(&rideDrag,(int)lrint(e.deltaX*8));
            atomic_fetch_add(&ridePitch,(int)lrint(e.deltaY*8));
            return nil;
        }
        unsigned bit=ride_button(e.keyCode);
        if(e.type==NSEventTypeKeyUp&&bit){atomic_fetch_and(&rideHeld,~bit);return nil;}
        if(e.modifierFlags&(NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))return e;
        if(e.keyCode==53){[window performClose:nil];return nil;}
        if(!bit)return e;
        if(!e.isARepeat){atomic_fetch_or(&rideEdges,bit);atomic_fetch_or(&rideHeld,bit);}
        return nil;
    }];
}
static void restartRide(void){
    ride_init(&riderState);
    riderState.legacy=rideLegacy;
}
static void prepareRide(NSArray *objects,int pass) {
    NSDictionary *recipe=readStudioJSON(@"world.json");
    NSDictionary *spec=recipe[@"ride"];
    if(![spec isKindOfClass:NSDictionary.class])fail(@"This world has no ride controller");
    NSArray *rows=spec[@"rows"];
    if(![rows isKindOfClass:NSArray.class]||rows.count<2||rows.count>RideCapacity)fail(@"Invalid ride course");
    RideRow path[RideCapacity];
    for(unsigned i=0;i<rows.count;i++){
        NSArray *row=rows[i];
        if(![row isKindOfClass:NSArray.class]||row.count!=6)fail(@"Invalid ride row %u",i);
        for(id n in row)if(![n isKindOfClass:NSNumber.class]||!isfinite([n floatValue])||fabs([n doubleValue])>4096)fail(@"Invalid ride value");
        if([row[5] intValue]!=[row[5] doubleValue])fail(@"Invalid ride flags");
        path[i]=(RideRow){[row[0] floatValue],[row[1] floatValue],[row[2] floatValue],[row[3] floatValue],[row[4] floatValue],[row[5] intValue]};
    }
    if(!ride_load(path,(int)rows.count))fail(@"Invalid course order or bounds");
    rideTunnel=(RideTunnelShape){0};
    NSDictionary *pipeShape=spec[@"tunnel"];
    if(pipeShape){
        if(![pipeShape isKindOfClass:NSDictionary.class])fail(@"Invalid tunnel shape");
        for(NSString *key in @[@"radius",@"centerHeight",@"clearance"]){
            id value=pipeShape[key];
            if(![value isKindOfClass:NSNumber.class]||!isfinite([value floatValue])||fabs([value doubleValue])>4096)
                fail(@"Invalid tunnel %@",key);
        }
        rideTunnel=(RideTunnelShape){[pipeShape[@"radius"] floatValue],[pipeShape[@"centerHeight"] floatValue],
                                     [pipeShape[@"clearance"] floatValue]};
        if(rideTunnel.clearance<0||rideTunnel.radius<=rideTunnel.clearance)fail(@"Invalid tunnel clearance");
    }
    ridePass=pass;
    for(int k=0;k<2;k++){
        NRGeometry *g=((__bridge NRVisualResources*)caches[k]).passes[pass]->geometry;
        rideRest[k]=g->objects;
        if(g->objects.length!=objects.count*sizeof(NRInstance))fail(@"Invalid ride scene");
        NSString *actor=spec[k?@"wheel":@"rider"];
        if(![actor isKindOfClass:NSString.class]||!actor.length)fail(@"Missing controlled actor");
        NSString *key=[NSString stringWithFormat:@"batch-%@-0",actor];
        rideSlot[k]=-1;
        for(unsigned i=0;i<objects.count;i++)if([objects[i][@"id"] isEqual:key])rideSlot[k]=i;
        if(rideSlot[k]<0)fail(@"Missing %@",key);
    }
    if(rideSlot[0]==rideSlot[1])fail(@"Use different rider and wheel actors");
    prepareRideTake(spec);
    restartRide();
}
static RideFrame readRideFrame(const RideState *s){
    if(replayPath){
        if(rideCursor>=rideSamples)fail(@"End of take");
        return rideTape[rideCursor];
    }
    RideFrame f={.distance=3.f};
    if(rideDemo){
        f.drive=ride_demo_input(s);
        // A brief front tracking shot turns into the physical chase camera.
        // Record its blend weight so it also works in a controller replay.
        float u=ride_clamp(rideCursor/48.f,0,1);
        f.reveal=1.f-u*u*(3.f-2.f*u);
    }else{
        unsigned taps=atomic_exchange(&rideEdges,0),keys=ride_actions(atomic_load(&rideHeld)|taps);
        f.restart=!!(taps&512);f.center=!!(taps&256);
        float lift=atomic_exchange(&ridePitch,0)*.0008f;
        float turn=((int)!!(keys&128)-(int)!!(keys&64))*2.f+atomic_exchange(&rideDrag,0)*.023f;
        float scroll=atomic_exchange(&rideScroll,0)*.001f;
        if(f.center||f.restart)rideDistance=3.f;
        else{
            f.elevation=ride_clamp(currentRide.elevation+lift,-1.3f,2.6f);
            rideDistance=ride_clamp(rideDistance-scroll,1.3f,6.5f);
            f.distance=ride_mix(currentRide.distance,rideDistance,.28f);
        }
        f.drive=ride_keyboard(keys,f.center||f.restart?0:turn);
    }
    return f;
}
static void rideAdvance(void){
    RideState *s=&riderState;
    currentRide=readRideFrame(s);
    if(recordPath&&rideSamples<RideTakeLimit)rideTape[rideSamples++]=currentRide;
    if(recordPath&&rideCursor==RideTakeLimit)fprintf(stderr,"Take capped at 60 seconds. Riding continues.\n");
    rideCursor++;
    if(currentRide.restart)restartRide();
    if(currentRide.center)s->orbit=0;
    ride_update(s,currentRide.drive,1./30.);
}
static void ridePose(NRDraw *d){
    RideState *s=&riderState;
    simd_float3 center={s->pos[0],s->pos[1]+ride_axle_height(s),s->pos[2]};
    // Preserve the controller's damped heading and pitch. Adjust its boom
    // before constraining the lens to the authored tunnel cross section.
    RideState camera=*s;
    float reveal=currentRide.reveal;
    float radius=ride_clamp(currentRide.distance+.025f*s->speed+.35f*s->flight+.16f*s->impact,1.3f,6.5f);
    if(s->fallTime)radius=ride_mix(radius,fmaxf(radius,3.65f),ride_clamp(s->fallTime*4,0,1));
    float theta=atan2f(s->eye[0]-s->pos[0],s->eye[2]-s->pos[2]);
    theta+=reveal*ride_diff(s->yaw+2.59f,theta);
    radius=ride_mix(radius,1.92f,reveal);
    float rise=1.f+(s->eye[1]-s->pos[1]-1.f)*ride_clamp(radius/3.8f,.42f,1.21f);
    float faceZ=s->pos[2]-.16f+s->pitch*1.15f;
    camera.eye[0]=s->pos[0]+radius*sinf(theta);
    camera.eye[1]=s->pos[1]+ride_mix(rise,1.53f,reveal);
    camera.eye[2]=ride_mix(s->pos[2],faceZ,reveal)+radius*cosf(theta);
    float eye[3];
    ride_view_eye(&camera,currentRide.elevation,rideTunnel,eye);
    float nearFocus=ride_clamp((2.65f-radius)/1.35f,0,1);
    for(int j=0;j<3;j++)d->color[j]=eye[j];
    d->color_to[0]=ride_mix(s->target[0],s->pos[0],reveal);
    d->color_to[1]=ride_mix(s->target[1]+.10f+.38f*nearFocus,s->pos[1]+1.48f,reveal);
    d->color_to[2]=ride_mix(s->target[2],faceZ,reveal);
    d->color[3]=ride_mix(50.f+.54f*s->speed+4.f*s->flight,44.f,reveal);
    for(int k=0;k<2;k++){
        NRGeometry *g=((__bridge NRVisualResources*)caches[k]).passes[ridePass]->geometry;
        // These two caches are private to the preview's serial submission
        // thread. Copy the immutable resting pose; Metal takes vertex bytes.
        NSMutableData *snapshot=[rideRest[k] mutableCopy];
        NRInstance *actors=snapshot.mutableBytes;
        for(int j=0;j<2;j++){
            NRInstance *o=actors+rideSlot[j];
            float pitch=j?fmodf(s->roll,2*M_PI):s->pitch;
            float yaw=s->yaw,lean=s->lean;
            simd_quatf turn=simd_quaternion(yaw,(simd_float3){0,1,0});
            simd_quatf tilt=simd_quaternion(lean,(simd_float3){0,0,1});
            simd_quatf spin=simd_quaternion(pitch,(simd_float3){1,0,0});
            simd_float3 off=o->position.xyz-(simd_float3){0,.32,0};
            o->position.xyz=center+simd_act(turn,simd_act(tilt,simd_act(spin,off)));
            if(!j)o->position.y-=.08f*s->compression;
            float angles[3];
            ride_angles(pitch,yaw,lean,angles);
            o->rotation.xyz=(simd_float3){angles[0],angles[1],angles[2]};
        }
        g->objects=snapshot;
    }
}
