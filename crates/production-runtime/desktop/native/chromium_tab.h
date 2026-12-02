#import <AppKit/AppKit.h>

void nr_chromium_prepare_application(void);
bool nr_chromium_guest_monitor_enabled(void);
void nr_chromium_set_guest_monitor(bool enabled);

@interface NRChromiumTab : NSView
+ (instancetype)tabWithError:(NSError **)error;
+ (instancetype)webRTCDiagnosticsTabWithError:(NSError **)error;
@property(nonatomic,readonly) BOOL diagnosticsOnly;
@property(nonatomic,readonly) NSURL *URL;
@property(nonatomic,readonly) NSString *title;
@property(nonatomic,readonly) BOOL canGoBack;
@property(nonatomic,readonly) NSString *mediaPermissionMessage;
@property(nonatomic,copy) NSString *cameraWarning;
@property(nonatomic,readonly) BOOL hasStagedGuests;
@property(nonatomic,readonly,getter=isPresented) BOOL presented;
- (void)present:(BOOL)presented keepMedia:(BOOL)keepMedia;
- (void)answerMediaPermission:(BOOL)allow;
- (void)setGuestOnStage:(BOOL)onStage;
@property(nonatomic) CGFloat pageZoom;
@property(nonatomic,copy) void (^stateChanged)(void);
@property(nonatomic,copy) void (^openPopup)(NRChromiumTab *popup);
@property(nonatomic,copy) void (^pageClosed)(void);
@property(nonatomic,copy) NSString *documentScript;
- (void)evaluateJavaScript:(NSString *)script completion:(void (^)(id value))completion;
- (void)loadURL:(NSURL *)url;
- (void)focusContents;
- (void)goBack;
- (void)reload;
- (void)close;
@end
