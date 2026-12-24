// xcrun clang -Os -fobjc-arc -framework Cocoa Review.m -o Review
// PRODUCER_NATIVE_ROOM_HOME="$base/Live/room" Tools/Review "$exe" "$base" [--test [0..5]]
// --test performs the same private checks, holds Brand Review and selects a zero-based post.
#import <Cocoa/Cocoa.h>
#import <libproc.h>

static NSString *exe,*base,*room;
static NSDictionary *layout;
static NSArray *posts;
static void check(BOOL pass,NSString *msg){ if(!pass) @throw [NSException exceptionWithName:@"Review" reason:msg userInfo:nil]; }
static NSString *canon(NSString *path){return path.stringByStandardizingPath.stringByResolvingSymlinksInPath;}
static NSString *child(NSString *path,NSString *name){return [path stringByAppendingPathComponent:name];}

static NSDictionary *request(NSDictionary *op){
    NSString *pidFile=child(room,@"dev.pid");
    pid_t pid=[[NSString stringWithContentsOfFile:pidFile encoding:NSUTF8StringEncoding error:nil] intValue];
    char path[PROC_PIDPATHINFO_MAXSIZE];
    check(pid>1 && proc_pidpath(pid,path,sizeof path)>0 && [canon(@(path)) isEqual:exe],@"Open the private Sprint room first.");
    NSTask *job=[NSTask new]; NSPipe *out=[NSPipe pipe];
    job.executableURL=[NSURL fileURLWithPath:exe];
    job.standardOutput=out;
    job.arguments=@[@"--request",[[NSString alloc] initWithData:[NSJSONSerialization dataWithJSONObject:op options:0 error:nil] encoding:NSUTF8StringEncoding]];
    check([job launchAndReturnError:nil],@"Producer Dev could not be reached.");
    NSData *data=[out.fileHandleForReading readDataToEndOfFile]; [job waitUntilExit];
    NSDictionary *reply=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    check(job.terminationStatus==0 && [reply[@"ok"] isEqual:@YES],reply[@"error"]?:@"Producer Dev did not accept the request.");
    return reply;
}
static void guard(BOOL held){
    NSDictionary *b=request(@{@"op":@"broadcastStatus"})[@"broadcast"];
    NSDictionary *c=request(@{@"op":@"clipsStatus"})[@"clips"];
    NSDictionary *s=request(@{@"op":@"state"})[@"state"];
    NSString *phase=s[@"producerRtc"][@"phase"];
    check([b[@"active"] isEqual:@NO] && [b[@"show_open"] isEqual:@NO] && [c[@"enabled"] isEqual:@NO] &&
          [s[@"recording"] isEqual:@NO] && ![@[@"starting",@"recording",@"finalizing"] containsObject:s[@"take"][@"phase"]?:@""] &&
          (!phase || [@[@"idle",@"closed",@"ended",@"failed"] containsObject:phase]) &&
          ![s[@"guestAudioReceived"] boolValue] && ![s[@"guestVideoReceived"] boolValue] &&
          ![s[@"editOnOutput"] boolValue] && ![s[@"previewing"] boolValue] &&
          [s[@"project"][@"mountedSet"] isEqual:@"the-mint"],@"Use the private Sprint set with recording and sharing off.");
    if(held)check([s[@"programPlaying"] isEqual:@NO] &&
        [s[@"programSegment"] isEqual:@[@"aic-mint",@"brand-review"]] &&
        [s[@"programLayout"] isEqual:layout],@"Review stopped. Reopen the remote to rejoin.");
}
static void selectPost(NSInteger i,BOOL begin){
    if(begin){
        guard(NO);
        request(@{@"op":@"runSegment",@"show":@"aic-mint",@"segment":@"brand-review",
            @"paused":@YES,@"restart":@YES,@"layout":layout});
    }
    guard(YES);
    request(@{@"op":@"stageLook",@"set":@"the-mint",@"layout":layout,@"look":@[@1,@.6,@(i/6.),@4]});
}
static NSTextField *label(NSView *v,NSRect frame,NSString *text,CGFloat size,CGFloat weight,NSColor *color){
    NSTextField *field=[NSTextField labelWithString:text];
    field.frame=frame; field.font=[NSFont systemFontOfSize:size weight:weight]; field.textColor=color;
    field.lineBreakMode=NSLineBreakByTruncatingTail; [v addSubview:field]; return field;
}
// Render the whole tile directly so AppKit button state changes cannot
// replace a backing layer's contents. Fill and crop without distortion.
@interface PostButton:NSButton
@property NSImage *cover;
@end
@implementation PostButton
-(void)drawRect:(NSRect)dirtyRect {
    NSSize src=self.cover.size;
    if(src.width<=0||src.height<=0)return;
    CGFloat factor=MAX(self.bounds.size.width/src.width,self.bounds.size.height/src.height);
    NSRect into=NSMakeRect((self.bounds.size.width-src.width*factor)*.5,
        (self.bounds.size.height-src.height*factor)*.5,src.width*factor,src.height*factor);
    [self.cover drawInRect:into fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
        fraction:self.highlighted?.7:1 respectFlipped:YES hints:nil];
}
@end
@interface Remote:NSObject <NSApplicationDelegate>
@property NSWindow *window;
@property NSMutableArray *buttons;
@property NSTextField *count,*caption;
@property NSInteger index,desired;
@property BOOL busy;
@end
@implementation Remote
-(void)show:(NSInteger)i {
    _desired=(i+6)%6;
    if(_busy||_desired==_index)return;
    _busy=YES; NSInteger n=_desired; BOOL first=_index<0;
    _count.stringValue=@"Loading…";
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        NSString *failure=nil;
        @try{selectPost(n,first);}@catch(NSException *e){failure=e.reason;}
        dispatch_async(dispatch_get_main_queue(),^{
            self.busy=NO;
            if(failure){
                self.count.stringValue=@"Paused"; self.caption.stringValue=failure;
                self.caption.toolTip=failure;
                if(self.index>=0)self.desired=self.index;
                return;
            }
            self.index=n;
            for(NSButton *tile in self.buttons){
                tile.layer.borderWidth=tile.tag==n?3:0;
                tile.alphaValue=tile.tag==n?1:.67;
            }
            self.count.stringValue=[NSString stringWithFormat:@"%02ld  /  06",(long)n+1];
            self.caption.stringValue=[NSString stringWithFormat:@"#%@    %@",posts[n][@"number"],posts[n][@"caption"]];
            self.caption.toolTip=self.caption.stringValue;
            if(n!=self.desired)[self show:self.desired];
        });
    });
}
-(void)choose:(NSButton *)b { [self show:b.tag]; }
-(void)step:(NSButton *)b { [self show:_desired+b.tag]; }
-(BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {return YES;}
-(void)applicationDidFinishLaunching:(NSNotification *)note{
    _index=-1; _buttons=[NSMutableArray array];
    _window=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,452,197)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskFullSizeContentView backing:NSBackingStoreBuffered defer:NO];
    _window.title=@"Brand Review";_window.titleVisibility=NSWindowTitleHidden;
    _window.titlebarAppearsTransparent=YES; _window.level=NSFloatingWindowLevel;
    _window.releasedWhenClosed=NO; _window.movableByWindowBackground=YES;
    _window.appearance=[NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    _window.backgroundColor=[NSColor colorWithSRGBRed:.067 green:.079 blue:.094 alpha:1];
    NSView *v=_window.contentView;
    NSColor *mint=[NSColor colorWithSRGBRed:.80 green:.98 blue:.34 alpha:1];
    label(v,NSMakeRect(44,164,166,23),@"Brand Review",15,NSFontWeightBold,NSColor.whiteColor);
    _count=label(v,NSMakeRect(280,164,74,22),@"",13,NSFontWeightSemibold,mint);
    _caption=label(v,NSMakeRect(18,10,416,23),@"Connecting to Producer Dev…",13,NSFontWeightMedium,NSColor.secondaryLabelColor);
    for(int i=0;i<6;i++){
        PostButton *b=[[PostButton alloc] initWithFrame:NSMakeRect(16+i*71,42,65,112)];
        b.bordered=NO;b.title=@"";b.wantsLayer=YES;b.layer.cornerRadius=8;
        b.layer.masksToBounds=YES;b.layer.borderColor=mint.CGColor;
        NSString *file=child(child(base,@"Media"),[posts[i][@"image"] lastPathComponent]);
        NSImage *image=[[NSImage alloc] initWithContentsOfFile:file];
        b.cover=image;
        b.toolTip=posts[i][@"caption"]; [b setAccessibilityLabel:b.toolTip];
        b.tag=i;b.target=self;b.action=@selector(choose:); [v addSubview:b];[_buttons addObject:b];
    }
    for(int j=0;j<2;j++){
        NSString *name=j?@"Next post":@"Previous post";
        NSButton *b=[NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:j?@"arrow.right":@"arrow.left" accessibilityDescription:name] target:self action:@selector(step:)];
        b.frame=NSMakeRect(356+40*j,161,36,28);b.tag=j?1:-1;b.toolTip=name;
        b.keyEquivalent=[NSString stringWithFormat:@"%C",(unichar)(j?NSRightArrowFunctionKey:NSLeftArrowFunctionKey)];
        b.keyEquivalentModifierMask=0;[v addSubview:b];
    }
    NSRect screen=NSScreen.mainScreen.visibleFrame;
    [_window setFrameOrigin:NSMakePoint(NSMaxX(screen)-474,NSMinY(screen)+24)];
    [_window makeKeyAndOrderFront:nil];[NSApp activateIgnoringOtherApps:YES];
    [self show:0];
}
@end
int main(int argc,char **argv){@autoreleasepool{
    @try{
        BOOL test=(argc==4||argc==5)&&!strcmp(argv[3],"--test");
        check(argc==3||test,@"Usage: Review /path/to/dev-exe /path/to/AIC-Sprint [--test [0..5]]");
        NSString *dir=canon(NSBundle.mainBundle.executablePath).stringByDeletingLastPathComponent;
        NSString *expected=[dir.lastPathComponent isEqual:@"Tools"]?dir.stringByDeletingLastPathComponent:
            child(dir.stringByDeletingLastPathComponent.stringByDeletingLastPathComponent,@"outputs/AIC-Sprint");
        base=canon(@(argv[2]));exe=canon(@(argv[1]));room=child(base,@"Live/room");
        check([base isAbsolutePath] && [base isEqual:expected] && [base.lastPathComponent isEqual:@"AIC-Sprint"] &&
            [canon(room) isEqual:room] && [NSProcessInfo.processInfo.environment[@"PRODUCER_NATIVE_ROOM_HOME"] isEqual:room] &&
            [exe isEqual:child(base.stringByDeletingLastPathComponent,@"AIC-Glass-Dev/Producer Glass Dev.app/Contents/MacOS/producer")],
            @"Only the private Sprint room is supported.");
        layout=@{@"landscape":@"brand-review-landscape",@"vertical":@"brand-review-vertical"};
        NSData *data=[NSData dataWithContentsOfFile:child(base,@"Media/Board.json")];
        check(data!=nil,@"Missing Board.json"); posts=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil][@"posts"];
        check(posts.count==6,@"Expected six review posts.");
        if(test){NSInteger n=argc==5?[@(argv[4]) integerValue]:0;check(n>=0 && n<6,@"Choose 0–5.");selectPost(n,YES);printf("Post %ld selected\n",(long)n+1);return 0;}
        [NSApplication sharedApplication]; [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        Remote *remote=[Remote new]; NSApp.delegate=remote;[NSApp run];return 0;
    }@catch(NSException *e){fprintf(stderr,"%s\n",e.reason.UTF8String);return 1;}
}}
