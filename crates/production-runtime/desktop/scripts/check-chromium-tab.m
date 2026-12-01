#import <AppKit/AppKit.h>
#import "chromium_tab.h"
#import "chromium_camera.h"
#ifdef NR_CEF_MINIMAL_CONTROL
#include <dlfcn.h>
#include "include/capi/cef_browser_capi.h"

// Control experiment: no Producer browser client or callbacks. Chromium still
// uses the packaged framework, sandbox helper and native child view.
static BOOL openControl(NSView *parent, NSString *url) {
    NSString *binary = [NSBundle.mainBundle.privateFrameworksPath
        stringByAppendingPathComponent:@"Chromium Embedded Framework.framework/Chromium Embedded Framework"];
    void *library = dlopen(binary.fileSystemRepresentation, RTLD_LAZY | RTLD_LOCAL | RTLD_FIRST);
    __typeof__(&cef_browser_host_create_browser) create = library ? dlsym(library, "cef_browser_host_create_browser") : NULL;
    if (!create) return NO;
    cef_window_info_t window = {.parent_view=(__bridge void *)parent, .bounds={0, 0, 960, 600}};
    cef_browser_settings_t settings = {.size=sizeof(settings)};
    unichar *buffer = calloc(url.length + 1, sizeof(unichar));
    [url getCharacters:buffer range:NSMakeRange(0, url.length)];
    cef_string_t index = {.str=buffer, .length=url.length};
    BOOL ok = create(&window, NULL, &index, &settings, NULL, NULL);
    free(buffer);
    return ok;
}
#endif

int main(void) {
    @autoreleasepool {
        nr_chromium_prepare_application();
#ifdef NR_CEF_CAMERA_FIXTURE
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
#else
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
#endif
        [NSApp finishLaunching];
        NSError *error = nil;
        NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
        if (!tab) {
            NSLog(@"Chromium initialization failed: %@", error);
            return 1;
        }
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 960, 600)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        NSString *url = NSProcessInfo.processInfo.environment[@"PRODUCER_CHROMIUM_TEST_URL"];
#ifdef NR_CEF_MINIMAL_CONTROL
        if (!openControl(window.contentView, url)) return 2;
#else
        window.contentView = tab;
#ifdef NR_CEF_CAMERA_FIXTURE
        __weak NRChromiumTab *page = tab;
        __block BOOL selected = NO;
        tab.stateChanged = ^{
            if (selected || ![page.title isEqual:@"Choose camera"]) return;
            selected = YES;
            NSError *selectionError = nil;
            if (!nr_chromium_set_camera(@"/dev/video1", &selectionError) ||
                ![nr_chromium_selected_camera() isEqual:@"/dev/video1"]) {
                NSLog(@"Camera preference failed: %@", selectionError);
                exit(3);
            }
            [page loadURL:[NSURL URLWithString:[url stringByAppendingString:@"#selected"]]];
        };
#endif
        [tab loadURL:[NSURL URLWithString:url]];
#endif
        [window makeKeyAndOrderFront:nil];
#ifdef NR_CEF_CAMERA_FIXTURE
        [NSApp activateIgnoringOtherApps:YES];
#endif
        [NSApp run];
    }
    return 0;
}
