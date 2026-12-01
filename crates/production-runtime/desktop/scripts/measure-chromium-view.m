#import <AppKit/AppKit.h>

// Loaded only by a debugger on the private CI runner to observe the exact
// archived app's CEF child NSView. This function never changes the UI.
const char *NRMeasureFixtureViewport(void) {
    NSMutableArray<NSView *> *pending = [NSMutableArray array];
    for (NSWindow *window in NSApp.windows)
        if (window.visible && window.contentView) [pending addObject:window.contentView];
    while (pending.count) {
        NSView *view = pending.lastObject;
        [pending removeLastObject];
        if ([view isHiddenOrHasHiddenAncestor]) continue;
        if ([NSStringFromClass(view.class) isEqualToString:@"NRChromiumTab"]) {
            NSView *child = view.subviews.firstObject;
            if (!child || !child.window) continue;
            NSRect r = [child.window convertRectToScreen:[child convertRect:child.bounds toView:nil]];
            static char output[512];
            snprintf(output, sizeof(output), "CEF_VIEW %.3f %.3f %.3f %.3f %s",
                     NSMinX(r), NSMaxY(NSScreen.screens.firstObject.frame)-NSMaxY(r),
                     NSWidth(r),NSHeight(r),NSStringFromClass(child.class).UTF8String);
            return output;
        }
        [pending addObjectsFromArray:view.subviews];
    }
    return "No visible CEF child";
}
