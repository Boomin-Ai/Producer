// AIC Brand Review. One print for each saved post, in row-major order.
// Usage: posters OUT.png manifest.json. Optional "image" paths are local
// and relative to the manifest. Missing covers use original data graphics.
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>

enum { W=600, H=800, Ink=0x10111A, Paper=0xFFFAE6, Acid=0xDCFF27, Blue=0x234BFF, Flame=0xFF5722 };
typedef struct { int field, pattern, face, rim; CGFloat angle; } Edition;
static const Edition series[]={
    {Acid,Ink,Paper,Blue,.09}, {Blue,Paper,Acid,Flame,-.08}, {Flame,Paper,Paper,Ink,.05},
    {Ink,Acid,Acid,Blue,-.04}, {Paper,Blue,Flame,Paper,.11}, {Blue,Ink,Paper,Acid,-.075}
};

static void paint(CGContextRef c,int rgb) {
    CGFloat r=(rgb>>16)/255., g=((rgb>>8)&255)/255., b=(rgb&255)/255.;
    CGContextSetRGBFillColor(c,r,g,b,1);
    CGContextSetRGBStrokeColor(c,r,g,b,1);
}
static void rect(CGContextRef c,int color,double x,double y,double w,double h) {
    paint(c,color);
    CGContextFillRect(c,CGRectMake(x,y,w,h));
}
static void text(CGContextRef c,NSString *s,double x,double y,double maxWidth,double h,
                 double tracking,int color,BOOL condensed) {
    CTFontRef f=CTFontCreateWithName(condensed?CFSTR("HelveticaNeue-CondensedBlack"):CFSTR("HelveticaNeue-Bold"),100,NULL);
    NSDictionary *attr=@{(__bridge id)kCTFontAttributeName:(__bridge id)f,
                         (__bridge id)kCTKernAttributeName:@(tracking),
                         (__bridge id)kCTForegroundColorFromContextAttributeName:@YES};
    NSAttributedString *a=[[NSAttributedString alloc] initWithString:s attributes:attr];
    CTLineRef l=CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)a);
    CGRect box=CTLineGetBoundsWithOptions(l,kCTLineBoundsUseGlyphPathBounds);
    if (!CGRectIsEmpty(box)) {
        double sy=h/box.size.height;
        CGContextSaveGState(c);
        CGContextTranslateCTM(c,x,y);
        CGContextScaleCTM(c,MIN(sy,maxWidth/box.size.width),sy);
        CGContextSetTextMatrix(c,CGAffineTransformIdentity);
        CGContextSetTextPosition(c,-CGRectGetMidX(box),-CGRectGetMidY(box));
        paint(c,color);
        CTLineDraw(l,c);
        CGContextRestoreGState(c);
    }
    CFRelease(l);
    CFRelease(f);
}
static void burst(CGContextRef c,double x,double y,int count,double inner,double outer,double angle,int color) {
    paint(c,color);
    for(int i=0;i<2*count;i++) {
        double a=i*M_PI/count+angle, r=i%2?inner:outer;
        (i?CGContextAddLineToPoint:CGContextMoveToPoint)(c,x+r*cos(a),y+r*sin(a));
    }
    CGContextClosePath(c);
    CGContextFillPath(c);
}
static void ring(CGContextRef c,double rx,double ry,double width,int color) {
    paint(c,color);
    CGContextSetLineWidth(c,width);
    CGContextStrokeEllipseInRect(c,CGRectMake(-rx,-ry,rx*2,ry*2));
}
static void art(CGContextRef c,int n,Edition e) {
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,300,414);
    switch(n) {
    case 0: // Woodcut rays
        burst(c,-112,-14,34,55,560,.2,Ink);
        burst(c,196,186,4,19,67,0,Blue);
        burst(c,243,149,4,9,30,0,Paper);
        break;
    case 1: // Wireframe orbit
        for(int j=0;j<23;j++) {
            CGContextRotateCTM(c,.115);
            ring(c,322,120,3.4,Paper);
        }
        burst(c,-205,126,4,19,68,0,Acid);
        burst(c,195,-135,4,13,46,.22,Paper);
        break;
    case 2: // Ripples
        CGContextTranslateCTM(c,185,160);
        for(int i=0;i<24;i++)ring(c,35+i*28,35+i*28,3+18*(1.+cos(i*.55))*.5,Paper);
        burst(c,0,0,5,23,54,.31,Ink);
        burst(c,-398,-326,5,19,47,.37,Ink);
        break;
    case 3: // Grooves
        for(int i=0;i<51;i++)ring(c,55+6*i,55+6*i,i%8==0?4:1.2,i%8==0?Acid:0x738062);
        burst(c,-178,170,4,20,78,.1,Paper);
        burst(c,-227,197,4,8,26,.15,Acid);
        burst(c,198,-127,4,18,56,.1,Acid);
        break;
    case 4: // Checkerboard perspective
        CGContextRotateCTM(c,-.24);
        for(int j=-6;j<6;j++)for(int i=-6;i<6;i++)if((i+j)%2==0)
            rect(c,Blue,80*i,80*j,80,80);
        burst(c,210,193,9,38,52,0,Acid);
        break;
    case 5: // Turbine
        for(int j=0;j<30;j++){
            CGContextRotateCTM(c,2*M_PI/30);
            CGContextMoveToPoint(c,0,0);
            CGContextAddCurveToPoint(c,182,80,298,-150,452,-60);
            CGContextAddCurveToPoint(c,349,-25,183,90,0,0);
            paint(c,j%5==0?Acid:Ink);
            CGContextFillPath(c);
        }
        break;
    }
    CGContextRestoreGState(c);
}

static BOOL cover(CGContextRef c,NSString *image,NSString *directory,CGRect box) {
    if(![image isKindOfClass:NSString.class] || !image.length) return NO;
    NSString *file=image.isAbsolutePath?image:[directory stringByAppendingPathComponent:image];
    if(![NSFileManager.defaultManager isReadableFileAtPath:file])return NO;
    CGImageSourceRef src=CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:file],NULL);
    if(!src) return NO;
    NSDictionary *opts=@{(__bridge id)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
                         (__bridge id)kCGImageSourceCreateThumbnailWithTransform:@YES,
                         (__bridge id)kCGImageSourceThumbnailMaxPixelSize:@1600};
    CGImageRef im=CGImageSourceCreateThumbnailAtIndex(src,0,(__bridge CFDictionaryRef)opts);
    CFRelease(src);
    if(!im)return NO;
    double w=CGImageGetWidth(im),h=CGImageGetHeight(im);
    double scale=MAX(box.size.width/w,box.size.height/h);
    CGContextSetInterpolationQuality(c,kCGInterpolationHigh);
    CGContextDrawImage(c,CGRectMake(CGRectGetMidX(box)-w*scale/2,CGRectGetMidY(box)-h*scale/2,w*scale,h*scale),im);
    CGImageRelease(im);
    return YES;
}
static void card(CGContextRef c,NSDictionary *p,NSString *handle,int n,NSString *directory) {
    Edition e=series[n];
    rect(c,Ink,0,0,W,H);
    CGPoint crown[]={{18,761},{41,747},{56,770},{71,747},{94,761},{82,723},{30,723}};
    paint(c,Acid);
    CGContextAddLines(c,crown,sizeof(crown)/sizeof(CGPoint));
    CGContextFillPath(c);
    rect(c,Acid,30,711,52,7);
    burst(c,56,742,2,6,9,M_PI/2,Ink);
    text(c,handle,244,738,286,46,-3,Paper,YES);
    rect(c,Acid,419,708,151,61);
    text(c,[NSString stringWithFormat:@"POST %@",p[@"number"]],494,739,120,33,1,Ink,YES);
    // Preserve the post's upper title area in a tall frame. Place the
    // engagement readout alongside it so no statistics cover the subject.
    CGRect slot=CGRectMake(0,0,421,677);
    CGContextSaveGState(c);
    CGContextClipToRect(c,slot);
    BOOL photo=cover(c,p[@"image"],directory,slot);
    CGContextRestoreGState(c);
    NSArray *keys=@[@"likes",@"comments",@"shares",@"saves"];
    if(photo) {
        CGContextSaveGState(c);
        CGContextClipToRect(c,CGRectMake(421,475,179,202));
        CGContextTranslateCTM(c,318,298);
        CGContextScaleCTM(c,.64,.67);
        rect(c,e.field,0,161,W,515);
        art(c,n,e);
        CGContextRestoreGState(c);
        CGContextSaveGState(c);
        CGContextTranslateCTM(c,510,605);
        CGContextRotateCTM(c,e.angle);
        // Offset the black keyline in print space, independent of font metrics.
        for(int i=0;i<12;i++){
            double a=i*M_PI/6;
            text(c,[p[@"views"] stringValue],1+4*cos(a),3+4*sin(a),142,83,-3,Ink,YES);
        }
        for(int i=7;i>=0;i--)
            text(c,[p[@"views"] stringValue],-i,1-i,142,83,-3,Ink,YES);
        text(c,[p[@"views"] stringValue],1,3,142,83,-3,e.face,YES);
        rect(c,Ink,-63,-102,126,50);
        text(c,@"VIEWS",0,-77,101,25,6,Paper,NO);
        CGContextRestoreGState(c);
        rect(c,Paper,421,0,179,475);
        for(int i=0;i<4;i++){
            double y=410-116*i;
            if(i)rect(c,Ink,442,y+63,137,2);
            text(c,[p[keys[i]] stringValue],510,y+14,130,50,-2,Ink,YES);
            text(c,[keys[i] uppercaseString],510,y-29,135,21,4,Ink,YES);
        }
        rect(c,Ink,0,0,421,49);
        text(c,[p[@"date"] uppercaseString],210,25,270,19,9,Paper,NO);
        return;
    }
    CGRect field=CGRectMake(0,161,W,515);
    CGContextSaveGState(c);
    CGContextClipToRect(c,field);
    rect(c,e.field,0,161,W,515);
    art(c,n,e);
    CGContextTranslateCTM(c,300,444);
    CGContextRotateCTM(c,e.angle);
    NSString *views=[p[@"views"] stringValue];
    for(int i=13;i>=0;i--) text(c,views,-i,-i-4,498,243,-4,Ink,YES);
    text(c,views,4,4,498,243,-4,e.rim,YES);
    text(c,views,8,9,498,243,-4,e.face,YES);
    rect(c,Ink,-114,-205,228,73);
    text(c,@"VIEWS",0,-168,185,42,10,Paper,NO);
    CGContextRestoreGState(c);
    rect(c,Paper,0,0,W,161);
    for(int i=0;i<4;i++){
        double x=90+i*140;
        if(i)rect(c,Ink,x-71,55,2,84);
        text(c,[p[keys[i]] stringValue],x,112,107,51,-2,Ink,YES);
        text(c,[keys[i] uppercaseString],x,66,116,19,4,Ink,YES);
    }
    rect(c,Ink,31,36,538,2);
    text(c,[p[@"date"] uppercaseString],300,20,240,16,9,Ink,NO);
}
static BOOL valid(NSDictionary *p){
    if(![p isKindOfClass:NSDictionary.class] || ![p[@"date"] isKindOfClass:NSString.class])return NO;
    for(NSString *k in @[@"number",@"views",@"likes",@"comments",@"shares",@"saves"])
        if(![p[k] isKindOfClass:NSNumber.class] || [p[k] doubleValue]<0)return NO;
    return YES;
}
int main(int argc,char **argv){@autoreleasepool{
    if(argc!=3){fprintf(stderr,"Usage: posters OUT.png manifest.json\n");return 2;}
    NSString *path=@(argv[2]);
    NSData *data=[NSData dataWithContentsOfFile:path];
    NSDictionary *info=data?[NSJSONSerialization JSONObjectWithData:data options:0 error:nil]:nil;
    if(![info isKindOfClass:NSDictionary.class] || ![info[@"handle"] isKindOfClass:NSString.class] ||
       ![info[@"posts"] isKindOfClass:NSArray.class] || [info[@"posts"] count]!=6){
        fprintf(stderr,"Expected handle and six posts\n");return 2;
    }
    for(NSDictionary *p in info[@"posts"])if(!valid(p)){fprintf(stderr,"Missing post metrics or date\n");return 2;}
    CGColorSpaceRef rgb=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c=CGBitmapContextCreate(NULL,W*3,H*2,8,W*3*4,rgb,kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(rgb);
    if(!c)return 1;
    for(int i=0;i<6;i++){
        CGContextSaveGState(c);
        CGContextTranslateCTM(c,(i%3)*W,(1-i/3)*H);
        CGContextClipToRect(c,CGRectMake(0,0,W,H));
        card(c,info[@"posts"][i],info[@"handle"],i,path.stringByDeletingLastPathComponent);
        CGContextRestoreGState(c);
    }
    CGImageRef im=CGBitmapContextCreateImage(c);
    CGContextRelease(c);
    if(!im)return 1;
    CGImageDestinationRef dest=CGImageDestinationCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:@(argv[1])],CFSTR("public.png"),1,NULL);
    if(dest)CGImageDestinationAddImage(dest,im,NULL);
    BOOL success=dest && CGImageDestinationFinalize(dest);
    if(dest)CFRelease(dest);
    CGImageRelease(im);
    return success?0:1;
}}
