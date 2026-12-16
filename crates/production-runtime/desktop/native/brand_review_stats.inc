// Rasterize once when a post's imported counts change. Both program outputs
// sample this same strip alongside the selected clip's video frame.
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>

static void reviewStatText(CGContextRef ctx, NSString *text, NSFont *font, NSColor *color,
                           CGFloat center, CGFloat baseline) {
    NSAttributedString *string = [[NSAttributedString alloc] initWithString:text
        attributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:color}];
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)string);
    CGFloat width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
    CGContextSetTextPosition(ctx, center - width * .5, baseline);
    CTLineDraw(line, ctx);
    CFRelease(line);
}

static id makeReviewStats(NSArray<NSString *> *values) {
    NSArray *labels = @[@"VIEWS", @"LIKES", @"COMMENTS", @"SHARES", @"SAVES"];
    if (values.count != labels.count) return nil;
    CVPixelBufferRef pixels = NULL;
    NSDictionary *options = @{(id)kCVPixelBufferIOSurfacePropertiesKey:@{},
                              (id)kCVPixelBufferMetalCompatibilityKey:@YES};
    if (CVPixelBufferCreate(NULL, 1000, 128, kCVPixelFormatType_32BGRA,
                            (__bridge CFDictionaryRef)options, &pixels) != kCVReturnSuccess) return nil;
    id result = CFBridgingRelease(pixels);
    if (CVPixelBufferLockBaseAddress(pixels, 0) != kCVReturnSuccess) return nil;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(pixels), 1000, 128, 8,
        CVPixelBufferGetBytesPerRow(pixels), space, kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(space);
    if (ctx) {
        CGContextSetRGBFillColor(ctx, .065, .081, .074, 1);
        CGContextFillRect(ctx, CGRectMake(0, 0, 1000, 128));
        NSFont *valueFont = [NSFont monospacedDigitSystemFontOfSize:48 weight:NSFontWeightBold];
        NSFont *labelFont = [NSFont systemFontOfSize:22 weight:NSFontWeightSemibold];
        NSColor *lime = [NSColor colorWithSRGBRed:.85 green:1 blue:.08 alpha:1];
        for (NSUInteger i = 0; i < labels.count; ++i) {
            CGFloat x = 200*i;
            if (i) {
                CGContextSetRGBFillColor(ctx, .25, .29, .23, 1);
                CGContextFillRect(ctx, CGRectMake(x, 22, 2, 84));
            }
            reviewStatText(ctx, values[i], valueFont, i == 0 ? lime : NSColor.whiteColor, x+100, 58);
            reviewStatText(ctx, labels[i], labelFont, [NSColor colorWithWhite:.78 alpha:1], x+100, 23);
        }
        CGContextRelease(ctx);
    }
    CVPixelBufferUnlockBaseAddress(pixels, 0);
    return ctx ? result : nil;
}
