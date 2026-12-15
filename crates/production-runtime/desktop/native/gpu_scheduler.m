#import "gpu_scheduler.h"
#import <QuartzCore/QuartzCore.h>
#include <stdatomic.h>
#include <os/lock.h>
#include <math.h>
#include <pthread.h>
#include <errno.h>

// The compositor submits paired outputs at 30 Hz. Never enqueue editorial
// work on its command queue. The next live frame must be able to pass a slow
// decode, a synchronous export, or a cancelled timeline generation.
static const uint64_t period = 33333;
static atomic_uint_fast64_t programStart, lastProgram, lastWriter, pressureUntil, memoryUntil;
static atomic_uint programCount, privateCount;
static pthread_mutex_t admission = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t changed = PTHREAD_COND_INITIALIZER;

static uint64_t micros(void) { return (uint64_t)(CACurrentMediaTime()*1e6); }
static void extendDeadline(atomic_uint_fast64_t *value, uint64_t until) {
    uint_fast64_t old = atomic_load(value);
    while (old < until && !atomic_compare_exchange_weak(value, &old, until)) {}
}

// Pure policy, also exercised by unit tests. Two spare slots permit the next
// pair to encode while the previous pair is on the GPU. Under contention keep
// one pair outstanding, or just one draw while the live writer is overloaded.
uint32_t producer_gpu_limit(uint64_t sinceLive, uint64_t sinceWriter,
                            uint32_t pending, uint32_t pressure) {
    bool writer = sinceWriter < period*4;
    if (writer && (pressure || pending>1)) return 1;
    if (writer || pressure || pending>1) return 2;
    if (sinceLive < period*3) {
        // Leave room immediately before the next paired live submission.
        return sinceLive%period >= period-4000 || pending ? 2 : 3;
    }
    return 4;
}

void producer_gpu_begin_program(void) {
    extendDeadline(&programStart, micros());
}

// Queue depth alone cannot protect an empty queue. A private pair can land
// immediately ahead of both Program commands while they are being encoded.
// Yield just the opening of that slot and the lead-in to the next 30 Hz
// tick. Never reserve phantom ticks indefinitely after a pause or failure.
uint32_t producer_gpu_yield_us(uint64_t age) {
    const uint32_t opening = 900, lead = 900;
    if (age < opening) return (uint32_t)(opening - age);
    if (age >= period - lead && age < period + opening)
        return (uint32_t)(period + opening - age);
    return 0;
}

static uint32_t limit(uint64_t now) {
    uint64_t live = atomic_load(&lastProgram), writer = atomic_load(&lastWriter);
    return producer_gpu_limit(now >= live ? now-live : 0, now >= writer ? now-writer : 0,
        atomic_load(&programCount), now < atomic_load(&pressureUntil) || now < atomic_load(&memoryUntil));
}

uint32_t producer_gpu_pressure(void) {
    uint64_t now=micros();
    return (now < atomic_load(&pressureUntil) ? 1u : 0u)
         | (now < atomic_load(&memoryUntil) ? 2u : 0u)
         | (now < atomic_load(&lastWriter)+period*4 ? 4u : 0u);
}

// Admission is on the submitting worker only. Never hold a lock on a GPU
// callback, a drawable, audio, or the program thread while waiting. A stalled
// completion cannot wedge a seek. The mixer's slot count is the hard bound.
static void admit(ProducerGPUWork work, uint64_t start) {
    const uint64_t deadline = start + (work == ProducerGPUMotion ? 4000 : 1800);
    pthread_mutex_lock(&admission);
    uint64_t now=micros();
    while (now < deadline) {
        uint64_t live = atomic_load(&programStart);
        uint32_t yield = live ? producer_gpu_yield_us(now >= live ? now - live : 0) : 0;
        bool full = atomic_load(&privateCount) >= limit(now);
        if (!full && !yield) break;
        uint64_t wait = deadline - now;
        if (!full && yield < wait) wait = yield;
        struct timespec timeout = {0, (long)(wait*1000)};
        int rc = pthread_cond_timedwait_relative_np(&changed,&admission,&timeout);
        now=micros();
        if (rc && rc != ETIMEDOUT) break;
    }
    atomic_fetch_add(&privateCount,1);
    pthread_mutex_unlock(&admission);
}

// Bounded native timing history. Only readers sort and format values. A
// completion may skip one diagnostic sample, never wait for diagnostics.
enum { kHistory = 120 };
typedef struct { uint32_t admission, queue, gpu; } Sample;
typedef struct { Sample samples[kHistory]; unsigned head, count; } History;
static History history[3];
static os_unfair_lock timingLock = OS_UNFAIR_LOCK_INIT;

uint32_t producer_gpu_samples(uint32_t lane, uint32_t *out, uint32_t count) {
    if (lane>=3 || !out || count<kHistory*3) return 0;
    os_unfair_lock_lock(&timingLock);
    History *h=&history[lane];
    unsigned n=h->count;
    memcpy(out,h->samples,n*sizeof(Sample));
    os_unfair_lock_unlock(&timingLock);
    return n;
}
_Static_assert(sizeof(Sample)==3*sizeof(uint32_t),"telemetry ABI");
static uint32_t us(double seconds) {
    return (uint32_t)fmin(60000000.,fmax(0.,seconds*1e6));
}

void producer_gpu_commit(id<MTLCommandBuffer> command, ProducerGPUWork work) {
    const uint64_t requested=micros();
    const bool live=work<=ProducerGPUWriter;
    if (live) {
        extendDeadline(&lastProgram,requested);
        if (work==ProducerGPUWriter) extendDeadline(&lastWriter,requested);
        atomic_fetch_add(&programCount,1);
    } else {
        if (pthread_main_np()) atomic_fetch_add(&privateCount,1); else admit(work,requested);
    }
    const unsigned lane=live ? 0 : work==ProducerGPUTimeline ? 1 : 2;
    const double submitted=CACurrentMediaTime();
    [command addCompletedHandler:^(id<MTLCommandBuffer> cb) {
        if (live) {
            atomic_fetch_sub(&programCount,1);
        } else {
            pthread_mutex_lock(&admission);
            atomic_fetch_sub(&privateCount,1);
            pthread_cond_signal(&changed);
            pthread_mutex_unlock(&admission);
        }
        double begin=cb.GPUStartTime, end=cb.GPUEndTime;
        if (cb.status!=MTLCommandBufferStatusCompleted || !(end>begin && begin>0)) return;
        Sample value = {us(submitted-requested*1e-6), us(begin-submitted), us(end-begin)};
        if (value.queue>8000 || (live && value.gpu+value.queue>24000))
            extendDeadline(&pressureUntil,micros()+period*6);
        if (os_unfair_lock_trylock(&timingLock)) {
            History *h=&history[lane];
            h->samples[h->head]=value;
            h->head=(h->head+1)%kHistory;
            if (h->count<kHistory) h->count++;
            os_unfair_lock_unlock(&timingLock);
        }
    }];
    [command commit];
}

// Register once from a foreground worker, outside the real-time audio path.
void producer_gpu_watch_memory(void) {
    static dispatch_once_t once;
    static dispatch_source_t source;
    dispatch_once(&once,^{
        source=dispatch_source_create(DISPATCH_SOURCE_TYPE_MEMORYPRESSURE,0,
            DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL,
            dispatch_get_global_queue(QOS_CLASS_UTILITY,0));
        if (!source) return;
        dispatch_source_set_event_handler(source,^{ extendDeadline(&memoryUntil,micros()+10000000); });
        dispatch_resume(source);
    });
}
