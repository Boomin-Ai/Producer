#import <AppKit/AppKit.h>

void nr_chromium_prepare_application(void);

@interface NRChromiumTab : NSView
+ (instancetype)tabWithError:(NSError **)error;
+ (instancetype)webRTCDiagnosticsTabWithError:(NSError **)error;
@property(nonatomic,readonly) BOOL diagnosticsOnly;
@property(nonatomic,readonly) NSURL *URL;
@property(nonatomic,readonly) NSString *title;
@property(nonatomic,readonly) BOOL canGoBack;
@property(nonatomic,readonly) NSString *mediaPermissionMessage;
- (void)answerMediaPermission:(BOOL)allow;
@property(nonatomic) CGFloat pageZoom;
@property(nonatomic,copy) void (^stateChanged)(void);
@property(nonatomic,copy) void (^openPopup)(NRChromiumTab *popup);
@property(nonatomic,copy) void (^pageClosed)(void);
- (void)loadURL:(NSURL *)url;
- (void)focusContents;
- (void)goBack;
- (void)reload;
- (void)close;
@end
