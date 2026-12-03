//! The part of zlib's C interface zip.rs uses, declared by hand from the vendored `zlib.h` and `zconf.h` (zlib 1.3.1,
//! built without Z_PREFIX). No binding generator. On Windows `uLong` is 32 bits, which `c_ulong` is.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

/// z_stream (zlib.h line 86), field for field.
#[repr(C)]
pub struct ZStream {
    pub next_in: *const u8,
    pub avail_in: c_uint,
    pub total_in: c_ulong,
    pub next_out: *mut u8,
    pub avail_out: c_uint,
    pub total_out: c_ulong,
    pub msg: *const c_char,
    pub state: *mut c_void,
    /// alloc_func and free_func: null, so zlib uses its own allocator
    pub zalloc: *mut c_void,
    pub zfree: *mut c_void,
    pub opaque: *mut c_void,
    pub data_type: c_int,
    pub adler: c_ulong,
    pub reserved: c_ulong,
}

impl ZStream {
    /// A stream with every field zero, as the Zig's std.mem.zeroes(c.z_stream).
    pub fn zeroed() -> ZStream {
        ZStream {
            next_in: std::ptr::null(),
            avail_in: 0,
            total_in: 0,
            next_out: std::ptr::null_mut(),
            avail_out: 0,
            total_out: 0,
            msg: std::ptr::null(),
            state: std::ptr::null_mut(),
            zalloc: std::ptr::null_mut(),
            zfree: std::ptr::null_mut(),
            opaque: std::ptr::null_mut(),
            data_type: 0,
            adler: 0,
            reserved: 0,
        }
    }
}

// zlib.h lines 172, 177-178, 193, 200, 209
pub const Z_FINISH: c_int = 4;
pub const Z_OK: c_int = 0;
pub const Z_STREAM_END: c_int = 1;
pub const Z_DEFAULT_COMPRESSION: c_int = -1;
pub const Z_DEFAULT_STRATEGY: c_int = 0;
pub const Z_DEFLATED: c_int = 8;

unsafe extern "C" {
    pub fn zlibVersion() -> *const c_char;
    pub fn inflateInit2_(strm: *mut ZStream, window_bits: c_int, version: *const c_char, stream_size: c_int) -> c_int;
    pub fn inflate(strm: *mut ZStream, flush: c_int) -> c_int;
    pub fn inflateEnd(strm: *mut ZStream) -> c_int;
    pub fn deflateInit2_(
        strm: *mut ZStream,
        level: c_int,
        method: c_int,
        window_bits: c_int,
        mem_level: c_int,
        strategy: c_int,
        version: *const c_char,
        stream_size: c_int,
    ) -> c_int;
    pub fn deflateBound(strm: *mut ZStream, source_len: c_ulong) -> c_ulong;
    pub fn deflate(strm: *mut ZStream, flush: c_int) -> c_int;
    pub fn deflateEnd(strm: *mut ZStream) -> c_int;
    pub fn crc32(crc: c_ulong, buf: *const u8, len: c_uint) -> c_ulong;
}
