// Add a timestamp observer to the very same command buffers submitted by
// nr_render. No counters, fences or readbacks are inserted into a timed frame.
typedef struct {double delivered,submitted,begin,end;} FlightSample;
static FlightSample samples[2][18000];
static dispatch_group_t pending;
static FlightSample *currentSample;
static unsigned tiers[4],skipped;
static double origin;

static void observeCommit(id<MTLCommandBuffer> command,ProducerGPUWork work){
    FlightSample *s=currentSample;
    if(s)s->submitted=CACurrentMediaTime();
    if(pending){
        dispatch_group_enter(pending);
        [command addCompletedHandler:^(id<MTLCommandBuffer> done){
            if(s&&done.status==MTLCommandBufferStatusCompleted){
                s->begin=done.GPUStartTime;s->end=done.GPUEndTime;
            }
            dispatch_group_leave(pending);
        }];
    }
    producer_gpu_commit(command,work);
}
static void drainFrames(void){
    if(dispatch_group_wait(pending,dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)))
        fail(@"Timed out waiting for Metal completions");
}
static int compareDouble(const void *a,const void *b){
    double x=*(const double*)a,y=*(const double*)b;
    return (x>y)-(x<y);
}
static NSDictionary *summary(double *values,int n){
    if(!n)return @{@"samples":@0};
    qsort(values,n,sizeof(double),compareDouble);
    double sum=0;for(int i=0;i<n;i++)sum+=values[i];
    return @{@"samples":@(n),@"mean":@(sum/n),@"p50":@(values[(n-1)/2]),
        @"p95":@(values[(n*95-1)/100]),@"p99":@(values[(n*99-1)/100]),@"max":@(values[n-1])};
}
static NSDictionary *stats(int k,int count){
    // Pair delivery is the later callback. Pair GPU time is the envelope
    // from the first GPU start to the later end, including any overlap.
    static double gaps[18000],gpu[18000],queue[18000],latency[18000];
    int delivered=0,busy=0,longGaps=0,late=0;
    double prev=0,first=0;
    for(int i=0;i<count;i++){
        FlightSample a=samples[k%2][i],b=samples[k==2?1:k][i];
        if(!a.delivered||!b.delivered)continue;
        double now=fmax(a.delivered,b.delivered);
        if(delivered){
            double gap=(now-prev)*1000;
            gaps[delivered-1]=gap;
            if(gap>50)longGaps++;
        }else first=now;
        prev=now;
        double age=(now-origin-i/30.)*1000;
        latency[delivered++]=age;
        if(age>1000./30)late++;
        if(a.begin>0&&a.end>a.begin&&b.begin>0&&b.end>b.begin){
            gpu[busy]=(fmax(a.end,b.end)-fmin(a.begin,b.begin))*1000;
            queue[busy++]=fmax(0,fmin(a.begin,b.begin)-fmin(a.submitted,b.submitted))*1000;
        }
    }
    NSDictionary *gap=summary(gaps,MAX(0,delivered-1)),*time=summary(gpu,busy);
    double fps=(double)delivered*30/count;
    double wallFps=prev>first?(delivered-1)/(prev-first):0;
    printf("%s %d/%d %.3f fps, gaps p95 %.2f p99 %.2f max %.2f ms, >50 ms %d, GPU p95 %.2f ms (%d samples)\n",
        k==2?"Paired":k?"1080x1920":"1920x1080",delivered,count,fps,[gap[@"p95"] doubleValue],
        [gap[@"p99"] doubleValue],[gap[@"max"] doubleValue],longGaps,[time[@"p95"] doubleValue],busy);
    NSMutableDictionary *result=[@{@"delivered":@(delivered),@"fps":@(fps),@"wallFps":@(wallFps),
        @"gapsOver50ms":@(longGaps),@"gapMs":gap,@"gpuMs":time,@"queueMs":summary(queue,busy),
        @"latencyMs":summary(latency,delivered),@"overFrameBudget":@(late)} mutableCopy];
    if(k<2){result[@"width"]=@(widths[k]);result[@"height"]=@(heights[k]);}
    return result;
}
static int report(NSString *path,NSString *device,int count,int warmup,NRMode quality){
    NSDictionary *wide=stats(0,count),*tall=stats(1,count),*both=stats(2,count);
    int pairs=[both[@"delivered"] intValue];
    printf("paired=%d/%d geometry tiers=%u,%u,%u,%u\n",pairs,count,tiers[0],tiers[1],tiers[2],tiers[3]);
    NSDictionary *data=@{@"studio":studioID,@"device":device,@"mode":@"realtime",
       @"seconds":@(count/30),@"warmupSeconds":@(warmup/30),@"fpsTarget":@30,
       @"quality":quality==NRCinema?@"cinema":quality==NRStudio?@"studio":@"live",
       @"expectedPairs":@(count),@"paired":@(pairs),@"pairedFps":both[@"fps"],
       @"complete":@(pairs==count),@"cameraCues":@(keyCount),@"loopFrames":@(loopFrames),
       @"geometryTiers":@[@(tiers[0]),@(tiers[1]),@(tiers[2]),@(tiers[3])],
       @"skippedTicks":@(skipped),@"landscape":wide,@"portrait":tall,
       @"pairGapMs":both[@"gapMs"],@"pairGpuMs":both[@"gpuMs"],@"pairWallFps":both[@"wallFps"],
       @"pairLatencyMs":both[@"latencyMs"],@"pairGapsOver50ms":both[@"gapsOver50ms"],
       @"pairOverFrameBudget":both[@"overFrameBudget"]};
    if(path){
        NSError *error=nil;
        NSData *json=[NSJSONSerialization dataWithJSONObject:data options:NSJSONWritingPrettyPrinted|NSJSONWritingSortedKeys error:&error];
        if(![json writeToFile:path options:NSDataWritingAtomic error:&error])fail(@"Writing report %@ failed (%@)",path,error.localizedDescription);
    }
    return pairs==count?0:1;
}
