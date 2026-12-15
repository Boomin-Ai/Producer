// The live recorder keeps priority. Build a private, frame-addressable source
// index with a single offline hardware session. It is never a timeline render:
// no clip transform, grade, text, motion or audio has been applied.
@interface ProducerIndex : NSObject {
@public
    VTCompressionSessionRef encoder;
    VTPixelTransferSessionRef transfer;
    NSMutableArray *samples;
    size_t bytes;
    BOOL failed;
}
@end
@implementation ProducerIndex
- (void)dealloc {
    if (encoder) { VTCompressionSessionInvalidate(encoder); CFRelease(encoder); }
    if (transfer) CFRelease(transfer);
}
@end

static bool source_encode(ProducerIndex *idx, CVPixelBufferRef image, int64_t frame, int32_t fps) {
    CVPixelBufferPoolRef pool=VTCompressionSessionGetPixelBufferPool(idx->encoder);
    CVPixelBufferRef dst=NULL;
    if (!pool || CVPixelBufferPoolCreatePixelBuffer(NULL,pool,&dst)) return false;
    OSStatus status=VTPixelTransferSessionTransferImage(idx->transfer,image,dst);
    CMTime pts=CMTimeMake(frame,fps);
    if (!status) {
        // Do not retain the encoder from its own callback.
        __weak ProducerIndex *weak=idx;
        status=VTCompressionSessionEncodeFrameWithOutputHandler(idx->encoder,dst,pts,
            CMTimeMake(1,fps),NULL,NULL,
            ^(OSStatus error,VTEncodeInfoFlags flags,CMSampleBufferRef sample){
                ProducerIndex *owner=weak;
                if (!owner) return;
                @synchronized(owner) {
                    if (owner->failed) return;
                    size_t n=sample ? CMSampleBufferGetTotalSampleSize(sample) : 0;
                    if (error || (flags & kVTEncodeInfo_FrameDropped) || !n ||
                        n>130*1024*1024-owner->bytes || owner->samples.count!=(NSUInteger)frame ||
                        CMSampleBufferGetNumSamples(sample)!=1 ||
                        CMTimeCompare(pts,CMSampleBufferGetPresentationTimeStamp(sample))) {
                        owner->failed=YES;
                        return;
                    }
                    CFArrayRef attachments=CMSampleBufferGetSampleAttachmentsArray(sample,false);
                    if (attachments && CFArrayGetCount(attachments) &&
                        CFDictionaryGetValue(CFArrayGetValueAtIndex(attachments,0),kCMSampleAttachmentKey_NotSync)==kCFBooleanTrue) {
                        owner->failed=YES;
                        return;
                    }
                    [owner->samples addObject:(__bridge id)sample];
                    owner->bytes+=n;
                }
            });
    }
    CVPixelBufferRelease(dst);
    return status==noErr;
}

void *producer_source_index(const char *path,uint32_t w,uint32_t h,uint64_t start,uint64_t count,int32_t fps,
                            const void *state, bool (*stop)(const void *)) {
    @autoreleasepool {
        if (!count || count>900 || fps<1 || fps>120 || !stop || stop(state)) return NULL;
        ProducerSourceReader *src=CFBridgingRelease(producer_source_open(path,w,h,fps));
        if (!src || src->track.naturalSize.width>4096 || src->track.naturalSize.height>4096 ||
            start>=src->frames+3 || count>src->frames+3-start || stop(state)) return NULL;
        CMTime first=source_centre(src,start);
        CMTime last=source_centre(src,start+count-1);
        CMTime end=CMTimeMinimum(CMTimeAdd(last,CMTimeMake(1,fps)),src->trackEnd);
        ProducerIndex *idx=[ProducerIndex new];
        idx->samples=[NSMutableArray arrayWithCapacity:count];
        OSType type=kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
        NSDictionary *spec=@{(id)kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder:@YES};
        NSDictionary *attrs=@{(id)kCVPixelBufferPixelFormatTypeKey:@(type),
            (id)kCVPixelBufferWidthKey:@(w),(id)kCVPixelBufferHeightKey:@(h),
            (id)kCVPixelBufferIOSurfacePropertiesKey:@{}};
        if (VTCompressionSessionCreate(NULL,w,h,kCMVideoCodecType_H264,
            (__bridge CFDictionaryRef)spec,(__bridge CFDictionaryRef)attrs,
            NULL,NULL,NULL,&idx->encoder)!=noErr ||
            VTPixelTransferSessionCreate(NULL,&idx->transfer)!=noErr) return NULL;
        NSDictionary *props=@{(id)kVTCompressionPropertyKey_RealTime:@NO,
            (id)kVTCompressionPropertyKey_Quality:@0.78,
            (id)kVTCompressionPropertyKey_AllowFrameReordering:@NO,
            (id)kVTCompressionPropertyKey_ExpectedFrameRate:@(fps),
            (id)kVTCompressionPropertyKey_MaxKeyFrameInterval:@1};
        if (VTSessionSetProperties(idx->encoder,(__bridge CFDictionaryRef)props)!=noErr ||
            VTCompressionSessionPrepareToEncodeFrames(idx->encoder)!=noErr) return NULL;
        if (stop(state) || !source_begin(src,first,end)) return NULL;
        // Only encode each distinct input picture once. In particular, a
        // 24000/1001 fps source contributes repeated frames at 30 fps.
        uint16_t slots[900];
        NSUInteger unique=0;
        CMTime previous=kCMTimeInvalid;
        for (uint64_t frame=0;frame<count;frame++) {
            @autoreleasepool {
                if (stop(state)) return NULL;
                @synchronized(idx) { if (idx->failed) return NULL; }
                CMTime at=source_centre(src,start+frame);
                CVPixelBufferRef pixel=source_picture(src,at,state,stop);
                if (!pixel) return NULL;
                if (!unique || CMTimeCompare(previous,src->sampleStart)!=0) {
                    if (!source_encode(idx,pixel,(int64_t)unique,fps)) return NULL;
                    previous=src->sampleStart;
                    unique++;
                }
                slots[frame]=(uint16_t)(unique-1);
            }
        }
        [src->reader cancelReading];
        if (stop(state) || VTCompressionSessionCompleteFrames(idx->encoder,kCMTimeInvalid)!=noErr ||
            stop(state)) return NULL;
        @synchronized(idx) {
            if (idx->failed || idx->samples.count!=unique) return NULL;
        }
        NSMutableArray *timeline=[NSMutableArray arrayWithCapacity:count];
        for (uint64_t i=0;i<count;i++) [timeline addObject:idx->samples[slots[i]]];
        return open_samples(timeline,w,h);
    }
}
