//! Part E's one native written by hand (GPU-SPLIT-01): stzenginegpufoundrymatmulf16 takes 4 or 5 arguments -- the
//! bridge reads the fifth, the variant, only when the call carries it, and -1 (ask the table) when it does not -- which
//! a seam.decl line cannot say. It reads its arguments through `stz_seam::call` like a generated native: a count other
//! than 4 or 5 is refused (the Zig reads a missing one as 0 and ignores one too many), a refusal names the native,
//! a panic is a refusal.

use std::ffi::c_int;
use stz_seam::{Answer, RppVal, call};

/// stzenginegpufoundrymatmulf16(m, k, n, reps [, variant]): a status; the slots in foundryf16result.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn foundry_matmul_f16(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpufoundrymatmulf16", args, argc, out, |a| {
            let n = a.count();
            if n != 4 && n != 5 {
                let verb = if n == 1 { "was" } else { "were" };
                return Err(a.refuse(format!("takes 4 or 5 arguments, and {n} {verb} given")));
            }
            let (m, k, nn, reps) = (a.f64(1)?, a.f64(2)?, a.f64(3)?, a.f64(4)?);
            let variant = if n == 5 { a.f64(5)? } else { -1.0 };
            let st = crate::gpu_foundry::stz_gpu_foundry_matmul_f16(m, k, nn, reps, variant).map_err(|e| a.refuse(e))?;
            Ok(Answer::Int(i64::from(st)))
        })
    }
}
