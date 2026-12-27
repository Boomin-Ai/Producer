#ifndef PRODUCER_RIDE_CONTROL_H
#define PRODUCER_RIDE_CONTROL_H
// Private native preview controller. Metres, seconds, radians. One shared
// immutable course during simulation. Reload on the render thread before init.
#include <math.h>
#include <string.h>
#include "arena_input.h"

enum { RideGap=1, RideCheckpoint=2, RideTunnel=4, RideFinish=8, RideCapacity=2048 };
typedef struct { float x,y,z,halfWidth,bankDegrees; int flags; } RideRow;
#define RIDE(x,y,z,w,b,f) {x,y,z,w,b,f},
static RideRow ride_rows[RideCapacity]={
#include "../../../../../scripts/authoring/native-stage/ride-course.inc"
};
#undef RIDE
#define RIDE(x,y,z,w,b,f) +1
static int ride_count=0
#include "../../../../../scripts/authoring/native-stage/ride-course.inc"
;
#undef RIDE

typedef struct { float forward,right; int jump; float orbit; int reset; float weight; } RideInput;
typedef struct {
    float pos[3],vel[3],eye[3],target[3],eyeVelocity[3],targetVelocity[3];
    float yaw,roll,lean,pitch,speed,wheelSpeed,orbit,cameraYaw;
    float jumpBuffer,coyote,impact,flight,compression;
    int grounded,checkpoint,jumps,respawns,finished,jumpHeld,resetHeld;
    float leanRate,travel,fallTime;
    int falls,retries,legacy;
    double accumulator;
} RideState;
typedef struct { float floor,dx,dz,center,xRadius,track; int row,contact; } RideSample;

static inline float ride_clamp(float v,float a,float b){return fmaxf(a,fminf(v,b));}
static inline float ride_mix(float a,float b,float t){return a+(b-a)*t;}
static inline float ride_diff(float a,float b){return remainderf(a-b,6.28318530718f);}
static inline RideInput ride_from_input(ParticipantInput in){
    float scale=1.f/fmaxf(1.f,hypotf(in.forward,in.right));
    return (RideInput){.forward=in.forward*scale,.right=in.right*scale,.jump=!!in.jump,
        .reset=!!in.reset,.orbit=ride_clamp(in.orbit,-5,5),.weight=ride_clamp(in.weight,-1,1)};
}
static inline int ride_load(const RideRow *rows,int count){
    if(!rows||count<2||count>RideCapacity)return 0;
    for(int i=0;i<count;i++){
        const RideRow r=rows[i];
        if(!isfinite(r.x)||!isfinite(r.y)||!isfinite(r.z)||!isfinite(r.halfWidth)||
           !isfinite(r.bankDegrees)||r.halfWidth<.1f||r.halfWidth>1000||
           fabsf(r.bankDegrees)>70||fabsf(r.x)>1e5f||fabsf(r.z)>1e5f||fabsf(r.y)>1e5f||
           r.flags<0||r.flags>15||(i&&rows[i-1].z-r.z<.01f))return 0;
    }
    memmove(ride_rows,rows,(size_t)count*sizeof(*rows));
    ride_count=count;return 1;
}
// Match the actual two rendered triangles. Linear interpolation of bank angle
// alone would float the tire over the inside of a bank transition.
static inline RideSample ride_sample(float x,float z){
    int i=0,hi=ride_count-1;
    while(hi-i>1){int mid=(hi+i)/2;if(z<=ride_rows[mid].z)i=mid;else hi=mid;}
    const RideRow a=ride_rows[i],b=ride_rows[i+1];
    const float t=ride_clamp((z-a.z)/(b.z-a.z),0,1);
    const float w=ride_mix(a.halfWidth,b.halfWidth,t),cx=ride_mix(a.x,b.x,t);
    const float left=a.x-a.halfWidth,right=b.x+b.halfWidth;
    const float u=tanf(a.bankDegrees*.01745329252f),v=tanf(b.bankDegrees*.01745329252f);
    const float x0=ride_mix(left,right,t),y0=a.y-u*a.halfWidth,y1=b.y+v*b.halfWidth;
    const float dx=x<x0?v:u,dz=(y1-y0-dx*(right-left))/(b.z-a.z);
    int inside=z<=a.z&&z>=b.z&&fabsf(x-cx)<=w&&(!(a.flags&RideGap)||z==a.z);
    RideSample s={ride_mix(y0,y1,t)+dx*(x-x0),dx,dz,cx,w,ride_mix(a.y,b.y,t),i,inside};
    return s;
}
static inline float ride_center(float z){return ride_sample(0,z).center;}
static inline float ride_heading(float z){
    return atan2f(ride_center(z+1.75f)-ride_center(z-3.25f),5.f);
}
// Physical key bits stay distinct until input sampling, so releasing W
// cannot cancel a held up arrow (and vice versa).
enum { RideWeightLeft=1u<<10, RideWeightRight=1u<<11 };
static inline unsigned ride_button(unsigned code){
    switch(code){
        case 13:return 1;
        case 1:return 2;
        case 0:return 4;
        case 2:return 8;
        case 49:return 16;
        case 15:return 32;
        case 12:return 64;
        case 14:return 128;
        case 8:return 256;
        case 36:return 512;
        case 126:return 1u<<10;
        case 125:return 2u<<10;
        case 123:return 4u<<10;
        case 124:return 8u<<10;
        case 6:return 1u<<14;  // Z
        case 7:return 2u<<14;  // X
        case 38:return 1u<<16; // J
        case 37:return 2u<<16; // L
        default:return 0;
    }
}
static inline unsigned ride_actions(unsigned held){
    return (held&1023u)|((held>>10)&15u)|(((held>>4)|(held>>6))&(RideWeightLeft|RideWeightRight));
}
static inline RideInput ride_keyboard(unsigned keys,float orbit){
    return ride_from_input((ParticipantInput){
        .forward=!!(keys&1)-!!(keys&2),.right=!!(keys&8)-!!(keys&4),
        .jump=!!(keys&16),.reset=!!(keys&32),.orbit=orbit,
        .weight=!!(keys&RideWeightRight)-!!(keys&RideWeightLeft)
    });
}
// Project the rounded tyre profile onto the contact normal. At a steep
// lean the shoulder supports the wheel and the axle drops toward the road.
static inline float ride_axle_height(const RideState *s){
    if(s->legacy||!s->grounded)return .32f;
    RideSample road=ride_sample(s->pos[0],s->pos[2]);
    float cs=cosf(s->yaw),sn=sinf(s->yaw),cl=cosf(s->lean),sl=sinf(s->lean);
    float cross=road.dx*cs-road.dz*sn;
    float axis=fabsf(sl-cross*cl),radial=hypotf(cl+cross*sl,road.dx*sn+road.dz*cs);
    float tread=fmaxf(.32f*radial,.319f*radial+.055f*axis);
    float shoulder=fmaxf(.296f*radial+.108f*axis,.251f*radial+.115f*axis);
    return ride_clamp(fmaxf(tread,shoulder),.128f,.45f);
}
// A short lead on the angle gives the player time to release the key
// before the mouse passes through vertical.
static inline int ride_correction(const RideState *s){
    if(s->fallTime||s->finished||s->speed<.1f)return 0;
    float tip=s->lean+.2f*s->leanRate;
    return tip>.15f?1:tip<-.15f?-1:0;
}

// The wheel spins about its axle and leans in rider space before turning.
// Metal's rotate_xyz applies Z * Y * X. Factor Y * Z * X into that order.
// At gimbal lock, lean is zero and the original yaw and pitch are sufficient.
static inline void ride_angles(float pitch,float yaw,float lean,float out[3]){
    const float sy=sinf(yaw),cy=cosf(yaw),sl=sinf(lean),cl=cosf(lean);
    const float cosY=hypotf(cy*cl,sl);
    if(cosY<1e-6f){out[0]=pitch;out[1]=yaw;out[2]=0;return;}
    out[0]=pitch+atan2f(sy*sl,cy);
    out[1]=atan2f(sy*cl,cosY);
    out[2]=atan2f(sl,cy*cl);
}

typedef struct { float radius,centerHeight,clearance; } RideTunnelShape;
// Apply the constraint to the final view, including manual elevation.
// The chase spring remains unconstrained, so orbiting through the opening
// does not inject velocity into the solver. Unconfigured courses opt out.
static inline void ride_view_eye(const RideState *s,float elevation,RideTunnelShape tunnel,float eye[3]){
    const float limit=tunnel.radius-tunnel.clearance;
    memcpy(eye,s->eye,sizeof s->eye);
    eye[1]+=elevation;
    if(limit<=0)return;
    float nearest=4,centerX=0,centerY=0;
    for(int i=0;i<ride_count-1;i++){
        if(!(ride_rows[i].flags&RideTunnel))continue;
        const RideRow a=ride_rows[i],b=ride_rows[i+1];
        float distance=fmaxf(0,fmaxf(eye[2]-a.z,b.z-eye[2]));
        if(distance>=nearest)continue;
        nearest=distance;
        float t=ride_clamp((eye[2]-a.z)/(b.z-a.z),0,1);
        centerX=ride_mix(a.x,b.x,t);
        centerY=ride_mix(a.y,b.y,t)+tunnel.centerHeight;
        if(distance==0)break;
    }
    if(nearest>=4)return;
    float dx=eye[0]-centerX,dy=eye[1]-centerY;
    float radius=hypotf(dx,dy);
    if(radius<=limit)return;
    // Ease in before reaching the entrance ring and out after clearing it.
    float u=ride_clamp((4-nearest)/3.25f,0,1);
    float correction=(1-limit/radius)*u*u*(3-2*u);
    eye[0]-=dx*correction;
    eye[1]-=dy*correction;
}

// Exact critically damped response to a piecewise constant camera goal.
static inline void ride_spring(float *x,float *v,float goal,float omega){
    const float h=1.f/120,offset=*x-goal,a=*v+omega*offset,decay=expf(-omega*h);
    *x=goal+(offset+a*h)*decay;
    *v=(*v-omega*a*h)*decay;
}
static inline void ride_camera(RideState *s,int snap){
    float heading=ride_heading(s->pos[2])+s->orbit;
    if(snap)s->cameraYaw=heading;
    else s->cameraYaw+=.068f*ride_diff(heading,s->cameraYaw);
    float x=sinf(s->cameraYaw),z=cosf(s->cameraYaw);
    float reach=4.28f+.058f*s->speed+.75f*s->flight+.51f*s->impact;
    float h=s->pos[1],lead=.072f*s->speed;
    float focus[3]={s->pos[0]-x*lead,h+1.01f-.09f*s->flight,s->pos[2]-z*lead};
    if(!s->legacy){
        // Follow halfway from axle to head so a spill stays in portrait.
        float shift=.58f*sinf(s->lean);
        focus[0]-=shift*cosf(s->yaw);focus[2]+=shift*sinf(s->yaw);
        focus[1]-=.52f*ride_clamp(s->fallTime*4,0,1);
    }
    float camera[3]={s->pos[0]+reach*x,h+2.37f+.39f*s->flight+.18f*s->impact,s->pos[2]+reach*z};
    RideSample behind=ride_sample(camera[0],camera[2]);
    if(behind.contact)camera[1]=fmaxf(camera[1],behind.floor+1.08f);
    for(int j=0;j<3;j++){
        if(snap){s->eye[j]=camera[j];s->target[j]=focus[j];s->eyeVelocity[j]=s->targetVelocity[j]=0;}
        else{
            ride_spring(&s->eye[j],&s->eyeVelocity[j],camera[j],j==1?13:19);
            ride_spring(&s->target[j],&s->targetVelocity[j],focus[j],j==1?22:33);
        }
    }
}
static inline void ride_spawn(RideState *s){
    const RideRow r=ride_rows[s->checkpoint];
    s->pos[0]=r.x;s->pos[1]=r.y;s->pos[2]=r.z;
    memset(s->vel,0,sizeof s->vel);
    s->speed=s->wheelSpeed=s->roll=s->pitch=s->lean=s->orbit=0;
    s->leanRate=s->travel=s->fallTime=0;
    s->flight=s->impact=s->jumpBuffer=s->compression=0;
    s->grounded=1;s->coyote=.105f;s->finished=0;
    s->yaw=ride_heading(r.z);
    ride_camera(s,1);
}
static inline void ride_init(RideState *s){
    memset(s,0,sizeof *s);
    for(int i=0;i<ride_count;i++)if(ride_rows[i].flags&RideCheckpoint){s->checkpoint=i;break;}
    ride_spawn(s);
}
// Roll is an inverted pendulum about the ground contact. Positive roll
// tips the mouse to its left, positive weight moves it to its right.
// The small off-axis load keeps even a straight, flat run from balancing
// itself forever. The stand steadies a stopped rider. Launch assistance
// fades with travel and repeated spills soften the next attempt at a gate.
static inline void ride_balance(RideState *s,float weight,float lateral,float bank,int landed){
    const float h=1.f/120;
    if(s->fallTime>0){
        s->fallTime+=h;
        float side=ride_clamp(bank,-.45f,.45f)+copysignf(1.31f,s->lean);
        ride_spring(&s->lean,&s->leanRate,side,15);
        return;
    }
    s->travel+=s->speed*h;
    float moving=s->finished?0:ride_clamp(s->speed/3.f,0,1);
    float launch=ride_clamp((s->travel-5)/17,0,1);
    float assist=ride_clamp(s->retries/3.f,0,1);
    float gravity=ride_mix(1.5f,7.2f,launch)*(1-.4f*assist);
    weight=s->finished?0:ride_clamp(weight,-1,1);
    float torque;
    if(s->grounded){
        float stand=-28*s->lean-7*s->leanRate-5*weight;
        float roll=gravity*sinf(s->lean+.014f)+.42f*lateral-3.6f*bank
                   -(4.3f+assist)*s->leanRate-9*weight;
        torque=ride_mix(stand,roll,moving);
        if(landed)s->leanRate+=1.25f*s->impact*sinf(s->lean-bank);
    }else{
        // No ground reaction in flight. Carry roll through the jump with
        // less weight authority until the tyre takes the landing load.
        torque=-1.6f*s->leanRate-2.6f*weight;
    }
    s->leanRate=ride_clamp(s->leanRate+torque*h,-4,4);
    s->lean=ride_clamp(s->lean+h*s->leanRate,-1.1f,1.1f);
    if(s->grounded&&!s->finished&&fabsf(s->lean)>.78f){
        s->fallTime=h;s->falls++;s->retries++;
        s->jumpBuffer=s->coyote=0;
    }
}
static inline void ride_step(RideState *s,RideInput in){
    const float h=1.f/120,r=.32f;
    float *p=s->pos,*v=s->vel;
    s->orbit=ride_diff(s->orbit+ride_clamp(in.orbit,-5,5)*h,0);
    const float sn=sinf(s->cameraYaw),cs=cosf(s->cameraYaw);
    float ix=ride_clamp(in.right,-1,1),iz=ride_clamp(in.forward,-1,1);
    int falling=s->fallTime>0;
    float input=hypotf(ix,iz),scale=s->finished||falling?0:9.5f/fmaxf(1,input);
    const float tx=scale*(ix*cs-iz*sn),tz=scale*(-iz*cs-ix*sn);
    const RideSample from=ride_sample(p[0],p[2]);
    int contact=s->grounded;
    if(contact)s->coyote=.105f;
    if(s->jumpBuffer>0&&s->coyote>0&&!s->finished&&!falling){
        s->grounded=contact=0;
        s->coyote=s->jumpBuffer=0;s->jumps++;
        v[1]=7.45f+ride_clamp(v[1]*.35f,-.5f,1);
    }
    s->jumpBuffer=fmaxf(0,s->jumpBuffer-h);
    s->coyote=fmaxf(0,s->coyote-h);
    // Powered wheel with finite longitudinal torque and lateral tire grip.
    // Releasing the stick coasts. Air control can trim but never stop a leap.
    int drive=input>.015f&&!s->finished;
    float ax=tx-v[0],az=tz-v[2],err=hypotf(ax,az);
    float accel=contact?(falling?28.f:drive?22.f:s->finished?12.f:5.f):drive?4.75f:0;
    float k=fminf(accel/fmaxf(err,.0001f),contact?11.f:2.f);
    ax*=k;az*=k;
    if(contact&&s->speed>.08f){
        float down=3.4f/(1+from.dx*from.dx+from.dz*from.dz);
        ax-=from.dx*down;az-=from.dz*down;
    }
    v[0]+=ax*h;v[2]+=az*h;
    s->speed=hypotf(v[0],v[2]);
    float turn=0;
    if(s->speed>.09f){
        turn=ride_clamp(ride_diff(atan2f(-v[0],-v[2]),s->yaw)*12,-6,6);
        s->yaw+=turn*h;
    }
    const float beforeY=p[1];
    p[0]+=v[0]*h;p[2]+=v[2]*h;
    RideSample to=ride_sample(p[0],p[2]);
    p[1]+=h*(v[1]-9.f*h);v[1]-=18.f*h;
    float tangent=to.dx*v[0]+to.dz*v[2];
    s->impact*=.956f;
    // Only cross a surface from above. Never grab the underside of a ramp.
    s->grounded=to.contact&&((contact&&from.contact)||
        (beforeY>=to.floor-tangent*h-.004f&&p[1]<=to.floor&&v[1]<=tangent));
    if(s->grounded){
        if(!contact)s->impact=ride_clamp((tangent-v[1])*.105f,0,1);
        p[1]=to.floor;v[1]=tangent;
        s->wheelSpeed=hypotf(s->speed,tangent)/r;
    }else{
        s->wheelSpeed*=.999f;
    }
    s->roll-=s->wheelSpeed*h;
    s->flight+=.075f*((s->grounded?0.f:1.f)-s->flight);
    float bank=atanf(to.dx*cosf(s->yaw)-to.dz*sinf(s->yaw));
    if(s->legacy){
        // Version 1 takes captured steering only and used cosmetic lean.
        float lean=ride_clamp(.033f*s->speed*turn,-.44f,.44f)+(s->grounded?.63f*bank:0);
        s->lean+=.084f*(lean-s->lean);
    }else ride_balance(s,in.weight,ax*cosf(s->yaw)-az*sinf(s->yaw),bank,s->grounded&&!contact);
    if(s->grounded&&!s->fallTime){
        int index=to.row;
        if(p[2]<=ride_rows[ride_count-1].z)index=ride_count-1;
        if(index>s->checkpoint&&(ride_rows[index].flags&RideCheckpoint)){
            s->checkpoint=index;s->retries=0;
        }
        if(ride_rows[index].flags&RideFinish)s->finished=1;
    }
    float pitch=.008f*(ax*sinf(s->yaw)+az*cosf(s->yaw))-.011f*s->speed-.08f*s->impact;
    if(s->grounded)pitch+=.41f*atan2f(tangent,fmaxf(s->speed,.03f));
    else pitch+=.012f*v[1];
    s->pitch+=.096f*(pitch-s->pitch);
    s->compression+=.17f*(s->impact-s->compression);
    if(s->fallTime>=.9f||p[1]<to.track-3.3f||fabsf(p[0]-to.center)>to.xRadius+8||
       p[2]>ride_rows[0].z+6||p[2]<ride_rows[ride_count-1].z-6){
        s->respawns++;ride_spawn(s);return;
    }
    ride_camera(s,0);
}
// Latch rising edges even when an input sample falls between physics steps.
static inline void ride_update(RideState *s,RideInput in,double dt){
    if(!isfinite(dt)||dt<0)return;
    if(in.reset&&!s->resetHeld){s->respawns++;ride_spawn(s);}
    if(in.jump&&!s->jumpHeld)s->jumpBuffer=.135f;
    s->jumpHeld=in.jump;s->resetHeld=in.reset;
    s->accumulator+=fmin(dt,.25);
    while(s->accumulator+1e-12>=1./120){
        ride_step(s,in);
        s->accumulator-=1./120;
    }
}
// Deterministic pilot uses ordinary controls and the player's contact rules.
// Look ahead through bends and take off just before the marked ramp lip.
static inline RideInput ride_demo_input(const RideState *s){
    RideInput in={0};
    if(s->finished)return in;
    float x=ride_center(s->pos[2]-3.8f)-s->pos[0];
    float dz=3.8f,l=hypotf(x,dz);
    float sn=sinf(s->cameraYaw),cs=cosf(s->cameraYaw);
    in.forward=(dz*cs-x*sn)/l;in.right=(x*cs+dz*sn)/l;
    // Shift into the approaching bend, then damp the roll. The pilot has
    // the same weight authority as a player, including during jumps.
    float bend=ride_diff(ride_heading(s->pos[2]-4.5f),ride_heading(s->pos[2]));
    float target=ride_clamp(2.f*bend,-.22f,.22f);
    in.weight=ride_clamp(2.7f*(s->lean-target)+.48f*s->leanRate,-1,1);
    for(int i=0;i<ride_count;i++)if(ride_rows[i].flags&RideGap){
        float remaining=s->pos[2]-ride_rows[i].z;
        if(remaining>0&&remaining<1.85f&&s->grounded)in.jump=1;
    }
    return in;
}
#endif
