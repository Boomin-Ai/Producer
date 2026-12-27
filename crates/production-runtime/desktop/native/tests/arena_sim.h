#ifndef PRODUCER_ARENA_SIM_H
#define PRODUCER_ARENA_SIM_H
// Metres, radians, integer 120 Hz ticks. Right-handed, +Y up, yaw zero faces -Z.
// All ten seats consume the same absolute view and local movement commands.
#include "arena_input.h"
#include <math.h>
#include <stdint.h>
#include <string.h>

enum {
    ARENA_HZ=120, ARENA_MAG=30, ARENA_RELOAD=150, ARENA_COOLDOWN=16,
    ARENA_MAX_COVER=48, ARENA_MAX_SHOTS=96, ARENA_MAX_MARKS=64,
    ARENA_WARMUP_TICKS=2*ARENA_HZ, ARENA_LIVE_TICKS=60*ARENA_HZ,
    ARENA_POINTS=2, ARENA_FINAL_TICKS=6*ARENA_HZ, ARENA_RESULT_TICKS=3*ARENA_HZ, ARENA_COLS=27, ARENA_ROWS=47,
    ARENA_CELLS=ARENA_COLS*ARENA_ROWS
};
enum { ARENA_COUNTDOWN, ARENA_LIVE, ARENA_RESULT };
#define ARENA_EYE 1.57f
#define ARENA_RADIUS .34f
#define ARENA_SPEED 58.f
#define ARENA_GRAVITY 6.2f
#define ARENA_PI 3.141592654f

typedef struct {
    float x,z,vx,vz,yaw,pitch,stance;
    int alive,team,ammo,reload,cooldown,sprinting,tags,deaths,killer;
    int hitTick,fireTick,outTick;
} ArenaPlayer;
typedef struct {float reaction,aggression,lane,spread;} ArenaScript;
typedef struct {float x,y,z,vx,vy,vz; int active,owner,tick;} ArenaShot;
typedef struct {float x,y,z,nx,ny,nz; int active,owner,tick,victim;} ArenaMark;

// Observation and wayfinding history are advanced for every seat, including a
// human seat. Swapping its driver doesn't change physics or reset awareness.
typedef struct {
    int target,acquired,seen,recover;
    float x,z,vx,vz,eye,wayX,wayZ;
} ArenaSense;
typedef struct {
    int tick,round,phase,phaseTicks,score[2],winner;
    uint32_t seed;
    int coverCount,markIndex;
    ArenaCover cover[ARENA_MAX_COVER];
    ArenaPlayer player[10];
    ArenaScript script[10];
    ArenaShot shot[ARENA_MAX_SHOTS];
    ArenaMark mark[ARENA_MAX_MARKS];
    ArenaSense sense[10];
    unsigned char blocked[ARENA_CELLS];
} ArenaSim;

static inline float arena_clamp(float x,float a,float b){return fmaxf(a,fminf(b,x));}
static inline float arena_eye(const ArenaPlayer *p){return ARENA_EYE-.68f*p->stance;}
static inline int arena_alive(const ArenaSim *s,int team){
    int n=0;
    for(int i=0;i<10;i++)if(s->player[i].team==team)n+=s->player[i].alive;
    return n;
}
static inline int arena_match_won(const ArenaSim *s){
    return s->score[0]>=ARENA_POINTS||s->score[1]>=ARENA_POINTS;
}
static inline void arena_spawn(ArenaSim *s){
    static const float spawn[5]={0,-6,6,-11,11};
    s->round++;
    s->winner=-1;
    s->phase=ARENA_COUNTDOWN;
    s->phaseTicks=ARENA_WARMUP_TICKS;
    s->markIndex=0;
    memset(s->shot,0,sizeof s->shot);
    memset(s->mark,0,sizeof s->mark);
    for(int i=0;i<10;i++){
        ArenaPlayer *p=s->player+i;
        int team=i/5,sign=team?-1:1;
        *p=(ArenaPlayer){.x=spawn[i%5]*sign,.z=21*sign,.yaw=team?ARENA_PI:0,
            .alive=1,.team=team,.ammo=ARENA_MAG,.tags=p->tags,.deaths=p->deaths,
            .killer=-1,.hitTick=-10000,.fireTick=-10000,.outTick=-10000};
        s->sense[i]=(ArenaSense){.target=-1,.seen=-10000,.wayX=p->x,.wayZ=p->z-sign*3};
    }
}
static inline void arena_init(ArenaSim *s,unsigned seed,const ArenaCover *cover,int count){
    // Defaults pair the roles across the centre, with lane in world metres,
    // reaction in seconds, aggression in [0,1] and aim spread in radians.
    static const ArenaScript roles[5]={
        {.34f,.55f,2,.040f},{.48f,.18f,-6,.028f},{.39f,.62f,6,.043f},
        {.31f,.90f,-9,.055f},{.42f,.82f,12,.048f}
    };
    *s=(ArenaSim){.seed=seed};
    for(int i=0;i<10;i++){
        s->script[i]=roles[i%5];
        if(i>=5)s->script[i].lane=-s->script[i].lane;
    }
    for(int i=0;cover&&i<count&&i<ARENA_MAX_COVER;i++){
        ArenaCover c=cover[i];
        if(!isfinite(c.x)||!isfinite(c.z)||!(c.hx>0&&c.hz>0&&c.height>0)||
           c.hx>14||c.hz>24||!isfinite(c.height))continue;
        s->cover[s->coverCount++]=c;
        for(int k=0;k<ARENA_CELLS;k++){
            float x=k%ARENA_COLS-13,z=k/ARENA_COLS-23;
            if(fabsf(x-c.x)<c.hx+.44f&&fabsf(z-c.z)<c.hz+.44f)s->blocked[k]=1;
        }
    }
    arena_spawn(s);
}

// A signed entry axis supplies the surface normal for paint on a bunker.
// Segment fractions in [0,1] are hits, 2 means a miss.
static inline int arena_slab(float p,float d,float lo,float hi,int axis,float *a,float *b,int *face){
    if(fabsf(d)<1e-8f)return p>=lo&&p<=hi;
    float nearT=((d>0?lo:hi)-p)/d,farT=((d>0?hi:lo)-p)/d;
    if(nearT>*a){*a=nearT;*face=d>0?-axis:axis;}
    if(farT<*b)*b=farT;
    return *a<=*b;
}
static inline float arena_box(const ArenaCover *c,float x,float y,float z,
                              float dx,float dy,float dz,float margin,int *face){
    float a=0,b=1,hx=c->hx+margin,hz=c->hz+margin;
    *face=0;
    if(!arena_slab(x,dx,c->x-hx,c->x+hx,1,&a,&b,face)||
       !arena_slab(z,dz,c->z-hz,c->z+hz,3,&a,&b,face)||
       !arena_slab(y,dy,0,c->height,2,&a,&b,face))return 2;
    return a;
}
static inline int arena_clear(const ArenaSim *s,float x,float y,float z,
                               float tx,float ty,float tz,float margin){
    for(int k=0;k<s->coverCount;k++){
        int face;
        if(arena_box(s->cover+k,x,y,z,tx-x,ty-y,tz-z,margin,&face)<=1)return 0;
    }
    return 1;
}

// Visibility and walking have different clearance. On a blocked route find
// the nearest reachable cell to the objective, then skip visible waypoints.
static inline void arena_route(const ArenaSim *s,const ArenaPlayer *p,ArenaSense *m,float x,float z){
    m->wayX=x;m->wayZ=z;
    if(arena_clear(s,p->x,0,p->z,x,0,z,ARENA_RADIUS-.001f))return;
    int16_t prev[ARENA_CELLS],queue[ARENA_CELLS];
    memset(prev,-1,sizeof prev);
    int start=(int)arena_clamp(roundf(p->x)+13,0,26)+ARENA_COLS*(int)arena_clamp(roundf(p->z)+23,0,46);
    int best=start,tail=1;
    float dist=1e6f;
    queue[0]=prev[start]=(int16_t)start;
    for(int head=0;head<tail;head++){
        int k=queue[head],col=k%ARENA_COLS;
        float dx=col-13-x,dz=k/ARENA_COLS-23-z,d=dx*dx+dz*dz;
        if(d<dist){best=k;dist=d;if(d<=.25f)break;}
        int next[]={k-ARENA_COLS,k+ARENA_COLS,col?k-1:-1,col+1<ARENA_COLS?k+1:-1};
        for(int j=0;j<4;j++){
            int n=next[j];
            if(n<0||n>=ARENA_CELLS||prev[n]!=-1||s->blocked[n])continue;
            prev[n]=(int16_t)k;
            queue[tail++]=(int16_t)n;
        }
    }
    for(int k=best;k!=start;k=prev[k]){
        m->wayX=k%ARENA_COLS-13;m->wayZ=k/ARENA_COLS-23;
        if(arena_clear(s,p->x,0,p->z,m->wayX,0,m->wayZ,ARENA_RADIUS-.001f))break;
    }
}

// After a burst, pick the nearest reachable point on a far bunker edge.
// Approaching low cover calls for ducking before the next peek.
static inline void arena_evade(const ArenaSim *s,const ArenaPlayer *p,ArenaSense *m){
    float best=6.f;
    m->wayX=p->x;m->wayZ=p->z;
    for(int k=0;k<s->coverCount;k++){
        const ArenaCover *c=s->cover+k;
        if(c->height<1.14f)continue;
        float x=arena_clamp(p->x,c->x-c->hx*.7f,c->x+c->hx*.7f);
        float z=arena_clamp(p->z,c->z-c->hz*.7f,c->z+c->hz*.7f);
        if(fabsf(c->x-m->x)>fabsf(c->z-m->z))x=c->x+copysignf(c->hx+.7f,c->x-m->x);
        else z=c->z+copysignf(c->hz+.7f,c->z-m->z);
        float d=hypotf(x-p->x,z-p->z);
        if(d<best&&arena_clear(s,p->x,0,p->z,x,0,z,.30f)){
            m->wayX=x;m->wayZ=z;best=d;
        }
    }
}

// Sample sight independently at 12 Hz per participant. A lost opponent's
// last position can be searched, but fresh coordinates require line of sight.
static inline void arena_observe(ArenaSim *s,int i){
    ArenaSense *m=s->sense+i;
    const ArenaPlayer *p=s->player+i;
    if(!p->alive||m->recover>s->tick)return;
    float best=1e6f,sy=sinf(p->yaw),cy=cosf(p->yaw);
    int target=-1;
    for(int j=0;j<10;j++){
        const ArenaPlayer *q=s->player+j;
        if(!q->alive||q->team==p->team)continue;
        float dx=q->x-p->x,dz=q->z-p->z,d=hypotf(dx,dz);
        float bearing=(dx*sy-dz*cy)/fmaxf(d,.01f);
        if(d>32.f-5*s->script[i].aggression)continue;
        if(bearing<-.20f&&d>6&&s->tick-q->fireTick>45)continue;
        float cost=d-4*bearing-(j==m->target?7:0);
        if(cost>=best||!arena_clear(s,p->x,arena_eye(p),p->z,q->x,arena_eye(q),q->z,0))continue;
        best=cost;target=j;
    }
    const ArenaScript *r=s->script+i;
    if(m->target>=0&&s->tick-m->acquired>r->reaction*ARENA_HZ+28+35*r->aggression){
        m->target=-1;
        m->recover=s->tick+264-(int)(110*r->aggression);
        arena_evade(s,p,m);
        return;
    }
    if(target>=0){
        const ArenaPlayer *q=s->player+target;
        if(target!=m->target)m->acquired=s->tick;
        m->x=q->x;m->z=q->z;m->vx=q->vx;m->vz=q->vz;m->eye=arena_eye(q);
        m->seen=s->tick;
    }
    m->target=target;
    float age=(ARENA_LIVE_TICKS-s->phaseTicks)/(float)ARENA_HZ;
    float sign=p->team?-1.f:1.f;
    float x=r->lane,z=sign*(9-age*(3+3*r->aggression));
    if(age>7){
        // Sweep alternating lanes if the opposing team has broken contact.
        float t=age-7+i%5;
        x=10*sinf(.57f*t);z=12*cosf(.57f*t)*sign;
    }
    if(s->tick-m->seen<3*ARENA_HZ){x=m->x;z=m->z;}
    else{
        int latest=s->tick-2*ARENA_HZ;
        for(int j=p->team*5;j<p->team*5+5;j++){
            const ArenaSense *a=s->sense+j;
            if(a->seen>latest){x=a->x;z=a->z;latest=a->seen;}
        }
    }
    arena_route(s,p,m,arena_clamp(x,-13,13),arena_clamp(z,-23,23));
}

// Stateless noise indexed by seat, time and purpose. Sampling a bot twice or
// replacing a seat with recorded controls cannot consume another bot's RNG.
static inline float arena_noise(const ArenaSim *s,int i,int index,uint32_t salt){
    uint32_t v=s->seed+0x9e3779b9u*(uint32_t)i+0x85ebca6bu*(uint32_t)index+salt;
    v=(v^(v>>16))*0x7feb352du;
    v=(v^(v>>15))*0x846ca68bu;
    return (v^(v>>16))*(2.f/4294967296.f)-1.f;
}
static inline ArenaInput arena_bot_input(const ArenaSim *s,int i){
    const ArenaPlayer *p=s->player+i;
    const ArenaSense *m=s->sense+i;
    const ArenaScript *r=s->script+i;
    ArenaInput in={.yaw=p->yaw,.pitch=p->pitch};
    if(!p->alive||s->phase!=ARENA_LIVE)return in;
    float aggression=arena_clamp(r->aggression,0,1);
    float dx=m->wayX-p->x,dz=m->wayZ-p->z,length=fmaxf(hypotf(dx,dz),.01f);
    float mx=dx/length,mz=dz/length;
    float yaw=length<.1f?p->yaw:atan2f(dx,-dz),pitch=0;
    int engaged=m->target>=0;
    in.reload=p->ammo<=(engaged?0:8);
    in.sprint=!engaged&&length>2.f;
    in.crouch=!!(p->reload||in.reload);
    if(m->recover>s->tick){
        yaw=atan2f(m->x-p->x,p->z-m->z);
        in.crouch=length<1.8f;
        in.sprint=0;
        if(length<.3f)mx=mz=0;
    }else if(engaged){
        float tx=m->x-p->x,tz=m->z-p->z,d=fmaxf(.01f,hypotf(tx,tz));
        float travel=d/ARENA_SPEED,lead=.45f*travel+(s->tick-m->seen)/(float)ARENA_HZ;
        float spread=r->spread*(2.35f+.45f*aggression);
        int burst=(s->tick+11*i)/ARENA_COOLDOWN;
        yaw=atan2f(tx+m->vx*lead,-tz-m->vz*lead)+spread*arena_noise(s,i,burst,17);
        float up=m->eye-.15f-arena_eye(p)+.5f*ARENA_GRAVITY*travel*travel;
        pitch=atan2f(up,d)+spread*.55f*arena_noise(s,i,burst,41);
        float strafe=.86f*arena_noise(s,i,(s->tick+23*i)/107,84);
        float push=arena_clamp((d-24+9*aggression)/15,-.64f,.52f);
        if(in.crouch)push=-.8f;
        mx=push*mx-strafe*tz/d;mz=push*mz+strafe*tx/d;
        // Wait to identify a new opponent. Lower aggression leaves a longer
        // gap between bursts, independently of the shared marker cycle.
        int ready=s->tick-m->acquired>=r->reaction*ARENA_HZ;
        in.fire=ready&&!in.crouch&&fabsf(remainderf(yaw-p->yaw,2*ARENA_PI))<.09f;
    }
    float turn=arena_clamp(.23f*remainderf(yaw-p->yaw,2*ARENA_PI),-.032f,.032f);
    in.yaw=remainderf(p->yaw+turn,2*ARENA_PI);
    in.pitch+=arena_clamp(.24f*(pitch-p->pitch),-.016f,.016f);
    float sy=sinf(in.yaw),cy=cosf(in.yaw),scale=1/fmaxf(1,hypotf(mx,mz));
    in.forward=(mx*sy-mz*cy)*scale;
    in.right=(mx*cy+mz*sy)*scale;
    return in;
}

static inline void arena_collide(const ArenaSim *s,ArenaPlayer *p){
    for(int k=0;k<s->coverCount;k++){
        const ArenaCover *c=s->cover+k;
        float x=p->x-c->x,z=p->z-c->z;
        float dx=x-arena_clamp(x,-c->hx,c->hx),dz=z-arena_clamp(z,-c->hz,c->hz);
        float d2=dx*dx+dz*dz;
        if(d2>=ARENA_RADIUS*ARENA_RADIUS)continue;
        if(d2>0){
            float push=ARENA_RADIUS/sqrtf(d2)-1;
            p->x+=dx*push;p->z+=dz*push;
        }else if(c->hx-fabsf(x)<c->hz-fabsf(z)){
            p->x=c->x+copysignf(c->hx+ARENA_RADIUS,x);
        }else p->z=c->z+copysignf(c->hz+ARENA_RADIUS,z);
    }
    p->x=arena_clamp(p->x,-14+ARENA_RADIUS,14-ARENA_RADIUS);
    p->z=arena_clamp(p->z,-24+ARENA_RADIUS,24-ARENA_RADIUS);
}
static inline void arena_separate(ArenaSim *s){
    for(int i=0;i<10;i++){
        ArenaPlayer *p=s->player+i;
        if(!p->alive)continue;
        for(int j=i+1;j<10;j++){
            ArenaPlayer *q=s->player+j;
            if(!q->alive)continue;
            float dx=q->x-p->x,dz=q->z-p->z,d2=dx*dx+dz*dz;
            if(d2>=4*ARENA_RADIUS*ARENA_RADIUS)continue;
            if(d2==0){dx=.001f;d2=dx*dx;}
            float push=ARENA_RADIUS/sqrtf(d2)-.5f;
            p->x-=dx*push;p->z-=dz*push;q->x+=dx*push;q->z+=dz*push;
        }
        arena_collide(s,p);
    }
}

static inline void arena_drive(ArenaSim *s,int i,ArenaInput in){
    ArenaPlayer *p=s->player+i;
    if(!p->alive)return;
    if(isfinite(in.yaw))p->yaw=remainderf(in.yaw,2*ARENA_PI);
    if(isfinite(in.pitch))p->pitch=arena_clamp(in.pitch,-1.48f,1.48f);
    if(s->phase!=ARENA_LIVE)return;
    if(p->cooldown)p->cooldown--;
    if(p->reload&&--p->reload==0)p->ammo=ARENA_MAG;
    if(!p->reload&&p->ammo<ARENA_MAG&&(in.reload||!p->ammo))p->reload=ARENA_RELOAD;
    p->stance+=arena_clamp((in.crouch?1.f:0.f)-p->stance,-.05f,.05f);
    float sy=sinf(p->yaw),cy=cosf(p->yaw);
    if(in.fire&&!p->reload&&!p->cooldown){
        for(int j=0;j<ARENA_MAX_SHOTS;j++)if(!s->shot[j].active){
            float flat=ARENA_SPEED*cosf(p->pitch);
            // Start at the sight, so a barrel poking through a wall cannot
            // spawn a ball on its far side.
            s->shot[j]=(ArenaShot){p->x,arena_eye(p),p->z,flat*sy,
                ARENA_SPEED*sinf(p->pitch),-flat*cy,1,i,s->tick};
            p->ammo--;p->fireTick=s->tick;p->cooldown=ARENA_COOLDOWN;
            break;
        }
    }
    float f=arena_clamp(in.forward,-1,1),r=arena_clamp(in.right,-1,1);
    p->sprinting=in.sprint&&!in.crouch&&!in.fire&&!p->reload&&f>.2f;
    float speed=(p->sprinting?7.4f:4.65f)*(1-.52f*p->stance)/fmaxf(1,hypotf(f,r));
    float ax=speed*(f*sy+r*cy)-p->vx,az=speed*(r*sy-f*cy)-p->vz;
    float gain=fminf(1,(45.f/ARENA_HZ)/fmaxf(.001f,hypotf(ax,az)));
    p->vx+=gain*ax;p->vz+=gain*az;
    p->x+=p->vx/ARENA_HZ;p->z+=p->vz/ARENA_HZ;
}

// A finite torso cylinder and smaller helmet sphere. Intersect in the
// moving player's frame so a fast crossing is registered between ticks.
static inline float arena_body(float x,float y,float z,float dx,float dy,float dz,float eye){
    float a=dx*dx+dz*dz,b=x*dx+z*dz,c=x*x+z*z-.29f*.29f;
    float entry=0,exit=1,disc=b*b-a*c,best=2;
    int face;
    if(disc>=0&&(a>1e-10f||c<=0)){
        if(a>1e-10f){
            float root=sqrtf(disc);
            entry=fmaxf(0,(-b-root)/a);exit=fminf(1,(-b+root)/a);
        }
        if(entry<=exit&&arena_slab(y,dy,.02f,eye-.13f,2,&entry,&exit,&face))best=entry;
    }
    y-=eye+.02f;
    a+=dy*dy;b+=y*dy;c=x*x+z*z+y*y-.23f*.23f;
    if(c<=0)return 0;
    disc=b*b-a*c;
    if(disc>=0&&a>1e-10f){
        float t=(-b-sqrtf(disc))/a;
        if(t>=0&&t<=1&&t<best)best=t;
    }
    return best;
}
static inline void arena_flight(ArenaSim *s){
    // Resolve all impacts before removing players. Earliest time wins tag
    // credit, and an exchange in the same tick can eliminate both sides.
    float first[10];
    for(int j=0;j<10;j++)first[j]=2;
    for(int k=0;k<ARENA_MAX_SHOTS;k++){
        ArenaShot *b=s->shot+k;
        if(!b->active)continue;
        float dx=b->vx/ARENA_HZ,dy=(b->vy-.5f*ARENA_GRAVITY/ARENA_HZ)/ARENA_HZ,dz=b->vz/ARENA_HZ;
        b->vy-=ARENA_GRAVITY/ARENA_HZ;
        float t=2;
        int face=0,victim=-1;
        if(b->y+dy<=0&&dy<0){t=-b->y/dy;face=2;}
        if(fabsf(b->x+dx)>=14&&dx!=0){
            float u=(copysignf(14,dx)-b->x)/dx;
            if(u<t){t=u;face=dx>0?-1:1;}
        }
        if(fabsf(b->z+dz)>=24&&dz!=0){
            float u=(copysignf(24,dz)-b->z)/dz;
            if(u<t){t=u;face=dz>0?-3:3;}
        }
        for(int j=0;j<s->coverCount;j++){
            int normal;
            float u=arena_box(s->cover+j,b->x,b->y,b->z,dx,dy,dz,0,&normal);
            if(u<t){t=u;face=normal;}
        }
        for(int j=0;j<10;j++){
            const ArenaPlayer *q=s->player+j;
            if(!q->alive||q->team==s->player[b->owner].team)continue;
            float ox=q->vx/ARENA_HZ,oz=q->vz/ARENA_HZ;
            float u=arena_body(b->x-q->x+ox,b->y,b->z-q->z+oz,dx-ox,dy,dz-oz,arena_eye(q));
            if(u<t){t=u;victim=j;}
        }
        b->x+=dx*fminf(t,1);b->y+=dy*fminf(t,1);b->z+=dz*fminf(t,1);
        if(t>1){
            if(b->y>8||s->tick-b->tick>=ARENA_HZ)b->active=0;
            continue;
        }
        b->active=0;
        ArenaMark *m=s->mark+s->markIndex;
        s->markIndex=(s->markIndex+1)%ARENA_MAX_MARKS;
        *m=(ArenaMark){b->x,b->y,b->z,(face==1)-(face==-1),(face==2)-(face==-2),
            (face==3)-(face==-3),1,b->owner,s->tick,victim};
        if(victim>=0){
            m->nx=-b->vx/ARENA_SPEED;m->ny=-b->vy/ARENA_SPEED;m->nz=-b->vz/ARENA_SPEED;
            if(t<first[victim]){
                first[victim]=t;
                s->player[victim].killer=b->owner;
            }
        }
    }
    for(int i=0;i<10;i++)if(first[i]<=1){
        ArenaPlayer *q=s->player+i,*owner=s->player+q->killer;
        q->alive=q->sprinting=0;q->vx=q->vz=0;
        q->outTick=owner->hitTick=s->tick;
        q->deaths++;owner->tags++;
    }
}

// This is the only clock. The caller may supply any mix of live, scripted
// or recorded seats. Replay never needs to ask a bot to generate commands.
static inline void arena_step(ArenaSim *s,const ArenaInput in[10]){
    s->tick++;
    if(s->phase==ARENA_RESULT){
        if(--s->phaseTicks==0){
            if(arena_match_won(s)){
                s->score[0]=s->score[1]=s->round=0;
                for(int i=0;i<10;i++)s->player[i].tags=s->player[i].deaths=0;
            }
            arena_spawn(s);
        }
        return;
    }
    float x[10],z[10];
    for(int i=0;i<10;i++){
        x[i]=s->player[i].x;z[i]=s->player[i].z;
        arena_drive(s,i,in[i]);
    }
    if(s->phase==ARENA_COUNTDOWN){
        if(--s->phaseTicks==0){
            s->phase=ARENA_LIVE;
            s->phaseTicks=ARENA_LIVE_TICKS;
        }
        return;
    }
    // Repeat the separation pass for a player pushed against a bunker.
    for(int pass=0;pass<2;pass++)arena_separate(s);
    for(int i=0;i<10;i++){
        ArenaPlayer *p=s->player+i;
        p->vx=(p->x-x[i])*ARENA_HZ;
        p->vz=(p->z-z[i])*ARENA_HZ;
    }
    arena_flight(s);
    s->phaseTicks--;
    int a=arena_alive(s,0),b=arena_alive(s,1);
    if(!a||!b||!s->phaseTicks){
        s->winner=a==b?-1:a>b?0:1;
        if(s->winner>=0)s->score[s->winner]++;
        s->phase=ARENA_RESULT;
        s->phaseTicks=arena_match_won(s)?ARENA_FINAL_TICKS:ARENA_RESULT_TICKS;
        // End scoring on this tick. Keep the paint marks during the result
        // hold, and avoid suspended projectiles and running in place.
        memset(s->shot,0,sizeof s->shot);
        for(int i=0;i<10;i++){
            ArenaPlayer *p=s->player+i;
            p->vx=p->vz=0;
            p->sprinting=p->reload=0;
        }
    }else arena_observe(s,s->tick%10);
}
#endif
