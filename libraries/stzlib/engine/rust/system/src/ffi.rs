//! The system calls system.rs makes that the standard library does not offer, declared by hand: on Windows from the
//! mingw-w64 headers Zig ships (lib/libc/include/any-windows-any), elsewhere from POSIX. No binding generator.

#[cfg(windows)]
use std::ffi::c_void;

// winerror.h line 356; winuser.h line 201
#[cfg(windows)]
pub const WAIT_TIMEOUT: u32 = 258;
#[cfg(windows)]
pub const SW_SHOWNORMAL: i32 = 1;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    /// namedpipeapi.h line 26
    pub fn PeekNamedPipe(
        pipe: *mut c_void,
        buffer: *mut c_void,
        buffer_size: u32,
        bytes_read: *mut u32,
        total_avail: *mut u32,
        left_this_message: *mut u32,
    ) -> i32;
    /// synchapi.h line 115
    pub fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    /// processenv.h line 65
    pub fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    /// shellapi.h line 76
    pub fn ShellExecuteW(
        hwnd: *mut c_void,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

#[cfg(unix)]
unsafe extern "C" {
    pub fn setenv(name: *const std::ffi::c_char, value: *const std::ffi::c_char, overwrite: i32) -> i32;
    pub fn unsetenv(name: *const std::ffi::c_char) -> i32;
    pub fn gethostname(name: *mut std::ffi::c_char, len: usize) -> i32;
}
