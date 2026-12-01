#import "chromium_tab.h"
#import "chromium_camera.h"
#import <math.h>

static BOOL fail(NSError **error, NSString *description) {
    if (error) *error = [NSError errorWithDomain:@"ProducerChromium" code:1
        userInfo:@{NSLocalizedDescriptionKey:description}];
    return NO;
}

#ifdef PRODUCER_CEF
#import <AVFoundation/AVFoundation.h>
#include <crt_externs.h>
#include <dlfcn.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <stdatomic.h>
#include "include/capi/cef_app_capi.h"
#include "include/capi/cef_client_capi.h"
#include "include/cef_application_mac.h"
#include "include/cef_version.h"

static __typeof__(&cef_initialize) initializeCEF;
static __typeof__(&cef_do_message_loop_work) pumpCEF;
static __typeof__(&cef_shutdown) shutdownCEF;
static __typeof__(&cef_browser_host_create_browser) createBrowser;
static __typeof__(&cef_string_userfree_utf16_free) freeString;
static __typeof__(&cef_request_context_get_global_context) globalContext;
static __typeof__(&cef_value_create) createValue;
static NSTimer *pumpTimer;
static NSHashTable<NRChromiumTab *> *liveTabs;

static NSString *text(const cef_string_t *s) {
    return s && s->str ? [NSString stringWithCharacters:(const unichar *)s->str length:s->length] : @"";
}
static void destroyText(char16_t *data) { free(data); }
static cef_string_t cefText(NSString *value) {
    NSUInteger length = value.length;
    char16_t *data = calloc(length + 1, sizeof(*data));
    [value getCharacters:(unichar *)data range:NSMakeRange(0, length)];
    return (cef_string_t){.str=data, .length=length, .dtor=destroyText};
}
// Match CEF's native macOS host contract before Rune creates NSApp. Winit's
// event hook wraps this subclass's sendEvent: and preserves normal dispatch.
@interface NRChromiumApplication : NSApplication <CefAppProtocol>
@property(nonatomic,getter=isHandlingSendEvent) BOOL handlingSendEvent;
@end
@implementation NRChromiumApplication
- (void)sendEvent:(NSEvent *)event {
    BOOL previous = self.isHandlingSendEvent;
    self.handlingSendEvent = YES;
    @try {
        NSWindow *window = event.window;
        if (event.type == NSEventTypeLeftMouseDown && window && (!self.active || !window.keyWindow) &&
            !(event.modifierFlags & NSEventModifierFlagCommand)) {
            // Chromium 127 treats the first down on an inactive window as an
            // activation click. Activate on a real click in the embedded page
            // before AppKit dispatches this same event to its actual target.
            NSView *content = window.contentView;
            NSPoint point = [content.superview convertPoint:event.locationInWindow fromView:nil];
            for (NSView *hit = [content hitTest:point]; hit; hit = hit.superview) {
                if ([hit isKindOfClass:NRChromiumTab.class]) {
                    [self activateIgnoringOtherApps:YES];
                    [window makeKeyAndOrderFront:nil];
                    break;
                }
            }
        }
        [super sendEvent:event];
    }
    @finally { self.handlingSendEvent = previous; }
}
@end
static BOOL startEngine(NSError **error);
void nr_chromium_prepare_application(void) {
    if (![NSBundle.mainBundle.bundleIdentifier isEqual:@"ai.boomin.producer.chromium-dev"]) return;
    [NRChromiumApplication sharedApplication];
    // CEF installs CFRunLoop entry and exit observers. Initialize on the main
    // thread before Rune starts its first AppKit run loop so they see it enter.
    NSError *error = nil;
    if (!startEngine(&error)) NSLog(@"Chromium initialization failed: %@", error.localizedDescription);
}

static BOOL startEngine(NSError **error) {
    static NSString *startupFailure;
    if (pumpTimer) return YES;
    if (startupFailure) return fail(error, startupFailure);
    NSBundle *bundle = NSBundle.mainBundle;
    NSString *framework = [bundle.privateFrameworksPath stringByAppendingPathComponent:@"Chromium Embedded Framework.framework"];
    NSString *binary = [framework stringByAppendingPathComponent:@"Chromium Embedded Framework"];
    NSString *helper = [bundle.privateFrameworksPath stringByAppendingPathComponent:@"Producer Browser Helper.app/Contents/MacOS/Producer Browser Helper"];
    if (![NSFileManager.defaultManager isExecutableFileAtPath:helper])
        return fail(error, @"The Chromium browser helper is missing from this build.");
    void *lib = dlopen(binary.fileSystemRepresentation, RTLD_LAZY | RTLD_LOCAL | RTLD_FIRST);
    if (!lib) return fail(error, @"The bundled Chromium framework could not be loaded.");
    globalContext = dlsym(lib, "cef_request_context_get_global_context");
    createValue = dlsym(lib, "cef_value_create");
    initializeCEF = dlsym(lib, "cef_initialize");
    pumpCEF = dlsym(lib, "cef_do_message_loop_work");
    shutdownCEF = dlsym(lib, "cef_shutdown");
    createBrowser = dlsym(lib, "cef_browser_host_create_browser");
    freeString = dlsym(lib, "cef_string_userfree_utf16_free");
    __typeof__(&cef_version_info) version = dlsym(lib, "cef_version_info");
    if (!globalContext || !createValue || !initializeCEF || !pumpCEF || !shutdownCEF || !createBrowser || !freeString ||
        !version || version(0) != CEF_VERSION_MAJOR || version(1) != CEF_VERSION_MINOR ||
        version(2) != CEF_VERSION_PATCH || version(3) != CEF_COMMIT_NUMBER)
        return fail(error, @"The bundled Chromium framework does not match this build.");
    if (![NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return fail(error, @"Could not attach Chromium to the studio event loop.");
    NSString *support = [NSFileManager.defaultManager URLsForDirectory:NSApplicationSupportDirectory
        inDomains:NSUserDomainMask].firstObject.path;
    NSString *workspace = NSProcessInfo.processInfo.environment[@"PRODUCER_NATIVE_ROOM_HOME"];
    NSString *profileBase = workspace.isAbsolutePath ? workspace :
        [support stringByAppendingPathComponent:bundle.bundleIdentifier ?: @"dev.producer"];
    NSString *root = [profileBase stringByAppendingPathComponent:@"Chromium"];
    if (![NSFileManager.defaultManager createDirectoryAtPath:root withIntermediateDirectories:YES
        attributes:nil error:error]) return NO;
    char resolved[PATH_MAX];
    if (!realpath(root.fileSystemRepresentation, resolved))
        return fail(error, @"Could not resolve the Chromium profile directory.");
    root = [NSFileManager.defaultManager stringWithFileSystemRepresentation:resolved length:strlen(resolved)];
    cef_settings_t settings = {.size=sizeof(settings), .persist_session_cookies=1, .chrome_runtime=1};
    settings.browser_subprocess_path = cefText(helper);
    settings.framework_dir_path = cefText(framework);
    settings.main_bundle_path = cefText(bundle.bundlePath);
    settings.root_cache_path = cefText(root);
    settings.cache_path = cefText([root stringByAppendingPathComponent:@"Default"]);
    // Only the studio controls Chromium switches. Never inherit third-party flags
    // or interpret a Producer file/room argument as a Chromium command.
#if defined(NR_CEF_SITE_PERMISSION_FIXTURE)
    // Synthetic test executables are re-signed after replacing the main
    // binary. Keep them out of the production identity's macOS login keychain.
    static char *argv[] = {NULL, "--use-fake-device-for-media-stream=device-count=2",
        "--use-mock-keychain", NULL};
#elif defined(NR_CEF_CAMERA_FIXTURE)
    static char *argv[] = {NULL, "--use-fake-device-for-media-stream=device-count=2",
        "--use-fake-ui-for-media-stream", "--use-mock-keychain", NULL};
#else
    static char *argv[2];
#endif
    argv[0] = (*_NSGetArgv())[0];
    cef_main_args_t args = {.argc=sizeof(argv)/sizeof(argv[0]) - 1, .argv=argv};
    int ok = initializeCEF(&args, &settings, NULL, NULL);
    free(settings.browser_subprocess_path.str);
    free(settings.framework_dir_path.str);
    free(settings.main_bundle_path.str);
    free(settings.root_cache_path.str);
    free(settings.cache_path.str);
    if (!ok) {
        startupFailure = @"Chromium could not start. Check whether another copy is using the studio browser profile.";
        return fail(error, startupFailure);
    }
    liveTabs = [NSHashTable weakObjectsHashTable];
    pumpTimer = [NSTimer timerWithTimeInterval:1.0/60 repeats:YES block:^(NSTimer *timer) { pumpCEF(); }];
    [NSRunLoop.mainRunLoop addTimer:pumpTimer forMode:NSRunLoopCommonModes];
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification
        object:NSApp queue:nil usingBlock:^(NSNotification *note) {
        [pumpTimer invalidate];
        for (NRChromiumTab *tab in liveTabs.allObjects) [tab close];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:3];
        while (liveTabs.count && deadline.timeIntervalSinceNow > 0) {
            pumpCEF();
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.005]];
        }
        if (!liveTabs.count) shutdownCEF();
    }];
    return YES;
}

@class NRChromiumTab;
@interface NRBrowserMediaConsent : NSObject
- (instancetype)initWithTab:(NRChromiumTab *)tab origin:(NSString *)origin;
@property(nonatomic,readonly,copy) NSString *origin;
@property(nonatomic,readonly) NSString *message;
- (void)answer:(BOOL)allow;
- (void)enqueue:(uint32_t)mask callback:(cef_media_access_callback_t *)callback;
- (void)cancelPending;
@end

@interface NRChromiumTab ()
@property(nonatomic,readwrite) NSURL *URL;
@property(nonatomic,readwrite,copy) NSString *title;
@property(nonatomic,readwrite) BOOL canGoBack;
@property(nonatomic,readwrite) BOOL diagnosticsOnly;
@property(nonatomic) BOOL closed;
@property(nonatomic) BOOL creationStarted;
@property(nonatomic) BOOL pendingFocus;
@property(nonatomic) cef_browser_t *browser;
@property(nonatomic) NSURL *pendingURL;
@property(nonatomic) NRBrowserMediaConsent *consent;

@end

// CEF retains each returned interface independently. Each object owns the tab
// until its final callback, including asynchronous creation and destruction.
typedef struct {
    union {
        cef_client_t client;
        cef_display_handler_t display;
        cef_life_span_handler_t life;
        cef_load_handler_t load;
        cef_permission_handler_t permission;
        cef_request_handler_t request;
    } api;
    atomic_int refs;
    void *tab;
} Handler;

static void retainHandler(cef_base_ref_counted_t *base) {
    atomic_fetch_add(&((Handler *)base)->refs, 1);
}
static int releaseHandler(cef_base_ref_counted_t *base) {
    Handler *handler = (Handler *)base;
    if (atomic_fetch_sub(&handler->refs, 1) != 1) return 0;
    // Chromium may release a handler on its IO thread. AppKit owns final view
    // teardown on the main thread even after a tab leaves the studio hierarchy.
    CFTypeRef tab = handler->tab;
    if (NSThread.isMainThread) CFRelease(tab);
    else dispatch_async(dispatch_get_main_queue(), ^{ CFRelease(tab); });
    free(handler);
    return 1;
}
static int hasOne(cef_base_ref_counted_t *base) { return atomic_load(&((Handler *)base)->refs) == 1; }
static int hasAny(cef_base_ref_counted_t *base) { return atomic_load(&((Handler *)base)->refs) > 0; }
static NRChromiumTab *owner(void *iface) { return (__bridge NRChromiumTab *)((Handler *)iface)->tab; }
static Handler *handlerFor(NRChromiumTab *tab, size_t size) {
    Handler *handler = calloc(1, sizeof(*handler));
    atomic_init(&handler->refs, 1);
    handler->tab = (__bridge_retained void *)tab;
    handler->api.client.base = (cef_base_ref_counted_t){.size=size, .add_ref=retainHandler,
        .release=releaseHandler, .has_one_ref=hasOne, .has_at_least_one_ref=hasAny};
    return handler;
}
static void drop(void *ptr);
static NSString *secureOrigin(NSURL *url);
static void changed(NRChromiumTab *tab) { if (!tab.closed && tab.stateChanged) tab.stateChanged(); }
static void addressChanged(cef_display_handler_t *self, cef_browser_t *browser,
                           cef_frame_t *frame, const cef_string_t *url) {
    if (!frame->is_main(frame)) { drop(frame); drop(browser); return; }
    NRChromiumTab *tab = owner(self);
    tab.URL = [NSURL URLWithString:text(url)];
    if (tab.consent && ![tab.consent.origin isEqual:secureOrigin(tab.URL)]) {
        NRBrowserMediaConsent *old = tab.consent;
        tab.consent = nil;
        [old cancelPending];
    }
    drop(frame); drop(browser);
    changed(tab);
    if (tab.pendingFocus && !tab.isHiddenOrHasHiddenAncestor) [tab focusContents];
}
static void titleChanged(cef_display_handler_t *self, cef_browser_t *browser, const cef_string_t *title) {
    NRChromiumTab *tab = owner(self);
    tab.title = text(title);
    drop(browser);
    changed(tab);
}
static cef_display_handler_t *displayFor(cef_client_t *client) {
    cef_display_handler_t *handler = &handlerFor(owner(client), sizeof(*handler))->api.display;
    handler->on_address_change = addressChanged;
    handler->on_title_change = titleChanged;
    return handler;
}
static void loading(cef_load_handler_t *self, cef_browser_t *browser, int busy, int back, int forward) {
    NRChromiumTab *tab = owner(self);
    tab.canGoBack = back;
    drop(browser);
    changed(tab);
}
static cef_load_handler_t *loadFor(cef_client_t *client) {
    cef_load_handler_t *handler = &handlerFor(owner(client), sizeof(*handler))->api.load;
    handler->on_loading_state_change = loading;
    return handler;
}
static void drop(void *ptr) {
    cef_base_ref_counted_t *base = ptr;
    if (base) base->release(base);
}
// Chromium 127 ranks camera names internally. Its migration code resolves the
// raw AVFoundation uniqueID to Chromium's own device label before ranking. This
// also respects origin-salted deviceId constraints specified by the website.
static NSString *const defaultCameraKey = @"media.default_video_capture_Device";
static NSString *const cameraRankingKey = @"media.video_input.user_preference_ranking";
NSString *nr_chromium_selected_camera(void) {
    cef_request_context_t *ctx = pumpTimer ? globalContext() : NULL;
    if (!ctx) return nil;
    cef_string_t key = cefText(defaultCameraKey);
    cef_value_t *value = ctx->base.get_preference(&ctx->base, &key);
    cef_string_userfree_t raw = value ? value->get_string(value) : NULL;
    NSString *selected = raw ? text(raw) : nil;
    if (raw) freeString(raw);
    free(key.str);
    drop(value);
    drop(ctx);
    return selected.length ? selected : nil;
}
BOOL nr_chromium_set_camera(NSString *deviceID, NSError **error) {
    cef_request_context_t *ctx = pumpTimer ? globalContext() : NULL;
    if (!ctx) return fail(error, @"Open a Chromium tab before choosing a camera.");
    cef_preference_manager_t *prefs = &ctx->base;
    cef_string_t legacy = cefText(defaultCameraKey), ranking = cefText(cameraRankingKey), detail = {0};
    BOOL ok = prefs->can_set_preference(prefs, &legacy) && prefs->can_set_preference(prefs, &ranking);
    cef_value_t *previous = ok ? prefs->get_preference(prefs, &legacy) : NULL;
    cef_value_t *value = NULL;
    if (ok && deviceID.length) {
        value = createValue();
        cef_string_t idText = cefText(deviceID);
        ok = value && value->set_string(value, &idText);
        free(idText.str);
    }
    if (ok) {
        ok = prefs->set_preference(prefs, &legacy, value, &detail);
        value = NULL; // CEF consumed the input reference.
    }
    if (ok && !prefs->set_preference(prefs, &ranking, NULL, &detail)) {
        // Restore the former selection if the new ranking cannot be applied.
        cef_string_t rollback = {0};
        prefs->set_preference(prefs, &legacy, previous, &rollback);
        if (rollback.dtor) rollback.dtor(rollback.str);
        previous = NULL;
        ok = NO;
    }
    NSString *message = text(&detail);
    if (detail.dtor) detail.dtor(detail.str);
    free(legacy.str);
    free(ranking.str);
    drop(previous);
    drop(value);
    drop(ctx);
    return ok || fail(error, message.length ? message : @"Chromium could not save the camera preference.");
}
static BOOL allowedURL(NSURL *url) {
    if ([url.absoluteString isEqual:@"about:blank"]) return YES;
    if (!url.host.length || url.user || url.password) return NO;
    return [url.scheme.lowercaseString isEqual:@"https"] ||
        ([url.scheme.lowercaseString isEqual:@"http"] && [url.host isEqual:@"127.0.0.1"]);
}
static NSString *const diagnosticsURL = @"chrome://webrtc-internals/";
static BOOL allowedTabURL(NRChromiumTab *tab, NSURL *url) {
    return tab.diagnosticsOnly ? [url.absoluteString isEqualToString:diagnosticsURL] : allowedURL(url);
}
static int beforeBrowse(cef_request_handler_t *self, cef_browser_t *browser, cef_frame_t *frame,
                        cef_request_t *request, int gesture, int redirect) {
    BOOL block = NO;
    if (frame->is_main(frame)) {
        cef_string_userfree_t raw = request->get_url(request);
        block = !allowedTabURL(owner(self), [NSURL URLWithString:text(raw)]);
        if (raw) freeString(raw);
    }
    drop(request); drop(frame); drop(browser);
    return block;
}
static cef_request_handler_t *requestFor(cef_client_t *client) {
    cef_request_handler_t *handler = &handlerFor(owner(client), sizeof(*handler))->api.request;
    handler->on_before_browse = beforeBrowse;
    return handler;
}

static NSString *secureOrigin(NSURL *url) {
    if (!allowedURL(url) || !url.host.length) return nil;
    NSNumber *port = url.port;
    if (port.intValue == ([url.scheme.lowercaseString isEqual:@"https"] ? 443 : 80)) port = nil;
    NSURLComponents *origin = [NSURLComponents new];
    origin.scheme = url.scheme.lowercaseString;
    origin.host = url.host.lowercaseString;
    origin.port = port;
    return origin.string;
}
#include "chromium_media_consent.inc"

static int requestMedia(cef_permission_handler_t *self, cef_browser_t *browser, cef_frame_t *frame,
                        const cef_string_t *requesting, uint32_t mask, cef_media_access_callback_t *callback) {
    NRChromiumTab *tab = owner(self);
    NSString *origin = secureOrigin([NSURL URLWithString:text(requesting)]);
    drop(frame); drop(browser);
    BOOL eligible = origin && [origin isEqual:secureOrigin(tab.URL)] && tab.window.visible &&
        !tab.closed && !tab.isHiddenOrHasHiddenAncestor && mask && !(mask & ~(cameraMask | microphoneMask));
#ifdef NR_CEF_SITE_PERMISSION_FIXTURE
    eligible = eligible && [tab.URL.host isEqual:@"127.0.0.1"];
#endif
    if (!eligible) {
        callback->cont(callback, 0);
        drop(callback);
        return 1;
    }
    if (!tab.consent) tab.consent = [[NRBrowserMediaConsent alloc] initWithTab:tab origin:origin];
    [tab.consent enqueue:mask callback:callback];
    return 1;
}
static cef_permission_handler_t *permissionFor(cef_client_t *client) {
    cef_permission_handler_t *handler = &handlerFor(owner(client), sizeof(*handler))->api.permission;
    handler->on_request_media_access_permission = requestMedia;
    return handler;
}
static void closeBrowser(cef_browser_t *browser) {
    cef_browser_host_t *host = browser->get_host(browser);
    host->close_browser(host, 1);
    drop(host);
}
static cef_client_t *clientFor(NRChromiumTab *tab);
static void configureWindow(cef_window_info_t *info, NRChromiumTab *tab) {
    // Use Chromium's profile-backed WebRTC device ranking, with the native
    // child NSView supplied by CEF's Alloy window style.
    info->runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    info->parent_view = (__bridge void *)tab;
    info->bounds = (cef_rect_t){0, 0, MAX(1, (int)tab.bounds.size.width), MAX(1, (int)tab.bounds.size.height)};
}
static int beforePopup(cef_life_span_handler_t *self, cef_browser_t *browser, cef_frame_t *frame,
                       const cef_string_t *target, const cef_string_t *name, cef_window_open_disposition_t disp,
                       int gesture, const cef_popup_features_t *features, cef_window_info_t *info,
                       cef_client_t **client, cef_browser_settings_t *settings, cef_dictionary_value_t **extra,
                       int *noJS) {
    NRChromiumTab *parent = owner(self);
    NSString *url = text(target);
    // Input references on by-reference arguments also arrive with one transfer.
    // CEF compares unchanged pointers on return without consuming them again.
    drop(*client);
    if (extra) drop(*extra);
    drop(browser); drop(frame);
    if (!gesture || parent.closed || parent.diagnosticsOnly || !parent.openPopup ||
        (url.length && !allowedURL([NSURL URLWithString:url]))) return 1;
    NRChromiumTab *popup = [[NRChromiumTab alloc] initWithFrame:parent.bounds];
    // CEF will finish creating this particular tab using the opener relationship.
    popup.creationStarted = YES;
    parent.openPopup(popup);
    if (!popup.window) return 1;
    [liveTabs addObject:popup];
    configureWindow(info, popup);
    *client = clientFor(popup);
    return 0;
}
static void afterCreated(cef_life_span_handler_t *self, cef_browser_t *browser) {
    NRChromiumTab *tab = owner(self);
    tab.browser = browser; // Own the callback's CEF reference until on_before_close.
    if (tab.closed) { closeBrowser(browser); return; }
    cef_browser_host_t *host = browser->get_host(browser);
    NSView *child = (__bridge NSView *)host->get_window_handle(host);
    child.frame = tab.bounds;
    child.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    drop(host);
    if (tab.pendingFocus && !tab.isHiddenOrHasHiddenAncestor) [tab focusContents];
    if (tab.pendingURL) {
        NSURL *url = tab.pendingURL;
        tab.pendingURL = nil;
        [tab loadURL:url];
    }
}
static int doClose(cef_life_span_handler_t *self, cef_browser_t *browser) {
    [owner(self).consent cancelPending];
    // CEF's default action closes the entire studio NSWindow. Destroy only its
    // child view after this callback returns. CefBrowserHostView's deallocation
    // then notifies CEF that it may finish browser destruction.
    cef_browser_host_t *host = browser->get_host(browser);
    NSView *child = (__bridge NSView *)host->get_window_handle(host);
    dispatch_async(dispatch_get_main_queue(), ^{ [child removeFromSuperview]; });
    drop(host);
    drop(browser);
    return 1;
}
static void beforeClose(cef_life_span_handler_t *self, cef_browser_t *browser) {
    NRChromiumTab *tab = owner(self);
    drop(tab.browser);
    tab.browser = NULL;
    drop(browser);
    [liveTabs removeObject:tab];
    if (!tab.closed && tab.pageClosed) tab.pageClosed();
}
static cef_life_span_handler_t *lifeFor(cef_client_t *client) {
    cef_life_span_handler_t *handler = &handlerFor(owner(client), sizeof(*handler))->api.life;
    handler->on_before_popup = beforePopup;
    handler->on_after_created = afterCreated;
    handler->do_close = doClose;
    handler->on_before_close = beforeClose;
    return handler;
}
static cef_client_t *clientFor(NRChromiumTab *tab) {
    cef_client_t *client = &handlerFor(tab, sizeof(*client))->api.client;
    client->get_life_span_handler = lifeFor;
    client->get_display_handler = displayFor;
    client->get_load_handler = loadFor;
    client->get_permission_handler = permissionFor;
    client->get_request_handler = requestFor;
    return client;
}
@implementation NRChromiumTab
- (NSString *)mediaPermissionMessage { return self.consent.message; }
- (void)answerMediaPermission:(BOOL)allow { [self.consent answer:allow]; }
- (void)viewDidHide {
    [super viewDidHide];
    [self.consent cancelPending];
}
+ (instancetype)tabWithError:(NSError **)error {
    if (!NSThread.isMainThread || !startEngine(error)) return nil;
    return [[self alloc] initWithFrame:NSMakeRect(0, 0, 640, 480)];
}
+ (instancetype)webRTCDiagnosticsTabWithError:(NSError **)error {
    if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"ai.boomin.producer.chromium-dev"]) {
        fail(error, @"WebRTC diagnostics are available in the Chromium development build.");
        return nil;
    }
    NRChromiumTab *tab = [self tabWithError:error];
    tab.diagnosticsOnly = YES;
    return tab;
}
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    if (!self.window || _creationStarted || _closed) return;
    _creationStarted = YES;
    [liveTabs addObject:self];
    cef_window_info_t window = {0};
    configureWindow(&window, self);
    cef_browser_settings_t settings = {.size=sizeof(settings)};
    cef_string_t initialURL = cefText(_diagnosticsOnly ? diagnosticsURL : @"about:blank");
    int queued = createBrowser(&window, clientFor(self), &initialURL, &settings, NULL, NULL);
    free(initialURL.str);
    if (!queued) {
        [liveTabs removeObject:self];
        _title = @"Chromium could not create this tab";
        NSTextField *label = [NSTextField wrappingLabelWithString:_title];
        label.frame = self.bounds;
        label.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [self addSubview:label];
        changed(self);
    }
}
- (void)loadURL:(NSURL *)url {
    if (_closed || !allowedTabURL(self, url)) return;
    if (!_browser) { _pendingURL = url; return; }
    cef_frame_t *frame = _browser->get_main_frame(_browser);
    if (!frame) return;
    cef_string_t address = cefText(url.absoluteString);
    frame->load_url(frame, &address);
    free(address.str);
    drop(frame);
}
- (void)focusContents {
    if (_closed) return;
    _pendingFocus = YES;
    if (!_browser || !self.window || self.isHiddenOrHasHiddenAncestor) return;
    _pendingFocus = NO;
    // The focusable renderer is a descendant of CEF's container NSView.
    cef_browser_host_t *host = _browser->get_host(_browser);
    host->set_focus(host, 1);
    drop(host);
}
- (CGFloat)pageZoom {
    if (!_browser || _closed) return 1;
    cef_browser_host_t *host = _browser->get_host(_browser);
    double factor = pow(1.2, host->get_zoom_level(host));
    drop(host);
    return factor;
}
- (void)setPageZoom:(CGFloat)factor {
    if (!_browser || _closed || factor <= 0) return;
    cef_browser_host_t *host = _browser->get_host(_browser);
    host->set_zoom_level(host, log(factor) / log(1.2));
    drop(host);
}
- (void)goBack { if (_browser && !_closed) _browser->go_back(_browser); }
- (void)reload { if (_browser && !_closed) _browser->reload(_browser); }
- (void)close {
    if (_closed) return;
    _closed = YES;
    [_consent cancelPending];
    _consent = nil;
    _pendingURL = nil;
    _stateChanged = nil;
    _openPopup = nil;
    _pageClosed = nil;
    if (_browser) closeBrowser(_browser);
}
@end
#else
NSString *nr_chromium_selected_camera(void) { return nil; }
BOOL nr_chromium_set_camera(NSString *deviceID, NSError **error) { return fail(error, @"Chromium is unavailable in this build."); }
void nr_chromium_prepare_application(void) {}
@implementation NRChromiumTab
+ (instancetype)tabWithError:(NSError **)error {
    fail(error, @"This build does not include the Chromium tab host.");
    return nil;
}
+ (instancetype)webRTCDiagnosticsTabWithError:(NSError **)error { return [self tabWithError:error]; }
- (void)loadURL:(NSURL *)url {}
- (void)answerMediaPermission:(BOOL)allow {}
- (void)focusContents {}
- (CGFloat)pageZoom { return 1; }
- (void)setPageZoom:(CGFloat)factor {}
- (void)goBack {}
- (void)reload {}
- (void)close {}
@end
#endif
