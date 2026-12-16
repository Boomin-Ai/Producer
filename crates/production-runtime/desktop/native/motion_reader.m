// Private all-intra previews. One decoder per orientation, no seek preroll,
// no reader restart on direction changes. Never accept arbitrary imports here.
#import <AVFoundation/AVFoundation.h>
#import <VideoToolbox/VideoToolbox.h>

@interface ProducerIntraReader : NSObject {
@public
    VTDecompressionSessionRef decoder;
    NSArray *samples;
    size_t width, height;
}
@end
@implementation ProducerIntraReader
- (void)dealloc {
    if (decoder) {
        VTDecompressionSessionInvalidate(decoder);
        CFRelease(decoder);
    }
}
@end

static void *open_samples(NSArray *index, uint32_t w, uint32_t h) {
    ProducerIntraReader *r = [ProducerIntraReader new];
    r->width = w;
    r->height = h;
    r->samples = index;
    CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription((__bridge CMSampleBufferRef)index.firstObject);
    if (!fmt || CMFormatDescriptionGetMediaSubType(fmt) != kCMVideoCodecType_H264) return NULL;
    CMVideoDimensions size = CMVideoFormatDescriptionGetDimensions(fmt);
    if (size.width != (int32_t)w || size.height != (int32_t)h) return NULL;
    NSDictionary *spec = @{(__bridge NSString *)kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder:@YES};
    NSDictionary *attrs = @{
        (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        (__bridge NSString *)kCVPixelBufferMetalCompatibilityKey:@YES,
        (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey:@{}
    };
    if (VTDecompressionSessionCreate(NULL, fmt, (__bridge CFDictionaryRef)spec,
            (__bridge CFDictionaryRef)attrs, NULL, &r->decoder) != noErr) return NULL;
    return (void *)CFBridgingRetain(r);
}

void *producer_intra_open(const char *path, uint32_t w, uint32_t h, uint64_t count, int32_t fps) {
    @autoreleasepool {
        if (!count || count > 3600 || fps <= 0 || !w || !h) return NULL;
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        AVAssetTrack *track = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
        if (!track) return NULL;
        AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:nil];
        AVAssetReaderTrackOutput *output = [[AVAssetReaderTrackOutput alloc] initWithTrack:track outputSettings:nil];
        output.alwaysCopiesSampleData = NO;
        if (![reader canAddOutput:output]) return NULL;
        [reader addOutput:output];
        if (![reader startReading]) return NULL;
        NSMutableArray *index = [NSMutableArray arrayWithCapacity:count];
        // Retain compressed samples only. Reject reordered, partial or variable-rate media.
        size_t remaining = 192 * 1024 * 1024;
        while (true) {
            CMSampleBufferRef s = [output copyNextSampleBuffer];
            if (!s) break;
            // AVAssetReader can emit zero-sample timing markers at edit
            // boundaries. They are not pictures and consume no frame index.
            if (CMSampleBufferGetNumSamples(s) == 0) {
                CFRelease(s);
                continue;
            }
            [index addObject:CFBridgingRelease(s)];
            size_t bytes = CMSampleBufferGetTotalSampleSize(s);
            CMTime pts = CMSampleBufferGetPresentationTimeStamp(s);
            if (index.count > count || CMSampleBufferGetNumSamples(s) != 1 ||
                bytes == 0 || bytes > remaining || !CMTIME_IS_NUMERIC(pts) ||
                CMTimeCompare(pts, CMTimeMake(index.count-1, fps)) != 0) return NULL;
            remaining -= bytes;
            CFArrayRef flags = CMSampleBufferGetSampleAttachmentsArray(s, false);
            if (flags && CFArrayGetCount(flags) &&
                CFDictionaryGetValue(CFArrayGetValueAtIndex(flags, 0), kCMSampleAttachmentKey_NotSync) == kCFBooleanTrue) return NULL;
        }
        if (reader.status != AVAssetReaderStatusCompleted || index.count != count) return NULL;
        return open_samples(index,w,h);
    }
}

int producer_intra_read(void *opaque, uint64_t frame, uint8_t *y, uint8_t *uv) {
    @autoreleasepool {
        ProducerIntraReader *r = (__bridge ProducerIntraReader *)opaque;
        if (!r || frame >= r->samples.count) return 0;
        CMSampleBufferRef s = (__bridge CMSampleBufferRef)r->samples[frame];
        __block int ok = 0;
        // No asynchronous or temporal processing flags. The handler completes
        // before this call returns, while the Rust slices are exclusively held.
        OSStatus result = VTDecompressionSessionDecodeFrameWithOutputHandler(r->decoder, s, 0, NULL,
            ^(OSStatus status, VTDecodeInfoFlags flags, CVImageBufferRef image, CMTime pts, CMTime duration) {
                (void)flags; (void)duration;
                if (status || !image || CMTimeCompare(pts, CMSampleBufferGetPresentationTimeStamp(s)) ||
                    CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
                    CVPixelBufferGetPlaneCount(image) != 2 ||
                    CVPixelBufferGetWidth(image) != r->width || CVPixelBufferGetHeight(image) != r->height ||
                    CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly)) return;
                ok = 1;
                for (size_t i = 0; i < 2; ++i) {
                    size_t stride = CVPixelBufferGetBytesPerRowOfPlane(image, i);
                    size_t rows = r->height >> i;
                    const uint8_t *src = CVPixelBufferGetBaseAddressOfPlane(image, i);
                    uint8_t *dst = i ? uv : y;
                    if (!src || stride < r->width || CVPixelBufferGetHeightOfPlane(image,i) != rows) { ok = 0; break; }
                    if (stride == r->width) memcpy(dst, src, rows * stride);
                    else for (size_t row=0; row<rows; ++row) memcpy(dst+row*r->width, src+row*stride, r->width);
                }
                CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
            });
        return result == noErr && ok;
    }
}

void producer_intra_close(void *opaque) {
    @autoreleasepool { CFRelease(opaque); }
}

#include "motion_source.inc"
#include "source_index.inc"
#include "gpu_scheduler.h"
#include "interactive_mix.inc"
