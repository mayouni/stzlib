//! The one native of the group written by hand: `stzengineintseqtoringlist` answers a LIST, and stz_seam answers
//! numbers, texts and handles only. Its argument is read through `stz_seam::call` like a generated native's -- the
//! count is checked, the handle read as `nullable`, a refusal names the native -- and the list is built after, through
//! the host's own list callbacks, the only way Haro lets an engine make one (haro vm/src/native.zig, HostApi:
//! list_new, list_push_num; the list placed in `out` passes its reference to the VM). The values cross as doubles, as
//! the Zig bridge's `ring_list_adddouble` sends them. The same shape as sequence/src/native.rs.
//!
//! When the seam gains list answers, this native becomes a declaration in seam.decl and this file goes.

use crate::intseq::{self, IntSeq};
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

/// to_ring_list(sequence): its values as a list of numbers; an empty list for the null handle 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn to_ring_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut items: Vec<f64> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzengineintseqtoringlist", args, argc, out, |a| {
            a.expect(1)?;
            if let Some(s) = a.nullable::<IntSeq>(1)? {
                items = s.items().iter().map(|&x| intseq::to_f64(x)).collect();
            }
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_numbers(out, &items) };
    }
    rc
}
