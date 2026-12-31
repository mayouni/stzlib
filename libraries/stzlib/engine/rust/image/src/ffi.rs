//! The C functions the image group calls, declared by hand from the vendored headers (engine/vendor at stzlib
//! 9f08c4dec): zlib.h and zconf.h (zlib 1.3.1), stb_image.h (v2.30) and stb_image_write.h (v1.16), libwebp 1.5.0's
//! src/webp/decode.h, and quirc 1.2's quirc.h. Every constant here is read from those headers.
//!
//! zlib's `uLong` is a C `unsigned long`, 32 bits on Windows (zconf.h `typedef unsigned long uLong`), and its `uInt` an
//! `unsigned int`.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

// ---- zlib (zlib.h)

/// zlib.h: `#define Z_OK 0`
pub const Z_OK: c_int = 0;

unsafe extern "C" {
    /// `uLong compressBound(uLong sourceLen)`
    pub fn compressBound(source_len: c_ulong) -> c_ulong;
    /// `int compress2(Bytef *dest, uLongf *destLen, const Bytef *source, uLong sourceLen, int level)`
    pub fn compress2(dest: *mut u8, dest_len: *mut c_ulong, source: *const u8, source_len: c_ulong, level: c_int) -> c_int;
    /// `int uncompress(Bytef *dest, uLongf *destLen, const Bytef *source, uLong sourceLen)`
    pub fn uncompress(dest: *mut u8, dest_len: *mut c_ulong, source: *const u8, source_len: c_ulong) -> c_int;
    /// `uLong crc32(uLong crc, const Bytef *buf, uInt len)`
    pub fn crc32(crc: c_ulong, buf: *const u8, len: c_uint) -> c_ulong;
}

// ---- stb_image (built with STBI_NO_STDIO, STBI_NO_HDR, STBI_NO_PIC, STBI_NO_PNM: stz_stb_impl.c)

unsafe extern "C" {
    /// `int stbi_info_from_memory(stbi_uc const *buffer, int len, int *x, int *y, int *comp)`
    pub fn stbi_info_from_memory(buffer: *const u8, len: c_int, x: *mut c_int, y: *mut c_int, comp: *mut c_int) -> c_int;
    /// `stbi_uc *stbi_load_from_memory(stbi_uc const *buffer, int len, int *x, int *y, int *channels_in_file,
    /// int desired_channels)`
    pub fn stbi_load_from_memory(
        buffer: *const u8,
        len: c_int,
        x: *mut c_int,
        y: *mut c_int,
        channels_in_file: *mut c_int,
        desired_channels: c_int,
    ) -> *mut u8;
    /// `void stz_stb_allow(size_t bytes)`: what stb_image may still ask on this thread (written by build.rs)
    pub fn stz_stb_allow(bytes: usize);
    /// `void stbi_image_free(void *retval_from_stbi_load)`
    pub fn stbi_image_free(p: *mut c_void);
    /// `const char *stbi_failure_reason(void)`
    pub fn stbi_failure_reason() -> *const c_char;
}

// ---- stb_image_write (STBI_WRITE_NO_STDIO: stz_stb_write_impl.c)

/// `typedef void stbi_write_func(void *context, void *data, int size)`
pub type StbiWriteFunc = unsafe extern "C" fn(context: *mut c_void, data: *mut c_void, size: c_int);

unsafe extern "C" {
    /// `int stbi_write_jpg_to_func(stbi_write_func *func, void *context, int x, int y, int comp, const void *data,
    /// int quality)`
    pub fn stbi_write_jpg_to_func(
        func: StbiWriteFunc,
        context: *mut c_void,
        x: c_int,
        y: c_int,
        comp: c_int,
        data: *const c_void,
        quality: c_int,
    ) -> c_int;
}

// ---- libwebp (src/webp/decode.h)

/// decode.h: `#define WEBP_DECODER_ABI_VERSION 0x0209`, which the header's inline WebPGetFeatures passes on
pub const WEBP_DECODER_ABI_VERSION: c_int = 0x0209;
/// decode.h: `VP8_STATUS_OK = 0`
pub const VP8_STATUS_OK: c_int = 0;

/// decode.h: `struct WebPBitstreamFeatures`
#[repr(C)]
pub struct WebPBitstreamFeatures {
    pub width: c_int,
    pub height: c_int,
    pub has_alpha: c_int,
    pub has_animation: c_int,
    pub format: c_int,
    pub pad: [u32; 5],
}

unsafe extern "C" {
    /// `VP8StatusCode WebPGetFeaturesInternal(const uint8_t*, size_t, WebPBitstreamFeatures*, int)` (the enum is an int)
    pub fn WebPGetFeaturesInternal(
        data: *const u8,
        data_size: usize,
        features: *mut WebPBitstreamFeatures,
        version: c_int,
    ) -> c_int;
    /// `uint8_t* WebPDecodeRGBA(const uint8_t* data, size_t data_size, int* width, int* height)`
    pub fn WebPDecodeRGBA(data: *const u8, data_size: usize, width: *mut c_int, height: *mut c_int) -> *mut u8;
    /// `uint8_t* WebPDecodeRGB(const uint8_t* data, size_t data_size, int* width, int* height)`
    pub fn WebPDecodeRGB(data: *const u8, data_size: usize, width: *mut c_int, height: *mut c_int) -> *mut u8;
    /// `void WebPFree(void* ptr)`
    pub fn WebPFree(ptr: *mut c_void);
}

// ---- quirc (quirc.h)

/// quirc.h: `QUIRC_MAX_VERSION 40`, `QUIRC_MAX_GRID_SIZE (QUIRC_MAX_VERSION * 4 + 17)`,
/// `QUIRC_MAX_BITMAP (((QUIRC_MAX_GRID_SIZE * QUIRC_MAX_GRID_SIZE) + 7) / 8)`
/// the side of the largest QR there is, version 40
pub const QUIRC_MAX_GRID_SIZE: c_int = 177;
pub const QUIRC_MAX_BITMAP: usize = (177 * 177 + 7) / 8;
/// quirc.h: `#define QUIRC_MAX_PAYLOAD 8896`
pub const QUIRC_MAX_PAYLOAD: usize = 8896;
/// quirc.h: `QUIRC_SUCCESS = 0`
pub const QUIRC_SUCCESS: c_int = 0;

/// quirc.h: `struct quirc_point`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QuircPoint {
    pub x: c_int,
    pub y: c_int,
}

/// quirc.h: `struct quirc_code`
#[repr(C)]
pub struct QuircCode {
    pub corners: [QuircPoint; 4],
    pub size: c_int,
    pub cell_bitmap: [u8; QUIRC_MAX_BITMAP],
}

/// quirc.h: `struct quirc_data`
#[repr(C)]
pub struct QuircData {
    pub version: c_int,
    pub ecc_level: c_int,
    pub mask: c_int,
    pub data_type: c_int,
    pub payload: [u8; QUIRC_MAX_PAYLOAD],
    pub payload_len: c_int,
    pub eci: u32,
}

/// quirc.h: `struct quirc` (opaque)
#[repr(C)]
pub struct Quirc {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    /// `struct quirc *quirc_new(void)`
    pub fn quirc_new() -> *mut Quirc;
    /// `void quirc_destroy(struct quirc *q)`
    pub fn quirc_destroy(q: *mut Quirc);
    /// `int quirc_resize(struct quirc *q, int w, int h)`
    pub fn quirc_resize(q: *mut Quirc, w: c_int, h: c_int) -> c_int;
    /// `uint8_t *quirc_begin(struct quirc *q, int *w, int *h)`
    pub fn quirc_begin(q: *mut Quirc, w: *mut c_int, h: *mut c_int) -> *mut u8;
    /// `void quirc_end(struct quirc *q)`
    pub fn quirc_end(q: *mut Quirc);
    /// `int quirc_count(const struct quirc *q)`
    pub fn quirc_count(q: *const Quirc) -> c_int;
    /// `void quirc_extract(const struct quirc *q, int index, struct quirc_code *code)`
    pub fn quirc_extract(q: *const Quirc, index: c_int, code: *mut QuircCode);
    /// `quirc_decode_error_t quirc_decode(const struct quirc_code *code, struct quirc_data *data)` (the enum is an int)
    pub fn quirc_decode(code: *const QuircCode, data: *mut QuircData) -> c_int;
    /// `int stz_quirc_full(const struct quirc *q)` (engine/src/quirc_full.c)
    pub fn stz_quirc_full(q: *const Quirc) -> c_int;
    /// `void quirc_flip(struct quirc_code *code)`
    pub fn quirc_flip(code: *mut QuircCode);
}
