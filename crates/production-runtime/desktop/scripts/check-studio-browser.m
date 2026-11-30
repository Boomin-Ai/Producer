// macOS GUI smoke test. From the desktop crate:
// clang -fobjc-arc -fblocks -I native scripts/check-studio-browser.m native/studio_browser.m \
//   -framework AppKit -framework WebKit -framework QuartzCore -o /tmp/check-studio-browser
#import <AppKit/AppKit.h>
#import <QuartzCore/CAMetalLayer.h>
#import "studio_browser.h"

static BOOL waitFor(BOOL (^condition)(void)) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:8];
    while (!condition() && deadline.timeIntervalSinceNow > 0)
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.03]];
    return condition();
}

// Exercise the real window.open / window.close round trip used by sign-in providers.
int main(void) { @autoreleasepool {
    [NSApplication sharedApplication];
    NSWindow *studio = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,900,650)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    NSView *canvas = studio.contentView;
    canvas.wantsLayer = YES;
    CAMetalLayer *surface = [CAMetalLayer layer];
    surface.frame = canvas.bounds;
    [canvas.layer addSublayer:surface];
    [studio orderBack:nil];
    NRStudioBrowser *browser = [[NRStudioBrowser alloc] initWithWindow:studio];
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    config.preferences.javaScriptCanOpenWindowsAutomatically = YES;
    WKWebView *page = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:config];
    [browser addTab:page];
    [page loadHTMLString:@"<title>Sign in</title>" baseURL:[NSURL URLWithString:@"https://studio.invalid/"]];
    if (!waitFor(^BOOL{ return page.title.length && page.window == studio && page.bounds.size.height > 200; })) return 1;
    NSView *host = canvas.superview;
    NSView *panel = page;
    while (panel.superview && panel.superview != host) panel = panel.superview;
    if (panel == canvas || panel.superview != host) return 8;
    NSPoint middle = [page convertPoint:NSMakePoint(NSMidX(page.bounds), NSMidY(page.bounds)) toView:host.superview];
    if (![[host hitTest:middle] isDescendantOf:panel]) return 9;
    [page evaluateJavaScript:@"window.auth = window.open('about:blank'); void 0" completionHandler:nil];
    if (!waitFor(^BOOL{ return page.hidden; })) return 2;
    __block BOOL hasOpener = NO;
    [page evaluateJavaScript:@"auth.opener === window" completionHandler:^(id result, NSError *error) {
        hasOpener = !error && [result boolValue];
    }];
    if (!waitFor(^BOOL{ return hasOpener; })) return 3;
    [page evaluateJavaScript:@"auth.close()" completionHandler:nil];
    if (!waitFor(^BOOL{ return !page.hidden && page.window == studio; })) return 4;
    [browser collapse];
    if (browser.visible || page.window != studio || [[host hitTest:middle] isDescendantOf:panel]) return 5;
    [browser reveal];
    if (!browser.visible || ![page.title isEqual:@"Sign in"]) return 6;
    [browser closeTab:page];
    if (page.superview || browser.visible || !studio.visible) return 7;
    [browser invalidate];
    puts("Embedded sign-in, popup return, collapse, reopen and close passed.");
    return 0;
}}
