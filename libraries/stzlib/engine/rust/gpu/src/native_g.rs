//! Part G's natives written by hand: the three checker names that take LISTS (stzenginegpuverify,
//! stzenginegpuverifyspec, stzenginegpuverifyroofline), read through native_a's list readers until SEAM-LIST-01
//! lands, and the two that
//! answer 1 after acting. Each follows its bridge function in ring_bridge_gpu.zig at stzlib 9f08c4dec: the params
//! uniform is packed as the bridge's packParams packs it (u32 nElems, u32 0, then the scalars as f32s; more than 14
//! scalars is BAD_ARG, an argument that is no list carries none), and an id list that is no list, empty or longer
//! than 8 is BAD_ARG, as readIds answers.

use crate::gpu;
use crate::gpu_verify::{self, Shape, SpecShapeArgs};
use crate::native_a::{ids_arg, list_arg, raw, status};
use std::ffi::c_int;
use stz_gpucore::num::f32_of;
use stz_seam::{Args, Refusal, RppVal, call};

/// The params uniform: nElems, a pad, the scalars of list argument `k`; None for more than 14 scalars.
fn pack_params(a: &Args, vals: &[RppVal], nelems: u32, k: usize) -> Result<Option<Vec<u8>>, Refusal> {
    let mut blob = [0u8; gpu::PARAMS_BYTES];
    blob[0..4].copy_from_slice(&nelems.to_le_bytes());
    let mut blen: usize = 8;
    if let Some(l) = list_arg(a, vals, k)? {
        let ns = l.len();
        if ns > 14 {
            return Ok(None);
        }
        let place = |i: u32| format!("argument {k}, item {i},");
        for i in 1..=ns {
            let at = 8 + 4 * usize::try_from(i - 1).unwrap_or(0);
            blob[at..at + 4].copy_from_slice(&f32_of(l.number(a, i, &place)?).to_bits().to_le_bytes());
        }
        blen = 8 + 4 * usize::try_from(ns).unwrap_or(0);
    }
    Ok(Some(blob[..blen].to_vec()))
}

/// stzenginegpuverify(kRef, kCand, nA, aScalars, aIdsA, wxRefA, wxCandA, nB, aIdsB, wxRefB, wxCandB, reps, band):
/// a status; the verdict and the measurements in stzenginegpuverifyresult. Both shapes take the scalars of argument
/// 4; each id list ends with the REFERENCE output (the candidate gets its own, made here).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn verify(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuverify", args, argc, out, |a| {
            a.expect(13)?;
            let n_a = a.u32(3)?;
            let Some(pa) = pack_params(a, vals, n_a, 4)? else { return Ok(status(gpu::BAD_ARG)) };
            let n_b = a.u32(8)?;
            let Some(pb) = pack_params(a, vals, n_b, 4)? else { return Ok(status(gpu::BAD_ARG)) };
            let ids_a = match ids_arg(a, vals, 5)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let ids_b = match ids_arg(a, vals, 9)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let (kref, kcand) = (a.i64(1)?, a.i64(2)?);
            let sa = Shape { params: &pa, ids: &ids_a, n: f64::from(n_a), wx_ref: a.f64(6)?, wx_cand: a.f64(7)? };
            let sb = Shape { params: &pb, ids: &ids_b, n: f64::from(n_b), wx_ref: a.f64(10)?, wx_cand: a.f64(11)? };
            let (reps, band) = (a.f64(12)?, a.f64(13)?);
            gpu_verify::stz_gpu_verify(kref, kcand, &sa, &sb, reps, band).map(status).map_err(|e| a.refuse(e))
        })
    }
}

/// stzenginegpuverifyspec(cSpec, kCand, nA, aScalars, aIdsA, wxA, nB, aIdsB, wxB, reps, band [, aScalarsB]): a status;
/// the verdict and the measurements in stzenginegpuverifyresult, a refusal's reason in stzenginegpuverifyerror. Each
/// id list is the inputs then the CANDIDATE's output (n + 256 floats); a twelfth argument gives the hidden shape its
/// own scalars, else both shapes take those of argument 4.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn verify_spec(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuverifyspec", args, argc, out, |a| {
            if a.count() != 11 && a.count() != 12 {
                return Err(a.refuse(format!("takes 11 or 12 arguments, and {} were given", a.count())));
            }
            let spec = a.bytes(1)?;
            let n_a = a.u32(3)?;
            let Some(pa) = pack_params(a, vals, n_a, 4)? else { return Ok(status(gpu::BAD_ARG)) };
            let scal_b = if a.count() >= 12 { 12 } else { 4 };
            let n_b = a.u32(7)?;
            let Some(pb) = pack_params(a, vals, n_b, scal_b)? else { return Ok(status(gpu::BAD_ARG)) };
            let ids_a = match ids_arg(a, vals, 5)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let ids_b = match ids_arg(a, vals, 8)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let kcand = a.i64(2)?;
            let sa = SpecShapeArgs { params: &pa, ids: &ids_a, n: f64::from(n_a), wx: a.f64(6)? };
            let sb = SpecShapeArgs { params: &pb, ids: &ids_b, n: f64::from(n_b), wx: a.f64(9)? };
            let (reps, band) = (a.f64(10)?, a.f64(11)?);
            gpu_verify::stz_gpu_verify_spec(spec, kcand, &sa, &sb, reps, band).map(status).map_err(|e| a.refuse(e))
        })
    }
}

/// stzenginegpuverifyroofline(hKernel, nElems, aScalars, aIds, wx, bytes, flops, reps): 0, or -1 with no device;
/// the numbers in stzenginegpuverifyresult(24 to 30).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn verify_roofline(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuverifyroofline", args, argc, out, |a| {
            a.expect(8)?;
            let nelems = a.u32(2)?;
            let Some(params) = pack_params(a, vals, nelems, 3)? else { return Ok(status(gpu::BAD_ARG)) };
            let ids = match ids_arg(a, vals, 4)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let kernel = a.i64(1)?;
            let (wx, bytes, flops, reps) = (a.f64(5)?, a.f64(6)?, a.f64(7)?, a.f64(8)?);
            gpu_verify::stz_gpu_verify_roofline(kernel, &params, &ids, wx, bytes, flops, reps)
                .map(status)
                .map_err(|e| a.refuse(e))
        })
    }
}

/// stzenginegpuverifydeclareflops(nVisible, nHidden): the NEXT verify's candidate does this much work; answers 1.
pub fn declare_flops(visible: f64, hidden: f64) -> i32 {
    gpu_verify::stz_gpu_verify_declare_flops(visible, hidden);
    1
}

/// stzenginegpuverifypeakset(nGflops): pin the peak for this process (0 clears); answers 1.
pub fn peak_set(gflops: f64) -> i32 {
    gpu_verify::stz_gpu_verify_peak_set(gflops);
    1
}
