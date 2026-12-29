//! The three names of the bridge that reach ggml, ported from engine/src/neural_matmul.zig and ring_bridge_matrix.zig
//! (stzlib 9f08c4dec) over the shared crate stz_ggml: StzEngineMatrixMulGgml (C = A * B through ggml's threaded SIMD
//! kernel, in f32), MulGgmlStats and MulGgmlStatsReset (the counters of the product's cache).
//!
//! ggml computes in f32 and a matrix holds f64: each operand is narrowed to f32 (nearest, as Zig's @floatCast), the
//! product widened back. The operands' converted tensors stay RESIDENT across calls, so repeated products against the
//! same matrices convert once: a cache of 8 slots, least recently used first out, keyed by the matrix (src/matrix.rs
//! gives each one a key for life) and its role -- A as rows, or B transposed into columns. Every mutation of a matrix
//! and its Free drop its entries (`note_mutation`, which matrix.rs calls where ring_bridge_matrix.zig calls
//! noteMutation), and the cache counts hits, misses, evictions and invalidations.
//!
//! One difference, by rule: the Zig drops the result matrix's entries before the product is written, and not after.
//! When the result is also an operand (MulGgml(h, h, h)), the operand is cached during the call and the write then
//! changes the matrix under it, so a later product reads the matrix as it was (a stale tensor, a wrong answer). Here
//! the result's entries are dropped again after the write; the counters differ from the Zig's only in that case.
//!
//! The cache is the Zig's file-level `var`s: a static Mutex. It holds ggml contexts by address; each is freed when its
//! slot is dropped.

use crate::matrix::Matrix;
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, PoisonError};
use stz_ggml::ffi as g;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

const ROLE_A: u8 = 0;
const ROLE_B: u8 = 1;
const CACHE_SLOTS: usize = 8;

/// One resident tensor: the matrix and role it converts, and the ggml context holding it (both by address).
#[derive(Clone, Copy)]
struct Entry {
    key: u64,
    role: u8,
    rows: usize,
    cols: usize,
    ctx: usize,
    tensor: usize,
    last_use: u64,
}

struct Cache {
    slots: [Option<Entry>; CACHE_SLOTS],
    tick: u64,
    hits: f64,
    misses: f64,
    evictions: f64,
    invalidations: f64,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    slots: [None; CACHE_SLOTS],
    tick: 0,
    hits: 0.0,
    misses: 0.0,
    evictions: 0.0,
    invalidations: 0.0,
});

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ctx_ptr(addr: usize) -> *mut g::GgmlContext {
    std::ptr::with_exposed_provenance_mut(addr)
}

fn tensor_ptr(addr: usize) -> *mut g::GgmlTensor {
    std::ptr::with_exposed_provenance_mut(addr)
}

/// f64 to f32, nearest, as Zig's @floatCast (no narrowing conversion of floats exists but this one).
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// usize to i64 for a tensor's extent (a matrix's dimension, which came from an i32).
fn extent(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn drop_slot(c: &mut Cache, i: usize) {
    if let Some(e) = c.slots[i].take() {
        // SAFETY: e.ctx is a context ggml_init made for this slot, freed once, here.
        unsafe { g::ggml_free(ctx_ptr(e.ctx)) };
    }
}

fn invalidate(c: &mut Cache, key: u64) {
    for i in 0..CACHE_SLOTS {
        if c.slots[i].is_some_and(|e| e.key == key) {
            drop_slot(c, i);
            c.invalidations += 1.0;
        }
    }
}

/// A matrix is about to change, or to be freed: its resident tensors are no longer its data.
pub fn note_mutation(m: Option<&Matrix>) {
    if let Some(mat) = m {
        invalidate(&mut cache(), mat.key());
    }
}

/// The resident tensor of a matrix in a role, converted (and for ROLE_B transposed) only on a miss; None when ggml
/// cannot make its context or tensor (the miss and any eviction counted, as the Zig counts them).
fn resident_tensor(c: &mut Cache, m: &Matrix, role: u8) -> Option<*mut g::GgmlTensor> {
    c.tick += 1;
    let tick = c.tick;
    for e in c.slots.iter_mut().flatten() {
        if e.key == m.key() && e.role == role && e.rows == m.rows() && e.cols == m.cols() {
            e.last_use = tick;
            c.hits += 1.0;
            return Some(tensor_ptr(e.tensor));
        }
    }
    c.misses += 1.0;
    let mut slot: usize = 0;
    let mut best: u64 = u64::MAX;
    for i in 0..CACHE_SLOTS {
        match c.slots[i] {
            None => {
                slot = i;
                break;
            }
            Some(e) if e.last_use < best => {
                best = e.last_use;
                slot = i;
            }
            Some(_) => {}
        }
    }
    if c.slots[slot].is_some() {
        drop_slot(c, slot);
        c.evictions += 1.0;
    }
    let (rows, cols) = (m.rows(), m.cols());
    let nelem = rows * cols;
    let mem_size = nelem.checked_mul(4)?.checked_add(256 * 1024)?;
    // SAFETY: ggml_init with ggml.h's parameters (ggml allocates the buffer); a null answer is handled.
    let ctx = unsafe { g::ggml_init(g::GgmlInitParams { mem_size, mem_buffer: std::ptr::null_mut(), no_alloc: false }) };
    if ctx.is_null() {
        return None;
    }
    let data = m.snapshot();
    let (ne0, ne1) = if role == ROLE_B { (rows, cols) } else { (cols, rows) };
    // SAFETY: ctx is the live context just made; the tensor is ne0 x ne1 f32, allocated in it.
    let t = unsafe { g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, extent(ne0), extent(ne1)) };
    if t.is_null() {
        // SAFETY: ctx is the context made above, freed once.
        unsafe { g::ggml_free(ctx) };
        return None;
    }
    // SAFETY: t is a contiguous F32 tensor of ne0 * ne1 = nelem elements whose data ggml allocated in ctx (no_alloc
    // false); nothing else refers to it yet.
    let td = unsafe { std::slice::from_raw_parts_mut((*t).data.cast::<f32>(), nelem) };
    if role == ROLE_B {
        // tX: (k, n), row j holding COLUMN j of B -- k = B.rows
        let (k, n) = (rows, cols);
        for j in 0..n {
            for ti in 0..k {
                td[j * k + ti] = narrow(data[ti * n + j]);
            }
        }
    } else {
        // tY: (k, m) = A's rows verbatim -- k = A.cols
        for (d, &v) in td.iter_mut().zip(data.iter()) {
            *d = narrow(v);
        }
    }
    c.slots[slot] = Some(Entry {
        key: m.key(),
        role,
        rows,
        cols,
        ctx: ctx.expose_provenance(),
        tensor: t.expose_provenance(),
        last_use: tick,
    });
    Some(t)
}

/// C = A(m x k) * B(k x n) by ggml into `res`; 1, or 0 for a missing matrix, shapes that do not fit, or ggml failing
/// (the caller falls back, as the Zig's says).
fn matmul_into(c: &mut Cache, a: Option<&Matrix>, b: Option<&Matrix>, res: Option<&Matrix>) -> i32 {
    let (Some(ma), Some(mb), Some(mr)) = (a, b, res) else {
        return 0;
    };
    if ma.cols() != mb.rows() {
        return 0;
    }
    if mr.rows() != ma.rows() || mr.cols() != mb.cols() {
        return 0;
    }
    let (m, n) = (ma.rows(), mb.cols());
    let Some(tx) = resident_tensor(c, mb, ROLE_B) else { return 0 };
    let Some(ty) = resident_tensor(c, ma, ROLE_A) else { return 0 };
    let Some(mem_size) = (m * n).checked_mul(4).and_then(|x| x.checked_add(3 * 1024 * 1024)) else { return 0 };
    // SAFETY: as in resident_tensor; the context is freed at the end of this function on every path.
    let ctx = unsafe { g::ggml_init(g::GgmlInitParams { mem_size, mem_buffer: std::ptr::null_mut(), no_alloc: false }) };
    if ctx.is_null() {
        return 0;
    }
    let answer = compute(ctx, tx, ty, m * n, mr);
    // SAFETY: ctx is the context made above, freed once.
    unsafe { g::ggml_free(ctx) };
    answer
}

/// The product's graph in `ctx`, computed, and its m * n values written into `res`.
fn compute(ctx: *mut g::GgmlContext, tx: *mut g::GgmlTensor, ty: *mut g::GgmlTensor, mn: usize, res: &Matrix) -> i32 {
    // SAFETY: ctx is live; tx and ty are resident tensors of live contexts whose shared extent ne0 is k (checked by
    // the caller); the graph and the result live in ctx.
    let (graph, r) = unsafe {
        let r = g::ggml_mul_mat(ctx, tx, ty);
        if r.is_null() {
            return 0;
        }
        let graph = g::ggml_new_graph(ctx);
        if graph.is_null() {
            return 0;
        }
        g::ggml_build_forward_expand(graph, r);
        (graph, r)
    };
    // SAFETY: the graph built above; four threads and no thread pool, as the Zig asks.
    let mut plan = unsafe { g::ggml_graph_plan(graph, 4, std::ptr::null_mut()) };
    let mut work: Vec<u8> = Vec::new();
    if plan.work_size > 0 {
        if work.try_reserve_exact(plan.work_size).is_err() {
            return 0;
        }
        work.resize(plan.work_size, 0);
        plan.work_data = work.as_mut_ptr();
    }
    // SAFETY: the plan's work buffer, when it asks for one, is `work`, alive until the call returns.
    if unsafe { g::ggml_graph_compute(graph, &raw mut plan) } != g::GGML_STATUS_SUCCESS {
        return 0;
    }
    // SAFETY: r is the m x n F32 result, contiguous, computed in ctx.
    let rd = unsafe { std::slice::from_raw_parts((*r).data.cast::<f32>().cast_const(), mn) };
    let mut d = res.lock();
    for (o, &v) in d.iter_mut().zip(rd.iter()) {
        *o = f64::from(v);
    }
    1
}

/// StzEngineMatrixMulGgml(A, B, Result): Result = A * B through ggml; 1, or 0 (Result unchanged).
pub fn mul_ggml(a: Option<&Matrix>, b: Option<&Matrix>, res: Option<&Matrix>) -> i32 {
    let mut c = cache();
    // the result write mutates its matrix: its entries go first, as the Zig bridge drops them
    if let Some(mr) = res {
        invalidate(&mut c, mr.key());
    }
    let answer = matmul_into(&mut c, a, b, res);
    // and after the write too, in case the result was also an operand (see the file's head)
    if answer == 1 {
        if let Some(mr) = res {
            invalidate(&mut c, mr.key());
        }
    }
    answer
}

/// StzEngineMatrixMulGgmlStatsReset: the four counters back to 0; 1.
pub fn stats_reset() -> i32 {
    let mut c = cache();
    c.hits = 0.0;
    c.misses = 0.0;
    c.evictions = 0.0;
    c.invalidations = 0.0;
    1
}

/// stzenginematrixmulggmlstats(): [hits, misses, evictions, invalidations].
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mul_ggml_stats(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut vals = [0.0f64; 4];
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginematrixmulggmlstats", args, argc, out, |a| {
            a.expect(0)?;
            let c = cache();
            vals = [c.hits, c.misses, c.evictions, c.invalidations];
            Ok(Answer::Nil)
        })
    };
    if rc != 0 {
        return rc;
    }
    let Some(h) = host() else { return rc };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return rc;
    }
    for v in vals {
        // SAFETY: list_push_num is Haro's, given the list made above.
        unsafe { (h.list_push_num)(list, v) };
    }
    let Ok(bits) = u64::try_from(list.cast::<c_void>().expose_provenance()) else { return rc };
    // SAFETY: `out` is this call's answer slot.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
    rc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix as mx;

    fn stats() -> String {
        let c = cache();
        format!("{},{},{},{}", c.hits, c.misses, c.evictions, c.invalidations)
    }

    fn mk(rows: usize, cols: usize, v: &[f64]) -> Matrix {
        Matrix::from_vec(rows, cols, v.to_vec())
    }

    /// One test, since the cache is one static: the product, the counters through a change and two frees, the result
    /// as an operand (read as it is after the write), and the f32 round trip.
    #[test]
    fn the_product_and_its_cache() {
        assert_eq!(stats_reset(), 1);
        assert_eq!(stats(), "0,0,0,0");
        let a = mk(2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let b = mk(3, 2, &[7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
        let r = mk(2, 2, &[0.0; 4]);
        assert_eq!(mul_ggml(Some(&a), Some(&b), Some(&r)), 1);
        assert_eq!(r.snapshot(), vec![58.0, 64.0, 139.0, 154.0]);
        assert_eq!(stats(), "0,2,0,0");
        assert_eq!(mul_ggml(Some(&a), Some(&b), Some(&r)), 1);
        assert_eq!(stats(), "2,2,0,0");
        mx::set(Some(&a), 0, 0, 7.0);
        assert_eq!(stats(), "2,2,0,1");
        assert_eq!(mul_ggml(Some(&a), Some(&b), Some(&r)), 1);
        assert_eq!(r.snapshot(), vec![100.0, 112.0, 139.0, 154.0]);
        assert_eq!(stats(), "3,3,0,1");
        mx::free(Some(b));
        assert_eq!(stats(), "3,3,0,2");
        mx::free(Some(a));
        assert_eq!(stats(), "3,3,0,3");
        assert_eq!(mul_ggml(Some(&r), None, Some(&r)), 0);
        assert_eq!(mul_ggml(Some(&r), Some(&mk(3, 2, &[0.0; 6])), Some(&r)), 0);
        assert_eq!(r.snapshot(), vec![100.0, 112.0, 139.0, 154.0]);

        let s = mk(2, 2, &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(mul_ggml(Some(&s), Some(&s), Some(&s)), 1);
        assert_eq!(s.snapshot(), vec![7.0, 10.0, 15.0, 22.0]);
        let i = mk(2, 2, &[1.0, 0.0, 0.0, 1.0]);
        let t = mk(2, 2, &[0.0; 4]);
        assert_eq!(mul_ggml(Some(&s), Some(&i), Some(&t)), 1);
        assert_eq!(t.snapshot(), vec![7.0, 10.0, 15.0, 22.0]);

        let f = mk(1, 1, &[0.0]);
        assert_eq!(mul_ggml(Some(&mk(1, 1, &[0.1])), Some(&mk(1, 1, &[1.0])), Some(&f)), 1);
        assert_eq!(f.snapshot()[0].to_string(), "0.10000000149011612");
        assert_eq!(mul_ggml(Some(&mk(1, 1, &[16_777_217.0])), Some(&mk(1, 1, &[1.0])), Some(&f)), 1);
        assert_eq!(f.snapshot()[0].to_string(), "16777216");
    }
}
