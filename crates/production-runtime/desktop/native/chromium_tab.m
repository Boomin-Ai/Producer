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
#include "include/capi/cef_devtools_message_observer_capi.h"
#include "include/capi/cef_registration_capi.h"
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
static BOOL guestMonitorEnabled = YES;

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
    @try { [super sendEvent:event]; }
    @finally { self.handlingSendEvent = previous; }
}
@end
static BOOL startEngine(NSError **error);
void nr_chromium_prepare_application(void) {
    if (![NSBundle.mainBundle.bundlePath.pathExtension isEqualToString:@"app"]) return;
    NSString *helper = [NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:
        @"Producer Browser Helper.app/Contents/MacOS/Producer Browser Helper"];
    if (![NSFileManager.defaultManager isExecutableFileAtPath:helper]) return;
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
    #define NR_BROWSER_MEDIA_SWITCHES "--disable-background-timer-throttling", "--disable-renderer-backgrounding"
#if defined(NR_CEF_SITE_PERMISSION_FIXTURE)
    // Synthetic test executables are re-signed after replacing the main
    // binary. Keep them out of the production identity's macOS login keychain.
    static char *argv[] = {NULL, "--use-fake-device-for-media-stream=device-count=2",
        "--use-mock-keychain", NR_BROWSER_MEDIA_SWITCHES, NULL};
#elif defined(NR_CEF_CAMERA_FIXTURE)
    static char *argv[] = {NULL, "--use-fake-device-for-media-stream=device-count=2",
        "--use-fake-ui-for-media-stream", "--use-mock-keychain", NR_BROWSER_MEDIA_SWITCHES, NULL};
#else
    static char *argv[] = {NULL, NR_BROWSER_MEDIA_SWITCHES, NULL};
#endif
    #undef NR_BROWSER_MEDIA_SWITCHES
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
    pumpTimer = [NSTimer timerWithTimeInterval:1.0/60 repeats:YES block:^(__unused NSTimer *timer) { pumpCEF(); }];
    [NSRunLoop.mainRunLoop addTimer:pumpTimer forMode:NSRunLoopCommonModes];
    [NSRunLoop.mainRunLoop addTimer:pumpTimer forMode:NSEventTrackingRunLoopMode];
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
@property(nonatomic) BOOL guestOnStage;
@property(nonatomic) BOOL stageAudioMuted;
- (void)refreshGuestMonitor;
@property(nonatomic) cef_browser_t *browser;
@property(nonatomic) NSURL *pendingURL;
@property(nonatomic) NRBrowserMediaConsent *consent;
@property(nonatomic) cef_registration_t *scriptObserver;
@property(nonatomic,strong) NSMutableDictionary<NSNumber *, void (^)(id)> *scriptReplies;
@property(nonatomic,copy) NSString *installedDocumentScript;
@property(nonatomic) CGFloat requestedZoom;
#ifdef NR_CEF_DISCORD_BRIDGE
@property(nonatomic) int discordTabID;
@property(nonatomic) int discordRequest;
@property(nonatomic) NSTimeInterval discordSentAt;
@property(nonatomic) BOOL discordBootstrapped;
@property(nonatomic) BOOL discordStaged;
@property(nonatomic, strong) NSTimer *discordTimer;
#endif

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
        cef_dev_tools_message_observer_t scriptObserver;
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
#ifdef NR_CEF_DISCORD_BRIDGE
static BOOL handleDiscordResult(NRChromiumTab *tab, int id, int success, const void *result, size_t length);
#endif

// CEF delivers these messages within the embedded browser process. Producer
// does not open an external debugging endpoint.
static int browserMethod(NRChromiumTab *tab, NSString *method, NSDictionary *parameters) {
    static int nextID = 0;
    int messageID = ++nextID;
    NSData *wire = [NSJSONSerialization dataWithJSONObject:@{@"id":@(messageID), @"method":method,
        @"params":parameters} options:0 error:nil];
    if (!wire || !tab.browser) return 0;
    cef_browser_host_t *host = tab.browser->get_host(tab.browser);
    BOOL accepted = host->send_dev_tools_message(host, wire.bytes, wire.length);
    drop(host);
    return accepted ? messageID : 0;
}

static void finishScriptReplies(NRChromiumTab *tab) {
    NSArray *replies = tab.scriptReplies.allValues;
    [tab.scriptReplies removeAllObjects];
    for (void (^reply)(id) in replies) reply(nil);
}

static void scriptResult(cef_dev_tools_message_observer_t *observer, cef_browser_t *browser,
                         int messageID, int success, const void *bytes, size_t length) {
    NRChromiumTab *tab = owner(observer);
    drop(browser);
#ifdef NR_CEF_DISCORD_BRIDGE
    if (handleDiscordResult(tab, messageID, success, bytes, length)) return;
#endif
    void (^reply)(id) = tab.scriptReplies[@(messageID)];
    if (!reply) return;
    [tab.scriptReplies removeObjectForKey:@(messageID)];
    id value = nil;
    if (success && bytes && length && length <= 1500000 && !tab.closed) {
        NSData *json = [NSData dataWithBytes:bytes length:length];
        NSDictionary *response = [NSJSONSerialization JSONObjectWithData:json options:0 error:nil];
        NSDictionary *result = response[@"result"];
        value = result[@"value"];
        if (response[@"exceptionDetails"] || value == NSNull.null) value = nil;
    }
    reply(value);
}

static void scriptDetached(cef_dev_tools_message_observer_t *observer, cef_browser_t *browser) {
    NRChromiumTab *tab = owner(observer);
    drop(browser);
    finishScriptReplies(tab);
#ifdef NR_CEF_DISCORD_BRIDGE
    tab.discordRequest = 0;
    tab.discordBootstrapped = NO;
#endif
}

static BOOL observeScripts(NRChromiumTab *tab) {
    if (tab.scriptObserver) return YES;
    if (!tab.browser || tab.closed) return NO;
    cef_browser_host_t *host = tab.browser->get_host(tab.browser);
    cef_dev_tools_message_observer_t *observer = &handlerFor(tab, sizeof(*observer))->api.scriptObserver;
    observer->on_dev_tools_method_result = scriptResult;
    observer->on_dev_tools_agent_detached = scriptDetached;
    tab.scriptObserver = host->add_dev_tools_message_observer(host, observer);
    drop(host);
    return tab.scriptObserver != NULL;
}

static void installPageScript(NRChromiumTab *tab) {
    NSString *script = tab.documentScript;
    if (script.length && ![script isEqualToString:tab.installedDocumentScript] && observeScripts(tab) &&
        browserMethod(tab, @"Page.addScriptToEvaluateOnNewDocument", @{@"source":script})) {
        tab.installedDocumentScript = script;
    }
}

#ifdef NR_CEF_DISCORD_BRIDGE
#include "chromium_discord.inc"
#endif
static void addressChanged(cef_display_handler_t *self, cef_browser_t *browser,
                           cef_frame_t *frame, const cef_string_t *url) {
    if (!frame->is_main(frame)) { drop(frame); drop(browser); return; }
    NRChromiumTab *tab = owner(self);
    tab.URL = [NSURL URLWithString:text(url)];
#ifdef NR_CEF_DISCORD_BRIDGE
    syncDiscordChannel(tab);
#endif
    if (tab.consent && ![tab.consent.origin isEqual:secureOrigin(tab.URL)]) {
        NRBrowserMediaConsent *old = tab.consent;
        tab.consent = nil;
        [old cancelPending];
    }
    drop(frame); drop(browser);
    changed(tab);
    if (tab.pendingFocus && tab.isPresented) [tab focusContents];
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
    if (busy) tab.cameraWarning = nil;
    if (!busy && tab.requestedZoom) tab.pageZoom = tab.requestedZoom;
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
        NRChromiumTab *tab = owner(self);
        NSURL *url = [NSURL URLWithString:text(raw)];
        block = !allowedTabURL(tab, url);
#ifdef NR_CEF_DISCORD_BRIDGE
        if (!block && discordOrigin(url)) prepareDiscord(tab);
#endif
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
        !tab.closed && tab.isPresented && !tab.isHiddenOrHasHiddenAncestor &&
        mask && !(mask & ~(cameraMask | microphoneMask));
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
static NRChromiumTab *reviewGridTab;
static void afterCreated(cef_life_span_handler_t *self, cef_browser_t *browser) {
    NRChromiumTab *tab = owner(self);
    tab.browser = browser; // Own the callback's CEF reference until on_before_close.
    if (tab.closed) { closeBrowser(browser); return; }
    installPageScript(tab);
    cef_browser_host_t *host = browser->get_host(browser);
    if (tab == reviewGridTab) host->set_audio_muted(host, 1);
    NSView *child = (__bridge NSView *)host->get_window_handle(host);
    child.frame = tab.bounds;
    child.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    drop(host);
    if (tab.pendingFocus && tab.isPresented) [tab focusContents];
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
#ifdef NR_CEF_DISCORD_BRIDGE
    stopDiscordChannel(tab);
#endif
    finishScriptReplies(tab);
    drop(tab.scriptObserver);
    tab.scriptObserver = NULL;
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
- (void)present:(BOOL)presented keepMedia:(BOOL)keepMedia {
    BOOL lostPresentation = _presented && !presented;
    _presented = presented;
    // A staged call needs a visible Chromium document even when the studio
    // conceals its tab. Change compositing without hiding its native view.
    float opacity = presented ? 1.f : 0.f;
    if (self.layer.opacity != opacity) self.layer.opacity = opacity;
    BOOL hidden = !presented && !keepMedia;
    if (self.hidden != hidden) self.hidden = hidden;
    if (lostPresentation) {
        _pendingFocus = NO;
        [self.consent cancelPending];
    }
}
- (NSView *)hitTest:(NSPoint)point { return _presented ? [super hitTest:point] : nil; }
- (NSArray *)accessibilityChildren { return _presented ? [super accessibilityChildren] : @[]; }
- (NSString *)mediaPermissionMessage { return self.consent.message; }
- (void)setCameraWarning:(NSString *)warning {
    if (_cameraWarning == warning || [_cameraWarning isEqualToString:warning]) return;
    _cameraWarning = [warning copy];
    changed(self);
}
- (void)answerMediaPermission:(BOOL)allow { [self.consent answer:allow]; }
- (BOOL)hasStagedGuests {
#ifdef NR_CEF_DISCORD_BRIDGE
    if (self.discordTabID && nr_discord_tab_on_stage(self.discordTabID)) return YES;
#endif
    return _guestOnStage;
}
- (void)setGuestOnStage:(BOOL)onStage {
    if (_guestOnStage == onStage) return;
    _guestOnStage = onStage;
    [self refreshGuestMonitor];
    changed(self);
}
- (void)refreshGuestMonitor {
    BOOL muted = _guestOnStage && !guestMonitorEnabled;
    if (_stageAudioMuted == muted || !_browser) return;
    // Keep call playback in Chromium so its microphone echo canceller sees
    // the same speaker signal. Producer still mixes the guest tracks itself.
    cef_browser_host_t *host = _browser->get_host(_browser);
    host->set_audio_muted(host, muted);
    drop(host);
    _stageAudioMuted = muted;
}
- (void)setDocumentScript:(NSString *)documentScript {
    _documentScript = [documentScript copy];
    installPageScript(self);
}
- (void)evaluateJavaScript:(NSString *)script completion:(void (^)(id))completion {
    if (!observeScripts(self)) { if (completion) completion(nil); return; }
    int request = browserMethod(self, @"Runtime.evaluate",
        @{@"expression":script, @"returnByValue":@YES, @"silent":@YES});
    if (!completion) return;
    if (!request) { completion(nil); return; }
    self.scriptReplies = self.scriptReplies ?: [NSMutableDictionary dictionary];
    self.scriptReplies[@(request)] = [completion copy];
}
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
#ifdef NR_CEF_DISCORD_BRIDGE
    if (discordOrigin(url)) prepareDiscord(self);
#endif
    cef_frame_t *frame = _browser->get_main_frame(_browser);
    if (!frame) return;
    cef_string_t address = cefText(url.absoluteString);
    frame->load_url(frame, &address);
    free(address.str);
    drop(frame);
}
- (void)focusContents {
    if (_closed || !_presented) return;
    _pendingFocus = YES;
    if (!_browser || !self.window || self.isHiddenOrHasHiddenAncestor) return;
    _pendingFocus = NO;
#ifdef NR_CEF_DISCORD_BRIDGE
    if (discordChannel(self.URL) && self.discordTabID) nr_discord_select_tab(self.discordTabID);
#endif
    // The focusable renderer is a descendant of CEF's container NSView.
    cef_browser_host_t *host = _browser->get_host(_browser);
    host->set_focus(host, 1);
    drop(host);
}
- (CGFloat)pageZoom {
    return self.requestedZoom ?: 1.;
}
- (void)setPageZoom:(CGFloat)factor {
    if (!isfinite(factor) || factor < .5 || factor > 2.) return;
    self.requestedZoom = factor;
    if (!_browser || _closed) return;
    double level = log(factor) / log(1.2);
    cef_browser_host_t *host = _browser->get_host(_browser);
    host->set_zoom_level(host, level);
    BOOL fallback = fabs(host->get_zoom_level(host) - level) > .03 && factor != 1.;
    drop(host);
    // Some CEF child views have no ZoomController. Reflow that document using
    // CSS zoom and restore the page's own inline value when reset.
    NSString *script = [NSString stringWithFormat:@"(() => {"
        "const root = document.documentElement; if (!root) return;"
        "const saved = window.__producerZoom;"
        "if (%@) {"
        "window.__producerZoom = saved || [root.style.getPropertyValue('zoom'), root.style.getPropertyPriority('zoom')];"
        "root.style.setProperty('zoom', '%ld%%', 'important');"
        "} else if (saved) { root.style.setProperty('zoom', ...saved); delete window.__producerZoom; }"
        "})()", fallback ? @"true" : @"false", lround(factor * 100.)];
    cef_frame_t *frame = _browser->get_main_frame(_browser);
    if (frame) {
        cef_string_t code = cefText(script);
        frame->execute_java_script(frame, &code, NULL, 1);
        free(code.str);
        drop(frame);
    }
}
- (void)goBack { if (_browser && !_closed) _browser->go_back(_browser); }
- (void)reload { if (_browser && !_closed) _browser->reload(_browser); }
- (void)close {
    if (_closed) return;
    _closed = YES;
#ifdef NR_CEF_DISCORD_BRIDGE
    stopDiscordChannel(self);
#endif
    [_consent cancelPending];
    _consent = nil;
    _pendingURL = nil;
    _stateChanged = nil;
    _openPopup = nil;
    _pageClosed = nil;
    if (_browser) closeBrowser(_browser);
}
@end
bool nr_chromium_guest_monitor_enabled(void) { return guestMonitorEnabled; }
void nr_chromium_set_guest_monitor(bool enabled) {
    if (guestMonitorEnabled == enabled) return;
    guestMonitorEnabled = enabled;
    for (NRChromiumTab *tab in liveTabs.allObjects) [tab refreshGuestMonitor];
}

#else
NSString *nr_chromium_selected_camera(void) { return nil; }
BOOL nr_chromium_set_camera(NSString *deviceID, NSError **error) { return fail(error, @"Chromium is unavailable in this build."); }
void nr_chromium_prepare_application(void) {}
bool nr_chromium_guest_monitor_enabled(void) { return false; }
void nr_chromium_set_guest_monitor(bool enabled) { (void)enabled; }
@implementation NRChromiumTab
+ (instancetype)tabWithError:(NSError **)error {
    fail(error, @"This build does not include the Chromium tab host.");
    return nil;
}
+ (instancetype)webRTCDiagnosticsTabWithError:(NSError **)error { return [self tabWithError:error]; }
- (void)loadURL:(NSURL *)url {}
- (void)answerMediaPermission:(BOOL)allow {}
- (void)setGuestOnStage:(BOOL)onStage {}
- (BOOL)hasStagedGuests { return NO; }
- (BOOL)isPresented { return NO; }
- (void)present:(BOOL)presented keepMedia:(BOOL)keepMedia {}
- (void)evaluateJavaScript:(NSString *)script completion:(void (^)(id))completion { if (completion) completion(nil); }
- (void)focusContents {}
- (CGFloat)pageZoom { return 1; }
- (void)setPageZoom:(CGFloat)factor {}
- (void)goBack {}
- (void)reload {}
- (void)close {}
@end
#endif

// The review collector uses the studio's Chromium session, in a separate muted tab.
#ifndef PRODUCER_CEF
static NRChromiumTab *reviewGridTab;
#endif
static NSData *reviewGridSample;
static BOOL reviewGridPending;
void nr_review_grid_close(void) {
    if (!NSThread.isMainThread) {
        dispatch_sync(dispatch_get_main_queue(), ^{ nr_review_grid_close(); });
        return;
    }
    NRChromiumTab *tab = reviewGridTab;
    reviewGridTab = nil;
    reviewGridSample = nil;
    reviewGridPending = NO;
    [tab close];
    [tab removeFromSuperview];
}
const char *nr_review_grid_start(const char *handle) {
    if (!NSThread.isMainThread) {
        __block const char *failure;
        dispatch_sync(dispatch_get_main_queue(), ^{ failure = nr_review_grid_start(handle); });
        return failure;
    }
    nr_review_grid_close();
    NSWindow *window = NSApp.mainWindow ?: NSApp.keyWindow;
    if (!window) for (NSWindow *candidate in NSApp.windows) {
        if (candidate.isVisible && candidate.canBecomeMainWindow) { window = candidate; break; }
    }
    if (!window.contentView) return strdup("Studio window unavailable");
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
    if (!tab) return strdup(error.localizedDescription.UTF8String ?: "Chromium unavailable");
    reviewGridTab = tab;
    tab.wantsLayer = YES;
    tab.frame = NSMakeRect(-1000, 0, 900, 800);
    [tab present:NO keepMedia:YES];
    [window.contentView addSubview:tab positioned:NSWindowBelow relativeTo:nil];
    [tab loadURL:[NSURL URLWithString:[@"https://www.tiktok.com/@" stringByAppendingString:@(handle)]]];
    return NULL;
}
// Caller owns the returned UTF-8 JSON. At most one browser evaluation is outstanding.
char *nr_review_grid_read(const char *script) {
    if (!NSThread.isMainThread) {
        __block char *result;
        dispatch_sync(dispatch_get_main_queue(), ^{ result = nr_review_grid_read(script); });
        return result;
    }
    NRChromiumTab *tab = reviewGridTab;
    if (!tab) return NULL;
    NSData *sample = reviewGridSample;
    reviewGridSample = nil;
    if (!reviewGridPending) {
        reviewGridPending = YES;
        [tab evaluateJavaScript:@(script) completion:^(id result) {
            if (tab != reviewGridTab) return;
            reviewGridPending = NO;
            if ([result isKindOfClass:NSDictionary.class])
                reviewGridSample = [NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
        }];
    }
    return sample ? strndup(sample.bytes, sample.length) : NULL;
}
