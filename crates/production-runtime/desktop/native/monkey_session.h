#import <WebKit/WebKit.h>

// One coordinator per persistent Backstage browser profile.
@interface NRMonkeySession : NSObject <WKHTTPCookieStoreObserver>
- (instancetype)initWithStore:(WKHTTPCookieStore *)store service:(NSString *)service;
- (void)prepare:(void (^)(void))completion;
@end
