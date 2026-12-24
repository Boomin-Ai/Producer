// Local vector artwork for the inner dial. RGB stores neutral metal, acid
// enamel, and edge paint, in that order. The stage shader lights the masks.
#define main die_executable
#include "die.m"
#undef main
enum { CELL=768, WIDTH=CELL*3, HEIGHT=CELL*2 };
static void label(CGContextRef c,NSString *s,double y,double w,double h,int ink) {
    NSString *name=ink==2?@"HelveticaNeue-Bold":@"HelveticaNeue-CondensedBlack";
    CGPathRef path=typePath(s,name,ink==2?12:-3);
    CGContextSetRGBFillColor(c,ink==0,ink==1,ink==2,1);
    fit(c,path,0,y,w,h,ink==2?0:.105);
    CGPathRelease(path);
}
static void badge(CGContextRef c,int n) {
    CGContextSaveGState(c);
    CGContextTranslateCTM(c,0,295);
    CGContextSetLineWidth(c,12);
    CGContextSetLineCap(c,kCGLineCapRound);
    CGContextSetLineJoin(c,kCGLineJoinRound);
    CGContextSetRGBStrokeColor(c,0,1,0,1);
    if(n==0) { // Bell
        CGContextMoveToPoint(c,-56,-31);
        CGContextAddCurveToPoint(c,-20,-5,-55,43,0,43);
        CGContextAddCurveToPoint(c,55,43,20,-5,56,-31);
        CGContextClosePath(c); CGContextStrokePath(c);
        CGContextMoveToPoint(c,0,46);CGContextAddLineToPoint(c,0,56);
        CGContextMoveToPoint(c,-9,-51);CGContextAddLineToPoint(c,9,-51);CGContextStrokePath(c);
    } else if (n==1) {
        CGContextStrokeEllipseInRect(c,CGRectMake(-66,-66,132,132));
        label(c,@"A",0,64,70,0);
    } else if (n==2) {
        CGContextMoveToPoint(c,0,-30);CGContextAddLineToPoint(c,0,-50);
        CGContextMoveToPoint(c,-21,-50);CGContextAddLineToPoint(c,21,-50);
        CGContextStrokePath(c);
        CGContextAddArc(c,0,8,39,M_PI,M_PI*2,0);CGContextStrokePath(c);
        CGContextSetLineWidth(c,27);
        CGContextMoveToPoint(c,0,6);CGContextAddLineToPoint(c,0,46);CGContextStrokePath(c);
    } else if(n==3) {
        CGContextStrokeEllipseInRect(c,CGRectMake(-55,-55,110,110));
        CGContextStrokeEllipseInRect(c,CGRectMake(-27,-27,54,54));
        CGContextMoveToPoint(c,0,0);CGContextAddLineToPoint(c,64,64);CGContextStrokePath(c);
    } else {
        CGContextSetRGBFillColor(c,0,1,0,1);
        double pts[][2]={{3,58},{-53,-9},{-6,-9},{-27,-60},{55,13},{9,13},{31,58}};
        for(int i=0;i<7;i++){if(i)CGContextAddLineToPoint(c,pts[i][0],pts[i][1]);else CGContextMoveToPoint(c,pts[i][0],pts[i][1]);}
        CGContextClosePath(c);CGContextFillPath(c);
    }
    CGContextRestoreGState(c);
}
static void plate(CGContextRef c,int n) {
    badge(c,n);
    switch(n){
        case 0: label(c,@"OPENING",100,728,169,0); label(c,@"BELL",-92,512,184,1);break;
        case 1: label(c,@"Q&A",74,615,215,0);label(c,@"#PRODUCER",-110,764,108,1);break;
        case 2: label(c,@"GUEST",106,645,174,0);label(c,@"SPOTLIGHT",-82,799,157,1);break;
        case 3: label(c,@"BRAND",104,652,165,0);label(c,@"REVIEW",-85,724,167,1);break;
        case 4: label(c,@"THE",114,343,141,0);label(c,@"RANT",-76,725,208,1);break;
    }
    label(c,(@[@"01   /   05",@"JOIN THE SHOW",@"03   /   05",@"04   /   05",@"05   /   05"])[n],-280,n==1?336:230,43,2);
    CGContextSetRGBFillColor(c,0,0,1,1);
    for(int i=0;i<5;i++)CGContextFillRect(c,CGRectMake(-79+i*33,-355,26,i==n?17:5));
}
int main(int argc,char **argv){@autoreleasepool{
    if(argc!=2)return 2;
    CGColorSpaceRef rgb=CGColorSpaceCreateDeviceRGB();
    CGContextRef c=CGBitmapContextCreate(NULL,WIDTH,HEIGHT,8,WIDTH*4,rgb,kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(rgb);
    if(!c)return 1;
    CGContextSetRGBFillColor(c,0,0,0,1);CGContextFillRect(c,CGRectMake(0,0,WIDTH,HEIGHT));
    for(int n=0;n<5;n++){
        CGContextSaveGState(c);
        CGContextTranslateCTM(c,(n%3+.5)*CELL,(1.5-n/3)*CELL);
        CGContextScaleCTM(c,CELL/1024.,CELL/1024.);
        plate(c,n);
        CGContextRestoreGState(c);
    }
    CGImageRef im=CGBitmapContextCreateImage(c);
    CGImageDestinationRef dest=CGImageDestinationCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:@(argv[1])],CFSTR("public.png"),1,NULL);
    if(!dest)return 1;
    CGImageDestinationAddImage(dest,im,NULL);
    BOOL success=CGImageDestinationFinalize(dest);
    CFRelease(dest);CGImageRelease(im);CGContextRelease(c);
    return success?0:1;
}}
