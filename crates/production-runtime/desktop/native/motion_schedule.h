// All borrowed data is copied while encoding. Mutable GPU resources belong
// to the in-flight slot until its Metal completion handler returns them.
#pragma once
typedef struct {
    const char *shader, *geometry, *scene;
    const float *layers;
    const uint8_t *a, *b;
    uint32_t aw, ah, bw, bh, seed, count;
    float seconds;
} ProducerMotionJob;
_Static_assert(sizeof(ProducerMotionJob)==80, "Timeline Motion ABI");

BOOL producer_motion_encode_timeline(id<MTLCommandBuffer> command, id<MTLBuffer> output,
                                      uint32_t w, uint32_t h, const ProducerMotionJob *job);

// A playback thread can encode another frame before its last one finishes.
// Reuse mutable uploads and targets only within the currently leased slot.
// Offline callers keep their original thread-local working set.
static inline NSMutableDictionary *producer_motion_scratch(void) {
    NSMutableDictionary *thread = NSThread.currentThread.threadDictionary;
    return thread[@"Producer.Motion.ActiveScratch"] ?: thread;
}
