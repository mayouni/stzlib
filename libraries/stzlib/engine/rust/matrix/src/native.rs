//! The two list natives of the group, written by hand: stz_seam reads numbers, texts and handles and answers numbers,
//! texts and handles, and these answer a LIST (SvdFull) or take one (NewFromList). Each reads its arguments through
//! `stz_seam::call` like a generated native -- the count is checked, a refusal names the native -- and reads or
//! builds a list through the host's own list callbacks, the only way Haro lets an engine see or make one (haro
//! vm/src/native.zig, HostApi; a list argument is lent for the call, and the list placed in `out` passes its
//! reference to the VM). The three ggml names, also written by hand, are in ggml.rs.
//!
//! When the seam gains list types, these natives become declarations in seam.decl and this file goes.

use crate::matrix;
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, Refusal, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, host};

fn kind(tag: u32) -> &'static str {
    match tag {
        TAG_NIL => "nothing",
        TAG_INT | TAG_NUM => "a number",
        TAG_STR => "a text",
        TAG_LIST => "a list",
        _ => "a value of another kind",
    }
}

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

/// Writes a list of these numbers into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_numbers(out: *mut RppVal, items: &[f64]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for &x in items {
        // SAFETY: list_push_num is Haro's, given the list it just made.
        unsafe { (h.list_push_num)(list, x) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// The list argument `k` (1-based) is: refused when it is no list.
fn list_arg(a: &Args, vals: &[RppVal], k: usize) -> Result<*mut c_void, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is {} where a list of rows is wanted", kind(v.tag))));
    }
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    Ok(std::ptr::with_exposed_provenance_mut::<c_void>(addr))
}

/// stzenginematrixsvdfull(h): [converged, k, U (m*k), S (k), V (n*k)], or 0 for the null handle.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn svd_full(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut items: Option<Vec<f64>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginematrixsvdfull", args, argc, out, |a| {
            a.expect(1)?;
            items = matrix::svd_full(a.nullable::<matrix::Matrix>(1)?);
            // the answer for no matrix; replaced by the list below when there is one
            Ok(Answer::Int(0))
        })
    };
    if rc == 0 {
        if let Some(v) = items {
            // SAFETY: `out` is this call's answer slot, as this function's contract says.
            unsafe { answer_numbers(out, &v) };
        }
    }
    rc
}

/// stzenginematrixnewfromlist(rows, cols, list of rows): a rows * cols matrix filled from the list, row by row.
///
/// A row the list does not reach, and a cell its row does not reach, stay 0, as in the Zig; items past the shape are
/// not read. A row that is not a list, and an item that is not a number, are refused, where the Zig skipped them and
/// left a 0. A dimension of 0 answers the null handle 0; a negative one, and one past i32, stop the Zig host (an
/// @intFromFloat into usize, an @intCast into i32) and are refused here.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn new_from_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe { call("stzenginematrixnewfromlist", args, argc, out, |a| new_from_list_body(a, vals)) }
}

/// The body of new_from_list, given the call's arguments as Haro passed them.
fn new_from_list_body(a: &Args, vals: &[RppVal]) -> Result<Answer, Refusal> {
    a.expect(3)?;
    let rows = a.usize(1)?;
    let cols = a.usize(2)?;
    let outer = list_arg(a, vals, 3)?;
    if rows == 0 || cols == 0 {
        return Ok(Answer::Int(0));
    }
    for (k, v) in [(1, rows), (2, cols)] {
        if i32::try_from(v).is_err() {
            return Err(a.refuse(format!("argument {k} is {v}, past the largest matrix dimension (a 32-bit integer)")));
        }
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    // SAFETY: list_len is Haro's; the list is lent for the call.
    let n_outer = unsafe { (h.list_len)(outer) };
    let mut row_list: *mut c_void = std::ptr::null_mut();
    let mut row_len: u32 = 0;
    let mut row_at: usize = usize::MAX;
    let made = matrix::from_cells(rows, cols, |r, c| {
        let ri = u32::try_from(r + 1).map_err(|_| a.refuse(format!("row {} is past the list", r + 1)).0)?;
        if ri > n_outer {
            return Ok(None);
        }
        if row_at != r {
            // SAFETY: list_tag is Haro's; ri is 1-based and inside the list.
            let tag = unsafe { (h.list_tag)(outer, ri) };
            if tag != TAG_LIST {
                return Err(a.refuse(format!("argument 3, row {ri}, is {} where a list of numbers is wanted", kind(tag))).0);
            }
            // SAFETY: list_list is Haro's; the item at ri is a list, lent with its parent for the call.
            row_list = unsafe { (h.list_list)(outer, ri) };
            // SAFETY: list_len is Haro's, given the row it just answered.
            row_len = unsafe { (h.list_len)(row_list) };
            row_at = r;
        }
        let ci = u32::try_from(c + 1).map_err(|_| a.refuse(format!("column {} is past the row", c + 1)).0)?;
        if ci > row_len {
            return Ok(None);
        }
        // SAFETY: list_tag is Haro's; ci is 1-based and inside the row.
        let tag = unsafe { (h.list_tag)(row_list, ci) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("argument 3, row {ri}, item {ci}, is {} where a number is wanted", kind(tag))).0);
        }
        // SAFETY: list_num is Haro's; the item at ci is a number.
        Ok(Some(unsafe { (h.list_num)(row_list, ci) }))
    })
    .map_err(Refusal)?;
    match made {
        Some(m) => stz_seam::store(m, a),
        None => Ok(Answer::Int(0)),
    }
}
