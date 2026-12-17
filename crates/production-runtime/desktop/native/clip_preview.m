// Local saved-clip audition. Neither the audio nor the pixel buffers enter the room.
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>

@interface NRInlineReplayPlayer : NSObject
@property(nonatomic, strong) AVPlayer *player;
@property(nonatomic, strong) AVPlayerItemVideoOutput *video;
@property(nonatomic, strong) id observer;
@property(atomic) BOOL ended;
@end

@implementation NRInlineReplayPlayer
- (void)dealloc {
    if (_observer) [[NSNotificationCenter defaultCenter] removeObserver:_observer];
    [_player pause];
}
@end

void *nr_clip_preview_open(const char *path, int64_t start, int64_t end) {
    @autoreleasepool {
        NSString *file = [NSString stringWithUTF8String:path];
        if (!file || ![file isAbsolutePath] || end <= start) return NULL;
        AVPlayerItem *item = [AVPlayerItem playerItemWithURL:[NSURL fileURLWithPath:file]];
        NRInlineReplayPlayer *preview = [NRInlineReplayPlayer new];
        preview.video = [[AVPlayerItemVideoOutput alloc] initWithPixelBufferAttributes:@{
            (id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
            (id)kCVPixelBufferMetalCompatibilityKey: @YES,
            (id)kCVPixelBufferIOSurfacePropertiesKey: @{}
        }];
        [item addOutput:preview.video];
        item.forwardPlaybackEndTime = CMTimeMake(end, 1000);
        __weak NRInlineReplayPlayer *weak = preview;
        preview.observer = [[NSNotificationCenter defaultCenter]
            addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:item
            queue:nil usingBlock:^(NSNotification *note) { (void)note; weak.ended = YES; }];
        preview.player = [AVPlayer playerWithPlayerItem:item];
        preview.player.allowsExternalPlayback = NO;
        preview.player.actionAtItemEnd = AVPlayerActionAtItemEndPause;
        if (start > 0) [preview.player seekToTime:CMTimeMake(start, 1000)
            toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
        [preview.player play];
        return (__bridge_retained void *)preview;
    }
}

void nr_clip_preview_pause(void *handle, bool pause) {
    NRInlineReplayPlayer *preview = (__bridge NRInlineReplayPlayer *)handle;
    if (pause) [preview.player pause];
    else [preview.player play];
}

// Return the newest frame for the audio clock. Caller owns the returned retain.
int nr_clip_preview_poll(void *handle, void **pixel, int64_t *millis) {
    @autoreleasepool {
        NRInlineReplayPlayer *preview = (__bridge NRInlineReplayPlayer *)handle;
        AVPlayer *player = preview.player;
        if (player.status == AVPlayerStatusFailed ||
            player.currentItem.status == AVPlayerItemStatusFailed) return -1;
        if (preview.ended) return 1;
        CMTime position = player.currentTime;
        if (CMTIME_IS_NUMERIC(position)) *millis = CMTimeConvertScale(position, 1000, kCMTimeRoundingMethod_Default).value;
        CMTime t = [preview.video itemTimeForHostTime:CACurrentMediaTime()];
        if (CMTIME_IS_NUMERIC(t) && [preview.video hasNewPixelBufferForItemTime:t])
            *pixel = [preview.video copyPixelBufferForItemTime:t itemTimeForDisplay:NULL];
        return 0;
    }
}

void nr_clip_preview_close(void *handle) {
    NRInlineReplayPlayer *preview = (__bridge_transfer NRInlineReplayPlayer *)handle;
    [preview.player pause];
    [preview.player replaceCurrentItemWithPlayerItem:nil];
}
