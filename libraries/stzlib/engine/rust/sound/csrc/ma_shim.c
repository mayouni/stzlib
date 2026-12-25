/* stz_sound's C glue to miniaudio -- the decoder and the encoder sound.zig reaches through @cImport, as functions
   Rust can call.

   sound.zig declares an ma_decoder and an ma_encoder on its stack and calls miniaudio on them; Rust has no @cImport
   and the crate has no bindings generator, so this file holds those two objects (malloc'ed) and hands Rust plain
   functions: the layouts stay miniaudio's, never transcribed by hand.

   It includes miniaudio.h for DECLARATIONS only, with the four definitions the portable implementation file
   (vendor/miniaudio/stz_miniaudio_dec_impl.c) and sound.zig's @cImport both give -- MA_NO_DEVICE_IO among them -- so
   every struct here has the layout the implementation compiled. The implementation is that vendored file, unchanged. */

#define MA_NO_DEVICE_IO
#define MA_NO_ENGINE
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#include "../../../vendor/miniaudio/miniaudio.h"

#include <stdlib.h>
#include <wchar.h>

/* ---------------------------------------------------------------- decoding: f32 out, the source's own channels and rate */

/* WHAT THE DECODER READS THROUGH, a file or bytes in memory, as sound.zig's Source: its seek REFUSES to pass the end.
   miniaudio's own answers yes and stays where it is, and its WAV reader skips a chunk in steps of 2 GB, so a `fact`
   chunk that declares fewer bytes than the four it holds wraps to a skip of 2^64 and kept the program for minutes
   (RUST-READERFLAGS-01). The bytes come from Rust: read_at(user, pos, dst, n) answers how many it put at dst. */
typedef size_t (*stz_ma_read_at)(void* user, ma_uint64 pos, void* dst, size_t n);

typedef struct {
    ma_vfs_callbacks cb; /* first: miniaudio reads the table at the pointer it is given */
    stz_ma_read_at read_at;
    void* user;
    ma_uint64 size;
    ma_uint64 pos;
} stz_source;

typedef struct {
    ma_decoder dec;
    stz_source src;
} stz_decoder;

static ma_result src_open(ma_vfs* v, const char* path, ma_uint32 mode, ma_vfs_file* f) {
    (void)path;
    (void)mode;
    *f = (ma_vfs_file)v; /* the one input; never null, which means "no file" to miniaudio */
    return MA_SUCCESS;
}
static ma_result src_close(ma_vfs* v, ma_vfs_file f) {
    (void)v;
    (void)f;
    return MA_SUCCESS; /* Rust opened it and closes it */
}
static ma_result src_read(ma_vfs* v, ma_vfs_file f, void* dst, size_t n, size_t* got) {
    stz_source* s = (stz_source*)v;
    ma_uint64 left = s->size > s->pos ? s->size - s->pos : 0;
    size_t want = n < left ? n : (size_t)left;
    size_t k = want > 0 ? s->read_at(s->user, s->pos, dst, want) : 0;
    (void)f;
    s->pos += k;
    if (got != NULL) *got = k;
    return k == 0 && n > 0 ? MA_AT_END : MA_SUCCESS;
}
static ma_result src_seek(ma_vfs* v, ma_vfs_file f, ma_int64 offset, ma_seek_origin origin) {
    stz_source* s = (stz_source*)v;
    ma_uint64 from = origin == ma_seek_origin_current ? s->pos : origin == ma_seek_origin_end ? s->size : 0;
    (void)f;
    if (offset < 0) {
        ma_uint64 back = (ma_uint64)(-(offset + 1)) + 1; /* INT64_MIN has no positive twin */
        if (back > from) return MA_BAD_SEEK;
        s->pos = from - back;
        return MA_SUCCESS;
    }
    if ((ma_uint64)offset > s->size - from) return MA_BAD_SEEK; /* from never passes size */
    s->pos = from + (ma_uint64)offset;
    return MA_SUCCESS;
}
static ma_result src_tell(ma_vfs* v, ma_vfs_file f, ma_int64* at) {
    (void)f;
    *at = (ma_int64)((stz_source*)v)->pos;
    return MA_SUCCESS;
}
static ma_result src_info(ma_vfs* v, ma_vfs_file f, ma_file_info* i) {
    (void)f;
    i->sizeInBytes = ((stz_source*)v)->size;
    return MA_SUCCESS;
}

/* ma_decoder_init_vfs over a source of ours, with ma_decoder_config_init(ma_format_f32, 0, 0). `name` only tells the
   decoder which format to try first, by its extension. `user` must outlive the decoder. NULL when it fails. */
void* stz_ma_decoder_open(const char* name, ma_uint64 size, stz_ma_read_at read_at, void* user) {
    stz_decoder* d = (stz_decoder*)calloc(1, sizeof(stz_decoder));
    if (d == NULL) return NULL;
    d->src.cb.onOpen = src_open;
    d->src.cb.onClose = src_close;
    d->src.cb.onRead = src_read;
    d->src.cb.onSeek = src_seek;
    d->src.cb.onTell = src_tell;
    d->src.cb.onInfo = src_info;
    d->src.read_at = read_at;
    d->src.user = user;
    d->src.size = size;
    ma_decoder_config cfg = ma_decoder_config_init(ma_format_f32, 0, 0);
    if (ma_decoder_init_vfs((ma_vfs*)&d->src, name, &cfg, &d->dec) != MA_SUCCESS) {
        free(d);
        return NULL;
    }
    return d; /* the ma_decoder is its first member: the calls below take this pointer as one */
}

void stz_ma_decoder_close(void* p) {
    if (p == NULL) return;
    ma_decoder_uninit((ma_decoder*)p);
    free(p);
}

/* ma_decoder_get_data_format's channels and rate; each stays 0 when the decoder does not report it */
void stz_ma_decoder_format(void* p, ma_uint32* channels, ma_uint32* rate) {
    ma_format fmt = ma_format_unknown;
    *channels = 0;
    *rate = 0;
    (void)ma_decoder_get_data_format((ma_decoder*)p, &fmt, channels, rate, NULL, 0);
}

/* ma_decoder_get_length_in_pcm_frames, a hint: 0 when the stream cannot report it */
ma_uint64 stz_ma_decoder_length(void* p) {
    ma_uint64 total = 0;
    (void)ma_decoder_get_length_in_pcm_frames((ma_decoder*)p, &total);
    return total;
}

/* ma_decoder_read_pcm_frames into out (room for `frames` frames); *got is the frames read; 1 when miniaudio
   answered MA_SUCCESS */
int stz_ma_decoder_read(void* p, float* out, ma_uint64 frames, ma_uint64* got) {
    *got = 0;
    return ma_decoder_read_pcm_frames((ma_decoder*)p, out, frames, got) == MA_SUCCESS;
}

/* ---------------------------------------------------------------- encoding: WAV, 16-bit integer or 32-bit float */

/* ma_encoder_init_file_w with ma_encoder_config_init(ma_encoding_format_wav, s16 or f32, channels, rate); NULL when
   the file could not be opened for writing */
void* stz_ma_encoder_open_file_w(const wchar_t* path, int f32, ma_uint32 channels, ma_uint32 rate) {
    ma_encoder* e = (ma_encoder*)calloc(1, sizeof(ma_encoder));
    if (e == NULL) return NULL;
    ma_encoder_config cfg = ma_encoder_config_init(ma_encoding_format_wav, f32 ? ma_format_f32 : ma_format_s16, channels, rate);
    if (ma_encoder_init_file_w(path, &cfg, e) != MA_SUCCESS) {
        free(e);
        return NULL;
    }
    return e;
}

/* ma_encoder_write_pcm_frames; answers the frames written */
ma_uint64 stz_ma_encoder_write(void* p, const void* frames, ma_uint64 count) {
    ma_uint64 written = 0;
    (void)ma_encoder_write_pcm_frames((ma_encoder*)p, frames, count, &written);
    return written;
}

void stz_ma_encoder_close(void* p) {
    if (p == NULL) return;
    ma_encoder_uninit((ma_encoder*)p);
    free(p);
}
