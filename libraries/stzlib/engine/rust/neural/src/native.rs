//! The hand-written natives of parts A0 and B: the one that answers a list (stz_seam answers no list until
//! SEAM-LIST-01), read and answered through lists.rs.

use crate::ledger;
use crate::lists::{Reply, native};
use std::ffi::c_int;
use stz_seam::RppVal;

/// `stzengineneuralrunrecords()` -> [ runs asked, records written, records missed, runs refused (a shut model), shut
/// checks that could not reach the list ] in this process
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn run_records(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralrunrecords", args, argc, out, |a| {
            a.expect(0)?;
            Ok(Reply::numbers(ledger::run_records()))
        })
    }
}
