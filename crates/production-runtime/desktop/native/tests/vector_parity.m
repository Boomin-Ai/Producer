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
int main(void) {
    @autoreleasepool { return checkFrames(); }
}
