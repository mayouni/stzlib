//! Part E's bridge functions (GPU-SPLIT-01): ring_bridge_gpu.zig's own at stzlib 9f08c4dec for the op library (G2),
//! the foundry and the variant table (GK2, GK2e, GK5), each named by its registered name. The one that takes 4 or 5
//! arguments, stzenginegpufoundrymatmulf16, is native_e.rs's.
//!
//! The arguments are read by the seam (seam.decl) as the bridge reads them: an id or a slot index the bridge cuts with
//! @intFromFloat is an integer type (i64, i32; k of TopK a usize); every number the bridge hands on as a double is f64,
//! cut inside the function after the device gate, where the Zig cuts it, and refused where @intFromFloat stops the
//! host. A reduction answers [status, value]; TopK [status, index, value, index, value, ...], indices 0-based.

use crate::gpu;
use crate::gpu_foundry as foundry;
use crate::gpu_ops as ops;
use stz_gpucore::num::f64_of_usize;

/// stzenginegpuopmatmul(a, b, c, m, k, n): a status.
pub fn op_matmul(a: i64, b: i64, c: i64, m: f64, k: f64, n: f64) -> Result<i32, String> {
    ops::stz_gpu_op_matmul(a, b, c, m, k, n)
}

/// stzenginegpuoppairdist(a, b, d, m, n, dim): a status.
pub fn op_pairdist(a: i64, b: i64, d: i64, m: f64, n: f64, dim: f64) -> Result<i32, String> {
    ops::stz_gpu_op_pairdist(a, b, d, m, n, dim)
}

/// stzenginegpuopaxpby(alpha, a, beta, b, out, n): a status.
pub fn op_axpby(alpha: f64, a: i64, beta: f64, b: i64, out: i64, n: f64) -> Result<i32, String> {
    ops::stz_gpu_op_axpby(alpha, a, beta, b, out, n)
}

/// stzenginegpuopmul(a, b, out, n): a status.
pub fn op_mul(a: i64, b: i64, out: i64, n: f64) -> Result<i32, String> {
    ops::stz_gpu_op_mul(a, b, out, n)
}

/// stzenginegpuopscaleinplace(v, alpha, n): a status.
pub fn op_scale_inplace(v: i64, alpha: f64, n: f64) -> Result<i32, String> {
    ops::stz_gpu_op_scale_inplace(v, alpha, n)
}

/// stzenginegpuopsoftmax(in, out, n): a status.
pub fn op_softmax(input: i64, out: i64, n: f64) -> Result<i32, String> {
    ops::stz_gpu_op_softmax(input, out, n)
}

/// stzenginegpuopsum(a, n): [status, value].
pub fn op_sum(a: i64, n: f64) -> Result<Vec<f64>, String> {
    let (st, v) = ops::stz_gpu_op_sum(a, n)?;
    Ok(vec![f64::from(st), v])
}

/// stzenginegpuopdot(a, b, n): [status, value].
pub fn op_dot(a: i64, b: i64, n: f64) -> Result<Vec<f64>, String> {
    let (st, v) = ops::stz_gpu_op_dot(a, b, n)?;
    Ok(vec![f64::from(st), v])
}

/// stzenginegpuoptopk(hDistances, n, k): [status, idx0, dist0, ...]; [BAD_ARG] for k of 0 or past 65,536, before
/// anything else.
pub fn op_top_k(d: i64, n: f64, k: usize) -> Result<Vec<f64>, String> {
    if k == 0 || k > 65536 {
        return Ok(vec![f64::from(gpu::BAD_ARG)]);
    }
    let (st, pairs) = ops::stz_gpu_op_topk(d, n, f64_of_usize(k))?;
    let mut out = vec![f64::from(st)];
    if st == gpu::OK {
        for (i, v) in pairs {
            out.push(i);
            out.push(v);
        }
    }
    Ok(out)
}

/// stzenginegpufoundrysplitk(m, k, n, splits, reps, rival): a status; the slots in foundrysplitkresult.
pub fn foundry_split_k(m: f64, k: f64, n: f64, splits: f64, reps: f64, rival: f64) -> Result<i32, String> {
    foundry::stz_gpu_foundry_matmul_splitk(m, k, n, splits, reps, rival)
}

/// stzenginegpufoundrysplitkresult(i): split-K's slot i; 0 outside 0 to 15.
pub fn foundry_split_k_result(i: i32) -> f64 {
    foundry::stz_gpu_foundry_splitk_result(i)
}

/// stzenginegpufoundryf16result(i): the f16 timing's slot i; 0 outside 0 to 23.
pub fn foundry_f16_result(i: i32) -> f64 {
    foundry::stz_gpu_foundry_f16_result(i)
}

/// stzenginegpubufferfilllcg(id, count, seed): a status.
pub fn buffer_fill_lcg(id: i64, count: f64, seed: f64) -> Result<i32, String> {
    foundry::stz_gpu_buffer_fill_lcg(id, count, seed)
}

/// stzenginegpufoundrypairdist(m, n, d, reps, mask): a status; the verdicts in foundryresult.
pub fn foundry_pairdist(m: f64, n: f64, d: f64, reps: f64, mask: f64) -> Result<i32, String> {
    foundry::stz_gpu_foundry_pairdist(m, n, d, reps, mask)
}

/// stzenginegpufoundrymatmul(m, k, n, reps, mask): a status; the verdicts in foundryresult.
pub fn foundry_matmul(m: f64, k: f64, n: f64, reps: f64, mask: f64) -> Result<i32, String> {
    foundry::stz_gpu_foundry_matmul(m, k, n, reps, mask)
}

/// stzenginegpummvariantname(v): the matmul variant's name; the empty text past the last.
pub fn mm_variant_name(v: f64) -> Result<Vec<u8>, String> {
    ops::stz_gpu_mm_variant_name(v)
}

/// stzenginegpufoundryresult(i): the enumeration's slot i; 0 outside 0 to 49.
pub fn foundry_result(i: i32) -> f64 {
    foundry::stz_gpu_foundry_result(i)
}

/// stzenginegpuvariantset(cOp, m, n, d, v): a status.
pub fn variant_set(name: &[u8], m: f64, n: f64, d: f64, v: f64) -> Result<i32, String> {
    ops::stz_gpu_variant_set(name, m, n, d, v)
}

/// stzenginegpuvariantget(cOp, m, n, d): the variant recorded for the shape class, 0 when none is.
pub fn variant_get(name: &[u8], m: f64, n: f64, d: f64) -> f64 {
    ops::stz_gpu_variant_get(name, m, n, d)
}

/// stzenginegpuvariantclear(): the table emptied; answers 1.
pub fn variant_clear() -> i32 {
    ops::stz_gpu_variant_clear();
    1
}

/// stzenginegpuvariantname(v): the pairdist variant's name; the empty text past the last.
pub fn variant_name(v: f64) -> Result<Vec<u8>, String> {
    ops::stz_gpu_variant_name(v)
}
