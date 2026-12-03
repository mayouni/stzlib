//! Part E (GPU-SPLIT-01): the foundry, ported from engine/src/gpu_foundry.zig at stzlib 9f08c4dec function for
//! function -- op VARIANTS by enumeration under GK0's checker (part G, `crate::gpu_verify`): each variant the op
//! library carries is verified against the generic kernel at a visible shape and a hidden one, timed on the GPU clock
//! with the device awake, and the winner, when it beats the generic by the margin, is the slot a caller reads. Split-K
//! (two passes) is checked and timed here; the f16-weight matmul is timed against the f32 one and both held against a
//! product computed in f64 on the host.
//!
//! The result slots are the Zig's file-level arrays, one static Mutex each, taken briefly and never across a call into
//! the lifecycle layer or the checker.
//!
//! One piece of the checker is not in part G's Rust: gpu_verify.zig's `timedPair`, which times split-K's two passes
//! as ONE span on the GPU clock (the first pass writes the start timestamp, the second the end), with the checker's
//! own query set. That query set is private to part G's file, which this part does not edit, so the pair is timed here
//! with a query set of the foundry's own (two timestamps, a resolve buffer and a staging buffer, as the checker's),
//! made when the two clocks are on and released when the call ends: the same span, read the same way, and no device
//! close hook of its own. `verify::ensure_ts` is still called first, as the Zig calls it, for its answer and its
//! effects.
//!
//! Numbers: a count the Zig cuts with @intFromFloat after the device gate is cut here toward zero, and REFUSED where
//! the Zig stops the host; so is a product of counts that would overflow, and a checker refusal (an infinite
//! repetition count) is passed on as the refusal of the native.

use crate::gpu;
use crate::gpu_ops::{self as ops, Geometry, mul, read_f32s};
use crate::gpu_verify::{self as verify, Shape};
use std::ptr::null;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use stz_gpucore::num::{cut_i32, cut_u32, cut_usize, f64_of_u64, f64_of_usize};
use stz_gpucore::wgpu::*;

type Res<T> = Result<T, String>;

// ---- the result slots of the enumeration

/// variants the op library carries (real ones)
pub const F_COUNT: usize = 0;
/// the generic kernel, GPU clock (-1 = one clock)
pub const F_REF_GPU_MS: usize = 1;
pub const F_REF_WALL_MS: usize = 2;
/// variant index, 0 = the generic stays
pub const F_WINNER: usize = 3;
/// generic / winner on the GPU clock (wall if one clock)
pub const F_WINNER_RATIO: usize = 4;
pub const F_CLOCKS: usize = 5;
pub const F_HIDDEN_N: usize = 6;
/// GK3: the op's FLOPs at the visible shape (2mkn for matmul, 3mnd for pairdist)
pub const F_FLOPS: usize = 7;
/// GK3: the bytes the visible shape's buffers hold
pub const F_BYTES: usize = 8;
/// GK3: the compute peak the checker judged against
pub const F_PEAK_GFLOPS: usize = 9;
/// per variant v: F_BASE + v*5 + {0 verified, 1 gpu_ms, 2 wall_ms, 3 ratio_gpu, 4 ratio_wall}
pub const F_BASE: usize = 10;
pub const F_STRIDE: usize = 5;
pub const F_SLOTS: usize = F_BASE + (if ops::PD_VARIANTS > ops::MM_VARIANTS { ops::PD_VARIANTS } else { ops::MM_VARIANTS }) * F_STRIDE;

static RESULT: Mutex<[f64; F_SLOTS]> = Mutex::new([0.0; F_SLOTS]);

fn result() -> MutexGuard<'static, [f64; F_SLOTS]> {
    RESULT.lock().unwrap_or_else(|p| p.into_inner())
}

fn set(i: usize, v: f64) {
    result()[i] = v;
}

/// Slot idx of the last enumeration; 0 outside 0 to F_SLOTS - 1.
pub fn stz_gpu_foundry_result(idx: i32) -> f64 {
    match usize::try_from(idx) {
        Ok(i) if i < F_SLOTS => result()[i],
        _ => 0.0,
    }
}

pub const MARGIN: f64 = 1.3;

/// A checker slot by its index.
fn vres(i: usize) -> f64 {
    verify::stz_gpu_verify_result(i32::try_from(i).unwrap_or(-1))
}

/// The foundry's deterministic pseudo-random f32 in [0, 1): x = x * 1664525 + 1013904223 (mod 2^32), then
/// (x >> 8) / 2^24, from `seed`.
fn lcg_values(count: usize, seed: u32) -> Option<Vec<f32>> {
    let mut host: Vec<f32> = Vec::new();
    host.try_reserve_exact(count).ok()?;
    let mut x: u32 = seed;
    for _ in 0..count {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        host.push(f32_of_u24(x >> 8) / 16_777_216.0);
    }
    Some(host)
}

/// A value below 2^24 as the f32 that holds it exactly.
fn f32_of_u24(v: u32) -> f32 {
    // exact: below 2^24 every integer is an f32
    let w = u16::try_from(v >> 8).unwrap_or(u16::MAX);
    let lo = u8::try_from(v & 0xff).unwrap_or(0);
    f32::from(w) * 256.0 + f32::from(lo)
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Fill a device buffer with `count` of the foundry's pseudo-random values; false when it could not.
fn fill_buffer(id: i64, count: usize, seed: u32) -> bool {
    let Some(host) = lcg_values(count, seed) else { return false };
    gpu::stz_gpu_buffer_write(id, &f32_bytes(&host)) == gpu::OK
}

/// stzenginegpubufferfilllcg: a probe's way to stage samples without a list. FALLBACK with no device (not counted,
/// as the Zig does not count it), BAD_ARG for 0 values, GPU_ERROR when the buffer could not take them.
pub fn stz_gpu_buffer_fill_lcg(id: i64, countf: f64, seedf: f64) -> Res<i32> {
    if !gpu::is_avail() {
        return Ok(gpu::FALLBACK);
    }
    let count = cut_usize(countf, "the count")?;
    if count == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let seed = cut_u32(seedf, "the seed")?;
    Ok(if fill_buffer(id, count, seed) { gpu::OK } else { gpu::GPU_ERROR })
}

/// The hidden size: odd, tile-uneven, smaller.
fn hidden(x: usize) -> Res<usize> {
    Ok(1.max((mul(x, 5, "the hidden size")? / 7) | 1))
}

/// Buffers made for one call, freed when it ends (the Zig's `defer`).
struct Buffers(Vec<i64>);

impl Drop for Buffers {
    fn drop(&mut self) {
        for &id in &self.0 {
            if id > 0 {
                let _ = gpu::stz_gpu_buffer_free(id);
            }
        }
    }
}

/// New buffers of these sizes in f32s, and whether every one was made. The enumerations and the f16 timing make them
/// all before they look (as the Zig does); split-K stops at the first that could not be made (as the Zig does).
fn new_buffers(counts: &[usize], stop_at_first: bool) -> Res<(Buffers, bool)> {
    let mut b = Buffers(Vec::new());
    let mut all = true;
    for &c in counts {
        let id = gpu::stz_gpu_buffer_new(f64_of_usize(mul(c, 4, "a buffer's bytes")?))?;
        b.0.push(id);
        if id <= 0 {
            all = false;
            if stop_at_first {
                break;
            }
        }
    }
    Ok((b, all))
}

/// One enumeration's loop over variants 1 .. count - 1 under the checker, as both of the Zig's enumerations run it.
#[allow(clippy::too_many_arguments)]
fn enumerate(
    count: usize,
    mask: u32,
    eligible: &dyn Fn(usize) -> bool,
    kernel: &dyn Fn(usize) -> i64,
    geometry: &dyn Fn(usize, bool) -> Res<Geometry>,
    real: &dyn Fn(usize) -> bool,
    kref: i64,
    shapes: (&[u8], &[i64], f64, f64, f64),
    hidden_shape: (&[u8], &[i64], f64, f64, f64),
    flops: (f64, f64),
    reps: f64,
    band: f64,
) -> Res<i32> {
    let mut best_v: usize = 0;
    let mut best_ratio: f64 = 1.0;
    for v in 1..count {
        let base = F_BASE + v * F_STRIDE;
        if mask & (1u32 << u32::try_from(v).unwrap_or(31)) == 0 {
            set(base, -2.0); // not asked
            continue;
        }
        if !eligible(v) {
            set(base, -1.0); // not eligible at this shape
            continue;
        }
        let kv = kernel(v);
        if kv == 0 {
            return Ok(gpu::GPU_ERROR);
        }
        let gv_a = geometry(v, false)?;
        let gv_b = geometry(v, true)?;
        verify::stz_gpu_verify_declare_flops(flops.0, flops.1);
        let a = Shape { params: shapes.0, ids: shapes.1, n: shapes.2, wx_ref: shapes.3, wx_cand: f64_of_usize(gv_a.wx) };
        let b = Shape {
            params: hidden_shape.0,
            ids: hidden_shape.1,
            n: hidden_shape.2,
            wx_ref: hidden_shape.3,
            wx_cand: f64_of_usize(gv_b.wx),
        };
        let st = verify::stz_gpu_verify(kref, kv, &a, &b, reps, band)?;
        if st != gpu::OK {
            return Ok(st);
        }
        let verdict = cut_i32(vres(verify::R_VERDICT), "the verdict")?;
        let clocks = vres(verify::R_CLOCKS);
        set(F_CLOCKS, clocks);
        set(F_PEAK_GFLOPS, vres(verify::R_PEAK_GFLOPS));
        set(F_REF_WALL_MS, vres(verify::R_REF_MS));
        set(F_REF_GPU_MS, vres(verify::R_REF_GPU_MS));
        if verdict != verify::V_VERIFIED {
            set(base, 0.0); // REFUSED by the checker: never a winner
            continue;
        }
        let (gms, wms, rg, rw) =
            (vres(verify::R_CAND_GPU_MS), vres(verify::R_CAND_MS), vres(verify::R_SPEEDUP_GPU), vres(verify::R_SPEEDUP));
        {
            let mut r = result();
            r[base] = 1.0;
            r[base + 1] = gms;
            r[base + 2] = wms;
            r[base + 3] = rg;
            r[base + 4] = rw;
        }
        // kernels are compared on the GPU clock; the wall clock stands in only where the adapter has no second clock
        let ratio = if clocks >= 2.0 { rg } else { rw };
        if real(v) && ratio > best_ratio {
            best_ratio = ratio;
            best_v = v;
        }
    }
    let mut r = result();
    r[F_WINNER] = if best_v != 0 && best_ratio >= MARGIN { f64_of_usize(best_v) } else { 0.0 };
    r[F_WINNER_RATIO] = best_ratio;
    Ok(gpu::OK)
}

/// Run the enumeration for pairdist at shape (m, n, d): `mask` selects the variants (bit v), 0 every REAL one; the
/// test-only broken variant only through the mask. A status; the verdicts land in the slots.
pub fn stz_gpu_foundry_pairdist(mf: f64, nf: f64, df: f64, reps: f64, maskf: f64) -> Res<i32> {
    *result() = [0.0; F_SLOTS];
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    let m = cut_usize(mf, "m")?;
    let n = cut_usize(nf, "n")?;
    let d = cut_usize(df, "d")?;
    if m == 0 || m > 16 || n < 2 || d == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let mut mask = cut_u32(maskf, "the mask")?;
    if mask == 0 {
        mask = (1u32 << ops::PD_REAL) - 2; // bits 1 .. PD_REAL-1
    }
    let n2 = hidden(n)?;
    set(F_COUNT, f64_of_usize(ops::PD_REAL - 1));
    set(F_HIDDEN_N, f64_of_usize(n2));

    let _ = verify::stz_gpu_wake(400.0)?; // the device is AWAKE before anything is timed

    // buffers: visible A(m x d) B(n x d) D(m x n); hidden A2 B2(n2 x d) D2
    let counts = [mul(m, d, "m * d")?, mul(n, d, "n * d")?, mul(m, n, "m * n")?, mul(m, d, "m * d")?, mul(n2, d, "n2 * d")?, mul(m, n2, "m * n2")?];
    let (ids, made) = new_buffers(&counts, false)?;
    if !made {
        return Ok(gpu::GPU_ERROR);
    }
    let ids = &ids.0;
    if !fill_buffer(ids[0], counts[0], 12345)
        || !fill_buffer(ids[1], counts[1], 777)
        || !fill_buffer(ids[3], counts[3], 424_242)
        || !fill_buffer(ids[4], counts[4], 99991)
    {
        return Ok(gpu::GPU_ERROR);
    }

    let kref = ops::pd_kernel_for(ops::PD_GENERIC);
    if kref == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let pa = ops::pd_params(m, n, d)?;
    let pb = ops::pd_params(m, n2, d)?;
    let ids_a = [ids[0], ids[1], ids[2]];
    let ids_b = [ids[3], ids[4], ids[5]];
    let gref_a = ops::pd_geometry(ops::PD_GENERIC, m, n);
    let gref_b = ops::pd_geometry(ops::PD_GENERIC, m, n2);
    // the band: f32 accumulation order differs between a 16-chunk tile and a straight row loop
    let band = 1e-4 * f64_of_usize(d);
    // GK3: squared L2 per (row, row, dim) is a subtract and a fused multiply-add: 3 FLOP
    let flops_a = 3.0 * f64_of_usize(mul(mul(m, n, "m * n")?, d, "m * n * d")?);
    let flops_b = 3.0 * f64_of_usize(mul(mul(m, n2, "m * n2")?, d, "m * n2 * d")?);
    set(F_FLOPS, flops_a);
    set(F_BYTES, f64_of_usize(mul(counts[0] + counts[1] + counts[2], 4, "the bytes")?));

    enumerate(
        ops::PD_VARIANTS,
        mask,
        &|v| ops::pd_variant_eligible(v, m, n, d),
        &ops::pd_kernel_for,
        &|v, hid| Ok(ops::pd_geometry(v, m, if hid { n2 } else { n })),
        &|_| true,
        kref,
        (&pa, &ids_a, f64_of_usize(counts[2]), f64_of_usize(gref_a.wx), 0.0),
        (&pb, &ids_b, f64_of_usize(counts[5]), f64_of_usize(gref_b.wx), 0.0),
        (flops_a, flops_b),
        reps,
        band,
    )
}

/// GK2b's matmul leg: the enumeration for C(m x n) = A(m x k) B(k x n); the hidden shape moves m AND n and keeps k.
pub fn stz_gpu_foundry_matmul(mf: f64, kf: f64, nf: f64, reps: f64, maskf: f64) -> Res<i32> {
    *result() = [0.0; F_SLOTS];
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    let m = cut_usize(mf, "m")?;
    let k = cut_usize(kf, "k")?;
    let n = cut_usize(nf, "n")?;
    if m == 0 || k == 0 || n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let mut mask = cut_u32(maskf, "the mask")?;
    if mask == 0 {
        for rv in 1..ops::MM_VARIANTS {
            if ops::mm_is_real(rv) {
                mask |= 1u32 << u32::try_from(rv).unwrap_or(31);
            }
        }
    }
    let m2 = hidden(m)?;
    let n2 = hidden(n)?;
    let n_real = (1..ops::MM_VARIANTS).filter(|&rv| ops::mm_is_real(rv)).count();
    set(F_COUNT, f64_of_usize(n_real));
    set(F_HIDDEN_N, f64_of_usize(n2));
    let _ = verify::stz_gpu_wake(400.0)?;

    let counts = [mul(m, k, "m * k")?, mul(k, n, "k * n")?, mul(m, n, "m * n")?, mul(m2, k, "m2 * k")?, mul(k, n2, "k * n2")?, mul(m2, n2, "m2 * n2")?];
    let (ids, made) = new_buffers(&counts, false)?;
    if !made {
        return Ok(gpu::GPU_ERROR);
    }
    let ids = &ids.0;
    if !fill_buffer(ids[0], counts[0], 31337)
        || !fill_buffer(ids[1], counts[1], 4242)
        || !fill_buffer(ids[3], counts[3], 8_675_309)
        || !fill_buffer(ids[4], counts[4], 271_828)
    {
        return Ok(gpu::GPU_ERROR);
    }

    let kref = ops::mm_kernel_for(ops::MM_GENERIC);
    if kref == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let pa = ops::mm_params(m, k, n, 0)?;
    let pb = ops::mm_params(m2, k, n2, 0)?;
    let ids_a = [ids[0], ids[1], ids[2]];
    let ids_b = [ids[3], ids[4], ids[5]];
    let gref_a = ops::mm_geometry(ops::MM_GENERIC, m, n)?;
    let gref_b = ops::mm_geometry(ops::MM_GENERIC, m2, n2)?;
    // f32 sums of k products in [0, 1): the band scales with k
    let band = 2e-5 * f64_of_usize(k);
    // GK3: 2 FLOP per multiply-add, m*k*n of them
    let flops_a = 2.0 * f64_of_usize(mul(counts[0], n, "m * k * n")?);
    let flops_b = 2.0 * f64_of_usize(mul(counts[3], n2, "m2 * k * n2")?);
    set(F_FLOPS, flops_a);
    set(F_BYTES, f64_of_usize(mul(counts[0] + counts[1] + counts[2], 4, "the bytes")?));

    enumerate(
        ops::MM_VARIANTS,
        mask,
        &|v| ops::mm_variant_eligible(v, m, k, n),
        &ops::mm_kernel_for,
        &|v, hid| if hid { ops::mm_geometry(v, m2, n2) } else { ops::mm_geometry(v, m, n) },
        &ops::mm_is_real,
        kref,
        (&pa, &ids_a, f64_of_usize(counts[2]), f64_of_usize(gref_a.wx), 0.0),
        (&pb, &ids_b, f64_of_usize(counts[5]), f64_of_usize(gref_b.wx), 0.0),
        (flops_a, flops_b),
        reps,
        band,
    )
}

// ---------------------------------------------------------------- GK2e: split-K

/// 1 right at both shapes; 0 not; -1 the judge refused its time
pub const K_VERIFIED: usize = 0;
pub const K_DIFF_A: usize = 1;
pub const K_DIFF_B: usize = 2;
pub const K_RIVAL_GPU_MS: usize = 3;
pub const K_SPLIT_GPU_MS: usize = 4;
pub const K_RIVAL_WALL_MS: usize = 5;
pub const K_SPLIT_WALL_MS: usize = 6;
/// rival / split: above 1 means split-K is faster
pub const K_RATIO_GPU: usize = 7;
pub const K_RATIO_WALL: usize = 8;
pub const K_CLOCKS: usize = 9;
pub const K_SPLITS: usize = 10;
/// the first pass's
pub const K_WORKGROUPS: usize = 11;
/// the checker's judge on the pair's time (0 verified, 3 impossible)
pub const K_JUDGE: usize = 12;
pub const K_SLOTS: usize = 16;

static KRESULT: Mutex<[f64; K_SLOTS]> = Mutex::new([0.0; K_SLOTS]);

fn kresult() -> MutexGuard<'static, [f64; K_SLOTS]> {
    KRESULT.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn stz_gpu_foundry_splitk_result(idx: i32) -> f64 {
    match usize::try_from(idx) {
        Ok(i) if i < K_SLOTS => kresult()[i],
        _ => 0.0,
    }
}

/// Dispatch with params, then sync: true when both answered OK.
fn run_once(k: i64, params: &[u8], ids: &[i64], wx: usize) -> Res<bool> {
    if gpu::stz_gpu_dispatch_params(k, params, ids, f64_of_usize(wx), 1.0)? != gpu::OK {
        return Ok(false);
    }
    Ok(gpu::stz_gpu_sync() == gpu::OK)
}

struct SplitShape {
    m: usize,
    k: usize,
    n: usize,
    a: i64,
    b: i64,
    reference: i64,
    out: i64,
    part: i64,
}

/// The pair at one shape into sh.out: the max |out - ref|, or None on a device error.
fn split_against_ref(ks: i64, kr: i64, kg: i64, sh: &SplitShape, splits: usize) -> Res<Option<f64>> {
    let pg = ops::mm_params(sh.m, sh.k, sh.n, 0)?;
    let ps = ops::mm_params(sh.m, sh.k, sh.n, splits)?;
    let pr = ops::mm_params(sh.m, splits, sh.n, 0)?;
    let mn = mul(sh.m, sh.n, "m * n")?;
    if !run_once(kg, &pg, &[sh.a, sh.b, sh.reference], ops::mm_geometry(ops::MM_GENERIC, sh.m, sh.n)?.wx)? {
        return Ok(None);
    }
    if !run_once(ks, &ps, &[sh.a, sh.b, sh.part], ops::mm_split_geometry(sh.m, sh.n, splits)?.wx)? {
        return Ok(None);
    }
    if !run_once(kr, &pr, &[sh.part, sh.out], mn.div_ceil(256))? {
        return Ok(None);
    }
    let (s1, x) = read_f32s(sh.reference, mn)?;
    let (s2, y) = read_f32s(sh.out, mn)?;
    if s1 != gpu::OK || s2 != gpu::OK {
        return Ok(None);
    }
    let mut worst: f64 = 0.0;
    for (u, v) in x.iter().zip(y.iter()) {
        let d = (f64::from(*u) - f64::from(*v)).abs();
        if !(d <= worst) {
            worst = if d.is_nan() { f64::INFINITY } else { d };
        }
    }
    Ok(Some(worst))
}

/// The second clock of split-K's pair: two timestamps (the first pass's start, the second's end), a resolve buffer
/// and a staging buffer, as the checker makes its own; released when the call ends.
struct PairClock {
    qset: WGPUQuerySet,
    qresolve: WGPUBuffer,
    qstaging: WGPUBuffer,
}

fn wlabel(s: &'static [u8]) -> WGPUStringView {
    WGPUStringView { data: s.as_ptr().cast(), length: s.len() }
}

impl PairClock {
    fn new() -> Option<PairClock> {
        let f = gpu::wfns()?;
        let dev = gpu::device_handle();
        let mut qd = WGPUQuerySetDescriptor::default();
        qd.label = wlabel(b"stz_foundry_pair_ts");
        qd.r#type = WGPUQueryType_Timestamp;
        qd.count = 2;
        // SAFETY: the device is live (the caller asked ensure_ts, which answered true); qd lives for the call
        let qset = unsafe { (f.wgpuDeviceCreateQuerySet)(dev, &qd) };
        if qset.is_null() {
            return None;
        }
        let mut rd = WGPUBufferDescriptor::default();
        rd.label = wlabel(b"stz_foundry_pair_resolve");
        rd.usage = WGPUBufferUsage_QueryResolve | WGPUBufferUsage_CopySrc;
        rd.size = 256;
        // SAFETY: as above
        let qresolve = unsafe { (f.wgpuDeviceCreateBuffer)(dev, &rd) };
        let mut sd = WGPUBufferDescriptor::default();
        sd.label = wlabel(b"stz_foundry_pair_staging");
        sd.usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst;
        sd.size = 16;
        // SAFETY: as above
        let qstaging = unsafe { (f.wgpuDeviceCreateBuffer)(dev, &sd) };
        let clock = PairClock { qset, qresolve, qstaging };
        if qresolve.is_null() || qstaging.is_null() {
            return None; // dropped: what was made is released
        }
        Some(clock)
    }

    /// The pass writes: the first pass writes the start (query 0), the second the end (query 1).
    fn writes(&self, first: bool) -> WGPUPassTimestampWrites {
        let mut w = WGPUPassTimestampWrites::default();
        w.querySet = self.qset;
        if first {
            w.beginningOfPassWriteIndex = 0;
            w.endOfPassWriteIndex = WGPU_QUERY_SET_INDEX_UNDEFINED;
        } else {
            w.beginningOfPassWriteIndex = WGPU_QUERY_SET_INDEX_UNDEFINED;
            w.endOfPassWriteIndex = 1;
        }
        w
    }

    /// Resolve the two timestamps: ms, or -1 (the checker's read_timestamps_ms, on these objects).
    fn read_ms(&self) -> f64 {
        let Some(f) = gpu::wfns() else { return -1.0 };
        let dev = gpu::device_handle();
        let queue = gpu::queue_handle();
        // SAFETY (the block): the device, the queue and this clock's three objects are live; each object made here is
        // released once
        unsafe {
            let enc = (f.wgpuDeviceCreateCommandEncoder)(dev, null());
            (f.wgpuCommandEncoderResolveQuerySet)(enc, self.qset, 0, 2, self.qresolve, 0);
            (f.wgpuCommandEncoderCopyBufferToBuffer)(enc, self.qresolve, 0, self.qstaging, 0, 16);
            let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
            (f.wgpuCommandEncoderRelease)(enc);
            (f.wgpuQueueSubmit)(queue, 1, &cmd);
            (f.wgpuCommandBufferRelease)(cmd);
        }
        gpu::set_map_flags(false, false);
        // SAFETY: the staging buffer is live and unmapped; the map completes in the wait below
        let _ = unsafe { (f.wgpuBufferMapAsync)(self.qstaging, WGPUMapMode_Read, 0, 16, gpu::map_callback()) };
        let instance = gpu::instance_handle();
        while !gpu::map_done() {
            // SAFETY: the device and the instance are live
            let _ = unsafe { (f.wgpuDevicePoll)(dev, 1, null()) };
            unsafe { (f.wgpuInstanceProcessEvents)(instance) };
        }
        if !gpu::map_ok() {
            return -1.0;
        }
        // SAFETY: the buffer is mapped for reading over [0, 16)
        let p = unsafe { (f.wgpuBufferGetConstMappedRange)(self.qstaging, 0, 16) };
        if p.is_null() {
            return -1.0;
        }
        let mut words = [0u8; 16];
        // SAFETY: p points at the 16 mapped bytes, valid until the unmap below
        words.copy_from_slice(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), 16) });
        // SAFETY: the buffer is mapped
        unsafe { (f.wgpuBufferUnmap)(self.qstaging) };
        let t0 = u64::from_le_bytes([words[0], words[1], words[2], words[3], words[4], words[5], words[6], words[7]]);
        let t1 = u64::from_le_bytes([words[8], words[9], words[10], words[11], words[12], words[13], words[14], words[15]]);
        if t1 < t0 {
            return -1.0;
        }
        // SAFETY: the queue is live
        let period = f64::from(unsafe { (f.wgpuQueueGetTimestampPeriod)(queue) });
        f64_of_u64(t1 - t0) * period / 1e6
    }
}

impl Drop for PairClock {
    fn drop(&mut self) {
        let Some(f) = gpu::wfns() else { return };
        // SAFETY (the three): objects this clock made, each released once
        if !self.qstaging.is_null() {
            unsafe { (f.wgpuBufferRelease)(self.qstaging) };
        }
        if !self.qresolve.is_null() {
            unsafe { (f.wgpuBufferRelease)(self.qresolve) };
        }
        if !self.qset.is_null() {
            unsafe { (f.wgpuQuerySetRelease)(self.qset) };
        }
    }
}

/// GK2e: two dispatches timed as ONE -- the first pass writes the start timestamp and the second the end, so the GPU
/// clock spans both and the gap between their submits. The wall ms and the GPU ms (-1 with one clock); None when a
/// dispatch or the sync failed.
#[allow(clippy::too_many_arguments)]
fn timed_pair(
    k1: i64,
    p1: &[u8],
    ids1: &[i64],
    wx1: f64,
    k2: i64,
    p2: &[u8],
    ids2: &[i64],
    wx2: f64,
    clock: Option<&PairClock>,
) -> Res<Option<(f64, f64)>> {
    let timer = Instant::now();
    if let Some(c) = clock {
        gpu::set_pass_ts(Some(c.writes(true)));
    }
    let st1 = gpu::stz_gpu_dispatch_params(k1, p1, ids1, wx1, 1.0);
    if let Some(c) = clock {
        gpu::set_pass_ts(Some(c.writes(false)));
    }
    let st2 = gpu::stz_gpu_dispatch_params(k2, p2, ids2, wx2, 1.0);
    gpu::set_pass_ts(None);
    if st1? != gpu::OK || st2? != gpu::OK {
        return Ok(None);
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return Ok(None);
    }
    let wall = f64_of_u64(u64::try_from(timer.elapsed().as_nanos()).unwrap_or(u64::MAX)) / 1e6;
    let gms = clock.map_or(-1.0, PairClock::read_ms);
    Ok(Some((wall, gms)))
}

/// Split-K for C(m x n) = A(m x k) B(k x n) in `splits` slices of k, against the generic (correctness) and the
/// single-pass variant `rival` (time).
pub fn stz_gpu_foundry_matmul_splitk(mf: f64, kf: f64, nf: f64, sf: f64, reps: f64, rivalf: f64) -> Res<i32> {
    *kresult() = [0.0; K_SLOTS];
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    let m = cut_usize(mf, "m")?;
    let k = cut_usize(kf, "k")?;
    let n = cut_usize(nf, "n")?;
    let splits = cut_usize(sf, "the splits")?;
    let rival = cut_usize(rivalf, "the rival")?;
    if m == 0 || k == 0 || n == 0 || !(1..=64).contains(&splits) || !ops::mm_is_real(rival) {
        return Ok(gpu::BAD_ARG);
    }
    let m2 = hidden(m)?;
    let n2 = hidden(n)?;
    let gs = ops::mm_split_geometry(m, n, splits)?;
    {
        let mut r = kresult();
        r[K_SPLITS] = f64_of_usize(splits);
        r[K_WORKGROUPS] = f64_of_usize(gs.wx);
    }
    let _ = verify::stz_gpu_wake(400.0)?;

    let mn = mul(m, n, "m * n")?;
    let mn2 = mul(m2, n2, "m2 * n2")?;
    let sizes = [
        mul(m, k, "m * k")?,
        mul(k, n, "k * n")?,
        mn,
        mn,
        mul(splits, mn, "splits * m * n")?,
        mn,
        mul(m2, k, "m2 * k")?,
        mul(k, n2, "k * n2")?,
        mn2,
        mn2,
        mul(splits, mn2, "splits * m2 * n2")?,
    ];
    let (ids, made) = new_buffers(&sizes, true)?;
    if !made {
        return Ok(gpu::GPU_ERROR);
    }
    let ids = &ids.0;
    if !fill_buffer(ids[0], sizes[0], 31337) || !fill_buffer(ids[1], sizes[1], 4242) {
        return Ok(gpu::GPU_ERROR);
    }
    if !fill_buffer(ids[6], sizes[6], 8_675_309) || !fill_buffer(ids[7], sizes[7], 271_828) {
        return Ok(gpu::GPU_ERROR);
    }
    let kg = ops::mm_kernel_for(ops::MM_GENERIC);
    let kv = ops::mm_kernel_for(rival);
    let ks = ops::mm_split_kernel();
    let kr = ops::mm_reduce_kernel(false);
    if kg == 0 || kv == 0 || ks == 0 || kr == 0 {
        return Ok(gpu::GPU_ERROR);
    }

    // 1. right, at the visible shape and the hidden one
    let band = 2e-5 * f64_of_usize(k);
    let sa = SplitShape { m, k, n, a: ids[0], b: ids[1], reference: ids[2], out: ids[3], part: ids[4] };
    let Some(da) = split_against_ref(ks, kr, kg, &sa, splits)? else { return Ok(gpu::GPU_ERROR) };
    let sb = SplitShape { m: m2, k, n: n2, a: ids[6], b: ids[7], reference: ids[8], out: ids[9], part: ids[10] };
    let Some(db) = split_against_ref(ks, kr, kg, &sb, splits)? else { return Ok(gpu::GPU_ERROR) };
    {
        let mut r = kresult();
        r[K_DIFF_A] = da;
        r[K_DIFF_B] = db;
    }
    if !(da <= band) || !(db <= band) {
        return Ok(gpu::OK); // K_VERIFIED stays 0
    }

    // 2. the time: the rival alone, then the pair, alternated, warm, both clocks
    let two = verify::ensure_ts();
    kresult()[K_CLOCKS] = if two { 2.0 } else { 1.0 };
    let clock = if two { PairClock::new() } else { None };
    let pv = ops::mm_params(m, k, n, 0)?;
    let ps = ops::mm_params(m, k, n, splits)?;
    let pr = ops::mm_params(m, splits, n, 0)?;
    let gv = ops::mm_geometry(rival, m, n)?;
    let wr = f64_of_usize(mn.div_ceil(256));
    let ids_v = [ids[0], ids[1], ids[5]];
    let ids_s = [ids[0], ids[1], ids[4]];
    let ids_r = [ids[4], ids[3]];
    let mut best_v = f64::INFINITY;
    let mut best_s = f64::INFINITY;
    let mut bestg_v = f64::INFINITY;
    let mut bestg_s = f64::INFINITY;
    let nreps = cut_usize(reps.max(3.0), "the repetitions")?;
    for r in 0..nreps + 1 {
        let Some((w1, g1)) = verify::timed_dispatch(kv, &pv, &ids_v, f64_of_usize(gv.wx), two)? else {
            return Ok(gpu::GPU_ERROR);
        };
        let Some((w2, g2)) = timed_pair(ks, &ps, &ids_s, f64_of_usize(gs.wx), kr, &pr, &ids_r, wr, clock.as_ref())? else {
            return Ok(gpu::GPU_ERROR);
        };
        if r == 0 {
            continue; // the first turn warms both
        }
        best_v = best_v.min(w1);
        best_s = best_s.min(w2);
        if g1 >= 0.0 {
            bestg_v = bestg_v.min(g1);
        }
        if g2 >= 0.0 {
            bestg_s = bestg_s.min(g2);
        }
    }
    drop(clock);
    let ratio_wall = best_v / best_s;
    {
        let mut r = kresult();
        r[K_RIVAL_WALL_MS] = best_v;
        r[K_SPLIT_WALL_MS] = best_s;
        r[K_RIVAL_GPU_MS] = if bestg_v < f64::INFINITY { bestg_v } else { -1.0 };
        r[K_SPLIT_GPU_MS] = if bestg_s < f64::INFINITY { bestg_s } else { -1.0 };
        r[K_RATIO_WALL] = ratio_wall;
        r[K_RATIO_GPU] = if two && bestg_s > 0.0 { bestg_v / bestg_s } else { ratio_wall };
    }
    // 3. the checker's judge on the pair's time: the bytes both passes touch, the product's FLOPs
    let touched = sizes[0] + sizes[1] + mul(2, sizes[4], "2 * splits * m * n")? + mn;
    let bytes = f64_of_usize(mul(touched, 4, "the bytes")?);
    let flops = 2.0 * f64_of_usize(mul(sizes[0], n, "m * k * n")?);
    let judged = verify::stz_gpu_verify_judge_flops(bytes, flops, best_s)?;
    let mut r = kresult();
    r[K_JUDGE] = f64::from(judged);
    r[K_VERIFIED] = if judged == verify::V_VERIFIED { 1.0 } else { -1.0 };
    Ok(gpu::OK)
}

// ---------------------------------------------------------------- GK5: f16 weights

/// 1 measured; 0 the device was not granted shader-f16
pub const H_OK: usize = 0;
pub const H_VARIANT: usize = 1;
pub const H_CLOCKS: usize = 2;
/// best over all turns; -1 without timestamps
pub const H_F32_GPU_MS: usize = 3;
pub const H_F16_GPU_MS: usize = 4;
pub const H_F32_WALL_MS: usize = 5;
pub const H_F16_WALL_MS: usize = 6;
/// f32 / f16: above 1 means f16 is faster
pub const H_RATIO_GPU: usize = 7;
pub const H_RATIO_WALL: usize = 8;
pub const H_B32_BYTES: usize = 9;
pub const H_B16_BYTES: usize = 10;
/// max |C - ref|, f32 weights
pub const H_ERR32: usize = 11;
/// max |C - ref|, f16 weights
pub const H_ERR16: usize = 12;
/// max |C16 - C32|
pub const H_DIFF: usize = 13;
/// max |ref|
pub const H_REFMAX: usize = 14;
pub const H_TURNS: usize = 15;
/// 16 + 2 x 4 turns: per turn the f32 then the f16 GPU-clock best
pub const H_SLOTS: usize = 24;

static HRES: Mutex<[f64; H_SLOTS]> = Mutex::new([0.0; H_SLOTS]);

fn hres() -> MutexGuard<'static, [f64; H_SLOTS]> {
    HRES.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn stz_gpu_foundry_f16_result(idx: i32) -> f64 {
    match usize::try_from(idx) {
        Ok(i) if i < H_SLOTS => hres()[i],
        _ => 0.0,
    }
}

/// Zig's @floatCast from f32 to f16: IEEE round to nearest, ties to even; past f16 an infinity, below its smallest
/// subnormal half a zero. The bits of the f16.
pub fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = u16::try_from((b >> 16) & 0x8000).unwrap_or(0);
    let exp = i32::try_from((b >> 23) & 0xff).unwrap_or(0);
    let man = b & 0x7f_ffff;
    if exp == 0xff {
        // an infinity, or NaN (kept quiet, its top payload bits kept)
        let nan = if man != 0 { 0x200 | u16::try_from(man >> 13).unwrap_or(0) } else { 0 };
        return sign | 0x7c00 | nan;
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00; // past f16: an infinity
    }
    if e <= 0 {
        // a subnormal of f16, or zero
        if e < -10 {
            return sign;
        }
        let m = man | 0x80_0000;
        let shift = u32::try_from(14 - e).unwrap_or(31);
        let half = 1u32 << (shift - 1);
        let rem = m & ((1u32 << shift) - 1);
        let mut r = m >> shift;
        if rem > half || (rem == half && (r & 1) == 1) {
            r += 1;
        }
        return sign | u16::try_from(r).unwrap_or(0x7c00);
    }
    let mut r = (u32::try_from(e).unwrap_or(0) << 10) | (man >> 13);
    let rem = man & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && (r & 1) == 1) {
        r += 1; // a carry into the exponent is the right answer, up to an infinity
    }
    sign | u16::try_from(r).unwrap_or(0x7c00)
}

/// The table's matmul variant for (m, k, n), or the one `vf` names, with its weights in f32 and in f16 on the same A
/// and the same values of B: alternated, each turn the best of `reps` on both clocks, and both results held against a
/// product computed in f64 on the host from the f32 B.
pub fn stz_gpu_foundry_matmul_f16(mf: f64, kf: f64, nf: f64, reps: f64, vf: f64) -> Res<i32> {
    *hres() = [0.0; H_SLOTS];
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    if !gpu::has_f16() {
        return Ok(gpu::OK); // H_OK stays 0: the refusal is the measurement
    }
    let m = cut_usize(mf, "m")?;
    let k = cut_usize(kf, "k")?;
    let n = cut_usize(nf, "n")?;
    let mk = mul(m, k, "m * k")?;
    let kn = mul(k, n, "k * n")?;
    let mn = mul(m, n, "m * n")?;
    if m == 0 || k == 0 || n == 0 || kn % 2 != 0 {
        return Ok(gpu::BAD_ARG);
    }
    let mut a: Vec<f32> = Vec::new();
    let mut b: Vec<f32> = Vec::new();
    let mut bh: Vec<u16> = Vec::new();
    if a.try_reserve_exact(mk).is_err() || b.try_reserve_exact(kn).is_err() || bh.try_reserve_exact(kn).is_err() {
        return Ok(gpu::GPU_ERROR);
    }
    let mut x: u32 = 31337;
    for _ in 0..mk {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        a.push(f32_of_u24(x >> 8) / 16_777_216.0 - 0.5);
    }
    for _ in 0..kn {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let v = (f32_of_u24(x >> 8) / 16_777_216.0 - 0.5) * 0.25;
        b.push(v);
        bh.push(f16_bits(v));
    }
    let (ids, made) = new_buffers(&[mk, kn, kn / 2, mn, mn], false)?;
    if !made {
        return Ok(gpu::GPU_ERROR);
    }
    let ids = &ids.0;
    if gpu::stz_gpu_buffer_write(ids[0], &f32_bytes(&a)) != gpu::OK {
        return Ok(gpu::GPU_ERROR);
    }
    if gpu::stz_gpu_buffer_write(ids[1], &f32_bytes(&b)) != gpu::OK {
        return Ok(gpu::GPU_ERROR);
    }
    let bh_bytes: Vec<u8> = bh.iter().flat_map(|h| h.to_le_bytes()).collect();
    if gpu::stz_gpu_buffer_write(ids[2], &bh_bytes) != gpu::OK {
        return Ok(gpu::GPU_ERROR);
    }
    // vf >= 0 names the variant (a real one); below 0 asks the table
    let named = if vf >= 0.0 && vf < f64_of_usize(ops::MM_VARIANTS) { Some(cut_usize(vf, "the variant")?) } else { None };
    let v = match named {
        Some(i) if ops::mm_is_real(i) => i,
        _ => ops::mm_variant_for(m, k, n)?,
    };
    hres()[H_VARIANT] = f64_of_usize(v);
    let s32 = ops::mm_source_w(v, false, false);
    let s16 = ops::mm_source_w(v, false, true);
    let k32 = gpu::stz_gpu_kernel_compile(s32.as_bytes());
    let k16 = gpu::stz_gpu_kernel_compile(s16.as_bytes());
    if k32 == 0 || k16 == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let pm = ops::mm_params(m, k, n, 0)?;
    let geo = ops::mm_geometry(v, m, n)?;
    let wx = f64_of_usize(geo.wx);
    let ids32 = [ids[0], ids[1], ids[3]];
    let ids16 = [ids[0], ids[2], ids[4]];
    let _ = verify::stz_gpu_wake(400.0)?;
    let two = verify::ensure_ts();
    hres()[H_CLOCKS] = if two { 2.0 } else { 1.0 };
    let r = if reps >= 1.0 { cut_usize(reps, "the repetitions")? } else { 7 };
    let mut b32w = f64::INFINITY;
    let mut b16w = f64::INFINITY;
    let mut b32g = f64::INFINITY;
    let mut b16g = f64::INFINITY;
    const TURNS: usize = 4;
    for turn in 0..TURNS {
        let mut t32g = f64::INFINITY;
        let mut t16g = f64::INFINITY;
        // the Zig's `g`: what the last timed dispatch answered on the GPU clock (-1 with one clock)
        if verify::timed_dispatch(k32, &pm, &ids32, wx, false)?.is_none() {
            return Ok(gpu::GPU_ERROR);
        }
        for _ in 0..r {
            let Some((w, g)) = verify::timed_dispatch(k32, &pm, &ids32, wx, two)? else { return Ok(gpu::GPU_ERROR) };
            b32w = b32w.min(w);
            if g > 0.0 {
                t32g = t32g.min(g);
            }
        }
        if verify::timed_dispatch(k16, &pm, &ids16, wx, false)?.is_none() {
            return Ok(gpu::GPU_ERROR);
        }
        for _ in 0..r {
            let Some((w, g)) = verify::timed_dispatch(k16, &pm, &ids16, wx, two)? else { return Ok(gpu::GPU_ERROR) };
            b16w = b16w.min(w);
            if g > 0.0 {
                t16g = t16g.min(g);
            }
        }
        b32g = b32g.min(t32g);
        b16g = b16g.min(t16g);
        let mut h = hres();
        h[16 + turn * 2] = if t32g == f64::INFINITY { -1.0 } else { t32g };
        h[16 + turn * 2 + 1] = if t16g == f64::INFINITY { -1.0 } else { t16g };
    }
    {
        let mut h = hres();
        h[H_TURNS] = f64_of_usize(TURNS);
        h[H_F32_WALL_MS] = b32w;
        h[H_F16_WALL_MS] = b16w;
        h[H_F32_GPU_MS] = if b32g == f64::INFINITY { -1.0 } else { b32g };
        h[H_F16_GPU_MS] = if b16g == f64::INFINITY { -1.0 } else { b16g };
        h[H_RATIO_WALL] = b32w / b16w;
        h[H_RATIO_GPU] = if b32g != f64::INFINITY && b16g != f64::INFINITY { b32g / b16g } else { -1.0 };
        h[H_B32_BYTES] = f64_of_usize(kn * 4);
        h[H_B16_BYTES] = f64_of_usize(kn * 2);
    }
    // the two results against an f64 product from the f32 weights
    let (s32, c32) = read_f32s(ids[3], mn)?;
    let (s16, c16) = read_f32s(ids[4], mn)?;
    if s32 != gpu::OK || s16 != gpu::OK {
        return Ok(gpu::GPU_ERROR);
    }
    let mut e32: f64 = 0.0;
    let mut e16: f64 = 0.0;
    let mut dd: f64 = 0.0;
    let mut rmax: f64 = 0.0;
    for i in 0..m {
        for j in 0..n {
            let mut s: f64 = 0.0;
            for q in 0..k {
                s += f64::from(a[i * k + q]) * f64::from(b[q * n + j]);
            }
            let y32 = f64::from(c32[i * n + j]);
            let y16 = f64::from(c16[i * n + j]);
            e32 = e32.max((y32 - s).abs());
            e16 = e16.max((y16 - s).abs());
            dd = dd.max((y16 - y32).abs());
            rmax = rmax.max(s.abs());
        }
    }
    let mut h = hres();
    h[H_ERR32] = e32;
    h[H_ERR16] = e16;
    h[H_DIFF] = dd;
    h[H_REFMAX] = rmax;
    h[H_OK] = 1.0;
    Ok(gpu::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_winner_needs_the_margin() {
        // pure arithmetic of the verdict, no device: a 1.29x winner is no winner
        assert!(1.29 < MARGIN);
        assert!(1.3 >= MARGIN);
    }

    #[test]
    fn the_lcg_is_the_zigs() {
        // x = 12345 * 1664525 + 1013904223 mod 2^32 = 87628868; 87628868 >> 8 = 342300
        let v = lcg_values(2, 12345).expect("two values");
        assert_eq!(v[0], 342_300.0 / 16_777_216.0);
        assert!(v[1] >= 0.0 && v[1] < 1.0);
    }

    #[test]
    fn f16_rounds_to_nearest_even() {
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(65504.0), 0x7bff);
        assert_eq!(f16_bits(65520.0), 0x7c00); // the tie past the largest rounds to infinity
        assert_eq!(f16_bits(f32::from_bits(0x3380_0000)), 0x0001); // 2^-24, the smallest subnormal
        assert_eq!(f16_bits(f32::from_bits(0x3300_0000)), 0x0000); // 2^-25, a tie, to even (zero)
        assert_eq!(f16_bits(1.0 + f32::EPSILON), 0x3c00); // below half an f16 step
        assert_eq!(f16_bits(1.000_976_6), 0x3c01); // 1 + 2^-10
    }

    #[test]
    fn hidden_shapes_are_odd_and_smaller() {
        assert_eq!(hidden(64), Ok(45));
        assert_eq!(hidden(8), Ok(5));
        assert_eq!(hidden(1), Ok(1));
    }
}
