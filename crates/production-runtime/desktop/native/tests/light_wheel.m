// Exercise the same sampled-layer ABI, command encoder and GPU admission policy
// as the desktop timeline. No file decode, playback UI or substitute renderer.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>
#import <ImageIO/ImageIO.h>
#import <mach/mach_time.h>
#import <unistd.h>
#import "gpu_scheduler.h"
#import "motion_schedule.h"

enum { FPS=30, Frames=19*FPS, Warmup=FPS, Slots=2, Views=2, Rows=7, Stride=164 };
static const int widths[]={1920,1080}, heights[]={1080,1920};
static NSString *const names[]={@"landscape",@"portrait"};
static NSString *directory, *source;
static id<MTLDevice> device;
static id<MTLCommandQueue> queue;
static float layers[Rows][Stride];
typedef struct { double host, submit, start, end, done; } Sample;
static Sample samples[Frames][Views];
static id<MTLBuffer> outputs[Slots][Views];
static NSMutableDictionary *scratch[Slots][Views];
static dispatch_group_t pending[Slots];

static void __attribute__((noreturn)) fail(NSString *format,...) {
    va_list ap;
    va_start(ap,format);
    NSString *message=[[NSString alloc] initWithFormat:format arguments:ap];
    va_end(ap);
    fprintf(stderr,"%s\n",message.UTF8String);
    exit(2);
}
static void setup(void) {
    device=MTLCreateSystemDefaultDevice();
    queue=[device newCommandQueue];
    if(!queue)fail(@"Metal is required");
    for(int slot=0;slot<Slots;++slot){
        pending[slot]=dispatch_group_create();
        for(int k=0;k<Views;++k){
            scratch[slot][k]=[NSMutableDictionary dictionary];
            outputs[slot][k]=[device newBufferWithLength:widths[k]*heights[k]*4 options:MTLResourceStorageModeShared];
            if(!outputs[slot][k])fail(@"Missing HD output buffer");
        }
    }
    for(int i=0;i<Rows;++i){
        float *v=layers[i];
        v[0]=31; v[1]=v[2]=.5f; v[3]=v[5]=v[7]=1; v[6]=v[8]=.5f; v[20]=4+i;
    }
    float *wheel=layers[0];
    wheel[28]=Rows; wheel[3]=.5f; wheel[6]=.047f; wheel[7]=2.9f;
    wheel[9]=1; wheel[10]=97.f/255; wheel[11]=16.f/255; wheel[22]=.5f;
    layers[1][7]=5.8f;
    layers[3][22]=.5f;
    layers[5][5]=0;
    layers[5][7]=0;
    if (getenv("EVOLUTION_TEST")) {
        wheel[20]=11;wheel[3]=1;wheel[7]=1.4;wheel[22]=0;
        wheel[9]=.27;wheel[10]=.86;wheel[11]=1.;
        layers[2][5]=.33f;
        layers[4][8]=0;
    }
}
static void drain(int slot) {
    if(dispatch_group_wait(pending[slot],dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)))
        fail(@"GPU did not retire both views");
}
static void submit(int frame, int slot, Sample *pair) {
    drain(slot);
    if (getenv("EVOLUTION_TEST")) {
        float stage=fminf(5.f,(float)frame/100.f);
        layers[0][8]=stage*.2f;
        layers[0][22]=fmaxf(0.f,1.f-fabsf(stage-3.f))*.11f;
        layers[4][4]=25.f*sinf(frame*.025);
    }
    ProducerMotionJob job={.shader=source.UTF8String,.layers=&layers[0][0],.count=Rows,.seconds=(frame+.5f)/FPS};
    NSMutableDictionary *thread=NSThread.currentThread.threadDictionary;
    for(int k=0;k<Views;++k){
        Sample *sample=pair?pair+k:NULL;
        if(sample)sample->host=CACurrentMediaTime();
        id<MTLCommandBuffer> cb=[queue commandBuffer];
        thread[@"Producer.Motion.ActiveScratch"]=scratch[slot][k];
        BOOL ok=cb && producer_motion_encode_timeline(cb,outputs[slot][k],widths[k],heights[k],&job);
        [thread removeObjectForKey:@"Producer.Motion.ActiveScratch"];
        if(!ok)fail(@"Frame %d %@ failed to encode",frame,names[k]);
        dispatch_group_enter(pending[slot]);
        [cb addCompletedHandler:^(id<MTLCommandBuffer> done) {
            double now=CACurrentMediaTime();
            if(done.status!=MTLCommandBufferStatusCompleted)
                fail(@"Frame %d %@ failed on GPU %@",frame,names[k],done.error);
            if(sample){
                sample->start=done.GPUStartTime;
                sample->end=done.GPUEndTime;
                sample->done=now;
            }
            dispatch_group_leave(pending[slot]);
        }];
        if(sample)sample->submit=CACurrentMediaTime();
        producer_gpu_commit(cb,ProducerGPUTimeline);
    }
}
static NSDictionary *stats(NSArray<NSNumber *> *data) {
    NSArray<NSNumber *> *a=[data sortedArrayUsingSelector:@selector(compare:)];
    double sum=0; for(NSNumber *v in a)sum+=v.doubleValue;
    return @{@"mean":@(sum/a.count),@"p50":a[(a.count-1)/2],@"p95":a[(a.count*95-1)/100],
             @"p99":a[(a.count*99-1)/100],@"max":a.lastObject};
}
static int benchmark(void) {
    for(int i=0;i<Warmup;++i)@autoreleasepool{ submit(i,i%Slots,NULL); }
    for(int slot=0;slot<Slots;++slot)drain(slot);
    mach_timebase_info_data_t timebase;
    mach_timebase_info(&timebase);
    double ticksPerSecond=1.e9*timebase.denom/timebase.numer;
    uint64_t base=mach_absolute_time();
    double t0=base/ticksPerSecond;
    for(int i=0;i<Frames;++i)@autoreleasepool{
        mach_wait_until(base+(uint64_t)(ticksPerSecond*i/FPS));
        submit(i,i%Slots,samples[i]);
    }
    for(int slot=0;slot<Slots;++slot)drain(slot);
    // Count the actual completion callback against every absolute deadline.
    // Finishing two frames in the following tick never erases a late frame.
    NSMutableArray *gpu=[NSMutableArray array], *latency=[NSMutableArray array], *gaps=[NSMutableArray array];
    NSMutableString *csv=[@"frame,clock_s,view,encode_ms,submit_ms,gpu_start_ms,gpu_end_ms,callback_ms,late\n" mutableCopy];
    int misses=0, over50=0, late[Views]={0};
    double previous=0,first=0;
    for(int i=0;i<Frames;++i){
        double clock=t0+(double)i/FPS,deadline=clock+1./FPS;
        double done=0,begin=INFINITY,end=0;
        for(int k=0;k<Views;++k){
            Sample a=samples[i][k];
            if(a.start<=0 || a.end<=a.start || a.done<a.submit)fail(@"Frame %d %@ missing GPU timing",i,names[k]);
            begin=fmin(begin,a.start);end=fmax(end,a.end);done=fmax(done,a.done);
            late[k]+=a.done>deadline;
            [csv appendFormat:@"%d,%.8f,%@,%.5f,%.5f,%.5f,%.5f,%.5f,%d\n",i,(i+.5)/FPS,names[k],
                (a.host-clock)*1000,(a.submit-clock)*1000,(a.start-clock)*1000,
                (a.end-clock)*1000,(a.done-clock)*1000,a.done>deadline];
        }
        [gpu addObject:@((end-begin)*1000)]; [latency addObject:@((done-clock)*1000)];
        if(i){[gaps addObject:@((done-previous)*1000)];over50+=done-previous>.050;}
        else first=done;
        previous=done;
        misses+=done>deadline;
    }
    NSDictionary *report=@{@"device":device.name,@"path":@"producer_motion_encode_timeline",
        @"fpsTarget":@(FPS),@"warmupPairs":@(Warmup),@"pairs":@(Frames),
        @"landscape":@{@"width":@(widths[0]),@"height":@(heights[0]),@"late":@(late[0])},
        @"portrait":@{@"width":@(widths[1]),@"height":@(heights[1]),@"late":@(late[1])},
        @"pairGPUms":stats(gpu),@"pairCallbackLatencyMs":stats(latency),@"pairGapMs":stats(gaps),
        @"pairGapsOver50ms":@(over50),@"pairMisses":@(misses),@"wallFps":@((Frames-1)/(previous-first)),
        @"onTimePairs":@(Frames-misses),@"passed":@(misses==0)};
    NSError *e=nil;
    NSData *json=[NSJSONSerialization dataWithJSONObject:report options:NSJSONWritingPrettyPrinted|NSJSONWritingSortedKeys error:&e];
    if(![json writeToFile:[directory stringByAppendingPathComponent:@"timing.json"] options:NSDataWritingAtomic error:&e] ||
       ![csv writeToFile:[directory stringByAppendingPathComponent:@"frames.csv"] atomically:YES encoding:NSUTF8StringEncoding error:&e])
        fail(@"Writing timing data failed %@",e);
    fwrite(json.bytes,1,json.length,stdout);puts("");
    return misses?1:0;
}

static void photo(int k, int frame, NSString *suffix) {
    int w=widths[k],h=heights[k];
    NSString *file=[NSString stringWithFormat:@"%@-%03d%@.png",names[k],frame,suffix];
    NSURL *url=[NSURL fileURLWithPath:[directory stringByAppendingPathComponent:file]];
    CGDataProviderRef data=CGDataProviderCreateWithData(NULL,outputs[0][k].contents,w*h*4,NULL);
    CGColorSpaceRef color=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGImageRef image=CGImageCreate(w,h,8,32,w*4,color,kCGImageAlphaLast|kCGBitmapByteOrder32Big,data,NULL,false,kCGRenderingIntentDefault);
    CGImageDestinationRef dest=CGImageDestinationCreateWithURL((__bridge CFURLRef)url,CFSTR("public.png"),1,NULL);
    if(!image || !dest)fail(@"Cannot create %@",url);
    CGImageDestinationAddImage(dest,image,NULL);
    if(!CGImageDestinationFinalize(dest))fail(@"Cannot write %@",url);
    CFRelease(dest);CGImageRelease(image);CGColorSpaceRelease(color);CGDataProviderRelease(data);
}
static void still(int frame, BOOL change) {
    submit(frame,0,NULL);drain(0);
    for(int k=0;k<Views;++k)photo(k,frame,@"");
    if(!change || getenv("EVOLUTION_TEST"))return;
    // Change only the ring's RGB. The time, camera and every other row stay fixed.
    float original[3];memcpy(original,layers[0]+9,sizeof(original));
    layers[0][9]=.04f;layers[0][10]=.64f;layers[0][11]=1;
    submit(frame,1,NULL);drain(1);
    memcpy(layers[0]+9,original,sizeof(original));
    for(int k=0;k<Views;++k){
        const uint8_t *a=outputs[0][k].contents,*b=outputs[1][k].contents;
        int changed=0,blue=0;
        for(int n=0;n<widths[k]*heights[k]*4;n+=4){
            changed+=abs(a[n]-b[n])+abs(a[n+1]-b[n+1])+abs(a[n+2]-b[n+2])>12;
            blue+=b[n+2]>a[n+2]+15;
        }
        if(changed<500 || blue<100)fail(@"Changing wheel color did not change %@ at frame %d",names[k],frame);
        printf("%s %d · %d pixels changed, %d increased blue\n",names[k].UTF8String,frame,changed,blue);
        memcpy(outputs[0][k].contents,outputs[1][k].contents,outputs[1][k].length);
        photo(k,frame,@"-cyan");
    }
    // Title fades affect the entire scene without altering the RGB radiance.
    layers[0][26]=.5f;
    submit(frame,1,NULL);drain(1);
    layers[0][26]=0;
    for(int k=0;k<Views;++k){
        const uint8_t *rgb=outputs[1][k].contents;
        for(int n=3;n<widths[k]*heights[k]*4;n+=4)
            if(abs(rgb[n]-128)>1) fail(@"Incorrect scene fade in %@",names[k]);
    }
}

// Never enable encoding or readbacks during the paced benchmark. The movie
// pass samples the same callbacks and buffers at every half-frame time.
static AVAssetWriter *writer[Views];
static AVAssetWriterInput *input[Views];
static AVAssetWriterInputPixelBufferAdaptor *adaptor[Views];
static void openMovie(int k){
    NSString *file=[names[k] stringByAppendingPathExtension:@"mp4"];
    NSURL *url=[NSURL fileURLWithPath:[directory stringByAppendingPathComponent:file]];
    NSError *e=nil;
    writer[k]=[AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:&e];
    if(!writer[k])fail(@"Opening %@ failed %@",url,e);
    NSDictionary *settings=@{AVVideoCodecKey:AVVideoCodecTypeH264,AVVideoWidthKey:@(widths[k]),AVVideoHeightKey:@(heights[k]),
        AVVideoCompressionPropertiesKey:@{AVVideoAverageBitRateKey:@8400000,AVVideoExpectedSourceFrameRateKey:@(FPS),
            AVVideoMaxKeyFrameIntervalKey:@(FPS),AVVideoAllowFrameReorderingKey:@NO}};
    input[k]=[AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:settings];
    input[k].mediaTimeScale=FPS;
    NSDictionary *attrs=@{(NSString *)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA),
        (NSString *)kCVPixelBufferWidthKey:@(widths[k]),(NSString *)kCVPixelBufferHeightKey:@(heights[k]),
        (NSString *)kCVPixelBufferIOSurfacePropertiesKey:@{}};
    adaptor[k]=[AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input[k]
        sourcePixelBufferAttributes:attrs];
    if(![writer[k] canAddInput:input[k]])fail(@"Writer rejected %@",url);
    [writer[k] addInput:input[k]];
    if(![writer[k] startWriting])fail(@"Starting %@ failed %@",url,writer[k].error);
    [writer[k] startSessionAtSourceTime:kCMTimeZero];
}
static void append(int frame,int k){
    double limit=CACurrentMediaTime()+10.;
    while(!input[k].readyForMoreMediaData){
        if(writer[k].status!=AVAssetWriterStatusWriting || CACurrentMediaTime()>limit)
            fail(@"Writer stalled %@ %@",names[k],writer[k].error);
        usleep(1000);
    }
    CVPixelBufferRef pixel=NULL;
    if(!adaptor[k].pixelBufferPool || CVPixelBufferPoolCreatePixelBuffer(NULL,adaptor[k].pixelBufferPool,&pixel)
        || CVPixelBufferLockBaseAddress(pixel,0))fail(@"Pixel buffer allocation failed");
    if(CVPixelBufferGetWidth(pixel)!=widths[k] || CVPixelBufferGetHeight(pixel)!=heights[k])
        fail(@"Unexpected capture size %@",names[k]);
    const uint32_t *src=outputs[frame%Slots][k].contents;
    uint8_t *dst=CVPixelBufferGetBaseAddress(pixel);
    size_t stride=CVPixelBufferGetBytesPerRow(pixel);
    for(int y=0;y<heights[k];++y){
        uint32_t *row=(uint32_t *)(dst+y*stride);
        for(int x=0;x<widths[k];++x){
            uint32_t p=src[y*widths[k]+x];
            row[x]=(p&0xff00ff00u)|((p>>16)&0xffu)|((p&0xffu)<<16);
        }
    }
    CVPixelBufferUnlockBaseAddress(pixel,0);
    if(![adaptor[k] appendPixelBuffer:pixel withPresentationTime:CMTimeMake(frame,FPS)])
        fail(@"Appending %@ frame %d failed %@",names[k],frame,writer[k].error);
    CVPixelBufferRelease(pixel);
}
static void record(void){
    for(int k=0;k<Views;++k)openMovie(k);
    for(int i=0;i<=Frames;++i)@autoreleasepool{
        if(i<Frames)submit(i,i%Slots,NULL);
        if(i){
            drain((i-1)%Slots);
            for(int k=0;k<Views;++k)append(i-1,k);
        }
    }
    for(int k=0;k<Views;++k){
        [input[k] markAsFinished];
        [writer[k] endSessionAtSourceTime:CMTimeMake(Frames,FPS)];
        dispatch_semaphore_t done=dispatch_semaphore_create(0);
        [writer[k] finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        if(dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)) ||
           writer[k].status!=AVAssetWriterStatusCompleted)fail(@"Finalizing %@ failed %@",names[k],writer[k].error);
        printf("Wrote %s, %d frames, %dx%d\n",writer[k].outputURL.path.UTF8String,Frames,widths[k],heights[k]);
    }
}
int main(int argc,const char **argv){
    @autoreleasepool{
        if(argc<4)fail(@"Expected shader, mode and output directory");
        source=[NSString stringWithContentsOfFile:@(argv[1]) encoding:NSUTF8StringEncoding error:NULL];
        if(!source)fail(@"Could not load producer motion shader");
        directory=@(argv[3]);
        setup();
        if(!strcmp(argv[2],"bench"))return benchmark();
        if(!strcmp(argv[2],"record")){record();return 0;}
        if(strcmp(argv[2],"stills"))fail(@"Expected bench, record or stills");
        if(argc==4){still(66,YES);still(433,NO);}
        for(int i=4;i<argc;++i)@autoreleasepool{
            char *tail=NULL;
            long index=strtol(argv[i],&tail,10);
            if(!argv[i][0] || *tail || index<0 || index>=Frames)fail(@"Still index must be 0 through 569");
            still((int)index,i==4);
        }
    }
    return 0;
}
