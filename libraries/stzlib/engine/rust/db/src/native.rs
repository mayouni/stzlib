//! The two natives of the group written by hand, `stzenginedbexecp` and `stzenginedbqueryp`: they take a LIST of
//! parameters, and queryp answers a list of rows, which stz_seam does not read or answer yet. Their numbers and texts
//! are read through `stz_seam::call` like a generated native's -- the count is checked, a refusal names the native --
//! and the lists through the host's own callbacks, the only way Haro lets an engine see or make one (haro
//! vm/src/native.zig, HostApi).
//!
//! The list is read as the Zig bridge reads it: a text binds as TEXT with its exact length, a number as INTEGER when it
//! is whole and within 2^53, as REAL otherwise; anything else is refused when its turn to bind comes. A Haro integer
//! reaches the engine as the double nearest it (list_num), as it reaches the Zig through Ring's API.
//!
//! When the seam gains list types, these natives become declarations in seam.decl and this file goes.

use crate::db::{self, Cell, Param};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, host};

/// The arguments of a call as Haro passes them, for reading a list.
///
/// # Safety
/// `args` and `argc` are as Haro passes them to a native: `argc` values at `args`, valid for the call.
unsafe fn raw<'a>(args: *const RppVal, argc: u32) -> &'a [RppVal] {
    let n = usize::try_from(argc).unwrap_or(0);
    if n == 0 || args.is_null() {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(args, n) }
}

/// The parameters of the list argument `k` (1-based); None when it is no list.
fn params(vals: &[RppVal], k: usize) -> Option<Vec<Param>> {
    let v = vals.get(k.checked_sub(1)?)?;
    if v.tag != TAG_LIST {
        return None;
    }
    let h = host()?;
    let addr = usize::try_from(v.bits).ok()?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::new();
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list.
        let tag = unsafe { (h.list_tag)(list, i) };
        let p = match tag {
            TAG_STR => {
                let mut len: u32 = 0;
                // SAFETY: as above; the host writes the text's length and answers its bytes, lent for the call.
                let ptr = unsafe { (h.list_str)(list, i, &raw mut len) };
                let len = usize::try_from(len).unwrap_or(0);
                if ptr.is_null() || len == 0 {
                    Param::Text(Vec::new())
                } else {
                    // SAFETY: the host answers len bytes at ptr, valid for the call.
                    Param::Text(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec())
                }
            }
            // SAFETY: as above.
            TAG_INT | TAG_NUM => Param::Number(unsafe { (h.list_num)(list, i) }),
            _ => Param::Other,
        };
        out.push(p);
    }
    Some(out)
}

/// Writes the rows into `out` as a list of lists; leaves `out` as it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_rows(out: *mut RppVal, rows: &[Vec<Cell>]) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for row in rows {
        // SAFETY: as above.
        let inner = unsafe { (h.list_new)() };
        if inner.is_null() {
            return;
        }
        for cell in row {
            match cell {
                // SAFETY: list_push_num is Haro's, given the list it just made.
                Cell::Number(x) => unsafe { (h.list_push_num)(inner, *x) },
                Cell::Text(t) => {
                    let n = u32::try_from(t.len()).unwrap_or(u32::MAX);
                    // SAFETY: list_push_str copies n bytes of t, which lives for the call.
                    unsafe { (h.list_push_str)(inner, t.as_ptr(), n) };
                }
            }
        }
        // SAFETY: list_push_list is Haro's: the inner list's reference passes to the outer list.
        unsafe { (h.list_push_list)(list, inner) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else { return };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// execp(db, sql, params): the rows changed.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn exec_p(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginedbexecp", args, argc, out, |a| {
            // a missing list is the Zig bridge's own refusal, after the statement is prepared; more is refused here
            if a.count() > 3 {
                return Err(a.refuse(format!("takes 3 arguments, and {} were given", a.count())));
            }
            let r = db::exec_p(a.i32(1)?, a.bytes(2)?, || params(vals, 3)).map_err(|e| a.refuse(e))?;
            Ok(Answer::Int(i64::from(r)))
        })
    }
}

/// queryp(db, sql, params [, typed]): the rows, each a list of cells.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn query_p(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginedbqueryp", args, argc, out, |a: &Args| {
            let typed = match a.count() {
                0..=3 => false,
                4 => a.finite(4)? != 0.0,
                n => return Err(a.refuse(format!("takes 3 or 4 arguments, and {n} were given"))),
            };
            rows = db::query_p(a.i32(1)?, a.bytes(2)?, || params(vals, 3), typed).map_err(|e| a.refuse(e))?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_rows(out, &rows) };
    }
    rc
}
