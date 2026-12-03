//! The two natives of the group written by hand: `stzenginetestoornodehit` and `stzenginetestoornodehitid` take one
//! argument or two (ring_bridge_testoor.zig reads `paracount`). Their arguments are read through `stz_seam::call` like
//! a generated native's.
//!
//! The numbers keep the Zig bridge's designed clamps, which are part of the contract and not defects: a slot below 1,
//! past 4e9 or NaN is the slot 0 (never registered: the hit counts nowhere), a fractional slot is truncated; a number
//! of hits below 0 or NaN is 0, one from 1e15 up is the largest count a node line carries, a fraction is truncated.
//! A value that is no number, and a wrong number of arguments, are refused.

use crate::counters::MAX_HITS;
use crate::testoor::with_nodes;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal, call, exact_u64};

/// the bridge's toSlot
fn to_slot(v: f64) -> u32 {
    if !(v >= 1.0) || v > 4.0e9 {
        return 0;
    }
    exact_u64(v.trunc()).and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

/// the bridge's toCount
fn to_count(v: f64) -> u64 {
    if !(v >= 0.0) {
        return 0;
    }
    if v >= 1.0e15 {
        return MAX_HITS;
    }
    exact_u64(v.trunc()).unwrap_or(0)
}

/// argument `k` as a slot: any number Haro holds, clamped as the bridge clamps it
fn slot_arg(a: &Args, k: usize) -> Result<u32, Refusal> {
    match a.f64(k) {
        Ok(v) => Ok(to_slot(v)),
        // an integer past 2^53, which no double holds exactly: past 4e9, so the slot 0
        Err(e) => a.i64(k).map(|_| 0).map_err(|_| e),
    }
}

/// argument `k` as a number of hits: any number Haro holds, clamped as the bridge clamps it
fn count_arg(a: &Args, k: usize) -> Result<u64, Refusal> {
    match a.f64(k) {
        Ok(v) => Ok(to_count(v)),
        // an integer past 2^53: past 1e15 when positive, below 0 when negative
        Err(e) => a.i64(k).map(|i| if i < 0 { 0 } else { MAX_HITS }).map_err(|_| e),
    }
}

/// nodehit(slot [, hits]): the count after; 0 for a slot never registered
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn node_hit(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginetestoornodehit", args, argc, out, |a| {
            let n = a.count();
            if n != 1 && n != 2 {
                return Err(a.refuse(String::from(
                    "Testoor: NodeHit wants a slot and, optionally, a number of hits",
                )));
            }
            let s = slot_arg(a, 1)?;
            let by = if n == 2 { count_arg(a, 2)? } else { 1 };
            let c = with_nodes(|nodes| nodes.hit(s, by));
            Ok(Answer::Int(i64::try_from(c).unwrap_or(i64::MAX)))
        })
    }
}

/// nodehitid(id [, hits]): the count after; 0 for an id that cannot be a node line's
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn node_hit_id(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginetestoornodehitid", args, argc, out, |a| {
            let n = a.count();
            if n != 1 && n != 2 {
                return Err(a.refuse(String::from(
                    "Testoor: NodeHitId wants an id and, optionally, a number of hits",
                )));
            }
            let id = a.bytes(1)?;
            let by = if n == 2 { count_arg(a, 2)? } else { 1 };
            let c = with_nodes(|nodes| nodes.hit_id(id, by));
            Ok(Answer::Int(i64::try_from(c).unwrap_or(i64::MAX)))
        })
    }
}
