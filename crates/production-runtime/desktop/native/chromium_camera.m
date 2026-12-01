#import "chromium_camera.h"
#import <AVFoundation/AVFoundation.h>

@implementation NRCameraPicker
+ (instancetype)button {
    NRCameraPicker *picker = [[self alloc] initWithFrame:NSZeroRect pullsDown:YES];
    picker.menu.delegate = picker;
    [picker addItemWithTitle:@"Camera"];
    picker.toolTip = @"Choose the default camera for new browser video calls";
    [picker setAccessibilityLabel:@"Browser camera"];
    return picker;
}
- (void)menuNeedsUpdate:(NSMenu *)menu {
    [menu removeAllItems];
    [menu addItemWithTitle:@"Camera" action:nil keyEquivalent:@""];
    NSString *selection = nr_chromium_selected_camera();
    [self addChoice:@"Browser default" uniqueID:nil selected:!selection.length];
    NSArray<AVCaptureDevice *> *devices = [AVCaptureDevice devicesWithMediaType:AVMediaTypeVideo];
    for (AVCaptureDevice *device in devices) {
        [self addChoice:device.localizedName uniqueID:device.uniqueID
            selected:[device.uniqueID isEqual:selection]];
    }
    if (selection.length && ![devices filteredArrayUsingPredicate:
        [NSPredicate predicateWithFormat:@"uniqueID == %@", selection]].count) {
        NSMenuItem *missing = [menu addItemWithTitle:@"Selected camera disconnected" action:nil keyEquivalent:@""];
        missing.enabled = NO;
        missing.state = NSControlStateValueOn;
    }
}
- (void)addChoice:(NSString *)title uniqueID:(NSString *)uniqueID selected:(BOOL)selected {
    NSMenuItem *item = [self.menu addItemWithTitle:title action:@selector(selectCamera:) keyEquivalent:@""];
    item.target = self;
    item.representedObject = uniqueID;
    item.state = selected ? NSControlStateValueOn : NSControlStateValueOff;
}
- (void)selectCamera:(NSMenuItem *)item {
    NSError *error = nil;
    if (!nr_chromium_set_camera(item.representedObject, &error) && self.window)
        [[NSAlert alertWithError:error] beginSheetModalForWindow:self.window completionHandler:nil];
}
@end
