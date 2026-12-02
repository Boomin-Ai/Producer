extern const char *nr_discord_capture_script(void);
extern void nr_discord_select_tab(int32_t tab);
extern void nr_discord_close_tab(int32_t tab);
extern bool nr_discord_tab_on_stage(int32_t tab);
extern size_t nr_discord_capture_selection(int32_t tab, uint8_t *bytes, size_t capacity);
extern bool nr_discord_capture_result(int32_t tab, const void *bytes, size_t length);

static BOOL discordOrigin(NSURL *url) {
    return [url.scheme isEqualToString:@"https"] && [url.host isEqualToString:@"discord.com"]
        && (!url.port || url.port.intValue == 443) && !url.user && !url.password;
}

static BOOL discordChannel(NSURL *url) {
    return discordOrigin(url) && [url.path rangeOfString:@"^/channels/[0-9]{16,22}/[0-9]{16,22}(/|$)"
        options:NSRegularExpressionSearch].location != NSNotFound;
}

static BOOL handleDiscordResult(NRChromiumTab *tab, int id, int success, const void *result, size_t length) {
    if (id != tab.discordRequest) return NO;
    tab.discordRequest = 0;
    tab.discordBootstrapped = success && !tab.closed && tab.discordTimer && discordChannel(tab.URL)
        && nr_discord_capture_result(tab.discordTabID, result, length);
    return YES;
}

static void prepareDiscord(NRChromiumTab *tab) {
    if (!tab.browser || tab.discordTabID || tab.diagnosticsOnly || !observeScripts(tab)) return;
    tab.discordTabID = tab.browser->get_identifier(tab.browser);
    NSString *script = [NSString stringWithUTF8String:nr_discord_capture_script()];
    if (script) browserMethod(tab, @"Page.addScriptToEvaluateOnNewDocument", @{@"source":script});
}

static void stopDiscordChannel(NRChromiumTab *tab) {
    if (!tab.discordTimer) return;
    [tab.discordTimer invalidate];
    tab.discordTimer = nil;
    tab.discordRequest = 0;
    tab.discordBootstrapped = NO;
    tab.discordStaged = NO;
    if (tab.discordTabID) nr_discord_close_tab(tab.discordTabID);
    [tab setGuestOnStage:NO];
}

static void captureDiscord(NRChromiumTab *tab) {
    if (!tab || !tab.browser || tab.closed || !discordChannel(tab.URL)) return;
    BOOL selected = nr_discord_tab_on_stage(tab.discordTabID);
    if (tab.discordStaged != selected) {
        tab.discordStaged = selected;
        [tab setGuestOnStage:selected];
    }
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    if (tab.discordRequest && now - tab.discordSentAt < 1.) return;
    uint8_t bytes[128];
    size_t length = nr_discord_capture_selection(tab.discordTabID, bytes, sizeof(bytes));
    if (!length) return;
    if (!selected && now - tab.discordSentAt < 0.24) return;
    NSString *args = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
    NSString *boot = tab.discordBootstrapped ? @"" : [NSString stringWithUTF8String:nr_discord_capture_script()];
    NSString *expression = [NSString stringWithFormat:
        @"(() => { if (location.origin !== 'https://discord.com') return null; %@\n"
         "return globalThis.__producerDiscordGuests?.(...%@) ?? null; })()", boot, args];
    tab.discordRequest = browserMethod(tab, @"Runtime.evaluate",
        @{@"expression":expression, @"returnByValue":@YES, @"silent":@YES});
    tab.discordSentAt = now;
}

static void syncDiscordChannel(NRChromiumTab *tab) {
    if (tab.closed || !discordChannel(tab.URL)) { stopDiscordChannel(tab); return; }
    prepareDiscord(tab);
    if (!tab.discordTabID || tab.discordTimer) return;
    nr_discord_select_tab(tab.discordTabID);
    __weak NRChromiumTab *weak = tab;
    tab.discordTimer = [NSTimer timerWithTimeInterval:1.0/15.0 repeats:YES block:^(__unused NSTimer *timer) {
        captureDiscord(weak);
    }];
    [NSRunLoop.mainRunLoop addTimer:tab.discordTimer forMode:NSRunLoopCommonModes];
    [NSRunLoop.mainRunLoop addTimer:tab.discordTimer forMode:NSEventTrackingRunLoopMode];
    captureDiscord(tab);
}
