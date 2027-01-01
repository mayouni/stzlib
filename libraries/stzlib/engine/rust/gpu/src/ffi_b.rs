//! The vendored C part B calls (GPU-SPLIT-01), declared by hand from the headers under engine/vendor at stzlib
//! 9f08c4dec: zlib.h and zconf.h (zlib 1.3.1) for the PNG encoder, stb_image.h (v2.30, built by stz_stb_impl.c with
//! STBI_NO_STDIO, STBI_NO_HDR, STBI_NO_PIC and STBI_NO_PNM) for the decoder. build.rs builds both as engine/build.zig's
//! addZlib and addStb do. Every constant here is read from those headers.
//!
//! zlib's `uLong` is a C `unsigned long` (zconf.h: `typedef unsigned long uLong`, and `uLongf` the same), 32 bits on
//! Windows; its `uInt` an `unsigned int`.

use std::ffi::{c_int, c_uint, c_ulong, c_void};

// ---- zlib (zlib.h)

/// zlib.h: `#define Z_OK 0`
pub const Z_OK: c_int = 0;

unsafe extern "C" {
    /// `uLong compressBound(uLong sourceLen)`
    pub fn compressBound(source_len: c_ulong) -> c_ulong;
    /// `int compress2(Bytef *dest, uLongf *destLen, const Bytef *source, uLong sourceLen, int level)`
    pub fn compress2(dest: *mut u8, dest_len: *mut c_ulong, source: *const u8, source_len: c_ulong, level: c_int) -> c_int;
    /// `uLong crc32(uLong crc, const Bytef *buf, uInt len)`
    pub fn crc32(crc: c_ulong, buf: *const u8, len: c_uint) -> c_ulong;
}

// ---- stb_image (stb_image.h)

unsafe extern "C" {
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
    /// `int stbi_info_from_memory(stbi_uc const *buffer, int len, int *x, int *y, int *comp)`
    pub fn stbi_info_from_memory(buffer: *const u8, len: c_int, x: *mut c_int, y: *mut c_int, comp: *mut c_int) -> c_int;
    /// `void stz_stb_allow(size_t bytes)`: what stb_image may still ask on this thread (written by build.rs)
    pub fn stz_stb_allow(bytes: usize);
    /// `void stbi_image_free(void *retval_from_stbi_load)`
    pub fn stbi_image_free(p: *mut c_void);
}
