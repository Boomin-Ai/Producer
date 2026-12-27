// Offline only. Retain one completed pair, then honor encoder backpressure
// off the Metal completion thread. No intermediate frames on disk.
static AVAssetWriter *writers[2];
static AVAssetWriterInput *channels[2];
static AVAssetWriterInputPixelBufferAdaptor *adapters[2];
static CVPixelBufferRef images[2];
static NSString *files[2];

// AVAssetWriter can retain more frames than the small live program pool.
// Give the offline encoder its own pool. Copy native planes row-for-row
// with identical pixel format/attachments, never resubmit a frame or run
// this transfer in the live viewer or the timing harness.
static CVPixelBufferRef copyForEncoder(CVPixelBufferRef src,int k){
    CVPixelBufferRef dst=NULL;
    CVPixelBufferPoolRef pool=adapters[k].pixelBufferPool;
    if(!pool||CVPixelBufferPoolCreatePixelBuffer(NULL,pool,&dst)!=kCVReturnSuccess)
        fail(@"Offline encoder buffer unavailable");
    if(CVPixelBufferGetPixelFormatType(src)!=CVPixelBufferGetPixelFormatType(dst) ||
       CVPixelBufferGetPlaneCount(src)!=CVPixelBufferGetPlaneCount(dst))
        fail(@"Mismatched offline pixel formats %u and %u",CVPixelBufferGetPixelFormatType(src),CVPixelBufferGetPixelFormatType(dst));
    if(CVPixelBufferLockBaseAddress(src,kCVPixelBufferLock_ReadOnly)||CVPixelBufferLockBaseAddress(dst,0))
        fail(@"Cannot lock offline planes");
    size_t planes=CVPixelBufferGetPlaneCount(src);
    for(size_t i=0;i<MAX(planes,1);i++){
        const char *a=planes?CVPixelBufferGetBaseAddressOfPlane(src,i):CVPixelBufferGetBaseAddress(src);
        char *b=planes?CVPixelBufferGetBaseAddressOfPlane(dst,i):CVPixelBufferGetBaseAddress(dst);
        size_t sa=planes?CVPixelBufferGetBytesPerRowOfPlane(src,i):CVPixelBufferGetBytesPerRow(src);
        size_t sb=planes?CVPixelBufferGetBytesPerRowOfPlane(dst,i):CVPixelBufferGetBytesPerRow(dst);
        size_t h=planes?CVPixelBufferGetHeightOfPlane(src,i):CVPixelBufferGetHeight(src);
        for(size_t j=0;j<h;j++)memcpy(b+j*sb,a+j*sa,MIN(sa,sb));
    }
    CVPixelBufferUnlockBaseAddress(dst,0);
    CVPixelBufferUnlockBaseAddress(src,kCVPixelBufferLock_ReadOnly);
    CVBufferPropagateAttachments(src,dst);
    return dst;
}

static void startExport(NSString *dir,BOOL movie){
    NSFileManager *fs=NSFileManager.defaultManager;
    NSError *error=nil;
    if(![fs createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:&error])
        fail(@"Cannot create %@ (%@)",dir,error.localizedDescription);
    for(int k=0;k<2;k++){
        NSString *base=k?@"portrait":@"landscape";
        files[k]=[dir stringByAppendingPathComponent:[base stringByAppendingPathExtension:movie?@"mp4":@"jpg"]];
        if([fs fileExistsAtPath:files[k]])fail(@"Output already exists at %@",files[k]);
    }
    if(!movie)return;
    for(int k=0;k<2;k++){
        writers[k]=[AVAssetWriter assetWriterWithURL:[NSURL fileURLWithPath:files[k]] fileType:AVFileTypeMPEG4 error:&error];
        if(!writers[k])fail(@"Cannot open %@ (%@)",files[k],error.localizedDescription);
        NSDictionary *settings=@{AVVideoCodecKey:AVVideoCodecTypeH264,AVVideoWidthKey:@(widths[k]),
            AVVideoHeightKey:@(heights[k]),AVVideoCompressionPropertiesKey:@{
                AVVideoAverageBitRateKey:@8500000,AVVideoExpectedSourceFrameRateKey:@30,
                AVVideoMaxKeyFrameIntervalKey:@30,AVVideoAllowFrameReorderingKey:@NO},
            AVVideoColorPropertiesKey:@{AVVideoColorPrimariesKey:AVVideoColorPrimaries_ITU_R_709_2,
                AVVideoTransferFunctionKey:AVVideoTransferFunction_ITU_R_709_2,AVVideoYCbCrMatrixKey:AVVideoYCbCrMatrix_ITU_R_709_2}};
        channels[k]=[AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:settings];
        channels[k].expectsMediaDataInRealTime=NO;
        adapters[k]=[AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:channels[k] sourcePixelBufferAttributes:@{
            (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange),
            (id)kCVPixelBufferWidthKey:@(widths[k]), (id)kCVPixelBufferHeightKey:@(heights[k]),
            (id)kCVPixelBufferIOSurfacePropertiesKey:@{}}];
        if(![writers[k] canAddInput:channels[k]])fail(@"AVFoundation rejected video settings");
        [writers[k] addInput:channels[k]];
        matchExportStart(k,writers[k]);
        if(![writers[k] startWriting])fail(@"Start writing failed (%@)",writers[k].error);
        [writers[k] startSessionAtSourceTime:kCMTimeZero];
    }
}
static void writePair(int frame){
    for(int k=0;k<2;k++){
        if(!images[k])fail(@"Missing offline frame %d for %@",frame,files[k]);
        if(writers[k]){
            double deadline=CACurrentMediaTime()+20;
            while(!channels[k].readyForMoreMediaData){
                if(writers[k].status!=AVAssetWriterStatusWriting||CACurrentMediaTime()>deadline)
                    fail(@"Encoder unavailable at frame %d (%@)",frame,writers[k].error);
                usleep(1000);
            }
            CVPixelBufferRef owner=copyForEncoder(images[k],k);
            BOOL accepted=[adapters[k] appendPixelBuffer:owner withPresentationTime:CMTimeMake(frame,30)];
            CVPixelBufferRelease(owner);
            if(!accepted)
                fail(@"Encode failed at frame %d (%@)",frame,writers[k].error);
        }else{
            CIImage *image=[CIImage imageWithCVPixelBuffer:images[k]];
            CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            NSError *error=nil;
            BOOL ok=[[CIContext contextWithOptions:nil] writeJPEGRepresentationOfImage:image
                toURL:[NSURL fileURLWithPath:files[k]] colorSpace:space
                options:@{(CIImageRepresentationOption)kCGImageDestinationLossyCompressionQuality:@.96} error:&error];
            CGColorSpaceRelease(space);
            if(!ok)fail(@"JPEG failed for %@ (%@)",files[k],error);
        }
        CVPixelBufferRelease(images[k]);images[k]=NULL;
    }
}
static void finishExport(int frames){
    for(int k=0;k<2;k++){
        if(writers[k]){
            [channels[k] markAsFinished];
            [writers[k] endSessionAtSourceTime:CMTimeMake(frames,30)];
            dispatch_semaphore_t done=dispatch_semaphore_create(0);
            [writers[k] finishWritingWithCompletionHandler:^{dispatch_semaphore_signal(done);}];
            if(dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)) ||
               writers[k].status!=AVAssetWriterStatusCompleted)fail(@"Finalization failed for %@ (%@)",files[k],writers[k].error);
        }
        puts(files[k].fileSystemRepresentation);
    }
}
