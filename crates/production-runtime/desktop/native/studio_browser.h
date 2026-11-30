#import <WebKit/WebKit.h>

// The studio owns the panel. Service integrations own their tab's configuration.
@interface NRStudioBrowser : NSObject <WKUIDelegate, WKNavigationDelegate>
- (instancetype)initWithWindow:(NSWindow *)window;
@property(nonatomic,copy) BOOL (^openIntegration)(NSURL *);
@property(nonatomic,copy) void (^tabClosed)(WKWebView *);
@property(nonatomic,readonly) BOOL visible;
- (void)setShortcutTitle:(NSString *)title url:(NSURL *)url;
- (void)showTabOrPopup:(WKWebView *)web;
- (void)addTab:(WKWebView *)web;
- (void)showTab:(WKWebView *)web;
- (void)reveal;
- (void)collapse;
- (void)closeTab:(WKWebView *)web;
- (void)invalidate;
@end
