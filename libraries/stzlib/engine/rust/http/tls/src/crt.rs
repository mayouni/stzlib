//! Two functions of the Universal C Runtime that Mbed TLS reaches, given to it from the runtime Rust links.
//!
//! Zig compiles Mbed TLS against its MinGW headers for the Universal C Runtime, where `_vsnprintf_s` (which
//! platform.c's `mbedtls_platform_win32_snprintf` calls, and so every `mbedtls_snprintf` -- the certificate's subject
//! among them) is an inline over `__stdio_common_vsnprintf_s` and `__local_stdio_printf_options`. Rust's windows-gnu
//! toolchain links msvcrt.dll, which has `_vsnprintf_s` itself and neither of the two. They are given here: the
//! options are the default (no flag), and the call is msvcrt's `_vsnprintf_s`, the same formatting of the same
//! arguments. Nothing in the build is changed for it: the same files, the same definitions.

use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::AtomicU64;

/// The options word the UCRT inline reads before each call: no option set.
static PRINTF_OPTIONS: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn __local_stdio_printf_options() -> *mut u64 {
    PRINTF_OPTIONS.as_ptr()
}

unsafe extern "C" {
    fn _vsnprintf_s(buffer: *mut c_char, size: usize, count: usize, format: *const c_char, args: *mut c_void) -> c_int;
}

/// # Safety
/// As the UCRT's own: `buffer` has `size` bytes, `format` is a C string, `args` the `va_list` of its arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsnprintf_s(
    _options: u64,
    buffer: *mut c_char,
    size: usize,
    count: usize,
    format: *const c_char,
    _locale: *mut c_void,
    args: *mut c_void,
) -> c_int {
    // SAFETY: the caller's arguments, passed on unchanged to msvcrt's function of the same contract (a va_list is a
    // pointer on x86-64 Windows).
    unsafe { _vsnprintf_s(buffer, size, count, format, args) }
}
