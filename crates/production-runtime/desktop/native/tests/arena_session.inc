// Simulation and replay have no knowledge of Metal, the monitor or output aspect.
// The session is owned by the host. Each slot supplies intent, never positions.
#include "arena_sim.h"
static ArenaSim matchState;
static NSArray<NSString *> *matchNames;
static NSString *matchSignature,*matchLegacySignature;
static NSUInteger matchSamples,matchCursor;
static int matchOwner=0,matchView=0; // -1 means bots only. Views: POV / jib / overhead.
static BOOL arenaMode;
static atomic_bool matchWaiting;
enum { MatchLimit=60*120, MatchMaxBytes=8*1024*1024 };
typedef struct {
    ParticipantInput seats[10];
    int owner,view;
} MatchTick;
static MatchTick matchTape[MatchLimit];

static int matchInteger(id value,int lo,int hi) {
    if(![value isKindOfClass:NSNumber.class]||CFGetTypeID((__bridge CFTypeRef)value)==CFBooleanGetTypeID())
        fail(@"Expected arena integer");
    double n=[value doubleValue];
    if(!isfinite(n)||n!=floor(n)||n<lo||n>hi)fail(@"Invalid arena integer");
    return (int)n;
}
static float matchFloat(id value,double lo,double hi) {
    if(![value isKindOfClass:NSNumber.class]||CFGetTypeID((__bridge CFTypeRef)value)==CFBooleanGetTypeID())
        fail(@"Expected arena number");
    double n=[value doubleValue];
    if(!isfinite(n)||n<lo||n>hi)fail(@"Invalid arena value");
    return n;
}
static void readMatchTake(void) {
    int fd=open(replayPath.fileSystemRepresentation,O_RDONLY|O_NOFOLLOW|O_NONBLOCK);
    struct stat st;
    if(fd<0||fstat(fd,&st)||!S_ISREG(st.st_mode)||st.st_size<=0||st.st_size>MatchMaxBytes)
        fail(@"Expected a regular arena take of at most 8 MiB");
    NSFileHandle *source=[[NSFileHandle alloc]initWithFileDescriptor:fd closeOnDealloc:YES];
    NSData *bytes=[source readDataOfLength:(NSUInteger)st.st_size];
    [source closeFile];
    NSDictionary *take=[NSJSONSerialization JSONObjectWithData:bytes options:0 error:nil];
    if(![take isKindOfClass:NSDictionary.class]||![take[@"format"] isEqual:@"producer.arena-take/1"]||
       (![take[@"rules"] isEqual:matchSignature]&&![take[@"rules"] isEqual:matchLegacySignature])||![take[@"hz"] isEqual:@120])
        fail(@"This take needs the original arena rules");
    NSArray *ticks=take[@"ticks"];
    if(![ticks isKindOfClass:NSArray.class]||!ticks.count||ticks.count>MatchLimit||ticks.count%4)
        fail(@"Use 1–1800 complete arena frames");
    for(NSArray *sample in ticks){
        if(![sample isKindOfClass:NSArray.class]||sample.count!=12)fail(@"Expected ten input slots");
        MatchTick *tick=&matchTape[matchSamples++];
        tick->owner=matchInteger(sample[0],-1,9);
        tick->view=matchInteger(sample[1],0,2);
        for(int i=0;i<10;i++){
            NSArray *v=sample[2+i];
            if(![v isKindOfClass:NSArray.class]||v.count!=5)fail(@"Invalid player controls");
            int bits=matchInteger(v[4],0,15);
            tick->seats[i]=(ParticipantInput){.forward=matchFloat(v[0],-1.001,1.001),
                .right=matchFloat(v[1],-1.001,1.001),.yaw=matchFloat(v[2],-32,32),
                .pitch=matchFloat(v[3],-1.58,1.58),.fire=bits&1,.sprint=!!(bits&2),
                .reload=!!(bits&4),.crouch=!!(bits&8)};
        }
    }
}
static void saveMatchTake(void) {
    if(!matchSamples)return;
    // Write one tick at a time into bounded memory. Never overwrite an existing take.
    NSMutableData *data=[NSMutableData data];
    NSString *prefix=[NSString stringWithFormat:@"{\"format\":\"producer.arena-take/1\",\"hz\":120,\"rules\":\"%@\",\"ticks\":[",matchSignature];
    [data appendData:[prefix dataUsingEncoding:NSUTF8StringEncoding]];
    for(NSUInteger j=0;j<matchSamples;j++)@autoreleasepool {
        const MatchTick *tick=&matchTape[j];
        NSMutableArray *v=[NSMutableArray arrayWithObjects:@(tick->owner),@(tick->view),nil];
        for(int i=0;i<10;i++){
            ParticipantInput p=tick->seats[i];
            int flags=!!p.fire+2*!!p.sprint+4*!!p.reload+8*!!p.crouch;
            [v addObject:@[@((double)p.forward),@((double)p.right),@((double)p.yaw),@((double)p.pitch),@(flags)]];
        }
        if(j)[data appendBytes:"," length:1];
        [data appendData:[NSJSONSerialization dataWithJSONObject:v options:0 error:nil]];
    }
    [data appendBytes:"]}" length:2];
    NSError *error=nil;
    if(data.length>MatchMaxBytes||![data writeToFile:recordPath options:NSDataWritingWithoutOverwriting error:&error])
        fail(@"Could not save arena take: %@",error.localizedDescription);
}
static void prepareMatch(void) {
    NSDictionary *a=readStudioJSON(@"world.json")[@"arena"];
    if(![a isKindOfClass:NSDictionary.class]||![a[@"format"] isEqual:@"producer.arena/1"])
        fail(@"Expected producer.arena/1 in this world");
    NSArray *boxes=a[@"cover"],*scripts=a[@"roster"];
    if(![boxes isKindOfClass:NSArray.class]||!boxes.count||boxes.count>ARENA_MAX_COVER||
       ![scripts isKindOfClass:NSArray.class]||scripts.count!=10)fail(@"Invalid arena cover or roster");
    ArenaCover cover[ARENA_MAX_COVER];
    int index=0;
    for(NSDictionary *b in boxes){
        if(![b isKindOfClass:NSDictionary.class])fail(@"Expected arena cover box");
        ArenaCover box={matchFloat(b[@"x"],-14,14),matchFloat(b[@"z"],-20,20),
            matchFloat(b[@"hx"],.08,8),matchFloat(b[@"hz"],.08,8),matchFloat(b[@"height"],.1,6)};
        if(fabsf(box.x)+box.hx>14||fabsf(box.z)+box.hz>20)fail(@"Cover overlaps arena boundary or spawn");
        cover[index++]=box;
    }
    arena_init(&matchState,matchInteger(a[@"seed"],1,INT_MAX),cover,index);
    NSMutableArray *names=[NSMutableArray array];
    for(int i=0;i<10;i++){
        NSDictionary *job=scripts[i];
        if(![job isKindOfClass:NSDictionary.class]||![job[@"name"] isKindOfClass:NSString.class]||
           ![job[@"name"] length]||[job[@"name"] length]>16)fail(@"Expected named script for slot %d",i);
        matchState.script[i]=(ArenaScript){.lane=matchFloat(job[@"lane"],-13,13),
            .reaction=matchFloat(job[@"reaction"],.05,1.5),.aggression=matchFloat(job[@"aggression"],0,1),
            .spread=matchFloat(job[@"spread"],0,.2)};
        [names addObject:job[@"name"]];
    }
    matchNames=names;
    // The take contains all ten decisions on every tick. Retuning a bot does
    // not change a recorded input. Physical rules still have to match.
    matchLegacySignature=rideSignature(a);
    matchSignature=rideSignature(@{@"format":a[@"format"],@"cover":boxes,@"seed":a[@"seed"],
        @"points":@(ARENA_POINTS),@"hz":@(ARENA_HZ)});
    if(replayPath)readMatchTake();
    if(mode!=Play)matchOwner=-1;
    atomic_store(&matchWaiting,mode==Play);
}
static ParticipantInput matchLocalIntent(void);
static void matchTick(void){
    MatchTick t={0};
    if(replayPath){
        if(matchCursor>=matchSamples)fail(@"End of match replay");
        t=matchTape[matchCursor];
        matchOwner=t.owner;matchView=t.view;
    }else{
        ParticipantInput local={0};
        if(mode==Play)local=matchLocalIntent();
        else {
            // Camera cuts are recorded in the take too, so playback can use
            // different scripts without changing the selected viewpoint.
            int frame=(matchState.tick/4)%660;
            matchView=(frame<51||(frame>=279&&frame<342)||frame>=627)?1:0;
        }
        t.owner=matchOwner;t.view=matchView;
        for(int i=0;i<10;i++)t.seats[i]=i==matchOwner?local:arena_bot_input(&matchState,i);
        if(recordPath&&matchSamples<MatchLimit)matchTape[matchSamples++]=t;
    }
    arena_step(&matchState,t.seats);
    matchCursor++;
}
