//! Part G of GPU-SPLIT-01: the checker, ported from `engine/src/gpu_verify.zig` at stzlib 9f08c4dec (GK0, GK3, GK6,
//! KP3) function by function.
//!
//! A candidate kernel is checked against a reference on the same device buffers at a visible and a hidden shape,
//! both timed here, the same way (warm on both sides, alternating, warm-min, two clocks where the adapter has
//! timestamps), and judged against a ROOFLINE measured on this device: the bandwidth of a copy kernel, the cost of
//! the smallest dispatch, and the FLOP/s of a register-only fma kernel. A time that could not have happened is
//! refused by name; the verdict and every measurement are data in 32 result slots.
//!
//! The copy kernel and the peak kernel are part D1's (`stz_wgsl::wgsl`: COPY_WGSL, fma_source, PEAK_*), as they are
//! gpu_wgsl.zig's in the Zig; the NaN margin is the host contract's (`stz_wgsl::host::MARGIN`).
//!
//! GK6: `stz_gpu_verify_spec` checks a candidate against a SPEC run by part D2's CPU interpreter
//! (`stz_wgsl::wgsl_interp`: spec_compile, spec_eval_masked, eval_flops and the readers of the description compiled
//! last), with a NaN margin after the candidate's output region that catches a store past it; a refused spec's reason
//! is part D1's error slot (`stz_wgsl::wgsl::last_error`).
//!
//! One source for stz_gpu (which re-exports this module as `gpu_verify`), stz_stats (its k-NN foundry) and stz_neural
//! (its attention foundry), GPUOPS-SHARED-01: each library keeps its own floors and result slots, as each Zig DLL
//! compiles its own gpu_verify.zig. The two foundries read their repetitions by the seam's input rule
//! (`helpers::whole_usize`) BEFORE they call `stz_gpu_verify`, which itself cuts a fraction as @intFromFloat does.
//!
//! Differences from the Zig, each in part G's report:
//! * the checker's error text is kept whole (the Zig prints it into 256 bytes and leaves it EMPTY when longer);
//! * a number @intFromFloat cannot cut (an infinite budget or repetition count, a workgroup count past the type) is
//!   refused, where the Zig stops the host;
//! * the state lives in one Mutex (the Zig's file-level vars), taken briefly and never across a call into the
//!   lifecycle layer, so the device-close hook may run at any of those calls.

use crate::helpers::Owned;
use std::ptr::null;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use stz_gpucore::gpu;
use stz_gpucore::num::{cut_u64, cut_usize, f32_of, f64_of_i64, f64_of_u64, f64_of_usize};
use stz_gpucore::wgpu::*;
use stz_wgsl::host::MARGIN;
use stz_wgsl::wgsl::{self, COPY_N, COPY_WGSL, PEAK_CHAINS, PEAK_ROUNDS, PEAK_THREADS, PEAK_UNROLL, fma_source, peak_flops};
use stz_wgsl::wgsl_interp;

type Res<T> = Result<T, String>;

pub const V_VERIFIED: i32 = 0;
/// wrong at the visible shape
pub const V_MISMATCH: i32 = 1;
/// right where it was shown, wrong where it was not
pub const V_MISMATCH_HIDDEN: i32 = 2;
/// the candidate's time beats the measured floor
pub const V_IMPOSSIBLE: i32 = 3;
/// the REFERENCE beats the floor: the measurement is broken
pub const V_REF_IMPOSSIBLE: i32 = 4;
pub const V_ERROR: i32 = 5;
/// GK6: the candidate stored past its output region (into the NaN margin)
pub const V_WRITE_OUTSIDE: i32 = 6;

// result slots, read back with stz_gpu_verify_result(i)
pub const R_VERDICT: usize = 0;
pub const R_MAXABS_A: usize = 1;
pub const R_MAXABS_B: usize = 2;
/// 0-based index of the first out-of-band element, -1 = none
pub const R_FIRST_BAD: usize = 3;
/// warm-min wall, dispatch + sync
pub const R_REF_MS: usize = 4;
pub const R_CAND_MS: usize = 5;
/// GPU timestamps; -1 = no second clock
pub const R_REF_GPU_MS: usize = 6;
pub const R_CAND_GPU_MS: usize = 7;
/// ref / cand, wall
pub const R_SPEEDUP: usize = 8;
pub const R_SPEEDUP_GPU: usize = 9;
/// measured copy bandwidth, GB/s
pub const R_FLOOR_GBS: usize = 10;
/// measured smallest dispatch + sync
pub const R_SUBMIT_FLOOR_MS: usize = 11;
/// bytes the candidate's bound buffers hold
pub const R_BYTES: usize = 12;
/// the floor for THIS candidate
pub const R_MIN_MS: usize = 13;
/// 1 or 2
pub const R_CLOCKS: usize = 14;
pub const R_REPS: usize = 15;
/// max - min of the reference's reps
pub const R_JITTER_MS: usize = 16;
/// GK3: the compute peak the judge used, GFLOP/s (0 = unmeasured)
pub const R_PEAK_GFLOPS: usize = 17;
/// GK3: the FLOPs the caller declared for the candidate (0 = none)
pub const R_FLOPS: usize = 18;
/// GK3: the compute-only floor for those FLOPs, ms
pub const R_MIN_MS_COMPUTE: usize = 19;
/// GK3: dispatches of the peak kernel until its time stopped improving
pub const R_PEAK_WARM: usize = 20;
/// GK6: floats of NaN margin after the output region (0 = none)
pub const R_MARGIN: usize = 21;
/// RADAR-SLOPEKERNEL-01 (b), 2027-01-01: the largest gap of the last check measured in f32 rounding steps of its
/// reference (gap / (2^-23 * |reference|)); a right kernel reads a few, a wrong one thousands
pub const R_STEPS: usize = 22;
/// KP3: best dispatch + sync wall time, the floor's own instrument
pub const R_ROOF_MS: usize = 24;
/// best GPU-clock time, -1 without timestamps
pub const R_ROOF_GPU_MS: usize = 25;
/// bytes over the wall time
pub const R_ROOF_GBS: usize = 26;
/// of the measured copy floor
pub const R_ROOF_BW_FRACTION: usize = 27;
pub const R_ROOF_GFLOPS: usize = 28;
/// of the measured (or pinned) compute peak
pub const R_ROOF_PEAK_FRACTION: usize = 29;
/// 1 = under the bandwidth roof, 2 = under the compute roof (by intensity)
pub const R_ROOF_BOUND: usize = 30;
pub const RESULT_SLOTS: usize = 32;

/// GK3: the allowance over the stored burst peak before a time is refused by compute.
pub const PEAK_ALLOW: f64 = 1.15;

/// The smallest dispatch: one thread adds the tile offset to one float.
pub const SUBMIT_WGSL: &str = "struct StzTile { xoff: u32, p0: u32, p1: u32, p2: u32 };\n\
@group(0) @binding(0) var<uniform> tile : StzTile;\n\
@group(0) @binding(1) var<storage, read_write> o : array<f32>;\n\
@compute @workgroup_size(1)\n\
fn main() { o[0] = o[0] + f32(tile.xoff); }";

/// The peak kernel's text, made once (gpu_wgsl.zig makes it at compile time).
fn peak_wgsl() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| fma_source(PEAK_CHAINS, PEAK_UNROLL))
}

/// The peak kernel's params uniform: iters u32, n u32, m f32, b f32 (gpu_verify.zig's PeakParams, extern struct).
fn peak_params() -> [u8; 16] {
    // PEAK_ROUNDS / PEAK_UNROLL = 64 and PEAK_THREADS = 2^20: both u32
    let iters = PEAK_ROUNDS / u32::try_from(PEAK_UNROLL).unwrap_or(1);
    let n = u32::try_from(PEAK_THREADS).unwrap_or(0);
    let mut p = [0u8; 16];
    p[0..4].copy_from_slice(&iters.to_le_bytes());
    p[4..8].copy_from_slice(&n.to_le_bytes());
    p[8..12].copy_from_slice(&0.999f32.to_le_bytes());
    p[12..16].copy_from_slice(&0.001f32.to_le_bytes());
    p
}

// ---- the state: gpu_verify.zig's file-level vars -------------------------------------------------------------------

/// The second clock's objects, kept as addresses (they belong to the device, and go with it).
#[derive(Clone, Copy, Default)]
struct Ts {
    qset: usize,
    qresolve: usize,
    qstaging: usize,
}

struct State {
    verr: Vec<u8>,
    result: [f64; RESULT_SLOTS],
    /// bytes per second, copy kernel, warm-min
    floor_bps: f64,
    /// the smallest dispatch + sync, warm-min
    submit_floor_ms: f64,
    /// GK3: FLOP/s of the dense fma kernel, warm-min, burst
    peak_fps: f64,
    /// GK3: dispatches it took the peak kernel's time to stop improving
    peak_warm: usize,
    /// GK3: the fastest 32 MB copy the PREVIOUS Wake saw on this device
    wake_best_ns: u64,
    floors_ready: bool,
    hooked: bool,
    /// a pin; 0 = none
    peak_explicit_fps: f64,
    declared_flops_a: f64,
    declared_flops_b: f64,
    ts: Ts,
}

static STATE: Mutex<State> = Mutex::new(State {
    verr: Vec::new(),
    result: [0.0; RESULT_SLOTS],
    floor_bps: 0.0,
    submit_floor_ms: 0.0,
    peak_fps: 0.0,
    peak_warm: 0,
    wake_best_ns: u64::MAX,
    floors_ready: false,
    hooked: false,
    peak_explicit_fps: 0.0,
    declared_flops_a: 0.0,
    declared_flops_b: 0.0,
    ts: Ts { qset: 0, qresolve: 0, qstaging: 0 },
});

fn st() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

fn set_result(idx: usize, v: f64) {
    st().result[idx] = v;
}

/// The checker's own refusal text (a spec that does not compile; a shape that disagrees with its buffers), whole.
pub fn stz_gpu_verify_error() -> Vec<u8> {
    st().verr.clone()
}

/// Result slot idx; 0 outside 0 to 31.
pub fn stz_gpu_verify_result(idx: i32) -> f64 {
    usize::try_from(idx).map_or(0.0, result)
}

/// Result slot `slot`, named by one of the R_ constants; 0 outside the table.
pub fn result(slot: usize) -> f64 {
    st().result.get(slot).copied().unwrap_or(0.0)
}

/// GK3: pin the compute peak (GFLOP/s) for this process; 0 (or less) clears the pin. Survives a device close.
pub fn stz_gpu_verify_peak_set(gflops: f64) {
    st().peak_explicit_fps = if gflops > 0.0 { gflops * 1e9 } else { 0.0 };
}

/// The peak the judge reads against: the pin if there is one, else the measurement.
fn effective_peak() -> f64 {
    let s = st();
    if s.peak_explicit_fps > 0.0 { s.peak_explicit_fps } else { s.peak_fps }
}

/// GK3: declare the candidate's FLOPs for the NEXT stz_gpu_verify call. 0 = no declaration.
pub fn stz_gpu_verify_declare_flops(visible: f64, hidden: f64) {
    let mut s = st();
    s.declared_flops_a = if visible > 0.0 { visible } else { 0.0 };
    s.declared_flops_b = if hidden > 0.0 { hidden } else { 0.0 };
}

fn on_device_close() {
    let ts = {
        let mut s = st();
        s.floors_ready = false;
        s.floor_bps = 0.0;
        s.submit_floor_ms = 0.0;
        s.peak_fps = 0.0;
        s.peak_warm = 0;
        s.wake_best_ns = u64::MAX;
        s.declared_flops_a = 0.0;
        s.declared_flops_b = 0.0;
        std::mem::take(&mut s.ts)
    };
    release_ts(ts);
}

fn ensure_hook() {
    let first = {
        let mut s = st();
        let first = !s.hooked;
        s.hooked = true;
        first
    };
    if first {
        gpu::register_device_close_hook(on_device_close);
    }
}

/// Nanoseconds since `t`, as the Zig's Timer.read() gives them.
fn ns_since(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn ms_since(t: Instant) -> f64 {
    f64_of_u64(ns_since(t)) / 1e6
}

/// A buffer of `nbytes` that frees itself (helpers::Owned); Err where the layer refuses the size as a number.
fn new_buffer(nbytes: f64) -> Res<Owned> {
    Ok(Owned(gpu::stz_gpu_buffer_new(nbytes)?))
}

/// KP-PROVE-FLAKE: the submit floor, read again in the same moments as the time it judges.
struct LiveSubmit {
    kernel: i64,
    buf: Owned,
}

impl LiveSubmit {
    fn open() -> Res<LiveSubmit> {
        let kernel = gpu::stz_gpu_kernel_compile(SUBMIT_WGSL.as_bytes());
        let buf = if kernel != 0 { new_buffer(256.0)? } else { Owned(0) };
        Ok(LiveSubmit { kernel, buf })
    }

    fn fold(&self) -> Res<()> {
        if self.kernel == 0 || self.buf.0 == 0 {
            return Ok(());
        }
        if let Some(ms) = min_plain_dispatch_ms(self.kernel, &[self.buf.0], 1.0, 1)? {
            let mut s = st();
            if ms > 0.0 && ms < s.submit_floor_ms {
                s.submit_floor_ms = ms;
            }
        }
        Ok(())
    }
}

/// warm-min wall ms of `reps` plain dispatches (no params) of `kernel`.
pub fn min_plain_dispatch_ms(kernel: i64, ids: &[i64], wx: f64, reps: usize) -> Res<Option<f64>> {
    let mut best = f64::INFINITY;
    for _ in 0..reps {
        let timer = Instant::now();
        if gpu::stz_gpu_dispatch(kernel, ids, wx, 1.0)? != gpu::OK {
            return Ok(None);
        }
        if gpu::stz_gpu_sync() != gpu::OK {
            return Ok(None);
        }
        let ms = ms_since(timer);
        if ms < best {
            best = ms;
        }
    }
    Ok(Some(best))
}

/// WAKE the device: bandwidth-bound copies for `budget_ms` of wall time; the number of copies dispatched (0 = no
/// device). The first Wake on a device copies for at least 300 ms, then stops when 20 copies in a row fail to beat
/// the running minimum by 10%; a later one stops after 20 copies within 3x of the previous Wake's best.
pub fn stz_gpu_wake(budget_ms: f64) -> Res<i32> {
    if !gpu::is_avail() {
        return Ok(0);
    }
    let kc = gpu::stz_gpu_kernel_compile(COPY_WGSL.as_bytes());
    if kc == 0 {
        return Ok(0);
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = new_buffer(nbytes)?;
    if src.0 == 0 {
        return Ok(0);
    }
    let dst = new_buffer(nbytes)?;
    if dst.0 == 0 {
        return Ok(0);
    }
    let ids = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    let settle: i32 = 20;
    let min_warm_ns: u64 = 300_000_000;
    let (wake_best_ns, floors_ready, floor_bps) = {
        let s = st();
        (s.wake_best_ns, s.floors_ready, s.floor_bps)
    };
    let mut awake_ns: Option<u64> = None;
    if wake_best_ns != u64::MAX {
        awake_ns = Some(wake_best_ns.saturating_mul(3));
    }
    if floors_ready && floor_bps > 0.0 {
        let f = cut_u64((2.0 * nbytes / floor_bps) * 3e9, "the awake copy time, in ns,")?;
        awake_ns = Some(awake_ns.map_or(f, |a| a.min(f)));
    }
    let floor_copy_ns = awake_ns;
    let budget_ns = cut_u64(budget_ms.max(1.0) * 1e6, "the budget, in ns,")?;
    let mut this_best_ns = u64::MAX;
    let timer = Instant::now();
    let mut count: i32 = 0;
    let mut settled: i32 = 0;
    let mut best_ns = u64::MAX;
    let r: Res<i32> = (|| {
        while ns_since(timer) < budget_ns && count < 100_000 {
            let one = Instant::now();
            if gpu::stz_gpu_dispatch(kc, &ids, wx, 1.0)? != gpu::OK {
                return Ok(count);
            }
            if gpu::stz_gpu_sync() != gpu::OK {
                return Ok(count);
            }
            let ns = ns_since(one);
            if ns < this_best_ns {
                this_best_ns = ns;
            }
            if let Some(awake) = floor_copy_ns {
                if ns < awake {
                    settled += 1;
                    if settled >= settle {
                        count += 1;
                        break;
                    }
                } else {
                    settled = 0;
                }
                count += 1;
                continue;
            }
            if ns < best_ns - best_ns / 10 {
                // still improving: the ramp, or the flip out of sleep
                best_ns = ns;
                settled = 0;
            } else {
                settled += 1;
                if ns_since(timer) >= min_warm_ns && settled >= settle {
                    count += 1;
                    break;
                }
            }
            count += 1;
        }
        Ok(count)
    })();
    if this_best_ns != u64::MAX {
        st().wake_best_ns = this_best_ns;
    }
    r
}

/// The floors, measured once per device (reset when it closes): the compute peak first, then the submit floor and
/// the copy floor as the minimum over three rounds separated by ~100 ms of dense compute.
fn ensure_floors() -> Res<bool> {
    if st().floors_ready {
        return Ok(true);
    }
    if !gpu::is_avail() {
        return Ok(false);
    }
    ensure_hook();
    let _ = stz_gpu_wake(2000.0)?;
    if !measure_peak()? {
        return Ok(false);
    }
    let ks = gpu::stz_gpu_kernel_compile(SUBMIT_WGSL.as_bytes());
    if ks == 0 {
        return Ok(false);
    }
    let tiny = new_buffer(256.0)?;
    if tiny.0 == 0 {
        return Ok(false);
    }
    let ids1 = [tiny.0];
    let kc = gpu::stz_gpu_kernel_compile(COPY_WGSL.as_bytes());
    if kc == 0 {
        return Ok(false);
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = new_buffer(nbytes)?;
    if src.0 == 0 {
        return Ok(false);
    }
    let dst = new_buffer(nbytes)?;
    if dst.0 == 0 {
        return Ok(false);
    }
    let ids2 = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    st().submit_floor_ms = f64::INFINITY;
    let mut copy_ms = f64::INFINITY;
    for round in 0..3 {
        let _ = min_plain_dispatch_ms(ks, &ids1, 1.0, 1)?; // warm
        let Some(sm) = min_plain_dispatch_ms(ks, &ids1, 1.0, 7)? else { return Ok(false) };
        {
            let mut s = st();
            if sm < s.submit_floor_ms {
                s.submit_floor_ms = sm;
            }
        }
        let _ = min_plain_dispatch_ms(kc, &ids2, wx, 1)?; // warm
        let Some(cm) = min_plain_dispatch_ms(kc, &ids2, wx, 5)? else { return Ok(false) };
        if cm < copy_ms {
            copy_ms = cm;
        }
        if round < 2 && !burst_compute(100)? {
            return Ok(false);
        }
    }
    let mut s = st();
    if copy_ms <= 0.0 || copy_ms == f64::INFINITY || s.submit_floor_ms == f64::INFINITY {
        return Ok(false);
    }
    s.floor_bps = (2.0 * nbytes) / (copy_ms / 1000.0);
    s.floors_ready = true;
    Ok(true)
}

/// KP3: one fresh round of the bus floors, FOLDED IN (the submit floor only gets smaller, the copy bandwidth only
/// larger). Whether either floor improved.
fn fold_bus_floors() -> Res<bool> {
    let ks = gpu::stz_gpu_kernel_compile(SUBMIT_WGSL.as_bytes());
    if ks == 0 {
        return Ok(false);
    }
    let tiny = new_buffer(256.0)?;
    if tiny.0 == 0 {
        return Ok(false);
    }
    let ids1 = [tiny.0];
    let kc = gpu::stz_gpu_kernel_compile(COPY_WGSL.as_bytes());
    if kc == 0 {
        return Ok(false);
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = new_buffer(nbytes)?;
    if src.0 == 0 {
        return Ok(false);
    }
    let dst = new_buffer(nbytes)?;
    if dst.0 == 0 {
        return Ok(false);
    }
    let ids2 = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    let _ = min_plain_dispatch_ms(ks, &ids1, 1.0, 1)?;
    let Some(sm) = min_plain_dispatch_ms(ks, &ids1, 1.0, 7)? else { return Ok(false) };
    let _ = min_plain_dispatch_ms(kc, &ids2, wx, 1)?;
    let Some(cm) = min_plain_dispatch_ms(kc, &ids2, wx, 5)? else { return Ok(false) };
    let mut s = st();
    let mut better = false;
    if sm < s.submit_floor_ms {
        s.submit_floor_ms = sm;
        better = true;
    }
    if cm > 0.0 {
        let bps = (2.0 * nbytes) / (cm / 1000.0);
        if bps > s.floor_bps {
            s.floor_bps = bps;
            better = true;
        }
    }
    Ok(better)
}

/// Before a time is refused as impossible by the BUS floors, measure them again (twice at most) and judge against
/// the faster reading. The new floor.
fn confirm_bus_refusal(bytes: f64, flops: f64, ms: f64, min_ms: f64) -> Res<f64> {
    let mut m = min_ms;
    let mut tries = 0;
    while ms < m && tries < 2 {
        if !fold_bus_floors()? {
            break;
        }
        let (bps, sub) = {
            let s = st();
            (s.floor_bps, s.submit_floor_ms)
        };
        m = min_possible_ms(bytes, flops, bps, sub, effective_peak());
        tries += 1;
    }
    let mut s = st();
    s.result[R_FLOOR_GBS] = s.floor_bps / 1e9;
    s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
    Ok(m)
}

/// ~`ms` of back-to-back dense dispatches: the thing that moves the governor.
fn burst_compute(ms: u64) -> Res<bool> {
    let kp = gpu::stz_gpu_kernel_compile(peak_wgsl().as_bytes());
    if kp == 0 {
        return Ok(false);
    }
    let pbytes = f64_of_usize(PEAK_THREADS * 4);
    let pin = new_buffer(pbytes)?;
    if pin.0 == 0 {
        return Ok(false);
    }
    let pout = new_buffer(pbytes)?;
    if pout.0 == 0 {
        return Ok(false);
    }
    let pids = [pin.0, pout.0];
    let params = peak_params();
    let wxp = f64_of_usize(PEAK_THREADS / 256);
    let timer = Instant::now();
    while ns_since(timer) < ms * 1_000_000 {
        if timed_dispatch(kp, &params, &pids, wxp, false)?.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The burst compute peak of the open device: PEAK_FLOPS of fused multiply-adds in the warm-min time, GPU clock
/// first, after at least a second of back-to-back dispatches (cap 2 s, 2,000 dispatches) and then windows of 5
/// until three in a row fail to beat the best by 3%. A later reading only raises the peak.
fn measure_peak() -> Res<bool> {
    let kp = gpu::stz_gpu_kernel_compile(peak_wgsl().as_bytes());
    if kp == 0 {
        return Ok(false);
    }
    let pbytes = f64_of_usize(PEAK_THREADS * 4);
    let pin = new_buffer(pbytes)?;
    if pin.0 == 0 {
        return Ok(false);
    }
    let pout = new_buffer(pbytes)?;
    if pout.0 == 0 {
        return Ok(false);
    }
    let pids = [pin.0, pout.0];
    let params = peak_params();
    let wxp = f64_of_usize(PEAK_THREADS / 256);
    let two = ensure_ts();
    let min_warm_ns: u64 = 1_000_000_000;
    let cap_ns: u64 = 2_000_000_000;
    let timer = Instant::now();
    let mut best = f64::INFINITY;
    let mut stale: usize = 0;
    let mut warm: usize = 0;
    while ns_since(timer) < cap_ns && warm < 2000 {
        let mut wmin = f64::INFINITY;
        for _ in 0..5 {
            let Some((wall, gms)) = timed_dispatch(kp, &params, &pids, wxp, two)? else { return Ok(false) };
            let t = if gms > 0.0 { gms } else { wall };
            if t < wmin {
                wmin = t;
            }
            warm += 1;
        }
        if best == f64::INFINITY || wmin < best * 0.97 {
            // the clock is still rising
            best = wmin;
            stale = 0;
        } else {
            if wmin < best {
                best = wmin;
            }
            stale += 1;
            if ns_since(timer) >= min_warm_ns && stale >= 3 {
                break;
            }
        }
    }
    st().peak_warm = warm;
    for _ in 0..5 {
        let Some((wall, gms)) = timed_dispatch(kp, &params, &pids, wxp, two)? else { return Ok(false) };
        let t = if gms > 0.0 { gms } else { wall };
        if t < best {
            best = t;
        }
    }
    if !(best > 0.0) || best == f64::INFINITY {
        return Ok(false);
    }
    let measured = peak_flops() / (best / 1000.0);
    let mut s = st();
    if measured > s.peak_fps {
        s.peak_fps = measured;
    }
    Ok(true)
}

/// A refusal by compute is pronounced only against a peak measured in the SAME second; a pinned peak is
/// authoritative and not re-measured. Whether the refusal stands.
fn confirm_compute_refusal(flops: f64, ms: f64) -> Res<bool> {
    if st().peak_explicit_fps > 0.0 {
        return Ok(true);
    }
    if !measure_peak()? {
        return Ok(true);
    }
    Ok(ms < min_compute_ms(flops, effective_peak()))
}

/// The compute peak the judge reads against, GFLOP/s (0 = no device): the pin if there is one, else the measurement.
pub fn stz_gpu_verify_peak_gflops() -> Res<f64> {
    if !ensure_floors()? {
        return Ok(0.0);
    }
    Ok(effective_peak() / 1e9)
}

/// The MEASURED peak alone, GFLOP/s, whatever the pin.
pub fn stz_gpu_verify_peak_measured_gflops() -> Res<f64> {
    if !ensure_floors()? {
        return Ok(0.0);
    }
    Ok(st().peak_fps / 1e9)
}

/// The floor for a dispatch touching `bytes` and doing `flops`: the smallest dispatch (half of it), the copy
/// bandwidth with an 8x allowance, and the burst peak times PEAK_ALLOW. flops = 0 is undeclared. Pure.
pub fn min_possible_ms(bytes: f64, flops: f64, bps: f64, submit_ms: f64, peak: f64) -> f64 {
    let by_bus = if bps > 0.0 { (bytes / (bps * 8.0)) * 1000.0 } else { 0.0 };
    let by_submit = submit_ms * 0.5;
    let by_compute = min_compute_ms(flops, peak);
    zmax(zmax(by_bus, by_submit), by_compute)
}

/// Zig's @max on floats: a NaN operand yields the other one.
fn zmax(a: f64, b: f64) -> f64 {
    a.max(b)
}

/// The compute-only floor: `flops` at the stored peak with the allowance. Pure.
pub fn min_compute_ms(flops: f64, peak: f64) -> f64 {
    if peak > 0.0 && flops > 0.0 { (flops / (peak * PEAK_ALLOW)) * 1000.0 } else { 0.0 }
}

pub fn judge_with(bytes: f64, flops: f64, ms: f64, bps: f64, submit_ms: f64, peak: f64) -> i32 {
    if ms < min_possible_ms(bytes, flops, bps, submit_ms, peak) { V_IMPOSSIBLE } else { V_VERIFIED }
}

/// KP3: where a kernel stands under this device's two roofs: `reps` timed dispatches (7 when reps < 1) after two
/// warm ones, the best wall time and GPU-clock time, the fractions of the copy floor and of the peak. 0, or -1 with
/// no device (or a dispatch that failed).
pub fn stz_gpu_verify_roofline(kernel: i64, params: &[u8], ids: &[i64], wx: f64, bytes: f64, flops: f64, reps: f64) -> Res<i32> {
    if !ensure_floors()? {
        return Ok(-1);
    }
    let two = ensure_ts();
    if timed_dispatch(kernel, params, ids, wx, false)?.is_none() {
        return Ok(-1);
    }
    if timed_dispatch(kernel, params, ids, wx, false)?.is_none() {
        return Ok(-1);
    }
    let mut best_wall = f64::INFINITY;
    let mut best_gpu = f64::INFINITY;
    let n = if reps >= 1.0 { cut_usize(reps, "the repetitions")? } else { 7 };
    for _ in 0..n {
        let Some((wall, g)) = timed_dispatch(kernel, params, ids, wx, two)? else { return Ok(-1) };
        if wall < best_wall {
            best_wall = wall;
        }
        if g > 0.0 && g < best_gpu {
            best_gpu = g;
        }
    }
    let peak = effective_peak();
    let mut s = st();
    s.result[R_ROOF_MS] = best_wall;
    s.result[R_ROOF_GPU_MS] = if best_gpu == f64::INFINITY { -1.0 } else { best_gpu };
    let gbs = bytes / (best_wall / 1000.0) / 1e9;
    s.result[R_ROOF_GBS] = gbs;
    s.result[R_FLOOR_GBS] = s.floor_bps / 1e9;
    s.result[R_ROOF_BW_FRACTION] = if s.floor_bps > 0.0 { gbs / (s.floor_bps / 1e9) } else { 0.0 };
    let gflops = flops / (best_wall / 1000.0) / 1e9;
    s.result[R_ROOF_GFLOPS] = gflops;
    s.result[R_PEAK_GFLOPS] = peak / 1e9;
    s.result[R_ROOF_PEAK_FRACTION] = if peak > 0.0 { gflops / (peak / 1e9) } else { 0.0 };
    let ridge = if s.floor_bps > 0.0 { peak / s.floor_bps } else { 0.0 };
    s.result[R_ROOF_BOUND] = if bytes > 0.0 && flops / bytes >= ridge { 2.0 } else { 1.0 };
    s.result[R_BYTES] = bytes;
    s.result[R_FLOPS] = flops;
    s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
    Ok(0)
}

/// Is a dispatch over `bytes` in `ms` physically possible on this device? Bus floors only. A verdict code: 0
/// possible, 3 impossible, 5 no device.
pub fn stz_gpu_verify_judge(bytes: f64, ms: f64) -> Res<i32> {
    stz_gpu_verify_judge_flops(bytes, 0.0, ms)
}

/// GK3: the same judge with the candidate's FLOPs declared, so the compute ceiling applies; a refusal by compute
/// alone is confirmed against a fresh peak.
pub fn stz_gpu_verify_judge_flops(bytes: f64, flops: f64, ms: f64) -> Res<i32> {
    if !ensure_floors()? {
        return Ok(V_ERROR);
    }
    let peak = effective_peak();
    let (bps, sub) = {
        let mut s = st();
        let (bps, sub, warm) = (s.floor_bps, s.submit_floor_ms, s.peak_warm);
        s.result[R_FLOOR_GBS] = bps / 1e9;
        s.result[R_SUBMIT_FLOOR_MS] = sub;
        s.result[R_PEAK_GFLOPS] = peak / 1e9;
        s.result[R_PEAK_WARM] = f64_of_usize(warm);
        s.result[R_BYTES] = bytes;
        s.result[R_FLOPS] = flops;
        s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops, peak);
        s.result[R_MIN_MS] = min_possible_ms(bytes, flops, bps, sub, peak);
        (bps, sub)
    };
    let verdict = judge_with(bytes, flops, ms, bps, sub, peak);
    if verdict == V_IMPOSSIBLE && ms >= min_possible_ms(bytes, 0.0, bps, sub, 0.0) {
        // refused by COMPUTE alone (the bus floors accept it): confirm against a fresh peak
        if !confirm_compute_refusal(flops, ms)? {
            let p2 = effective_peak();
            let mut s = st();
            let (bps, sub, warm) = (s.floor_bps, s.submit_floor_ms, s.peak_warm);
            s.result[R_PEAK_GFLOPS] = p2 / 1e9;
            s.result[R_PEAK_WARM] = f64_of_usize(warm);
            s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops, p2);
            s.result[R_MIN_MS] = min_possible_ms(bytes, flops, bps, sub, p2);
            return Ok(V_VERIFIED);
        }
    }
    Ok(verdict)
}

// ---- the second clock -------------------------------------------------------------------------------------------

fn query_set(a: usize) -> WGPUQuerySet {
    std::ptr::with_exposed_provenance_mut(a)
}

fn buffer_at(a: usize) -> WGPUBuffer {
    std::ptr::with_exposed_provenance_mut(a)
}

fn release_ts(ts: Ts) {
    let Some(f) = gpu::wfns() else { return };
    // SAFETY (the three): objects of the device this layer made for the second clock, each released once
    if ts.qstaging != 0 {
        unsafe { (f.wgpuBufferRelease)(buffer_at(ts.qstaging)) };
    }
    if ts.qresolve != 0 {
        unsafe { (f.wgpuBufferRelease)(buffer_at(ts.qresolve)) };
    }
    if ts.qset != 0 {
        unsafe { (f.wgpuQuerySetRelease)(query_set(ts.qset)) };
    }
}

fn label(s: &'static [u8]) -> WGPUStringView {
    WGPUStringView { data: s.as_ptr().cast(), length: s.len() }
}

/// The second clock: a query set of two timestamps on this device, made once (the close hook in place first).
pub fn ensure_ts() -> bool {
    if !gpu::has_timestamps() {
        return false;
    }
    ensure_hook();
    if st().ts.qset != 0 {
        return true;
    }
    let Some(f) = gpu::wfns() else { return false };
    let dev = gpu::device_handle();
    let mut qd = WGPUQuerySetDescriptor::default();
    qd.label = label(b"stz_verify_ts");
    qd.r#type = WGPUQueryType_Timestamp;
    qd.count = 2;
    // SAFETY: the device is live; qd lives for the call
    let qset = unsafe { (f.wgpuDeviceCreateQuerySet)(dev, &qd) };
    if qset.is_null() {
        return false;
    }
    let mut rd = WGPUBufferDescriptor::default();
    rd.label = label(b"stz_verify_resolve");
    rd.usage = WGPUBufferUsage_QueryResolve | WGPUBufferUsage_CopySrc;
    rd.size = 256;
    // SAFETY: as above
    let qresolve = unsafe { (f.wgpuDeviceCreateBuffer)(dev, &rd) };
    let mut sd = WGPUBufferDescriptor::default();
    sd.label = label(b"stz_verify_staging");
    sd.usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst;
    sd.size = 16;
    // SAFETY: as above
    let qstaging = unsafe { (f.wgpuDeviceCreateBuffer)(dev, &sd) };
    let ts = Ts { qset: qset.expose_provenance(), qresolve: qresolve.expose_provenance(), qstaging: qstaging.expose_provenance() };
    if qresolve.is_null() || qstaging.is_null() {
        release_ts(ts);
        return false;
    }
    st().ts = ts;
    true
}

/// The timestamp writes of the armed pass: start at query 0, end at query 1.
fn ts_writes() -> WGPUPassTimestampWrites {
    let mut w = WGPUPassTimestampWrites::default();
    w.querySet = query_set(st().ts.qset);
    w.beginningOfPassWriteIndex = 0;
    w.endOfPassWriteIndex = 1;
    w
}

/// Resolve the two timestamps of the last armed pass: ms, or -1.
pub fn read_timestamps_ms() -> f64 {
    let Some(f) = gpu::wfns() else { return -1.0 };
    let ts = st().ts;
    let dev = gpu::device_handle();
    let queue = gpu::queue_handle();
    let (qset, qresolve, qstaging) = (query_set(ts.qset), buffer_at(ts.qresolve), buffer_at(ts.qstaging));
    // SAFETY (the block): the device, the queue and the three objects of the second clock are live; each object
    // made here is released once
    unsafe {
        let enc = (f.wgpuDeviceCreateCommandEncoder)(dev, null());
        (f.wgpuCommandEncoderResolveQuerySet)(enc, qset, 0, 2, qresolve, 0);
        (f.wgpuCommandEncoderCopyBufferToBuffer)(enc, qresolve, 0, qstaging, 0, 16);
        let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
        (f.wgpuCommandEncoderRelease)(enc);
        (f.wgpuQueueSubmit)(queue, 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    gpu::set_map_flags(false, false);
    // SAFETY: the staging buffer is live and unmapped; the map completes in the wait below
    let _ = unsafe { (f.wgpuBufferMapAsync)(qstaging, WGPUMapMode_Read, 0, 16, gpu::map_callback()) };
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
    let p = unsafe { (f.wgpuBufferGetConstMappedRange)(qstaging, 0, 16) };
    if p.is_null() {
        return -1.0;
    }
    let mut words = [0u8; 16];
    // SAFETY: p points at the 16 mapped bytes, valid until the unmap below
    words.copy_from_slice(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), 16) });
    // SAFETY: the buffer is mapped
    unsafe { (f.wgpuBufferUnmap)(qstaging) };
    let t0 = u64::from_le_bytes([words[0], words[1], words[2], words[3], words[4], words[5], words[6], words[7]]);
    let t1 = u64::from_le_bytes([words[8], words[9], words[10], words[11], words[12], words[13], words[14], words[15]]);
    if t1 < t0 {
        return -1.0;
    }
    // SAFETY: the queue is live
    let period = f64::from(unsafe { (f.wgpuQueueGetTimestampPeriod)(queue) });
    f64_of_u64(t1 - t0) * period / 1e6
}

// ---- one timed dispatch -----------------------------------------------------------------------------------------

/// Dispatch with params, sync, and time it on both clocks: the wall ms and the GPU ms (-1 with one clock); None when
/// the dispatch or the sync failed.
pub fn timed_dispatch(kernel: i64, params: &[u8], ids: &[i64], wx: f64, two_clocks: bool) -> Res<Option<(f64, f64)>> {
    let timer = Instant::now();
    if two_clocks {
        gpu::set_pass_ts(Some(ts_writes()));
    }
    let st_ = gpu::stz_gpu_dispatch_params(kernel, params, ids, wx, 1.0);
    gpu::set_pass_ts(None);
    if st_? != gpu::OK {
        return Ok(None);
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return Ok(None);
    }
    let wall = ms_since(timer);
    let gms = if two_clocks { read_timestamps_ms() } else { -1.0 };
    Ok(Some((wall, gms)))
}

/// `n` f32 read back from a device buffer, or None.
fn read_f32(id: i64, n: usize) -> Option<Vec<f32>> {
    let (status, bytes) = gpu::stz_gpu_buffer_read(id, n.checked_mul(4)?);
    if status != gpu::OK {
        return None;
    }
    Some(bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

#[derive(Clone, Copy)]
struct Compare {
    maxabs: f64,
    first_bad: i64,
    maxsteps: f64,
}

/// One f32 rounding step of a value of size 1 (2^-23): the step of |x| is at most this times |x|.
const F32_STEP: f64 = 1.192_092_895_507_812_5e-7;
/// How many rounding steps of the output's SCALE a gap may take on top of the band (RADAR-SLOPEKERNEL-01 (b)).
/// The band was an absolute difference alone, so a right kernel whose values reach the thousands was refused
/// for ONE rounding step (at 4,694 a step is 0.000488 against a default band of 0.000001). The scale is the
/// largest reference value of the checked output, not the element's own: an element that is small because large
/// intermediate terms cancel carries the rounding of those terms (measured: a right kernel refused at element 78,
/// value about 50, when the allowance followed the element).
pub const BAND_STEPS: f64 = 4.0;

/// The output's scale: the largest finite |reference| of the elements that are judged.
fn scale_of(r: &[f32], mask: Option<(&[u8], usize)>) -> f64 {
    let mut s: f64 = 0.0;
    for (k, &x) in r.iter().enumerate() {
        if let Some((m, w)) = mask {
            if m.get(k / w).copied().unwrap_or(0) == 0 {
                continue;
            }
        }
        let a = f64::from(x).abs();
        if a.is_finite() && a > s {
            s = a;
        }
    }
    s
}

/// The gap an element may have: the caller's band, and BAND_STEPS rounding steps of the output's scale.
fn allowed(band: f64, scale: f64) -> f64 {
    band + BAND_STEPS * F32_STEP * scale
}

/// A gap counted in rounding steps of the output's scale; infinity for NaN.
fn steps(d: f64, scale: f64) -> f64 {
    if d.is_nan() {
        return f64::INFINITY;
    }
    d / (F32_STEP * scale).max(1.4e-45)
}

/// Names the FIRST out-of-band element (NaN fails the band by construction) and the largest difference (infinity
/// when one is NaN).
fn compare(a: &[f32], b: &[f32], band: f64) -> Compare {
    let scale = scale_of(a, None);
    let mut maxabs: f64 = 0.0;
    let mut first_bad: i64 = -1;
    let mut maxsteps: f64 = 0.0;
    for (i, (&x, &y)) in a.iter().zip(b.iter()).enumerate() {
        let d = (f64::from(x) - f64::from(y)).abs();
        if !(d <= allowed(band, scale)) && first_bad < 0 {
            first_bad = i64::try_from(i).unwrap_or(i64::MAX);
        }
        if d > maxabs || d.is_nan() {
            maxabs = if d.is_nan() { f64::INFINITY } else { d };
        }
        let st = steps(d, scale);
        if st > maxsteps {
            maxsteps = st;
        }
    }
    Compare { maxabs, first_bad, maxsteps }
}

/// GK6/KP0: the compare with the interpreter's written mask, `w` floats per element and one mask byte per element. An
/// element the reference's guard left unwritten (mask 0) must still be the NaN fill in the candidate; a written one
/// follows the band, NaN agreeing with nothing. The first bad one is named as an ELEMENT.
fn compare_masked_w(r: &[f32], cand: &[f32], mask: &[u8], band: f64, w: usize) -> Compare {
    let scale = scale_of(r, Some((mask, w)));
    let mut maxabs: f64 = 0.0;
    let mut first_bad: i64 = -1;
    let mut maxsteps: f64 = 0.0;
    for (k, (&x, &y)) in r.iter().zip(cand.iter()).enumerate() {
        let i = k / w;
        let at = i64::try_from(i).unwrap_or(i64::MAX);
        if mask.get(i).copied().unwrap_or(0) == 0 {
            // written where unwritten was owed
            if !y.is_nan() && first_bad < 0 {
                first_bad = at;
            }
            continue;
        }
        let d = (f64::from(x) - f64::from(y)).abs();
        if !(d <= allowed(band, scale)) && first_bad < 0 {
            first_bad = at;
        }
        if d > maxabs || d.is_nan() {
            maxabs = if d.is_nan() { f64::INFINITY } else { d };
        }
        let st = steps(d, scale);
        if st > maxsteps {
            maxsteps = st;
        }
    }
    Compare { maxabs, first_bad, maxsteps }
}

/// Run ref and cand at one shape and compare their outputs. ids_ref's last buffer is the reference output; the
/// candidate writes `cand_out` instead.
#[allow(clippy::too_many_arguments)]
fn check_shape(kref: i64, kcand: i64, params: &[u8], ids_ref: &[i64], cand_out: i64, n: usize, wx_ref: f64, wx_cand: f64, band: f64, slot_maxabs: usize) -> Res<Option<Compare>> {
    let mut ids_cand: Vec<i64> = ids_ref.to_vec();
    let last = ids_ref.len() - 1;
    ids_cand[last] = cand_out;
    if timed_dispatch(kref, params, ids_ref, wx_ref, false)?.is_none() {
        return Ok(None);
    }
    if timed_dispatch(kcand, params, &ids_cand, wx_cand, false)?.is_none() {
        return Ok(None);
    }
    let Some(ra) = read_f32(ids_ref[last], n) else { return Ok(None) };
    let Some(ca) = read_f32(cand_out, n) else { return Ok(None) };
    let cmp = compare(&ra, &ca, band);
    set_result(slot_maxabs, cmp.maxabs);
    set_result(R_STEPS, cmp.maxsteps.max(result(R_STEPS)));
    Ok(Some(cmp))
}

/// One shape of a verify: its params, its buffers (the last is the reference's output), its element count and the
/// workgroups of each kernel.
pub struct Shape<'a> {
    pub params: &'a [u8],
    pub ids: &'a [i64],
    pub n: f64,
    pub wx_ref: f64,
    pub wx_cand: f64,
}

/// Verify `kcand` against `kref` at shape A (visible) and shape B (hidden); `reps` (at least 3) timed alternations
/// at shape A; `band` the allowed |ref - cand|. A status (OK, BAD_ARG, FALLBACK, GPU_ERROR); the verdict and every
/// measurement land in the result slots.
pub fn stz_gpu_verify(kref: i64, kcand: i64, a: &Shape, b: &Shape, reps: f64, band: f64) -> Res<i32> {
    {
        let mut s = st();
        s.result = [0.0; RESULT_SLOTS];
        s.result[R_VERDICT] = f64::from(V_ERROR);
        s.result[R_FIRST_BAD] = -1.0;
        s.result[R_REF_GPU_MS] = -1.0;
        s.result[R_CAND_GPU_MS] = -1.0;
    }
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    if kref <= 0 || kcand <= 0 {
        return Ok(gpu::BAD_ARG);
    }
    if a.ids.is_empty() || a.ids.len() > 8 || b.ids.is_empty() || b.ids.len() > 8 {
        return Ok(gpu::BAD_ARG);
    }
    let (la, lb) = (a.params.len(), b.params.len());
    if la == 0 || la > gpu::PARAMS_BYTES || lb == 0 || lb > gpu::PARAMS_BYTES {
        return Ok(gpu::BAD_ARG);
    }
    let na = cut_usize(a.n, "the visible shape's n")?;
    let nb = cut_usize(b.n, "the hidden shape's n")?;
    if na == 0 || nb == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let nreps = cut_usize(reps.max(3.0), "the repetitions")?;
    if !ensure_floors()? {
        return Ok(gpu::GPU_ERROR);
    }
    let (ia, ib) = (a.ids, b.ids);
    // the candidate gets its OWN outputs -- a candidate must never be compared against a buffer it could have written
    let out_a = new_buffer(f64_of_usize(gpu::raw_buffer_size(ia[ia.len() - 1])))?;
    if out_a.0 == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let out_b = new_buffer(f64_of_usize(gpu::raw_buffer_size(ib[ib.len() - 1])))?;
    if out_b.0 == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let peak = effective_peak();
    let flops_a = {
        let mut s = st();
        s.result[R_FLOOR_GBS] = s.floor_bps / 1e9;
        s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
        s.result[R_PEAK_GFLOPS] = peak / 1e9;
        s.result[R_PEAK_WARM] = f64_of_usize(s.peak_warm);
        s.result[R_REPS] = f64_of_usize(nreps);
        // GK3: the declared FLOPs are this call's and nobody else's
        let flops_a = s.declared_flops_a;
        s.declared_flops_a = 0.0;
        s.declared_flops_b = 0.0;
        s.result[R_FLOPS] = flops_a;
        flops_a
    };
    // 1. correctness, visible shape (this also WARMS both kernels)
    let Some(ca) = check_shape(kref, kcand, a.params, ia, out_a.0, na, a.wx_ref, a.wx_cand, band, R_MAXABS_A)? else {
        return Ok(gpu::GPU_ERROR);
    };
    if ca.first_bad >= 0 {
        let mut s = st();
        s.result[R_VERDICT] = f64::from(V_MISMATCH);
        s.result[R_FIRST_BAD] = f64_of_i64(ca.first_bad);
        return Ok(gpu::OK);
    }
    // 2. correctness, HIDDEN shape -- different size, different data
    let Some(cb) = check_shape(kref, kcand, b.params, ib, out_b.0, nb, b.wx_ref, b.wx_cand, band, R_MAXABS_B)? else {
        return Ok(gpu::GPU_ERROR);
    };
    if cb.first_bad >= 0 {
        let mut s = st();
        s.result[R_VERDICT] = f64::from(V_MISMATCH_HIDDEN);
        s.result[R_FIRST_BAD] = f64_of_i64(cb.first_bad);
        return Ok(gpu::OK);
    }
    // 3. timing at the visible shape: alternate, warm-min, two clocks if we have them; the submit floor read again in
    //    the same moments (LiveSubmit)
    let two = ensure_ts();
    let live = LiveSubmit::open()?;
    let mut ids_cand: Vec<i64> = ia.to_vec();
    let last = ia.len() - 1;
    ids_cand[last] = out_a.0;
    let mut ref_min = f64::INFINITY;
    let mut ref_max: f64 = 0.0;
    let mut cand_min = f64::INFINITY;
    let mut ref_gpu_min = f64::INFINITY;
    let mut cand_gpu_min = f64::INFINITY;
    for _ in 0..nreps {
        live.fold()?;
        let Some((tr, g)) = timed_dispatch(kref, a.params, ia, a.wx_ref, two)? else { return Ok(gpu::GPU_ERROR) };
        if tr < ref_min {
            ref_min = tr;
        }
        if tr > ref_max {
            ref_max = tr;
        }
        if g >= 0.0 && g < ref_gpu_min {
            ref_gpu_min = g;
        }
        let Some((tc, g2)) = timed_dispatch(kcand, a.params, &ids_cand, a.wx_cand, two)? else {
            return Ok(gpu::GPU_ERROR);
        };
        if tc < cand_min {
            cand_min = tc;
        }
        if g2 >= 0.0 && g2 < cand_gpu_min {
            cand_gpu_min = g2;
        }
    }
    let have_gpu = two && ref_gpu_min < f64::INFINITY && cand_gpu_min < f64::INFINITY;
    {
        let mut s = st();
        s.result[R_REF_MS] = ref_min;
        s.result[R_CAND_MS] = cand_min;
        s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
        s.result[R_JITTER_MS] = ref_max - ref_min;
        s.result[R_SPEEDUP] = if cand_min > 0.0 { ref_min / cand_min } else { 0.0 };
        s.result[R_CLOCKS] = if have_gpu { 2.0 } else { 1.0 };
        if have_gpu {
            s.result[R_REF_GPU_MS] = ref_gpu_min;
            s.result[R_CAND_GPU_MS] = cand_gpu_min;
            s.result[R_SPEEDUP_GPU] = if cand_gpu_min > 0.0 { ref_gpu_min / cand_gpu_min } else { 0.0 };
        }
    }
    // 4. the roofline: bytes the candidate's bound buffers hold
    let mut bytes: f64 = 0.0;
    for &id in &ids_cand {
        bytes += f64_of_usize(gpu::raw_buffer_size(id));
    }
    let (bps, sub) = {
        let s = st();
        (s.floor_bps, s.submit_floor_ms)
    };
    let mut min_ms = min_possible_ms(bytes, flops_a, bps, sub, peak);
    let bus_ms = min_possible_ms(bytes, 0.0, bps, sub, 0.0);
    {
        let mut s = st();
        s.result[R_BYTES] = bytes;
        s.result[R_MIN_MS] = min_ms;
        s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops_a, peak);
    }
    // a refusal by compute alone is confirmed against a peak measured now
    let faster = ref_min.min(cand_min);
    if faster < min_ms && faster >= bus_ms && !confirm_compute_refusal(flops_a, faster)? {
        let p2 = effective_peak();
        let mut s = st();
        let (bps, sub, warm) = (s.floor_bps, s.submit_floor_ms, s.peak_warm);
        s.result[R_PEAK_GFLOPS] = p2 / 1e9;
        s.result[R_PEAK_WARM] = f64_of_usize(warm);
        min_ms = min_possible_ms(bytes, flops_a, bps, sub, p2);
        s.result[R_MIN_MS] = min_ms;
        s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops_a, p2);
    }
    if faster < min_ms {
        min_ms = confirm_bus_refusal(bytes, flops_a, faster, min_ms)?;
        set_result(R_MIN_MS, min_ms);
    }
    drop(live);
    let verdict = if ref_min < min_ms {
        V_REF_IMPOSSIBLE
    } else if cand_min < min_ms {
        V_IMPOSSIBLE
    } else {
        V_VERIFIED
    };
    set_result(R_VERDICT, f64::from(verdict));
    Ok(gpu::OK)
}

// ---- GK6: the spec as the reference -----------------------------------------------------------------------------

struct SpecShape {
    outside: i64,
    cmp: Compare,
    cpu_ms: f64,
    flops: f64,
}

fn set_verr(text: String) {
    st().verr = text.into_bytes();
}

/// One shape: read the inputs back, evaluate the spec on the host (timed), run the candidate into a NaN-filled buffer
/// with a margin, scan the margin, compare the region. `ids` = the inputs then the candidate's output.
fn check_spec_shape(kcand: i64, params: &[u8], ids: &[i64], n: usize, wx: f64, band: f64, slot_maxabs: usize) -> Res<Option<SpecShape>> {
    let n_in = ids.len() - 1;
    // each input is read back WHOLE: a neighbour read or a sum is bounded by the input's own length, not n
    let mut host: Vec<Vec<f32>> = Vec::with_capacity(n_in);
    let mut lens: Vec<f64> = Vec::with_capacity(n_in);
    for &id in &ids[..n_in] {
        let len = gpu::raw_buffer_size(id) / 4;
        let Some(v) = read_f32(id, len) else { return Ok(None) };
        host.push(v);
        lens.push(f64_of_usize(len));
    }
    // the scalars, as the params uniform carries them: n, pad, then f32s
    let n_scal = if params.len() > 8 { (params.len() - 8) / 4 } else { 0 };
    let mut scal = [0f32; wgsl::MAX_SCALARS];
    for (k, s) in scal.iter_mut().enumerate().take(n_scal.min(wgsl::MAX_SCALARS)) {
        let at = 8 + k * 4;
        *s = f32::from_bits(u32::from_le_bytes([params[at], params[at + 1], params[at + 2], params[at + 3]]));
    }
    // the REFERENCE: the spec, on the CPU, timed. GL0: w floats per element; atomics: SIZE counters, all compared
    let w = cut_usize(wgsl_interp::out_width(), "the output's width")?;
    let atomic = wgsl_interp::out_atomic();
    let nout = cut_usize(wgsl_interp::out_len(f64_of_usize(n)), "the output's length")?;
    let mut reference = vec![0f32; nout.max(n * w)];
    let mut mask = vec![0u8; n];
    let ins: Vec<&[f32]> = host.iter().map(Vec::as_slice).collect();
    let t = Instant::now();
    let scalars = &scal[..n_scal.min(wgsl::MAX_SCALARS)];
    if wgsl_interp::spec_eval_masked(&ins, &lens, scalars, n, &mut reference, Some(&mut mask)).is_err() {
        return Ok(None);
    }
    let cpu_ms = ms_since(t);
    let flops = wgsl_interp::eval_flops();
    // the candidate's region and margin, NaN before it runs; the counters at their identity, written as bits
    let total = nout + MARGIN;
    let mut cand = vec![f32::NAN; total];
    if atomic {
        let id = f32::from_bits(wgsl_interp::out_identity().cast_unsigned());
        cand[..nout].fill(id);
    }
    let bytes: Vec<u8> = cand.iter().flat_map(|x| x.to_le_bytes()).collect();
    if gpu::stz_gpu_buffer_write(ids[n_in], &bytes) != gpu::OK {
        return Ok(None);
    }
    if timed_dispatch(kcand, params, ids, wx, false)?.is_none() {
        return Ok(None);
    }
    let Some(mut cand) = read_f32(ids[n_in], total) else { return Ok(None) };
    // the margin: anything that is not NaN was written past the region
    if atomic {
        // the counters' i32 bits, read as numbers; the margin keeps its NaN bits
        for x in cand.iter_mut().take(nout) {
            *x = f32_of(f64::from(x.to_bits().cast_signed()));
        }
    }
    let mut outside: i64 = -1;
    for (k, x) in cand[nout..total].iter().enumerate() {
        if !x.is_nan() {
            let at = if atomic { nout + k } else { n + k / w };
            outside = i64::try_from(at).unwrap_or(i64::MAX);
            break;
        }
    }
    let cmp = if atomic {
        compare_masked_w(&reference[..nout], &cand[..nout], &vec![1u8; nout], band, 1)
    } else {
        compare_masked_w(&reference[..n * w], &cand[..n * w], &mask, band, w)
    };
    set_result(slot_maxabs, cmp.maxabs);
    set_result(R_STEPS, cmp.maxsteps.max(result(R_STEPS)));
    Ok(Some(SpecShape { outside, cmp, cpu_ms, flops }))
}

/// One shape of a verifyspec: its params, its buffers (the inputs, then the candidate's output of n + MARGIN floats),
/// its element count and the candidate's workgroups.
pub struct SpecShapeArgs<'a> {
    pub params: &'a [u8],
    pub ids: &'a [i64],
    pub n: f64,
    pub wx: f64,
}

/// GK6: verify a candidate kernel against a SPEC interpreted on the CPU -- the kernel's own reference, no hand-written
/// twin. Before any dispatch, the shape assert: every input must hold what the spec reads for n elements and the
/// output n + MARGIN floats, or the call refuses with both numbers in stz_gpu_verify_error. The candidate alone is
/// timed; the spec's CPU time at the visible shape is R_REF_MS and R_SPEEDUP is cpu / candidate; the spec's operation
/// count declares the FLOPs the compute ceiling reads. A status; the verdict in the result slots.
pub fn stz_gpu_verify_spec(spec: &[u8], kcand: i64, a: &SpecShapeArgs, b: &SpecShapeArgs, reps: f64, band: f64) -> Res<i32> {
    {
        let mut s = st();
        s.result = [0.0; RESULT_SLOTS];
        s.verr.clear();
        s.result[R_VERDICT] = f64::from(V_ERROR);
        s.result[R_FIRST_BAD] = -1.0;
        s.result[R_REF_GPU_MS] = -1.0;
        s.result[R_CAND_GPU_MS] = -1.0;
        s.result[R_MARGIN] = f64_of_usize(MARGIN);
    }
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    if wgsl_interp::spec_compile(spec).is_err() {
        let mut text = String::from("spec refused: ");
        text.push_str(&String::from_utf8_lossy(&wgsl::last_error()));
        set_verr(text);
        return Ok(gpu::BAD_ARG);
    }
    if kcand <= 0 {
        return Ok(gpu::BAD_ARG);
    }
    let (ia, ib) = (a.ids, b.ids);
    if ia.len() < 2 || ia.len() > 8 || ib.len() < 2 || ib.len() > 8 {
        return Ok(gpu::BAD_ARG);
    }
    let n_in = ia.len() - 1;
    let declared = wgsl_interp::inputs();
    if i64::try_from(n_in).ok() != Some(declared) || ib.len() != ia.len() {
        set_verr(format!("the spec declares {declared} input(s); {n_in} buffer(s) were bound before the output"));
        return Ok(gpu::BAD_ARG);
    }
    let (la, lb) = (a.params.len(), b.params.len());
    if la < 8 || la > gpu::PARAMS_BYTES || lb < 8 || lb > gpu::PARAMS_BYTES {
        return Ok(gpu::BAD_ARG);
    }
    let na = cut_usize(a.n, "the visible shape's n")?;
    let nb = cut_usize(b.n, "the hidden shape's n")?;
    if na == 0 || nb == 0 {
        return Ok(gpu::BAD_ARG);
    }
    // THE SHAPE ASSERT: before any dispatch, the declared shape against the buffers
    for (ids, n, name) in [(ia, na, "visible"), (ib, nb, "hidden")] {
        let last = ids.len() - 1;
        for (k, &id) in ids.iter().enumerate() {
            let have = gpu::raw_buffer_size(id) / 4;
            let nout = cut_usize(wgsl_interp::out_len(f64_of_usize(n)), "the output's length")?;
            let need = if k == last {
                nout + MARGIN
            } else {
                // a vecN input holds N floats per element
                let ki = i64::try_from(k).unwrap_or(0);
                cut_usize(f64_of_usize(n) * wgsl_interp::in_width(ki), "an input's length")?
            };
            if have < need {
                let tail = if k == last { " (n plus the NaN margin)" } else { "" };
                set_verr(format!(
                    "shape: the {name} shape declares n = {n} but buffer {k} holds {have} floats and needs {need}{tail}"
                ));
                return Ok(gpu::BAD_ARG);
            }
        }
    }
    let nreps = cut_usize(reps.max(3.0), "the repetitions")?;
    if !ensure_floors()? {
        return Ok(gpu::GPU_ERROR);
    }
    let peak = effective_peak();
    {
        let mut s = st();
        s.result[R_FLOOR_GBS] = s.floor_bps / 1e9;
        s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
        s.result[R_PEAK_GFLOPS] = peak / 1e9;
        s.result[R_PEAK_WARM] = f64_of_usize(s.peak_warm);
        s.result[R_REPS] = f64_of_usize(nreps);
    }
    // 1. the visible shape: margin, then values; the FLOPs are what the interpreter executed there, loops included
    let Some(sa) = check_spec_shape(kcand, a.params, ia, na, a.wx, band, R_MAXABS_A)? else {
        return Ok(gpu::GPU_ERROR);
    };
    let flops_a = sa.flops;
    {
        let mut s = st();
        s.result[R_REF_MS] = sa.cpu_ms;
        s.result[R_FLOPS] = flops_a;
        if sa.outside >= 0 {
            s.result[R_VERDICT] = f64::from(V_WRITE_OUTSIDE);
            s.result[R_FIRST_BAD] = f64_of_i64(sa.outside);
            return Ok(gpu::OK);
        }
        if sa.cmp.first_bad >= 0 {
            s.result[R_VERDICT] = f64::from(V_MISMATCH);
            s.result[R_FIRST_BAD] = f64_of_i64(sa.cmp.first_bad);
            return Ok(gpu::OK);
        }
    }
    // 2. the hidden shape
    let Some(sb) = check_spec_shape(kcand, b.params, ib, nb, b.wx, band, R_MAXABS_B)? else {
        return Ok(gpu::GPU_ERROR);
    };
    {
        let mut s = st();
        if sb.outside >= 0 {
            s.result[R_VERDICT] = f64::from(V_WRITE_OUTSIDE);
            s.result[R_FIRST_BAD] = f64_of_i64(sb.outside);
            return Ok(gpu::OK);
        }
        if sb.cmp.first_bad >= 0 {
            s.result[R_VERDICT] = f64::from(V_MISMATCH_HIDDEN);
            s.result[R_FIRST_BAD] = f64_of_i64(sb.cmp.first_bad);
            return Ok(gpu::OK);
        }
    }
    // 3. timing: the candidate alone, warm, two clocks where there are two; the submit floor read again in the same
    //    moments (LiveSubmit)
    let two = ensure_ts();
    let live = LiveSubmit::open()?;
    let mut cand_min = f64::INFINITY;
    let mut cand_max: f64 = 0.0;
    let mut cand_gpu_min = f64::INFINITY;
    for _ in 0..nreps {
        live.fold()?;
        let Some((tc, g)) = timed_dispatch(kcand, a.params, ia, a.wx, two)? else { return Ok(gpu::GPU_ERROR) };
        if tc < cand_min {
            cand_min = tc;
        }
        if tc > cand_max {
            cand_max = tc;
        }
        if g >= 0.0 && g < cand_gpu_min {
            cand_gpu_min = g;
        }
    }
    let have_gpu = two && cand_gpu_min < f64::INFINITY;
    {
        let mut s = st();
        s.result[R_CAND_MS] = cand_min;
        s.result[R_JITTER_MS] = cand_max - cand_min;
        s.result[R_SUBMIT_FLOOR_MS] = s.submit_floor_ms;
        s.result[R_SPEEDUP] = if cand_min > 0.0 { sa.cpu_ms / cand_min } else { 0.0 };
        s.result[R_CLOCKS] = if have_gpu { 2.0 } else { 1.0 };
        if have_gpu {
            s.result[R_CAND_GPU_MS] = cand_gpu_min;
            s.result[R_SPEEDUP_GPU] = if cand_gpu_min > 0.0 { sa.cpu_ms / cand_gpu_min } else { 0.0 };
        }
    }
    // 4. the roofline, with the spec's own FLOP count
    let mut bytes: f64 = 0.0;
    for &id in ia {
        bytes += f64_of_usize(gpu::raw_buffer_size(id));
    }
    let (bps, sub) = {
        let s = st();
        (s.floor_bps, s.submit_floor_ms)
    };
    let mut min_ms = min_possible_ms(bytes, flops_a, bps, sub, peak);
    let bus_ms = min_possible_ms(bytes, 0.0, bps, sub, 0.0);
    {
        let mut s = st();
        s.result[R_BYTES] = bytes;
        s.result[R_MIN_MS] = min_ms;
        s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops_a, peak);
    }
    if cand_min < min_ms && cand_min >= bus_ms && !confirm_compute_refusal(flops_a, cand_min)? {
        let p2 = effective_peak();
        let mut s = st();
        let (bps, sub) = (s.floor_bps, s.submit_floor_ms);
        s.result[R_PEAK_GFLOPS] = p2 / 1e9;
        min_ms = min_possible_ms(bytes, flops_a, bps, sub, p2);
        s.result[R_MIN_MS] = min_ms;
        s.result[R_MIN_MS_COMPUTE] = min_compute_ms(flops_a, p2);
    }
    if cand_min < min_ms {
        min_ms = confirm_bus_refusal(bytes, flops_a, cand_min, min_ms)?;
        set_result(R_MIN_MS, min_ms);
    }
    drop(live);
    let verdict = if cand_min < min_ms { V_IMPOSSIBLE } else { V_VERIFIED };
    set_result(R_VERDICT, f64::from(verdict));
    Ok(gpu::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gpu_verify.zig's test "KP0: the masked compare wants an unwritten element untouched and a written NaN refused".
    #[test]
    fn the_masked_compare_wants_an_unwritten_element_untouched_and_a_written_nan_refused() {
        let r = [1.0f32, f32::NAN, 3.0, f32::NAN];
        // element 1 unwritten by the guard; element 3 a written NaN
        let mask = [1u8, 0, 1, 1];
        let good = [1.0f32, f32::NAN, 3.0, f32::NAN];
        assert_eq!(compare_masked_w(&r, &good, &mask, 1e-6, 1).first_bad, 3);
        let wrote = [1.0f32, 2.0, 3.0, 5.0];
        assert_eq!(compare_masked_w(&r, &wrote, &mask, 1e-6, 1).first_bad, 1);
        let mask_all = [1u8, 1, 1, 1];
        let a = [1.0f32, 2.0, 3.0, 4.0];
        let b = [1.0f32, 2.0, 3.5, 4.0];
        assert_eq!(compare_masked_w(&a, &b, &mask_all, 1e-6, 1).first_bad, 2);
        assert_eq!(compare_masked_w(&a, &a, &mask_all, 0.0, 1).first_bad, -1);
    }

    #[test]
    fn the_roofline_judge_is_pure_and_refuses_by_the_floor_it_is_given() {
        let bps: f64 = 100e9;
        let sub: f64 = 0.06;
        assert_eq!(judge_with(1e9, 0.0, 0.01, bps, sub, 0.0), V_IMPOSSIBLE);
        assert_eq!(judge_with(32768.0, 0.0, 1.0, bps, sub, 0.0), V_VERIFIED);
        assert_eq!(judge_with(16.0, 0.0, 0.001, bps, sub, 0.0), V_IMPOSSIBLE);
        assert!((min_possible_ms(1e9, 0.0, bps, sub, 0.0) - 1.25).abs() < 1e-9);
    }

    #[test]
    fn the_compute_ceiling_refuses_only_declared_flops() {
        let bps: f64 = 100e9;
        let sub: f64 = 0.06;
        let peak: f64 = 8.36e12;
        let flops: f64 = 2.0 * 512.0 * 384.0 * 1536.0;
        assert_eq!(judge_with(4e6, flops, 0.43, bps, sub, peak), V_VERIFIED);
        assert_eq!(judge_with(4e6, flops, 0.04, bps, sub, peak), V_IMPOSSIBLE);
        let edge = min_compute_ms(flops, peak);
        assert_eq!(judge_with(4e6, flops, edge * 1.001, bps, sub, peak), V_VERIFIED);
        assert_eq!(judge_with(4e6, flops, edge * 0.999, bps, sub, peak), V_IMPOSSIBLE);
        assert_eq!(judge_with(4e6, 0.0, 0.04, bps, sub, peak), V_VERIFIED);
        assert_eq!(min_compute_ms(flops, 0.0), 0.0);
    }

    /// FNV-1a, 64 bits: the kernels' texts are checked against the Zig's by length and this hash.
    fn fnv(s: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in s.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// The figures are the Zig's: its own lines, compiled and hashed by Zig 0.15.2 (std.hash.Fnv1a_64).
    #[test]
    fn the_kernels_are_the_zigs_byte_for_byte() {
        assert_eq!((SUBMIT_WGSL.len(), fnv(SUBMIT_WGSL)), (242, 0x0d2d_a49d_f827_ebaf), "SUBMIT_WGSL");
        assert_eq!((COPY_WGSL.len(), fnv(COPY_WGSL)), (390, 0x38c9_295a_de26_bb5f), "COPY_WGSL");
        assert_eq!((peak_wgsl().len(), fnv(peak_wgsl())), (8459, 0x387f_4770_785e_05a5), "PEAK_WGSL");
    }

    #[test]
    fn the_floors_are_pure_arithmetic() {
        // no bandwidth, no peak: the submit floor alone, halved
        assert_eq!(min_possible_ms(1e9, 0.0, 0.0, 0.4, 0.0), 0.2);
        // 8 GB/s x 8: one GB moves no faster than 1/64 s
        assert_eq!(min_possible_ms(1e9, 0.0, 8e9, 0.0, 0.0), 15.625);
        // the compute floor needs both a peak and declared FLOPs
        assert_eq!(min_compute_ms(1e12, 0.0), 0.0);
        assert_eq!(min_compute_ms(0.0, 1e12), 0.0);
        assert!((min_compute_ms(1.15e12, 1e12) - 1000.0).abs() < 1e-9);
        assert_eq!(peak_flops(), 34_359_738_368.0);
        assert_eq!(peak_params()[..8], [64, 0, 0, 0, 0, 0, 16, 0]);
    }

    #[test]
    fn the_compare_names_the_first_element_out_of_band() {
        let c = compare(&[1.0, 2.0, 3.0], &[1.0, 2.5, f32::NAN], 0.1);
        assert_eq!(c.first_bad, 1);
        assert_eq!(c.maxabs, f64::INFINITY);
        let c = compare(&[1.0, 2.0], &[1.0, 2.0], 0.0);
        assert_eq!((c.first_bad, c.maxabs), (-1, 0.0));
    }

    #[test]
    fn without_a_device_nothing_is_measured() {
        // no Init has run in this process: Wake dispatches nothing and the result slots answer 0 outside the table
        assert_eq!(stz_gpu_wake(400.0), Ok(0));
        assert_eq!(stz_gpu_verify_result(-1), 0.0);
        assert_eq!(stz_gpu_verify_result(32), 0.0);
        assert_eq!(result(RESULT_SLOTS), 0.0);
    }

    #[test]
    fn the_peak_kernel_is_the_dense_one() {
        assert_eq!(peak_wgsl().matches("= fma(").count(), 256);
        assert_eq!(peak_flops(), 1048576.0 * 16.0 * 2.0 * 1024.0);
    }

    #[test]
    fn a_gap_of_one_rounding_step_passes_at_large_values_and_a_real_error_does_not() {
        // RADAR-SLOPEKERNEL-01 (b): at 4,694 one f32 step is 0.000488, which the absolute band of 1e-6 refused alone
        let a = [4694.0f32, 1.0];
        let b = [4694.000_5f32, 1.0];
        let r = compare(&a, &b, 1e-6);
        assert_eq!(r.first_bad, -1);
        assert!(r.maxsteps > 0.5 && r.maxsteps < 1.5, "one step, read {}", r.maxsteps);
        // ten steps is not rounding: refused, and counted as such
        let c = [4694.0f32 + 10.0 * 0.000_488_281_25, 1.0];
        let r = compare(&a, &c, 1e-6);
        assert_eq!(r.first_bad, 0);
        assert!(r.maxsteps > 8.0);
        // an output of small values keeps the band's own strictness: 1 against 1.00001 is 84 steps
        assert_eq!(compare(&[1.0f32], &[1.000_01f32], 1e-6).first_bad, 0);
        // a small element beside large ones carries the rounding of the large terms that cancelled into it
        assert_eq!(compare(&a, &[4694.0f32, 1.000_5], 1e-6).first_bad, -1);
        // and a real error there is still refused: 1 against 1.01 is 18 steps of 4,694
        assert_eq!(compare(&a, &[4694.0f32, 1.01], 1e-6).first_bad, 1);
    }

    #[test]
    fn compare_names_the_first_out_of_band_element_and_treats_nan_as_bad() {
        let a = [1.0f32, 2.0, 3.0, 4.0];
        let b = [1.0f32, 2.0, 3.5, 4.0];
        let r = compare(&a, &b, 1e-6);
        assert_eq!(r.first_bad, 2);
        assert!((r.maxabs - 0.5).abs() < 1e-9);
        let nanb = [1.0f32, f32::NAN, 3.0, 4.0];
        assert_eq!(compare(&a, &nanb, 1e-6).first_bad, 1);
        assert_eq!(compare(&a, &a, 0.0).first_bad, -1);
    }
}
