//! The part of sqlite's C interface the unidata group uses, declared by hand from the vendored `sqlite3.h` (SQLite
//! 3.53.4), and the two calls of the Windows loader that name this library's own file. No binding generator.

use std::ffi::{c_char, c_int, c_uchar, c_void};

#[repr(C)]
pub struct Sqlite3 {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct Stmt {
    _opaque: [u8; 0],
}

// result codes and open flags (sqlite3.h lines 449, 479, 603)
pub const SQLITE_OK: c_int = 0;
pub const SQLITE_ROW: c_int = 100;
pub const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
/// SQLITE_TRANSIENT (sqlite3.h line 6430): the destructor `(sqlite3_destructor_type)-1`, which tells sqlite to copy
/// the bytes before the call returns. It crosses as a pointer-sized integer, so no function pointer is forged.
pub const SQLITE_TRANSIENT: isize = -1;

unsafe extern "C" {
    pub fn sqlite3_open_v2(filename: *const c_char, pp_db: *mut *mut Sqlite3, flags: c_int, z_vfs: *const c_char)
    -> c_int;
    pub fn sqlite3_close(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_prepare_v2(
        db: *mut Sqlite3,
        sql: *const c_char,
        n_byte: c_int,
        pp_stmt: *mut *mut Stmt,
        pz_tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_finalize(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_bind_int(stmt: *mut Stmt, i: c_int, value: c_int) -> c_int;
    /// the last parameter is sqlite3_destructor_type; only SQLITE_TRANSIENT is passed
    pub fn sqlite3_bind_text(stmt: *mut Stmt, i: c_int, text: *const c_char, n: c_int, destructor: isize) -> c_int;
    pub fn sqlite3_step(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_column_count(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_column_int(stmt: *mut Stmt, i: c_int) -> c_int;
    pub fn sqlite3_column_text(stmt: *mut Stmt, i: c_int) -> *const c_uchar;
    pub fn sqlite3_column_bytes(stmt: *mut Stmt, i: c_int) -> c_int;
}

// GetModuleHandleExW's flags (mingw-w64 libloaderapi.h lines 56-57)
#[cfg(windows)]
pub const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
#[cfg(windows)]
pub const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleExW(flags: u32, module_name: *const u16, module: *mut *mut c_void) -> c_int;
    pub fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
}
