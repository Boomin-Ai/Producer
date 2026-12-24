// Attention Is Currency • native medallion die
// xcrun clang -O2 -fobjc-arc -framework Foundation -framework CoreGraphics \
//   -framework CoreText -framework ImageIO die.m -o die
// ./die die.png [proof.png]
// All channels are material data. No lighting or scene imagery is encoded.
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <math.h>

enum { D = 1024, M = D*D };
typedef unsigned char Byte;
static Byte engraving[M], silver[M], lime[M], rgba[4*M];
static float temp[M], relief[M];

static CGContextRef layer(Byte *bytes, double v) {
    CGColorSpaceRef gray = CGColorSpaceCreateDeviceGray();
    CGContextRef c = CGBitmapContextCreate(bytes,D,D,8,D,gray,(CGBitmapInfo)kCGImageAlphaNone);
    CGColorSpaceRelease(gray);
    CGContextSetGrayFillColor(c,v,1);
    CGContextFillRect(c,CGRectMake(0,0,D,D));
    CGContextTranslateCTM(c, D/2, D/2);
    return c;
}
static void tone(CGContextRef c, double v) {
    CGContextSetGrayFillColor(c,v,1);
    CGContextSetGrayStrokeColor(c,v,1);
}
static void ring(CGContextRef c, double r, double w, double v) {
    tone(c,v);
    CGContextSetLineWidth(c,w);
    CGContextStrokeEllipseInRect(c,CGRectMake(-r,-r,2*r,2*r));
}
static void star(CGContextRef c,double x,double y,double r,double angle) {
    for(int i=0;i<10;i++){
        double a=i*M_PI/5+angle, rr=i%2==0?r:.456*r;
        if(i==0) CGContextMoveToPoint(c,x+sin(a)*rr,y+cos(a)*rr);
        else CGContextAddLineToPoint(c,x+sin(a)*rr,y+cos(a)*rr);
    }
    CGContextClosePath(c); CGContextFillPath(c);
}
static CGPathRef typePath(NSString *s, NSString *name,double tracking) CF_RETURNS_RETAINED {
    CTFontRef font=CTFontCreateWithName((__bridge CFStringRef)name,160,NULL);
    NSDictionary *attr=@{(__bridge NSString*)kCTFontAttributeName:(__bridge id)font,
                         (__bridge NSString*)kCTKernAttributeName:@(tracking)};
    NSAttributedString *label=[[NSAttributedString alloc] initWithString:s attributes:attr];
    CTLineRef line=CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)label);
    CGMutablePathRef p=CGPathCreateMutable();
    for(id runObj in (__bridge NSArray*)CTLineGetGlyphRuns(line)){
        CTRunRef run=(__bridge CTRunRef)runObj;
        for(int i=0;i<CTRunGetGlyphCount(run);i++){
            CGGlyph g; CGPoint pos;
            CTRunGetGlyphs(run,CFRangeMake(i,1), &g);
            CTRunGetPositions(run,CFRangeMake(i,1), &pos);
            CGPathRef path=CTFontCreatePathForGlyph(font,g,NULL);
            if(path){
                CGAffineTransform t=CGAffineTransformMakeTranslation(pos.x,pos.y);
                CGPathAddPath(p,&t,path); CGPathRelease(path);
            }
        }
    }
    CFRelease(line); CFRelease(font); return p;
}
static void fit(CGContextRef c, CGPathRef p, double x, double y, double w,double h,double shear) {
    CGRect box=CGPathGetPathBoundingBox(p);
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,x,y);
    CGContextConcatCTM(c,CGAffineTransformMake(1,0,shear,1,0,0));
    CGContextScaleCTM(c,w/box.size.width,h/box.size.height);
    CGContextTranslateCTM(c,-CGRectGetMidX(box),-CGRectGetMidY(box));
    CGContextAddPath(c,p); CGContextFillPath(c);
    CGContextRestoreGState(c);
}
static void arcWord(CGContextRef c,NSString *s,double extent,BOOL upper) {
    double h=28, r=452;
    for(int i=0;i<s.length;i++){
        NSString *ch=[s substringWithRange:NSMakeRange(i,1)];
        if([ch isEqualToString:@" "])continue;
        CGPathRef path=typePath(ch,@"HelveticaNeue-Bold",0);
        CGRect box=CGPathGetPathBoundingBox(path);
        double a=extent*((double)i/(s.length-1)-.5);
        CGContextSaveGState(c);
        CGContextRotateCTM(c,upper?-a:a);
        fit(c,path,0,upper?r:-r,h*box.size.width/box.size.height,h,0);
        CGContextRestoreGState(c); CGPathRelease(path);
    }
}
static void detail(CGContextRef c) {
    // Knurled edge, narrow wire bead and inscription band.
    ring(c,493,34,.29);
    ring(c,505,9,.67);
    ring(c,476,6,.56);
    ring(c,470,2,.025);
    ring(c,433,7,.51);
    ring(c,426,2,.018);
    tone(c,.62);
    for(int k=0;k<216;k++){
        CGContextSaveGState(c);
        CGContextRotateCTM(c,(2*M_PI/216)*k);
        CGContextFillRect(c,CGRectMake(-3.9,481,7.8,18));
        CGContextRestoreGState(c);
    }
    tone(c,.58);
    arcWord(c,@"ATTENTION IS",1.95,YES);
    arcWord(c,@"CURRENCY",1.66,NO);
    for(int side=-1;side<=1;side+=2){
        for(int k=-10;k<=10;k++) {
            double a=.039*k+.022;
            CGContextSaveGState(c);
            CGContextRotateCTM(c,side*(M_PI/2+a));
            double w=k%5==0?4:2.4, h=k%5==0?20:11;
            tone(c,.36); CGContextFillRect(c,CGRectMake(-w/2,452-h/2,w,h));
            CGContextRestoreGState(c);
        }
        for(int z=-1;z<=1;z+=2) {
            double a=z>0?1.08:.965;
            tone(c,.63);
            star(c,side*sin(a)*452,z*cos(a)*452,16,0);
        }
    }
    // Security lines drawn as interwoven waves between two turned circles.
    ring(c,395,1.8,.275);
    ring(c,326,2,.235);
    for(int k=0;k<8;k++){
        double phase=2*M_PI*k/8;
        tone(c,.198);
        CGContextSetLineWidth(c,1.35);
        for (int i=0;i<2048;i++){
            double a=2*M_PI*i/2048;
            double r=362+29*sin(24*a+phase)+2.8*sin(48*a-phase);
            double x=r*cos(a),y=r*sin(a);
            if(i==0) CGContextMoveToPoint(c,x,y);
            else CGContextAddLineToPoint(c,x,y);
        }
        CGContextClosePath(c); CGContextStrokePath(c);
    }
    // The two type lines share a clean, unbroken field.
    CGContextSaveGState(c);
    CGContextAddEllipseInRect(c,CGRectMake(-412,-412,824,824));
    CGContextClip(c);
    CGContextRotateCTM(c,.065);
    tone(c,.1);
    CGContextFillRect(c,CGRectMake(-414,-181,828,356));
    CGContextRestoreGState(c);
    tone(c,.51);
    for(int sign=-1;sign<=1;sign+=2){
        star(c,170*sign,251,22,0);
        star(c,223*sign,217,13,0);
        star(c,171*sign,-241,20,0);
        star(c,218*sign,-211,12,0);
    }
    CGPathRef monogram=typePath(@"AIC",@"HelveticaNeue-CondensedBlack",18);
    fit(c,monogram,0,-265,142,56,.12);
    CGPathRelease(monogram);
    for(int sign=-1;sign<=1;sign+=2) {
        CGContextSaveGState(c);
        CGContextScaleCTM(c,sign,1);
        CGContextMoveToPoint(c,85,-243);
        CGContextAddLineToPoint(c,142,-243);
        CGContextAddLineToPoint(c,85,-254);
        CGContextClosePath(c); CGContextFillPath(c);
        CGContextMoveToPoint(c,85,-262);
        CGContextAddLineToPoint(c,135,-262);
        CGContextAddLineToPoint(c,85,-272);
        CGContextClosePath(c); CGContextFillPath(c);
        CGContextRestoreGState(c);
    }
}
static void face(CGContextRef c,BOOL upper) {
    tone(c,1);
    CGContextSaveGState(c);
    CGContextRotateCTM(c,.065);
    CGPathRef path=typePath(upper?@"ATTENTION IS":@"CURRENCY",@"Impact",upper?5.5:2.5);
    if(upper) fit(c,path,2,80,780,130,.225);
    else fit(c,path,0,-78,774,163,.225);
    CGPathRelease(path);
    CGContextRestoreGState(c);
    if(!upper) {
        // Cut-out gemstone and separate band.
        static const CGPoint crown[]={
            {-111,306},{-46,260},{0,326},{46,260},{111,306},
            {78,218},{-78,218}
        };
        CGContextAddLines(c,crown,7); CGContextClosePath(c);
        static const CGPoint gem[]={{0,277},{14,255},{0,233},{-14,255}};
        CGContextAddLines(c,gem,4); CGContextClosePath(c); CGContextEOFillPath(c);
        CGContextFillRect(c,CGRectMake(-77,190,154,16));
    }
}
// Separable roll-off creates a continuous height field on the edge of each tool.
static void bevel(Byte *mask, double sigma, int n, BOOL base) {
    double kernel[21],sum=0;
    for (int k=-n;k<=n;k++) sum+=(kernel[k+n]=exp(-k*k/(2*sigma*sigma)));
    for (int k=0;k<=2*n;k++) kernel[k]/=sum;
    for (int y=0;y<D;y++) for(int x=0;x<D;x++) {
        double val=0;
        for(int k=-n;k<=n;k++) val+=mask[D*y+MIN(D-1,MAX(0,x+k))]*kernel[n+k];
        temp[y*D+x]=val;
    }
    for (int y=0;y<D;y++) for(int x=0;x<D;x++) {
        double val=0;
        for(int k=-n;k<=n;k++) val+=temp[D*MIN(D-1,MAX(0,y+k))+x]*kernel[n+k];
        int i=y*D+x;
        relief[i]=base?val:relief[i]+val*.899;
    }
}
static BOOL writePNG(Byte *pixels, NSString *path, int size){
    CGColorSpaceRef rgb=CGColorSpaceCreateDeviceRGB();
    CGContextRef c=CGBitmapContextCreate(pixels,size,size,8,4*size,rgb,
                       kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(rgb);
    CGImageRef im=CGBitmapContextCreateImage(c);
    CGImageDestinationRef dest=CGImageDestinationCreateWithURL(
       (__bridge CFURLRef)[NSURL fileURLWithPath:path],CFSTR("public.png"),1,NULL);
    if(!dest)return NO;
    CGImageDestinationAddImage(dest,im,NULL);
    BOOL success=CGImageDestinationFinalize(dest);
    CFRelease(dest); CGImageRelease(im); CGContextRelease(c); return success;
}
int main(int argc, char **argv) { @autoreleasepool {
    if(argc<2) {fprintf(stderr,"usage: die die.png [proof.png]\n");return 2;}
    CGContextRef base=layer(engraving,.10),a=layer(silver,0),b=layer(lime,0);
    detail(base); face(a,YES); face(b,NO);
    CGContextRelease(base); CGContextRelease(a); CGContextRelease(b);
    bevel(engraving,.93,3,YES);
    for(int i=0;i<M;i++)silver[i]=MAX(silver[i],lime[i]);
    bevel(silver,2.15,7,NO);
    for(int i=0;i<M;i++){
        rgba[4*i]=MIN(255,lround(relief[i])); rgba[4*i+1]=silver[i];
        rgba[4*i+2]=lime[i]; rgba[4*i+3]=255;
    }
    if(!writePNG(rgba,@(argv[1]),D))return 1;
    if(argc>2) {
        // Flat false-color proof of channel registration at half resolution.
        Byte proof[M];
        for(int y=0;y<D;y+=2)for(int x=0;x<D;x+=2){
            int i=y*D+x, j=y*D+x*2;
            double r=0,g=0,b=0;
            for(int k=0;k<4;k++){
                int p=4*(i+(k/2)*D+k%2);
                r+=rgba[p]*.25;g+=rgba[p+1]*.25;b+=rgba[p+2]*.25;
            }
            proof[j]=MIN(255,12+r*.82+g*.13-b*.15);
            proof[j+1]=MIN(255,r*.86+g*.12+b*.04);
            proof[j+2]=MIN(255,28+r*.92-b*.89);
            proof[j+3]=255;
        }
        if(!writePNG(proof,@(argv[2]),D/2))return 1;
    }
    return 0;
}}
