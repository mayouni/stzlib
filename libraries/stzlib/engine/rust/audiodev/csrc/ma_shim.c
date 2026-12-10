/* stz_audiodev's C glue to miniaudio -- what audiodev.zig reaches through @cImport, as functions Rust can call.

   audiodev.zig reads and writes miniaudio's structs in place (ma_context.backend, ma_device_info.name and isDefault,
   ma_device_config's fields, ma_device.pUserData). Rust has no @cImport and the crate has no bindings generator, so
   this file does those field accesses in C, against miniaudio.h itself, and hands Rust plain functions: the layouts
   stay miniaudio's, never transcribed by hand.

   It includes miniaudio.h for DECLARATIONS only, with the three definitions the implementation file
   (vendor/miniaudio/stz_miniaudio_impl.c) and the Zig's @cImport both give, so every struct here has the layout the
   implementation compiled. The implementation itself is that vendored file, built unchanged.

   One addition the Zig does not make: stz_ma_writable, the operating system's answer to "is this range of memory
   committed and writable" -- the device tier's check on a ring address typed by a script, before it reads a byte
   through it (audiodev.rs, `ring_at`). */

#define MA_NO_ENGINE
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#include "../../../vendor/miniaudio/miniaudio.h"

#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#endif

/* ---------------------------------------------------------------- the context and its device lists */

typedef struct {
    ma_context ctx;
    ma_device_info* play;
    ma_uint32 play_n;
    ma_device_info* cap;
    ma_uint32 cap_n;
} stz_ma_ctx;

/* ma_context_init(NULL, 0, NULL, ...), as ensureContext calls it; NULL when it fails */
void* stz_ma_context_open(void) {
    stz_ma_ctx* c = (stz_ma_ctx*)calloc(1, sizeof(stz_ma_ctx));
    if (c == NULL) return NULL;
    if (ma_context_init(NULL, 0, NULL, &c->ctx) != MA_SUCCESS) {
        free(c);
        return NULL;
    }
    return c;
}

void stz_ma_context_close(void* p) {
    stz_ma_ctx* c = (stz_ma_ctx*)p;
    if (c == NULL) return;
    ma_context_uninit(&c->ctx);
    free(c);
}

/* ma_get_backend_name(ctx.backend): a static text of miniaudio's */
const char* stz_ma_context_backend(void* p) {
    return ma_get_backend_name(((stz_ma_ctx*)p)->ctx.backend);
}

/* ma_context_get_devices into the context's own lists; 1 on success, 0 when the enumeration failed */
int stz_ma_context_enumerate(void* p) {
    stz_ma_ctx* c = (stz_ma_ctx*)p;
    if (ma_context_get_devices(&c->ctx, &c->play, &c->play_n, &c->cap, &c->cap_n) != MA_SUCCESS) return 0;
    return 1;
}

ma_uint32 stz_ma_context_count(void* p, int capture) {
    stz_ma_ctx* c = (stz_ma_ctx*)p;
    return capture ? c->cap_n : c->play_n;
}

/* the name of device i, copied into out (at most cap bytes): the bytes of the fixed name field up to its first NUL,
   or the whole field when it has none; answers the length. 0 for an index past the list. */
size_t stz_ma_context_name(void* p, int capture, ma_uint32 i, char* out, size_t cap) {
    stz_ma_ctx* c = (stz_ma_ctx*)p;
    ma_device_info* infos = capture ? c->cap : c->play;
    ma_uint32 n = capture ? c->cap_n : c->play_n;
    if (i >= n || infos == NULL) return 0;
    const char* raw = infos[i].name;
    size_t len = 0;
    while (len < sizeof(infos[i].name) && raw[len] != 0) len++;
    if (len > cap) len = cap;
    memcpy(out, raw, len);
    return len;
}

int stz_ma_context_is_default(void* p, int capture, ma_uint32 i) {
    stz_ma_ctx* c = (stz_ma_ctx*)p;
    ma_device_info* infos = capture ? c->cap : c->play;
    ma_uint32 n = capture ? c->cap_n : c->play_n;
    if (i >= n || infos == NULL) return 0;
    return infos[i].isDefault != 0;
}

/* ---------------------------------------------------------------- one device, playback or capture */

/* what the device calls, on the operating system's audio thread: the Rust side's function and its object, with the
   frames and the channels of the device's own side */
typedef void (*stz_ma_proc)(void* user, float* out, const float* in, ma_uint32 frames, ma_uint32 channels);

typedef struct {
    ma_device device;
    stz_ma_proc proc;
    void* user;
    int capture;
} stz_ma_dev;

static void stz_ma_data(ma_device* d, void* out, const void* in, ma_uint32 frames) {
    stz_ma_dev* s = (stz_ma_dev*)d->pUserData;
    ma_uint32 ch = s->capture ? d->capture.channels : d->playback.channels;
    s->proc(s->user, (float*)out, (const float*)in, frames, ch);
}

/* ma_device_init(NULL, cfg) with audiodev.zig's configuration: f32, the ring's channels, THE RING'S RATE (so a ring
   at 22050 Hz is played at 22050 Hz, converted by miniaudio to what the hardware runs), the period asked for; NULL
   when the device refused it. The object is malloc'ed, so the ma_device never moves while its thread runs. */
void* stz_ma_device_open(int capture, ma_uint32 channels, ma_uint32 rate, ma_uint32 period, stz_ma_proc proc, void* user) {
    stz_ma_dev* s = (stz_ma_dev*)calloc(1, sizeof(stz_ma_dev));
    if (s == NULL) return NULL;
    s->proc = proc;
    s->user = user;
    s->capture = capture;
    ma_device_config cfg = ma_device_config_init(capture ? ma_device_type_capture : ma_device_type_playback);
    if (capture) {
        cfg.capture.format = ma_format_f32;
        cfg.capture.channels = channels;
    } else {
        cfg.playback.format = ma_format_f32;
        cfg.playback.channels = channels;
    }
    cfg.sampleRate = rate;
    cfg.periodSizeInFrames = period;
    cfg.dataCallback = stz_ma_data;
    cfg.pUserData = s;
    if (ma_device_init(NULL, &cfg, &s->device) != MA_SUCCESS) {
        free(s);
        return NULL;
    }
    return s;
}

/* 1 when the device started */
int stz_ma_device_start(void* p) {
    return ma_device_start(&((stz_ma_dev*)p)->device) == MA_SUCCESS;
}

void stz_ma_device_stop(void* p) {
    ma_device_stop(&((stz_ma_dev*)p)->device);
}

/* ma_device_uninit, which returns only when the device's thread has stopped calling, then the object */
void stz_ma_device_close(void* p) {
    stz_ma_dev* s = (stz_ma_dev*)p;
    ma_device_uninit(&s->device);
    free(s);
}

/* ---------------------------------------------------------------- the memory check */

/* 1 when every byte of [p, p + len) is committed memory this process may read and write, 0 otherwise -- asked of the
   operating system, so an address that names nothing is answered, not read. */
int stz_ma_writable(const void* p, size_t len) {
#ifdef _WIN32
    const unsigned char* at = (const unsigned char*)p;
    const unsigned char* end = at + len;
    if (len == 0) return 1;
    if (end < at) return 0;
    while (at < end) {
        MEMORY_BASIC_INFORMATION mbi;
        if (VirtualQuery(at, &mbi, sizeof(mbi)) == 0) return 0;
        if (mbi.State != MEM_COMMIT) return 0;
        if (mbi.Protect & (PAGE_GUARD | PAGE_NOACCESS)) return 0;
        if (!(mbi.Protect & (PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY))) return 0;
        const unsigned char* region_end = (const unsigned char*)mbi.BaseAddress + mbi.RegionSize;
        if (region_end <= at) return 0;
        at = region_end;
    }
    return 1;
#else
    (void)p;
    (void)len;
    return 1;
#endif
}
