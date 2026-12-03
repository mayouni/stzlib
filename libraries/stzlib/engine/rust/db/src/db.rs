//! The db group: engine/src/db.zig and ring_bridge_db.zig, ported function by function -- SQLite connections in a
//! table of 64 numbered from 1, the plain verbs (exec, query and its TAB/NEWLINE result, the last error) and the
//! BOUND verbs: one statement, every value bound to a `?`, never spliced into the text.
//!
//! The process-wide tables of db.zig (`g_db`, `g_err`, `g_out`) are one static Mutex here; SQLite is built serialized
//! (SQLITE_THREADSAFE=1, as build.zig builds it) and every call holds the Mutex, so one connection is used by one
//! thread at a time. db.zig's statement table is not carried: a bound statement lives inside one call, prepared and
//! finalized there, as the Zig bridge does with its table.
//!
//! Where it is not the Zig: the last error is answered whole (Zig kept 255 bytes of it), and a cell of a plain query
//! is answered whole when it holds a NUL byte (Zig cut it there). A statement or a bound text longer than 2 GiB is
//! refused, where the Zig's length conversion stopped the host.

use crate::ffi;
use std::ffi::{CStr, c_char, c_int};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};

const MAX_DB: usize = 64;

/// One connection, closed when its slot is emptied.
struct Conn(*mut ffi::Sqlite3);

// SAFETY: a connection is reached only under the Mutex below, and SQLite is built serialized.
unsafe impl Send for Conn {}

impl Drop for Conn {
    fn drop(&mut self) {
        // SAFETY: the connection sqlite3_open made for this slot; no statement outlives the call that made it.
        unsafe { ffi::sqlite3_close(self.0) };
    }
}

struct State {
    dbs: [Option<Conn>; MAX_DB],
    /// db.zig's g_err: the last error, as SQLite or the bridge wrote it
    err: Vec<u8>,
    /// db.zig's g_out: the last plain query's rows
    out: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State { dbs: [const { None }; MAX_DB], err: Vec::new(), out: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// The bytes of a C string (strlen), empty for null.
fn c_bytes(p: *const c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: p is a NUL-ended string SQLite answered, alive until the next call on its connection.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

/// A text as the C string the Zig bridge hands SQLite: its bytes up to the first NUL, then a NUL.
fn c_text(b: &[u8]) -> Vec<u8> {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    let mut v = b[..end].to_vec();
    v.push(0);
    v
}

impl State {
    fn db_of(&self, h: i32) -> Option<*mut ffi::Sqlite3> {
        let i = usize::try_from(h).ok()?.checked_sub(1)?;
        self.dbs.get(i)?.as_ref().map(|c| c.0)
    }

    fn set_err_db(&mut self, db: *mut ffi::Sqlite3) {
        // SAFETY: db is a live connection of the table.
        self.err = c_bytes(unsafe { ffi::sqlite3_errmsg(db) });
    }

    fn set_err(&mut self, msg: &str) {
        self.err = msg.as_bytes().to_vec();
    }
}

/// Opens a database (":memory:" or a file path): its handle, 1 to 64, or 0 when no slot is free or SQLite cannot.
pub fn open(path: &[u8]) -> i32 {
    let mut s = state();
    let Some(slot) = s.dbs.iter().position(Option::is_none) else { return 0 };
    let c = c_text(path);
    let mut pdb: *mut ffi::Sqlite3 = null_mut();
    // SAFETY: c is NUL-ended; pdb receives the connection.
    let rc = unsafe { ffi::sqlite3_open(c.as_ptr().cast(), &raw mut pdb) };
    if rc != ffi::SQLITE_OK {
        if !pdb.is_null() {
            // SAFETY: SQLite made a connection object although the open failed; it is closed once, here.
            unsafe { ffi::sqlite3_close(pdb) };
        }
        return 0;
    }
    s.dbs[slot] = Some(Conn(pdb));
    i32::try_from(slot + 1).unwrap_or(0)
}

/// Runs a statement (or several): the rows the last one changed, or -1 (the message through `error`).
pub fn exec(h: i32, sql: &[u8]) -> i32 {
    let mut s = state();
    let Some(db) = s.db_of(h) else { return -1 };
    let c = c_text(sql);
    let mut errmsg: *mut c_char = null_mut();
    // SAFETY: db is live; c is NUL-ended; no callback; errmsg receives SQLite's message, freed below.
    let rc = unsafe { ffi::sqlite3_exec(db, c.as_ptr().cast(), None, null_mut(), &raw mut errmsg) };
    if rc != ffi::SQLITE_OK {
        s.err = c_bytes(errmsg);
        if !errmsg.is_null() {
            // SAFETY: errmsg was allocated by SQLite for this call.
            unsafe { ffi::sqlite3_free(errmsg.cast()) };
        }
        return -1;
    }
    // SAFETY: db is live.
    unsafe { ffi::sqlite3_changes(db) }
}

/// Runs a SELECT: the row count, the rows kept for `result` (cells TAB-separated, rows NEWLINE-separated, NULL as
/// ""); -1 on an error, which keeps no row.
pub fn query(h: i32, sql: &[u8]) -> i32 {
    let mut s = state();
    let Some(db) = s.db_of(h) else { return -1 };
    let c = c_text(sql);
    let mut stmt: *mut ffi::Stmt = null_mut();
    // SAFETY: db is live; c is NUL-ended (-1: read to the NUL); stmt receives the statement (null for an empty text).
    let rc = unsafe { ffi::sqlite3_prepare_v2(db, c.as_ptr().cast(), -1, &raw mut stmt, null_mut()) };
    if rc != ffi::SQLITE_OK {
        s.set_err_db(db);
        return -1;
    }
    let st = Finalize(stmt);
    s.out.clear();
    // SAFETY: st.0 is the statement just made, or null, which SQLite answers as 0 columns.
    let ncol = unsafe { ffi::sqlite3_column_count(st.0) };
    let mut nrow: i32 = 0;
    loop {
        // SAFETY: as above; a null statement is answered SQLITE_MISUSE, as the Zig's step of it is.
        let src = unsafe { ffi::sqlite3_step(st.0) };
        if src == ffi::SQLITE_DONE {
            break;
        }
        if src != ffi::SQLITE_ROW {
            s.set_err_db(db);
            s.out.clear();
            return -1;
        }
        if nrow > 0 {
            s.out.push(b'\n');
        }
        for col in 0..ncol {
            if col > 0 {
                s.out.push(b'\t');
            }
            let cell = column_text(st.0, col);
            s.out.extend_from_slice(&cell);
        }
        nrow += 1;
    }
    nrow
}

/// The rows of the last plain query.
pub fn result() -> Vec<u8> {
    state().out.clone()
}

/// The last error's message.
pub fn error() -> Vec<u8> {
    state().err.clone()
}

/// Closes the database: 1, or 0 when the handle names none.
pub fn close(h: i32) -> i32 {
    let mut s = state();
    let Some(i) = usize::try_from(h).ok().and_then(|h| h.checked_sub(1)).filter(|i| *i < MAX_DB) else { return 0 };
    match s.dbs[i].take() {
        Some(conn) => {
            drop(conn);
            1
        }
        None => 0,
    }
}

/// A statement, finalized when the call that prepared it ends.
struct Finalize(*mut ffi::Stmt);

impl Drop for Finalize {
    fn drop(&mut self) {
        // SAFETY: a statement this call prepared, or null, which SQLite ignores.
        unsafe { ffi::sqlite3_finalize(self.0) };
    }
}

/// A cell as text with its exact length ("" for NULL).
fn column_text(st: *mut ffi::Stmt, col: c_int) -> Vec<u8> {
    // SAFETY: st is a statement on a row; col is one of its columns.
    let t = unsafe { ffi::sqlite3_column_text(st, col) };
    if t.is_null() {
        return Vec::new();
    }
    // SAFETY: as above, asked after column_text as SQLite's documentation orders.
    let n = unsafe { ffi::sqlite3_column_bytes(st, col) };
    let n = usize::try_from(n).unwrap_or(0);
    // SAFETY: SQLite answers n bytes at t, valid until the next step or finalize.
    unsafe { std::slice::from_raw_parts(t, n) }.to_vec()
}

// ---- bound statements: one crossing per statement -------------------------------------------------------------------

/// A parameter as the list carries it.
#[derive(Debug)]
pub enum Param {
    Text(Vec<u8>),
    Number(f64),
    /// a list, nothing, or an object: refused at binding
    Other,
}

/// A cell of a bound query.
#[derive(Debug)]
pub enum Cell {
    Text(Vec<u8>),
    Number(f64),
}

/// db.zig's stz_db_prepare: ONE statement, the trailing text only spaces, tabs, line ends and semicolons.
fn prepare(s: &mut State, h: i32, sql: &[u8]) -> Option<Finalize> {
    let Some(db) = s.db_of(h) else {
        s.set_err("no such database handle");
        return None;
    };
    let Ok(n) = c_int::try_from(sql.len()) else {
        s.set_err("the statement is longer than SQLite takes");
        return None;
    };
    // an empty text still needs a valid pointer
    let base: *const c_char = if sql.is_empty() { c"".as_ptr() } else { sql.as_ptr().cast() };
    let mut stmt: *mut ffi::Stmt = null_mut();
    let mut tail: *const c_char = null();
    // SAFETY: db is live; base is n bytes; stmt and tail are written by the call.
    let rc = unsafe { ffi::sqlite3_prepare_v2(db, base, n, &raw mut stmt, &raw mut tail) };
    if rc != ffi::SQLITE_OK {
        s.set_err_db(db);
        return None;
    }
    if stmt.is_null() {
        s.set_err("empty statement");
        return None;
    }
    let st = Finalize(stmt);
    if !tail.is_null() && !sql.is_empty() {
        let used = tail.addr().saturating_sub(base.addr()).min(sql.len());
        if sql[used..].iter().any(|ch| !matches!(ch, b' ' | b'\t' | b'\n' | b'\r' | b';')) {
            s.set_err("more than one statement: bind each one separately");
            return None;
        }
    }
    Some(st)
}

/// The integral numbers a double holds exactly bind as INTEGER, any other number as REAL (ring_bridge_db.zig).
fn integral(v: f64) -> Option<i64> {
    if v.floor() == v && (-9.007_199_254_740_992e15..=9.007_199_254_740_992e15).contains(&v) {
        stz_seam::exact_i64(v)
    } else {
        None
    }
}

/// Prepares `sql` and binds the parameters `params` reads, in the Zig bridge's order: the statement first, then the
/// list, its count against the statement's, then each value.
fn prepare_bound(
    s: &mut State,
    h: i32,
    sql: &[u8],
    params: impl FnOnce() -> Option<Vec<Param>>,
) -> Result<Finalize, String> {
    let Some(st) = prepare(s, h, sql) else {
        return Err(format!("sql error: {}", String::from_utf8_lossy(&s.err)));
    };
    let Some(params) = params() else {
        return Err(String::from("sql error: the parameters must be a list ([] for none)"));
    };
    // SAFETY: st.0 is the statement just prepared.
    let count = unsafe { ffi::sqlite3_bind_parameter_count(st.0) };
    if usize::try_from(count).ok() != Some(params.len()) {
        return Err(format!("sql error: {} parameter(s) given, the statement has {count}", params.len()));
    }
    for (k, p) in params.iter().enumerate() {
        let i = k + 1;
        let idx = c_int::try_from(i).map_err(|_| String::from("sql error: too many parameters"))?;
        let rc = match p {
            Param::Text(t) => {
                let n = c_int::try_from(t.len()).map_err(|_| format!("sql error: parameter {i} is longer than SQLite takes"))?;
                let ptr: *const c_char = if t.is_empty() { c"".as_ptr() } else { t.as_ptr().cast() };
                // SAFETY: st.0 is prepared; ptr is n bytes, copied by SQLite (SQLITE_TRANSIENT) before the call returns.
                unsafe { ffi::sqlite3_bind_text(st.0, idx, ptr, n, ffi::SQLITE_TRANSIENT) }
            }
            Param::Number(v) => match integral(*v) {
                // SAFETY: st.0 is prepared.
                Some(x) => unsafe { ffi::sqlite3_bind_int64(st.0, idx, x) },
                // SAFETY: st.0 is prepared.
                None => unsafe { ffi::sqlite3_bind_double(st.0, idx, *v) },
            },
            Param::Other => return Err(format!("sql error: parameter {i} must be a string or a number")),
        };
        if rc != ffi::SQLITE_OK {
            match s.db_of(h) {
                Some(db) => s.set_err_db(db),
                None => s.set_err("bind failed"),
            }
            return Err(format!("sql bind error: {}", String::from_utf8_lossy(&s.err)));
        }
    }
    Ok(st)
}

/// One step: 1 a row, 0 done, -1 an error (its message kept).
fn step(s: &mut State, h: i32, st: &Finalize) -> i32 {
    // SAFETY: st.0 is a prepared statement.
    let rc = unsafe { ffi::sqlite3_step(st.0) };
    if rc == ffi::SQLITE_ROW {
        return 1;
    }
    if rc == ffi::SQLITE_DONE {
        return 0;
    }
    match s.db_of(h) {
        Some(db) => s.set_err_db(db),
        None => s.set_err("step failed"),
    }
    -1
}

/// StzEngineDbExecP: the statement run to its end with its parameters bound; the rows it changed.
pub fn exec_p(h: i32, sql: &[u8], params: impl FnOnce() -> Option<Vec<Param>>) -> Result<i32, String> {
    let mut s = state();
    let st = prepare_bound(&mut s, h, sql, params)?;
    loop {
        match step(&mut s, h, &st) {
            0 => break,
            r if r < 0 => return Err(format!("sql error: {}", String::from_utf8_lossy(&s.err))),
            _ => {}
        }
    }
    drop(st);
    let Some(db) = s.db_of(h) else { return Ok(-1) };
    // SAFETY: db is live.
    Ok(unsafe { ffi::sqlite3_changes(db) })
}

/// StzEngineDbQueryP: the rows, each a list of cells -- text (NULL as ""), or with `typed` INTEGER and REAL as numbers.
/// A failure midway answers no row.
pub fn query_p(
    h: i32,
    sql: &[u8],
    params: impl FnOnce() -> Option<Vec<Param>>,
    typed: bool,
) -> Result<Vec<Vec<Cell>>, String> {
    let mut s = state();
    let st = prepare_bound(&mut s, h, sql, params)?;
    // SAFETY: st.0 is prepared.
    let ncol = unsafe { ffi::sqlite3_column_count(st.0) };
    let mut rows = Vec::new();
    loop {
        match step(&mut s, h, &st) {
            0 => break,
            r if r < 0 => return Err(format!("sql error: {}", String::from_utf8_lossy(&s.err))),
            _ => {}
        }
        let mut row = Vec::new();
        for col in 0..ncol {
            // SAFETY: st.0 is on a row; col is one of its columns.
            let ty = unsafe { ffi::sqlite3_column_type(st.0, col) };
            if typed && ty == ffi::SQLITE_INTEGER {
                // SAFETY: as above.
                row.push(Cell::Number(i64_to_f64(unsafe { ffi::sqlite3_column_int64(st.0, col) })));
            } else if typed && ty == ffi::SQLITE_FLOAT {
                // SAFETY: as above.
                row.push(Cell::Number(unsafe { ffi::sqlite3_column_double(st.0, col) }));
            } else {
                row.push(Cell::Text(column_text(st.0, col)));
            }
        }
        rows.push(row);
    }
    Ok(rows)
}

/// An i64 as the nearest double (the Zig's @floatFromInt): the high half times 2^32 is exact, so the sum is rounded
/// once.
fn i64_to_f64(x: i64) -> f64 {
    let hi = i32::try_from(x >> 32).unwrap_or(0);
    let lo = u32::try_from(x & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

fn run_plain(h: i32, sql: &CStr, what: &str) -> Result<i32, String> {
    let mut s = state();
    let Some(db) = s.db_of(h) else {
        s.set_err("no such database handle");
        return Err(format!("{what}: no such database handle"));
    };
    let mut errmsg: *mut c_char = null_mut();
    // SAFETY: db is live; sql is NUL-ended; errmsg receives SQLite's message, freed below.
    let rc = unsafe { ffi::sqlite3_exec(db, sql.as_ptr(), None, null_mut(), &raw mut errmsg) };
    if rc != ffi::SQLITE_OK {
        s.err = c_bytes(errmsg);
        if !errmsg.is_null() {
            // SAFETY: errmsg was allocated by SQLite for this call.
            unsafe { ffi::sqlite3_free(errmsg.cast()) };
        }
        return Err(format!("{what}: {}", String::from_utf8_lossy(&s.err)));
    }
    Ok(1)
}

/// BEGIN IMMEDIATE: the write lock is taken now, so a busy database fails here, where the whole unit can be retried.
pub fn begin(h: i32) -> Result<i32, String> {
    run_plain(h, c"BEGIN IMMEDIATE", "cannot begin transaction")
}

pub fn commit(h: i32) -> Result<i32, String> {
    run_plain(h, c"COMMIT", "cannot commit")
}

pub fn rollback(h: i32) -> Result<i32, String> {
    run_plain(h, c"ROLLBACK", "cannot roll back")
}

/// The rowid of the last insert; 0 when the handle names no database.
pub fn last_insert_id(h: i32) -> i64 {
    let s = state();
    match s.db_of(h) {
        // SAFETY: db is live.
        Some(db) => unsafe { ffi::sqlite3_last_insert_rowid(db) },
        None => 0,
    }
}
