//! The one native of the group written by hand: `stzenginecsvdump` answers a LIST -- the whole grid, a list of rows,
//! each a list of cell texts -- and stz_seam answers numbers, texts and handles only. Its arguments are read through
//! `stz_seam::call` like a generated native's (the count checked, a refusal naming the native), and the list is built
//! after, through the host's own list callbacks (haro vm/src/native.zig, HostApi: a list from list_new holds one
//! reference; list_push_list hands it to the parent; the list placed in `out` hands its reference to the VM).
//!
//! When the seam gains list answers, this native becomes a declaration in seam.decl and this file goes.

use crate::csv;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

/// Writes the grid into `out` as a list of rows; leaves `out` as it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_grid(out: *mut RppVal, rows: &[Vec<Vec<u8>>]) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for row in rows {
        // SAFETY: list_new, list_push_str and list_push_list are Haro's; each row list is filled, then handed to
        // `list` once and not touched again.
        unsafe {
            let r = (h.list_new)();
            if r.is_null() {
                continue;
            }
            for cell in row {
                // a cell is part of a text Haro handed over, so at most u32::MAX bytes
                let Ok(n) = u32::try_from(cell.len()) else { continue };
                (h.list_push_str)(r, cell.as_ptr(), n);
            }
            (h.list_push_list)(list, r);
        }
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// dump(text, separator): the grid in one crossing; the empty text answers the empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dump(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginecsvdump", args, argc, out, |a| {
            a.expect(2)?;
            rows = csv::rows_of(a.bytes(1)?, a.bytes(2)?).map_err(|e| a.refuse(e))?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_grid(out, &rows) };
    }
    rc
}
