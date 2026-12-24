// Run scripts/check-motion-vectors.sh on a Metal Mac. Include the compositor
// here to exercise the actual fast path without exporting test-only symbols.
#include "../motion_compositor.m"

static int checkFrames(void) {
    NSString *shader = [NSString stringWithContentsOfFile:@"motion_compositor.metal"
                                                encoding:NSUTF8StringEncoding error:nil];
    if (!shader) return 1;
    prepareProgram(shader.UTF8String);
    if (!opticalPaint || !pipeline) return 2;
    uint8_t gpu[320*181*4], cpu[sizeof(gpu)];
    int tests=0, worst=0;
    for (int v=0;v<2;v++)
    for (int kind=23;kind<25;kind++)
    for (int inverse=0;inverse<2;inverse++)
    for (int blur=0;blur<2;blur++)
    for (int turn=0;turn<6;turn++) {
        // Opaque backdrop catches accidental deletion outside inverted masks.
        float l[2][164]={
            {0,.5,.5,1,0,1,1,0,0,.31,.2,.1,.2,.1,.15},
            {kind,.2+turn*.14,.39,.33,turn*23,.9,.12,0,.09,.82,.12,.19,.21,.26,.93,
             1,5,inverse,blur,kind==23?1:0,-.85,-.7,.47,-.5,.84,.21,.1,.11,-.56,.65}
        };
        for (int n=0;n<4;n++) {
            float *q=l[1]+148+n*4;
            q[0]=l[1][1]+.04*n;
            q[1]=.54-.02*n;
            q[2]=.32+.01*n;
            q[3]=l[1][4]+9*n;
        }
        if (turn>2) {
            // Exercise both words of the edge index and full opacity culling.
            l[1][16]=64;
            l[1][5]=1;
            for (int i=0;i<64;i++) {
                float t=6.2831853f*i/64.f;
                l[1][20+i*2]=(.84f+.1f*cosf(5*t))*cosf(t);
                l[1][21+i*2]=(.73f+.16f*sinf(7*t))*sinf(t);
            }
        }
        MCFrame f={v?181:320,v?320:181,2};
        MCLayer params[2]={0};
        if (!materialize(f,0,0,&l[0][0],params)) return 3;
        if (!drawGPU(f,params,gpu,NULL)) return 4;
        drawCPU(f,params,cpu);
        for (size_t i=0;i<sizeof(gpu);i++) {
            int d=abs(gpu[i]-cpu[i]);
            if (d>worst) worst=d;
            if (d>1) {
                fprintf(stderr,"v=%d kind=%d inverse=%d blur=%d turn=%d byte=%zu GPU=%d CPU=%d\n",
                        v,kind,inverse,blur,turn,i,gpu[i],cpu[i]);
                return 5;
            }
        }
        tests++;
    }
    printf("%d Metal vs CPU vector and mask comparisons, largest channel difference %d\n",tests,worst);
    return 0;
}
// Exercise the same packed layer ABI on the live GPU and the software path.
// Antialiasing at subpixel edges can vary, so measure premultiplied error.
static int checkProceduralFrames(void) {
    uint8_t gpu[192*108*4], cpu[sizeof(gpu)], again[sizeof(gpu)];
    for (int kind=25;kind<=31;kind++)
    for (int tall=0;tall<2;tall++) {
        MCFrame f={tall?108:192,tall?192:108,1};
        float row[164]={kind,.5f,.55f,.38f,12.f,1.f,.38f,1.f,.46f,
                        1.f,.05f,.34f,.88f,.93f,1.f};
        if(kind==28)row[6]=.64f;
        if(kind==29){row[20]=tall?11:1;row[21]=tall?2:0;row[22]=.18f;}
        if(kind==31)row[8]=.9f;
        if(kind==26)row[6]=tall?0.f:1.f;
        MCLayer p={0};
        if(!materialize(f,42,1.5f,row,&p) || !drawGPU(f,&p,gpu,NULL))return 6;
        drawCPU(f,&p,cpu);
        double sum=0;
        unsigned long visible=0;
        for(size_t i=0;i<sizeof(gpu);i+=4) {
            visible+=gpu[i+3];
            sum+=abs(gpu[i+3]-cpu[i+3]);
            for(int c=0;c<3;c++)
                sum+=abs(gpu[i+c]*gpu[i+3]-cpu[i+c]*cpu[i+3])/255.;
        }
        if(visible<1000 || sum>sizeof(gpu)*1.5) {
            fprintf(stderr,"kind %d tall %d mean error %.4f opacity %lu\n",kind,tall,sum/sizeof(gpu),visible);
            return 7;
        }
        // Solids use an absolute yaw, independent of wall time.
        if(kind==29)row[7]=-.5f;
        if(!materialize(f,42,3.f,row,&p) || !drawGPU(f,&p,again,NULL) ||
           !memcmp(again,gpu,sizeof(gpu)))return 8;
        if(kind==29)row[7]=1.f;
        if(!materialize(f,42,1.5f,row,&p) || !drawGPU(f,&p,again,NULL) ||
           memcmp(again,gpu,sizeof(gpu)))return 9;
    }
    puts("14 procedural GPU/CPU and seek comparisons passed");
    return 0;
}
int main(void) {
    @autoreleasepool { int result=checkFrames(); return result ? result : checkProceduralFrames(); }
}
