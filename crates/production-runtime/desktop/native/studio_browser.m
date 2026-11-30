#import <AppKit/AppKit.h>
#import "studio_browser.h"

static NSButton *button(NSString *symbol, NSString *label, id target, SEL action) {
    NSButton *button = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label]
        target:target action:action];
    button.bezelStyle = NSBezelStyleTexturedRounded;
    button.toolTip = label;
    [button setAccessibilityLabel:label];
    return button;
}

@implementation NRStudioBrowser {
    NSView *_panel, *_pages;
    __weak NSWindow *_window;
    __weak NSResponder *_studioResponder;
    NSStackView *_bar;
    NSPopUpButton *_tabs;
    NSTextField *_address, *_notice;
    NSButton *_back, *_shortcut;
    NSURL *_shortcutURL;
    NSMutableArray<WKWebView *> *_views;
    NSMapTable<WKWebView *, WKWebView *> *_openers;
    WKWebView *_active;
}
- (instancetype)initWithWindow:(NSWindow *)window {
    if (!(self = [super init])) return nil;
    NSView *canvas = window.contentView;
    NSView *host = canvas.superview;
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
    // Rune presents Metal directly into the canvas. Give the browser its own
    // sibling above that surface for both AppKit rendering and hit testing.
    [_panel setAccessibilityElement:YES];
    [_panel setAccessibilityRole:NSAccessibilityGroupRole];
    [_panel setAccessibilityLabel:@"Studio browser panel"];
    [host addSubview:_panel positioned:NSWindowAbove relativeTo:canvas];
    _panel.translatesAutoresizingMaskIntoConstraints = NO;
    NSLayoutConstraint *idealWidth = [_panel.widthAnchor constraintEqualToAnchor:canvas.widthAnchor multiplier:.58];
    idealWidth.priority = NSLayoutPriorityDefaultHigh;
    [NSLayoutConstraint activateConstraints:@[
        [_panel.topAnchor constraintEqualToAnchor:canvas.topAnchor constant:50],
        [_panel.bottomAnchor constraintEqualToAnchor:canvas.bottomAnchor constant:-28],
        [_panel.trailingAnchor constraintEqualToAnchor:canvas.trailingAnchor constant:-6],
        [_panel.widthAnchor constraintLessThanOrEqualToAnchor:canvas.widthAnchor constant:-12],
        [_panel.widthAnchor constraintGreaterThanOrEqualToConstant:365],
        [_panel.widthAnchor constraintLessThanOrEqualToConstant:920], idealWidth
    ]];

    _tabs = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    _tabs.target = self; _tabs.action = @selector(switchTab:);
    [_tabs setAccessibilityLabel:@"Browser tabs"];
    _back = button(@"chevron.left", @"Back", self, @selector(goBack:));
    _address = [NSTextField new];
    _address.placeholderString = @"Enter a website";
    [_address setAccessibilityLabel:@"Website address"];
    _address.target = self; _address.action = @selector(navigate:);
    _address.cell.usesSingleLineMode = YES;
    _bar = [NSStackView stackViewWithViews:@[_tabs,
        button(@"plus", @"New tab", self, @selector(newTab:)),
        button(@"xmark", @"Close tab", self, @selector(closeActive:)),
        button(@"sidebar.right", @"Collapse browser", self, @selector(hide:))]];
    NSStackView *navigation = [NSStackView stackViewWithViews:@[_back,
        button(@"arrow.clockwise", @"Reload page", self, @selector(reload:)), _address]];
    _pages = [NSView new];
    _notice = [NSTextField wrappingLabelWithString:@""];
    _notice.hidden = YES;
    NSStackView *stack = [NSStackView stackViewWithViews:@[_bar, navigation, _notice, _pages]];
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
    [_tabs setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_address setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(hostClosed:)
        name:NSWindowWillCloseNotification object:window];
    return self;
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
    WKWebView *blank = _active;
    if (_openIntegration && _openIntegration(_shortcutURL) && blank != _active && !blank.URL)
        [self closeTab:blank];
}
- (void)showTabOrPopup:(WKWebView *)web {
    // Reopening People during an unfinished sign-in returns to the provider tab.
    for (WKWebView *candidate in _views.reverseObjectEnumerator) {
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
    [_window makeFirstResponder:_active.URL ? (NSResponder *)_active : _address];
}
- (void)collapse {
    if (!self.visible) return;
    [_window makeFirstResponder:_studioResponder ?: _window.contentView];
    _panel.hidden = YES;
}
- (void)hide:(id)sender { [self collapse]; }
- (void)newTab:(id)sender {
    WKWebView *web = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:[WKWebViewConfiguration new]];
    web.navigationDelegate = self;
    [self addTab:web];
}
- (void)addTab:(WKWebView *)web {
    web.UIDelegate = self;
    web.frame = _pages.bounds;
    web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [_pages addSubview:web positioned:NSWindowBelow relativeTo:_shortcut];
    [_views addObject:web];
    for (NSString *key in @[@"URL", @"title", @"canGoBack"]) [web addObserver:self forKeyPath:key options:0 context:NULL];
    [self showTab:web];
}
- (void)showTab:(WKWebView *)web {
    if (![_views containsObject:web]) return;
    if (_address.currentEditor) [_window endEditingFor:_address];
    _active = web;
    for (WKWebView *view in _views) view.hidden = view != web;
    _notice.hidden = YES;
    [self refresh];
    [self reveal];
}
- (void)refresh {
    [_tabs removeAllItems];
    for (WKWebView *web in _views) {
        NSString *name = web.title.length ? web.title : (web.URL.host ?: @"New tab");
        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:name action:nil keyEquivalent:@""];
        [_tabs.menu addItem:item];
    }
    if (_active) [_tabs selectItemAtIndex:[_views indexOfObject:_active]];
    if (!_address.currentEditor || !_address.currentEditor.string.length) _address.stringValue = _active.URL.absoluteString ?: @"";
    _back.enabled = _active.canGoBack;
    _shortcut.hidden = !_active || _active.URL || _active.loading ||
        _active.navigationDelegate != self || [_openers objectForKey:_active];
    // A blank tab belongs to the browser's start page. A new auth popup belongs to its opener.
    if (_shortcut && _active) _active.hidden = !_shortcut.hidden;
}
- (void)observeValueForKeyPath:(NSString *)key ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if ([_views containsObject:object]) [self refresh];
}
- (void)switchTab:(id)sender { [self showTab:_views[_tabs.indexOfSelectedItem]]; }
- (void)goBack:(id)sender { [_active goBack]; }
- (void)reload:(id)sender { if (_active.URL) [_active reload]; else [_window makeFirstResponder:_address]; }
- (void)navigate:(id)sender {
    NSString *value = [_address.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!value.length) return;
    if (![value containsString:@"://"]) value = [@"https://" stringByAppendingString:value];
    NSURL *url = [NSURL URLWithString:value];
    if (![url.scheme.lowercaseString isEqual:@"https"] || !url.host.length || url.user || url.password) {
        _notice.stringValue = @"Enter an HTTPS website address."; _notice.hidden = NO; return;
    }
    [_window makeFirstResponder:_active];
    _notice.hidden = YES;
    WKWebView *previous = _active;
    if (_openIntegration && _openIntegration(url)) {
        if (_active != previous && !previous.URL && ![_openers objectForKey:previous]) [self closeTab:previous];
        return;
    }
    // Give a manually entered site its own tab when leaving an integration or sign-in.
    if (_active.navigationDelegate != self || [_openers objectForKey:_active]) [self newTab:nil];
    [_active loadRequest:[NSURLRequest requestWithURL:url]];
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
- (void)closeActive:(id)sender { [self closeTab:_active]; }
- (void)closeTab:(WKWebView *)web {
    if (!web || ![_views containsObject:web]) return;
    BOOL visible = self.visible;
    for (WKWebView *child in _views.copy) if ([_openers objectForKey:child] == web) [self closeTab:child];
    WKWebView *parent = [_openers objectForKey:web];
    [_openers removeObjectForKey:web];
    for (NSString *key in @[@"URL", @"title", @"canGoBack"]) [web removeObserver:self forKeyPath:key];
    [_views removeObject:web];
    if (_tabClosed) _tabClosed(web);
    web.UIDelegate = nil; web.navigationDelegate = nil;
    [web stopLoading]; [web removeFromSuperview];
    if (_active == web) {
        _active = nil;
        WKWebView *next = parent ?: _views.lastObject;
        if (next) { [self showTab:next]; if (!visible) [self collapse]; }
        else [self collapse];
    }
    [self refresh];
}
- (void)invalidate {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self collapse];
    for (WKWebView *web in _views.copy) [self closeTab:web];
    [_panel removeFromSuperview];
}
@end
