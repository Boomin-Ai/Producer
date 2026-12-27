// Preview shares the Program NV12 pixel buffers. Never convert these on the CPU.
static AVSampleBufferDisplayLayer *display[2];
static NSWindow *window;
static atomic_bool paused,closed;
static atomic_int seekBy;
static void displayBuffer(unsigned output,CVPixelBufferRef image,uint64_t frame){
    CMVideoFormatDescriptionRef fmt=NULL;
    CMSampleBufferRef sample=NULL;
    CMSampleTimingInfo time={CMTimeMake(1,30),CMTimeMake(frame,30),kCMTimeInvalid};
    if(CMVideoFormatDescriptionCreateForImageBuffer(NULL,image,&fmt))return;
    OSStatus error=CMSampleBufferCreateReadyWithImageBuffer(NULL,image,fmt,&time,&sample);
    CFRelease(fmt);
    if(error)return;
    CFArrayRef attributes=CMSampleBufferGetSampleAttachmentsArray(sample,YES);
    CFDictionarySetValue((CFMutableDictionaryRef)CFArrayGetValueAtIndex(attributes,0),
                         kCMSampleAttachmentKey_DisplayImmediately,kCFBooleanTrue);
    dispatch_async(dispatch_get_main_queue(),^{
        AVSampleBufferDisplayLayer *layer=display[output];
        if(layer.status==AVQueuedSampleBufferRenderingStatusFailed)[layer flush];
        if(layer.readyForMoreMediaData)[layer enqueueSampleBuffer:sample];
        CFRelease(sample);
    });
}
// Keep player information in the title bar. Neither feed has UI baked in.
static void rideTitle(void) {
    static int previousGate=-1, previousFalls=-1, previousFinish=-1, recorded=-1, previousCue=-1;
    int tick=recordPath?(int)(rideSamples/30):0;
    int cue=riderState.fallTime>0?2:ride_correction(&riderState);
    if(previousGate==riderState.checkpoint && previousFalls==riderState.falls &&
       previousFinish==riderState.finished && tick==recorded && cue==previousCue)return;
    recorded=tick;previousGate=riderState.checkpoint;previousCue=cue;
    previousFalls=riderState.falls;previousFinish=riderState.finished;
    int count=0,index=0;
    for(int i=0;i<ride_count;i++)if(ride_rows[i].flags&RideCheckpoint){
        count++;if(i<=riderState.checkpoint)index++;
    }
    NSString *take=recordPath?[NSString stringWithFormat:@"  ·  Take %ds / 60s",tick]:@"";
    NSString *balance=cue==2?@"Recovering from fall":
        cue>0?@"Lean right  X / L":cue<0?@"Lean left  Z / J":@"Z / X or J / L balance";
    NSString *status=riderState.finished?@"Finish  ·  Return to ride again":
        [NSString stringWithFormat:@"%@  ·  Gate %d/%d  ·  WASD / arrows  ·  Space jump  ·  R recover  ·  Drag orbit  ·  Scroll zoom  ·  C center",balance,index,count];
    NSString *text=[NSString stringWithFormat:@"%@  ·  Balance Dev  ·  %@%@  ·  Falls %d", title, status, take,riderState.falls];
    dispatch_async(dispatch_get_main_queue(),^{window.title=text;});
}
static void startWindow(void){
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    NSRect screen=NSScreen.mainScreen.visibleFrame;
    // Equal-height canvases, fitted to the visible screen.
    CGFloat ratio=16./9.+9./16.+.02;
    CGFloat h=MIN(screen.size.height*.8,screen.size.width*.89/ratio);
    NSRect frame=NSMakeRect(0,0,ratio*h,h);
    window=[[NSWindow alloc]initWithContentRect:frame styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|
        NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed=NO;
    window.title=[NSString stringWithFormat:@"%@    ·    World Lab    ·    Space to pause    ·    ← / → to seek    ·    Esc to close",title];
    window.contentAspectRatio=frame.size;
    window.contentMinSize=NSMakeSize(460,460/ratio);
    window.backgroundColor=NSColor.blackColor;
    window.contentView.wantsLayer=YES;
    for(int k=0;k<2;k++){
        display[k]=[AVSampleBufferDisplayLayer layer];
        display[k].frame=NSMakeRect(k?(16./9.+.02)*h:0,0,h*widths[k]/heights[k],h);
        display[k].videoGravity=AVLayerVideoGravityResizeAspect;
        [window.contentView.layer addSublayer:display[k]];
    }
    [NSNotificationCenter.defaultCenter addObserverForName:NSWindowDidResizeNotification object:window queue:nil usingBlock:^(NSNotification *n){
        NSSize size=window.contentView.bounds.size;
        CGFloat h=MIN(size.height,size.width/ratio);
        [CATransaction begin];[CATransaction setDisableActions:YES];
        for(int k=0;k<2;k++)display[k].frame=NSMakeRect((size.width-ratio*h)/2+(k?(16./9.+.02)*h:0),
            (size.height-h)/2,h*widths[k]/heights[k],h);
        [CATransaction commit];
    }];
    [NSNotificationCenter.defaultCenter addObserverForName:NSWindowWillCloseNotification object:window queue:nil usingBlock:^(NSNotification *n){
        atomic_store(&closed,true);
    }];
    if(arenaMode)arenaControl(window);
    else if(riding){
        rideTitle();
        rideEvents(window);
    }else [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *e){
        switch(e.keyCode){
            case 53:case 12:[window performClose:nil];break;
            case 13:if(e.modifierFlags&NSEventModifierFlagCommand)[window performClose:nil];else return e;break;
            case 49:if(!e.isARepeat)atomic_store(&paused,!atomic_load(&paused));break;
            case 123:case 124:atomic_fetch_add(&seekBy,(e.keyCode==123?-1:1)*(atomic_load(&paused)?1:30));break;
            default:return e;
        }
        return nil;
    }];
    [window center];
    [window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
}
