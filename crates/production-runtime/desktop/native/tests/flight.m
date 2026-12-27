// Standalone authoring host. Keep measurement, viewing and export separate.
#import "../gpu_scheduler.h"
static void observeCommit(id<MTLCommandBuffer>,ProducerGPUWork);
#define producer_gpu_commit observeCommit
#import "../macos.m"
#undef producer_gpu_commit
#include <mach/mach_time.h>
#include <sys/stat.h>
#include <unistd.h>

static const int widths[]={1920,1080},heights[]={1080,1920};
static enum {Measure,Play,Capture,Still} mode;
static int seconds,warmup,stillFrame;
static NSString *outDir,*reportPath;
static struct stat loaded;
static NSString *watchPath;

__attribute__((noreturn,format(__NSString__,1,2)))
static void fail(NSString *format,...){
    va_list args;
    va_start(args,format);
    NSString *message=[[NSString alloc]initWithFormat:format arguments:args];
    va_end(args);
    fprintf(stderr,"world-dev: %s\n",message.UTF8String);
    exit(2);
}

#include "flight_world.inc"
#include "flight_metrics.inc"
#include "flight_ride.inc"
#include "arena_session.inc"
#include "arena_pose.inc"
static void arenaControl(NSWindow *);
#include "flight_player.inc"
#include "ride_hud.inc"
#include "arena_hud.inc"
#include "arena_audio.inc"
#include "arena_export.inc"
#include "flight_preview.inc"
#include "arena_controls.inc"

static void frameDone(void *opaque,uint32_t src,void *buffer,double pts,uint64_t generation){
    if(src<10||src>11||!generation)return;
    unsigned k=src-10;
    CVPixelBufferRef image=buffer;
    if(CVPixelBufferGetWidth(image)!=widths[k]||CVPixelBufferGetHeight(image)!=heights[k])
        fail(@"Unexpected frame size on output %u",k);
    if(mode==Measure)samples[k][generation-1].delivered=CACurrentMediaTime();
    else if(mode==Play)displayBuffer(k,image,generation-1);
    else images[k]=CVPixelBufferRetain(image);
}
static void statusDone(void *ctx,uint32_t code,const char *s){if(code==9)fprintf(stderr,"%s\n",s);}
static BOOL submitPair(void *handle,int frame,double pts,int64_t tick){
    NRDraw d=poseAt(frame);
    if(riding)ridePose(&d);
    if(arenaMode)matchPose(&d);
    void *sources[8]={0};float grades[8][4]={0};
    BOOL ok=YES;
    for(int k=0;k<2;k++){
        if(mode==Measure&&tick>=0)currentSample=&samples[k][tick];
        int submitted=nr_render(handle,k,widths[k],heights[k],&d,1,sources,grades,caches[k],NULL,pts,MAX(tick+1,0));
        currentSample=NULL;
        if(!submitted)ok=NO;
    }
    if(mode==Measure&&tick>=0&&ok)tiers[atomic_load(&((__bridge NRRoom*)handle)->_quality.paired)]++;
    return ok;
}
static int realtime(void *handle){
    nr_configure_render_thread(handle,0);
    NRRoom *room=(__bridge NRRoom*)handle;
    mach_timebase_info_data_t tb;
    mach_timebase_info(&tb);
    int count=seconds*30,frame=0;
    origin=CACurrentMediaTime()+warmup/30.;
    for(int64_t f=-warmup;(!count||f<count)&&!atomic_load(&closed);f++)@autoreleasepool{
        double due=origin+f/30.,wait=due-CACurrentMediaTime();
        if(wait>0)mach_wait_until(mach_absolute_time()+(uint64_t)(wait*1e9*tb.denom/tb.numer));
        if(mode==Play){
            if(!arenaMode&&!recordPath&&f%15==0){
                struct stat now;
                if(!stat(watchPath.fileSystemRepresentation,&now)&&(loaded.st_ino!=now.st_ino||loaded.st_dev!=now.st_dev))return 75;
            }
            int seek=atomic_exchange(&seekBy,0);
            frame=((frame+seek)%loopFrames+loopFrames)%loopFrames;
            if(atomic_load(&paused)&&!seek&&f)continue;
        }else frame=(int)((f%loopFrames+loopFrames)%loopFrames);
        // A benchmark warmup primes the pipeline without consuming the run.
        if(riding && f>=0){
            rideAdvance();
            if(mode==Play){rideTitle();rideHUDFrame();}
        }
        if(arenaMode&&f>=0){
            // Never advance one match per viewport. Late graphics skip only the
            // display sample, never a command or physics tick.
            BOOL hold=atomic_load(&matchWaiting);
            if(!hold)for(int i=0;i<4;i++)matchTick();
            frame=MAX(matchState.tick-1,0)/4%loopFrames;
            if(mode==Play){
                matchHUD();
                if(!hold)matchAudioFrame(&matchState,matchSubject());
                if(hold&&f>1&&f%60)continue;
            }
        }
        if(CACurrentMediaTime()-due>1./30){if(f>=0)skipped++;}
        else submitPair(handle,frame,due,f);
        if(mode==Play&&!atomic_load(&paused))frame=(frame+1)%loopFrames;
        if(mode==Measure&&f>=0&&f%900==899){printf("elapsed %lld\n",(f+1)/30);fflush(stdout);}
    }
    if(mode==Play)return 0;
    drainFrames();
    if(riding)printf("Rider: %d jumps, %d recoveries, z=%.2f, finished=%d\n",riderState.jumps,riderState.respawns,riderState.pos[2],riderState.finished);
    return report(reportPath,room->_device.name,count,warmup,room->_quality.mode);
}
static int runWindow(void *handle){
    startWindow();
    if(riding){
        rideHUDStart(window);
        NSNotificationCenter *center=NSNotificationCenter.defaultCenter;
        [center addObserverForName:NSWindowDidResignKeyNotification object:window queue:nil
            usingBlock:^(NSNotification *n){atomic_store(&paused,true);}];
        [center addObserverForName:NSWindowDidBecomeKeyNotification object:window queue:nil
            usingBlock:^(NSNotification *n){atomic_store(&paused,false);}];
    }
    __block int status=0;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE,0),^{@autoreleasepool{
        status=realtime(handle);
        dispatch_async(dispatch_get_main_queue(),^{
            [NSApp stop:nil];
            [NSApp postEvent:[NSEvent otherEventWithType:NSEventTypeApplicationDefined location:NSZeroPoint
                modifierFlags:0 timestamp:0 windowNumber:0 context:nil subtype:0 data1:0 data2:0] atStart:YES];
        });
    }});
    [NSApp run];
    if(arenaMode){matchRelease();matchAudioStop();}
    return status;
}
static void offline(void *handle){
    int count=replayPath?(arenaMode?(int)matchSamples/4:(int)rideSamples):mode==Still?1:seconds?seconds*30:loopFrames;
    nr_configure_render_thread(handle,1);
    startExport(outDir,mode==Capture);
    if(arenaMode&&mode==Capture)matchExportMix(count);
    for(int f=0;f<count;f++)@autoreleasepool{
        if(riding)rideAdvance();
        if(arenaMode)for(int tick=0;tick<4*(1+stillFrame);tick++)matchTick();
        if(!submitPair(handle,(f+stillFrame)%loopFrames,f/30.,f))fail(@"Native render rejected frame %d",f);
        drainFrames();
        writePair(f);
    }
    matchExportFinish();
    finishExport(count);
    if(riding)printf("Ride: %d jumps, %d recoveries, z=%.2f\n",riderState.jumps,riderState.respawns,riderState.pos[2]);
}
static int number(const char *str,int low,int high){
    char *end=NULL;
    long n=strtol(str,&end,10);
    if(!str[0]||*end||n<low||n>high)fail(@"Expected an integer between %d and %d",low,high);
    return (int)n;
}
static void usage(void){
    puts("Usage: world-dev STUDIO --measure SECONDS [--warmup SECONDS] [--report FILE.json]\n"
         "       world-dev STUDIO --ride-measure SECONDS [--warmup SECONDS] [--report FILE.json]\n"
         "       world-dev STUDIO --ride [--take FILE.json] [--seconds SECONDS]\n"
         "       world-dev STUDIO --ride-demo DIR [--take FILE.json] [--seconds SECONDS]\n"
         "       world-dev STUDIO --ride-replay FILE.json DIR\n"
         "       world-dev STUDIO --arena [--take FILE.json] [--seconds SECONDS]\n"
         "       world-dev STUDIO --arena-demo DIR [--take FILE.json] [--seconds SECONDS]\n"
         "       world-dev STUDIO --arena-replay FILE.json DIR\n"
         "       world-dev STUDIO --arena-still DIR [--frame INDEX]\n"
         "       world-dev STUDIO --arena-measure SECONDS [--warmup SECONDS] [--report FILE.json]\n"
         "       world-dev STUDIO --play [--seconds SECONDS]\n"
         "       world-dev STUDIO --capture DIR [--seconds SECONDS]\n"
         "       world-dev STUDIO --still DIR [--frame INDEX]\n"
         "STUDIO contains studio.json, camera-run.json and assets/. Both outputs run at 30 fps.\n"
         "Use 1–600 seconds. The default warmup is one second. Frame indices start at 0.\n"
         "Playback loops until close. Space pauses, arrows seek, Esc closes. Exit 75 requests reload.\n"
         "Offline exports write landscape and portrait H.264 MP4s or JPEGs to a new or empty path.");
}
static void parseOptions(int argc,char **argv){
    if(argc==2&&!strcmp(argv[1],"--help")){usage();exit(0);}
    if(argc<3){usage();exit(2);}
    studioDir=@(argv[1]);
    binDir=NSBundle.mainBundle.executablePath.stringByDeletingLastPathComponent;
    int i=3;
    if(!strcmp(argv[2],"--arena")){mode=Play;arenaMode=YES;}
    else if(argc>=4&&!strcmp(argv[2],"--arena-demo")){mode=Capture;arenaMode=YES;outDir=@(argv[i++]);}
    else if(argc>=4&&!strcmp(argv[2],"--arena-still")){mode=Still;arenaMode=YES;outDir=@(argv[i++]);}
    else if(argc>=5&&!strcmp(argv[2],"--arena-replay")){
        mode=Capture;arenaMode=YES;replayPath=@(argv[i++]);outDir=@(argv[i++]);
    }
    else if(argc>=4&&!strcmp(argv[2],"--arena-measure")){
        mode=Measure;arenaMode=YES;warmup=30;seconds=number(argv[i++],1,600);
    }
    else if(!strcmp(argv[2],"--ride")){mode=Play;riding=YES;}
    else if(argc>=4&&!strcmp(argv[2],"--ride-demo")){mode=Capture;riding=YES;rideDemo=YES;outDir=@(argv[i++]);}
    else if(argc>=5&&!strcmp(argv[2],"--ride-replay")){
        mode=Capture;riding=YES;replayPath=@(argv[i++]);outDir=@(argv[i++]);
    }
    else if(!strcmp(argv[2],"--play"))mode=Play;
    else if(argc>=4&&(!strcmp(argv[2],"--measure")||!strcmp(argv[2],"--ride-measure"))){
        if(!strcmp(argv[2],"--ride-measure")){riding=YES;rideDemo=YES;}
        mode=Measure;warmup=30;seconds=number(argv[i++],1,600);
    }else if(argc>=4&&(!strcmp(argv[2],"--capture")||!strcmp(argv[2],"--still"))){
        mode=!strcmp(argv[2],"--capture")?Capture:Still;
        outDir=@(argv[i++]);
    }else{usage();exit(2);}
    for(;i<argc;i+=2){
        if(i+1>=argc)fail(@"Missing value for %s",argv[i]);
        if(mode==Measure&&!strcmp(argv[i],"--warmup"))warmup=number(argv[i+1],0,600)*30;
        else if(mode==Measure&&!strcmp(argv[i],"--report"))reportPath=@(argv[i+1]);
        else if((riding||arenaMode)&&(mode==Capture||mode==Play)&&!replayPath&&!recordPath&&!strcmp(argv[i],"--take"))recordPath=@(argv[i+1]);
        else if(!replayPath&&(mode==Capture||mode==Play)&&!strcmp(argv[i],"--seconds"))seconds=number(argv[i+1],1,600);
        else if(mode==Still&&!strcmp(argv[i],"--frame"))stillFrame=number(argv[i+1],0,17999);
        else fail(@"Invalid option %s",argv[i]);
    }
}
int main(int argc,char **argv){@autoreleasepool{
    @try{
        // A packaged local player uses the same CLI path, render graph and inputs.
        NSString *control=[NSBundle.mainBundle objectForInfoDictionaryKey:@"ProducerWorldMode"];
        if(argc==1 && ([control isEqual:@"arena"]||[control isEqual:@"ride"])){
            NSString *studio=[NSBundle.mainBundle pathForResource:@"Studio" ofType:nil];
            if(!studio)fail(@"Missing bundled Studio");
            char *options[]={argv[0],(char *)studio.fileSystemRepresentation,
                [control isEqual:@"arena"]?"--arena":"--ride",NULL};
            setenv("PRODUCER_GRAPH_MODE","live",0);
            parseOptions(3,options);
        }else parseOptions(argc,argv);
        if(arenaMode&&mode==Capture&&seconds>60)fail(@"Arena movies are limited to 60 seconds");
        if(riding||arenaMode)checkRidePaths();
        watchPath=[studioDir stringByAppendingPathComponent:@"studio.json"];
        if(stat(watchPath.fileSystemRepresentation,&loaded))fail(@"Cannot open %@",watchPath);
        // Pin assets and cues to this version while watching the original symlink.
        studioDir=studioDir.stringByResolvingSymlinksInPath;
        readRoute();
        @autoreleasepool{
            loadStudio();
            if(riding)prepareRide(rideObjects,ridePass);
            if(arenaMode){ prepareMatch();bindMatch(); }
        }
        void *handle=nr_create(NULL,frameDone,NULL,statusDone);
        if(!handle||!nr_prepare(handle,1920,1080,1080,1920))fail(@"Paired Metal initialization failed");
        int status=0;
        if(mode==Play)status=runWindow(handle);
        else{
            pending=dispatch_group_create();
            if(mode==Measure)status=realtime(handle);
            else offline(handle);
        }
        nr_stop(handle);
        if(arenaMode){
            if(recordPath)saveMatchTake();
            printf("Arena: %d ticks, round %d, score %d-%d, survivors %d-%d\n",matchState.tick,matchState.round,
                matchState.score[0],matchState.score[1],arena_alive(&matchState,0),arena_alive(&matchState,1));
        }else if(recordPath)finishRideTake();
        // Measure only after delivery is complete. Never synchronize with
        // disk workers while the clock driving playback is running.
        dispatch_sync(meshReadQueue(),^{});
        for(int view=0;view<2;view++){
            NRVisualResources *res=(__bridge NRVisualResources*)caches[view];
            NSUInteger total=0,live=0,loads=0,evictions=0,hints=0,slabs=0;
            NSUInteger hits=0,deferred=0,cancelled=0,failed=0,ready=0,peakSum=0;
            NSMutableSet *seen=[NSMutableSet set];
            for(NRFragmentPass *pass in res.passes){
                NRGeometry *geo=pass->geometry;
                if(!geo)continue;
                for(unsigned j=0;j<NR_GEOMETRY_OBJECTS;j++){
                    NRMeshStream *s=geo->streams[j];
                    if(!s || [seen containsObject:s])continue;
                    [seen addObject:s];
                    @synchronized(s){
                        total+=s->bytes;live+=s->live;loads+=s->loads;evictions+=s->evictions;
                        hints+=s->prefetches;slabs+=s->slabs.count;peakSum+=s->highWater;
                        hits+=s->hits;deferred+=s->skipped;cancelled+=s->cancelled;
                        failed+=s->failed;ready+=s->ready;
                    }
                }
            }
            if(total)fprintf(stderr,"stream view=%d pages=%zu mapped=%zu evicted=%zu advised=%zu resident=%zu archive=%zu"
                " prefetchedHits=%zu deferred=%zu cancelled=%zu readFailures=%zu readyBytes=%zu sumOfPeakBytes=%zu\n",
                view,slabs,loads,evictions,hints,live,total,hits,deferred,cancelled,failed,ready,peakSum);
        }
        for(int i=0;i<2;i++)nr_text_cache_release(caches[i]);
        return status;
    }@catch(NSException *error){fail(@"%@",error.reason);}
}}
// This host does not request the review player or a motion badge.
CVPixelBufferRef nr_review_copy_frame(double time,CVPixelBufferRef *stats){abort();}
uint64_t nr_review_selection(void){return 0;}
void nr_review_frame_presented(uint64_t selection,unsigned output){abort();}
void producer_motion_encode_live(id<MTLCommandBuffer> cb,id<MTLTexture> dst,uint32_t seed,float t,const float *layers,uint32_t count,uint32_t div){abort();}
