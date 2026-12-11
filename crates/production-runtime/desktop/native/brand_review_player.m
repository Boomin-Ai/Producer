#import <AVFoundation/AVFoundation.h>
#import "brand_review_audio.inc"
#import "brand_review_metrics.h"
#import "brand_review_stats.inc"
#import <QuartzCore/QuartzCore.h>
#import <stdatomic.h>

// The compositor and program mixer sample the same prebuffered player.
@interface NRReviewClip : NSObject
@property(nonatomic,strong) AVPlayer *player;
@property(nonatomic,strong) AVPlayerItemVideoOutput *output;
@property(nonatomic,strong) NSMutableData *pcm;
@property(nonatomic,strong) id lastFrame;
@property(nonatomic,copy) NSArray *counts;
@property(atomic,strong) id statsStrip;
@property(nonatomic,copy) NSURL *url;
@property(nonatomic,copy) NSString *postID;
@property(nonatomic,copy) void (^failed)(void);
@property(nonatomic) BOOL selected;
@end

@implementation NRReviewClip
- (instancetype)initWithID:(NSString *)postID url:(NSURL *)url {
    if ((self = [super init])) {
        _url = url;
        _postID = postID;
        if (url) {
            AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
            item.preferredForwardBufferDuration = 3;
            _output = [[AVPlayerItemVideoOutput alloc] initWithPixelBufferAttributes:@{
                (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA),
                (id)kCVPixelBufferIOSurfacePropertiesKey:@{}, (id)kCVPixelBufferMetalCompatibilityKey:@YES}];
            [item addOutput:_output];
            _pcm = [NSMutableData dataWithLength:sizeof(NRReviewPCM)];
            prepareReviewAudio(item, _pcm);
            _player = [AVPlayer playerWithPlayerItem:item];
            _player.automaticallyWaitsToMinimizeStalling = NO;
            [_player addObserver:self forKeyPath:@"status" options:NSKeyValueObservingOptionInitial|NSKeyValueObservingOptionNew context:NULL];
            [item addObserver:self forKeyPath:@"status" options:NSKeyValueObservingOptionNew context:NULL];
        }
    }
    return self;
}
- (void)observeValueForKeyPath:(NSString *)key ofObject:(id)obj change:(NSDictionary *)change context:(void *)ctx {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self.player.status == AVPlayerStatusFailed || self.player.currentItem.status == AVPlayerItemStatusFailed) {
            if (self.failed) self.failed();
        } else if (self.player.status == AVPlayerStatusReadyToPlay && self.player.currentItem.status == AVPlayerItemStatusReadyToPlay && !self.selected) {
            [self.player prerollAtRate:1 completionHandler:^(__unused BOOL ready) {}];
        }
    });
}
- (void)dealloc {
    [_player removeObserver:self forKeyPath:@"status"];
    [_player.currentItem removeObserver:self forKeyPath:@"status"];
    [_player cancelPendingPrerolls];
    [_player pause];
}
@end

static NSMutableDictionary<NSString *, NRReviewClip *> *pageClips;
static id endObserver;
static BOOL playbackFailed;
static BOOL operatorPaused;
static os_unfair_lock selectionLock = OS_UNFAIR_LOCK_INIT;
static NRReviewClip *selectedClip;
static NRReviewMetrics metrics;
static double selectedAt;
static atomic_uint_fast64_t activeSelection;
uint64_t nr_review_selection(void) { return atomic_load(&activeSelection); }
void nr_review_frame_presented(uint64_t selection, unsigned output) {
    if (!selection || output > 1) return;
    os_unfair_lock_lock(&selectionLock);
    if (selection == metrics.selection && selectedClip) {
        if (!metrics.rendered[output]++)
            metrics.firstFrameMicros[output] = (CACurrentMediaTime() - selectedAt) * 1000000.;
    }
    os_unfair_lock_unlock(&selectionLock);
}
void nr_review_metrics(NRReviewMetrics *out) {
    os_unfair_lock_lock(&selectionLock);
    *out = metrics;
    os_unfair_lock_unlock(&selectionLock);
}

static void selectForProgram(NRReviewClip *clip) {
    os_unfair_lock_lock(&selectionLock);
    selectedClip = clip;
    if (clip) {
        metrics = (NRReviewMetrics){.selection = metrics.selection + 1};
        selectedAt = CACurrentMediaTime();
    }
    atomic_store(&activeSelection, clip ? metrics.selection : 0);
    os_unfair_lock_unlock(&selectionLock);
}
static NRReviewClip *programClip(void) {
    os_unfair_lock_lock(&selectionLock);
    NRReviewClip *clip = selectedClip;
    os_unfair_lock_unlock(&selectionLock);
    return clip;
}
bool nr_review_on_program(void) { return nr_review_selection() != 0; }
CVPixelBufferRef nr_review_copy_frame(double host, CVPixelBufferRef *stats) {
    NRReviewClip *clip = programClip();
    if (!clip.output) return NULL;
    @synchronized (clip.output) {
        CMTime time = [clip.output itemTimeForHostTime:host];
        if (CMTIME_IS_NUMERIC(time) && [clip.output hasNewPixelBufferForItemTime:time]) {
            CVPixelBufferRef frame = [clip.output copyPixelBufferForItemTime:time itemTimeForDisplay:NULL];
            if (frame) clip.lastFrame = CFBridgingRelease(frame);
        }
        id strip = clip.statsStrip;
        if (strip && clip.lastFrame) *stats = CVPixelBufferRetain((__bridge CVPixelBufferRef)strip);
        return clip.lastFrame ? CVPixelBufferRetain((__bridge CVPixelBufferRef)clip.lastFrame) : NULL;
    }
}
void nr_review_mix(float *dest, size_t frames, double host) {
    @autoreleasepool {
        NRReviewClip *clip = programClip();
        if (!clip || clip.player.rate == 0 || !clip.pcm) return;
        CMTime time = [clip.output itemTimeForHostTime:host];
        if (!CMTIME_IS_NUMERIC(time)) return;
        NRReviewPCM *pcm = clip.pcm.mutableBytes;
        if (!os_unfair_lock_trylock(&pcm->lock)) return;
        double rate = pcm->format.mSampleRate;
        double start = CMTimeGetSeconds(time) * rate;
        float peak = 0, volume = clip.player.isMuted ? 0.f : clip.player.volume;
        for (size_t i = 0; i < frames; i++) {
            double pos = start + i * rate / 48000.;
            int64_t j = (int64_t)floor(pos);
            if (j < pcm->first || j + 1 >= pcm->end) continue;
            float frac = pos - j;
            for (unsigned c = 0; c < 2; c++) {
                float a = pcm->stereo[j & (REVIEW_AUDIO_CAPACITY - 1)][c];
                float b = pcm->stereo[(j + 1) & (REVIEW_AUDIO_CAPACITY - 1)][c];
                float sample = (a + (b-a)*frac) * volume;
                peak = fmaxf(peak, fabsf(sample));
                dest[2*i+c] = fminf(1, fmaxf(-1, dest[2*i+c] + sample));
            }
        }
        os_unfair_lock_unlock(&pcm->lock);
        if (peak > .0001f) {
            os_unfair_lock_lock(&selectionLock);
            if (selectedClip == clip) metrics.audibleBlocks++;
            os_unfair_lock_unlock(&selectionLock);
        }
    }
}


static NRReviewClip *clipFor(NSDictionary *post) {
    NSString *postID = post[@"id"];
    NSURL *url = [NSURL URLWithString:post[@"url"] ?: @""];
    if (!url.host.length) url = nil;
    NRReviewClip *clip = pageClips[postID];
    if (!clip || (url && ![clip.url isEqual:url]))
        clip = [[NRReviewClip alloc] initWithID:postID url:url];
    NSArray *counts = post[@"stats"];
    if (counts && ![clip.counts isEqual:counts]) {
        clip.statsStrip = makeReviewStats(counts);
        clip.counts = counts;
    }
    return clip;
}

void nr_review_page(const char *json) {
    NSCAssert(NSThread.isMainThread, @"Review controls run on the main thread");
    NSData *data = [[NSString stringWithUTF8String:json] dataUsingEncoding:NSUTF8StringEncoding];
    NSArray *posts = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    NSMutableDictionary *next = [NSMutableDictionary dictionary];
    for (NSDictionary *post in posts) next[post[@"id"]] = clipFor(post);
    pageClips = next;
}

void nr_review_close(void) {
    NSCAssert(NSThread.isMainThread, @"Review controls run on the main thread");
    NRReviewClip *clip = programClip();
    if (endObserver) {
        [NSNotificationCenter.defaultCenter removeObserver:endObserver];
        endObserver = nil;
    }
    selectForProgram(nil);
    clip.failed = nil;
    [clip.player pause];
    clip.selected = NO;
    [clip.player seekToTime:kCMTimeZero toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL finished) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (finished && !clip.selected && clip.player.status == AVPlayerStatusReadyToPlay)
                [clip.player prerollAtRate:1 completionHandler:^(__unused BOOL ready) {}];
        });
    }];
}

bool nr_review_paused(void) { return operatorPaused; }
void nr_review_toggle_pause(void) {
    NRReviewClip *clip = programClip();
    if (!clip) return;
    operatorPaused = !operatorPaused;
    if (operatorPaused) [clip.player pause];
    else [clip.player playImmediatelyAtRate:1];
}

bool nr_review_failed(void) { return playbackFailed; }

bool nr_review_open(const char *json) {
    NSCAssert(NSThread.isMainThread, @"Review controls run on the main thread");
    NSDictionary *post = [NSJSONSerialization JSONObjectWithData:[[NSString stringWithUTF8String:json]
        dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
    NRReviewClip *clip = clipFor(post);
    AVPlayer *player = clip.player;
    if (!player || player.status == AVPlayerStatusFailed || player.currentItem.status == AVPlayerItemStatusFailed)
        return false;
    nr_review_close();
    playbackFailed = NO;
    operatorPaused = NO;
    clip.selected = YES;
    @synchronized (clip.output) { clip.lastFrame = nil; }
    [player cancelPendingPrerolls];
    selectForProgram(clip);
    uint64_t selection = nr_review_selection();
    clip.failed = ^{
        if (nr_review_selection() == selection) {
            playbackFailed = YES;
            nr_review_close();
        }
    };
    endObserver = [NSNotificationCenter.defaultCenter addObserverForName:AVPlayerItemDidPlayToEndTimeNotification
        object:player.currentItem queue:NSOperationQueue.mainQueue usingBlock:^(__unused NSNotification *note) {
            if (nr_review_selection() == selection) nr_review_close();
        }];
    [player playImmediatelyAtRate:1];
    return true;
}
