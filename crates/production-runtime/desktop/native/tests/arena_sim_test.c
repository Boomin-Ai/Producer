// cc -std=c11 -O2 -Wall -Wextra -Werror arena_sim_test.c -o /tmp/arena-test -lm
#include "arena_sim.h"
#include <assert.h>
#include <stdio.h>

static int close_to(float a,float b){return fabsf(a-b)<.001f;}

static void duel(ArenaSim *s,const ArenaCover *boxes,int count){
    arena_init(s,27555,boxes,count);
    s->phase=ARENA_LIVE;s->phaseTicks=ARENA_LIVE_TICKS;
    for(int i=0;i<10;i++)s->player[i].alive=i==0||i==5;
    s->player[0].z=5;
    s->player[5].z=-5;
}
static void advance(ArenaSim *s,int ticks,ArenaInput a){
    ArenaInput inputs[10]={a,[5]={.yaw=ARENA_PI}};
    for(int i=0;i<ticks;i++)arena_step(s,inputs);
}

static void test_rounds(void){
    ArenaSim s;
    ArenaInput charge={.forward=1,.sprint=1,.fire=1};
    arena_init(&s,27555,NULL,0);
    assert(s.round==1&&s.phase==ARENA_COUNTDOWN&&s.phaseTicks==2*ARENA_HZ);
    assert(arena_alive(&s,0)==5&&arena_alive(&s,1)==5);
    assert(s.player[0].z==21&&s.player[5].z==-21&&s.player[5].yaw==ARENA_PI);
    advance(&s,ARENA_WARMUP_TICKS,charge);
    assert(s.phase==ARENA_LIVE&&s.phaseTicks==60*ARENA_HZ);
    assert(s.player[0].z==21&&s.player[0].ammo==ARENA_MAG);
    // The time limit compares survivors, including tags on the final tick.
    s.shot[1]=(ArenaShot){s.player[4].x,1,20.5f,0,0,ARENA_SPEED,1,5,s.tick};
    s.phaseTicks=1;
    advance(&s,1,charge);
    assert(s.phase==ARENA_RESULT&&s.winner==1&&s.score[1]==1);
    assert(!s.player[4].alive&&s.player[5].tags==1&&s.mark[0].victim==4);
    assert(!s.shot[0].active&&s.player[0].vz==0);
    int tick=s.tick;
    advance(&s,ARENA_RESULT_TICKS,charge);
    assert(s.phase==ARENA_COUNTDOWN&&s.round==2&&s.tick==tick+ARENA_RESULT_TICKS);
    assert(s.score[1]==1&&s.score[0]==0&&s.winner==-1&&s.player[4].alive);
    assert(!s.shot[0].active&&s.player[0].ammo==ARENA_MAG);
    advance(&s,ARENA_WARMUP_TICKS+ARENA_LIVE_TICKS,(ArenaInput){0});
    assert(s.phase==ARENA_RESULT&&s.winner==-1&&s.score[1]==1&&!s.score[0]);
}

static void test_match(void){
    ArenaSim s;
    duel(&s,NULL,0);
    s.score[0]=1;
    s.player[5].alive=0;
    s.player[0].tags=3;
    advance(&s,1,(ArenaInput){0});
    assert(arena_match_won(&s)&&s.winner==0&&s.phaseTicks==ARENA_FINAL_TICKS);
    advance(&s,ARENA_FINAL_TICKS-1,(ArenaInput){0});
    assert(s.score[0]==2&&s.phase==ARENA_RESULT&&s.player[0].tags==3);
    advance(&s,1,(ArenaInput){0});
    assert(!arena_match_won(&s)&&s.round==1&&!s.score[0]&&!s.score[1]&&!s.player[0].tags);
    assert(s.phase==ARENA_COUNTDOWN&&s.tick==1+ARENA_FINAL_TICKS);
}

static void test_movement(void){
    ArenaCover c={0,0,1,.1f,2};
    ArenaSim s;
    duel(&s,&c,1);
    ArenaPlayer *p=s.player;
    ArenaInput walk={.forward=1};
    advance(&s,25,walk);
    assert(close_to(p->vz,-4.65f)&&p->vx==0);
    advance(&s,25,(ArenaInput){.forward=1,.right=1});
    assert(close_to(hypotf(p->vx,p->vz),4.65f)&&close_to(p->vx,-p->vz));
    advance(&s,25,(ArenaInput){.forward=1,.sprint=1,.yaw=ARENA_PI/2});
    assert(p->sprinting&&close_to(p->vx,7.4f)&&close_to(p->vz,0));
    advance(&s,350,(ArenaInput){.right=1});
    assert(close_to(p->x,14-ARENA_RADIUS));
    advance(&s,30,(ArenaInput){.crouch=1,.forward=1,.sprint=1});
    assert(p->stance==1&&close_to(arena_eye(p),.89f)&&!p->sprinting);
    advance(&s,30,(ArenaInput){0});
    assert(p->stance==0&&arena_eye(p)==ARENA_EYE);
    duel(&s,&c,1);
    advance(&s,2*ARENA_HZ,walk);
    assert(close_to(p->z,c.hz+ARENA_RADIUS)&&close_to(p->vz,0));
    duel(&s,NULL,0);
    advance(&s,2*ARENA_HZ,walk);
    assert(p->z-s.player[5].z>=2*ARENA_RADIUS-.001f);
}

static void test_marker(void){
    ArenaSim s;
    ArenaInput fire={.fire=1,.sprint=1,.forward=1,.pitch=-1};
    duel(&s,NULL,0);
    ArenaPlayer *p=s.player;
    advance(&s,1,fire);
    assert(p->ammo==ARENA_MAG-1&&p->fireTick==1&&!p->sprinting);
    advance(&s,ARENA_COOLDOWN-1,fire);
    assert(p->ammo==ARENA_MAG-1&&s.mark[0].active&&close_to(s.mark[0].y,0));
    assert(s.mark[0].ny==1&&s.mark[0].victim==-1);
    advance(&s,1,fire);
    assert(p->ammo==ARENA_MAG-2&&p->fireTick==1+ARENA_COOLDOWN);
    advance(&s,1,(ArenaInput){.reload=1});
    assert(p->reload==ARENA_RELOAD);
    fire.forward=0;
    advance(&s,ARENA_RELOAD-1,fire);
    assert(p->ammo==ARENA_MAG-2&&p->reload==1);
    advance(&s,1,(ArenaInput){0});
    assert(!p->reload&&p->ammo==ARENA_MAG);
    advance(&s,ARENA_COOLDOWN*(ARENA_MAG-1)+1,fire);
    assert(!p->ammo);
    advance(&s,1,fire);
    assert(p->reload==ARENA_RELOAD&&!p->ammo);
    advance(&s,ARENA_RELOAD,(ArenaInput){0});
    assert(!p->reload&&p->ammo==ARENA_MAG);
    advance(&s,1,(ArenaInput){.fire=1,.yaw=ARENA_PI/2});
    advance(&s,35,(ArenaInput){0});
    const ArenaMark *m=s.mark+(s.markIndex+ARENA_MAX_MARKS-1)%ARENA_MAX_MARKS;
    assert(close_to(m->x,14)&&m->nx==-1&&m->victim==-1);
}

static void test_impacts(void){
    ArenaSim s;
    ArenaCover boxes[]={{0,-2,1,.15f,2},{0,.9f,1,.08f,2}};
    ArenaInput fire={.fire=1};
    // The nearest thin face is between the two sample points. Its normal
    // points toward the firing side, even when the farther box comes first.
    duel(&s,boxes,2);
    advance(&s,1,fire);
    assert(s.shot[0].active&&s.player[5].alive);
    advance(&s,30,(ArenaInput){0});
    assert(s.player[5].alive&&!s.shot[0].active);
    assert(s.mark[0].active&&s.mark[0].nz==1&&close_to(s.mark[0].z,.98f));
    assert(s.mark[0].victim==-1&&s.mark[0].y<ARENA_EYE);
    // Standing clears a low block. Ducking lowers the sight and helmet.
    boxes[0].height=1.15f;
    duel(&s,boxes,1);
    s.player[5].stance=1;
    for(int k=0;k<30;k++)arena_step(&s,(ArenaInput[10]){{.fire=k==0},[5]={.crouch=1}});
    assert(s.player[5].alive&&s.shot[0].active);
    duel(&s,boxes,1);
    advance(&s,1,fire);
    advance(&s,30,(ArenaInput){0});
    assert(!s.player[5].alive&&s.player[5].killer==0&&s.player[5].deaths==1);
    assert(s.player[0].hitTick==s.player[5].outTick&&s.player[0].tags==1);
    assert(s.mark[0].victim==5&&s.phase==ARENA_RESULT&&s.score[0]==1);
    advance(&s,s.phaseTicks,(ArenaInput){0});
    assert(s.round==2&&s.player[0].tags==1&&s.player[5].deaths==1);
    assert(s.player[5].alive&&s.player[5].killer==-1&&!s.mark[0].active);
    // Friendly players cannot be tagged. The nearest opponent takes the hit.
    duel(&s,NULL,0);
    s.player[1].alive=s.player[6].alive=1;
    s.player[1].x=s.player[6].x=0;
    s.player[1].z=2;s.player[6].z=-2;
    advance(&s,1,fire);
    advance(&s,30,(ArenaInput){0});
    assert(s.player[1].alive&&s.player[5].alive&&!s.player[6].alive);
    assert(s.player[0].tags==1&&s.phase==ARENA_LIVE);
    for(int k=0;k<5;k++)arena_step(&s,(ArenaInput[10]){[6]={.fire=1,.forward=1}});
    assert(s.player[6].ammo==ARENA_MAG&&s.player[6].z==-2);
    // Simultaneous last tags count for both, without seat-order advantage.
    duel(&s,NULL,0);
    arena_step(&s,(ArenaInput[10]){{.fire=1},[5]={.yaw=ARENA_PI,.fire=1}});
    advance(&s,30,(ArenaInput){0});
    assert(s.phase==ARENA_RESULT&&s.winner==-1&&!s.score[0]&&!s.score[1]);
    assert(s.player[0].tags==1&&s.player[5].tags==1&&s.player[0].outTick==s.player[5].outTick);
    // Two paintballs can reach one player on the same tick. Only the first
    // one to arrive scores, including when its array index is higher.
    duel(&s,NULL,0);
    s.player[1].alive=1;
    s.shot[0]=(ArenaShot){0,1,-4.4f,0,0,-ARENA_SPEED,1,0,0};
    s.shot[1]=(ArenaShot){0,1,-4.6f,0,0,-ARENA_SPEED,1,1,0};
    advance(&s,1,(ArenaInput){0});
    assert(s.player[5].killer==1&&s.player[5].deaths==1);
    assert(s.player[1].tags==1&&s.player[0].tags==0);
    assert(arena_body(-.5f,1,0,1,0,0,ARENA_EYE)<.5f);
    assert(arena_body(-.5f,2,0,1,0,0,ARENA_EYE)>1);
}

static void test_script(void){
    ArenaSim s;
    ArenaCover cover={0,0,1,1,2};
    duel(&s,&cover,1);
    advance(&s,20,(ArenaInput){0});
    assert(s.sense[0].target==-1&&!arena_bot_input(&s,0).fire);
    assert(fabsf(s.sense[0].wayX)>cover.hx);
    s.player[5].x=4;
    advance(&s,10,(ArenaInput){0});
    assert(s.sense[0].target==5&&s.sense[0].x==4);
    s.player[5].x=0;
    advance(&s,10,(ArenaInput){0});
    assert(s.sense[0].target==-1&&s.sense[0].x==4);
    duel(&s,NULL,0);
    s.script[0].reaction=.25f;s.script[0].spread=0;
    advance(&s,10,(ArenaInput){0});
    assert(s.sense[0].target==5);
    advance(&s,29,(ArenaInput){0});
    assert(!arena_bot_input(&s,0).fire);
    advance(&s,1,(ArenaInput){0});
    assert(arena_bot_input(&s,0).fire);
    s.script[0].reaction=.5f;
    assert(!arena_bot_input(&s,0).fire);
}

// Symmetric field fixture. The running game takes these data from its world.
static void field(ArenaSim *s,int seed){
    ArenaCover boxes[]={
      {0,15,.95,.65,2.25},{-6,16,1.7,.65,1.17},{6,16,1.7,.65,1.17},
      {-11,12,1.1,.85,2.15},{10,10,1.6,.68,1.2},{-3.7,10,.85,1.45,2.4},
      {4,9,.95,.95,2.4},{-8,4,.8,1.75,2},{1.5,3.8,1.7,.75,1.15},{11.6,2.8,.85,1.3,2.25},
      {0,0,1.05,1.05,2.55}
    };
    ArenaCover all[21];
    for(int i=0;i<10;i++){
        all[i]=all[i+10]=boxes[i];
        all[i+10].x*=-1;all[i+10].z*=-1;
    }
    all[20]=boxes[10];
    arena_init(s,seed,all,21);
}

static void test_replay(void){
    ArenaSim live,replay;
    field(&live,27555);
    // Deliberately change the replay driver's RNG and tuning. Recorded
    // commands still produce identical physics without sampling any bots.
    field(&replay,999);
    replay.script[0].aggression=0;
    int first=0,shots=0,tags=0,ducks=0;
    for(int t=0;t<35*ARENA_HZ;t++){
        ArenaInput commands[10];
        for(int i=0;i<10;i++){
            commands[i]=arena_bot_input(&live,i);
            ArenaInput again=arena_bot_input(&live,i);
            assert(!memcmp(commands+i,&again,sizeof again));
            assert(isfinite(again.yaw)&&isfinite(again.pitch)&&hypotf(again.forward,again.right)<=1.00001f);
        }
        // Transfer one seat to a local operator in round two.
        if(live.round==2)commands[3]=(ArenaInput){.forward=.6f,.yaw=.3f,.fire=1};
        arena_step(&live,commands);
        arena_step(&replay,commands);
        assert(!memcmp(live.player,replay.player,sizeof live.player));
        assert(!memcmp(live.shot,replay.shot,sizeof live.shot));
        assert(!memcmp(live.mark,replay.mark,sizeof live.mark));
        assert(live.tick==t+1&&live.phase==replay.phase&&live.round==replay.round);
        assert(!memcmp(live.score,replay.score,sizeof live.score));
        for(int i=0;i<10;i++){
            const ArenaPlayer *p=live.player+i;
            assert(fabsf(p->x)<=14-ARENA_RADIUS+.001f&&fabsf(p->z)<=24-ARENA_RADIUS+.001f);
            assert(p->ammo>=0&&p->ammo<=ARENA_MAG);
            shots+=p->fireTick==live.tick;tags+=p->outTick==live.tick;ducks+=p->stance==1;
        }
        if(!first&&live.phase==ARENA_RESULT){
            first=live.tick;
            printf("First round %.2fs, %d shots, %d tags\n",first/(double)ARENA_HZ,shots,tags);
            assert(shots>20&&tags>=5&&ducks>0);
        }
    }
    assert(first&&live.round>=2);
}
int main(void){
    test_rounds();
    test_match();
    test_movement();
    test_marker();
    test_impacts();
    test_script();
    test_replay();
    puts("Arena simulation passed");
    return 0;
}
