#import <AppKit/AppKit.h>
#import "studio_browser.h"
#import "chromium_tab.h"
#import "chromium_camera.h"
#import <math.h>

@protocol NRPageInfo
@property(nonatomic, readonly) NSURL *URL;
@property(nonatomic, readonly) NSString *title;
@property(nonatomic, readonly) BOOL canGoBack;
@property(nonatomic) CGFloat pageZoom;
@end

@interface WKWebView (NRPageInfo) <NRPageInfo>
@end
@interface NRChromiumTab (NRPageInfo) <NRPageInfo>
@end

static NSButton *button(NSString *symbol, NSString *label, id target, SEL action) {
    NSButton *button = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label]
        target:target action:action];
    button.bezelStyle = NSBezelStyleTexturedRounded;
    button.toolTip = label;
    [button setAccessibilityLabel:label];
    return button;
}

@interface NRBrowserPermissionButton : NSButton
- (void)cancelPointerPress;
@end

@implementation NRBrowserPermissionButton {
    BOOL _pointerDown;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)cancelPointerPress {
    if (!_pointerDown) return;
    _pointerDown = NO;
    [self highlight:NO];
}
- (BOOL)containsWindowPoint:(NSPoint)point {
    return NSPointInRect([self convertPoint:point fromView:nil], self.visibleRect);
}
- (BOOL)containsPointer:(NSEvent *)event {
    return event.window == self.window && self.enabled && !self.isHiddenOrHasHiddenAncestor &&
        [self containsWindowPoint:event.locationInWindow];
}
- (void)mouseDown:(NSEvent *)event {
    [self cancelPointerPress];
    if ((event.modifierFlags & NSEventModifierFlagCommand) || ![self containsPointer:event]) return;
    // Keep the press in AppKit's normal dispatch loop while CEF pumps events.
    // A release over the same visible control commits the site's choice.
    _pointerDown = YES;
    [self highlight:YES];
}
- (void)mouseDragged:(NSEvent *)event {
    if (_pointerDown && ![self containsPointer:event]) [self cancelPointerPress];
}
- (void)mouseUp:(NSEvent *)event {
    if (!_pointerDown) return;
    BOOL accepted = [self containsPointer:event] && [self containsWindowPoint:self.window.mouseLocationOutsideOfEventStream];
#ifdef NR_CEF_SITE_PERMISSION_FIXTURE
    NSLog(@"Permission mouse release: event=%@ cursor=%@ target=%@ accepted=%d",
        NSStringFromPoint(event.locationInWindow), NSStringFromPoint(self.window.mouseLocationOutsideOfEventStream),
        NSStringFromRect([self convertRect:self.visibleRect toView:nil]), accepted);
#endif
    [self cancelPointerPress];
    if (accepted) [self sendAction:self.action to:self.target];
}
@end

static NRBrowserPermissionButton *permissionButton(NSString *title, NSString *identifier, id target, SEL action) {
    NRBrowserPermissionButton *control = [[NRBrowserPermissionButton alloc] initWithFrame:NSZeroRect];
    control.title = title;
    control.identifier = identifier;
    control.target = target;
    control.action = action;
    control.bezelStyle = NSBezelStyleRounded;
    [control setButtonType:NSButtonTypeMomentaryPushIn];
    [control.widthAnchor constraintEqualToConstant:64].active = YES;
    return control;
}

@interface NRBrowserResizeHandle : NSView
@property(nonatomic,copy) void (^adjustWidth)(CGFloat delta);
@end

@implementation NRBrowserResizeHandle {
    CGFloat _lastX;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:NSCursor.resizeLeftRightCursor]; }
- (void)drawRect:(NSRect)dirtyRect {
    CGFloat height = MIN(38, NSHeight(self.bounds));
    [NSColor.tertiaryLabelColor setFill];
    [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(NSMidX(self.bounds)-1.5, NSMidY(self.bounds)-height/2, 3, height)
        xRadius:1.5 yRadius:1.5] fill];
}
- (void)mouseDown:(NSEvent *)event { _lastX = event.locationInWindow.x; }
- (void)mouseDragged:(NSEvent *)event {
    CGFloat x = event.locationInWindow.x;
    if (self.adjustWidth) self.adjustWidth(_lastX - x);
    _lastX = x;
}
- (BOOL)accessibilityPerformIncrement { if (self.adjustWidth) self.adjustWidth(32); return YES; }
- (BOOL)accessibilityPerformDecrement { if (self.adjustWidth) self.adjustWidth(-32); return YES; }
@end

@implementation NRStudioBrowser {
    NSView *_panel, *_pages;
    __weak NSWindow *_window;
    __weak NSResponder *_studioResponder;
    NSStackView *_bar, *_permissionRow;
    NSTextField *_permissionLabel;
    NRBrowserPermissionButton *_permissionDeny, *_permissionAllow;
    NSPopUpButton *_tabs;
    NSTextField *_address, *_notice;
    NSButton *_back, *_shortcut, *_zoomOut, *_zoomIn, *_zoomReset, *_maximize;
    NRBrowserResizeHandle *_resizeHandle;
    NSArray<NSLayoutConstraint *> *_normalBounds, *_expandedBounds;
    NSLayoutConstraint *_preferredWidth, *_defaultWidthLimit;
    __weak NSView *_canvas;
    BOOL _maximized;
    NSURL *_shortcutURL;
    NSMutableArray<NSView<NRPageInfo> *> *_views;
    NSStackView *_chromiumStart;
    BOOL _chromiumDev;
    id _diagnosticsShortcut;
    __weak NRChromiumTab *_diagnosticsTab;
    NSMapTable<WKWebView *, WKWebView *> *_openers;
    NSView<NRPageInfo> *_active;
}
- (instancetype)initWithWindow:(NSWindow *)window {
    if (!(self = [super init])) return nil;
    NSView *canvas = window.contentView;
    _chromiumDev = [NSBundle.mainBundle.bundleIdentifier isEqualToString:@"ai.boomin.producer.chromium-dev"];
    // NSWindow routes content events through its contentView. A visible peer
    // on the private title/frame view can sit above Rune without receiving them.
    NSView *host = _chromiumDev ? canvas : canvas.superview;
    if (!host) return nil;
    _window = window;
    _views = [NSMutableArray array];
    _openers = [NSMapTable weakToWeakObjectsMapTable];
    _panel = [NSView new];
    _panel.wantsLayer = YES;
    _panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    _panel.layer.backgroundColor = [NSColor colorWithWhite:.09 alpha:1].CGColor;
    _panel.layer.cornerRadius = 10;
    _panel.layer.masksToBounds = YES;
    _panel.layer.borderWidth = 1;
    _panel.layer.borderColor = [NSColor colorWithWhite:.26 alpha:1].CGColor;
    _panel.hidden = YES;
    [_panel setAccessibilityElement:YES];
    [_panel setAccessibilityRole:NSAccessibilityGroupRole];
    [_panel setAccessibilityLabel:@"Studio browser panel"];
    if (_chromiumDev) {
        [host addSubview:_panel positioned:NSWindowAbove relativeTo:nil];
        // Rune presents into a Metal layer. Keep this normal AppKit child above
        // that drawable both when rendering and when NSWindow performs hit tests.
        _panel.layer.zPosition = 1;
    } else {
        [host addSubview:_panel positioned:NSWindowAbove relativeTo:canvas];
    }
    _panel.translatesAutoresizingMaskIntoConstraints = NO;
    _canvas = canvas;
    _preferredWidth = [_panel.widthAnchor constraintEqualToAnchor:canvas.widthAnchor multiplier:.58];
    _preferredWidth.priority = NSLayoutPriorityDefaultHigh;
    NSLayoutConstraint *minimum = [_panel.widthAnchor constraintGreaterThanOrEqualToConstant:365];
    minimum.priority = NSLayoutPriorityDefaultHigh + 1;
    _normalBounds = @[
        [_panel.topAnchor constraintEqualToAnchor:canvas.topAnchor constant:50],
        [_panel.bottomAnchor constraintEqualToAnchor:canvas.bottomAnchor constant:-28],
        minimum
    ];
    _expandedBounds = @[
        [_panel.topAnchor constraintEqualToAnchor:canvas.topAnchor constant:6],
        [_panel.bottomAnchor constraintEqualToAnchor:canvas.bottomAnchor constant:-6],
        [_panel.leadingAnchor constraintEqualToAnchor:canvas.leadingAnchor constant:6]
    ];
    [NSLayoutConstraint activateConstraints:@[
        [_panel.trailingAnchor constraintEqualToAnchor:canvas.trailingAnchor constant:-6],
        [_panel.widthAnchor constraintLessThanOrEqualToAnchor:canvas.widthAnchor constant:-12]
    ]];
    _defaultWidthLimit = [_panel.widthAnchor constraintLessThanOrEqualToConstant:920];
    _defaultWidthLimit.active = YES;
    [NSLayoutConstraint activateConstraints:_normalBounds];
    _preferredWidth.active = YES;

    _tabs = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    _tabs.target = self; _tabs.action = @selector(switchTab:);
    [_tabs setAccessibilityLabel:@"Browser tabs"];
    _back = button(@"chevron.left", @"Back", self, @selector(goBack:));
    _address = [NSTextField new];
    _address.placeholderString = @"Enter a website";
    [_address setAccessibilityLabel:@"Website address"];
    _address.target = self; _address.action = @selector(navigate:);
    _address.cell.usesSingleLineMode = YES;
    _maximize = button(@"arrow.up.left.and.arrow.down.right", @"Maximize browser", self, @selector(toggleMaximize:));
    _bar = [NSStackView stackViewWithViews:@[_tabs,
        button(@"plus", _chromiumDev ? @"New Chromium tab" : @"New tab", self, @selector(newTab:)),
        button(@"xmark", @"Close tab", self, @selector(closeActive:)),
        _maximize, button(@"sidebar.right", @"Collapse browser", self, @selector(hide:))]];
    if (_chromiumDev) {
        NSButton *webkit = [NSButton buttonWithTitle:@"WebKit" target:self action:@selector(newWebKitTab:)];
        webkit.toolTip = @"Open a WebKit tab";
        [_bar insertArrangedSubview:webkit atIndex:2];
        [_bar insertArrangedSubview:[NRCameraPicker button] atIndex:3];
    }
    _zoomOut = button(@"minus.magnifyingglass", @"Zoom out", self, @selector(changeZoom:));
    _zoomIn = button(@"plus.magnifyingglass", @"Zoom in", self, @selector(changeZoom:));
    _zoomReset = [NSButton buttonWithTitle:@"100%" target:self action:@selector(changeZoom:)];
    _zoomReset.bezelStyle = NSBezelStyleTexturedRounded;
    _zoomReset.toolTip = @"Reset page zoom";
    [_zoomReset setAccessibilityLabel:_zoomReset.toolTip];
    NSStackView *navigation = [NSStackView stackViewWithViews:@[_back,
        button(@"arrow.clockwise", @"Reload page", self, @selector(reload:)), _address, _zoomOut, _zoomReset, _zoomIn]];
    _pages = [NSView new];
    if (_chromiumDev) {
        _chromiumStart = [NSStackView stackViewWithViews:@[
            [NSButton buttonWithTitle:@"Open Monkey" target:self action:@selector(openChromiumMonkey:)],
            [NSButton buttonWithTitle:@"Open Discord" target:self action:@selector(openChromiumDiscord:)]
        ]];
        _chromiumStart.hidden = YES;
        [_pages addSubview:_chromiumStart];
        _chromiumStart.translatesAutoresizingMaskIntoConstraints = NO;
        [NSLayoutConstraint activateConstraints:@[
            [_chromiumStart.centerXAnchor constraintEqualToAnchor:_pages.centerXAnchor],
            [_chromiumStart.centerYAnchor constraintEqualToAnchor:_pages.centerYAnchor]
        ]];
    }
    _notice = [NSTextField wrappingLabelWithString:@""];
    _notice.hidden = YES;
    NSStackView *stack = [NSStackView stackViewWithViews:@[_bar, navigation, _notice, _pages]];
    if (_chromiumDev) {
        _permissionLabel = [NSTextField wrappingLabelWithString:@""];
        [_permissionLabel setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow
            forOrientation:NSLayoutConstraintOrientationHorizontal];
        [_permissionLabel setContentHuggingPriority:NSLayoutPriorityDefaultLow
            forOrientation:NSLayoutConstraintOrientationHorizontal];
        _permissionDeny = permissionButton(@"Deny", @"ProducerBrowserPermissionDeny", self, @selector(denyBrowserMedia:));
        _permissionAllow = permissionButton(@"Allow", @"ProducerBrowserPermissionAllow", self, @selector(allowBrowserMedia:));
        _permissionRow = [NSStackView stackViewWithViews:@[_permissionLabel, _permissionDeny, _permissionAllow]];
        _permissionRow.distribution = NSStackViewDistributionFill;
        _permissionRow.spacing = 8;
        [_permissionRow setAccessibilityLabel:@"Browser media permission"];
        [stack insertArrangedSubview:_permissionRow atIndex:2];
        [_permissionRow.widthAnchor constraintEqualToAnchor:_bar.widthAnchor].active = YES;
        _permissionRow.hidden = YES;
    }
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.edgeInsets = NSEdgeInsetsMake(8, 8, 8, 8);
    stack.spacing = 6;
    [_panel addSubview:stack];
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [NSLayoutConstraint activateConstraints:@[
        [stack.leadingAnchor constraintEqualToAnchor:_panel.leadingAnchor],
        [stack.trailingAnchor constraintEqualToAnchor:_panel.trailingAnchor],
        [stack.topAnchor constraintEqualToAnchor:_panel.topAnchor],
        [stack.bottomAnchor constraintEqualToAnchor:_panel.bottomAnchor],
        [_bar.widthAnchor constraintEqualToAnchor:stack.widthAnchor constant:-16],
        [navigation.widthAnchor constraintEqualToAnchor:_bar.widthAnchor],
        [_pages.widthAnchor constraintEqualToAnchor:_bar.widthAnchor]
    ]];
    _resizeHandle = [NRBrowserResizeHandle new];
    [_resizeHandle setAccessibilityElement:YES];
    [_resizeHandle setAccessibilityRole:NSAccessibilitySplitterRole];
    [_resizeHandle setAccessibilityLabel:@"Browser panel width"];
    __weak NRStudioBrowser *weakBrowser = self;
    if (_chromiumDev) {
        _diagnosticsShortcut = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event) {
            NRStudioBrowser *browser = weakBrowser;
            NSEventModifierFlags modifiers = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
            if (browser && event.window == browser->_window &&
                modifiers == (NSEventModifierFlagCommand | NSEventModifierFlagOption) &&
                [event.charactersIgnoringModifiers.lowercaseString isEqualToString:@"i"]) {
                [browser openWebRTCDiagnostics:nil];
                return nil;
            }
            return event;
        }];
    }
    _resizeHandle.adjustWidth = ^(CGFloat delta) { [weakBrowser resizeBy:delta]; };
    [_panel addSubview:_resizeHandle];
    _resizeHandle.translatesAutoresizingMaskIntoConstraints = NO;
    [NSLayoutConstraint activateConstraints:@[
        [_resizeHandle.leadingAnchor constraintEqualToAnchor:_panel.leadingAnchor],
        [_resizeHandle.widthAnchor constraintEqualToConstant:8],
        [_resizeHandle.topAnchor constraintEqualToAnchor:_panel.topAnchor],
        [_resizeHandle.bottomAnchor constraintEqualToAnchor:_panel.bottomAnchor]
    ]];
    [_tabs setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_address setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_tabs setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_address setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(hostClosed:)
        name:NSWindowWillCloseNotification object:window];
    if (_chromiumDev) [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cancelPermissionPress:)
        name:NSWindowDidResignKeyNotification object:window];
    return self;
}
- (void)resizeBy:(CGFloat)delta {
    if (_maximized || delta == 0) return;
    _defaultWidthLimit.active = NO;
    _defaultWidthLimit = nil;
    CGFloat maximum = MAX(0, NSWidth(_canvas.bounds) - 12);
    CGFloat width = MIN(maximum, MAX(MIN(365, maximum), NSWidth(_panel.frame) + delta));
    _preferredWidth.active = NO;
    _preferredWidth = [_panel.widthAnchor constraintEqualToConstant:width];
    _preferredWidth.priority = NSLayoutPriorityDefaultHigh;
    _preferredWidth.active = YES;
    [_canvas layoutSubtreeIfNeeded];
}
- (void)toggleMaximize:(id)sender {
    _maximized = !_maximized;
    _defaultWidthLimit.active = NO;
    _preferredWidth.active = NO;
    [NSLayoutConstraint deactivateConstraints:(_maximized ? _normalBounds : _expandedBounds)];
    [NSLayoutConstraint activateConstraints:(_maximized ? _expandedBounds : _normalBounds)];
    _preferredWidth.active = !_maximized;
    _defaultWidthLimit.active = !_maximized;
    _resizeHandle.hidden = _maximized;
    NSString *label = _maximized ? @"Restore browser size" : @"Maximize browser";
    _maximize.image = [NSImage imageWithSystemSymbolName:(_maximized ? @"arrow.down.right.and.arrow.up.left" : @"arrow.up.left.and.arrow.down.right")
                               accessibilityDescription:label];
    _maximize.toolTip = label;
    [_maximize setAccessibilityLabel:label];
    [_canvas layoutSubtreeIfNeeded];
    [self focusPage];
}
- (void)changeZoom:(id)sender {
    if (!_active) return;
    static const NSInteger levels[] = {50, 67, 80, 90, 100, 110, 125, 150, 175, 200};
    NSInteger current = lround(_active.pageZoom * 100), target = 100;
    if (sender == _zoomOut) {
        target = levels[0];
        for (NSInteger level = 0; level < 10 && levels[level] < current; ++level) target = levels[level];
    } else if (sender == _zoomIn) {
        target = levels[9];
        for (NSInteger level = 9; level >= 0 && levels[level] > current; --level) target = levels[level];
    }
    _active.pageZoom = target / 100.0;
    [self displayZoom:target];
    [self focusPage];
}
- (void)displayZoom:(NSInteger)percent {
    _zoomReset.title = [NSString stringWithFormat:@"%ld%%", (long)percent];
    _zoomReset.enabled = _active != nil && percent != 100;
    _zoomOut.enabled = _active != nil && percent > 50;
    _zoomIn.enabled = _active != nil && percent < 200;
}
- (BOOL)visible { return !_panel.hidden && _panel.superview != nil; }
- (void)setShortcutTitle:(NSString *)title url:(NSURL *)url {
    _shortcutURL = url;
    _shortcut = [NSButton buttonWithTitle:title target:self action:@selector(openShortcut:)];
    _shortcut.bezelStyle = NSBezelStyleRounded;
    [_pages addSubview:_shortcut];
    _shortcut.translatesAutoresizingMaskIntoConstraints = NO;
    [NSLayoutConstraint activateConstraints:@[
        [_shortcut.centerXAnchor constraintEqualToAnchor:_pages.centerXAnchor],
        [_shortcut.centerYAnchor constraintEqualToAnchor:_pages.centerYAnchor]
    ]];
}
- (void)openShortcut:(id)sender {
    WKWebView *blank = (WKWebView *)_active;
    if (_openIntegration && _openIntegration(_shortcutURL) && blank != _active && !blank.URL)
        [self closeTab:blank];
}
- (void)showTabOrPopup:(WKWebView *)web {
    // Reopening People during an unfinished sign-in returns to the provider tab.
    for (NSView *view in _views.reverseObjectEnumerator) {
        if (![view isKindOfClass:WKWebView.class]) continue;
        WKWebView *candidate = (WKWebView *)view;
        for (WKWebView *p = candidate; p; p = [_openers objectForKey:p]) {
            if (p == web) { [self showTab:candidate]; return; }
        }
    }
}
- (void)hostClosed:(NSNotification *)note { [self invalidate]; }
- (void)reveal {
    if (!_active) { [self newTab:nil]; return; }
    if (_panel.hidden) _studioResponder = _window.firstResponder;
    _panel.hidden = NO;
    [_panel.superview layoutSubtreeIfNeeded];
    if (!_active.URL || [_active.URL.absoluteString isEqual:@"about:blank"]) [_window makeFirstResponder:_address];
    else [self focusPage];
}
- (void)focusPage {
    if ([_active isKindOfClass:NRChromiumTab.class]) [(NRChromiumTab *)_active focusContents];
    else [_window makeFirstResponder:_active];
}
- (void)collapse {
    if (!self.visible) return;
    [self cancelPermissionPress:nil];
    [_window makeFirstResponder:_studioResponder ?: _window.contentView];
    _panel.hidden = YES;
}
- (void)hide:(id)sender { [self collapse]; }
- (void)openChromiumMonkey:(id)sender {
    [(NRChromiumTab *)_active loadURL:[NSURL URLWithString:@"https://www.monkey.app/home"]];
    [self focusPage];
}
- (void)openChromiumDiscord:(id)sender {
    [(NRChromiumTab *)_active loadURL:[NSURL URLWithString:@"https://discord.com/app"]];
    [self focusPage];
}
- (void)openWebRTCDiagnostics:(id)sender {
    if (!_chromiumDev) return;
    if (_diagnosticsTab && [_views containsObject:_diagnosticsTab]) {
        [self selectPage:_diagnosticsTab];
        return;
    }
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab webRTCDiagnosticsTabWithError:&error];
    if (tab) {
        _diagnosticsTab = tab;
        [self attachChromiumTab:tab];
    } else {
        [self reveal];
        _notice.stringValue = error.localizedDescription ?: @"Chromium diagnostics could not open.";
        _notice.hidden = NO;
    }
}
- (void)newTab:(id)sender {
    if (!_chromiumDev) { [self newWebKitTab:sender]; return; }
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
    if (!tab) {
        if (!_active) [self newWebKitTab:nil];
        _notice.stringValue = error.localizedDescription ?: @"Chromium could not start.";
        _notice.hidden = NO;
        return;
    }
    BOOL firstPage = _views.count == 0;
    [self attachChromiumTab:tab];
    if (firstPage) {
        NSString *probe = NSProcessInfo.processInfo.environment[@"PRODUCER_CHROMIUM_TEST_URL"];
        NSURL *url = probe ? [NSURL URLWithString:probe] : nil;
        if ([url.scheme isEqual:@"http"] && [url.host isEqual:@"127.0.0.1"] && !url.user && !url.password)
            [tab loadURL:url];
    }
}
- (void)attachChromiumTab:(NRChromiumTab *)tab {
    __weak NRStudioBrowser *browser = self;
    __weak NRChromiumTab *page = tab;
    tab.stateChanged = ^{ [browser refresh]; };
    tab.openPopup = ^(NRChromiumTab *popup) { [browser attachChromiumTab:popup]; };
    tab.pageClosed = ^{ [browser closePage:page]; };
    [self attachPage:tab];
}
- (void)newWebKitTab:(id)sender {
    WKWebView *web = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:[WKWebViewConfiguration new]];
    web.navigationDelegate = self;
    [self addTab:web];
}
- (void)addTab:(WKWebView *)web {
    web.UIDelegate = self;
    for (NSString *key in @[@"URL", @"title", @"canGoBack"]) [web addObserver:self forKeyPath:key options:0 context:NULL];
    [self attachPage:web];
}
- (void)attachPage:(NSView<NRPageInfo> *)web {
    web.frame = _pages.bounds;
    web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [_pages addSubview:web positioned:NSWindowBelow relativeTo:((NSView *)_chromiumStart ?: _shortcut)];
    [_views addObject:web];
    [self selectPage:web];
}
- (void)showTab:(WKWebView *)web { [self selectPage:web]; }
- (void)selectPage:(NSView<NRPageInfo> *)web {
    if (![_views containsObject:web]) return;
    if (_address.currentEditor) [_window endEditingFor:_address];
    if (_active != web) [self cancelPermissionPress:nil];
    _active = web;
    for (NSView *view in _views) view.hidden = view != web;
    _notice.hidden = YES;
    [self refresh];
    [self reveal];
}
- (void)allowBrowserMedia:(id)sender {
    if ([_active isKindOfClass:NRChromiumTab.class]) [(NRChromiumTab *)_active answerMediaPermission:YES];
}
- (void)denyBrowserMedia:(id)sender {
    if ([_active isKindOfClass:NRChromiumTab.class]) [(NRChromiumTab *)_active answerMediaPermission:NO];
}
- (void)cancelPermissionPress:(NSNotification *)notification {
    [_permissionDeny cancelPointerPress];
    [_permissionAllow cancelPointerPress];
}
- (void)refresh {
    if (_permissionRow) {
        NSString *message = [_active isKindOfClass:NRChromiumTab.class] ?
            [(NRChromiumTab *)_active mediaPermissionMessage] : nil;
        // Chromium also reports title, loading and history changes. Keep
        // those updates from invalidating the native permission row's layout.
        NSString *label = message ?: @"";
        if (![_permissionLabel.stringValue isEqualToString:label]) {
            [self cancelPermissionPress:nil];
            _permissionLabel.stringValue = label;
        }
        BOOL hidden = !message.length;
        if (_permissionRow.hidden != hidden) _permissionRow.hidden = hidden;
    }
    [_tabs removeAllItems];
    for (NSView<NRPageInfo> *web in _views) {
        NSString *name = web.title.length ? web.title : (web.URL.host ?: @"New tab");
        if (_chromiumDev) name = [NSString stringWithFormat:@"%@ · %@", [web isKindOfClass:NRChromiumTab.class] ? @"Chromium" : @"WebKit", name];
        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:name action:nil keyEquivalent:@""];
        [_tabs.menu addItem:item];
    }
    if (_chromiumDev) {
        [_tabs.menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *diagnostics = [_tabs.menu addItemWithTitle:@"WebRTC Diagnostics" action:@selector(openWebRTCDiagnostics:) keyEquivalent:@"i"];
        diagnostics.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        diagnostics.target = self;
    }
    _address.editable = !(_active && _active == _diagnosticsTab);
    if (_active) [_tabs selectItemAtIndex:[_views indexOfObject:_active]];
    if (!_address.currentEditor || !_address.currentEditor.string.length) _address.stringValue = _active.URL.absoluteString ?: @"";
    _back.enabled = _active.canGoBack;
    [self displayZoom:_active ? lround(_active.pageZoom * 100) : 100];
    WKWebView *webkit = [_active isKindOfClass:WKWebView.class] ? (WKWebView *)_active : nil;
    _shortcut.hidden = !webkit || webkit.URL || webkit.loading ||
        webkit.navigationDelegate != self || [_openers objectForKey:webkit];
    BOOL chromiumBlank = _active != _diagnosticsTab && [_active isKindOfClass:NRChromiumTab.class] &&
        (!_active.URL || [_active.URL.absoluteString isEqual:@"about:blank"]);
    _chromiumStart.hidden = !chromiumBlank;
    // A blank tab belongs to the browser's start page. A new auth popup belongs to its opener.
    if (_shortcut && _active) _active.hidden = !_shortcut.hidden || chromiumBlank;
}
- (void)observeValueForKeyPath:(NSString *)key ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if ([_views containsObject:object]) [self refresh];
}
- (void)switchTab:(id)sender { if (_tabs.indexOfSelectedItem >= 0 && (NSUInteger)_tabs.indexOfSelectedItem < _views.count) [self selectPage:_views[_tabs.indexOfSelectedItem]]; }
- (void)goBack:(id)sender {
    if ([_active isKindOfClass:NRChromiumTab.class]) [(NRChromiumTab *)_active goBack];
    else [(WKWebView *)_active goBack];
}
- (void)reload:(id)sender {
    if (!_active.URL) { [_window makeFirstResponder:_address]; return; }
    if ([_active isKindOfClass:NRChromiumTab.class]) [(NRChromiumTab *)_active reload];
    else [(WKWebView *)_active reload];
}
- (void)navigate:(id)sender {
    NSString *value = [_address.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!value.length) return;
    if (![value containsString:@"://"]) value = [@"https://" stringByAppendingString:value];
    NSURL *url = [NSURL URLWithString:value];
    if (![url.scheme.lowercaseString isEqual:@"https"] || !url.host.length || url.user || url.password) {
        _notice.stringValue = @"Enter an HTTPS website address."; _notice.hidden = NO; return;
    }
    [self focusPage];
    _notice.hidden = YES;
    if ([_active isKindOfClass:NRChromiumTab.class]) {
        [(NRChromiumTab *)_active loadURL:url];
        return;
    }
    WKWebView *previous = (WKWebView *)_active;
    if (_openIntegration && _openIntegration(url)) {
        if (_active != previous && !previous.URL && ![_openers objectForKey:previous]) [self closeTab:previous];
        return;
    }
    // Give a manually entered site its own tab when leaving an integration or sign-in.
    if (previous.navigationDelegate != self || [_openers objectForKey:previous]) [self newWebKitTab:nil];
    [(WKWebView *)_active loadRequest:[NSURLRequest requestWithURL:url]];
    [_window makeFirstResponder:_active];
}
- (WKWebView *)webView:(WKWebView *)web createWebViewWithConfiguration:(WKWebViewConfiguration *)config
    forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    if (action.targetFrame || ![_views containsObject:web]) return nil;
    WKWebView *popup = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:config];
    popup.navigationDelegate = self;
    [_openers setObject:web forKey:popup];
    [self addTab:popup];
    return popup;
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decision {
    NSURL *url = action.request.URL;
    BOOL allowed = [url.scheme.lowercaseString isEqual:@"https"] || [url.absoluteString isEqual:@"about:blank"];
    decision(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if (web == _active && error.code != NSURLErrorCancelled) {
        _notice.stringValue = error.localizedDescription; _notice.hidden = NO;
    }
}
- (void)webView:(WKWebView *)web didStartProvisionalNavigation:(WKNavigation *)nav {
    if (web == _active) { _notice.hidden = YES; web.hidden = NO; _shortcut.hidden = YES; }
}
- (void)webViewDidClose:(WKWebView *)web { [self closeTab:web]; }
- (void)closeActive:(id)sender { [self closePage:_active]; }
- (void)closeTab:(WKWebView *)web { [self closePage:web]; }
- (void)closePage:(NSView<NRPageInfo> *)page {
    if (!page || ![_views containsObject:page]) return;
    if ([page isKindOfClass:NRChromiumTab.class]) {
        NRChromiumTab *tab = (NRChromiumTab *)page;
        tab.stateChanged = nil;
        tab.openPopup = nil;
        tab.pageClosed = nil;
        [tab close];
        [self removePage:page preferred:nil];
        return;
    }
    WKWebView *web = (WKWebView *)page;
    for (NSView *child in _views.copy) {
        if ([child isKindOfClass:WKWebView.class] && [_openers objectForKey:(WKWebView *)child] == web) [self closeTab:(WKWebView *)child];
    }
    WKWebView *parent = [_openers objectForKey:web];
    [_openers removeObjectForKey:web];
    for (NSString *key in @[@"URL", @"title", @"canGoBack"]) [web removeObserver:self forKeyPath:key];
    if (_tabClosed) _tabClosed(web);
    web.UIDelegate = nil; web.navigationDelegate = nil;
    [web stopLoading];
    [self removePage:web preferred:parent];
}
- (void)removePage:(NSView<NRPageInfo> *)web preferred:(NSView<NRPageInfo> *)parent {
    BOOL visible = self.visible;
    [_views removeObject:web];
    [web removeFromSuperview];
    if (_active == web) {
        _active = nil;
        NSView<NRPageInfo> *next = parent ?: _views.lastObject;
        if (next) { [self selectPage:next]; if (!visible) [self collapse]; }
        else [self collapse];
    }
    [self refresh];
}
- (void)invalidate {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (_diagnosticsShortcut) {
        [NSEvent removeMonitor:_diagnosticsShortcut];
        _diagnosticsShortcut = nil;
    }
    [self collapse];
    for (NSView<NRPageInfo> *page in _views.copy) [self closePage:page];
    [_panel removeFromSuperview];
}
@end
