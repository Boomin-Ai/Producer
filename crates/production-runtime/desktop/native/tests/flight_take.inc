// Input-only recording. One sanitized sample per paired frame, never device
// events or pixels. All simulation and zoom filtering happens on the render
// thread. JSON work is kept off the interactive hot path.
#include <CommonCrypto/CommonDigest.h>
#include <errno.h>
#include <fcntl.h>
enum { RideTakeLimit=60*30, RideTakeMaxBytes=1024*1024 };
typedef struct {
    RideInput drive;
    int restart,center;
    float elevation,distance,reveal;
} RideFrame;
static RideFrame rideTape[RideTakeLimit];
static unsigned rideSamples,rideCursor;
static NSString *recordPath,*replayPath,*rideDigest;
static NSString *const rideTakeFormat=@"producer.ride-take/2";
static BOOL rideLegacy;

static void checkRidePaths(void){
    struct stat info;
    if(recordPath){
        if(!recordPath.length || lstat(recordPath.fileSystemRepresentation,&info)==0 || errno!=ENOENT)
            fail(@"Use a new take path, cannot create %@",recordPath);
        NSString *dir=recordPath.stringByDeletingLastPathComponent;
        if(!dir.length)dir=@".";
        if(stat(dir.fileSystemRepresentation,&info)||!S_ISDIR(info.st_mode)||access(dir.fileSystemRepresentation,W_OK))
            fail(@"Choose an existing, writable take directory");
    }
    if(outDir){
        if(lstat(outDir.fileSystemRepresentation,&info)==0){
            if(!S_ISDIR(info.st_mode))fail(@"Expected an empty ride output directory");
            NSArray *files=[NSFileManager.defaultManager contentsOfDirectoryAtPath:outDir error:nil];
            if(!files||files.count)fail(@"Choose a new or empty ride output directory");
        }else if(errno!=ENOENT)fail(@"Cannot inspect ride output directory %@",outDir);
    }
}
static NSString *rideSignature(NSDictionary *spec){
    NSData *canonical=[NSJSONSerialization dataWithJSONObject:spec options:NSJSONWritingSortedKeys error:nil];
    if(!canonical.length || canonical.length>RideTakeMaxBytes)fail(@"Invalid ride configuration");
    unsigned char hash[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(canonical.bytes,(CC_LONG)canonical.length,hash);
    NSMutableString *text=[NSMutableString string];
    for(unsigned i=0;i<sizeof(hash);i++)[text appendFormat:@"%02x",hash[i]];
    return text;
}
static double rideValue(id n,double lo,double hi){
    if(![n isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)n)==CFBooleanGetTypeID())
        fail(@"Expected numeric ride controls");
    double x=[n doubleValue];
    if(!isfinite(x)||x<lo||x>hi)fail(@"Ride control exceeds allowed range");
    return x;
}
static int rideFlag(id n){
    double v=rideValue(n,0,1);
    if(v!=0&&v!=1)fail(@"Expected binary ride controls");
    return (int)v;
}
static void prepareRideTake(NSDictionary *spec){
    if(!recordPath&&!replayPath)return;
    rideDigest=rideSignature(spec);
    if(!replayPath)return;
    int fd=open(replayPath.fileSystemRepresentation,O_RDONLY|O_NOFOLLOW|O_NONBLOCK);
    struct stat info;
    if(fd<0||fstat(fd,&info)||!S_ISREG(info.st_mode)||info.st_size<=0||info.st_size>RideTakeMaxBytes)
        fail(@"Expected a local take up to 1 MiB");
    NSFileHandle *source=[[NSFileHandle alloc] initWithFileDescriptor:fd closeOnDealloc:YES];
    NSData *data=[source readDataOfLength:RideTakeMaxBytes+1];
    [source closeFile];
    if(data.length!=(NSUInteger)info.st_size)fail(@"Incomplete ride take");
    NSDictionary *doc=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if(![doc isKindOfClass:NSDictionary.class]||doc.count!=4||![doc[@"fps"] isEqual:@30])
        fail(@"Expected a 30 Hz Producer ride take");
    rideLegacy=[doc[@"format"] isEqual:@"producer.ride-take/1"];
    if(!rideLegacy&&![doc[@"format"] isEqual:rideTakeFormat])fail(@"Unsupported Producer ride take");
    if(![doc[@"rideSHA256"] isEqual:rideDigest])fail(@"This take belongs to a different ride configuration");
    NSArray *frames=doc[@"frames"];
    if(![frames isKindOfClass:NSArray.class]||!frames.count||frames.count>RideTakeLimit)
        fail(@"A take must contain 1–1800 controller frames");
    for(NSDictionary *f in frames){
        if(![f isKindOfClass:NSDictionary.class]||f.count!=(rideLegacy?10:11))fail(@"Invalid controller frame");
        RideFrame frame={
            .drive={.forward=rideValue(f[@"forward"],-1,1),.right=rideValue(f[@"right"],-1,1),
                    .weight=rideLegacy?0:rideValue(f[@"weight"],-1,1),
                    .jump=rideFlag(f[@"jump"]),.reset=rideFlag(f[@"recover"]),.orbit=rideValue(f[@"yawRate"],-5,5)},
            .restart=rideFlag(f[@"restart"]),.center=rideFlag(f[@"recenter"]),
            .elevation=rideValue(f[@"elevation"],-1.3f,2.6f),.distance=rideValue(f[@"distance"],1.3f,6.5f),
            .reveal=rideValue(f[@"reveal"],0,1)
        };
        if(hypotf(frame.drive.forward,frame.drive.right)>1.00001f)fail(@"Invalid steering vector");
        rideTape[rideSamples++]=frame;
    }
}
static void finishRideTake(void){
    if(!recordPath)return;
    if(!rideSamples)fail(@"The window closed before the first controller frame");
    NSMutableArray *frames=[NSMutableArray arrayWithCapacity:rideSamples];
    for(unsigned i=0;i<rideSamples;i++){
        RideFrame f=rideTape[i];
        // Widen before encoding so a decoder recovers each original float.
        [frames addObject:@{@"forward":@((double)f.drive.forward),@"right":@((double)f.drive.right),
            @"weight":@((double)f.drive.weight),
            @"jump":@(f.drive.jump),@"recover":@(f.drive.reset),@"yawRate":@((double)f.drive.orbit),
            @"restart":@(f.restart),@"recenter":@(f.center),@"elevation":@((double)f.elevation),
            @"distance":@((double)f.distance),@"reveal":@((double)f.reveal)}];
    }
    NSDictionary *doc=@{@"format":rideTakeFormat,@"rideSHA256":rideDigest,@"fps":@30,@"frames":frames};
    NSError *error=nil;
    NSData *bytes=[NSJSONSerialization dataWithJSONObject:doc options:NSJSONWritingSortedKeys error:&error];
    if(!bytes.length||bytes.length>RideTakeMaxBytes||
       ![bytes writeToFile:recordPath options:NSDataWritingWithoutOverwriting error:&error])
        fail(@"Cannot create take %@ (%@)",recordPath,error.localizedDescription?:@"invalid data");
    printf("Saved %u controller frames (%.2fs) to %s\n",rideSamples,rideSamples/30.,recordPath.fileSystemRepresentation);
}
