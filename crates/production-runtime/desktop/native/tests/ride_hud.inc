// AppKit-only balance gauge. It sits above the landscape preview as a sibling
// of the display layer, outside both Program buffers and the recorded take.
static CALayer *rideGauge,*rideNeedle,*rideKey[2];
static CATextLayer *rideHint,*rideLetter[2];
static NSColor *rideInk,*rideMint,*rideGold,*rideCoral,*rideCap;

static CALayer *rideHUDPart(CALayer *parent,CGRect frame,CGFloat radius,NSColor *color){
    CALayer *layer=[CALayer layer];
    layer.frame=frame;layer.cornerRadius=radius;
    layer.backgroundColor=color.CGColor;
    [parent addSublayer:layer];
    return layer;
}
static CATextLayer *rideHUDLabel(CALayer *parent,CGRect frame,CGFloat size,NSString *text){
    CATextLayer *layer=[CATextLayer layer];
    layer.frame=frame;layer.contentsScale=2;
    layer.font=(__bridge CFTypeRef)[NSFont systemFontOfSize:size weight:NSFontWeightBold];
    layer.fontSize=size;layer.alignmentMode=kCAAlignmentCenter;
    layer.string=text;layer.foregroundColor=NSColor.whiteColor.CGColor;
    [parent addSublayer:layer];
    return layer;
}
static void rideHUDLayout(void){
    CGRect view=display[0].frame;
    CGFloat scale=MIN(1.12,MAX(.78,view.size.height/440));
    rideGauge.transform=CATransform3DMakeScale(scale,scale,1);
    rideGauge.position=CGPointMake(round(CGRectGetMidX(view)),
        round(CGRectGetMinY(view)+20*scale+MIN(23,view.size.height*.028)));
}
static void rideHUDStart(NSWindow *w){
    rideInk=[NSColor colorWithSRGBRed:.035 green:.068 blue:.094 alpha:.93];
    rideMint=[NSColor colorWithSRGBRed:.43 green:.94 blue:.79 alpha:1];
    rideGold=[NSColor colorWithSRGBRed:1 green:.81 blue:.36 alpha:1];
    rideCoral=[NSColor colorWithSRGBRed:1 green:.40 blue:.34 alpha:1];
    rideCap=[NSColor colorWithWhite:1 alpha:.13];
    [CATransaction begin];[CATransaction setDisableActions:YES];
    rideGauge=rideHUDPart(w.contentView.layer,CGRectMake(0,0,248,40),12,rideInk);
    rideGauge.zPosition=1;rideGauge.borderWidth=1;rideGauge.borderColor=rideCap.CGColor;
    rideGauge.shadowOpacity=.34;rideGauge.shadowRadius=5;rideGauge.shadowOffset=CGSizeMake(0,-2);
    for(int i=0;i<2;i++){
        rideKey[i]=rideHUDPart(rideGauge,CGRectMake(i?214:7,7,27,26),6,rideCap);
        rideLetter[i]=rideHUDLabel(rideKey[i],CGRectMake(0,4,27,18),15,i?@"X":@"Z");
    }
    rideHint=rideHUDLabel(rideGauge,CGRectMake(43,20,162,14),11,@"BALANCE");
    rideHUDPart(rideGauge,CGRectMake(47,10,154,4),2,[NSColor colorWithWhite:1 alpha:.32]);
    rideHUDPart(rideGauge,CGRectMake(47,10,15,4),2,rideCoral);
    rideHUDPart(rideGauge,CGRectMake(186,10,15,4),2,rideCoral);
    rideHUDPart(rideGauge,CGRectMake(109,10,30,4),2,rideMint);
    rideNeedle=rideHUDPart(rideGauge,CGRectMake(118,6,12,12),6,NSColor.whiteColor);
    rideNeedle.borderColor=rideInk.CGColor;rideNeedle.borderWidth=1.5;
    rideHUDLayout();
    [CATransaction commit];
}
static void rideHUDFrame(void){
    // The dot tracks actual lean. The cue includes roll velocity and leads
    // the angle slightly, so a quick tap can arrest the roll before it grows.
    float tilt=ride_clamp(-riderState.lean/.78f,-1,1);
    int cue=ride_correction(&riderState);
    BOOL fallen=riderState.fallTime>0,finished=riderState.finished;
    dispatch_async(dispatch_get_main_queue(),^{
        [CATransaction begin];[CATransaction setDisableActions:YES];
        rideHUDLayout();
        rideNeedle.position=CGPointMake(124+77*tilt,12);
        rideHint.string=fallen?@"RECOVERING":finished?@"FINISH":
            cue<0?@"←  TAP Z":cue>0?@"TAP X  →":@"BALANCE";
        rideHint.foregroundColor=(fallen?rideCoral:cue?rideGold:NSColor.whiteColor).CGColor;
        for(int i=0;i<2;i++){
            BOOL active=cue==(i?1:-1);
            rideKey[i].backgroundColor=(active?rideGold:rideCap).CGColor;
            rideLetter[i].foregroundColor=(active?rideInk:NSColor.whiteColor).CGColor;
        }
        [CATransaction commit];
    });
}
