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

/* ma_decoder_init_file_w with ma_decoder_config_init(ma_format_f32, 0, 0); NULL when it fails */
void* stz_ma_decoder_open_file_w(const wchar_t* path) {
    ma_decoder* d = (ma_decoder*)calloc(1, sizeof(ma_decoder));
    if (d == NULL) return NULL;
    ma_decoder_config cfg = ma_decoder_config_init(ma_format_f32, 0, 0);
    if (ma_decoder_init_file_w(path, &cfg, d) != MA_SUCCESS) {
        free(d);
        return NULL;
    }
    return d;
}

/* ma_decoder_init_memory, the same configuration; the bytes must outlive the decoder (the caller decodes and closes
   within one call). NULL when it fails. */
void* stz_ma_decoder_open_memory(const void* data, size_t len) {
    ma_decoder* d = (ma_decoder*)calloc(1, sizeof(ma_decoder));
    if (d == NULL) return NULL;
    ma_decoder_config cfg = ma_decoder_config_init(ma_format_f32, 0, 0);
    if (ma_decoder_init_memory(data, len, &cfg, d) != MA_SUCCESS) {
        free(d);
        return NULL;
    }
    return d;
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
