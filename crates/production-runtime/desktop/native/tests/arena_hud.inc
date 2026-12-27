// Local play controls only. Landscape and portrait Program feeds stay clean.
static CATextLayer *matchTop, *matchBottom, *matchNotice,*matchReticle[2];
static CATextLayer *matchLabel(CALayer *parent,float size,BOOL background){
    CATextLayer *label=[CATextLayer layer];
    NSFont *font=[NSFont monospacedDigitSystemFontOfSize:size weight:NSFontWeightBold];
    label.font=(__bridge CFTypeRef)font;
    label.fontSize=size;
    label.alignmentMode=kCAAlignmentCenter;
    label.foregroundColor=NSColor.whiteColor.CGColor;
    label.contentsScale=2;
    if(background){
        label.backgroundColor=[NSColor colorWithRed:.03 green:.06 blue:.095 alpha:.88].CGColor;
        label.cornerRadius=7;
    }
    label.shadowOpacity=.6;label.shadowRadius=2;label.shadowOffset=CGSizeMake(0,-1);
    [parent addSublayer:label];
    return label;
}
static void matchLayout(void){
    NSRect r=display[0].frame;
    CGFloat w=MIN(398,r.size.width-12),center=NSMidX(r);
    matchTop.frame=CGRectMake(center-w/2,NSMaxY(r)-40,w,24);
    matchBottom.frame=CGRectMake(center-w/2,NSMinY(r)+13,w,22);
    matchNotice.frame=CGRectMake(center-w/2,NSMidY(r)+32,w,27);
    matchBottom.fontSize=MIN(13,w/31);
    matchNotice.fontSize=MIN(17,w/23);
    for(int i=0;i<2;i++)matchReticle[i].frame=CGRectMake(NSMidX(display[i].frame)-12,NSMidY(display[i].frame)-12,24,24);
}
static void matchHUDStart(NSWindow *w){
    CALayer *parent=w.contentView.layer;
    matchTop=matchLabel(parent,15,YES);matchBottom=matchLabel(parent,13,YES);
    matchNotice=matchLabel(parent,17,YES);
    for(int i=0;i<2;i++)matchReticle[i]=matchLabel(parent,18,NO);
    matchLayout();
}
static void matchHUD(void){
    const ArenaSim *s=&matchState;
    int focus=matchSubject(),view=matchView,owner=matchOwner;
    const ArenaPlayer *p=s->player+focus;
    BOOL waiting=atomic_load(&matchWaiting);
    NSString *message=nil;
    BOOL out=owner>=0&&!s->player[owner].alive;
    if(waiting&&s->tick)message=@"Paused    /    Return to play    /    B to watch";
    else if(waiting)message=@"Click to play    /    B to watch    /    First to 2";
    else if(s->phase==ARENA_COUNTDOWN)message=[NSString stringWithFormat:@"Break in  %d",1+(s->phaseTicks-1)/120];
    else if(arena_match_won(s))message=[NSString stringWithFormat:@"%@ wins   %d – %d     /     Next match in %d",
        s->winner?@"Ember":@"Tide",s->score[s->winner],s->score[1-s->winner],(s->phaseTicks+119)/120];
    else if(s->phase==ARENA_RESULT)message=s->winner<0?@"Draw":s->winner?@"Ember takes the point":@"Tide takes the point";
    else if(out)message=[NSString stringWithFormat:@"Out   ·   Watching %@   ·   1–0 to switch",matchNames[focus]];
    else if(s->tick-p->hitTick<70)message=@"Tag confirmed";
    NSString *status=[NSString stringWithFormat:@"TIDE  %d   ·   %d up      %d:%02d      %d up   ·   %d  EMBER",s->score[0],arena_alive(s,0),(s->phaseTicks+119)/7200,(s->phaseTicks+119)/120%60,arena_alive(s,1),s->score[1]];
    NSString *bottom=waiting?@"Move  WASD     Sprint  ⇧     Duck  C     Reload  R     View  Tab":
        view?[NSString stringWithFormat:@"Round %d     /     Tide  %d   –   %d  Ember     /     %@",s->round,s->score[0],s->score[1],view==1?@"Sideline":@"Aerial"]:
        [NSString stringWithFormat:@"%@   ·   %@    /    %@    /    %d tags",p->team?@"Ember":@"Tide",matchNames[focus],
         p->reload?@"Reloading":[NSString stringWithFormat:@"%02d rounds",p->ammo],p->tags];
    NSString *reticle=view||waiting||s->phase==ARENA_RESULT?@"":s->tick-p->hitTick<24?@"×":@"＋";
    dispatch_async(dispatch_get_main_queue(),^{
        [CATransaction begin];[CATransaction setDisableActions:YES];matchLayout();
        matchTop.string=status;matchBottom.string=bottom;matchNotice.string=message;matchNotice.hidden=message==nil;
        if(out&&!waiting&&!arena_match_won(s))matchNotice.position=CGPointMake(NSMidX(display[0].frame),NSMaxY(display[0].frame)-60);
        for(int i=0;i<2;i++)matchReticle[i].string=reticle;
        [CATransaction commit];
    });
}
