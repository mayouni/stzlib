//! The one native of the group written by hand: `stzenginecounterfill` answers a LIST, and stz_seam answers numbers,
//! texts and handles only. Its arguments are read through `stz_seam::call` like a generated native's -- the count is
//! checked, a refusal names the native -- and the list is built after, through the host's own list callbacks, the
//! only way Haro lets an engine make one (haro vm/src/native.zig, HostApi: list_new, list_push_num; the list placed in
//! `out` passes its reference to the VM).
//!
//! When the seam gains list answers, this native becomes a declaration in seam.decl and this file goes.

use crate::sequence;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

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

/// counterfill(start, step, cycle, restart, count, mode): a list of `count` numbers.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn counter_fill(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut items: Vec<f64> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginecounterfill", args, argc, out, |a| {
            a.expect(6)?;
            let v = sequence::counter_fill(a.i64(1)?, a.i64(2)?, a.i64(3)?, a.i64(4)?, a.i64(5)?, a.i32(6)?)
                .map_err(|e| a.refuse(e))?;
            items = v.into_iter().map(sequence::to_f64).collect();
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_numbers(out, &items) };
    }
    rc
}
