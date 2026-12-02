#import <AppKit/AppKit.h>

@class NRChromiumTab;

// The studio owns the panel. Service integrations own their tab's configuration.
@interface NRStudioBrowser : NSObject
- (instancetype)initWithWindow:(NSWindow *)window;
@property(nonatomic,copy) BOOL (^openIntegration)(NSURL *);
@property(nonatomic,copy) void (^tabClosed)(NRChromiumTab *);
@property(nonatomic,readonly) BOOL visible;
- (void)showTabOrPopup:(NRChromiumTab *)tab;
- (void)addTab:(NRChromiumTab *)tab;
- (void)showTab:(NRChromiumTab *)tab;
- (void)reveal;
- (void)collapse;
- (void)closeTab:(NRChromiumTab *)tab;
- (void)invalidate;
@end
