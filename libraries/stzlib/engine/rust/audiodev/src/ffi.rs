//! The C functions stz_audiodev calls: the glue in csrc/ma_shim.c, which does audiodev.zig's miniaudio struct accesses
//! against miniaudio.h (0.11.25, engine/vendor/miniaudio) and links with the vendored implementation file. Every
//! object crosses as an opaque pointer; the signatures are the C file's own.

use std::ffi::{c_char, c_int, c_void};

/// What the device calls on its own thread: (the object handed to `stz_ma_device_open`, the interleaved output or
/// NULL, the interleaved input or NULL, the frames, the device's channels).
pub type DeviceProc = unsafe extern "C" fn(user: *mut c_void, out: *mut f32, input: *const f32, frames: u32, channels: u32);

unsafe extern "C" {
    pub fn stz_ma_context_open() -> *mut c_void;
    pub fn stz_ma_context_close(ctx: *mut c_void);
    pub fn stz_ma_context_backend(ctx: *mut c_void) -> *const c_char;
    pub fn stz_ma_context_enumerate(ctx: *mut c_void) -> c_int;
    pub fn stz_ma_context_count(ctx: *mut c_void, capture: c_int) -> u32;
    pub fn stz_ma_context_name(ctx: *mut c_void, capture: c_int, i: u32, out: *mut c_char, cap: usize) -> usize;
    pub fn stz_ma_context_is_default(ctx: *mut c_void, capture: c_int, i: u32) -> c_int;

    pub fn stz_ma_device_open(
        capture: c_int,
        channels: u32,
        rate: u32,
        period: u32,
        proc_: DeviceProc,
        user: *mut c_void,
    ) -> *mut c_void;
    pub fn stz_ma_device_start(dev: *mut c_void) -> c_int;
    pub fn stz_ma_device_stop(dev: *mut c_void);
    pub fn stz_ma_device_close(dev: *mut c_void);

    pub fn stz_ma_writable(p: *const c_void, len: usize) -> c_int;
}
