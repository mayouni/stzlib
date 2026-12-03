//! The four natives of the group written by hand: the bulk draws answer a LIST, and stz_seam answers numbers, texts and
//! handles only. Their arguments are read through `stz_seam::call` like a generated native's -- the count is checked,
//! the types read through the input rule, a refusal names the native -- and the list is built after, through the
//! host's own list callbacks, the only way Haro lets an engine make one (haro vm/src/native.zig, HostApi: list_new,
//! list_push_num; the list placed in `out` passes its reference to the VM). The values cross as doubles, as the Zig
//! bridge's `ring_list_adddouble` sends them. The same shape as sequence/src/native.rs.
//!
//! When the seam gains list answers, these natives become declarations in seam.decl and this file goes.

use crate::random;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal, TAG_LIST, call, host};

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

/// Runs one bulk native: `draw` reads the arguments and answers the numbers; the list is written after the call.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn bulk(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    draw: impl FnOnce(&Args) -> Result<Vec<f64>, Refusal>,
) -> c_int {
    let mut items: Vec<f64> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = draw(a)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_numbers(out, &items) };
    }
    rc
}

/// n_gauss(n, mean, stddev).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn n_gauss(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        bulk("stzenginerandomngauss", args, argc, out, |a| {
            a.expect(3)?;
            Ok(random::n_gauss(a.usize(1)?, a.f64(2)?, a.f64(3)?))
        })
    }
}

/// n_exp(n, lambda).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn n_exp(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        bulk("stzenginerandomnexp", args, argc, out, |a| {
            a.expect(2)?;
            Ok(random::n_exp(a.usize(1)?, a.f64(2)?))
        })
    }
}

/// n_poisson(n, lambda): the counts as doubles.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn n_poisson(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        bulk("stzenginerandomnpoisson", args, argc, out, |a| {
            a.expect(2)?;
            Ok(random::n_poisson(a.usize(1)?, a.f64(2)?).into_iter().map(random::count_to_f64).collect())
        })
    }
}

/// n_binomial(n, trials, p): the counts as doubles.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn n_binomial(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        bulk("stzenginerandomnbinomial", args, argc, out, |a| {
            a.expect(3)?;
            Ok(random::n_binomial(a.usize(1)?, a.f64(2)?, a.f64(3)?).into_iter().map(random::count_to_f64).collect())
        })
    }
}
