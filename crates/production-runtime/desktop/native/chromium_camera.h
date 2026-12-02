#import <AppKit/AppKit.h>

@interface NRCameraPicker : NSPopUpButton <NSMenuDelegate>
+ (instancetype)button;
@end

FOUNDATION_EXPORT NSNotificationName const NRBrowserCameraChanged;
// The CEF profile stores the picker preference for Chromium.
NSString *nr_chromium_selected_camera(void);
BOOL nr_chromium_set_camera(NSString *deviceID, NSError **error);
NSString *nr_chromium_selected_camera_name(void);
