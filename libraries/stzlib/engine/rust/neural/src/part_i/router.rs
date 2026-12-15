//! The per-node GPU router: neural_gpu.zig at stzlib 9f08c4dec, function for function. ggml offers every MUL_MAT node to
//! `try_mul_mat` (through gpu_hook.rs, the symbol the patched traits.cpp calls) on EVERY worker thread; a product of
//! a resident weight's shape and at least the threshold's work (m * k * n, default 1.5e9, set by measurement) runs on
//! the shipped wgpu plane, and the node skips ggml's CPU kernel.
//!
//! The threading contract, the Zig's: eligibility is shape-deterministic (dimensions, types, threshold), so every thread
//! reaches the same verdict; thread 0 computes, the others wait only while the one-time device start settles (an
//! atomic state, as the Zig's) and return at once -- ggml's per-node barrier holds them until thread 0's result is in
//! place; if the device dies mid-node, thread 0 keeps the promise with a scalar f32 product, counted, and the state
//! latches to failed. The threshold is an atomic too (the Zig reads a plain f64 from every thread). The weight cache,
//! the two activation buffers and the counters are thread 0's alone in the Zig; here each is behind its own lock.
//!
//! Differences from the Zig:
//! * the runtime path is kept whole (the Zig keeps 511 bytes of it, cutting a longer path);
//! * the model generation the cache keys on is the text model's, as in the Zig, read inside the hook from part C's
//!   mirror of it (`part_c::model_generation_now`, an atomic: part C may hold its lock while ggml computes). A cache
//!   hit also asks that the weight's first and last 64 bytes are the ones it was uploaded from. The generation alone
//!   does not cover the models that are NOT part C's text model -- the vision, OCR, VLM and speech graphs, whose
//!   weights live in their own contexts: one freed and another read in at the same address with the same shape, while
//!   the text model stays in place, keeps the generation; the Zig would then multiply by the freed weights. The
//!   fingerprint refuses that hit (all but a weight whose first and last 64 bytes both coincide);
//! * a weight's size that does not fit the machine's sizes (the Zig's ReleaseSafe multiplication stops the host there)
//!   fails the node's GPU route, which the scalar product then keeps (counted as a fallback).

use stz_gpuops::ops;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_ggml::ffi as g;
use stz_gpucore::gpu;
use stz_gpucore::num::{f64_of_i64, f64_of_usize};

// ---------------------------------------------------------------- state

pub const ST_UNKNOWN: u8 = 0;
pub const ST_OK: u8 = 1;
pub const ST_FAILED: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(ST_UNKNOWN);
/// one start at a time (the Zig's start is unlocked; two callers here could otherwise open the device twice)
static STARTING: Mutex<()> = Mutex::new(());
static RUNTIME_PATH: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// the work admission line, f64 bits; 1.5e9 by measurement (neural_gpu.zig's g_threshold)
static THRESHOLD: AtomicU64 = AtomicU64::new(0x41D6_5A0B_C000_0000);

/// how often the hook claimed a node, and how often it kept a promise with the scalar product
static COUNTS: Mutex<[f64; 2]> = Mutex::new([0.0; 2]);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------- weight cache

const WEIGHT_SLOTS: usize = 160;

#[derive(Clone, Copy, Default)]
struct WeightSlot {
    ptr: usize,
    id: i64,
    k: usize,
    n: usize,
    /// FNV-1a of the weight's first and last 64 bytes (see the module note)
    print: u64,
}

struct Cache {
    weights: [WeightSlot; WEIGHT_SLOTS],
    fifo: usize,
    model_gen: usize,
    act_id: i64,
    act_cap: usize,
    res_id: i64,
    res_cap: usize,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    weights: [WeightSlot { ptr: 0, id: 0, k: 0, n: 0, print: 0 }; WEIGHT_SLOTS],
    fifo: 0,
    model_gen: usize::MAX,
    act_id: 0,
    act_cap: 0,
    res_id: 0,
    res_cap: 0,
});

fn drop_all_residency(c: &mut Cache) {
    for w in c.weights.iter_mut() {
        if w.ptr != 0 {
            let _ = gpu::stz_gpu_buffer_free(w.id);
            *w = WeightSlot::default();
        }
    }
    c.fifo = 0;
    if c.act_id != 0 {
        let _ = gpu::stz_gpu_buffer_free(c.act_id);
        c.act_id = 0;
        c.act_cap = 0;
    }
    if c.res_id != 0 {
        let _ = gpu::stz_gpu_buffer_free(c.res_id);
        c.res_id = 0;
        c.res_cap = 0;
    }
}

// ---------------------------------------------------------------- the knobs

/// stzengineneuralgpuruntimepath: the wgpu-native library the device opens with; an empty text changes nothing.
pub fn set_runtime_path(path: &[u8]) {
    if !path.is_empty() {
        *lock(&RUNTIME_PATH) = path.to_vec();
    }
}

/// stzengineneuralgpusetthreshold: the work line, taken when it is 1 or more.
pub fn set_threshold(work: f64) {
    if work >= 1.0 {
        THRESHOLD.store(work.to_bits(), Ordering::Release);
    }
}

pub fn threshold() -> f64 {
    f64::from_bits(THRESHOLD.load(Ordering::Acquire))
}

/// 0 untried, 1 live, 2 failed or absent.
pub fn state() -> i32 {
    i32::from(STATE.load(Ordering::Acquire))
}

/// which: 0 claimed nodes, 1 scalar fallbacks, 2.. the GPU layer's counter (which - 2).
pub fn counter(which: i32) -> Result<f64, String> {
    match which {
        0 => Ok(lock(&COUNTS)[0]),
        1 => Ok(lock(&COUNTS)[1]),
        _ => {
            let w = which
                .checked_sub(2)
                .ok_or_else(|| format!("the counter {which} minus 2 passes an i32 (the Zig's ReleaseSafe stops the host)"))?;
            Ok(gpu::stz_gpu_counter(w))
        }
    }
}

pub fn counters_reset() {
    *lock(&COUNTS) = [0.0; 2];
    gpu::stz_gpu_counters_reset();
}

// ---------------------------------------------------------------- the device

/// Shared with the resident backbone and the vision tower: every GPU path of the library comes up through this one
/// start, which owns the runtime path.
pub fn ensure_device_pub() -> bool {
    ensure_device() == ST_OK
}

fn ensure_device() -> u8 {
    let cur = STATE.load(Ordering::Acquire);
    if cur != ST_UNKNOWN {
        return cur;
    }
    let _g = lock(&STARTING);
    let cur = STATE.load(Ordering::Acquire);
    if cur != ST_UNKNOWN {
        return cur;
    }
    let path = lock(&RUNTIME_PATH).clone();
    let mut st = ST_FAILED;
    if !path.is_empty() && gpu::stz_gpu_init(&path) == 1 {
        st = ST_OK;
    }
    STATE.store(st, Ordering::Release);
    st
}

// ---------------------------------------------------------------- the tensors

/// A ggml tensor's fields, read once.
pub(crate) struct T {
    pub(crate) ty: g::ggml_type,
    pub(crate) ne: [i64; 4],
    pub(crate) nb1: usize,
    pub(crate) data: *mut c_void,
}

/// # Safety
/// `t` is a live ggml tensor.
pub(crate) unsafe fn read(t: *const g::GgmlTensor) -> T {
    // SAFETY: a live tensor, as this function's contract says.
    let r = unsafe { &*t };
    T { ty: r.type_, ne: r.ne, nb1: r.nb[1], data: r.data }
}

pub(crate) fn dim(v: i64) -> usize {
    // a ggml tensor's dimensions are never below 0
    usize::try_from(v).unwrap_or(0)
}

/// The tensor's rows as f32, k values a row, n rows (F32 copied, the others through ggml's own to_float).
///
/// # Safety
/// `w` describes a live tensor of n rows of k values.
pub(crate) unsafe fn dequant_rows(w: &T, out: &mut [f32], k: usize, n: usize) -> bool {
    let Some(total) = k.checked_mul(n) else { return false };
    if out.len() < total {
        return false;
    }
    if w.ty == g::GGML_TYPE_F32 {
        let Some(bytes) = total.checked_mul(4) else { return false };
        // SAFETY: an F32 tensor of k * n values at `data`; `out` holds at least that many f32s
        unsafe { std::ptr::copy_nonoverlapping(w.data.cast::<u8>(), out.as_mut_ptr().cast::<u8>(), bytes) };
        return true;
    }
    // SAFETY: ggml's table of type traits, a static of the library.
    let traits = unsafe { g::ggml_get_type_traits(w.ty) };
    if traits.is_null() {
        return false;
    }
    // SAFETY: as above.
    let Some(to_float) = (unsafe { (*traits).to_float }) else { return false };
    let Ok(kk) = i64::try_from(k) else { return false };
    let base = w.data.cast::<u8>();
    for row in 0..n {
        let Some(off) = row.checked_mul(w.nb1) else { return false };
        // SAFETY: row `row` of the tensor begins nb[1] bytes after the last, and out has k floats from row * k.
        unsafe { to_float(base.add(off).cast::<c_void>(), out.as_mut_ptr().add(row * k), kk) };
    }
    true
}

/// FNV-1a of a weight's first and last 64 bytes (the first row's head, the last row's tail).
///
/// # Safety
/// `w` describes a live, contiguous tensor of n rows of nb1 bytes.
unsafe fn print_of(w: &T, n: usize) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let total = w.nb1.saturating_mul(n);
    let take = total.min(64);
    let base = w.data.cast::<u8>();
    for i in (0..take).chain(total - take..total) {
        // SAFETY: an offset below the tensor's byte length.
        let b = unsafe { *base.add(i) };
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub(crate) fn try_floats(n: usize) -> Option<Vec<f32>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0.0);
    Some(v)
}

pub(crate) fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// The resident, TRANSPOSED (k x n) f32 copy of a weight; uploads on first sight, then served from VRAM. 0 on any
/// failure.
///
/// # Safety
/// `w` describes a live, contiguous 2-D weight.
unsafe fn resident_weight(c: &mut Cache, w: &T) -> i64 {
    let model_gen = crate::part_c::model_generation_now();
    if c.model_gen != model_gen {
        drop_all_residency(c);
        c.model_gen = model_gen;
    }
    let key = w.data.addr();
    let k = dim(w.ne[0]);
    let n = dim(w.ne[1]);
    // SAFETY: as this function's contract says.
    let print = unsafe { print_of(w, n) };
    for slot in c.weights.iter() {
        if slot.ptr == key && slot.k == k && slot.n == n && slot.print == print {
            return slot.id;
        }
    }
    let Some(total) = k.checked_mul(n) else { return 0 };
    let Some(mut rows) = try_floats(total) else { return 0 };
    // SAFETY: as this function's contract says.
    if !unsafe { dequant_rows(w, &mut rows, k, n) } {
        return 0;
    }
    let Some(mut t) = try_floats(total) else { return 0 };
    for row in 0..n {
        for col in 0..k {
            t[col * n + row] = rows[row * k + col];
        }
    }
    let Some(bytes) = total.checked_mul(4) else { return 0 };
    let id = gpu::stz_gpu_buffer_new(f64_of_usize(bytes)).unwrap_or(0);
    if id == 0 {
        return 0;
    }
    if gpu::stz_gpu_buffer_write(id, &f32_bytes(&t)) != gpu::OK {
        let _ = gpu::stz_gpu_buffer_free(id);
        return 0;
    }
    let at = c.fifo % WEIGHT_SLOTS;
    let slot = &mut c.weights[at];
    if slot.ptr != 0 {
        let _ = gpu::stz_gpu_buffer_free(slot.id);
    }
    *slot = WeightSlot { ptr: key, id, k, n, print };
    c.fifo = c.fifo.wrapping_add(1);
    id
}

fn ensure_scratch(id: &mut i64, cap: &mut usize, need: usize) -> bool {
    if *id != 0 && *cap >= need {
        return true;
    }
    if *id != 0 {
        let _ = gpu::stz_gpu_buffer_free(*id);
    }
    *id = gpu::stz_gpu_buffer_new(f64_of_usize(need)).unwrap_or(0);
    *cap = if *id != 0 { need } else { 0 };
    *id != 0
}

// ---------------------------------------------------------------- the fallback

/// The promise-keeper: the other threads already skipped this node and the GPU just failed -- compute it here, scalar
/// f32 in the Zig's order, from a fresh dequant. Slow once, never wrong.
///
/// # Safety
/// `op` is a live MUL_MAT node whose sources shape_eligible accepted.
unsafe fn scalar_matmul(op: *mut g::GgmlTensor) {
    // SAFETY: a live node and its two sources.
    let (w, x, out) = unsafe { (read((*op).src[0]), read((*op).src[1]), read(op)) };
    let k = dim(w.ne[0]);
    let n = dim(w.ne[1]);
    let m = dim(x.ne[1]);
    let (Some(kn), Some(mk), Some(mn)) = (k.checked_mul(n), m.checked_mul(k), m.checked_mul(n)) else { return };
    let Some(mut rows) = try_floats(kn) else { return };
    // SAFETY: the weight of an eligible node.
    if !unsafe { dequant_rows(&w, &mut rows, k, n) } {
        return;
    }
    let (Some(mut xd), Some(mut rd)) = (try_floats(mk), try_floats(mn)) else { return };
    // SAFETY: an F32 activation of m * k values.
    unsafe { std::ptr::copy_nonoverlapping(x.data.cast::<u8>(), xd.as_mut_ptr().cast::<u8>(), mk * 4) };
    for i in 0..m {
        for j in 0..n {
            let mut acc: f32 = 0.0;
            for t in 0..k {
                acc += xd[i * k + t] * rows[j * k + t];
            }
            rd[i * n + j] = acc;
        }
    }
    // SAFETY: the node's F32 result of m * n values.
    unsafe { std::ptr::copy_nonoverlapping(rd.as_ptr().cast::<u8>(), out.data.cast::<u8>(), mn * 4) };
}

// ---------------------------------------------------------------- eligibility and the hook

/// # Safety
/// `op` is a live ggml tensor.
unsafe fn shape_eligible(op: *mut g::GgmlTensor) -> bool {
    if STATE.load(Ordering::Acquire) == ST_FAILED {
        return false;
    }
    // SAFETY: a live node.
    let (w, x) = unsafe { ((*op).src[0], (*op).src[1]) };
    if w.is_null() || x.is_null() {
        return false;
    }
    // The first operand must BE a weight: a leaf this graph does not compute (IM6: an im2col computed afresh each run
    // sits at the same address, where an address-keyed cache would hand back the last picture's columns).
    let mut base = w;
    // SAFETY: view_src is a live tensor or null.
    while !unsafe { (*base).view_src }.is_null() {
        base = unsafe { (*base).view_src };
    }
    // SAFETY: a live tensor.
    if unsafe { (*base).op } != g::GGML_OP_NONE {
        return false;
    }
    // SAFETY: three live tensors.
    let (tw, tx, to) = unsafe { (read(w), read(x), read(op)) };
    if tw.ne[2] != 1 || tw.ne[3] != 1 || tx.ne[2] != 1 || tx.ne[3] != 1 {
        return false;
    }
    if to.ty != g::GGML_TYPE_F32 || tx.ty != g::GGML_TYPE_F32 {
        return false;
    }
    if tw.ty != g::GGML_TYPE_F32 && tw.ty != g::GGML_TYPE_F16 && tw.ty != g::GGML_TYPE_Q8_0 {
        return false;
    }
    // SAFETY: live tensors.
    if !unsafe { g::ggml_is_contiguous(x) && g::ggml_is_contiguous(op) && g::ggml_is_contiguous(w) } {
        return false;
    }
    let k = f64_of_i64(tw.ne[0]);
    let n = f64_of_i64(tw.ne[1]);
    let m = f64_of_i64(tx.ne[1]);
    if tx.ne[0] != tw.ne[0] {
        return false;
    }
    m * k * n >= threshold()
}

/// The hook's body (gpu_hook.rs's `stz_neural_gpu_try_mul_mat`): 1 when this node is (being) computed here, 0 when
/// ggml's CPU kernel keeps it.
pub fn try_mul_mat(ith: c_int, op: *mut g::GgmlTensor) -> c_int {
    if op.is_null() {
        return 0;
    }
    // SAFETY: ggml hands the hook a live MUL_MAT node.
    if !unsafe { shape_eligible(op) } {
        return 0;
    }
    if ith != 0 {
        // the same shape verdict as thread 0; wait only for the one-time start
        while STATE.load(Ordering::Acquire) == ST_UNKNOWN {
            std::hint::spin_loop();
        }
        return if STATE.load(Ordering::Acquire) == ST_OK { 1 } else { 0 };
    }
    if ensure_device() != ST_OK {
        return 0;
    }
    // SAFETY: an eligible node and its sources.
    let (w, x, out) = unsafe { (read((*op).src[0]), read((*op).src[1]), read(op)) };
    let k = dim(w.ne[0]);
    let n = dim(w.ne[1]);
    let m = dim(x.ne[1]);
    let ok = {
        let mut c = lock(&CACHE);
        // SAFETY: an eligible node's weight: live, contiguous, 2-D.
        let wid = unsafe { resident_weight(&mut c, &w) };
        let mut ok = wid != 0;
        let (mk4, mn4) = (m.checked_mul(k).and_then(|v| v.checked_mul(4)), m.checked_mul(n).and_then(|v| v.checked_mul(4)));
        let (Some(mk4), Some(mn4)) = (mk4, mn4) else { return keep_promise(op) };
        let cache = &mut *c;
        if ok {
            ok = ensure_scratch(&mut cache.act_id, &mut cache.act_cap, mk4);
        }
        if ok {
            ok = ensure_scratch(&mut cache.res_id, &mut cache.res_cap, mn4);
        }
        if ok {
            // SAFETY: the node's F32 activation of m * k values.
            let xb = unsafe { std::slice::from_raw_parts(x.data.cast::<u8>(), mk4) };
            ok = gpu::stz_gpu_buffer_write(cache.act_id, xb) == gpu::OK;
        }
        if ok {
            ok = ops::stz_gpu_op_matmul(cache.act_id, wid, cache.res_id, f64_of_usize(m), f64_of_usize(k), f64_of_usize(n))
                == Ok(gpu::OK);
        }
        if ok {
            let (st, bytes) = gpu::stz_gpu_buffer_read(cache.res_id, mn4);
            ok = st == gpu::OK && bytes.len() == mn4;
            if ok {
                // SAFETY: the node's F32 result of m * n values.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.data.cast::<u8>(), mn4) };
            }
        }
        ok
    };
    if !ok {
        return keep_promise(op);
    }
    lock(&COUNTS)[0] += 1.0;
    TOUCHED.fetch_add(1, Ordering::AcqRel);
    1
}

/// RADAR-INFERENCECHANNEL-01 (c): products this hook computed, on the device or by its scalar fallback -- never reset,
/// so the decoder can tell whether a forward's rows were computed here (another arithmetic than ggml's CPU kernels).
static TOUCHED: AtomicU64 = AtomicU64::new(0);

/// touchedTotal: the products this hook has computed since the process began.
pub fn touched_total() -> u64 {
    TOUCHED.load(Ordering::Acquire)
}

/// typeClaimable: whether the hook takes products of a weight of this ggml type at all (shape_eligible's types).
pub fn type_claimable(ty: g::ggml_type) -> bool {
    ty == g::GGML_TYPE_F32 || ty == g::GGML_TYPE_F16 || ty == g::GGML_TYPE_Q8_0
}

/// couldClaim: whether the hook could claim a product of `work` multiply-adds now: a runtime is named, the device has
/// not failed, and the threshold is within reach.
pub fn could_claim(work: f64) -> bool {
    if lock(&RUNTIME_PATH).is_empty() {
        return false;
    }
    if STATE.load(Ordering::Acquire) == ST_FAILED {
        return false;
    }
    work >= threshold()
}

/// The GPU failed mid-node after the other threads answered "claimed": the scalar product keeps the promise, and no
/// later node is volunteered.
fn keep_promise(op: *mut g::GgmlTensor) -> c_int {
    STATE.store(ST_FAILED, Ordering::Release);
    // SAFETY: an eligible node.
    unsafe { scalar_matmul(op) };
    lock(&COUNTS)[1] += 1.0;
    TOUCHED.fetch_add(1, Ordering::AcqRel);
    1
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_threshold_default_is_the_zigs_and_takes_one_or_more() {
        let _t = crate::part_i::tests::turn();
        assert_eq!(f64::from_bits(0x41D6_5A0B_C000_0000), 1_500_000_000.0);
        let keep = threshold();
        set_threshold(0.5);
        set_threshold(f64::NAN);
        assert_eq!(threshold(), keep);
        set_threshold(1.0);
        assert_eq!(threshold(), 1.0);
        set_threshold(1_500_000_000.0);
        assert_eq!(threshold(), 1_500_000_000.0);
    }

    #[test]
    fn counters_read_and_refuse_past_an_i32() {
        let _t = crate::part_i::tests::turn();
        assert_eq!(counter(0), Ok(lock(&COUNTS)[0]));
        assert!(counter(i32::MIN).is_err());
        assert!(counter(i32::MIN + 1).is_err());
        assert!(counter(i32::MIN + 2).is_ok());
    }
}
