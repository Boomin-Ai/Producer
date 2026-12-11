#include <stdint.h>
typedef struct {
    uint64_t selection, rendered[2], firstFrameMicros[2], audibleBlocks;
} NRReviewMetrics;
uint64_t nr_review_selection(void);
void nr_review_frame_presented(uint64_t selection, unsigned output);
void nr_review_metrics(NRReviewMetrics *out);
