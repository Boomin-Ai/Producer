#import <AppKit/AppKit.h>
#import "studio_browser.h"
#import "chromium_tab.h"
#import "chromium_camera.h"
#import <math.h>

@interface NRBrowserButton : NSButton
- (void)cancelPointerPress;
@end

@implementation NRBrowserButton {
    BOOL _pointerDown;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)cancelPointerPress {
    if (!_pointerDown) return;
    _pointerDown = NO;
    [self highlight:NO];
}
- (BOOL)containsPointer:(NSEvent *)event {
    if (event.window != self.window || !self.enabled || self.isHiddenOrHasHiddenAncestor) return NO;
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    return NSPointInRect(point, NSIntersectionRect(self.bounds, self.visibleRect));
}
- (void)mouseDown:(NSEvent *)event {
    [self cancelPointerPress];
    if ((event.modifierFlags & NSEventModifierFlagCommand) || ![self containsPointer:event]) return;
    // Keep the press in AppKit's normal dispatch loop while CEF pumps events.
    // A release over the same visible control commits the button's action.
    _pointerDown = YES;
    [self highlight:YES];
}
- (void)mouseDragged:(NSEvent *)event {
    if (_pointerDown && ![self containsPointer:event]) [self cancelPointerPress];
}
- (void)mouseUp:(NSEvent *)event {
    if (!_pointerDown) return;
    BOOL accepted = [self containsPointer:event];
    [self cancelPointerPress];
    if (accepted) [self sendAction:self.action to:self.target];
}
@end

static NRBrowserButton *button(NSString *symbol, NSString *label, id target, SEL action) {
    NRBrowserButton *control = [NRBrowserButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label]
        target:target action:action];
    control.bezelStyle = NSBezelStyleTexturedRounded;
    control.toolTip = label;
    [control setAccessibilityLabel:label];
    return control;
}

static NRBrowserButton *permissionButton(NSString *title, NSString *identifier, id target, SEL action) {
    NRBrowserButton *control = [[NRBrowserButton alloc] initWithFrame:NSZeroRect];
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

@interface NRBrowserPanel : NSView
@property(nonatomic,getter=isPresented) BOOL presented;
@end

@implementation NRBrowserPanel
- (NSView *)hitTest:(NSPoint)point { return _presented ? [super hitTest:point] : nil; }
- (BOOL)isAccessibilityElement { return _presented && [super isAccessibilityElement]; }
- (NSArray *)accessibilityChildren { return _presented ? [super accessibilityChildren] : @[]; }
@end

@implementation NRStudioBrowser {
    NRBrowserPanel *_panel;
    NSView *_pages;
    __weak NSWindow *_window;
    __weak NSResponder *_studioResponder;
    NSStackView *_bar, *_permissionRow, *_tabs;
    NSScrollView *_tabScroll;
    NSMutableArray<NRBrowserButton *> *_tabButtons;
    NSTextField *_permissionLabel;
    NRBrowserButton *_permissionDeny, *_permissionAllow;
    NSTextField *_address, *_notice, *_cameraNotice;
    NSButton *_back, *_zoomOut, *_zoomIn, *_zoomReset, *_maximize, *_close;
    NRBrowserResizeHandle *_resizeHandle;
    NSArray<NSLayoutConstraint *> *_normalBounds, *_expandedBounds;
    NSLayoutConstraint *_preferredWidth, *_defaultWidthLimit;
    __weak NSView *_canvas;
    BOOL _maximized, _customWidth;
    NSMutableArray<NRChromiumTab *> *_views;
    NSStackView *_chromiumStart;
    id _diagnosticsShortcut;
    __weak NRChromiumTab *_diagnosticsTab;
    NSMapTable<NRChromiumTab *, NRChromiumTab *> *_openers;
    NRChromiumTab *_active;
}
- (instancetype)initWithWindow:(NSWindow *)window {
    if (!(self = [super init])) return nil;
    NSView *canvas = window.contentView;
    // NSWindow routes content events through its contentView. A visible peer
    // on the private title/frame view can sit above Rune without receiving them.
    NSView *host = canvas;
    if (!host) return nil;
    _window = window;
    _views = [NSMutableArray array];
    _openers = [NSMapTable weakToWeakObjectsMapTable];
    _panel = [NRBrowserPanel new];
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
    [host addSubview:_panel positioned:NSWindowAbove relativeTo:nil];
    // Place the browser above Rune's Metal drawable and in the hit-test tree.
    _panel.layer.zPosition = 1;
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

    _tabs = [NSStackView stackViewWithViews:@[]];
    _tabs.spacing = 4;
    _tabButtons = [NSMutableArray array];
    _tabScroll = [NSScrollView new];
    _tabScroll.drawsBackground = NO;
    _tabScroll.hasHorizontalScroller = YES;
    _tabScroll.autohidesScrollers = YES;
    _tabScroll.scrollerStyle = NSScrollerStyleOverlay;
    _tabScroll.documentView = _tabs;
    [_tabScroll setAccessibilityLabel:@"Browser tabs"];
    [_tabScroll.heightAnchor constraintEqualToConstant:28].active = YES;
    [_tabScroll.widthAnchor constraintGreaterThanOrEqualToConstant:48].active = YES;
    _back = button(@"chevron.left", @"Back", self, @selector(goBack:));
    _address = [NSTextField new];
    _address.placeholderString = @"Enter a website";
    [_address setAccessibilityLabel:@"Website address"];
    _address.target = self; _address.action = @selector(navigate:);
    _address.cell.usesSingleLineMode = YES;
    _maximize = button(@"arrow.up.left.and.arrow.down.right", @"Maximize browser", self, @selector(toggleMaximize:));
    _close = button(@"xmark", @"Close tab", self, @selector(closeActive:));
    _bar = [NSStackView stackViewWithViews:@[_tabScroll,
        button(@"plus", @"New tab", self, @selector(newTab:)), [NRCameraPicker button], _close,
        _maximize, button(@"sidebar.right", @"Collapse browser", self, @selector(hide:))]];
    _zoomOut = button(@"minus.magnifyingglass", @"Zoom out", self, @selector(changeZoom:));
    _zoomIn = button(@"plus.magnifyingglass", @"Zoom in", self, @selector(changeZoom:));
    _zoomReset = [NRBrowserButton buttonWithTitle:@"100%" target:self action:@selector(changeZoom:)];
    _zoomReset.bezelStyle = NSBezelStyleTexturedRounded;
    _zoomReset.toolTip = @"Reset page zoom";
    [_zoomReset setAccessibilityLabel:_zoomReset.toolTip];
    NSStackView *navigation = [NSStackView stackViewWithViews:@[_back,
        button(@"arrow.clockwise", @"Reload page", self, @selector(reload:)), _address, _zoomOut, _zoomReset, _zoomIn]];
    _pages = [NSView new];
    {
        _chromiumStart = [NSStackView stackViewWithViews:@[
            [NRBrowserButton buttonWithTitle:@"Open Monkey" target:self action:@selector(openChromiumMonkey:)],
            [NRBrowserButton buttonWithTitle:@"Open Discord" target:self action:@selector(openChromiumDiscord:)]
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
    _cameraNotice = [NSTextField wrappingLabelWithString:@""];
    _cameraNotice.textColor = NSColor.systemYellowColor;
    _cameraNotice.hidden = YES;
    NSStackView *stack = [NSStackView stackViewWithViews:@[_bar, navigation, _notice, _cameraNotice, _pages]];
    {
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
        [_cameraNotice.widthAnchor constraintEqualToAnchor:_bar.widthAnchor],
        [_pages.widthAnchor constraintEqualToAnchor:_bar.widthAnchor]
    ]];
    _resizeHandle = [NRBrowserResizeHandle new];
    [_resizeHandle setAccessibilityElement:YES];
    [_resizeHandle setAccessibilityRole:NSAccessibilitySplitterRole];
    [_resizeHandle setAccessibilityLabel:@"Browser panel width"];
    __weak NRStudioBrowser *weakBrowser = self;
    if ([NSBundle.mainBundle.bundleIdentifier isEqualToString:@"ai.boomin.producer.chromium-dev"]) {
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
    [_tabScroll setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_address setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_tabScroll setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_address setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(hostClosed:)
        name:NSWindowWillCloseNotification object:window];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cancelPermissionPress:)
        name:NSWindowDidResignKeyNotification object:window];
    return self;
}
- (void)resizeBy:(CGFloat)delta {
    if (_maximized || delta == 0) return;
    _defaultWidthLimit.active = NO;
    _defaultWidthLimit = nil;
    CGFloat maximum = MAX(0, NSWidth(_canvas.bounds) - 12);
    CGFloat current = _customWidth ? _preferredWidth.constant : NSWidth(_panel.frame);
    CGFloat width = MIN(maximum, MAX(MIN(365, maximum), current + delta));
    if (!_customWidth) {
        _preferredWidth.active = NO;
        _preferredWidth = [_panel.widthAnchor constraintEqualToConstant:current];
        _preferredWidth.priority = NSLayoutPriorityDefaultHigh;
        _preferredWidth.active = YES;
        _customWidth = YES;
    }
    // Updating an existing constraint lets AppKit coalesce drag events.
    _preferredWidth.constant = width;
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
- (BOOL)visible { return _panel.isPresented && _panel.superview != nil; }
- (void)showTabOrPopup:(NRChromiumTab *)tab {
    for (NRChromiumTab *candidate in _views.reverseObjectEnumerator) {
        for (NRChromiumTab *page = candidate; page; page = [_openers objectForKey:page]) {
            if (page == tab) { [self showTab:candidate]; return; }
        }
    }
}
- (void)hostClosed:(NSNotification *)note { [self invalidate]; }
- (void)reveal {
    if (!_active) { [self newTab:nil]; return; }
    if (!self.visible) _studioResponder = _window.firstResponder;
    _panel.presented = YES;
    [self refresh];
    [_panel.superview layoutSubtreeIfNeeded];
    if (!_active.URL || [_active.URL.absoluteString isEqual:@"about:blank"]) [_window makeFirstResponder:_address];
    else [self focusPage];
}
- (void)focusPage { [_active focusContents]; }
- (void)collapse {
    if (!self.visible) return;
    [self cancelPermissionPress:nil];
    [_window makeFirstResponder:_studioResponder ?: _window.contentView];
    _panel.presented = NO;
    [self refresh];
}
- (void)hide:(id)sender { [self collapse]; }
- (void)openChromiumMonkey:(id)sender {
    NSURL *url = [NSURL URLWithString:@"https://www.monkey.app/home"];
    NRChromiumTab *previous = _active;
    if (_openIntegration && _openIntegration(url)) {
        if (previous != _active && [previous.URL.absoluteString isEqualToString:@"about:blank"]) [self closeTab:previous];
        return;
    }
    [_active loadURL:url];
    [self focusPage];
}
- (void)openChromiumDiscord:(id)sender {
    [_active loadURL:[NSURL URLWithString:@"https://discord.com/app"]];
    [self focusPage];
}
- (void)openWebRTCDiagnostics:(id)sender {
    if (_diagnosticsTab && [_views containsObject:_diagnosticsTab]) {
        [self selectPage:_diagnosticsTab];
        return;
    }
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab webRTCDiagnosticsTabWithError:&error];
    if (tab) {
        _diagnosticsTab = tab;
        [self addTab:tab];
    } else {
        _notice.stringValue = error.localizedDescription ?: @"Chromium diagnostics could not open.";
        _notice.hidden = NO;
    }
}
- (void)newTab:(id)sender {
    NSError *error = nil;
    NRChromiumTab *tab = [NRChromiumTab tabWithError:&error];
    if (!tab) {
        if (!self.visible) _studioResponder = _window.firstResponder;
        _panel.presented = YES;
        [self refresh];
        _notice.stringValue = error.localizedDescription ?: @"Chromium could not start.";
        _notice.hidden = NO;
        return;
    }
    BOOL firstPage = _views.count == 0;
    [self addTab:tab];
    if (firstPage) {
        NSString *probe = NSProcessInfo.processInfo.environment[@"PRODUCER_CHROMIUM_TEST_URL"];
        NSURL *url = probe ? [NSURL URLWithString:probe] : nil;
        if ([url.scheme isEqual:@"http"] && [url.host isEqual:@"127.0.0.1"] && !url.user && !url.password)
            [tab loadURL:url];
    }
}
- (void)addTab:(NRChromiumTab *)tab {
    __weak NRStudioBrowser *browser = self;
    __weak NRChromiumTab *page = tab;
    tab.stateChanged = ^{ [browser refresh]; };
    tab.openPopup = ^(NRChromiumTab *popup) {
        NRStudioBrowser *panel = browser;
        NRChromiumTab *opener = page;
        if (panel && opener) [panel->_openers setObject:opener forKey:popup];
        [panel addTab:popup];
    };
    tab.pageClosed = ^{ [browser closeTab:page]; };
    tab.frame = _pages.bounds;
    tab.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    tab.wantsLayer = YES;
    tab.hidden = YES;
    [_pages addSubview:tab positioned:NSWindowBelow relativeTo:_chromiumStart];
    [_views addObject:tab];
    [self selectPage:tab];
}
- (void)showTab:(NRChromiumTab *)tab { [self selectPage:tab]; }
- (void)selectPage:(NRChromiumTab *)tab {
    if (![_views containsObject:tab]) return;
    if (_address.currentEditor) [_window endEditingFor:_address];
    if (_active != tab) [self cancelPermissionPress:nil];
    _active = tab;
    _notice.hidden = YES;
    [self reveal];
    NSUInteger index = [_views indexOfObject:tab];
    if (index < _tabButtons.count) [_tabButtons[index] scrollRectToVisible:_tabButtons[index].bounds];
}
- (void)allowBrowserMedia:(id)sender { [_active answerMediaPermission:YES]; }
- (void)denyBrowserMedia:(id)sender { [_active answerMediaPermission:NO]; }
- (void)cancelPermissionPress:(NSNotification *)notification {
    [_permissionDeny cancelPointerPress];
    [_permissionAllow cancelPointerPress];
}
static NSString *tabTitle(NRChromiumTab *tab) {
    NSString *host = tab.URL.host.lowercaseString;
    if (tab.diagnosticsOnly) return tab.title.length ? tab.title : @"WebRTC";
    if ([host isEqualToString:@"discord.com"]) {
        NSArray<NSString *> *parts = [tab.title componentsSeparatedByString:@" | "];
        return parts.count > 1 ? [@"Discord · " stringByAppendingString:parts[1]] : @"Discord";
    }
    if ([host isEqualToString:@"www.monkey.app"] || [host isEqualToString:@"monkey.app"]) return @"Monkey";
    if (!tab.URL || [tab.URL.absoluteString isEqualToString:@"about:blank"]) return @"New tab";
    return tab.title.length ? tab.title : (host ?: @"New tab");
}
- (void)refreshTabs {
    while (_tabButtons.count > _views.count) {
        [_tabButtons.lastObject removeFromSuperview];
        [_tabButtons removeLastObject];
    }
    while (_tabButtons.count < _views.count) {
        NRBrowserButton *tab = [NRBrowserButton buttonWithTitle:@"" target:self action:@selector(switchTab:)];
        tab.bordered = NO;
        tab.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
        tab.cell.lineBreakMode = NSLineBreakByTruncatingTail;
        tab.wantsLayer = YES;
        tab.layer.cornerRadius = 5;
        [tab.widthAnchor constraintGreaterThanOrEqualToConstant:72].active = YES;
        [tab.widthAnchor constraintLessThanOrEqualToConstant:144].active = YES;
        [tab.heightAnchor constraintEqualToConstant:24].active = YES;
        [_tabs addArrangedSubview:tab];
        [_tabButtons addObject:tab];
    }
    for (NSUInteger index = 0; index < _views.count; ++index) {
        NRChromiumTab *page = _views[index];
        NRBrowserButton *tab = _tabButtons[index];
        NSString *label = tabTitle(page);
        if (![tab.title isEqual:label]) {
            tab.title = label;
            tab.toolTip = page.title.length ? page.title : label;
            [tab setAccessibilityLabel:label];
        }
        BOOL active = page == _active;
        tab.tag = index;
        tab.layer.backgroundColor = [NSColor colorWithWhite:1 alpha:active ? .13 : 0.].CGColor;
        [tab setAccessibilityValue:@(active)];
    }
    _tabs.frame = NSMakeRect(0, 0, MAX(1, _tabs.fittingSize.width), 26);
}
- (void)refresh {
    NSString *message = _active.mediaPermissionMessage;
    // Loading, titles and history updates should not interrupt a permission click.
    NSString *label = message ?: @"";
    if (![_permissionLabel.stringValue isEqualToString:label]) {
        [self cancelPermissionPress:nil];
        _permissionLabel.stringValue = label;
    }
    BOOL hidden = !message.length;
    if (_permissionRow.hidden != hidden) _permissionRow.hidden = hidden;
    NSString *cameraNotice = _active.cameraWarning ?: @"";
    if (![_cameraNotice.stringValue isEqualToString:cameraNotice]) {
        _cameraNotice.stringValue = cameraNotice;
        _cameraNotice.hidden = !cameraNotice.length;
    }
    [self refreshTabs];

    _address.editable = !(_active && _active == _diagnosticsTab);
    if (!_address.currentEditor || !_address.currentEditor.string.length) {
        NSString *value = _active.URL.absoluteString ?: @"";
        _address.stringValue = [value isEqualToString:@"about:blank"] ? @"" : value;
    }
    _back.enabled = _active.canGoBack;
    _close.enabled = _active != nil;
    NSString *closeLabel = _active.hasStagedGuests ? @"Hide browser while guests are on stage" : @"Close tab";
    if (![_close.toolTip isEqualToString:closeLabel]) {
        _close.toolTip = closeLabel;
        [_close setAccessibilityLabel:closeLabel];
    }
    [self displayZoom:_active ? lround(_active.pageZoom * 100) : 100];
    BOOL blank = _active && _active != _diagnosticsTab && ![_openers objectForKey:_active] &&
        (!_active.URL || [_active.URL.absoluteString isEqualToString:@"about:blank"]);
    _chromiumStart.hidden = !blank;
    BOOL presented = _panel.isPresented;
    BOOL keepingMedia = NO;
    for (NRChromiumTab *tab in _views) {
        BOOL staged = tab.hasStagedGuests;
        keepingMedia |= staged;
        [tab present:(presented && tab == _active && !blank) keepMedia:staged];
    }
    float opacity = presented ? 1.f : 0.f;
    if (_panel.layer.opacity != opacity) _panel.layer.opacity = opacity;
    BOOL panelHidden = !presented && !keepingMedia;
    if (_panel.hidden != panelHidden) _panel.hidden = panelHidden;
}
- (void)switchTab:(NSButton *)sender {
    if ((NSUInteger)sender.tag < _views.count) [self selectPage:_views[sender.tag]];
}
- (void)goBack:(id)sender { [_active goBack]; }
- (void)reload:(id)sender {
    if (!_active.URL) { [_window makeFirstResponder:_address]; return; }
    [_active reload];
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
    NRChromiumTab *previous = _active;
    if (_openIntegration && _openIntegration(url)) {
        if (previous != _active && [previous.URL.absoluteString isEqualToString:@"about:blank"]) [self closeTab:previous];
    } else {
        [_active loadURL:url];
    }
}
- (void)closeActive:(id)sender {
    if (_active.hasStagedGuests) [self collapse];
    else [self closeTab:_active];
}
- (void)closeTab:(NRChromiumTab *)tab {
    if (!tab || ![_views containsObject:tab]) return;
    for (NRChromiumTab *child in _views.copy) {
        if ([_openers objectForKey:child] == tab) [self closeTab:child];
    }
    NRChromiumTab *opener = [_openers objectForKey:tab];
    [_openers removeObjectForKey:tab];
    tab.stateChanged = nil;
    tab.openPopup = nil;
    tab.pageClosed = nil;
    [tab close];
    if (_tabClosed) _tabClosed(tab);
    BOOL visible = self.visible;
    [_views removeObject:tab];
    [tab removeFromSuperview];
    if (_active == tab) {
        _active = nil;
        NRChromiumTab *next = opener ?: _views.lastObject;
        if (next) [self selectPage:next];
        if (!next || !visible) [self collapse];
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
    for (NRChromiumTab *page in _views.copy) [self closeTab:page];
    [_panel removeFromSuperview];
}
@end
