//! The durable security log (HaroBase rung 2): engine/src/seclog_durable.zig, ported. Every append is written
//! through, in the ledger's lock, to an SQLite table made INSERT-ONLY by triggers, with the same chained digest the
//! ring computes; on attach the whole stored chain is walked from genesis.

use crate::ffi;
use std::ffi::{CStr, c_int};
use std::ptr::{null, null_mut};

pub const ERR_OPEN: i64 = -1_000_000_001;
pub const ERR_SCHEMA: i64 = -1_000_000_002;

const SCHEMA: &CStr = c"PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
CREATE TABLE IF NOT EXISTS seclog (
  seq       INTEGER PRIMARY KEY,
  wall_ms   REAL    NOT NULL,
  severity  INTEGER NOT NULL,
  canonical BLOB    NOT NULL,
  digest    TEXT    NOT NULL
);
CREATE TRIGGER IF NOT EXISTS seclog_no_update BEFORE UPDATE ON seclog
  BEGIN SELECT RAISE(ABORT, 'the security log is insert-only'); END;
CREATE TRIGGER IF NOT EXISTS seclog_no_delete BEFORE DELETE ON seclog
  BEGIN SELECT RAISE(ABORT, 'the security log is insert-only'); END;";

/// An attached log: the connection and its prepared INSERT, closed at drop.
pub struct Store {
    db: *mut ffi::Sqlite3,
    ins: *mut ffi::Stmt,
}

// SAFETY: a Store is reached only under its ledger's Mutex, and SQLite is built serialized (SQLITE_THREADSAFE=1).
unsafe impl Send for Store {}

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: the statement and connection this Store made, finalized and closed once.
        unsafe {
            ffi::sqlite3_finalize(self.ins);
            ffi::sqlite3_close(self.db);
        }
    }
}

/// A connection open on the log file, closed at drop unless it becomes a Store.
pub struct Conn(*mut ffi::Sqlite3);

impl Drop for Conn {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the connection `open` made, closed once.
            unsafe { ffi::sqlite3_close(self.0) };
        }
    }
}

impl Conn {
    pub fn raw(&self) -> *mut ffi::Sqlite3 {
        self.0
    }
}

/// Opens (or makes) the log file with its schema; None when SQLite cannot.
pub fn open(path: &[u8]) -> Option<Conn> {
    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    let mut c = path[..end].to_vec();
    c.push(0);
    let mut db: *mut ffi::Sqlite3 = null_mut();
    let flags = ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE;
    // SAFETY: c is NUL-ended; db receives the connection; no VFS is named.
    let rc = unsafe { ffi::sqlite3_open_v2(c.as_ptr().cast(), &raw mut db, flags, null()) };
    let conn = Conn(db);
    if rc != ffi::SQLITE_OK {
        return None;
    }
    // SAFETY: conn.0 is the live connection.
    unsafe { ffi::sqlite3_busy_timeout(conn.0, 5000) };
    // SAFETY: as above; SCHEMA is NUL-ended; no callback, no message asked for.
    let rc = unsafe { ffi::sqlite3_exec(conn.0, SCHEMA.as_ptr(), None, null_mut(), null_mut()) };
    if rc != ffi::SQLITE_OK {
        return None;
    }
    Some(conn)
}

/// The connection with its INSERT prepared; None when the table does not take it.
pub fn into_store(mut conn: Conn) -> Option<Store> {
    let sql = c"INSERT INTO seclog (seq, wall_ms, severity, canonical, digest) VALUES (?, ?, ?, ?, ?)";
    let mut st: *mut ffi::Stmt = null_mut();
    // SAFETY: conn.0 is live; sql is NUL-ended; st receives the statement.
    let rc = unsafe { ffi::sqlite3_prepare_v2(conn.0, sql.as_ptr(), -1, &raw mut st, null_mut()) };
    if rc != ffi::SQLITE_OK {
        return None;
    }
    let db = std::mem::replace(&mut conn.0, null_mut());
    Some(Store { db, ins: st })
}

/// Writes one chained entry; true when the row is on disk.
pub fn insert(s: &Store, seq: u64, wall_ms: f64, severity: u8, canonical: &[u8], digest: &[u8]) -> bool {
    let (Ok(seq), Ok(cn), Ok(dn)) = (i64::try_from(seq), c_int::try_from(canonical.len()), c_int::try_from(digest.len()))
    else {
        return false;
    };
    // a zero-length BLOB, not NULL, for an empty line: the pointer must not be null
    let cp = if canonical.is_empty() { c"".as_ptr().cast() } else { canonical.as_ptr().cast() };
    // SAFETY: s.ins is the prepared INSERT; every pointer is its length and is copied (SQLITE_TRANSIENT).
    let rc = unsafe {
        ffi::sqlite3_reset(s.ins);
        ffi::sqlite3_clear_bindings(s.ins);
        ffi::sqlite3_bind_int64(s.ins, 1, seq);
        ffi::sqlite3_bind_double(s.ins, 2, wall_ms);
        ffi::sqlite3_bind_int(s.ins, 3, c_int::from(severity));
        ffi::sqlite3_bind_blob(s.ins, 4, cp, cn, ffi::SQLITE_TRANSIENT);
        ffi::sqlite3_bind_text(s.ins, 5, digest.as_ptr().cast(), dn, ffi::SQLITE_TRANSIENT);
        let rc = ffi::sqlite3_step(s.ins);
        ffi::sqlite3_reset(s.ins);
        rc
    };
    rc == ffi::SQLITE_DONE
}

/// One stored row, handed to the visitor in seq order.
pub struct Row<'a> {
    pub seq: i64,
    pub wall_ms: f64,
    pub severity: u8,
    pub canonical: &'a [u8],
    pub digest: &'a [u8],
}

/// The bytes of a column (blob or text) as SQLite answers them, valid until the next step.
///
/// # Safety
/// `p` is what sqlite3_column_blob or sqlite3_column_text answered for this row, and `n` its byte count.
unsafe fn bytes<'a>(p: *const u8, n: c_int) -> &'a [u8] {
    let n = usize::try_from(n).unwrap_or(0);
    if p.is_null() || n == 0 {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(p, n) }
}

/// Walks every stored row in order: the number walked, or -seq of the first row the visitor rejected or whose seq is
/// not the next one (a gap is a break), or ERR_SCHEMA.
pub fn walk(db: *mut ffi::Sqlite3, mut visit: impl FnMut(Row) -> bool) -> i64 {
    let sql = c"SELECT seq, wall_ms, severity, canonical, digest FROM seclog ORDER BY seq";
    let mut st: *mut ffi::Stmt = null_mut();
    // SAFETY: db is a live connection; sql is NUL-ended; st receives the statement.
    if unsafe { ffi::sqlite3_prepare_v2(db, sql.as_ptr(), -1, &raw mut st, null_mut()) } != ffi::SQLITE_OK {
        return ERR_SCHEMA;
    }
    struct Fin(*mut ffi::Stmt);
    impl Drop for Fin {
        fn drop(&mut self) {
            // SAFETY: the statement this walk prepared, finalized once.
            unsafe { ffi::sqlite3_finalize(self.0) };
        }
    }
    let st = Fin(st);
    let mut expect: i64 = 1;
    loop {
        // SAFETY: st.0 is the prepared SELECT.
        let rc = unsafe { ffi::sqlite3_step(st.0) };
        if rc == ffi::SQLITE_DONE {
            break;
        }
        if rc != ffi::SQLITE_ROW {
            return ERR_SCHEMA;
        }
        // SAFETY: st.0 is on a row of five columns; each blob or text is read before its byte count, as SQLite asks.
        let row = unsafe {
            let seq = ffi::sqlite3_column_int64(st.0, 0);
            if seq != expect {
                return -expect;
            }
            let cp: *const u8 = ffi::sqlite3_column_blob(st.0, 3).cast();
            let cn = ffi::sqlite3_column_bytes(st.0, 3);
            let dp: *const u8 = ffi::sqlite3_column_text(st.0, 4);
            let dn = ffi::sqlite3_column_bytes(st.0, 4);
            Row {
                seq,
                wall_ms: ffi::sqlite3_column_double(st.0, 1),
                severity: u8::try_from(ffi::sqlite3_column_int(st.0, 2) & 0xff).unwrap_or(0),
                canonical: bytes(cp, cn),
                digest: bytes(dp, dn),
            }
        };
        let seq = row.seq;
        if !visit(row) {
            return -seq;
        }
        expect += 1;
    }
    expect - 1
}

impl Store {
    pub fn db(&self) -> *mut ffi::Sqlite3 {
        self.db
    }
}
