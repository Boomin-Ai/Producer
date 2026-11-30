#import "monkey_session.h"
#import <Security/Security.h>

static NSString *const cookieName = @"neo_token";

static BOOL signInCookie(NSHTTPCookie *cookie) {
    return [cookie.name isEqualToString:cookieName] && [cookie.domain isEqualToString:@".monkey.app"] &&
        [cookie.path isEqualToString:@"/"];
}

static NSData *snapshot(NSHTTPCookie *cookie) {
    if (!signInCookie(cookie) || !cookie.value.length || cookie.value.length > 32768 ||
        cookie.isSessionOnly || !(cookie.expiresDate.timeIntervalSinceNow > 0)) return nil;
    NSMutableDictionary *fields = [@{@"value":cookie.value, @"expires":cookie.expiresDate} mutableCopy];
    if (cookie.sameSitePolicy) fields[@"sameSite"] = cookie.sameSitePolicy;
    if (cookie.isHTTPOnly) fields[@"httpOnly"] = @YES;
    return [NSPropertyListSerialization dataWithPropertyList:fields format:NSPropertyListBinaryFormat_v1_0
        options:0 error:nil];
}

static NSHTTPCookie *restoreCookie(NSData *data) {
    if (!data.length || data.length > 65536) return nil;
    NSDictionary *fields = [NSPropertyListSerialization propertyListWithData:data options:0 format:nil error:nil];
    if (![fields isKindOfClass:NSDictionary.class] || ![fields[@"expires"] isKindOfClass:NSDate.class] ||
        [fields[@"expires"] timeIntervalSinceNow] <= 0 || ![fields[@"value"] isKindOfClass:NSString.class] ||
        ![fields[@"value"] length]) return nil;
    NSMutableDictionary *properties = [@{NSHTTPCookieName:cookieName, NSHTTPCookieDomain:@".monkey.app",
        NSHTTPCookiePath:@"/", NSHTTPCookieValue:fields[@"value"], NSHTTPCookieExpires:fields[@"expires"],
        NSHTTPCookieSecure:@"TRUE"} mutableCopy];
    if ([fields[@"sameSite"] isKindOfClass:NSString.class]) properties[NSHTTPCookieSameSitePolicy] = fields[@"sameSite"];
    if ([fields[@"httpOnly"] isEqual:@YES]) properties[@"HttpOnly"] = @"TRUE";
    return [NSHTTPCookie cookieWithProperties:properties];
}

@implementation NRMonkeySession {
    WKHTTPCookieStore *_store;
    NSDictionary *_item;
    dispatch_queue_t _vault;
    NSMutableArray *_waiting;
    BOOL _ready, _snapshotPending, _dirty;
    NSData *_lastSaved;
}

- (instancetype)initWithStore:(WKHTTPCookieStore *)store service:(NSString *)service {
    if ((self = [super init])) {
        _store = store;
        _item = @{(__bridge id)kSecClass:(__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService:service, (__bridge id)kSecAttrAccount:@"Monkey Backstage"};
        _vault = dispatch_queue_create("producer.monkey.keychain", DISPATCH_QUEUE_SERIAL);
        _waiting = [NSMutableArray array];
    }
    return self;
}

- (void)save:(NSData *)data {
    dispatch_async(_vault, ^{
        if (data && [data isEqual:self->_lastSaved]) return;
        OSStatus status;
        if (data) {
            NSDictionary *attributes = @{(__bridge id)kSecValueData:data,
                (__bridge id)kSecAttrAccessible:(__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly};
            status = SecItemUpdate((__bridge CFDictionaryRef)self->_item, (__bridge CFDictionaryRef)attributes);
            if (status == errSecItemNotFound) {
                NSMutableDictionary *insert = self->_item.mutableCopy;
                [insert addEntriesFromDictionary:attributes];
                status = SecItemAdd((__bridge CFDictionaryRef)insert, NULL);
            }
        } else {
            status = SecItemDelete((__bridge CFDictionaryRef)self->_item);
        }
        if (status == errSecSuccess || (!data && status == errSecItemNotFound)) {
            self->_lastSaved = data;
            [NSUserDefaults.standardUserDefaults setBool:data != nil forKey:@"MonkeyBackstageRemembered"];
        }
    });
}

- (void)readBrowser:(void (^)(NSHTTPCookie *))completion {
    [_store getAllCookies:^(NSArray<NSHTTPCookie *> *cookies) {
        for (NSHTTPCookie *cookie in cookies) {
            if (signInCookie(cookie)) { completion(cookie); return; }
        }
        completion(nil);
    }];
}

- (void)cookiesDidChangeInCookieStore:(WKHTTPCookieStore *)store {
    if (!_ready || _snapshotPending) { _dirty = YES; return; }
    _dirty = NO;
    _snapshotPending = YES;
    [self readBrowser:^(NSHTTPCookie *cookie) {
        self->_snapshotPending = NO;
        if (self->_dirty) { [self cookiesDidChangeInCookieStore:store]; return; }
        [self save:snapshot(cookie)];
    }];
}

- (void)finish {
    _ready = YES;
    if (_dirty) [self cookiesDidChangeInCookieStore:_store];
    NSArray *callbacks = _waiting.copy;
    [_waiting removeAllObjects];
    for (void (^callback)(void) in callbacks) callback();
}

- (void)installSavedCookie:(NSHTTPCookie *)cookie {
    __weak NRMonkeySession *weakSelf = self;
    [_store setCookie:cookie completionHandler:^{ [weakSelf finish]; }];
}

- (void)prepare:(void (^)(void))completion {
    if (_ready) { completion(); return; }
    [_waiting addObject:[completion copy]];
    if (_waiting.count > 1) return;
    [_store addObserver:self];
    [self readBrowser:^(NSHTTPCookie *existing) {
        if (existing) { [self save:snapshot(existing)]; [self finish]; return; }
        dispatch_async(self->_vault, ^{
            NSMutableDictionary *query = self->_item.mutableCopy;
            query[(__bridge id)kSecReturnData] = @YES;
            CFTypeRef result = NULL;
            OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
            NSData *data = CFBridgingRelease(result);
            NSHTTPCookie *saved = status == errSecSuccess ? restoreCookie(data) : nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (saved && self->_dirty) {
                    // Cookie notifications cover every origin. Prefer a sign-in that
                    // appeared during the lookup, even if other cookies changed too.
                    [self readBrowser:^(NSHTTPCookie *latest) {
                        if (latest) { [self save:snapshot(latest)]; [self finish]; }
                        else [self installSavedCookie:saved];
                    }];
                } else if (saved) {
                    [self installSavedCookie:saved];
                } else {
                    if (!saved && status == errSecSuccess) [self save:nil];
                    if (status == errSecItemNotFound)
                        [NSUserDefaults.standardUserDefaults removeObjectForKey:@"MonkeyBackstageRemembered"];
                    [self finish];
                }
            });
        });
    }];
}
@end
