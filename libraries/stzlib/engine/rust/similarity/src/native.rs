//! The five natives of the group that take lists, written by hand: stz_seam reads numbers, texts and handles, and
//! has no reader for a list yet. Each reads its arguments through `stz_seam::call` like a generated native -- the
//! count is checked, a refusal names the native -- and reads a list through the host's own list callbacks, the only
//! way Haro lets an engine see a list (haro vm/src/native.zig, HostApi).
//!
//! A list must hold numbers only: an item that is a text, a list or nothing is refused, where the Zig bridge read it
//! as 0. A Haro integer in a list reaches the engine as the double nearest it (Haro's own conversion, list_num), so an
//! integer past 2^53 is rounded there; the host gives no way to see the exact integer.
//!
//! When the seam gains list types, these natives become declarations in seam.decl and this file goes.

use crate::similarity;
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

/// The numbers of the list argument `k` (1-based) holds; refused when it is no list, or holds anything but numbers.
fn numbers(a: &Args, vals: &[RppVal], k: usize) -> Result<Vec<f64>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is {} where a list of numbers is wanted", kind(v.tag))));
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list, as list_tag counts.
        let tag = unsafe { (h.list_tag)(list, i) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("argument {k}, item {i}, is {} where a number is wanted", kind(tag))));
        }
        // SAFETY: as above.
        out.push(unsafe { (h.list_num)(list, i) });
    }
    Ok(out)
}

/// A metric of two lists of numbers.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn pair(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    f: fn(&[f64], &[f64]) -> f64,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call(name, args, argc, out, |a| {
            a.expect(2)?;
            let x = numbers(a, vals, 1)?;
            let y = numbers(a, vals, 2)?;
            Ok(Answer::Num(similarity::pair_metric(&x, &y, f)))
        })
    }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn cosine(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { pair("stzenginesimcosine", args, argc, out, similarity::cosine) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn euclidean(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { pair("stzenginesimeuclidean", args, argc, out, similarity::euclidean) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn manhattan(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { pair("stzenginesimmanhattan", args, argc, out, similarity::manhattan) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dot_product(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { pair("stzenginesimdotproduct", args, argc, out, similarity::dot_product) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn magnitude(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginesimmagnitude", args, argc, out, |a| {
            a.expect(1)?;
            let x = numbers(a, vals, 1)?;
            Ok(Answer::Num(similarity::magnitude(&x)))
        })
    }
}
