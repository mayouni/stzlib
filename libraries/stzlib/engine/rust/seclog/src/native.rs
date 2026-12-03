//! The two natives of the group written by hand, both about a ledger's ONE id: `stzengineseclogcreate` keeps the id
//! Haro's table mints for the new ledger inside it, and `stzengineseclogcurrent` answers that same id for the
//! process's current ledger -- minting one, once, for a ledger the engine door opened (ring_bridge_seclog.zig keeps
//! `ring_id` for this). The generated natives store an object and forget its id, so these read their arguments
//! through `stz_seam::call` like a generated native and keep the id the seam's `store` answers.

use crate::seclog::{self, SecLog};
use std::ffi::c_int;
use std::sync::Arc;
use stz_seam::{Answer, RppVal, call, store};

/// create(capacity): the new ledger's handle, or the null handle 0 for a capacity of 0 or one that cannot be held.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn create(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzengineseclogcreate", args, argc, out, |a| {
            a.expect(1)?;
            let Some(ledger) = seclog::new_ledger(a.usize(1)?) else { return Ok(Answer::Int(0)) };
            let ans = store(SecLog(Arc::clone(&ledger)), a)?;
            if let Answer::Int(id) = ans {
                *ledger.ring_id.lock().unwrap_or_else(|p| p.into_inner()) = id;
            }
            Ok(ans)
        })
    }
}

/// current(): the current ledger's handle -- the id it was created under -- or 0 when none is current.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn current(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzengineseclogcurrent", args, argc, out, |a| {
            a.expect(0)?;
            let Some(ledger) = seclog::current_slot().clone() else { return Ok(Answer::Int(0)) };
            let mut id = ledger.ring_id.lock().unwrap_or_else(|p| p.into_inner());
            if *id == 0 {
                // opened by the engine door: its id is minted the first time a program asks
                if let Answer::Int(n) = store(SecLog(Arc::clone(&ledger)), a)? {
                    *id = n;
                }
            }
            Ok(Answer::Int(*id))
        })
    }
}
