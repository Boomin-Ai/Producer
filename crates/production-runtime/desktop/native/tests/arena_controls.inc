// Main-thread input only. Neither the view nor a local script may set a pose.
enum { MatchForward=1,MatchBack=2,MatchLeft=4,MatchRight=8,MatchFire=16,MatchReload=32,
    MatchSprint=64,MatchDuck=128,MatchLookLeft=256,MatchLookRight=512,MatchUp=1024,
    MatchDown=2048,MatchMouse=4096 };
static atomic_bool matchJoin;
static atomic_uint matchHeld,matchPressed;
static atomic_int matchDX,matchDY,matchSeatRequest,matchChangeView;
static int matchButton(unsigned code){
    switch(code){
        case 13:return MatchForward;case 1:return MatchBack;
        case 0:return MatchLeft;case 2:return MatchRight;
        case 49:return MatchFire;case 15:return MatchReload;
        case 8:return MatchDuck;case 123:return MatchLookLeft;
        case 124:return MatchLookRight;case 126:return MatchUp;
        case 125:return MatchDown;
        default:return 0;
    }
}
static ParticipantInput matchLocalIntent(void){
    int request=atomic_exchange(&matchSeatRequest,0);
    if(request){matchOwner=request-2;matchView=matchOwner<0?1:0;}
    if(atomic_exchange(&matchJoin,false)&&matchOwner<0&&!request){
        matchOwner=matchSubject();matchView=0;
    }
    if(atomic_exchange(&matchChangeView,0))matchView=(matchView+1)%3;
    unsigned keys=atomic_load(&matchHeld)|atomic_exchange(&matchPressed,0);
    int dx=atomic_exchange(&matchDX,0),dy=atomic_exchange(&matchDY,0);
    if(matchOwner<0)return (ParticipantInput){0};
    const ArenaPlayer *p=matchState.player+matchOwner;
    float x=(!!(keys&MatchLookRight)-!!(keys&MatchLookLeft))*2.3f/ARENA_HZ;
    float y=(!!(keys&MatchUp)-!!(keys&MatchDown))*1.25f/ARENA_HZ;
    return (ParticipantInput){
        .forward=!!(keys&MatchForward)-!!(keys&MatchBack),.right=!!(keys&MatchRight)-!!(keys&MatchLeft),
        .yaw=remainderf(p->yaw+x+dx*.00045f,2*M_PI),
        .pitch=arena_clamp(p->pitch+y-dy*.00045f,-1.35f,1.35f),
        .crouch=!!(keys&MatchDuck),.sprint=!!(keys&MatchSprint),
        .fire=!!(keys&(MatchFire|MatchMouse)),.reload=!!(keys&MatchReload)};
}
static BOOL matchLocked;
static void matchPointer(BOOL locked){
    if(locked==matchLocked)return;
    if(CGAssociateMouseAndMouseCursorPosition(!locked)!=kCGErrorSuccess&&locked)return;
    matchLocked=locked;
    if(locked)[NSCursor hide];else [NSCursor unhide];
}
static void matchRelease(void){
    matchPointer(NO);
    atomic_store(&matchHeld,0);atomic_store(&matchPressed,0);
    atomic_store(&matchDX,0);atomic_store(&matchDY,0);
    atomic_store(&matchJoin,false);atomic_store(&matchSeatRequest,0);atomic_store(&matchChangeView,0);
    atomic_store(&matchWaiting,true);
}
static void matchStart(void){atomic_store(&matchWaiting,false);}
static void arenaControl(NSWindow *w){
    w.acceptsMouseMovedEvents=YES;
    w.title=@"Switchyard    ·    5 v 5     /     Enter to play    ·    B to watch    ·    Esc to pause";
    matchHUDStart(w);
    matchAudioBegin();
    for(NSNotificationName event in @[NSWindowDidResignKeyNotification,NSWindowWillCloseNotification]){
        [NSNotificationCenter.defaultCenter addObserverForName:event object:w queue:nil usingBlock:^(NSNotification *n){ matchRelease(); }];
    }
    NSEventMask mouse=NSEventMaskLeftMouseDown|NSEventMaskLeftMouseUp|NSEventMaskLeftMouseDragged|NSEventMaskMouseMoved|NSEventMaskRightMouseDragged;
    [NSEvent addLocalMonitorForEventsMatchingMask:mouse|NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskFlagsChanged handler:^NSEvent *(NSEvent *e){
        if(!w.keyWindow||e.window!=w)return e;
        if(e.type==NSEventTypeFlagsChanged){
            if(e.modifierFlags&NSEventModifierFlagShift)atomic_fetch_or(&matchHeld,MatchSprint);
            else atomic_fetch_and(&matchHeld,~MatchSprint);
            return e;
        }
        if(e.type==NSEventTypeLeftMouseUp){
            atomic_fetch_and(&matchHeld,~MatchMouse);
            return matchLocked?nil:e;
        }
        if(e.type==NSEventTypeLeftMouseDown){
            if(!NSPointInRect(e.locationInWindow,w.contentView.bounds))return e;
            if(!matchLocked){
                matchPointer(YES);
                // A click while watching takes a live seat. A number key
                // can still request any other seat explicitly.
                atomic_store(&matchJoin,true);
                matchStart();
                if(matchLocked)return nil;
                w.title=@"Switchyard   ·   Drag or arrows to aim   ·   Space / click to fire   ·   Esc to pause";
            }
            atomic_fetch_or(&matchPressed,MatchMouse);
            atomic_fetch_or(&matchHeld,MatchMouse);
            return nil;
        }
        if(e.type==NSEventTypeMouseMoved||e.type==NSEventTypeLeftMouseDragged||e.type==NSEventTypeRightMouseDragged){
            if(!matchLocked&&e.type==NSEventTypeMouseMoved)return e;
            if(!atomic_load(&matchWaiting)){
                atomic_fetch_add(&matchDX,(int)lrint(8*arena_clamp(e.deltaX,-500,500)));
                atomic_fetch_add(&matchDY,(int)lrint(8*arena_clamp(e.deltaY,-500,500)));
            }
            return nil;
        }
        unsigned bit=matchButton(e.keyCode);
        if(e.type==NSEventTypeKeyUp){
            if(bit)atomic_fetch_and(&matchHeld,~bit);
            return bit?nil:e;
        }
        if(e.modifierFlags&(NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))return e;
        if(e.isARepeat)return nil;
        if(e.keyCode==53){
            if(atomic_load(&matchWaiting))[w performClose:nil];else matchRelease();
            return nil;
        }
        if(e.keyCode==36){atomic_store(&matchJoin,true);matchStart();return nil;}
        if(e.keyCode==46){matchAudioToggle();return nil;}
        if(e.keyCode==48){atomic_store(&matchChangeView,1);return nil;}
        if(e.keyCode==11){atomic_store(&matchSeatRequest,1);matchPointer(NO);matchStart();return nil;}
        NSString *key=e.charactersIgnoringModifiers;
        if(key.length==1&&[key characterAtIndex:0]>='0'&&[key characterAtIndex:0]<='9'){
            atomic_store(&matchSeatRequest,2+([key characterAtIndex:0]-'0'+9)%10);
            matchStart();return nil;
        }
        if(!bit)return e;
        atomic_fetch_or(&matchHeld,bit);atomic_fetch_or(&matchPressed,bit);
        matchStart();return nil;
    }];
}
