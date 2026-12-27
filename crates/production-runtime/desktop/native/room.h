#include <stdint.h>
#include <stddef.h>
// Per geometry pass. Graph outputs and group selectors keep their independent 64-slot ABI.
#define NR_GEOMETRY_OBJECTS 128
#define NR_GEOMETRY_CLIP_BYTES (64u * 1024u * 1024u)
int nr_opaque_controls_preferred(void);
typedef void (*NRFrameCallback)(void*, uint32_t, void*, double, uint64_t);
typedef void (*NRAudioCallback)(void*, const float*, uint32_t, double);
typedef void (*NRStatusCallback)(void*, uint32_t, const char*);
typedef struct { float rect[4], uv[4], color[4]; float color_to[4], border[4], metrics[4], surface[4], accent[4], material[4], clip_grade[4]; float opacity; uint32_t kind, source, reserved, group; } NRDraw;
// The Metal shader consumes the prefix. The compositor reads the trailing group.
_Static_assert(offsetof(NRDraw, clip_grade) == 144, "NRDraw clip grade offset");
_Static_assert(offsetof(NRDraw, opacity) == 160, "NRDraw opacity offset");
_Static_assert(offsetof(NRDraw, group) == 176, "NRDraw compositor group offset");
_Static_assert(sizeof(NRDraw) == 180, "NRDraw array stride");
typedef struct { int64_t start,duration; int32_t rate,duration_rate; uint32_t media; } NRSpan;
typedef struct { uint32_t width,height,kind; } NRRecordTrack;
typedef int (*NRSegmentCallback)(void*,uint64_t,uint32_t,uint32_t,const void*,size_t,const NRSpan*,size_t);
void *nr_create(void*, NRFrameCallback, NRAudioCallback, NRStatusCallback);
uint64_t nr_camera_inventory_revision(void);
char *nr_captured_camera_id(void *handle);
char *nr_cameras(void);
void nr_camera_device(void*,const char*);
void nr_capture(void*, int, int, int);
void nr_capture_stop(void*, int);
typedef struct { const uint8_t *rgba; const char *value; uint32_t width,height; float font_size; uint32_t weight,align,single_line; } NRText;
typedef struct { const uint8_t *bytes; size_t length; } NRClipBytes;
typedef struct { const char *geometry,*source,*entry; uint32_t width,height; int32_t inputs[2]; float params[4]; uint64_t groups; const NRClipBytes *clips; size_t clipCount; } NRGraphSpec;
void *nr_text_cache(const NRText*,size_t,const NRGraphSpec*,size_t,char*,size_t);
typedef struct { uint32_t slot; float values[4]; } NRGraphParams;
void *nr_text_cache_params(void*,const NRGraphParams*,size_t);
void nr_text_cache_release(void*);
void nr_stop(void*);
int nr_prepare(void*, uint32_t, uint32_t, uint32_t, uint32_t);
void nr_configure_render_thread(void*, int private_preview);
int nr_render(void*, uint32_t, uint32_t, uint32_t, const NRDraw*, size_t, void**, const float (*)[4], void*, void*, double, uint64_t);
// Borrowed through nr_render_motion. Metal copies the uniforms before this returns.
typedef struct { uint32_t seed; float seconds; uint32_t count; float layers[16][164]; } NRMotionFrame;
_Static_assert(sizeof(NRMotionFrame)==10508, "NRMotionFrame stride");
int nr_render_motion(void*, uint32_t, uint32_t, uint32_t, const NRDraw*, size_t, void**, const float (*)[4], void*, void*, const NRMotionFrame*, double, uint64_t);
// Eight optional immutable source grades, resolved once for both outputs.
typedef struct {
    uint32_t flags[4];
    float eq[4], shadows[4], midtones[4], highlights[4];
    uint16_t curves[256][4];
} NRInputGrade;
_Static_assert(sizeof(NRInputGrade)==2128, "NRInputGrade stride");
int nr_render_graded(void*, uint32_t, uint32_t, uint32_t, const NRDraw*, size_t, void**, const float (*)[4], const NRInputGrade *const *, void*, void*, const NRMotionFrame*, double, uint64_t);
// The outgoing composition borrows the current frame's input textures.
// Draws and caches remain valid until command encoding returns.
typedef struct {
    const NRDraw *draws;
    size_t count;
    void *text, *dj;
    float weight;
} NRSceneMix;
int nr_render_scene(void*, uint32_t, uint32_t, uint32_t, const NRDraw*, size_t, void**, const float (*)[4], const NRInputGrade *const *, void*, void*, const NRMotionFrame*, double, uint64_t, const NRSceneMix*, const NRMotionFrame*, uint32_t);
// Optional synchronous warm-up on the control lane. Each room owns a fixed
// shader for its lifetime. A failure returns zero and leaves Program usable.
int nr_prepare_world(void *handle, const char *shaderSource, int resonance);
// Built-in NUL-terminated Metal source and 36 float4s, both borrowed for
// encoding only. A null school uses the normal Program layer pass.
int nr_render_scene_world(void*, uint32_t, uint32_t, uint32_t, const NRDraw*, size_t, void**, const float (*)[4], const NRInputGrade *const *, void*, void*, const NRMotionFrame*, double, uint64_t, const NRSceneMix*, const NRMotionFrame*, uint32_t, const char *shaderSource, const float *school, int resonance, void *audienceCache);
int nr_record_start(void*, uint64_t, double, const NRRecordTrack*, size_t, NRSegmentCallback);
void nr_record_stop(void*);
void nr_record_audio(void*, const float*, const float*, uint32_t, double);
void *nr_movie_open(const char*, double*);
void *nr_movie_frame(void*, double, uint64_t);
void nr_movie_close(void*);
void nr_movie_cancel(void*);
double nr_host_time(void);

double nr_movie_start(void *movie);
double nr_audio_start(void *audio);

char *nr_microphones(void);
void nr_mic_device(void*,const char*);
void *nr_input_create(void*, NRFrameCallback, NRAudioCallback, NRStatusCallback, int, const char*);
void nr_input_stop(void*);
