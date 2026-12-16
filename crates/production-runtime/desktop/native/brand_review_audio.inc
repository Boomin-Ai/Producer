// AVFoundation renders audio ahead of the playhead. Keep a short, time-indexed
// PCM window so the program mixer can sample it on its own 48 kHz host clock.
#import <MediaToolbox/MediaToolbox.h>
#import <os/lock.h>

#define REVIEW_AUDIO_CAPACITY 131072
typedef struct {
    os_unfair_lock lock;
    AudioStreamBasicDescription format;
    int64_t first, end;
    float stereo[REVIEW_AUDIO_CAPACITY][2];
} NRReviewPCM;

static void reviewTapInit(MTAudioProcessingTapRef tap, void *client, void **storage) {
    *storage = client;
}
static void reviewTapFinalize(MTAudioProcessingTapRef tap) {
    CFRelease(MTAudioProcessingTapGetStorage(tap));
}
static void reviewTapPrepare(MTAudioProcessingTapRef tap, CMItemCount maxFrames, const AudioStreamBasicDescription *format) {
    NSMutableData *data = (__bridge NSMutableData *)MTAudioProcessingTapGetStorage(tap);
    NRReviewPCM *pcm = data.mutableBytes;
    os_unfair_lock_lock(&pcm->lock);
    pcm->format = *format;
    pcm->first = pcm->end = 0;
    os_unfair_lock_unlock(&pcm->lock);
}
static void reviewTapProcess(MTAudioProcessingTapRef tap, CMItemCount count, MTAudioProcessingTapFlags flags,
                             AudioBufferList *audio, CMItemCount *produced, MTAudioProcessingTapFlags *outputFlags) {
    CMTimeRange range;
    if (MTAudioProcessingTapGetSourceAudio(tap, count, audio, outputFlags, &range, produced) != noErr ||
        *produced <= 0 || !CMTIME_IS_NUMERIC(range.start)) return;
    NSMutableData *data = (__bridge NSMutableData *)MTAudioProcessingTapGetStorage(tap);
    NRReviewPCM *pcm = data.mutableBytes;
    if (!os_unfair_lock_trylock(&pcm->lock)) return;
    AudioStreamBasicDescription format = pcm->format;
    BOOL floating = (format.mFormatFlags & kAudioFormatFlagIsFloat) && format.mBitsPerChannel == 32;
    BOOL integer = (format.mFormatFlags & kAudioFormatFlagIsSignedInteger) && format.mBitsPerChannel == 16;
    if (format.mFormatID == kAudioFormatLinearPCM && (floating || integer) && audio->mNumberBuffers) {
        int64_t start = llround(CMTimeGetSeconds(range.start) * format.mSampleRate);
        // Decoder buffers can overlap or leave short timestamp gaps. Preserve
        // the already prepared window for the mixer's slightly delayed clock.
        if (pcm->first == pcm->end || start < pcm->first || start - pcm->end > format.mSampleRate * .5) {
            pcm->first = pcm->end = start;
        }
        for (int64_t gap = pcm->end; gap < start; gap++) {
            pcm->stereo[gap & (REVIEW_AUDIO_CAPACITY - 1)][0] = 0;
            pcm->stereo[gap & (REVIEW_AUDIO_CAPACITY - 1)][1] = 0;
        }
        for (unsigned channel = 0; channel < 2; channel++) {
            unsigned plane = MIN(channel, audio->mNumberBuffers - 1);
            AudioBuffer buffer = audio->mBuffers[plane];
            if (!buffer.mData || !buffer.mNumberChannels) continue;
            unsigned offset = MIN(channel, buffer.mNumberChannels - 1);
            for (CMItemCount j = 0; j < *produced; j++) {
                size_t at = j * buffer.mNumberChannels + offset;
                pcm->stereo[(start + j) & (REVIEW_AUDIO_CAPACITY - 1)][channel] = floating
                    ? ((float *)buffer.mData)[at] : ((int16_t *)buffer.mData)[at] / 32768.f;
            }
        }
        pcm->end = MAX(pcm->end, start + *produced);
        pcm->first = MAX(pcm->first, pcm->end - REVIEW_AUDIO_CAPACITY);
    }
    os_unfair_lock_unlock(&pcm->lock);
}

static void prepareReviewAudio(AVPlayerItem *item, NSMutableData *data) {
    AVAsset *asset = item.asset;
    [asset loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *error) {
        if (!tracks.count) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            void *client = (void *)CFBridgingRetain(data);
            MTAudioProcessingTapCallbacks callbacks = {kMTAudioProcessingTapCallbacksVersion_0, client,
                reviewTapInit, reviewTapFinalize, reviewTapPrepare, NULL, reviewTapProcess};
            MTAudioProcessingTapRef tap = NULL;
            if (MTAudioProcessingTapCreate(NULL, &callbacks, kMTAudioProcessingTapCreationFlag_PostEffects, &tap) != noErr) {
                CFRelease(client);
                return;
            }
            AVMutableAudioMixInputParameters *params = [AVMutableAudioMixInputParameters audioMixInputParametersWithTrack:tracks.firstObject];
            params.audioTapProcessor = tap;
            CFRelease(tap);
            AVMutableAudioMix *mix = [AVMutableAudioMix audioMix];
            mix.inputParameters = @[params];
            item.audioMix = mix;
        });
    }];
}
