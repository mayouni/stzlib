//! The one native of the group written by hand, ported from engine/src/ring_bridge_z3.zig: `stzenginez3eval` answers a
//! LIST -- [ status, text, ms ] -- and stz_seam answers no list, and it answers a script that is no text, and a budget
//! that is no whole number in range, IN that list (status 3, the refusal named), as the bridge does and as
//! stzSmtSolver.haro reads it. Its arguments are read through `stz_seam::call` (the count is checked, a refusal names
//! the native); the list is built after the call through the host's own callbacks, as csv/src/native.rs builds its.

use crate::z3;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, exact_u64, host};

/// The arguments of a call as Haro passes them, to read a value's kind.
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

/// The bridge's `budget`: a whole number from 0 to `most`, or None for anything else (not a number, negative, a
/// fraction, past `most`, NaN).
fn budget(v: RppVal, most: u32) -> Option<u32> {
    let n = match v.tag {
        TAG_INT => u64::try_from(v.bits.cast_signed()).ok()?,
        TAG_NUM => exact_u64(f64::from_bits(v.bits))?,
        _ => return None,
    };
    u32::try_from(n).ok().filter(|&x| x <= most)
}

const NOT_TEXT: &str = "LOGIC-SMT-EMPTY: the script is not text";
const MS_UNREADABLE: &str = "LOGIC-SMT-BUDGET-UNREADABLE: the milliseconds are not a whole number from 0 to 86,400,000";
const MB_UNREADABLE: &str = "LOGIC-SMT-BUDGET-UNREADABLE: the megabytes are not a whole number from 0 to 1,000,000";
const NO_MEMORY: &str = "LOGIC-SMT-ERROR: out of memory before Z3 could start";

fn eval_body(a: &Args, vals: &[RppVal]) -> Result<(u8, Vec<u8>, u64), Refusal> {
    a.expect(3)?;
    if vals[0].tag != TAG_STR {
        return Ok((3, NOT_TEXT.as_bytes().to_vec(), 0));
    }
    let Some(ms) = budget(vals[1], 86_400_000) else { return Ok((3, MS_UNREADABLE.as_bytes().to_vec(), 0)) };
    let Some(mb) = budget(vals[2], 1_000_000) else { return Ok((3, MB_UNREADABLE.as_bytes().to_vec(), 0)) };
    let script = a.bytes(1)?;
    Ok(match z3::eval(script, ms, mb) {
        Some(o) => (o.status as u8, o.text, o.ms),
        None => (2, NO_MEMORY.as_bytes().to_vec(), 0),
    })
}

/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer(out: *mut RppVal, status: u8, text: &[u8], ms: u64) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    // Z3's output is far below u32::MAX bytes (the script is at most 16 MB)
    let n = u32::try_from(text.len()).unwrap_or(u32::MAX);
    // SAFETY: list_push_num and list_push_str are Haro's, given the list this native is building; the text is lent for
    // the call and copied by Haro.
    unsafe {
        (h.list_push_num)(list, f64::from(status));
        (h.list_push_str)(list, text.as_ptr(), n);
        // exact: a number of milliseconds is far below 2^53
        (h.list_push_num)(list, ms as f64);
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn eval(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut got: (u8, Vec<u8>, u64) = (0, Vec::new(), 0);
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginez3eval", args, argc, out, |a| {
            got = eval_body(a, vals)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer(out, got.0, &got.1, got.2) };
    }
    rc
}
