// Draw after the set's terminal Metal pass, before program output is converted
// for the monitor, virtual camera and encoders. The source grid remains intact.
#import "brand_review_metrics.h"
extern CVPixelBufferRef nr_review_copy_frame(double host, CVPixelBufferRef *stats);
static void encodeReviewPost(NRRoom *r, id<MTLCommandBuffer> command, id<MTLTexture> target,
                             NRDraw panel, double host, unsigned output) {
    uint64_t selection = nr_review_selection();
    CVPixelBufferRef stats = NULL;
    CVPixelBufferRef pixel = nr_review_copy_frame(host, &stats);
    if (!pixel) return;
    CVMetalTextureRef keep = NULL, statsKeep = NULL;
    id<MTLTexture> image = cvtexture(r, pixel, MTLPixelFormatBGRA8Unorm,
        CVPixelBufferGetWidth(pixel), CVPixelBufferGetHeight(pixel), 0, &keep);
    if (image) {
        MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = target;
        pass.colorAttachments[0].loadAction = MTLLoadActionLoad;
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> enc = [command renderCommandEncoderWithDescriptor:pass];
        [enc setRenderPipelineState:r->_pipeline];
        [enc setFragmentTexture:r->_white atIndex:0];
        panel.kind = 0;
        [enc setVertexBytes:&panel length:sizeof(panel) atIndex:0];
        [enc setFragmentBytes:&panel length:sizeof(panel) atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];

        float w = target.width, h = target.height;
        NRDraw footer = panel;
        id<MTLTexture> strip = stats ? cvtexture(r, stats, MTLPixelFormatBGRA8Unorm,
            CVPixelBufferGetWidth(stats), CVPixelBufferGetHeight(stats), 0, &statsKeep) : nil;
        float pw = panel.rect[2]*w, ph = panel.rect[3]*h;
        float sw = strip ? fminf(.94f*pw, .18f*ph*strip.width/strip.height) : 0;
        float sh = strip ? sw*strip.height/strip.width : 0;
        float gap = strip ? .018f*ph : 0;
        float fit = fminf(.93f*pw/image.width, (.93f*ph-sh-gap)/image.height);
        float vw = image.width * fit, vh = image.height * fit;
        panel.rect[0] += (pw-vw)*.5f/w;
        panel.rect[1] += (ph-vh-sh-gap)*.5f/h;
        panel.rect[2] = vw/w;
        panel.rect[3] = vh/h;
        panel.metrics[1] = vw;
        panel.metrics[2] = vh;
        panel.kind = 3;
        [enc setFragmentTexture:image atIndex:0];
        [enc setVertexBytes:&panel length:sizeof(panel) atIndex:0];
        [enc setFragmentBytes:&panel length:sizeof(panel) atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
        if (strip) {
            footer.kind = 3;
            footer.rect[0] += (pw-sw)*.5f/w;
            footer.rect[1] = panel.rect[1] + (vh+gap)/h;
            footer.rect[2] = sw/w;
            footer.rect[3] = sh/h;
            footer.metrics[1] = sw;
            footer.metrics[2] = sh;
            [enc setFragmentTexture:strip atIndex:0];
            [enc setVertexBytes:&footer length:sizeof(footer) atIndex:0];
            [enc setFragmentBytes:&footer length:sizeof(footer) atIndex:0];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
        }
        [enc endEncoding];
        NSMutableArray *held = [NSMutableArray arrayWithObjects:CFBridgingRelease(keep), CFBridgingRelease(pixel), nil];
        if (statsKeep) [held addObject:CFBridgingRelease(statsKeep)];
        if (stats) [held addObject:CFBridgingRelease(stats)];
        [command addCompletedHandler:^(__unused id<MTLCommandBuffer> buffer) {
            (void)held.count;
            if (buffer.status == MTLCommandBufferStatusCompleted) nr_review_frame_presented(selection, output);
        }];
    } else {
        if (stats) CVPixelBufferRelease(stats);
        if (keep) CFRelease(keep);
        CVPixelBufferRelease(pixel);
    }
}
