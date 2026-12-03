//! The three names of the bridge that reach ggml (neural_matmul.zig): StzEngineMatrixMulGgml, MulGgmlStats and
//! MulGgmlStatsReset. They stay registered, in their place, and REFUSE every call, whatever its arguments: ggml
//! becomes one shared crate, stz_ggml, for the matrix and neural groups, and is not ported here (the desk's ruling,
//! stzlib-rust batch 5, 2026-12-03; C++ inside a Rust library is not proven yet, RUSTPORT-CPP-01). When stz_ggml
//! exists, these natives call it and the product's resident-operand cache comes with it.

use std::ffi::c_int;
use stz_seam::{RppVal, call};

/// What every call of the three answers: a refusal naming the native.
const NOT_PORTED: &str = "not ported yet (ggml waits for stz_ggml)";

/// One refusing native.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn refuse(name: &'static str, args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call(name, args, argc, out, |a| Err(a.refuse(String::from(NOT_PORTED)))) }
}

/// stzenginematrixmulggml: refused.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mul_ggml(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { refuse("stzenginematrixmulggml", args, argc, out) }
}

/// stzenginematrixmulggmlstats: refused.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mul_ggml_stats(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { refuse("stzenginematrixmulggmlstats", args, argc, out) }
}

/// stzenginematrixmulggmlstatsreset: refused.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mul_ggml_stats_reset(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { refuse("stzenginematrixmulggmlstatsreset", args, argc, out) }
}
