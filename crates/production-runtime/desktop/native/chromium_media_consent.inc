// Included by the macOS CEF tab implementation. All access is on CEF's main UI thread.
static const uint32_t microphoneMask = CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE;
static const uint32_t cameraMask = CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE;

static void authorizeDevice(AVMediaType media, void (^done)(BOOL)) {
#ifdef NR_CEF_SITE_PERMISSION_FIXTURE
    // This build starts Chromium with synthetic devices and accepts loopback
    // requests only. No physical capture hardware or macOS TCC state is involved.
    done(YES);
#else
    AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:media];
    if (status != AVAuthorizationStatusNotDetermined) {
        done(status == AVAuthorizationStatusAuthorized);
        return;
    }
    [AVCaptureDevice requestAccessForMediaType:media completionHandler:^(BOOL granted) {
        dispatch_async(dispatch_get_main_queue(), ^{ done(granted); });
    }];
#endif
}

@interface NRBrowserMediaRequest : NSObject
@property(nonatomic) uint32_t mask;
@property(nonatomic) cef_media_access_callback_t *callback;
- (void)finish:(BOOL)allowed;
@end

@implementation NRBrowserMediaRequest
- (void)finish:(BOOL)allowed {
    cef_media_access_callback_t *callback = _callback;
    if (!callback) return;
    _callback = NULL;
#ifdef NR_CEF_SITE_PERMISSION_FIXTURE
    NSLog(@"CEF media callback decision=%d mask=%u", allowed, _mask);
#endif
    callback->cont(callback, allowed ? _mask : 0);
    drop(callback);
}
@end

@implementation NRBrowserMediaConsent {
    __weak NRChromiumTab *_tab;
    NSMutableArray<NRBrowserMediaRequest *> *_requests;
    uint32_t _granted, _denied, _presented;
    BOOL _checkingSystemPermission;
}
- (instancetype)initWithTab:(NRChromiumTab *)tab origin:(NSString *)origin {
    if ((self = [super init])) {
        _tab = tab;
        _origin = [origin copy];
        _requests = [NSMutableArray array];
    }
    return self;
}
- (void)enqueue:(uint32_t)mask callback:(cef_media_access_callback_t *)callback {
    NRBrowserMediaRequest *request = [NRBrowserMediaRequest new];
    request.mask = mask;
    request.callback = callback;
    [_requests addObject:request];
    [self processRequests];
}
- (BOOL)eligible {
    NRChromiumTab *tab = _tab;
    return tab && !tab.closed && tab.window.visible && !tab.isHiddenOrHasHiddenAncestor &&
        [_origin isEqual:secureOrigin(tab.URL)];
}
- (void)dismissPrompt {
    if (!_presented) return;
    _message = nil;
    _presented = 0;
    changed(_tab);
}
- (void)cancelPending {
    NSArray *requests = _requests.copy;
    [_requests removeAllObjects];
    _checkingSystemPermission = NO;
    [self dismissPrompt];
    for (NRBrowserMediaRequest *request in requests) [request finish:NO];
}
- (void)presentMask:(uint32_t)mask {
    NSString *devices = mask == (cameraMask | microphoneMask) ? @"camera and microphone" :
        mask == cameraMask ? @"camera" : @"microphone";
    _message = [NSString stringWithFormat:@"Allow %@ to use your %@ in this tab?", _origin, devices];
    _presented = mask;
    changed(_tab);
}
- (void)answer:(BOOL)allow {
    if (!_presented) return;
#ifdef NR_CEF_SITE_PERMISSION_FIXTURE
    NSLog(@"Producer media permission button: %@ (mask %u)", allow ? @"Allow" : @"Deny", _presented);
#endif
    if ([self eligible]) {
        if (allow) _granted |= _presented;
        else _denied |= _presented;
    }
    [self dismissPrompt];
    [self processRequests];
}
- (void)processRequests {
    if (![self eligible]) { [self cancelPending]; return; }
    if (_checkingSystemPermission || _presented) return;
    NRBrowserMediaRequest *request = _requests.firstObject;
    if (!request) return;
    if (request.mask & _denied) {
        [_requests removeObjectAtIndex:0];
        [request finish:NO];
        dispatch_async(dispatch_get_main_queue(), ^{ [self processRequests]; });
        return;
    }
    uint32_t undecided = request.mask & ~_granted;
    if (undecided) { [self presentMask:undecided]; return; }
    _checkingSystemPermission = YES;
    // Recheck macOS authorization on each capture. A site choice alone never
    // grants access to a physical device for which macOS has withdrawn access.
    void (^finish)(BOOL) = ^(BOOL granted) {
        if (self->_requests.firstObject != request) return; // Cancelled during a system prompt.
        self->_checkingSystemPermission = NO;
        [self->_requests removeObjectAtIndex:0];
        [request finish:granted && [self eligible]];
        dispatch_async(dispatch_get_main_queue(), ^{ [self processRequests]; });
    };
    void (^video)(BOOL) = ^(BOOL audioGranted) {
        if (self->_requests.firstObject != request) return;
        if (audioGranted && (request.mask & cameraMask) && [self eligible])
            authorizeDevice(AVMediaTypeVideo, finish);
        else finish(audioGranted);
    };
    if (request.mask & microphoneMask) authorizeDevice(AVMediaTypeAudio, video);
    else video(YES);
}
@end
