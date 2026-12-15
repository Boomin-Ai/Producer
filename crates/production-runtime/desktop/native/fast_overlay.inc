// Interactive counterpart of nle/motion.js and render/styled.rs. No media
// access, browser startup, dispatch to the main thread or document clock.
// The caller owns the input artwork and a writable RGBA texture.
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>

typedef struct {
    const uint8_t *pixels, *point;
    uint32_t width, height, side;
    float radius, seconds;
} POPlate;

static double poClamp(double x) { return fmax(0., fmin(1., x)); }
static double poEase(double x) {
    const double t = 1. - poClamp(x);
    return 1. - t*t*t*t;
}
static unsigned poRGB(NSString *s) {
    if (![s isKindOfClass:NSString.class] || s.length != 7) return 0;
    return (unsigned)strtoul(s.UTF8String + 1, NULL, 16);
}
static void poColor(CGContextRef c, unsigned rgb, double alpha) {
    double r = ((rgb >> 16) & 255) / 255., g = ((rgb >> 8) & 255) / 255., b = (rgb & 255) / 255.;
    CGContextSetRGBFillColor(c, r, g, b, alpha);
    CGContextSetRGBStrokeColor(c, r, g, b, alpha);
}
static void poRound(CGContextRef c, double x, double y, double w, double h, double r,
                    unsigned rgb, double alpha) {
    poColor(c, rgb, alpha);
    CGPathRef p = CGPathCreateWithRoundedRect(CGRectMake(x,y,w,h),r,r,NULL);
    CGContextAddPath(c,p);
    CGPathRelease(p);
    CGContextFillPath(c);
}
static void poStar(CGContextRef c, double x, double y, double r, unsigned rgb, double a) {
    if (a < 0.001) return;
    poColor(c,rgb,a);
    CGContextMoveToPoint(c,x,y-r);
    CGContextAddQuadCurveToPoint(c,x,y,x+r,y);
    CGContextAddQuadCurveToPoint(c,x,y,x,y+r);
    CGContextAddQuadCurveToPoint(c,x,y,x-r,y);
    CGContextAddQuadCurveToPoint(c,x,y,x,y-r);
    CGContextFillPath(c);
}

static NSString *poFont(NSString *face, BOOL bold, BOOL italic) {
    if ([face isEqual:@"serif"]) {
        if (italic) return bold ? @"TimesNewRomanPS-BoldItalicMT" : @"TimesNewRomanPS-ItalicMT";
        return bold ? @"TimesNewRomanPS-BoldMT" : @"TimesNewRomanPSMT";
    }
    if ([face isEqual:@"mono"]) {
        if (italic) return bold ? @"CourierNewPS-BoldItalicMT" : @"CourierNewPS-ItalicMT";
        return bold ? @"CourierNewPS-BoldMT" : @"CourierNewPSMT";
    }
    if (italic) return bold ? @"Arial-BoldItalicMT" : @"Arial-ItalicMT";
    return bold ? @"Arial-BoldMT" : @"ArialMT";
}

// Use immutable shaped lines. Each drawing thread owns a small cache. A
// fractional font size remains part of the key for animated title scale.
static id poLine(NSString *text, NSString *font, double size, double spacing) {
    NSMutableDictionary *scratch = NSThread.currentThread.threadDictionary;
    NSCache *cache = scratch[@"Producer.Motion.Glyphs"];
    if (!cache) {
        cache = [NSCache new];
        cache.countLimit = 160;
        scratch[@"Producer.Motion.Glyphs"] = cache;
    }
    NSArray *key = @[text,font,@(size),@(spacing)];
    id line = [cache objectForKey:key];
    if (!line) {
        CTFontRef face = CTFontCreateWithName((__bridge CFStringRef)font,size,NULL);
        NSMutableDictionary *attrs = [@{
            (__bridge NSString *)kCTFontAttributeName:(__bridge id)face,
            (__bridge NSString *)kCTForegroundColorFromContextAttributeName:@YES
        } mutableCopy];
        CFRelease(face);
        if (spacing) attrs[(__bridge NSString *)kCTKernAttributeName] = @(spacing);
        NSAttributedString *content = [[NSAttributedString alloc] initWithString:text attributes:attrs];
        line = CFBridgingRelease(CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)content));
        [cache setObject:line forKey:key];
    }
    return line;
}
static double poWidth(id line) {
    return CTLineGetTypographicBounds((__bridge CTLineRef)line,NULL,NULL,NULL);
}
static void poText(CGContextRef c, id line, double x, double y, unsigned fill, double stroke) {
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,x,y);
    CGContextScaleCTM(c,1,-1);
    CGContextSetTextMatrix(c,CGAffineTransformIdentity);
    CGContextSetTextPosition(c,0,0);
    poColor(c,fill,1.);
    if (stroke > 0.) {
        CGContextSetRGBStrokeColor(c,0,0,0,0.73);
        CGContextSetLineWidth(c,stroke);
        CGContextSetTextDrawingMode(c,kCGTextFillStroke);
    }
    CTLineDraw((__bridge CTLineRef)line,c);
    CGContextRestoreGState(c);
}
static NSDictionary *poWord(NSDictionary *style, NSUInteger index) {
    for (NSDictionary *w in style[@"words"]) {
        if ([w[@"index"] unsignedIntegerValue] == index) return w;
    }
    return nil;
}
static BOOL poFlag(id value, BOOL fallback) {
    return !value || value == NSNull.null ? fallback : [value boolValue];
}
static NSArray *poWords(NSString *text) {
    NSMutableArray *out = [NSMutableArray new];
    for (NSString *w in [text componentsSeparatedByCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet]) {
        if (w.length) [out addObject:w];
    }
    return out;
}

static void poSpoken(CGContextRef c, NSDictionary *pose, NSString *copy, double width, double fs) {
    NSDictionary *t = pose[@"title"], *s = t[@"style"];
    unsigned ink = poRGB(t[@"color"]), accent = poRGB(s[@"motion"][@"accent"]);
    BOOL bg = [t[@"background"] boolValue];
    double bright = .299*(accent >> 16) + .587*((accent >> 8)&255) + .114*(accent&255);
    NSInteger active = [pose[@"active"] integerValue];
    double pulse = [pose[@"pulse"] doubleValue], appear = [pose[@"appear"] doubleValue];
    NSArray *words = poWords(copy);
    if (!words.count) return;
    const double space = fs*.36, limit = width*.89 - fs*.64;
    double lengths[3] = {0};
    NSUInteger first[4] = {0}, rows = 1;
    NSMutableArray *lines = [NSMutableArray arrayWithCapacity:words.count];
    for (NSUInteger i=0;i<words.count;i++) {
        id line = poLine(words[i],@"Arial-BoldMT",fs,0.);
        [lines addObject:line];
        double w = poWidth(line);
        if (lengths[rows-1] > 0 && lengths[rows-1]+space+w > limit && rows<3) {
            first[rows++] = i;
        }
        lengths[rows-1] += w + space;
    }
    first[rows] = words.count;
    double fit = 1.;
    for (NSUInteger r=0;r<rows;r++) {
        lengths[r] -= space;
        fit = fmin(fit,limit/fmax(1.,lengths[r]));
    }
    CGContextTranslateCTM(c,0,fs*.16*(1.-appear));
    CGContextScaleCTM(c,fit,fit);
    for (NSUInteger r=0;r<rows;r++) {
        double w = lengths[r], cy = ((double)r - (rows-1)*.5)*fs*1.51, x = -w*.5;
        if (bg) poRound(c,x-fs*.33,cy-fs*.69,w+fs*.66,fs*1.38,fs*.25,poRGB(s[@"backgroundColor"]),.86);
        for (NSUInteger i=first[r];i<first[r+1];i++) {
            NSDictionary *attrs = poWord(s,i);
            id line = lines[i];
            double advance = poWidth(line);
            BOOL hot = (NSInteger)i == active;
            if (hot) poRound(c,x-fs*.135,cy-fs*(.46+.1*pulse),advance+fs*.27,fs*(.92+.2*pulse),fs*.155,accent,.94);
            unsigned color = [attrs[@"color"] isKindOfClass:NSString.class] ? poRGB(attrs[@"color"]) : ink;
            if (hot) color = bright > 135 ? 0x0B1120 : 0xffffff;
            if (attrs) {
                NSString *face = poFont(nil,poFlag(attrs[@"bold"],YES),poFlag(attrs[@"italic"],NO));
                line = poLine(words[i],face,fs,0.);
            }
            poText(c,line,x,cy+fs*.345,color,!bg && !hot ? fs*.084 : 0.);
            if ([attrs[@"underline"] boolValue]) {
                poColor(c,color,1.);
                CGContextFillRect(c,CGRectMake(x,cy+fs*.43,advance,fs*.04));
            }
            x += advance + space;
        }
    }
}

static void poEmblem(CGContextRef c, BOOL orbit, unsigned ink, unsigned accent, double u) {
    const double progress = poEase(u/.95);
    if (orbit) {
        CGContextRotateCTM(c,-.29);
        for (int i=0;i<3;i++) {
            double a = 1.22+i*.12, b = .24+i*.1, theta = (i%2 ? 1. : -1.)*(u*1.85+i*1.4);
            poColor(c,i==1 ? ink : accent,.75);
            if (progress > 0.) {
                CGAffineTransform oval = CGAffineTransformMakeScale(a,b);
                CGMutablePathRef arc = CGPathCreateMutable();
                CGPathAddArc(arc,&oval,0,0,1,theta-2*M_PI*progress,theta,false);
                CGContextAddPath(c,arc);
                CGPathRelease(arc);
                CGContextSetLineWidth(c,.018);
                CGContextStrokePath(c);
            }
            poColor(c,ink,1.);
            CGContextFillEllipseInRect(c,CGRectMake(a*cos(theta)-.053,b*sin(theta)-.053,.106,.106));
        }
        poStar(c,0,0,.31,accent,1.);
    } else {
        CGContextRotateCTM(c,-.18+.08*sin(2*u));
        poColor(c,ink,1.);
        CGContextSetLineWidth(c,.023);
        CGContextMoveToPoint(c,-1.3,.32);
        CGContextAddCurveToPoint(c,-.25,.22,.04,-.18,1.12*progress,-.18*progress);
        CGContextStrokePath(c);
        for (int i=0;i<15;i++) {
            double q = i/15., z = poEase((u-q*.28)/.64);
            if (z <= 0.) continue;
            CGContextSaveGState(c);
            CGContextTranslateCTM(c,-.88+q*1.85,.16-.4*q+.033*cos(q*6));
            CGContextRotateCTM(c,(i%2 ? -1. : 1.)*(.83-.53*q)-.16+.11*sin(u*2+i));
            CGContextScaleCTM(c,z,z);
            poColor(c,i%3 ? accent : ink,z);
            CGContextMoveToPoint(c,0,0);
            CGContextAddCurveToPoint(c,.18,-.11,.39,-.09,.53,0);
            CGContextAddQuadCurveToPoint(c,.22,.1,0,0);
            CGContextFillPath(c);
            CGContextRestoreGState(c);
        }
    }
    for (int i=0;i<11;i++) {
        double z = poClamp((u-i*.13)/1.9);
        poStar(c,.76+z*(1.7+i%4),-.11-(.5+i%3*.33)*z+.21*sin(i+z*6),.04+.04*(i%3),i%2 ? accent : ink,sin(M_PI*z));
    }
}

static void poMotion(CGContextRef c, NSDictionary *pose, NSString *copy, double width, double fs, BOOL portrait) {
    NSDictionary *t = pose[@"title"], *s = t[@"style"], *m = s[@"motion"];
    unsigned ink = poRGB(t[@"color"]), accent = poRGB(m[@"accent"]);
    double u = [pose[@"seconds"] doubleValue];
    double alpha = [pose[@"alpha"] doubleValue]*poClamp([pose[@"remaining"] doubleValue]/.26)*poClamp((u+.04)/.17);
    CGContextSetAlpha(c,alpha);
    // Shape at a fixed em. A continuously keyed size then changes only
    // the matrix, without a new font and glyph layout on every frame.
    double em = fs/144.;
    CGContextScaleCTM(c,em,em);
    width /= em;
    fs = 144.;
    NSString *font = @"TimesNewRomanPS-ItalicMT";
    NSArray *lines = [copy componentsSeparatedByString:@"\n"];
    double limit = width*(portrait ? .84 : .444), widest = 0;
    for (NSString *line in lines) widest = fmax(widest,poWidth(poLine(line,font,fs,0.)));
    double fit = fmin(1.,limit/fmax(1.,widest));
    CGContextScaleCTM(c,fit,fit);
    double a = fs*.56, mid = -fs*(.76+(lines.count-1)*.5);
    if ([t[@"background"] boolValue]) {
        poRound(c,-widest*.5-fs*.18,mid-a,widest+fs*.36,-2*mid+a*1.6,fs*.12,poRGB(s[@"backgroundColor"]),.8);
    }
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,0,mid);
    CGContextScaleCTM(c,a,a);
    poEmblem(c,[m[@"design"] isEqual:@"orbit"],ink,accent,u);
    CGContextRestoreGState(c);
    for (NSUInteger j=0;j<lines.count;j++) {
        NSString *line = lines[j];
        id run = poLine(line,font,fs,0.);
        double base = fs*(.33+((double)j-(lines.count-1)*.5)), x = -poWidth(run)*.5;
        // As soon as every glyph has arrived, shape and draw the whole
        // line in one pass for the rest of the cue, even during a zoom.
        if (u+.065 >= .65+.28) {
            poText(c,run,x,base,ink,0.);
            continue;
        }
        for (NSUInteger i=0;i<line.length;) {
            NSRange r = [line rangeOfComposedCharacterSequenceAtIndex:i];
            double phase = poEase((u+.065-.28*i/line.length)/.65);
            if (phase>0.) {
                double dx = CTLineGetOffsetForStringIndex((__bridge CTLineRef)run,i,NULL);
                CGContextSaveGState(c);
                CGContextSetAlpha(c,alpha*phase);
                CGContextTranslateCTM(c,x+dx+(1.-phase)*fs*.17,base+(1.-phase)*fs*.36);
                CGContextRotateCTM(c,(1.-phase)*.13);
                poText(c,poLine([line substringWithRange:r],font,fs,0.),0,0,ink,0.);
                CGContextRestoreGState(c);
            }
            i = NSMaxRange(r);
        }
    }
    if (u <= .2) return;
    CGContextSetAlpha(c,alpha*poEase((u-.2)/.43));
    CGContextTranslateCTM(c,0,fs*(.63+(lines.count-1)*.5+(1.-poEase(u/.85))*.15));
    double sub = fs*.146, span = 0.;
    NSString *label = [m[@"label"] uppercaseString];
    if (label.length) {
        id line = poLine(label,@"Arial-BoldMT",sub,sub*.23);
        double textWidth = poWidth(line);
        span = fmin(limit/fit*.85,textWidth);
        CGContextSaveGState(c);
        CGContextScaleCTM(c,span/fmax(1.,textWidth),1.);
        poText(c,line,-textWidth*.5,sub*.68,ink,0.);
        CGContextRestoreGState(c);
    }
    poColor(c,accent,1.);
    CGContextSetLineWidth(c,fmax(1.5/em,fs*.012));
    for (int sign=-1;sign<=1;sign+=2) {
        double x = sign*(span*.5+fs*.11);
        CGContextMoveToPoint(c,x,sub*.33);
        CGContextAddLineToPoint(c,x+sign*fs*.45*poEase((u-.16)/.6),sub*.33);
    }
    CGContextStrokePath(c);
}

static BOOL poImage(CGContextRef c, CGColorSpaceRef space, const uint8_t *src,
                    size_t w, size_t h, CGRect rect) {
    if (!src || !w || !h) return NO;
    // Retain independent artwork, never a borrowed pointer into Rust.
    // The static plate and the locator are shared by repeated draws.
    NSMutableDictionary *scratch = NSThread.currentThread.threadDictionary;
    NSCache *images = scratch[@"Producer.Motion.Plates"];
    if (!images) {
        images = [NSCache new];
        images.countLimit = 6;
        images.totalCostLimit = 4*1024*1024;
        scratch[@"Producer.Motion.Plates"] = images;
    }
    NSData *key = [NSData dataWithBytes:src length:w*h*4];
    NSArray *pair = @[key,@(w)];
    id cached = [images objectForKey:pair];
    if (!cached) {
        NSMutableData *rgba = [key mutableCopy];
        uint8_t *p = rgba.mutableBytes;
        for (size_t i=0;i<w*h*4;i+=4) {
            for (int k=0;k<3;k++) p[i+k] = ((unsigned)p[i+k]*p[i+3]+127)/255;
        }
        CGDataProviderRef bytes = CGDataProviderCreateWithCFData((__bridge CFDataRef)rgba);
        if (!bytes) return NO;
        cached = CFBridgingRelease(CGImageCreate(w,h,8,32,w*4,space,
            kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast,bytes,NULL,false,kCGRenderingIntentDefault));
        CGDataProviderRelease(bytes);
        if (!cached) return NO;
        [images setObject:cached forKey:pair cost:w*h*8];
    }
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,rect.origin.x,rect.origin.y+rect.size.height);
    CGContextScaleCTM(c,1,-1);
    // Plate artwork already matches the canvas pixel density. Avoid
    // resampling a 1:1 texture while its small dial changes every frame.
    CGAffineTransform ct = CGContextGetCTM(c);
    if (ct.b == 0 && ct.c == 0 && ct.a*rect.size.width == w && ct.d*rect.size.height == h) {
        CGContextTranslateCTM(c,(round(ct.tx)-ct.tx)/ct.a,(round(ct.ty)-ct.ty)/ct.d);
        CGContextSetInterpolationQuality(c,kCGInterpolationNone);
    }
    CGContextDrawImage(c,(CGRect){CGPointZero,rect.size},(__bridge CGImageRef)cached);
    CGContextRestoreGState(c);

    return YES;
}

static BOOL poPlate(CGContextRef c, CGColorSpaceRef space, NSDictionary *pose, const POPlate *p,
                    double width, double height, double scale) {
    NSDictionary *plate = pose[@"title"][@"style"][@"plate"];
    double opacity = [pose[@"alpha"] doubleValue]*[plate[@"opacity"] doubleValue];
    if (!plate || opacity == 0.) return YES;
    CGContextSaveGState(c);
    CGContextSetAlpha(c,opacity);
    double x = width*[pose[@"left"] doubleValue];
    double w = width*[plate[@"width"] doubleValue], h = height*[plate[@"height"] doubleValue];
    BOOL ok = YES;
    if (p->pixels) {
        w = p->width/scale;
        h = p->height/scale;
        ok = poImage(c,space,p->pixels,p->width,p->height,CGRectMake(x,-h*.5,w,h));
        if (ok && p->point) {
            double a = -M_PI_4 + 2*M_PI*[pose[@"seconds"] doubleValue]/p->seconds;
            double side = p->side/scale;
            double px = x+w+fmin(w,h)*(p->radius*cos(a)-.61);
            double py = h*p->radius*sin(a);
            ok = poImage(c,space,p->point,p->side,p->side,CGRectMake(px-side*.5,py-side*.5,side,side));
        }
    } else {
        double band = fmin(width*.006,w*.5);
        poColor(c,poRGB(plate[@"accent"]),1.);
        CGContextFillRect(c,CGRectMake(x,-h*.5,band,h));
        poColor(c,poRGB(plate[@"fill"]),1.);
        CGContextFillRect(c,CGRectMake(x+band,-h*.5,w-band,h));
    }
    CGContextRestoreGState(c);
    return ok;
}

static void poPlain(CGContextRef c, NSDictionary *pose, NSString *copy, double width, double fs) {
    NSDictionary *t = pose[@"title"], *s = t[@"style"];
    NSString *face = s[@"font"] ?: @"bold";
    BOOL bold = [face isEqual:@"bold"] || [face isEqual:@"mono"], italic = [face isEqual:@"italic"];
    BOOL styled = s[@"animation"] || s[@"plate"] || [s[@"words"] count];
    BOOL bg = [t[@"background"] boolValue], shadow = [s[@"shadow"] boolValue];
    unsigned ink = poRGB(t[@"color"]);
    double align = [s[@"align"] isEqual:@"left"] ? 0. : [s[@"align"] isEqual:@"right"] ? 1. : .5;
    double leading = fs*(1.12+[s[@"lineSpacing"] doubleValue]);
    double pad = styled ? 12. : fs/3.;
    NSString *font = poFont(face,bold,italic);
    double gap = poWidth(poLine(@" ",font,fs,0.));
    NSMutableArray *rows = [NSMutableArray new], *lengths = [NSMutableArray new];
    NSUInteger idx = 0;
    for (NSString *line in [copy componentsSeparatedByString:@"\n"]) {
        NSMutableArray *row = [NSMutableArray new];
        double length = 0.;
        for (NSString *w in poWords(line)) {
            NSDictionary *attr = poWord(s,idx++);
            NSString *f = poFont(face,poFlag(attr[@"bold"],bold),poFlag(attr[@"italic"],italic));
            id run = poLine(w,f,fs,0.);
            double advance = poWidth(run);
            if (length && length+gap+advance > width) {
                [rows addObject:row];
                [lengths addObject:@(length)];
                length = 0.;
                row = [NSMutableArray new];
            }
            [row addObject:@[run,attr ?: @{}]];
            length += (length ? gap : 0.)+advance;
        }
        [rows addObject:row];
        [lengths addObject:@(length)];
    }
    for (NSUInteger i=0;i<rows.count;i++) {
        double length = [lengths[i] doubleValue], x = -length*align;
        double y = ((double)i-(rows.count-1)*.5)*leading;
        if (bg) {
            poColor(c,poRGB(s[@"backgroundColor"]),.72);
            CGContextFillRect(c,CGRectMake(x-pad,y-fs*.5-pad,length+2*pad,fs+2*pad));
        }
        for (NSArray *pair in rows[i]) {
            id run = pair[0];
            NSDictionary *attr = pair[1];
            unsigned color = [attr[@"color"] isKindOfClass:NSString.class] ? poRGB(attr[@"color"]) : ink;
            double advance = poWidth(run);
            if (shadow) poText(c,run,x+fs/24.,y+fs*.38,0,0.);
            poText(c,run,x,y+fs*.345,color,[s[@"stroke"] boolValue] ? fmax(1.,fs/30.) : 0.);
            if ([attr[@"underline"] boolValue]) {
                poColor(c,color,1.);
                CGContextFillRect(c,CGRectMake(x,y+fs*.43,advance,fs*.04));
            }
            x += advance+gap;
        }
    }
}

// CoreGraphics draws premultiplied alpha. Metal's timeline compositor takes
// straight RGBA. Skip transparent blocks and opaque pixels without a divide.
static void poStraight(uint8_t *bytes, size_t length) {
    for (size_t offset=0;offset<length;offset+=64) {
        uint64_t block[8];
        memcpy(block,bytes+offset,sizeof(block));
        if (!(block[0]|block[1]|block[2]|block[3]|block[4]|block[5]|block[6]|block[7])) continue;
        for (size_t i=offset;i<offset+64;i+=4) {
            unsigned a = bytes[i+3];
            if (!a || a == 255) continue;
            unsigned factor = (255u*65536u+a/2)/a;
            for (size_t j=i;j<i+3;j++) {
                unsigned v = (bytes[j]*factor+32768)>>16;
                bytes[j] = v > 255 ? 255 : v;
            }
        }
    }
}

int producer_fast_overlay(const uint8_t *json, size_t len, const POPlate *plates,
                          size_t count, size_t w, size_t h, uint8_t *out) {
    if (!json || !len || !plates || !count || !out || !w || !h || w>1920 || h>1920 ||
        (w*h)%16 != 0) return 0;
    @autoreleasepool {
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!space) return 0;
        CGContextRef c = NULL;
        @try {
            NSData *data = [NSData dataWithBytesNoCopy:(void *)json length:len freeWhenDone:NO];
            NSArray *request = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
            if (![request isKindOfClass:NSArray.class] || request.count != 3) return 0;
            NSArray *poses = request[2];
            if (![poses isKindOfClass:NSArray.class] || poses.count != count) return 0;
            memset(out,0,w*h*4);
            c = CGBitmapContextCreate(out,w,h,8,w*4,space,kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
            if (!c) return 0;
            BOOL portrait = h>w;
            double width = portrait ? 1080. : 1920., height = portrait ? 1920. : 1080., scale = w/width;
            CGContextTranslateCTM(c,0,h);
            CGContextScaleCTM(c,scale,-scale);
            CGContextSetLineJoin(c,kCGLineJoinRound);
            CGContextSetLineCap(c,kCGLineCapRound);
            CGContextSetShouldSmoothFonts(c,false);
            for (NSUInteger i=0;i<count;i++) {
                NSDictionary *pose = poses[i], *t = pose[@"title"], *s = t[@"style"];
                NSString *copy = [s[@"uppercase"] boolValue] ? [t[@"text"] uppercaseString] : t[@"text"];
                double fs = height*[pose[@"size"] doubleValue];
                CGContextSaveGState(c);
                CGContextTranslateCTM(c,width*[pose[@"x"] doubleValue],height*[pose[@"y"] doubleValue]);
                CGContextRotateCTM(c,[pose[@"angle"] doubleValue]*M_PI/180.);
                CGContextScaleCTM(c,[pose[@"sx"] doubleValue],[pose[@"sy"] doubleValue]);
                CGContextSetAlpha(c,poClamp([pose[@"alpha"] doubleValue]));
                if ([s[@"motion"][@"design"] isEqual:@"spoken"]) {
                    poSpoken(c,pose,copy,width,fs);
                } else if (s[@"motion"]) {
                    poMotion(c,pose,copy,width,fs,portrait);
                } else {
                    if (!poPlate(c,space,pose,&plates[i],width,height,scale)) return 0;
                    poPlain(c,pose,copy,width,fs);
                }
                CGContextRestoreGState(c);
            }
            CGContextFlush(c);
        } @catch (NSException *exception) {
            return 0;
        } @finally {
            if (c) CGContextRelease(c);
            CGColorSpaceRelease(space);
        }
        poStraight(out,w*h*4);
        return 1;
    }
}
