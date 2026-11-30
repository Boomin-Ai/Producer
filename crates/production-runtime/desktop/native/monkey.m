#import <AppKit/AppKit.h>
#import "monkey_session.h"
#import "studio_browser.h"
#import <WebKit/WebKit.h>
#import <CoreVideo/CoreVideo.h>
#import <ImageIO/ImageIO.h>

extern void nr_monkey_release(const void *);
extern void nr_monkey_state(const void *, int, uint32_t);
extern bool nr_monkey_wants_media(const void *, uint32_t);
extern void nr_monkey_video(const void *, uint32_t, CVPixelBufferRef, size_t, size_t);
extern void nr_monkey_audio(const void *, uint32_t, const uint8_t *, size_t);

static bool trusted(NSString *scheme, NSString *host) {
    return [scheme isEqualToString:@"https"] &&
        ([host isEqualToString:@"www.monkey.app"] || [host isEqualToString:@"monkey.app"]);
}

@interface NRMonkey : NSObject <WKScriptMessageHandler, WKNavigationDelegate>
@property(nonatomic) const void *owner;
@property(nonatomic,strong) NRStudioBrowser *browser;
@property(nonatomic,copy) NSString *script;
@property(nonatomic) BOOL failed;
@property(nonatomic,strong) WKWebView *web;
- (void)showMonkey:(NSURL *)url;
@property(nonatomic) BOOL decoding;
@property(nonatomic,strong) NSTimer *backgroundTimer;
@property(nonatomic) BOOL tickPending;
@end
static NRMonkey *current;
static NRMonkeySession *sessionVault;

bool nr_monkey_remembered(void) {
    return [NSUserDefaults.standardUserDefaults boolForKey:@"MonkeyBackstageRemembered"];
}

static void openHome(NRMonkey *s, NSURL *url) {
    WKWebView *web = s.web;
    if (!sessionVault) {
        NSString *bundleID = NSBundle.mainBundle.bundleIdentifier;
        if (bundleID.length) sessionVault = [[NRMonkeySession alloc]
            initWithStore:s.web.configuration.websiteDataStore.httpCookieStore
            service:[bundleID stringByAppendingString:@".monkey-session"]];
    }
    void (^load)(void) = ^{
        if (current == s && s.web == web && !web.isLoading)
            [web loadRequest:[NSURLRequest requestWithURL:url]];
    };
    if (sessionVault) [sessionVault prepare:load]; else load();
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

@implementation NRMonkey
- (void)dealloc { if (_owner) nr_monkey_release(_owner); }
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    WKSecurityOrigin *origin = message.frameInfo.securityOrigin;
    if (self != current || message.webView != _web || !message.frameInfo.mainFrame ||
        !trusted(origin.protocol, origin.host) || (origin.port && origin.port != 443) || !trusted(_web.URL.scheme,_web.URL.host) ||
        ![message.body isKindOfClass:NSDictionary.class]) return;
    NSDictionary *packet = message.body;
    if (![packet[@"id"] isKindOfClass:NSNumber.class] || ![packet[@"type"] isKindOfClass:NSString.class]) return;
    uint32_t epoch = [packet[@"id"] unsignedIntValue];
    NSString *type = packet[@"type"];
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
- (void)webView:(WKWebView *)web didStartProvisionalNavigation:(WKNavigation *)nav {
    if (web == _web) nr_monkey_state(_owner,1,0);
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if (web == _web && error.code != NSURLErrorCancelled) { _failed = YES; nr_monkey_state(_owner,4,0); }
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)web {
    if (web == _web) { _failed = YES; nr_monkey_state(_owner,4,0); }
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decision {
    NSString *scheme = action.request.URL.scheme.lowercaseString;
    decision(([scheme isEqualToString:@"https"] || [action.request.URL.absoluteString isEqualToString:@"about:blank"])
        ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)showMonkey:(NSURL *)url {
    if (_web) {
        [_browser showTabOrPopup:_web];
        if (_failed) { _failed = NO; openHome(self, url); }
        return;
    }
    nr_monkey_state(_owner,10,0);
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    if (@available(macOS 14.0, *)) config.preferences.inactiveSchedulingPolicy = WKInactiveSchedulingPolicyNone;
    config.websiteDataStore = WKWebsiteDataStore.defaultDataStore;
    config.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeNone;
    [config.userContentController addScriptMessageHandler:self name:@"monkeyStudio"];
    [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:_script
        injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES]];
    _web = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:config];
    _web.navigationDelegate = self;
    _failed = NO;
    [_browser addTab:_web];
    // A hidden WKWebView coalesces JavaScript timers to about one tick per second.
    // Keep the contestant feed on the studio clock while its tab is out of sight.
    __weak NRMonkey *weak = self;
    _backgroundTimer = [NSTimer timerWithTimeInterval:1.0/15.0 repeats:YES block:^(NSTimer *timer) {
        NRMonkey *s = weak;
        WKWebView *web = s.web;
        if (!web.hiddenOrHasHiddenAncestor || s.tickPending || !trusted(web.URL.scheme, web.URL.host)) return;
        s.tickPending = YES;
        [web evaluateJavaScript:@"window.producerMonkeyTick?.()" completionHandler:^(id result, NSError *error) {
            if (s.web == web) s.tickPending = NO;
        }];
    }];
    [NSRunLoop.mainRunLoop addTimer:_backgroundTimer forMode:NSRunLoopCommonModes];
    openHome(self, url);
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
            s.script = [NSString stringWithUTF8String:source];
            s.browser = [[NRStudioBrowser alloc] initWithWindow:window];
            [s.browser setShortcutTitle:@"Open Monkey" url:[NSURL URLWithString:@"https://www.monkey.app/home"]];
            __weak NRMonkey *weak = s;
            s.browser.tabClosed = ^(WKWebView *web) {
                NRMonkey *session = weak;
                if (web != session.web) return;
                [web.configuration.userContentController removeScriptMessageHandlerForName:@"monkeyStudio"];
                [session.backgroundTimer invalidate];
                session.backgroundTimer = nil;
                session.tickPending = NO;
                session.web = nil;
                nr_monkey_state(session.owner,0,0);
            };
            s.browser.openIntegration = ^BOOL(NSURL *url) {
                if (!trusted(url.scheme, url.host) || (url.port && url.port.intValue != 443)) return NO;
                NRMonkey *session = weak;
                if (session.web && ![url.path isEqual:@"/home"] && url.path.length > 1) {
                    [session.browser showTab:session.web];
                    [session.web loadRequest:[NSURLRequest requestWithURL:url]];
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
        if (!trusted(s.web.URL.scheme,s.web.URL.host)) {
            nr_monkey_state(owner,1,0);
            return;
        }
        NSString *command = action == 1 ? @"take" : action == 2 ? @"off" : action == 3 ? @"next" : action == 4 ? @"start" : @"quit";
        [s.web callAsyncJavaScript:@"return window.producerMonkeyControl?.(command, epoch) === true"
            arguments:@{@"command":command, @"epoch":@(epoch)} inFrame:nil inContentWorld:WKContentWorld.pageWorld
            completionHandler:^(id result, NSError *error) {
                if (current == s && (error || ![result isEqual:@YES]))
                    nr_monkey_state(owner, action >= 4 ? 9 : action == 3 ? 3 : 5, epoch);
            }];
    });
}
void nr_monkey_close(const void *owner) {
    dispatch_async(dispatch_get_main_queue(), ^{ if (current.owner == owner) [current.browser closeTab:current.web]; });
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
