//! The C functions stz_sound calls: the glue in csrc/ma_shim.c, which holds miniaudio's decoder and encoder (0.11.25,
//! engine/vendor/miniaudio, the portable translation unit: MA_NO_DEVICE_IO) and links with the vendored
//! implementation file. Every object crosses as an opaque pointer; the signatures are the C file's own. Paths are
//! UTF-16 with a terminating 0 (`wchar_t` on Windows), as sound.zig routes every path to miniaudio's `_w` functions.

use std::ffi::{c_int, c_void};

unsafe extern "C" {
    pub fn stz_ma_decoder_open_file_w(path: *const u16) -> *mut c_void;
    pub fn stz_ma_decoder_open_memory(data: *const c_void, len: usize) -> *mut c_void;
    pub fn stz_ma_decoder_close(dec: *mut c_void);
    pub fn stz_ma_decoder_format(dec: *mut c_void, channels: *mut u32, rate: *mut u32);
    pub fn stz_ma_decoder_length(dec: *mut c_void) -> u64;
    pub fn stz_ma_decoder_read(dec: *mut c_void, out: *mut f32, frames: u64, got: *mut u64) -> c_int;

    pub fn stz_ma_encoder_open_file_w(path: *const u16, f32: c_int, channels: u32, rate: u32) -> *mut c_void;
    pub fn stz_ma_encoder_write(enc: *mut c_void, frames: *const c_void, count: u64) -> u64;
    pub fn stz_ma_encoder_close(enc: *mut c_void);
}
