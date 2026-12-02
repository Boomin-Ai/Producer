#import <AppKit/AppKit.h>
#import "chromium_tab.h"
#import "chromium_camera.h"
#import "studio_browser.h"
#import <CoreVideo/CoreVideo.h>
#import <ImageIO/ImageIO.h>

extern void nr_monkey_release(const void *);
extern void nr_monkey_state(const void *, int, uint32_t);
extern bool nr_monkey_on_stage(const void *);
extern bool nr_monkey_wants_media(const void *, uint32_t);
extern void nr_monkey_video(const void *, uint32_t, CVPixelBufferRef, size_t, size_t);
extern void nr_monkey_audio(const void *, uint32_t, const uint8_t *, size_t);

static BOOL trusted(NSURL *url) {
    return [url.scheme isEqualToString:@"https"] && (!url.port || url.port.intValue == 443)
        && !url.user && !url.password
        && ([url.host isEqualToString:@"www.monkey.app"] || [url.host isEqualToString:@"monkey.app"]);
}

@interface NRMonkey : NSObject
@property(nonatomic) const void *owner;
@property(nonatomic,strong) NRStudioBrowser *browser;
@property(nonatomic,copy) NSString *script;
@property(nonatomic,strong) NRChromiumTab *tab;
@property(nonatomic) BOOL decoding;
@property(nonatomic,strong) NSTimer *timer;
@property(nonatomic) BOOL pending;
@property(nonatomic) BOOL connected;
@property(nonatomic) BOOL installed;
@property(nonatomic,copy) NSString *cameraName;
@property(nonatomic,copy) NSString *cameraArgument;
- (void)showMonkey:(NSURL *)url;
- (void)poll;
- (void)cameraChanged:(NSNotification *)notification;
@end
static NRMonkey *current;

bool nr_monkey_remembered(void) {
    return [NSUserDefaults.standardUserDefaults boolForKey:@"ChromiumMonkeyOpened"];
}

// Validate the compressed dimensions before allocating a compositor surface.
static CVPixelBufferRef decode(NSData *data, size_t *width, size_t *height) {
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!src) return NULL;
    NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0, NULL));
    size_t w = [info[(id)kCGImagePropertyPixelWidth] unsignedIntegerValue];
    size_t h = [info[(id)kCGImagePropertyPixelHeight] unsignedIntegerValue];
    CGImageRef image = w && h && w <= 960 && h <= 960 ? CGImageSourceCreateImageAtIndex(src, 0, NULL) : NULL;
    CFRelease(src);
    if (!image) return NULL;
    CVPixelBufferRef pixel = NULL;
    NSDictionary *attrs = @{(id)kCVPixelBufferIOSurfacePropertiesKey:@{}, (id)kCVPixelBufferMetalCompatibilityKey:@YES};
    if (CVPixelBufferCreate(NULL,w,h,kCVPixelFormatType_32BGRA,(__bridge CFDictionaryRef)attrs,&pixel) == kCVReturnSuccess) {
        if (CVPixelBufferLockBaseAddress(pixel,0) == kCVReturnSuccess) {
            CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
            CGContextRef cg = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(pixel),w,h,8,
                CVPixelBufferGetBytesPerRow(pixel),space,kCGImageAlphaPremultipliedFirst|kCGBitmapByteOrder32Little);
            CGColorSpaceRelease(space);
            if (cg) {
                CGContextDrawImage(cg, CGRectMake(0,0,w,h), image);
                CGContextRelease(cg);
            }
            CVPixelBufferUnlockBaseAddress(pixel,0);
            if (!cg) { CVPixelBufferRelease(pixel); pixel = NULL; }
        } else { CVPixelBufferRelease(pixel); pixel = NULL; }
    }
    CGImageRelease(image);
    *width = w; *height = h;
    return pixel;
}

CVPixelBufferRef nr_browser_decode_frame(const uint8_t *bytes, size_t count, size_t *width, size_t *height) {
    return decode([NSData dataWithBytes:bytes length:count], width, height);
}

@implementation NRMonkey
- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (_owner) nr_monkey_release(_owner);
}
- (void)cameraChanged:(NSNotification *)notification {
    self.cameraName = nr_chromium_selected_camera_name();
    NSData *json = [NSJSONSerialization dataWithJSONObject:@[self.cameraName ?: @""] options:0 error:nil];
    self.cameraArgument = [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
    self.tab.cameraWarning = nil;
}
- (void)receive:(NSDictionary *)packet {
    if (![packet isKindOfClass:NSDictionary.class] || ![packet[@"id"] isKindOfClass:NSNumber.class] ||
        ![packet[@"type"] isKindOfClass:NSString.class]) return;
    uint32_t epoch = [packet[@"id"] unsignedIntValue];
    NSString *type = packet[@"type"];
    if ([type isEqualToString:@"camera"]) {
        NSString *active = packet[@"data"];
        if ([active isKindOfClass:NSString.class] && active.length <= 160)
            self.tab.cameraWarning = active.length && self.cameraName.length
                ? [NSString stringWithFormat:@"%@ could not start. Monkey is using %@.", self.cameraName, active]
                : nil;
        return;
    }
    if ([type isEqualToString:@"ready"]) { nr_monkey_state(_owner,7,0); return; }
    if ([type isEqualToString:@"searching"]) { nr_monkey_state(_owner,8,0); return; }
    if ([type isEqualToString:@"pending"]) { nr_monkey_state(_owner,1,0); return; }
    if ([type isEqualToString:@"match"]) { nr_monkey_state(_owner,1,epoch); return; }
    if ([type isEqualToString:@"noCamera"]) { nr_monkey_state(_owner,6,epoch); return; }
    if ([type isEqualToString:@"pulse"]) { nr_monkey_state(_owner,2,epoch); return; }
    if ([type isEqualToString:@"skipFailed"]) { nr_monkey_state(_owner,3,epoch); return; }
    if (!nr_monkey_wants_media(_owner,epoch)) return;
    NSString *payload = packet[@"data"];
    if (![payload isKindOfClass:NSString.class]) return;
    if ([type isEqualToString:@"audio"] && payload.length == 5464) {
        NSData *data = [[NSData alloc] initWithBase64EncodedString:payload options:0];
        if (data.length == 4096) nr_monkey_audio(_owner,epoch,data.bytes,data.length);
    } else if ([type isEqualToString:@"video"] && !_decoding && payload.length && payload.length <= 1024*1024) {
        self.decoding = YES;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            size_t w=0,h=0;
            NSData *data = [[NSData alloc] initWithBase64EncodedString:payload options:0];
            CVPixelBufferRef pixel = data ? decode(data,&w,&h) : NULL;
            if (pixel) nr_monkey_video(self.owner,epoch,pixel,w,h);
            dispatch_async(dispatch_get_main_queue(), ^{ self.decoding = NO; });
        });
    }
}
- (void)poll {
    NRChromiumTab *tab = self.tab;
    if (self != current || !tab) return;
    if (!trusted(tab.URL)) {
        // Auth popups have their own tab. Restore browser playback when the
        // Monkey tab itself leaves the call.
        if (self.connected) [tab setGuestOnStage:NO];
        if (self.connected) {
            self.connected = NO;
            self.installed = NO;
            nr_monkey_state(self.owner,1,0);
        }
        return;
    }
    [tab setGuestOnStage:nr_monkey_on_stage(self.owner)];
    if (self.pending) return;
    self.connected = YES;
    self.pending = YES;
    NSString *script = self.installed ? @"" : self.script;
    NSString *expression = [NSString stringWithFormat:
        @"(() => { if (location.protocol !== 'https:' || !['monkey.app','www.monkey.app'].includes(location.hostname)"
         " || (location.port && location.port !== '443')) return null; %@\n"
         "return window.producerMonkeyPoll?.(...%@) ?? null; })()", script ?: @"", self.cameraArgument ?: @"[]"];
    __weak NRMonkey *weak = self;
    [tab evaluateJavaScript:expression completion:^(id value) {
        NRMonkey *session = weak;
        if (session != current || session.tab != tab) return;
        session.pending = NO;
        session.installed = [value isKindOfClass:NSArray.class] && [value count] <= 17 && trusted(tab.URL);
        if (!session.installed) return;
        for (NSDictionary *packet in value) [session receive:packet];
    }];
}
- (void)showMonkey:(NSURL *)url {
    if (self.tab) {
        [self.browser showTabOrPopup:self.tab];
        if (!trusted(self.tab.URL)) [self.tab loadURL:url];
        return;
    }
    nr_monkey_state(self.owner,10,0);
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
    if (!tab) {
        nr_monkey_state(self.owner,4,0);
        [self.browser reveal];
        return;
    }
    [NSUserDefaults.standardUserDefaults setBool:YES forKey:@"ChromiumMonkeyOpened"];
    self.pending = NO;
    self.connected = NO;
    self.installed = NO;
    self.tab = tab;
    [self cameraChanged:nil];
    tab.documentScript = self.script;
    [self.browser addTab:tab];
    [tab loadURL:url];
    __weak NRMonkey *weak = self;
    self.timer = [NSTimer timerWithTimeInterval:1./15. repeats:YES block:^(__unused NSTimer *timer) {
        [weak poll];
    }];
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSRunLoopCommonModes];
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSEventTrackingRunLoopMode];
}
@end

void nr_monkey_open(const void *owner, const char *source, bool monkey) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (owner != current.owner) {
            [current.browser invalidate];
            current = nil;
            // A studio can receive a toolbar action while a controller or another
            // app holds keyboard focus. Always attach to the primary Rune window.
            NSWindow *window = nil;
            for (NSWindow *candidate in NSApp.orderedWindows) {
                if (candidate.isVisible && [candidate.title isEqualToString:@"Producer"] && candidate.contentView.superview) {
                    window = candidate;
                    break;
                }
            }
            if (!window) {
                NSLog(@"Studio browser could not find the Producer window.");
                nr_monkey_release(owner);
                return;
            }
            NRMonkey *s = [NRMonkey new]; current = s; s.owner = owner;
            [NSNotificationCenter.defaultCenter addObserver:s selector:@selector(cameraChanged:)
                name:NRBrowserCameraChanged object:nil];
            s.script = [NSString stringWithUTF8String:source];
            s.browser = [[NRStudioBrowser alloc] initWithWindow:window];
            __weak NRMonkey *weak = s;
            s.browser.tabClosed = ^(NRChromiumTab *tab) {
                NRMonkey *session = weak;
                if (!session || tab != session.tab) return;
                [session.timer invalidate];
                session.timer = nil;
                session.pending = NO;
                session.tab = nil;
                nr_monkey_state(session.owner,0,0);
            };
            s.browser.openIntegration = ^BOOL(NSURL *url) {
                NRMonkey *session = weak;
                if (!session || !trusted(url)) return NO;
                if (session.tab && ![url.path isEqual:@"/home"] && url.path.length > 1) {
                    [session.browser showTab:session.tab];
                    [session.tab loadURL:url];
                } else [session showMonkey:url];
                return YES;
            };
        } else {
            nr_monkey_release(owner);
        }
        if (monkey) [current showMonkey:[NSURL URLWithString:@"https://www.monkey.app/home"]];
        else if (current.browser.visible) [current.browser collapse];
        else [current.browser reveal];
    });
}
void nr_monkey_action(const void *owner, int action, uint32_t epoch) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NRMonkey *s = current;
        if (!s || s.owner != owner) return;
        NRChromiumTab *tab = s.tab;
        if (!trusted(tab.URL)) {
            nr_monkey_state(owner,1,0);
            return;
        }
        NSString *command = action == 1 ? @"take" : action == 2 ? @"off" : action == 3 ? @"next" : action == 4 ? @"start" : @"quit";
        NSString *script = [NSString stringWithFormat:
            @"location.protocol === 'https:' && ['monkey.app','www.monkey.app'].includes(location.hostname)"
             " && (!location.port || location.port === '443') && window.producerMonkeyControl?.('%@', %u) === true",
            command, epoch];
        [tab evaluateJavaScript:script completion:^(id result) {
            if (current == s && s.tab == tab && ![result isEqual:@YES])
                nr_monkey_state(owner, action >= 4 ? 9 : action == 3 ? 3 : 5, epoch);
        }];

    });
}
void nr_monkey_close(const void *owner) {
    dispatch_async(dispatch_get_main_queue(), ^{ if (current.owner == owner) [current.browser closeTab:current.tab]; });
}

void nr_browser_end(const void *owner) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (current.owner == owner) { [current.browser invalidate]; current = nil; }
    });
}
bool nr_browser_visible(const void *owner) {
    return NSThread.isMainThread && current.owner == owner && current.browser.visible;
}

void nr_browser_collapse(void) {
    if (NSThread.isMainThread) [current.browser collapse];
    else dispatch_async(dispatch_get_main_queue(), ^{ [current.browser collapse]; });
}
