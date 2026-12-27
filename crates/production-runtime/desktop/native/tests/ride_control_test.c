#include "ride_control.h"
#include <stdio.h>
#include <assert.h>
static RideState demo(int rate){
    RideState s;
    ride_init(&s);
    float left=0,right=0;
    for(int i=0;i<rate*20;i++){
        int old=s.grounded;
        ride_update(&s,ride_demo_input(&s),1./rate);
        left=fmaxf(left,s.lean);right=fminf(right,s.lean);
        if(old!=s.grounded&&rate==30)
            fprintf(stderr,"%s at %.2f s x%.2f y%.2f z%.2f\n",s.grounded?"land":"jump",(float)i/rate,s.pos[0],s.pos[1],s.pos[2]);
        assert(isfinite(s.eye[0])&&isfinite(s.target[1])&&s.respawns==0);
    }
    assert(left>.15f&&right<-.15f);
    assert(s.finished&&s.grounded&&s.jumps==3&&s.speed<.01f&&s.falls==0);
    return s;
}
static void test_inputs(void){
    const unsigned physical[4]={13,1,0,2},arrow[4]={126,125,123,124};
    for(int i=0;i<4;i++){
        unsigned both=ride_button(physical[i])|ride_button(arrow[i]);
        unsigned bit=1u<<i;
        assert(ride_actions(both)==bit);
        assert(ride_actions(both&~ride_button(physical[i]))==bit);
        assert(ride_actions(both&~ride_button(arrow[i]))==bit);
        assert(ride_actions(both|ride_button(49))==(bit|16u));
    }
    unsigned z=ride_button(6),x=ride_button(7),j=ride_button(38),l=ride_button(37);
    assert(ride_actions(z|j)==RideWeightLeft&&ride_actions(x|l)==RideWeightRight);
    assert(ride_actions((z|j)&~z)==RideWeightLeft&&ride_actions((x|l)&~l)==RideWeightRight);
    assert(ride_keyboard(ride_actions(z|l),0).weight==0);
    RideInput input=ride_keyboard(ride_actions(z|ride_button(124)|ride_button(13)),0);
    assert(input.weight==-1&&input.forward>0&&input.right>0);
    assert(fabsf(hypotf(input.forward,input.right)-1)<.00001f);
    input=ride_from_input((ParticipantInput){.weight=2,.orbit=-7,.fire=1,.sprint=1});
    assert(input.weight==1&&input.orbit==-5&&!input.jump&&!input.reset);
}
static void test_balance(void){
    RideState a,b;
    ride_init(&a);
    for(int i=0;i<180;i++)ride_update(&a,(RideInput){0},1./30);
    assert(a.lean==0&&a.leanRate==0&&ride_axle_height(&a)==.32f);
    b=a;
    ride_update(&a,(RideInput){.forward=1,.weight=-1},.25);
    ride_update(&b,(RideInput){.forward=1,.weight=1},.25);
    assert(a.lean>.08f&&b.lean<-.08f&&a.yaw==b.yaw&&a.pos[0]==b.pos[0]);
    assert(ride_correction(&a)==1&&ride_correction(&b)==-1);

    // The same steering and jumps, with weight removed, spill on the bend.
    // A v1 recording must retain its original cosmetic lean and finish.
    ride_init(&a);ride_init(&b);b.legacy=1;
    for(int i=0;i<600;i++){
        RideInput in=ride_demo_input(&b);
        in.weight=0;
        ride_update(&b,in,1./30);
        if(!a.falls)ride_update(&a,in,1./30);
    }
    assert(b.finished&&b.jumps==3&&!b.falls&&!b.respawns);
    assert(a.falls==1&&a.fallTime>0&&a.checkpoint>1&&!a.respawns);
    int gate=a.checkpoint;
    ride_update(&a,(RideInput){.jump=1},.25);
    assert(a.jumps==1&&fabsf(a.lean)>1&&ride_axle_height(&a)<.26f);
    for(int i=0;i<120&&!a.respawns;i++)ride_update(&a,(RideInput){0},1./120);
    assert(a.respawns==1&&a.pos[2]==ride_rows[gate].z&&a.checkpoint==gate);
    assert(a.lean==0&&a.leanRate==0&&!a.fallTime&&a.retries==1);
    // Repeated falls slow the divergence. A new checkpoint clears assistance.
    a.lean=.2f;a.travel=30;a.speed=9;a.vel[2]=-9;a.retries=3;
    b=a;b.retries=0;
    RideInput go={.forward=1};
    ride_update(&a,go,.25);ride_update(&b,go,.25);
    assert(a.lean<b.lean&&a.lean>.2f);
    for(int i=0;i<300&&a.checkpoint==gate;i++)ride_update(&a,ride_demo_input(&a),1./30);
    assert(a.checkpoint>gate&&!a.retries);
    // Sliding across a checkpoint while falling does not save it.
    ride_init(&a);a.pos[2]=ride_rows[gate].z+.05f;
    a.lean=.779f;a.leanRate=1;a.speed=9;a.vel[2]=-9;
    ride_update(&a,go,1./120);
    assert(a.fallTime&&a.pos[2]<ride_rows[gate].z&&a.checkpoint<gate);
}
static void test_keyboard_run(void){
    // Only held W and digital jump/weight keys. React to the title hint
    // seven frames late, then replay those samples at four ticks per frame.
    RideState live,replay;
    ride_init(&live);ride_init(&replay);
    int pending[7]={0},left=0,right=0;
    RideInput tape[600];
    for(int i=0;i<600;i++){
        int cue=pending[i%7];
        pending[i%7]=ride_correction(&live);
        unsigned buttons=ride_button(13);
        if(cue<0){buttons|=ride_button(6);left++;}
        if(cue>0){buttons|=ride_button(7);right++;}
        if(ride_demo_input(&live).jump)buttons|=ride_button(49);
        tape[i]=ride_keyboard(ride_actions(buttons),0);
        ride_update(&live,tape[i],1./30);
    }
    assert(left&&right&&live.finished&&live.jumps==3&&!live.respawns&&!live.falls);
    for(int i=0;i<600;i++)for(int tick=0;tick<4;tick++)ride_update(&replay,tape[i],1./120);
    assert(live.lean==replay.lean&&live.leanRate==replay.leanRate);
    assert(live.pos[2]==replay.pos[2]&&live.roll==replay.roll&&live.eye[1]==replay.eye[1]);
}
static void rotate_pair(float *x,float *y,float a){
    float u=*x,v=*y;
    *x=u*cosf(a)-v*sinf(a);
    *y=u*sinf(a)+v*cosf(a);
}
static void test_rotations(void){
    // Compare all three basis vectors under the desired local transform
    // against the shader's XYZ rotation including both +/-90-degree yaws.
    for(int i=-8;i<=8;i++)for(int j=-12;j<=12;j++)for(int k=-4;k<=4;k++){
        float pitch=k*.74f,yaw=i*.785398163f,lean=j*.15f,angles[3];
        ride_angles(pitch,yaw,lean,angles);
        for(int axis=0;axis<3;axis++){
            float a[3]={0},b[3]={0};
            a[axis]=b[axis]=1;
            rotate_pair(a+1,a+2,pitch);
            rotate_pair(a,a+1,lean);
            rotate_pair(a+2,a,yaw);
            rotate_pair(b+1,b+2,angles[0]);
            rotate_pair(b+2,b,angles[1]);
            rotate_pair(b,b+1,angles[2]);
            for(int n=0;n<3;n++)assert(fabsf(a[n]-b[n])<.00001f);
        }
    }
}
static void test_pipe(void){
    RideTunnelShape pipe={5.52f,1.48f,.58f};
    RideState s={.eye={14,4,-90}};
    float eye[3];
    ride_view_eye(&s,2.6f,(RideTunnelShape){0},eye);
    assert(eye[0]==14&&eye[1]==6.6f);
    ride_view_eye(&s,2.6f,pipe,eye);
    assert(fabsf(hypotf(eye[0]-8,eye[1]-2.83f)-4.94f)<.0001f);
    assert(s.eye[0]==14&&s.eye[1]==4);
    s.eye[2]=-79;
    ride_view_eye(&s,2.6f,pipe,eye);
    assert(eye[0]>8&&eye[0]<14);
    s.eye[2]=-73;
    ride_view_eye(&s,2.6f,pipe,eye);
    assert(eye[0]==14&&eye[1]==6.6f);
    s.eye[2]=-95;
    ride_view_eye(&s,2.6f,(RideTunnelShape){14,2,1},eye);
    assert(eye[0]==14&&eye[1]==6.6f);
    ride_view_eye(&s,.5f,(RideTunnelShape){3,2,.25f},eye);
    assert(fabsf(hypotf(eye[0]-8,eye[1]-3.35f)-2.75f)<.0001f);
}
int main(void){
    test_inputs();
    test_balance();
    test_keyboard_run();
    test_rotations();
    test_pipe();
    RideState a=demo(30),b=demo(60),s;
    assert(fabsf(a.pos[2]-b.pos[2])<.2f);
    ride_init(&s);
    RideSample ramp=ride_sample(0,-19),bank=ride_sample(2.45f,-38);
    assert(ramp.contact&&fabsf(ramp.floor-.4f)<.001f);
    assert(!ride_sample(0,-23).contact);
    assert(bank.contact&&fabsf(bank.floor-(.55f+tanf(-.174532925f)))<.001f);
    RideInput go={.forward=1};
    for(int i=0;i<120&&!s.respawns;i++)ride_update(&s,go,1./30);
    assert(s.respawns==1&&s.pos[2]>-1);
    // A late tap still clears the edge. A held button cannot double jump.
    ride_init(&s);
    for(int i=0;i<360&&s.grounded;i++)ride_update(&s,go,1./120);
    assert(!s.grounded&&s.coyote>0);
    RideInput jump={.forward=1,.jump=1};
    ride_update(&s,jump,1./120);
    assert(s.vel[1]>7&&s.jumps==1);
    for(int i=0;i<140;i++)ride_update(&s,jump,1./120);
    assert(s.grounded&&s.jumps==1);
    // First checkpoint is past the jump. Reset returns to it once.
    int checkpoint=s.checkpoint;
    assert(checkpoint>1);
    for(int i=0;i<6;i++)ride_update(&s,(RideInput){.reset=1},1./60);
    assert(s.respawns==1&&s.pos[2]==ride_rows[checkpoint].z);
    // A short press between simulation ticks is remembered until landing.
    ride_init(&s);
    s.grounded=0;s.coyote=0;s.pos[1]=.1f;s.vel[1]=-2;
    ride_update(&s,(RideInput){.jump=1},.001);
    for(int i=0;i<10;i++)ride_update(&s,(RideInput){0},1./120);
    assert(s.jumps==1&&!s.grounded&&s.vel[1]>5);
    // Splitting elapsed time across displays does not change physics.
    ride_init(&a);ride_init(&b);
    for(int i=0;i<30;i++)ride_update(&a,go,1./30);
    for(int i=0;i<120;i++)ride_update(&b,go,1./120);
    assert(a.pos[2]==b.pos[2]&&a.roll==b.roll&&a.eye[1]==b.eye[1]);
    assert(a.roll<0&&a.speed>9);
    ride_update(&a,(RideInput){0},1./30);
    assert(a.speed>8&&a.speed<b.speed);
    // A quarter orbit rotates forward input into the world X direction.
    ride_init(&a);
    for(int i=0;i<120;i++)ride_update(&a,(RideInput){.orbit=1.5707963f},1./120);
    ride_update(&a,(RideInput){0},.25);
    ride_update(&a,go,.1);
    assert(a.vel[0]<-2&&fabsf(a.vel[2])<.1f);
    RideRow rows[]={{3,2,4,4,0,2},{3,2,-12,4,0,8}};
    assert(ride_load(rows,2));
    rows[1].z=5;
    assert(!ride_load(rows,2)&&ride_count==2&&ride_rows[1].z==-12);
    ride_init(&a);
    assert(a.pos[0]==3&&a.pos[2]==4&&a.pos[1]==2);
    puts("Ride controller passed");
}
