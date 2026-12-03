//! The natives of the group written by hand, each reading its arguments through `stz_seam::call` like a generated one:
//!
//! * `stzengineaspfree` refuses a stale handle before it releases (ring_bridge_asp.zig reads the program with
//!   `getHandleOrRaise` first), and answers nothing, as the Zig bridge does;
//! * `stzengineaspanswersets` answers a LIST -- the answer sets, each a list of atom texts -- and stz_seam answers no
//!   list, so it is built after the call through the host's own list callbacks (haro vm/src/native.zig, HostApi: a
//!   list from list_new holds one reference; list_push_list hands it to the parent; the list placed in `out` hands its
//!   reference to the VM), as csv/src/native.rs builds its grid.

use crate::asp;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn free(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzengineaspfree", args, argc, out, |a| {
            a.expect(1)?;
            a.nullable::<asp::Asp>(1)?;
            drop(a.release::<asp::Asp>(1)?);
            Ok(Answer::Nil)
        })
    }
}

/// Writes the answer sets into `out` as a list of lists of texts; leaves `out` as it is when the host cannot make a
/// list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_sets_list(out: *mut RppVal, sets: &[Vec<Vec<u8>>]) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for set in sets {
        // SAFETY: list_new, list_push_str and list_push_list are Haro's; each set's list is filled, then handed to
        // `list` once and not touched again.
        unsafe {
            let inner = (h.list_new)();
            if inner.is_null() {
                continue;
            }
            for atom in set {
                // an atom is a symbol's text, far below u32::MAX bytes
                let Ok(n) = u32::try_from(atom.len()) else { continue };
                (h.list_push_str)(inner, atom.as_ptr(), n);
            }
            (h.list_push_list)(list, inner);
        }
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn answer_sets(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut sets: Vec<Vec<Vec<u8>>> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzengineaspanswersets", args, argc, out, |a| {
            a.expect(1)?;
            sets = asp::answer_sets(a.nullable::<asp::Asp>(1)?);
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_sets_list(out, &sets) };
    }
    rc
}
