//! The one native of the group written by hand: `stzenginehtmlclasspairs` answers a LIST of [tag, occurrence] pairs,
//! and stz_seam answers numbers, texts and handles only. Its arguments are read through `stz_seam::call` like a
//! generated native's -- the count is checked, the document is a nullable handle, a refusal names the native -- and
//! the list is built after, through the host's own list callbacks, the only way Haro lets an engine make one (haro
//! vm/src/native.zig, HostApi: list_new, list_push_str, list_push_num, list_push_list; a pushed list passes its
//! reference to its parent, and the list placed in `out` passes its reference to the VM).
//!
//! When the seam gains list answers, this native becomes a declaration in seam.decl and this file goes.

use crate::dom;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

/// Writes the pairs into `out`, which holds a finished answer, as a list of [tag, occurrence] lists; leaves `out` as
/// it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_pairs(out: *mut RppVal, pairs: &[(Vec<u8>, i32)]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let outer = unsafe { (h.list_new)() };
    if outer.is_null() {
        return;
    }
    for (tag, occ) in pairs {
        // SAFETY: as above, for the pair's own list.
        let inner = unsafe { (h.list_new)() };
        if inner.is_null() {
            continue;
        }
        let len = u32::try_from(tag.len()).unwrap_or(u32::MAX);
        // SAFETY: list_push_str copies `len` bytes of the tag, which this function holds for the call.
        unsafe { (h.list_push_str)(inner, tag.as_ptr(), len) };
        // SAFETY: list_push_num is Haro's, given the list it made.
        unsafe { (h.list_push_num)(inner, f64::from(*occ)) };
        // SAFETY: list_push_list moves the pair's reference into the outer list; `inner` is not touched after.
        unsafe { (h.list_push_list)(outer, inner) };
    }
    let Ok(bits) = u64::try_from(outer.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// classpairs(document, class): every element of the class, as [tag, occurrence among its tag].
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn class_pairs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut pairs: Vec<(Vec<u8>, i32)> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginehtmlclasspairs", args, argc, out, |a| {
            a.expect(2)?;
            pairs = dom::class_pairs(a.nullable::<dom::Doc>(1)?, a.bytes(2)?);
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_pairs(out, &pairs) };
    }
    rc
}
