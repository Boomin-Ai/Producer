#import <AppKit/AppKit.h>

@interface NRChromiumTab : NSView
+ (instancetype)tabWithError:(NSError **)error;
@property(nonatomic,readonly) NSURL *URL;
@property(nonatomic,readonly) NSString *title;
@property(nonatomic,readonly) BOOL canGoBack;
@property(nonatomic,copy) void (^stateChanged)(void);
@property(nonatomic,copy) void (^openPopup)(NRChromiumTab *popup);
@property(nonatomic,copy) void (^pageClosed)(void);
- (void)loadURL:(NSURL *)url;
- (void)goBack;
- (void)reload;
- (void)close;
@end
