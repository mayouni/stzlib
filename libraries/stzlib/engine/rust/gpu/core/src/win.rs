//! The few Windows functions the lifecycle layer calls, declared by hand (as testsrv's seclog door declares its own):
//! loading wgpu-native and pdh.dll at run time, and the byte lock of the GPU lease. Each is called through one safe
//! function below, with its SAFETY comment there.

use std::ffi::{CStr, c_void};

pub type Hmodule = *mut c_void;
pub type Handle = *mut c_void;

/// OVERLAPPED (minwinbase.h): the byte offset a LockFileEx range starts at; the event is unused.
#[repr(C)]
pub struct Overlapped {
    pub internal: usize,
    pub internal_high: usize,
    pub offset: u32,
    pub offset_high: u32,
    pub h_event: Handle,
}

pub const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
pub const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
/// ERROR_LOCK_VIOLATION (winerror.h): the range is locked by another handle.
pub const ERROR_LOCK_VIOLATION: u32 = 33;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Hmodule;
    fn GetProcAddress(module: Hmodule, name: *const u8) -> *const c_void;
    fn FreeLibrary(module: Hmodule) -> i32;
    fn LockFileEx(file: Handle, flags: u32, reserved: u32, low: u32, high: u32, overlapped: *mut Overlapped) -> i32;
    fn UnlockFileEx(file: Handle, reserved: u32, low: u32, high: u32, overlapped: *mut Overlapped) -> i32;
    fn GetLastError() -> u32;
}

/// A NUL-terminated UTF-16 copy of a text.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The library at `path`, as Zig's std.DynLib.open loads it (LoadLibraryExW with no flags); null when it cannot.
#[cfg(windows)]
pub fn load_library(path: &str) -> Hmodule {
    let w = wide(path);
    // SAFETY: w is a NUL-terminated wide text that lives for the call; no file handle, no flags.
    unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), 0) }
}

/// The address of an exported symbol, or null.
#[cfg(windows)]
pub fn symbol(module: Hmodule, name: &CStr) -> *const c_void {
    if module.is_null() {
        return std::ptr::null();
    }
    // SAFETY: module is a library this process loaded; the name is NUL-terminated.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

/// Lets a library go.
#[cfg(windows)]
pub fn free_library(module: Hmodule) {
    if !module.is_null() {
        // SAFETY: module is a library this process loaded and no longer calls into.
        let _ = unsafe { FreeLibrary(module) };
    }
}

/// An exclusive lock on byte 0 of the file, taken at once or not at all: Ok(true) taken, Ok(false) another handle
/// holds it, Err for any other failure. The same byte-range lock gpu.zig takes with NtLockFile (offset 0, length 1),
/// so the Zig and the Rust libraries meet the same lock.
#[cfg(windows)]
pub fn try_lock_byte0(file: Handle) -> Result<bool, u32> {
    let mut ov = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, h_event: std::ptr::null_mut() };
    // SAFETY: file is an open handle of this process; ov lives for the call, which completes before it returns.
    let ok = unsafe { LockFileEx(file, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut ov) };
    if ok != 0 {
        return Ok(true);
    }
    // SAFETY: no argument; reads this thread's last error.
    let e = unsafe { GetLastError() };
    if e == ERROR_LOCK_VIOLATION { Ok(false) } else { Err(e) }
}

/// Lets byte 0 go.
#[cfg(windows)]
pub fn unlock_byte0(file: Handle) {
    let mut ov = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, h_event: std::ptr::null_mut() };
    // SAFETY: as in try_lock_byte0.
    let _ = unsafe { UnlockFileEx(file, 0, 1, 0, &mut ov) };
}

#[cfg(not(windows))]
pub fn load_library(_path: &str) -> Hmodule {
    std::ptr::null_mut()
}
#[cfg(not(windows))]
pub fn symbol(_module: Hmodule, _name: &CStr) -> *const c_void {
    std::ptr::null()
}
#[cfg(not(windows))]
pub fn free_library(_module: Hmodule) {}
#[cfg(not(windows))]
pub fn try_lock_byte0(_file: Handle) -> Result<bool, u32> {
    Err(0)
}
#[cfg(not(windows))]
pub fn unlock_byte0(_file: Handle) {}
