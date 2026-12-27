// Local spectator mix only. The simulation posts short events, never PCM or
// pointers into the world. No input node, recorder or program bus is involved.
enum { FoleyMarker,FoleyPaint,FoleyStep,FoleyLatch,FoleyTag,FoleyCount };
enum { FoleyRate=48000,FoleyLength=12000,FoleyVersions=6,FoleyVoices=40,FoleyQueue=128 };
static float foleyBank[FoleyCount][FoleyVersions][FoleyLength];
typedef struct {
    const float *clip;
    float left,right,gain,filter,sample;
    int cursor;
} FoleyVoice;
static FoleyVoice foleyEvents[FoleyQueue],foleyVoices[FoleyVoices];
static atomic_uint foleyRead,foleyWrite;
static atomic_bool matchAudioReady,matchAudioMuted;
static AVAudioEngine *matchAudioEngine;
static float foleyLevel;

// Filter decaying noise through a resonant material. Prepare the variations
// before starting the engine, with different filter tuning and attack timing.
static void foleyBand(float *clip,uint32_t *seed,float ms,float hz,float q,float decay,float volume){
    float w=2*ARENA_PI*hz/FoleyRate,alpha=sinf(w)/(2*q);
    float a=2*cosf(w)/(1+alpha),b=(alpha-1)/(1+alpha),c=alpha/(1+alpha);
    float env=volume*sqrtf(q*1000.f/hz),fade=expf(-1000.f/(decay*FoleyRate));
    float x1=0,x2=0,y1=0,y2=0;
    int start=ms*(FoleyRate/1000);
    for(int i=start;i<FoleyLength;i++){
        *seed=1664525u*(*seed)+1013904223u;
        float x=(*seed>>8)*(1.f/8388608.f)-1;
        float y=c*(x-x2)+a*y1+b*y2;
        clip[i]+=y*env;
        x2=x1;x1=x;y2=y1;y1=y;env*=fade;
        if(env<.00001f)break;
    }
}
static void foleyPrepare(void){
    uint32_t seed=23147;
    for(int kind=0;kind<FoleyCount;kind++)for(int v=0;v<FoleyVersions;v++){
        float *clip=foleyBank[kind][v];
        memset(clip,0,sizeof foleyBank[0][0]);
        float tone=.91f+.037f*v,stretch=.90f+.04f*((v*5+kind)%6);
        #define BAND(ms,hz,q,decay,vol) foleyBand(clip,&seed,(ms)*stretch,(hz)*tone,q,(decay)*stretch,vol)
        switch(kind){
            case FoleyMarker: // valve, air pulse, receiver and a quiet slap back
                BAND(0,3800,.85f,3,.88f);BAND(.6f,1050,.7f,11,.85f);
                BAND(1,208,1.3f,20,1);BAND(23,2170,1.4f,4,.24f);
                BAND(56,590,.67f,29,.14f);break;
            case FoleyPaint: // shell breaking, flexing cover and fine spray
                BAND(0,2800,1.1f,4,1);BAND(.6f,410,2,14,.82f);
                BAND(4,6000,.8f,12,.44f);BAND(17,1500,1.3f,5,.23f);
                BAND(27,3260,1,4,.17f);break;
            case FoleyStep: // heel, sole compression and grit on the toe
                BAND(0,390,.8f,12,.44f);BAND(2,105,.92f,24,1);
                BAND(18,1400,.55f,34,.21f);BAND(42,230,.74f,18,.42f);break;
            case FoleyLatch: // catch, slide, housing stop
                BAND(0,2900,2.8f,5,1);BAND(2,720,1.7f,7,.57f);
                BAND(12,1350,.71f,31,.22f);BAND(64,450,1.7f,11,.92f);
                BAND(65,4800,2,5,.94f);BAND(79,1800,2.3f,4,.37f);break;
            case FoleyTag: // paint rupturing against padded fabric
                BAND(0,1700,.92f,7,.95f);BAND(1,156,1.35f,32,1.24f);
                BAND(6,540,.7f,14,.68f);BAND(21,3350,.8f,24,.26f);break;
        }
        #undef BAND
        float peak=.001f;
        for(int i=0;i<FoleyLength;i++){
            clip[i]*=fminf(1,i/16.f)*fminf(1,(FoleyLength-1-i)/512.f);
            peak=fmaxf(peak,fabsf(clip[i]));
        }
        for(int i=0;i<FoleyLength;i++)clip[i]/=peak;
    }
}

// Single game-thread producer. Distance affects arrival time, level and
// brightness. Filter a source behind cover or behind the listener's head.
static void foleyPost(const ArenaSim *s,const ArenaPlayer *ear,int kind,int tick,
                      float x,float y,float z,float level){
    unsigned write=atomic_load_explicit(&foleyWrite,memory_order_relaxed);
    if(write-atomic_load_explicit(&foleyRead,memory_order_acquire)>=FoleyQueue)return;
    float dx=x-ear->x,dz=z-ear->z,d=hypotf(dx,dz);
    float sy=sinf(ear->yaw),cy=cosf(ear->yaw);
    float pan=.88f*(dx*cy+dz*sy)/fmaxf(1,d);
    float rear=fmaxf(0,(dz*cy-dx*sy)/fmaxf(1,d));
    int covered=d>.6f&&!arena_clear(s,ear->x,arena_eye(ear),ear->z,x,y,z,0);
    float gain=level*(covered?.49f:1)/(1+.28f*d);
    if(gain<.012f)return;
    float filter=arena_clamp(.93f-.014f*d-.31f*rear,.17f,.96f)*(covered?.34f:1);
    float delay=fmaxf(0,d/343.f-(s->tick-tick)/(float)ARENA_HZ);
    unsigned variant=((write*2654435761u)^(uint32_t)tick)%FoleyVersions;
    foleyEvents[write%FoleyQueue]=(FoleyVoice){
        .clip=foleyBank[kind][variant],.left=gain*sqrtf(.5f-.5f*pan),
        .right=gain*sqrtf(.5f+.5f*pan),.gain=gain,.filter=filter,
        .cursor=-(int)(delay*FoleyRate)};
    atomic_store_explicit(&foleyWrite,write+1,memory_order_release);
}
static void matchAudioFrame(const ArenaSim *s,int subject){
    static int lastTick,lastSeat=-1;
    if(!atomic_load(&matchAudioReady)||subject<0||subject>=10)return;
    if(s->tick==lastTick)return;
    int since=s->tick-4;
    // Preserve the last close tag before the spectator camera switches seats.
    int focus=lastSeat>=0&&s->player[lastSeat].outTick>since?lastSeat:subject;
    lastTick=s->tick;lastSeat=subject;
    if(atomic_load(&matchAudioMuted)||s->phase==ARENA_COUNTDOWN)return;
    const ArenaPlayer *ear=s->player+focus;
    for(int i=0;i<10;i++){
        const ArenaPlayer *p=s->player+i;
        if(p->fireTick>since)
            foleyPost(s,ear,FoleyMarker,p->fireTick,p->x,arena_eye(p),p->z,.50f);
        if(!p->alive||s->phase!=ARENA_LIVE)continue;
        int elapsed=ARENA_RELOAD-p->reload;
        if(elapsed<4||(p->reload>0&&p->reload<=4))
            foleyPost(s,ear,FoleyLatch,s->tick,p->x,arena_eye(p)-.2f,p->z,elapsed<4?.19f:.29f);
        // Heel strikes follow the same alternating leg phase as matchPose.
        float speed=hypotf(p->vx,p->vz);
        float step=s->tick*(12.f/ARENA_HZ)+i*2.1f;
        if(speed>.65f&&cosf(step)*cosf(step-48.f/ARENA_HZ)<0)
            foleyPost(s,ear,FoleyStep,s->tick,p->x,.04f,p->z,
                (.08f+.018f*speed)*(1-.56f*p->stance));
    }
    for(int i=0;i<ARENA_MAX_MARKS;i++){
        const ArenaMark *m=s->mark+i;
        if(!m->active||m->tick<=since)continue;
        int tagged=m->victim>=0;
        float level=tagged?.57f:m->y<.01f?.21f:.36f;
        foleyPost(s,ear,tagged?FoleyTag:FoleyPaint,m->tick,
                  m->x+.025f*m->nx,m->y+.025f*m->ny,m->z+.025f*m->nz,level);
    }
}

// Real-time consumer only. Fixed voice pool, no allocation, locks or engine
// calls. Keep nearby sounds if a cluster of distant impacts fills the pool.
static void foleyMix(float *left,float *right,unsigned n){
    memset(left,0,n*sizeof(float));memset(right,0,n*sizeof(float));
    unsigned read=atomic_load_explicit(&foleyRead,memory_order_relaxed);
    unsigned end=atomic_load_explicit(&foleyWrite,memory_order_acquire);
    while(read!=end){
        FoleyVoice next=foleyEvents[read++%FoleyQueue];
        FoleyVoice *slot=foleyVoices;
        for(int i=1;i<FoleyVoices&&slot->clip;i++)
            if(!foleyVoices[i].clip||foleyVoices[i].gain<slot->gain)slot=foleyVoices+i;
        if(!slot->clip||slot->gain<next.gain)*slot=next;
    }
    atomic_store_explicit(&foleyRead,read,memory_order_release);
    for(int i=0;i<FoleyVoices;i++){
        FoleyVoice *v=foleyVoices+i;
        if(!v->clip)continue;
        for(unsigned j=0;j<n;j++){
            int at=v->cursor++;
            if(at<0)continue;
            v->sample+=v->filter*(v->clip[at]-v->sample);
            left[j]+=v->left*v->sample;right[j]+=v->right*v->sample;
            if(at==FoleyLength-1){v->clip=NULL;break;}
        }
    }
    float target=atomic_load(&matchAudioMuted)?0:1;
    for(unsigned j=0;j<n;j++){
        foleyLevel+=arena_clamp(target-foleyLevel,-.005f,.005f);
        float peak=fmaxf(fabsf(left[j]),fabsf(right[j]));
        float gain=foleyLevel/fmaxf(1,peak/.87f);
        left[j]*=gain;right[j]*=gain;
    }
}
static void matchAudioToggle(void){
    atomic_store(&matchAudioMuted,!atomic_load(&matchAudioMuted));
}
static void matchAudioStop(void){
    atomic_store(&matchAudioReady,false);
    [matchAudioEngine stop];
    matchAudioEngine=nil;
}
static void matchAudioBegin(void){
    if(mode!=Play||!arenaMode||matchAudioEngine)return;
    @try{
        AVAudioEngine *engine=[AVAudioEngine new];
        AVAudioFormat *out=[engine.outputNode outputFormatForBus:0];
        if(!out.channelCount||out.sampleRate<=0)return;
        foleyPrepare();
        memset(foleyVoices,0,sizeof foleyVoices);
        atomic_store(&foleyRead,0);atomic_store(&foleyWrite,0);
        AVAudioFormat *format=[[AVAudioFormat alloc]initStandardFormatWithSampleRate:FoleyRate channels:2];
        AVAudioSourceNode *source=[[AVAudioSourceNode alloc]initWithFormat:format
            renderBlock:^OSStatus(BOOL *silence,const AudioTimeStamp *time,AVAudioFrameCount n,AudioBufferList *out){
                if(out->mNumberBuffers!=2)return kAudio_ParamError;
                foleyMix(out->mBuffers[0].mData,out->mBuffers[1].mData,n);
                *silence=NO;
                return noErr;
            }];
        [engine attachNode:source];
        [engine connect:source to:engine.mainMixerNode format:format];
        [engine prepare];
        NSError *error=nil;
        if(![engine startAndReturnError:&error])return;
        matchAudioEngine=engine;
        atomic_store(&matchAudioReady,true);
    }@catch(NSException *exception){
        // A missing output route must never prevent a match.
        matchAudioStop();
    }
}
