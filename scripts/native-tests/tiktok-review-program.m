// Use the shipping player, compositor, mixer and segmented program writer with synthetic media.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import "room.h"
#import "brand_review_metrics.h"
#import <stdatomic.h>

extern void nr_review_page(const char *);
extern bool nr_review_open(const char *);
extern void nr_review_close(void);
extern void nr_review_mix(float *, size_t, double);

typedef struct {
    FILE *files[2];
    atomic_uint done;
    atomic_bool failed;
} Recording;

static int segment(void *ctx, uint64_t session, uint32_t track, uint32_t kind, const void *data,
                   size_t length, const NRSpan *spans, size_t count) {
    Recording *output = ctx;
    if (track > 1 || session != 1) return 0;
    switch (kind) {
        case 0: case 1:
            return fwrite(data, 1, length, output->files[track]) == length;
        case 2:
            atomic_fetch_or(&output->done, 1u << track);
            return 1;
        default:
            fprintf(stderr, "Recording failed: %.*s\n", (int)length, (const char *)data);
            atomic_store(&output->failed, true);
            return 0;
    }
}

static void status(void *ctx, uint32_t lane, const char *message) {
    fprintf(stderr, "Native status %u: %s\n", lane, message);
}

static void pump(double until) {
    while (nr_host_time() < until) {
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.002]];
    }
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc != 4 || !MTLCreateSystemDefaultDevice()) {
            fprintf(stderr, "A Metal-capable Mac and a fixture URL plus two output paths are required.\n");
            return 2;
        }
        Recording recording = {};
        for (int i = 0; i < 2; i++) {
            recording.files[i] = fopen(argv[i+2], "wb");
            if (!recording.files[i]) return 2;
        }
        void *room = nr_create(&recording, NULL, NULL, status);
        if (!room) return 2;
        NSDictionary *post = @{@"id":@"123", @"url":[NSString stringWithUTF8String:argv[1]],
                               @"stats":@[@"11", @"2", @"1", @"0", @"0"]};
        NSData *data = [NSJSONSerialization dataWithJSONObject:post options:0 error:nil];
        NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        nr_review_page([NSString stringWithFormat:@"[%@]", json].UTF8String);
        pump(nr_host_time() + 1);
        NRRecordTrack tracks[] = {{320,180,0}, {180,320,1}};
        if (!nr_prepare(room, tracks[0].width, tracks[0].height, tracks[1].width, tracks[1].height)) {
            fprintf(stderr, "Could not allocate the program surfaces.\n");
            return 2;
        }
        double origin = nr_host_time() + 0.5;
        if (!nr_record_start(room, 1, origin, tracks, 2, segment)) return 2;
        void *sources[8] = {};
        float grades[8][4] = {};
        NRDraw draws[] = {
            {.rect={0,0,1,1}, .color={0,0,1,1}, .color_to={0,0,1,1}, .uv={0,0,1,1}, .metrics={0,320,180,0}, .opacity=1},
            {.rect={0.15,0.10,0.70,0.80}, .color={0.02,0.03,0.04,1}, .color_to={0.02,0.03,0.04,1}, .uv={0,0,1,1}, .metrics={0,224,144,0}, .opacity=1, .kind=6}
        };
        // Render at 30 fps and write the exact 48 kHz stereo samples the program mix supplies.
        for (int block = 0; block < 600 && !atomic_load(&recording.failed); block++) {
            @autoreleasepool {
                double pts = origin + block / 100.0;
                pump(pts + 0.04);
                if (block == 60 && !nr_review_open(json.UTF8String)) return 1;
                if (block == 480) nr_review_close();
                float pcm[960] = {};
                nr_review_mix(pcm, 480, pts);
                nr_record_audio(room, pcm, NULL, 480, pts);
                if (block * 30 / 100 != (block + 1) * 30 / 100) {
                    for (uint32_t i = 0; i < 2; i++) {
                        bool playing = nr_review_selection() != 0;
                        nr_render(room, i, tracks[i].width, tracks[i].height,
                                  draws, playing ? 2 : 1, sources, grades, NULL, NULL, pts, 1);
                    }
                }
            }
        }
        pump(nr_host_time() + 0.1);
        nr_record_stop(room);
        double deadline = nr_host_time() + 12;
        while (atomic_load(&recording.done) != 3 && !atomic_load(&recording.failed) && nr_host_time() < deadline)
            pump(nr_host_time() + 0.02);
        bool finalized = atomic_load(&recording.done) == 3 && !atomic_load(&recording.failed);
        nr_stop(room);
        for (int i = 0; i < 2; i++) fclose(recording.files[i]);
        NRReviewMetrics metrics = {};
        nr_review_metrics(&metrics);
        printf("Post frames landscape=%llu portrait=%llu audible blocks=%llu\n",
               metrics.rendered[0], metrics.rendered[1], metrics.audibleBlocks);
        return (finalized && metrics.rendered[0] >= 15 && metrics.rendered[1] >= 15 && metrics.audibleBlocks >= 25) ? 0 : 1;
    }
}
