#import <AppKit/AppKit.h>

@interface NRCameraPicker : NSPopUpButton <NSMenuDelegate>
+ (instancetype)button;
@end

// The CEF profile is the source of truth for both the picker and capture.
NSString *nr_chromium_selected_camera(void);
BOOL nr_chromium_set_camera(NSString *deviceID, NSError **error);
