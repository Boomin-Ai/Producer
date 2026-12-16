// Cold source playback. Until the independently decodable samples are ready,
// use a single AVFoundation reader per source, shared by the two orientations.
// The worker owns this object and serializes access. It never touches the UI.
@interface ProducerSourceReader : NSObject {
@public
    AVURLAsset *asset;
    AVAssetTrack *track;
    AVAssetReader *reader;
    AVAssetReaderTrackOutput *output;
    VTPixelTransferSessionRef scale;
    CVPixelBufferRef dest;
    CMTime trackEnd, sampleStart, sampleEnd;
    uint64_t frames;
    CVPixelBufferRef held;
    int32_t fps;
    size_t w, h;
}
@end
@implementation ProducerSourceReader
- (void)dealloc {
    [reader cancelReading];
    if (held) CVPixelBufferRelease(held);
    if (scale) CFRelease(scale);
    if (dest) CVPixelBufferRelease(dest);
}
@end

void *producer_source_open(const char *path, uint32_t w, uint32_t h, int32_t fps) {
    @autoreleasepool {
        if (!path || !w || !h || ((w | h) & 1) || w > 1920 || h > 1920 || fps < 1 || fps > 120) return NULL;
        ProducerSourceReader *r = [ProducerSourceReader new];
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        r->asset = [AVURLAsset URLAssetWithURL:url options:nil];
        r->track = [r->asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
        AVAssetTrack *t = r->track;
        // Rotation, non-square pixels, unknown timing and edit lists with a
        // leading gap stay on the canonical import path.
        if (!t || !CGAffineTransformIsIdentity(t.preferredTransform) ||
            !CMTIME_IS_NUMERIC(t.timeRange.start) || CMTimeCompare(t.timeRange.start,kCMTimeZero) ||
            !(t.nominalFrameRate >= 1 && t.nominalFrameRate <= 120)) return NULL;
        CMFormatDescriptionRef fmt = (__bridge CMFormatDescriptionRef)t.formatDescriptions.firstObject;
        if (!fmt || CMFormatDescriptionGetMediaSubType(fmt) != kCMVideoCodecType_H264) return NULL;
        CMVideoDimensions dims = CMVideoFormatDescriptionGetDimensions(fmt);
        if (dims.width <= 0 || dims.height <= 0 ||
            fabs((double)dims.width*h/dims.height-w) > 1.1 ||
            t.naturalSize.width != dims.width || t.naturalSize.height != dims.height) return NULL;
        r->trackEnd=CMTimeRangeGetEnd(t.timeRange);
        CMTime duration=CMTimeConvertScale(r->trackEnd,fps,kCMTimeRoundingMethod_RoundHalfAwayFromZero);
        if (!CMTIME_IS_NUMERIC(duration) || duration.value<=0 || duration.value>INT64_MAX/2) return NULL;
        r->frames=(uint64_t)duration.value;
        r->w=w; r->h=h; r->fps=fps;
        return (__bridge_retained void *)r;
    }
}

static int source_copy(ProducerSourceReader *r, CVPixelBufferRef image, uint8_t *y, uint8_t *uv) {
    OSType type = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    if (!image || CVPixelBufferGetPixelFormatType(image)!=type) return 0;
    if (CVPixelBufferGetWidth(image)!=r->w || CVPixelBufferGetHeight(image)!=r->h) {
        if (!r->scale && VTPixelTransferSessionCreate(NULL,&r->scale)) return 0;
        if (!r->dest && CVPixelBufferCreate(NULL,r->w,r->h,type,
            (__bridge CFDictionaryRef)@{(id)kCVPixelBufferIOSurfacePropertiesKey:@{}},&r->dest)) return 0;
        if (VTPixelTransferSessionTransferImage(r->scale,image,r->dest)) return 0;
        image=r->dest;
    }
    if (CVPixelBufferGetPlaneCount(image)!=2 ||
        CVPixelBufferLockBaseAddress(image,kCVPixelBufferLock_ReadOnly)) return 0;
    int ok=1;
    for (size_t i=0;i<2;i++) {
        size_t stride=CVPixelBufferGetBytesPerRowOfPlane(image,i), rows=r->h>>i;
        const uint8_t *src=CVPixelBufferGetBaseAddressOfPlane(image,i);
        uint8_t *dst=i?uv:y;
        if (!src || stride<r->w || CVPixelBufferGetHeightOfPlane(image,i)!=rows) {ok=0; break;}
        if (stride==r->w) memcpy(dst,src,rows*stride);
        else for (size_t j=0;j<rows;j++) memcpy(dst+j*r->w,src+j*stride,r->w);
    }
    CVPixelBufferUnlockBaseAddress(image,kCVPixelBufferLock_ReadOnly);
    return ok;
}

// fps=round=near selects the last PTS strictly before the output centre.
// Preserve the original timebase even for a window starting far into a clip.
// As with the portable index, only the last three frames may be audio padding.
static CMTime source_centre(ProducerSourceReader *r,uint64_t frame) {
    if (frame >= r->frames+3) return kCMTimeInvalid;
    if (frame >= r->frames) frame=r->frames-1;
    return CMTimeMake((int64_t)(2*frame+1),2*r->fps);
}

static bool source_begin(ProducerSourceReader *r,CMTime at,CMTime end) {
    [r->reader cancelReading];
    if (r->held) { CVPixelBufferRelease(r->held); r->held=NULL; }
    r->reader=[[AVAssetReader alloc] initWithAsset:r->asset error:NULL];
    r->output=[[AVAssetReaderTrackOutput alloc] initWithTrack:r->track outputSettings:
        @{(id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
          (id)kCVPixelBufferIOSurfacePropertiesKey:@{}}];
    r->output.alwaysCopiesSampleData=NO;
    if (![r->reader canAddOutput:r->output]) return false;
    [r->reader addOutput:r->output];
    // Request a little preroll for samples straddling the range boundary.
    // AVFoundation seeks to the preceding keyframe internally.
    CMTime start=CMTimeMakeWithSeconds(fmax(0.,CMTimeGetSeconds(at)-1.5/r->track.nominalFrameRate),60000);
    r->reader.timeRange=CMTimeRangeFromTimeToTime(start,end);
    return [r->reader startReading];
}

// Called in presentation order within each seek. A repeated output centre
// inside a sample reuses that buffer without resetting the hardware reader.
static CVPixelBufferRef source_picture(ProducerSourceReader *r,CMTime at,
                                       const void *state,bool (*stop)(const void *)) {
    if (r->held && CMTimeCompare(r->sampleStart,at)<0 && CMTimeCompare(r->sampleEnd,at)>=0)
        return r->held;
    if (r->held) { CVPixelBufferRelease(r->held); r->held=NULL; }
    // Up to 120 source pictures per one-second document frame, plus preroll.
    for (int i=0;i<128;i++) {
        if (stop && stop(state)) return NULL;
        CMSampleBufferRef sample=[r->output copyNextSampleBuffer];
        if (!sample) return NULL;
        CVPixelBufferRef pixel=CMSampleBufferGetImageBuffer(sample);
        if (!pixel) { CFRelease(sample); continue; }
        CMTime pts=CMSampleBufferGetPresentationTimeStamp(sample);
        CMTime span=CMSampleBufferGetDuration(sample);
        if (!CMTIME_IS_NUMERIC(span) || span.value<=0) span=r->track.minFrameDuration;
        CMTime end=CMTimeAdd(pts,span);
        if (!CMTIME_IS_NUMERIC(pts) || !CMTIME_IS_NUMERIC(end) || CMTimeCompare(end,pts)<=0 ||
            CMTimeCompare(pts,at)>=0 || CVPixelBufferGetPixelFormatType(pixel)!=kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange) {
            CFRelease(sample);
            return NULL;
        }
        if (CMTimeCompare(end,at)>=0) {
            r->sampleStart=pts;
            r->sampleEnd=end;
            r->held=CVPixelBufferRetain(pixel);
        }
        CFRelease(sample);
        if (r->held) return r->held;
    }
    return NULL;
}

int producer_source_read(void *opaque,uint64_t frame,uint8_t *y,uint8_t *uv) {
    @autoreleasepool {
        ProducerSourceReader *r=(__bridge ProducerSourceReader *)opaque;
        if (!r || !y || !uv) return 0;
        CMTime at=source_centre(r,frame);
        if (!CMTIME_IS_NUMERIC(at)) return 0;
        if (!r->held || CMTimeCompare(at,r->sampleStart)<=0 ||
            CMTimeGetSeconds(CMTimeSubtract(at,r->sampleEnd))>0.12) {
            if (!source_begin(r,at,r->trackEnd)) return 0;
        }
        return source_copy(r,source_picture(r,at,NULL,NULL),y,uv);
    }
}
