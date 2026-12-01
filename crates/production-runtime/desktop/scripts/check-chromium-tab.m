#import <AppKit/AppKit.h>
#import "chromium_tab.h"

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        [NSApp finishLaunching];
        NSError *error = nil;
        NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
        if (!tab) {
            NSLog(@"Chromium initialization failed: %@", error);
            return 1;
        }
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 960, 600)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.contentView = tab;
        [window orderFront:nil];
        NSString *url = NSProcessInfo.processInfo.environment[@"PRODUCER_CHROMIUM_TEST_URL"];
        [tab loadURL:[NSURL URLWithString:url]];
        [NSApp run];
    }
    return 0;
}
