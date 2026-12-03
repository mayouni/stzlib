//! The part of SQLite's C interface the durable log uses, declared by hand from the vendored `sqlite3.h` (SQLite
//! 3.53.4). No binding generator.

use std::ffi::{c_char, c_int, c_uchar, c_void};

#[repr(C)]
pub struct Sqlite3 {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct Stmt {
    _opaque: [u8; 0],
}

// result codes and open flags (sqlite3.h lines 449, 479, 480, 604, 605)
pub const SQLITE_OK: c_int = 0;
pub const SQLITE_ROW: c_int = 100;
pub const SQLITE_DONE: c_int = 101;
pub const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
pub const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;
/// SQLITE_TRANSIENT (sqlite3.h line 6430), crossing as a pointer-sized integer.
pub const SQLITE_TRANSIENT: isize = -1;

pub type ExecCallback = Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>;

unsafe extern "C" {
    pub fn sqlite3_open_v2(filename: *const c_char, pp_db: *mut *mut Sqlite3, flags: c_int, z_vfs: *const c_char)
    -> c_int;
    pub fn sqlite3_close(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_busy_timeout(db: *mut Sqlite3, ms: c_int) -> c_int;
    pub fn sqlite3_exec(
        db: *mut Sqlite3,
        sql: *const c_char,
        callback: ExecCallback,
        arg: *mut c_void,
        errmsg: *mut *mut c_char,
    ) -> c_int;
    pub fn sqlite3_prepare_v2(
        db: *mut Sqlite3,
        sql: *const c_char,
        n_byte: c_int,
        pp_stmt: *mut *mut Stmt,
        pz_tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_finalize(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_reset(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_clear_bindings(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_bind_int64(stmt: *mut Stmt, i: c_int, v: i64) -> c_int;
    pub fn sqlite3_bind_double(stmt: *mut Stmt, i: c_int, v: f64) -> c_int;
    pub fn sqlite3_bind_int(stmt: *mut Stmt, i: c_int, v: c_int) -> c_int;
    pub fn sqlite3_bind_blob(stmt: *mut Stmt, i: c_int, data: *const c_void, n: c_int, destructor: isize) -> c_int;
    pub fn sqlite3_bind_text(stmt: *mut Stmt, i: c_int, text: *const c_char, n: c_int, destructor: isize) -> c_int;
    pub fn sqlite3_step(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_column_int64(stmt: *mut Stmt, col: c_int) -> i64;
    pub fn sqlite3_column_double(stmt: *mut Stmt, col: c_int) -> f64;
    pub fn sqlite3_column_int(stmt: *mut Stmt, col: c_int) -> c_int;
    pub fn sqlite3_column_blob(stmt: *mut Stmt, col: c_int) -> *const c_void;
    pub fn sqlite3_column_text(stmt: *mut Stmt, col: c_int) -> *const c_uchar;
    pub fn sqlite3_column_bytes(stmt: *mut Stmt, col: c_int) -> c_int;
}
