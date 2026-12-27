// Capture the very same spatial mix as the player without opening any device.
// Exactly four simulation ticks produce one 30 Hz frame and 1,600 stereo samples.
static AVAssetWriterInput *matchAudioInputs[2];
static CMAudioFormatDescriptionRef arenaAudioFormat;
static void matchExportStart(int k,AVAssetWriter *writer){
    if(!arenaMode)return;
    if(!arenaAudioFormat){
        AudioStreamBasicDescription pcm={.mFormatID=kAudioFormatLinearPCM,.mSampleRate=FoleyRate,
            .mFormatFlags=kAudioFormatFlagIsFloat|kAudioFormatFlagIsPacked,.mBitsPerChannel=32,
            .mChannelsPerFrame=2,.mBytesPerFrame=8,.mFramesPerPacket=1,.mBytesPerPacket=8};
        if(CMAudioFormatDescriptionCreate(NULL,&pcm,0,NULL,0,NULL,NULL,&arenaAudioFormat))
            fail(@"Cannot describe the stereo mix");
        foleyPrepare();
        atomic_store(&matchAudioReady,true);
    }
    NSDictionary *settings=@{AVFormatIDKey:@(kAudioFormatMPEG4AAC),AVNumberOfChannelsKey:@2,
                              AVSampleRateKey:@(FoleyRate),AVEncoderBitRateKey:@192000};
    matchAudioInputs[k]=[AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio
        outputSettings:settings sourceFormatHint:arenaAudioFormat];
    if(![writer canAddInput:matchAudioInputs[k]])fail(@"Movie cannot accept stereo audio");
    [writer addInput:matchAudioInputs[k]];
}
static CMSampleBufferRef matchExportAudio(int frame){
    enum { n=FoleyRate/30 };
    float left[n],right[n],pcm[2*n];
    matchAudioFrame(&matchState,matchSubject());
    foleyMix(left,right,n);
    for(int j=0;j<n;j++){pcm[2*j]=left[j];pcm[2*j+1]=right[j];}
    CMBlockBufferRef block=NULL;
    CMSampleBufferRef sample=NULL;
    if(CMBlockBufferCreateWithMemoryBlock(NULL,NULL,sizeof(pcm),NULL,NULL,0,sizeof(pcm),0,&block)||
       CMBlockBufferReplaceDataBytes(pcm,block,0,sizeof(pcm))||
       CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL,block,arenaAudioFormat,n,
           CMTimeMake((int64_t)frame*n,FoleyRate),NULL,&sample))fail(@"Cannot encode game effects");
    CFRelease(block);
    return sample;
}
// Hardware H.264 may wait for AAC to run ahead by a number of packets.
// Simulate the bounded input sequence on the host once for sound, then
// restore the initial match for pictures. Both encoders drain independently.
static dispatch_group_t mixDone;
static void matchExportMix(int frames){
    ArenaSim initial=matchState;
    int initialOwner=matchOwner,initialView=matchView;
    NSUInteger initialSamples=matchSamples;
    mixDone=dispatch_group_create();
    dispatch_queue_t queues[2];
    for(int k=0;k<2;k++)queues[k]=dispatch_queue_create("producer.arena.audio",DISPATCH_QUEUE_SERIAL);
    for(int f=0;f<frames;f++)@autoreleasepool{
        for(int j=0;j<4;j++)matchTick();
        CMSampleBufferRef sample=matchExportAudio(f);
        for(int k=0;k<2;k++){
            CFRetain(sample);
            dispatch_group_async(mixDone,queues[k],^{
                AVAssetWriterInput *channel=matchAudioInputs[k];
                double deadline=CACurrentMediaTime()+90.;
                while(!channel.readyForMoreMediaData){
                    if(CACurrentMediaTime()>deadline)fail(@"Game mix timed out");
                    usleep(1000);
                }
                if(![channel appendSampleBuffer:sample])fail(@"Rejected arena mix at frame %d",f);
                CFRelease(sample);
                if(f==frames-1)[channel markAsFinished];
            });
        }
        CFRelease(sample);
    }
    matchState=initial;matchSamples=initialSamples;matchCursor=0;
    matchOwner=initialOwner;matchView=initialView;
}
static void matchExportFinish(void){
    if(arenaAudioFormat){
        if(dispatch_group_wait(mixDone,dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)))
            fail(@"Could not drain arena mix");
        CFRelease(arenaAudioFormat);arenaAudioFormat=NULL;
    }
}
