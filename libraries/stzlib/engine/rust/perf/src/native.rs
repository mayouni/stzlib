//! The natives of the group written by hand, each in Haro's call shape, reading its arguments through stz_seam like a
//! generated one:
//!
//! * the four destroys, which refuse a stale handle before releasing (the Zig bridge reads the object with
//!   `getHandleOrRaise` before it releases it), and refuse a family's child series, which its family frees;
//! * a family's child series and child histogram, which put each child's store in Haro's table once and answer the
//!   same handle every time (the Zig bridge's `retHandleOnce`).

use crate::perf;
use std::ffi::c_int;
use stz_seam::{RppVal, call};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn series_destroy(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineperfseriesdestroy", args, argc, out, perf::series_destroy) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn trace_destroy(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineperftracedestroy", args, argc, out, perf::trace_destroy) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn prof_destroy(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineprofdestroy", args, argc, out, perf::prof_destroy) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn family_child_series(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineperffamilychildseries", args, argc, out, perf::family_child_series) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn family_child_hist(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineperffamilychildhist", args, argc, out, perf::family_child_hist) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn family_destroy(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call("stzengineperffamilydestroy", args, argc, out, perf::family_destroy) }
}
