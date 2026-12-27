#include <stdatomic.h>
// Feedback is per room. The first output latches one quality for the pair.
// Keep terminal passes at delivery resolution, including all overlays.
typedef enum { NRLive, NRStudio, NRCinema } NRMode;
typedef struct {
    NRMode mode;
    atomic_uint desired,paired;
    unsigned hot,cool;
} NRQuality;
static void qualitySample(NRQuality *q,double ms) {
    if(q->mode==NRCinema || !isfinite(ms) || ms<=0)return;
    unsigned tier=atomic_load(&q->desired);
    // Sample the elapsed queue + GPU time of the second output.
    q->hot=ms>27 ? q->hot+1:0;
    q->cool=ms<17 ? q->cool+1:0;
    unsigned limit=q->mode==NRLive?3:1;
    if(q->hot>=4 && tier<limit){atomic_store(&q->desired,tier+1);q->hot=0;}
    if(q->cool>=120 && tier){atomic_store(&q->desired,tier-1);q->cool=0;}
}
static unsigned qualityExtent(unsigned n,unsigned tier){
    static const unsigned eighths[]={8,7,6,5};
    if(!tier||n<256)return n;
    return ((n*eighths[MIN(tier,3)]+8)/16)*2;
}
