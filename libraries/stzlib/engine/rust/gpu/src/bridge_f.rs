//! Part F of GPU-SPLIT-01: what the six compute primitives share -- the ops family's dispatch, its params blob, the
//! size checks -- and the bridge functions of ring_bridge_gpu.zig at stzlib 9f08c4dec that answer a LIST (op_compact,
//! op_compact_where, op_seg_reduce, spmv_plan: the status, then the numbers the Zig writes through its pointers).
//!
//! The six modules are gpu_scan, gpu_compact, gpu_sort, gpu_segscan, gpu_fft and gpu_spmv, each the Zig file of its
//! name, function for function. Each keeps the WGSL of its Zig byte for byte, and its scratch (the buffers kept
//! between calls) in a static Mutex, forgotten by its device-close hook as the Zig's file-level vars are: the hook
//! runs only from the layer's init, shutdown and adapter switch, which no op of this part calls, so no op holds its
//! lock when the hook takes it.
//!
//! Numbers: an argument the Zig cuts with @intFromFloat is cut here toward zero by stz_gpucore's num, and REFUSED
//! where @intFromFloat stops the host (NaN, an infinity, past the type), at the same point of the function as the
//! Zig's (before the device is asked when the Zig cuts first, after when it asks first).

use crate::gpu;
use stz_gpucore::num::f64_of_usize;

/// The ops family's workgroup size.
pub(crate) const WG: usize = 256;

/// (a + b - 1) / b, for the counts of this part (far below usize::MAX, where the Zig's sum would overflow).
pub(crate) fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

/// The kernel of this WGSL; 0 when it does not compile (or there is no device).
pub(crate) fn compile(text: &str) -> i64 {
    gpu::stz_gpu_kernel_compile(text.as_bytes())
}

/// A buffer of `nbytes`; 0 when none could be made (no device, too large, or a size past what the layer takes).
pub(crate) fn new_buffer(nbytes: usize) -> i64 {
    gpu::stz_gpu_buffer_new(f64_of_usize(nbytes)).unwrap_or(0)
}

pub(crate) fn free_buffer(id: i64) {
    if id != 0 {
        let _ = gpu::stz_gpu_buffer_free(id);
    }
}

/// The 16 bytes of one of the Zig's `extern struct`s of four 32-bit fields, little-endian.
pub(crate) fn params(w: [u32; 4]) -> [u8; 16] {
    let mut b = [0u8; 16];
    for (o, x) in b.chunks_exact_mut(4).zip(w) {
        o.copy_from_slice(&x.to_le_bytes());
    }
    b
}

/// A count of this part as the u32 field of a params blob (each is checked below 2^32 before it gets here).
pub(crate) fn u32_of(n: usize) -> u32 {
    u32::try_from(n).expect("a count checked below 2^32")
}

/// The ops family's dispatch: the params at @binding(1), the buffers from @binding(2), `wx` workgroups along x.
/// The layer refuses only a workgroup count it cannot hold, which no count of this part is: answered BAD_ARG.
pub(crate) fn dispatch_p(kernel: i64, p: &[u8; 16], bufs: &[i64], wx: usize) -> i32 {
    gpu::stz_gpu_dispatch_params(kernel, p, bufs, f64_of_usize(wx), 1.0).unwrap_or(gpu::BAD_ARG)
}

/// STALE for an id that is not live, BAD_ARG for a buffer smaller than `nbytes` (or a size past usize, which no
/// buffer reaches), else OK.
pub(crate) fn check_bytes(id: i64, nbytes: Option<usize>) -> i32 {
    let sz = gpu::stz_gpu_buffer_size(id);
    if sz < 0.0 {
        return gpu::STALE;
    }
    match nbytes {
        Some(nb) if f64_of_usize(nb) <= sz => gpu::OK,
        _ => gpu::BAD_ARG,
    }
}

/// check_bytes for n f32s.
pub(crate) fn check_buf(id: i64, n: usize) -> i32 {
    check_bytes(id, n.checked_mul(4))
}

/// The ops' refusal for want of a device, counted where it is refused: FALLBACK when there is no device.
pub(crate) fn no_device() -> bool {
    if gpu::stz_gpu_is_available() == 0 {
        gpu::count_fallback();
        return true;
    }
    false
}

/// Buffers made for one call, freed when it ends (the Zig's `defer`): after the batch has been submitted, which holds
/// its own references device-side.
#[derive(Default)]
pub(crate) struct Owned(pub(crate) Vec<i64>);

impl Drop for Owned {
    fn drop(&mut self) {
        for &id in &self.0 {
            free_buffer(id);
        }
    }
}

// ---- the list answers ------------------------------------------------------------------------------------------------

fn status_and(st: i32, rest: &[f64]) -> Vec<f64> {
    let mut v = vec![f64::from(st)];
    v.extend_from_slice(rest);
    v
}

/// stzenginegpuopcompact(in, mask, out, n): [status, kept count].
pub fn op_compact(input: i64, mask: i64, out: i64, nf: f64) -> Result<Vec<f64>, String> {
    let (st, cnt) = crate::gpu_compact::stz_gpu_op_compact(input, mask, out, nf)?;
    Ok(status_and(st, &[cnt]))
}

/// stzenginegpuopcompactwhere(in, out, n, cmp, threshold): [status, kept count].
pub fn op_compact_where(input: i64, out: i64, nf: f64, cmpf: f64, thr: f64) -> Result<Vec<f64>, String> {
    let (st, cnt) = crate::gpu_compact::stz_gpu_op_compact_where(input, out, nf, cmpf, thr)?;
    Ok(status_and(st, &[cnt]))
}

/// stzenginegpuopsegreduce(in, flags, out, n, op): [status, segment count].
pub fn op_seg_reduce(input: i64, flags: i64, out: i64, nf: f64, opf: f64) -> Result<Vec<f64>, String> {
    let (st, cnt) = crate::gpu_segscan::stz_gpu_op_segreduce(input, flags, out, nf, opf)?;
    Ok(status_and(st, &[cnt]))
}

/// stzenginegpuspmvplan(rowptr, list, nrows, nnz): [status, long rows, lanes for the others].
pub fn spmv_plan(rp: i64, list: i64, nrowsf: f64, nnzf: f64) -> Result<Vec<f64>, String> {
    let (st, nlong, lanes) = crate::gpu_spmv::stz_gpu_spmv_plan(rp, list, nrowsf, nnzf)?;
    Ok(status_and(st, &[nlong, lanes]))
}
