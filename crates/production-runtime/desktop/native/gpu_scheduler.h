#pragma once
#import <Metal/Metal.h>

// Per-device work classes on the integrated Apple GPU. Live submission never
// waits on an editorial GPU job. Keep each owner's queue and ordering intact.
typedef enum {
    ProducerGPUProgram = 0,
    ProducerGPUWriter = 1,
    ProducerGPUTimeline = 2,
    ProducerGPUMotion = 3,
} ProducerGPUWork;
// Mark one short CPU encode window per Program pair, before the first
// command is visible to Metal. A failed encode expires on its own.
void producer_gpu_begin_program(void);
void producer_gpu_commit(id<MTLCommandBuffer> command, ProducerGPUWork work);
