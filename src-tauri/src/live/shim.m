// Producer Live — AppKit/AVFoundation shim (M-L6).
// The only Objective-C in the host: creating and managing the NSView that
// hosts obs_display (A6), TCC status/requests, and default-device lookup.
// Every AppKit call is marshalled onto the main thread here, so the Rust
// engine thread can call these functions directly (§5.1).

#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <WebKit/WebKit.h>
#import "../../../shared/macos/main_thread.h"

// Convert a top-left-origin CSS-point rect (webview coordinates) into an
// AppKit bottom-left frame within the window's content view.
static NSView *find_webview(NSView *v);
static NSRect frame_from_css(NSView *content, double x, double y, double w, double h) {
    // DOM rectangles belong to the webview viewport, not the window content
    // view. Titlebar insets and Wry containers can give those different origins.
    // Convert through the real view hierarchy rather than assuming they align.
    NSView *web = find_webview(content);
    if (web) {
        NSRect bounds = web.bounds;
        // viewport-fit=cover makes the DOM origin the webview bounds origin.
        // AppKit conversion handles offsets introduced by the view hierarchy.
        NSRect local = NSMakeRect(NSMinX(bounds) + x,
            web.isFlipped ? NSMinY(bounds) + y : NSMaxY(bounds) - y - h, w, h);
        return [content convertRect:local fromView:web];
    }
    NSRect bounds = content.bounds;
    return NSMakeRect(NSMinX(bounds) + x,
        content.isFlipped ? NSMinY(bounds) + y : NSMaxY(bounds) - y - h, w, h);
}

static NSView *find_webview(NSView *v) {
    // wry wraps WKWebView in its own subclass, so match the class TREE.
    if ([v isKindOfClass:[WKWebView class]]) return v;
    for (NSView *sub in v.subviews) {
        NSView *hit = find_webview(sub);
        if (hit) return hit;
    }
    return nil;
}

// The preview lives UNDER the webview so HTML (menus, dialogs, banners) can
// float over the stage the way it does over anything else. That only works
// if the webview stops painting its own opaque background — then the window
// itself provides the app's base color and the preview shows through the
// transparent hole the room's CSS leaves for it.
static NSVisualEffectView *find_vibrancy(NSView *content) {
    for (NSView *sub in content.subviews) {
        if ([sub isKindOfClass:[NSVisualEffectView class]]) return (NSVisualEffectView *)sub;
    }
    return nil;
}

int producer_preview_prepare_window(void *ns_window) {
    __block int ok = 0;
    run_on_main(^{
        NSWindow *win = (__bridge NSWindow *)ns_window;
        if (!win) return;
        // A ROOM must behave exactly as it always has: preview BELOW the
        // webview, HTML (outlines, popovers) above it. Glass floats the
        // preview over the page, which buries every stage overlay — so
        // entering a room strips the effect view; Home re-applies it.
        NSVisualEffectView *fx = find_vibrancy(win.contentView);
        if (fx) [fx removeFromSuperview];
        win.opaque = YES;
        win.backgroundColor = [NSColor colorWithSRGBRed:1.0 / 255.0
                                                  green:6.0 / 255.0
                                                   blue:16.0 / 255.0
                                                  alpha:1.0];
        WKWebView *wk = (WKWebView *)find_webview(win.contentView);
        if (wk) {
            @try {
                [wk setValue:@NO forKey:@"drawsBackground"];
                ok = 1;
            } @catch (NSException *e) {
                (void)e; // WebKit changed: caller keeps the opaque path
            }
            if (@available(macOS 12.0, *)) {
                wk.underPageBackgroundColor = [NSColor clearColor];
            }
        }
    });
    return ok;
}

// Studio output: the CGWindowID of OUR window, for a ScreenCaptureKit window
// capture of Producer itself. `windowNumber` IS the CGWindowID on macOS.
uint32_t producer_window_id(void *ns_window) {
    __block uint32_t wid = 0;
    run_on_main(^{
        NSWindow *win = (__bridge NSWindow *)ns_window;
        if (win && win.windowNumber > 0) wid = (uint32_t)win.windowNumber;
    });
    return wid;
}

// Map top-left fractions of the WebView to top-left fractions of the
// shadow-free capture window. AppKit accounts for titlebar and Wry insets.
int producer_studio_spotlight_window_rect(void *ns_window, const double *viewport_rect,
                                         double *window_rect) {
    __block int ok = 0;
    run_on_main(^{
        NSWindow *win = (__bridge NSWindow *)ns_window;
        if (!win) return;
        NSView *web = find_webview(win.contentView);
        NSRect frame = win.frame;
        if (!web || NSIsEmptyRect(frame)) return;

        NSRect bounds = web.bounds;
        CGFloat x = viewport_rect[0] * NSWidth(bounds);
        CGFloat y = viewport_rect[1] * NSHeight(bounds);
        CGFloat w = viewport_rect[2] * NSWidth(bounds);
        CGFloat h = viewport_rect[3] * NSHeight(bounds);
        NSRect local = NSMakeRect(NSMinX(bounds) + x,
            web.isFlipped ? NSMinY(bounds) + y : NSMaxY(bounds) - y - h, w, h);
        NSRect screen = [win convertRectToScreen:[web convertRect:local toView:nil]];
        NSRect visible = NSIntersectionRect(screen, frame);
        if (NSIsEmptyRect(visible)) return;

        window_rect[0] = (NSMinX(visible) - NSMinX(frame)) / NSWidth(frame);
        window_rect[1] = (NSMaxY(frame) - NSMaxY(visible)) / NSHeight(frame);
        window_rect[2] = MIN(NSWidth(visible) / NSWidth(frame), 1.0 - window_rect[0]);
        window_rect[3] = MIN(NSHeight(visible) / NSHeight(frame), 1.0 - window_rect[1]);
        ok = 1;
    });
    return ok;
}

// Screen coordinates for the Studio monitor's separate, capture-excluded
// window. Use the same WKWebView bounds as the normal room preview.
int producer_studio_preview_screen_rect(void *ns_window, const double normalized[4],
                                        double screen[4]) {
    __block int ok = 0;
    run_on_main(^{
        NSWindow *window = (__bridge NSWindow *)ns_window;
        NSView *content = window.contentView;
        NSView *web = find_webview(content);
        if (!web) return;
        NSRect bounds = web.bounds;
        if (NSIsEmptyRect(bounds)) return;
        NSRect frame = frame_from_css(content,
            normalized[0] * NSWidth(bounds), normalized[1] * NSHeight(bounds),
            normalized[2] * NSWidth(bounds), normalized[3] * NSHeight(bounds));
        NSRect visible = NSIntersectionRect(window.frame,
            [window convertRectToScreen:[content convertRect:frame toView:nil]]);
        if (NSIsEmptyRect(visible)) return;
        screen[0] = NSMinX(visible);
        screen[1] = NSMinY(visible);
        screen[2] = NSWidth(visible);
        screen[3] = NSHeight(visible);
        ok = 1;
    });
    return ok;
}

// Returns a retained NSView* (as void*) added BELOW the webview; writes the
// backing pixel size (for obs_display) into out_px_w/out_px_h.
void *producer_preview_attach(void *ns_window, double x, double y, double w, double h,
                              int below_webview, double *out_px_w, double *out_px_h) {
    __block NSView *view = nil;
    run_on_main(^{
        NSWindow *win = (__bridge NSWindow *)ns_window;
        NSView *content = win.contentView;
        if (!content) return;
        view = [[NSView alloc] initWithFrame:frame_from_css(content, x, y, w, h)];
        view.wantsLayer = YES;
        view.layer.backgroundColor = CGColorGetConstantColor(kCGColorBlack);
        view.layer.masksToBounds = YES;
        [content addSubview:view
                 positioned:(below_webview ? NSWindowBelow : NSWindowAbove)
                 relativeTo:nil];
        double scale = win.backingScaleFactor > 0 ? win.backingScaleFactor : 1.0;
        *out_px_w = w * scale;
        *out_px_h = h * scale;
    });
    return view ? (void *)CFBridgingRetain(view) : NULL;
}

void producer_preview_set_frame(void *view_ptr, double x, double y, double w, double h,
                                double *out_px_w, double *out_px_h) {
    run_on_main(^{
        NSView *view = (__bridge NSView *)view_ptr;
        NSView *content = view.superview;
        if (!content) return;
        view.frame = frame_from_css(content, x, y, w, h);
        double scale = view.window.backingScaleFactor > 0 ? view.window.backingScaleFactor : 1.0;
        *out_px_w = w * scale;
        *out_px_h = h * scale;
    });
}

// Popovers and menus are HTML, and the preview NSView sits ABOVE the
// webview — so anything the UI floats over the stage would be hidden by it.
// The room hides the preview for as long as a menu is open.
void producer_preview_set_hidden(void *view_ptr, int hidden) {
    run_on_main(^{
        NSView *view = (__bridge NSView *)view_ptr;
        view.hidden = hidden ? YES : NO;
    });
}

void producer_preview_detach(void *view_ptr) {
    run_on_main(^{
        NSView *view = (__bridge NSView *)view_ptr;
        [view removeFromSuperview];
    });
    CFBridgingRelease(view_ptr);
}

// media_type: 0 = camera (video), 1 = microphone (audio).
// Returns AVAuthorizationStatus: 0 notDetermined, 1 restricted, 2 denied,
// 3 authorized. Thread-safe, no main-thread hop needed.
int producer_av_authorization_status(int media_type) {
    AVMediaType t = media_type == 0 ? AVMediaTypeVideo : AVMediaTypeAudio;
    return (int)[AVCaptureDevice authorizationStatusForMediaType:t];
}

// Fires the system permission prompt (async; result lands in TCC).
void producer_av_request_access(int media_type) {
    AVMediaType t = media_type == 0 ? AVMediaTypeVideo : AVMediaTypeAudio;
    [AVCaptureDevice requestAccessForMediaType:t completionHandler:^(BOOL granted){ (void)granted; }];
}

int producer_screen_capture_preflight(void) {
    return CGPreflightScreenCaptureAccess() ? 1 : 0;
}

void producer_screen_capture_request(void) {
    CGRequestScreenCaptureAccess();
}

// Clipboard, natively. WKWebView refuses navigator.clipboard (and sometimes
// execCommand) unless the page holds a fresh user activation; a click that
// awaits an IPC round trip has already spent it. The pasteboard never asks.
int producer_copy_text(const char *utf8) {
    if (!utf8) return 0;
    NSString *s = [NSString stringWithUTF8String:utf8];
    if (!s) return 0;
    __block BOOL ok = NO;
    run_on_main(^{
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        ok = [pb setString:s forType:NSPasteboardTypeString];
    });
    return ok ? 1 : 0;
}

// On-screen window list for the window-capture overlay (M-L7 escape hatch,
// LIVE-REVIEW.md D1). JSON array of {id, owner, title} written into buf.
// Window titles are only populated when Screen Recording is granted.
int producer_list_windows(char *buf, int buflen) {
    CFArrayRef list = CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
    if (!list) return 0;
    NSMutableArray *out = [NSMutableArray array];
    for (NSDictionary *info in (__bridge NSArray *)list) {
        NSNumber *layer = info[(id)kCGWindowLayer];
        NSNumber *wid = info[(id)kCGWindowNumber];
        NSString *owner = info[(id)kCGWindowOwnerName] ?: @"";
        NSString *title = info[(id)kCGWindowName] ?: @"";
        if (layer.intValue != 0 || !wid) continue;
        if (owner.length == 0 && title.length == 0) continue;
        [out addObject:@{@"id": wid, @"owner": owner, @"title": title}];
    }
    CFRelease(list);
    NSData *json = [NSJSONSerialization dataWithJSONObject:out options:0 error:nil];
    if (!json || (int)json.length >= buflen) return 0;
    memcpy(buf, json.bytes, json.length);
    buf[json.length] = 0;
    return 1;
}

// ── First Light onboarding: Screen Recording drag chip ──────────────────────
// macOS never lets an app add ITSELF to Screen & System Audio Recording; the
// user must add it. The smoothest gesture is dragging the app into the list,
// so we float a small always-on-top chip carrying the app bundle's file URL —
// dropping it on the Privacy list registers the app, same as a Finder drag.

@interface ProducerDragChipView : NSView <NSDraggingSource>
@end

@implementation ProducerDragChipView

- (void)mouseDown:(NSEvent *)event {
    (void)event; // drag starts on movement; a bare click does nothing
}

- (void)mouseDragged:(NSEvent *)event {
    NSURL *bundle = [[NSBundle mainBundle] bundleURL];
    NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:bundle];
    NSImage *icon = [[NSWorkspace sharedWorkspace] iconForFile:bundle.path];
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    NSRect frame = NSMakeRect(p.x - 32, p.y - 32, 64, 64);
    [item setDraggingFrame:frame contents:icon];
    [self beginDraggingSessionWithItems:@[ item ] event:event source:self];
}

- (NSDragOperation)draggingSession:(NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    (void)session;
    (void)context;
    return NSDragOperationCopy | NSDragOperationGeneric | NSDragOperationLink;
}

@end

static NSPanel *g_drag_chip = nil;

void producer_drag_chip_show(void) {
    run_on_main(^{
        if (g_drag_chip) {
            [g_drag_chip orderFrontRegardless];
            return;
        }
        const CGFloat W = 380, H = 96;
        NSScreen *screen = [NSScreen mainScreen];
        NSRect sf = screen ? screen.visibleFrame : NSMakeRect(0, 0, 1200, 800);
        NSRect frame = NSMakeRect(NSMidX(sf) - W / 2, sf.origin.y + 96, W, H);
        NSPanel *panel = [[NSPanel alloc]
            initWithContentRect:frame
                      styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                        backing:NSBackingStoreBuffered
                          defer:NO];
        panel.level = NSStatusWindowLevel; // above System Settings
        panel.opaque = NO;
        panel.backgroundColor = [NSColor clearColor];
        panel.hasShadow = YES;
        panel.movableByWindowBackground = NO;
        panel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary;

        NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, W, H)];
        root.wantsLayer = YES;
        root.layer.backgroundColor =
            [[NSColor colorWithCalibratedWhite:0.09 alpha:0.97] CGColor];
        root.layer.cornerRadius = 18;
        panel.contentView = root;

        NSTextField *title = [NSTextField labelWithString:@"Drag Producer into the list to allow Screen Recording"];
        title.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
        title.textColor = [NSColor colorWithCalibratedWhite:0.72 alpha:1.0];
        title.frame = NSMakeRect(16, H - 28, W - 32, 16);
        [root addSubview:title];

        ProducerDragChipView *row =
            [[ProducerDragChipView alloc] initWithFrame:NSMakeRect(12, 12, W - 24, H - 44)];
        row.wantsLayer = YES;
        row.layer.backgroundColor = [[NSColor colorWithCalibratedWhite:0.16 alpha:1.0] CGColor];
        row.layer.cornerRadius = 12;
        [root addSubview:row];

        NSImage *icon = [[NSWorkspace sharedWorkspace] iconForFile:[[NSBundle mainBundle] bundlePath]];
        NSImageView *iv = [NSImageView imageViewWithImage:icon];
        iv.frame = NSMakeRect(10, (row.frame.size.height - 32) / 2, 32, 32);
        [row addSubview:iv];

        NSTextField *name = [NSTextField labelWithString:@"Producer"];
        name.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
        name.textColor = [NSColor whiteColor];
        name.frame = NSMakeRect(52, (row.frame.size.height - 20) / 2, 160, 20);
        [row addSubview:name];

        NSTextField *hint = [NSTextField labelWithString:@"drag me"];
        hint.font = [NSFont systemFontOfSize:12 weight:NSFontWeightRegular];
        hint.textColor = [NSColor colorWithCalibratedRed:0.24 green:0.86 blue:0.65 alpha:1.0];
        hint.alignment = NSTextAlignmentRight;
        hint.frame = NSMakeRect(row.frame.size.width - 110, (row.frame.size.height - 16) / 2, 96, 16);
        [row addSubview:hint];

        g_drag_chip = panel;
        [panel orderFrontRegardless];
    });
}

void producer_drag_chip_hide(void) {
    run_on_main(^{
        if (!g_drag_chip) return;
        [g_drag_chip orderOut:nil];
        g_drag_chip = nil;
    });
}

// Opens System Settings directly on the Screen & System Audio Recording pane.
void producer_open_screen_settings(void) {
    run_on_main(^{
        NSURL *url = [NSURL
            URLWithString:
                @"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"];
        [[NSWorkspace sharedWorkspace] openURL:url];
    });
}

// Camera / microphone privacy panes. Needed because once a user denies a
// capture permission, -requestAccessForMediaType: NEVER prompts again — it
// silently completes with NO. Settings is the only way back, so the UI has
// to send them there rather than offering an Allow button that does nothing.
void producer_open_camera_settings(void) {
    run_on_main(^{
        NSURL *url = [NSURL
            URLWithString:@"x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"];
        [[NSWorkspace sharedWorkspace] openURL:url];
    });
}

void producer_open_mic_settings(void) {
    run_on_main(^{
        NSURL *url = [NSURL
            URLWithString:@"x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"];
        [[NSWorkspace sharedWorkspace] openURL:url];
    });
}

// Default camera uniqueID (mac-avcapture requires an explicit device id, the
// same way SCK required an explicit display UUID). Returns 1 on success.
int producer_default_camera_id(char *buf, int buflen) {
    // Never default to our OWN virtual camera: the stage would capture its own
    // output (an infinite feedback loop) and hold the CMIO device open so the
    // virtual-camera output could no longer start. macOS will happily hand it
    // back as the "default" device once a real camera is denied or absent.
    AVCaptureDevice *device = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
    if (device && ([device.localizedName containsString:@"Producer Virtual Camera"] || [device.localizedName containsString:@"Producer Portrait Camera"])) {
        device = nil;
        AVCaptureDeviceDiscoverySession *s = [AVCaptureDeviceDiscoverySession
            discoverySessionWithDeviceTypes:@[ AVCaptureDeviceTypeBuiltInWideAngleCamera,
                                               AVCaptureDeviceTypeExternal ]
                                  mediaType:AVMediaTypeVideo
                                   position:AVCaptureDevicePositionUnspecified];
        for (AVCaptureDevice *d in s.devices) {
            if (![d.localizedName containsString:@"Producer Virtual Camera"] && ![d.localizedName containsString:@"Producer Portrait Camera"]) {
                device = d;
                break;
            }
        }
    }
    if (!device) return 0;
    const char *uid = device.uniqueID.UTF8String;
    if (!uid || (int)strlen(uid) >= buflen) return 0;
    strncpy(buf, uid, buflen);
    return 1;
}

// ── Cutout: person-mask filter registration ────────────────────────────────
// The filter and its Vision mask provider live in person_mask.m; this is the
// one exported name ffi.rs declares (and the extern-parity gate checks), so
// the Windows shim can carry a pass-through under the same symbol.
void producer_person_mask_register_native(void);

void producer_person_mask_register(void) {
    producer_person_mask_register_native();
}

// Debug acceptance probes use the existing app window; no capture permission.
void *producer_preview_probe_window(void) {
    __block void *result = NULL;
    run_on_main(^{ NSWindow *window = NSApp.mainWindow ?: NSApp.windows.firstObject; result = (__bridge void *)window; });
    return result;
}
