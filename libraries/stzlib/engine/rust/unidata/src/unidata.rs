//! The Unicode character database, ported from `engine/src/unicode_data.zig` and `ring_bridge_unidata.zig` at stzlib
//! 9f08c4dec, function for function: the same SQL, the same answers.
//!
//! unicode.db has one table, `chars`, one row per line of UnicodeData.txt (engine/tools/gen_unicode_db.zig): a
//! range's first and last code points have rows of their own ("<CJK Ideograph, First>"), the code points between
//! them have none. A listing is one line per row, the code point in upper-case hex without leading zeros, `;`, the
//! name, a line feed.
//!
//! Differences from the Zig, each in the group's report:
//! * every answer is whole: the Zig copies through fixed buffers (a name 256 bytes, a category 16, a record 1,024, a
//!   listing 65,536 -- `chars_in_range(0, 1114111)` is 1.1 MB and the Zig answers its first 64 KB) and answers an
//!   empty text for a search pattern of 511 bytes or more (its LIKE buffer is 512);
//! * the database not found is refused (db.rs); the Zig answers an empty text, 0 or -1;
//! * a statement is compiled per call; the Zig keeps three compiled (by code point, category, count) -- the same
//!   answers.

use crate::db::{Db, Slot};

static UNICODE: Slot = Slot::new("unicode.db");

/// The first column of the first row as text: empty when the statement does not compile, gives no row, or the value
/// is NULL -- what the Zig answers in each case.
fn text_by_int(db: &Db, sql: &str, key: i32) -> Vec<u8> {
    let Some(st) = db.prepare(sql) else { return Vec::new() };
    st.bind_int(1, key);
    if st.row() { st.column_text(0).unwrap_or_default() } else { Vec::new() }
}

/// formatHex: the code point in upper-case hex, no leading zeros ("0" for 0). A negative one, which the Zig's
/// @intCast stops the host on, is refused.
fn push_hex(out: &mut Vec<u8>, cp: i32) -> Result<(), String> {
    let v = u32::try_from(cp).map_err(|_| format!("the data holds a negative code point, {cp}"))?;
    out.extend_from_slice(format!("{v:X}").as_bytes());
    Ok(())
}

/// The rows of a (codepoint, name) statement as lines "HEX;name\n".
fn listing(st: &crate::db::Stmt) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while st.row() {
        let cp = st.column_int(0);
        let name = st.column_text(1).unwrap_or_default();
        push_hex(&mut out, cp)?;
        out.push(b';');
        out.extend_from_slice(&name);
        out.push(b'\n');
    }
    Ok(out)
}

pub fn char_name(cp: i32) -> Result<Vec<u8>, String> {
    UNICODE.with(|db| Ok(text_by_int(db, "SELECT name FROM chars WHERE codepoint=?1;", cp)))
}

pub fn char_category(cp: i32) -> Result<Vec<u8>, String> {
    UNICODE.with(|db| Ok(text_by_int(db, "SELECT category FROM chars WHERE codepoint=?1;", cp)))
}

/// The rows whose name holds `pattern` (SQL LIKE, so `%` and `_` are wildcards and ASCII letters match in either
/// case), by code point, at most 1,000.
pub fn find_by_name(pattern: &[u8]) -> Result<Vec<u8>, String> {
    UNICODE.with(|db| {
        let Some(st) = db.prepare("SELECT codepoint,name FROM chars WHERE name LIKE ?1 ORDER BY codepoint LIMIT 1000;")
        else {
            return Ok(Vec::new());
        };
        let mut like = Vec::with_capacity(pattern.len() + 2);
        like.push(b'%');
        like.extend_from_slice(pattern);
        like.push(b'%');
        st.bind_text(1, &like)?;
        listing(&st)
    })
}

/// The rows from `from` to `to`, both included, by code point.
pub fn chars_in_range(from: i32, to: i32) -> Result<Vec<u8>, String> {
    UNICODE.with(|db| {
        let Some(st) =
            db.prepare("SELECT codepoint,name FROM chars WHERE codepoint BETWEEN ?1 AND ?2 ORDER BY codepoint;")
        else {
            return Ok(Vec::new());
        };
        st.bind_int(1, from);
        st.bind_int(2, to);
        listing(&st)
    })
}

pub fn count() -> Result<i32, String> {
    UNICODE.with(|db| {
        let Some(st) = db.prepare("SELECT COUNT(*) FROM chars;") else { return Ok(0) };
        Ok(if st.row() { st.column_int(0) } else { 0 })
    })
}

/// The whole row of `cp`, its columns as text joined by `;` (a NULL as nothing).
pub fn char_info(cp: i32) -> Result<Vec<u8>, String> {
    UNICODE.with(|db| {
        let Some(st) = db.prepare("SELECT * FROM chars WHERE codepoint=?1;") else { return Ok(Vec::new()) };
        st.bind_int(1, cp);
        let mut out = Vec::new();
        if st.row() {
            for col in 0..st.column_count() {
                if col > 0 {
                    out.push(b';');
                }
                if let Some(t) = st.column_text(col) {
                    out.extend_from_slice(&t);
                }
            }
        }
        Ok(out)
    })
}

/// The code point of the name, matched without regard to ASCII case; -1 when no row has it.
pub fn codepoint_by_name(name: &[u8]) -> Result<i32, String> {
    UNICODE.with(|db| {
        let Some(st) = db.prepare("SELECT codepoint FROM chars WHERE name=?1 COLLATE NOCASE LIMIT 1;") else {
            return Ok(-1);
        };
        st.bind_text(1, name)?;
        Ok(if st.row() { st.column_int(0) } else { -1 })
    })
}

pub fn contains_name(name: &[u8]) -> Result<i32, String> {
    Ok(if codepoint_by_name(name)? >= 0 { 1 } else { 0 })
}
