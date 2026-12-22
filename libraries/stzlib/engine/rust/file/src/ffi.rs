//! The Windows calls file.rs makes that the standard library does not offer: a file CREATED with a protected access
//! list (write_private), declared by hand from the mingw-w64 headers Zig ships (lib/libc/include/any-windows-any). No
//! binding generator.

#[cfg(windows)]
use std::ffi::c_void;

/// SECURITY_ATTRIBUTES (minwinbase.h)
#[cfg(windows)]
#[repr(C)]
pub struct SecurityAttributes {
    pub n_length: u32,
    pub lp_security_descriptor: *mut c_void,
    pub b_inherit_handle: i32,
}

// sddl.h line 15; winnt.h lines 3173, 6149; fileapi.h line 19; handleapi.h line 16
#[cfg(windows)]
pub const SDDL_REVISION_1: u32 = 1;
#[cfg(windows)]
pub const GENERIC_WRITE: u32 = 0x4000_0000;
#[cfg(windows)]
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
#[cfg(windows)]
pub const CREATE_ALWAYS: u32 = 2;
/// Opens a folder; opens a link or junction itself, not what it leads to (winbase.h)
#[cfg(windows)]
pub const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
pub const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
/// INVALID_HANDLE_VALUE, `(HANDLE)(LONG_PTR)-1`, compared by address
#[cfg(windows)]
pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl: *const u16,
        revision: u32,
        sd: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LocalFree(mem: *mut c_void) -> *mut c_void;
    pub fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: *mut SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    pub fn WriteFile(h: *mut c_void, buf: *const u8, n: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    pub fn CloseHandle(h: *mut c_void) -> i32;
    // ioapiset.h; the code is FSCTL_SET_REPARSE_POINT (winioctl.h)
    pub fn DeviceIoControl(
        h: *mut c_void,
        code: u32,
        input: *const c_void,
        input_len: u32,
        output: *mut c_void,
        output_len: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}
