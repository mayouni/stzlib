//! The group's databases: where their files are found, and the small part of sqlite the group uses, opened read-only.
//!
//! WHERE THE DATA IS. unicode_data.zig (findDbPath) and ref_data.zig (findDataDir) read every file from one folder:
//! two folders above the library's own folder, then `data/` -- for a library at `<engine>/zig-out/bin/`, the folder
//! `<engine>/data/`. This library reads the same place first, found from its own file (the Zig asks Windows for the
//! module named "stz_unidata"; this asks for the module that holds this code, whatever its file is called). When the
//! file is not there -- a library built outside the engine's tree, as cargo builds it -- it reads
//! `$STZ_ENGINE_DIR/data/`, the engine folder every Haro run of stzlib names. Off Windows the Zig reads `data/` under
//! the current folder, and so does this.
//!
//! A database that cannot be opened is refused with the places looked at; the Zig answers an empty text, 0 or -1, as
//! for a lookup that found nothing.

use crate::ffi;
use std::ffi::{CString, c_int};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// One read-only sqlite connection.
pub struct Db {
    raw: *mut ffi::Sqlite3,
}

// SAFETY: a connection is used only under the Mutex of the Slot that holds it, and sqlite is built serialized
// (SQLITE_THREADSAFE=1, as build.zig builds it).
unsafe impl Send for Db {}

impl Drop for Db {
    fn drop(&mut self) {
        // SAFETY: raw is the connection sqlite3_open_v2 made for this Db; every statement borrowed it and is gone.
        unsafe {
            ffi::sqlite3_close(self.raw);
        }
    }
}

impl Db {
    /// Opens `path` read-only, as openDb and openDbByName do; None when sqlite cannot.
    fn open(path: &Path) -> Option<Db> {
        let c = CString::new(path.to_str()?).ok()?;
        let mut conn: *mut ffi::Sqlite3 = null_mut();
        // SAFETY: c is a NUL-ended path, conn a place for the connection, and no VFS is named.
        let rc = unsafe { ffi::sqlite3_open_v2(c.as_ptr(), &raw mut conn, ffi::SQLITE_OPEN_READONLY, null()) };
        if rc != ffi::SQLITE_OK || conn.is_null() {
            if !conn.is_null() {
                // SAFETY: sqlite made a connection object even though the open failed; it is closed once, here.
                unsafe {
                    ffi::sqlite3_close(conn);
                }
            }
            return None;
        }
        Some(Db { raw: conn })
    }

    /// One statement; None when sqlite does not compile it (the Zig answers its neutral value then).
    pub fn prepare(&self, sql: &str) -> Option<Stmt<'_>> {
        let c = CString::new(sql).ok()?;
        let mut st: *mut ffi::Stmt = null_mut();
        // SAFETY: self.raw is a live connection, c a NUL-ended statement, st a place for the statement.
        let rc = unsafe { ffi::sqlite3_prepare_v2(self.raw, c.as_ptr(), -1, &raw mut st, null_mut()) };
        if rc != ffi::SQLITE_OK || st.is_null() {
            if !st.is_null() {
                // SAFETY: a statement sqlite made is finalized once, here.
                unsafe {
                    ffi::sqlite3_finalize(st);
                }
            }
            return None;
        }
        Some(Stmt { raw: st, _db: PhantomData })
    }
}

/// One compiled statement of a Db, finalized when dropped.
pub struct Stmt<'d> {
    raw: *mut ffi::Stmt,
    _db: PhantomData<&'d Db>,
}

impl Drop for Stmt<'_> {
    fn drop(&mut self) {
        // SAFETY: raw is the statement prepare made; it is finalized once, here.
        unsafe {
            ffi::sqlite3_finalize(self.raw);
        }
    }
}

impl Stmt<'_> {
    pub fn bind_int(&self, i: c_int, v: i32) {
        // SAFETY: raw is a live statement.
        unsafe {
            ffi::sqlite3_bind_int(self.raw, i, v);
        }
    }

    /// Binds `v` as text, copied by sqlite. A text sqlite cannot take (2 GiB or more) is refused; the Zig converts
    /// its length with @intCast, which stops the host there.
    pub fn bind_text(&self, i: c_int, v: &[u8]) -> Result<(), String> {
        let n = c_int::try_from(v.len()).map_err(|_| format!("a text of {} bytes is longer than sqlite takes", v.len()))?;
        // SAFETY: raw is a live statement; v is n bytes, which sqlite copies before the call returns (TRANSIENT).
        unsafe {
            ffi::sqlite3_bind_text(self.raw, i, v.as_ptr().cast(), n, ffi::SQLITE_TRANSIENT);
        }
        Ok(())
    }

    /// One step; true when it gave a row.
    pub fn row(&self) -> bool {
        // SAFETY: raw is a live statement.
        unsafe { ffi::sqlite3_step(self.raw) == ffi::SQLITE_ROW }
    }

    pub fn column_count(&self) -> c_int {
        // SAFETY: raw is a live statement.
        unsafe { ffi::sqlite3_column_count(self.raw) }
    }

    pub fn column_int(&self, i: c_int) -> i32 {
        // SAFETY: raw is a live statement on a row.
        unsafe { ffi::sqlite3_column_int(self.raw, i) }
    }

    /// The column's text, copied; None for SQL NULL (the Zig copies nothing then).
    pub fn column_text(&self, i: c_int) -> Option<Vec<u8>> {
        // SAFETY: raw is a live statement on a row; the text sqlite answers stays valid until the next call on the
        // statement, and column_bytes, asked after column_text as sqlite documents, is its length.
        unsafe {
            let p = ffi::sqlite3_column_text(self.raw, i);
            if p.is_null() {
                return None;
            }
            let n = usize::try_from(ffi::sqlite3_column_bytes(self.raw, i)).unwrap_or(0);
            Some(std::slice::from_raw_parts(p, n).to_vec())
        }
    }
}

/// One database of the group, opened at its first use and kept for the life of the process, as the Zig keeps g_db
/// and the six g_* of ref_data.zig. A failed open is tried again at the next call.
pub struct Slot {
    file: &'static str,
    db: Mutex<Option<Db>>,
}

impl Slot {
    pub const fn new(file: &'static str) -> Slot {
        Slot { file, db: Mutex::new(None) }
    }

    /// Runs `f` on the open database; refused, with the places looked at, when the file cannot be opened.
    pub fn with<T>(&self, f: impl FnOnce(&Db) -> Result<T, String>) -> Result<T, String> {
        let mut g = self.db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if g.is_none() {
            *g = Some(open_data(self.file)?);
        }
        match g.as_ref() {
            Some(db) => f(db),
            None => Err(format!("the data file {} is not open", self.file)),
        }
    }
}

fn open_data(file: &str) -> Result<Db, String> {
    let places = places(file);
    for p in &places {
        if let Some(db) = Db::open(p) {
            return Ok(db);
        }
    }
    let looked: Vec<String> = places.iter().map(|p| p.display().to_string()).collect();
    if looked.is_empty() {
        return Err(format!("the data file {file} cannot be found: this library cannot name its own folder, and STZ_ENGINE_DIR is not set"));
    }
    Err(format!("the data file {file} cannot be opened; looked at {}", looked.join(" and ")))
}

/// Where `file` is looked for, in order.
fn places(file: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = data_beside_library() {
        v.push(d.join(file));
    }
    if let Some(e) = std::env::var_os("STZ_ENGINE_DIR").filter(|e| !e.is_empty()) {
        v.push(PathBuf::from(e).join("data").join(file));
    }
    v
}

/// The Zig's folder: this library's folder, two folders up, then data/.
#[cfg(windows)]
fn data_beside_library() -> Option<PathBuf> {
    let me = library_file()?;
    Some(me.parent()?.parent()?.parent()?.join("data"))
}

#[cfg(not(windows))]
fn data_beside_library() -> Option<PathBuf> {
    Some(PathBuf::from("data"))
}

/// A byte of this library, whose address names the module that holds it.
#[cfg(windows)]
static ANCHOR: u8 = 0;

#[cfg(windows)]
fn library_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    let mut module: *mut std::ffi::c_void = null_mut();
    let flags = ffi::GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | ffi::GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let anchor: *const u8 = &raw const ANCHOR;
    // SAFETY: with FROM_ADDRESS the name is an address inside a module, here a static of this library; module is a
    // place for the handle, which UNCHANGED_REFCOUNT leaves unowned.
    let ok = unsafe { ffi::GetModuleHandleExW(flags, anchor.cast(), &raw mut module) };
    if ok == 0 || module.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let cap = u32::try_from(buf.len()).ok()?;
    // SAFETY: module is this library's handle; buf holds cap UTF-16 units, and the call writes at most cap of them.
    let n = unsafe { ffi::GetModuleFileNameW(module, buf.as_mut_ptr(), cap) };
    let n = usize::try_from(n).ok()?;
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..n])))
}
