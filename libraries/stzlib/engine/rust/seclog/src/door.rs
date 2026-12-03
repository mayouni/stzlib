//! THE ENGINE DOOR (SECURITY-R18b, R18c): the two C functions another engine library finds by name in stz_seclog.dll
//! (seclog_door.zig in the Zig engine, testsrv/src/seclog_door.rs in the Rust one) and calls without passing Haro.
//! Their names and C signatures are ring_bridge_seclog.zig's, exactly:
//!
//!     i32 stz_seclog_door_fact(kind, kind_len, actor, actor_len, subject, subject_len, origin, origin_len,
//!                              what, what_len)                    1 written, 0 not
//!     i32 stz_seclog_door_shut_query(kind, kind_len, name, name_len, out, out_cap)
//!                                                                 the advisory's length in out, or -1 when open
//!
//! Each text is a pointer and a length, lent for the call. A panic inside is caught here and answered as a failure
//! (0, or -1), never unwound into the caller.

use crate::{seclog, shut};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The bytes a caller lends: `len` bytes at `p`, or none.
///
/// # Safety
/// When `len` is not 0, `p` points to `len` readable bytes that stay valid for the call.
unsafe fn lent<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if p.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(p, len) }
}

/// Writes one observed fact to the process ledger, opening one when none is current: 1 written, 0 not.
///
/// # Safety
/// Each pointer is the start of its length in readable bytes, valid for the call (a length of 0 reads nothing).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn stz_seclog_door_fact(
    kind: *const u8,
    kind_len: usize,
    actor: *const u8,
    actor_len: usize,
    subject: *const u8,
    subject_len: usize,
    origin: *const u8,
    origin_len: usize,
    what: *const u8,
    what_len: usize,
) -> i32 {
    // SAFETY: the caller's texts, as this function's contract says.
    let (k, a, s, o, w) = unsafe {
        (
            lent(kind, kind_len),
            lent(actor, actor_len),
            lent(subject, subject_len),
            lent(origin, origin_len),
            lent(what, what_len),
        )
    };
    match catch_unwind(AssertUnwindSafe(|| seclog::door_fact(k, a, s, o, w))) {
        Ok(true) => 1,
        _ => 0,
    }
}

/// The advisory that shut the door of this kind to this name, copied into `out` (at most `out_cap` bytes): its
/// length, or -1 when the door is open.
///
/// # Safety
/// `kind` and `name` are their lengths in readable bytes; `out` is `out_cap` writable bytes; all valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stz_seclog_door_shut_query(
    kind: *const u8,
    kind_len: usize,
    name: *const u8,
    name_len: usize,
    out: *mut u8,
    out_cap: usize,
) -> i32 {
    // SAFETY: the caller's texts, as this function's contract says.
    let (k, n) = unsafe { (lent(kind, kind_len), lent(name, name_len)) };
    let Ok(Some(adv)) = catch_unwind(|| shut::query(k, n, out_cap)) else { return -1 };
    if !adv.is_empty() && !out.is_null() {
        // SAFETY: out has out_cap writable bytes, and adv is at most out_cap long.
        unsafe { std::ptr::copy_nonoverlapping(adv.as_ptr(), out, adv.len()) };
    }
    i32::try_from(adv.len()).unwrap_or(-1)
}
