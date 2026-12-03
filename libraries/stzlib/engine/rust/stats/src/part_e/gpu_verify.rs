//! The part of `gpu_verify.zig` (GK0, the checker as an engine primitive) at stzlib 9f08c4dec that the stats library's
//! three device modules call: `stz_gpu_wake` (tsne_gpu, umap_gpu, kmeans_gpu: one wake before a fit's first dispatch),
//! `stz_gpu_verify` and `stz_gpu_verify_result` (umap_gpu's k-NN foundry), the verdicts `V_*` and the result slots
//! `R_*` -- with what those reach: the floors (the copy bandwidth, the smallest dispatch, the compute peak), measured
//! once per device and forgotten by a device-close hook, the timed dispatch on two clocks (the wall clock, and the GPU's
//! timestamp queries where the adapter grants them), the live submit floor, the compare.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The device layer is stz_gpucore (gpu.zig's port); the stats library links its own copy, as the Zig DLL compiles its
//! own gpu.zig. The copy kernel and the peak kernel are gpu_wgsl.zig's (COPY_WGSL, fmaSource), kept byte for byte; the
//! submit kernel is this file's. The unit tests check every text against the Zig's by length and FNV-1a.
//!
//! Differences from the Zig:
//! * the compute-peak pin and the declared FLOPs are state the verdict reads, and their setters
//!   (`stz_gpu_verify_peak_set`, `stz_gpu_verify_declare_flops`) have no bridge in the stats library: here the state
//!   is kept and stays 0, as it does in the Zig DLL, and the setters are not ported; nor is the hidden shape's
//!   declared FLOPs, which the Zig resets and never reads;
//! * `stz_gpu_verify` takes its params and buffer lists as slices (the Zig takes a pointer and a length); its element
//!   counts are cut toward zero as @intFromFloat cuts them, and REFUSED (an Err) where @intFromFloat stops the host;
//!   its repetitions, which come from the caller of umapknnfoundry, are read by the stats input rule: a fraction is
//!   refused (Zig truncates it), NaN or anything under 3 is 3 (@max(reps, 3)), an infinity or a number past a size is
//!   refused (Zig stops the host);
//! * a copy bound or a wake budget that passes a u64 (Zig: @intFromFloat stops the host) saturates: neither is
//!   reachable, the one needing a copy floor under 0.005 bytes per second;
//! * the timestamp query objects live in three atomics (the Zig's file-level vars), and the pass's timestamp writes
//!   are rebuilt from them at each armed dispatch (the Zig points the layer at one var).
//!
//! The device helpers at the end of this file (compile, dispatch, buffers, bytes) are shared by the three device
//! modules; each Zig file carries its own copy of the few it needs.

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;
use stz_gpucore::gpu;
use stz_gpucore::num::{cut_u64, cut_usize, f64_of_i64, f64_of_u64, f64_of_usize};
use stz_gpucore::wgpu::{
    WGPUBufferDescriptor, WGPUBufferImpl, WGPUBufferUsage_CopyDst,
    WGPUBufferUsage_CopySrc, WGPUBufferUsage_MapRead, WGPUBufferUsage_QueryResolve, WGPUMapMode_Read,
    WGPUPassTimestampWrites, WGPUQuerySetDescriptor, WGPUQuerySetImpl, WGPUQueryType_Timestamp,
};

// ---- verdicts and result slots ---------------------------------------------------------------------------------------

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

// result slots -- read back with stz_gpu_verify_result(i)
pub const R_VERDICT: i32 = 0;
pub const R_MAXABS_A: i32 = 1;
pub const R_MAXABS_B: i32 = 2;
/// 0-based index of the first out-of-band element, -1 = none
pub const R_FIRST_BAD: i32 = 3;
/// warm-min wall, dispatch+sync
pub const R_REF_MS: i32 = 4;
pub const R_CAND_MS: i32 = 5;
/// GPU timestamps; -1 = no second clock
pub const R_REF_GPU_MS: i32 = 6;
pub const R_CAND_GPU_MS: i32 = 7;
/// ref / cand, wall
pub const R_SPEEDUP: i32 = 8;
pub const R_SPEEDUP_GPU: i32 = 9;
/// measured copy bandwidth, GB/s
pub const R_FLOOR_GBS: i32 = 10;
/// measured smallest dispatch+sync
pub const R_SUBMIT_FLOOR_MS: i32 = 11;
/// bytes the candidate's bound buffers hold
pub const R_BYTES: i32 = 12;
/// the floor for THIS candidate
pub const R_MIN_MS: i32 = 13;
/// 1 or 2
pub const R_CLOCKS: i32 = 14;
pub const R_REPS: i32 = 15;
/// max - min of the reference's reps
pub const R_JITTER_MS: i32 = 16;
/// GK3: the compute peak the judge used, GFLOP/s (0 = unmeasured)
pub const R_PEAK_GFLOPS: i32 = 17;
/// GK3: the FLOPs the caller declared for the candidate (0 = none)
pub const R_FLOPS: i32 = 18;
/// GK3: the compute-only floor for those FLOPs, ms
pub const R_MIN_MS_COMPUTE: i32 = 19;
/// GK3: dispatches of the peak kernel until its time stopped improving
pub const R_PEAK_WARM: i32 = 20;
/// GK6: floats of NaN margin after the output region (0 = none)
pub const R_MARGIN: i32 = 21;
// KP3: a kernel under the two roofs (stz_gpu_verify_roofline)
/// best dispatch+sync wall time, the floor's own instrument
pub const R_ROOF_MS: i32 = 24;
/// best GPU-clock time, -1 without timestamps
pub const R_ROOF_GPU_MS: i32 = 25;
/// bytes over the wall time
pub const R_ROOF_GBS: i32 = 26;
/// of the measured copy floor
pub const R_ROOF_BW_FRACTION: i32 = 27;
pub const R_ROOF_GFLOPS: i32 = 28;
/// of the measured (or pinned) compute peak
pub const R_ROOF_PEAK_FRACTION: i32 = 29;
/// 1 = under the bandwidth roof, 2 = under the compute roof (by intensity)
pub const R_ROOF_BOUND: i32 = 30;
pub const RESULT_SLOTS: usize = 32;

/// GK3: the allowance over the stored burst peak before a time is refused by compute.
const PEAK_ALLOW: f64 = 1.15;

// ---- the file-level state (the Zig's vars) ---------------------------------------------------------------------------

struct State {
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
    /// a pin; 0 = none (no setter in the stats library: it stays 0)
    peak_explicit_fps: f64,
    /// the next verify's declared FLOPs at the visible shape (no setter in the stats library: it stays 0)
    declared_flops_a: f64,
}

static STATE: Mutex<State> = Mutex::new(State {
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
});

fn st() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes result slot `slot` (a slot outside the table is ignored).
fn put(slot: i32, v: f64) {
    if let Ok(i) = usize::try_from(slot)
        && let Some(x) = st().result.get_mut(i)
    {
        *x = v;
    }
}

pub fn stz_gpu_verify_result(idx: i32) -> f64 {
    usize::try_from(idx).ok().and_then(|i| st().result.get(i).copied()).unwrap_or(0.0)
}

// ---- the kernels -----------------------------------------------------------------------------------------------------

/// gpu_wgsl.zig's COPY_N: 16 MB in + 16 MB out per copy.
const COPY_N: usize = 4 * 1024 * 1024;

const SUBMIT_WGSL: &str = r"struct StzTile { xoff: u32, p0: u32, p1: u32, p2: u32 };
@group(0) @binding(0) var<uniform> tile : StzTile;
@group(0) @binding(1) var<storage, read_write> o : array<f32>;
@compute @workgroup_size(1)
fn main() { o[0] = o[0] + f32(tile.xoff); }";

/// gpu_wgsl.zig's COPY_WGSL.
const COPY_WGSL: &str = r"struct StzTile { xoff: u32, p0: u32, p1: u32, p2: u32 };
@group(0) @binding(0) var<uniform> tile : StzTile;
@group(0) @binding(1) var<storage, read> a : array<f32>;
@group(0) @binding(2) var<storage, read_write> o : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i < 4194304u) { o[i] = a[i]; }
}";

/// gpu_wgsl.zig's fmaSource: `chains` independent accumulators per thread through p.iters rounds of fma(x, m, b), the
/// body unrolled `unroll` times (the Zig builds it at compile time).
fn fma_source(chains: usize, unroll: usize) -> String {
    let mut s = String::from(
        r"struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }
@group(0) @binding(0) var<uniform> tile : StzTile;
struct P { iters : u32, n : u32, m : f32, b : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read_write> o : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let s = a[i];
",
    );
    for k in 0..chains {
        s.push_str(&format!("  var x{k} = s + {k}.0 * 0.125;\n"));
    }
    s.push_str("  for (var k = 0u; k < p.iters; k = k + 1u) {\n");
    for _ in 0..unroll {
        for k in 0..chains {
            s.push_str(&format!("    x{k} = fma(x{k}, p.m, p.b);\n"));
        }
    }
    s.push_str("  }\n  o[i] = x0");
    for k in 1..chains {
        s.push_str(&format!(" + x{k}"));
    }
    s.push_str(";\n}\n");
    s
}

const PEAK_CHAINS: usize = 16;
const PEAK_UNROLL: usize = 16;
/// 1,048,576: enough waves for any adapter
const PEAK_THREADS: usize = 4096 * 256;
/// a BURST, on purpose
const PEAK_ROUNDS: u32 = 1024;

/// gpu_wgsl.zig's PEAK_WGSL, built once.
fn peak_wgsl() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| fma_source(PEAK_CHAINS, PEAK_UNROLL))
}

/// PEAK_THREADS x PEAK_CHAINS x 2 x PEAK_ROUNDS, as the Zig computes it (each factor exact as a double).
fn peak_flops() -> f64 {
    f64_of_usize(PEAK_THREADS * PEAK_CHAINS * 2) * f64::from(PEAK_ROUNDS)
}

/// The peak kernel's params: PeakParams { iters, n, m: 0.999, b: 0.001 }.
fn peak_params() -> Vec<u8> {
    let iters = PEAK_ROUNDS / u32::try_from(PEAK_UNROLL).unwrap_or(1);
    let n = u32::try_from(PEAK_THREADS).unwrap_or(0);
    u32_bytes(&[iters, n, 0.999f32.to_bits(), 0.001f32.to_bits()])
}

// ---- the device-close hook -------------------------------------------------------------------------------------------

fn on_device_close() {
    {
        let mut s = st();
        s.floors_ready = false;
        s.floor_bps = 0.0;
        s.submit_floor_ms = 0.0;
        s.peak_fps = 0.0;
        s.peak_warm = 0;
        s.wake_best_ns = u64::MAX;
        s.declared_flops_a = 0.0;
    }
    release_ts();
}

fn ensure_hook() {
    if st().hooked {
        return;
    }
    gpu::register_device_close_hook(on_device_close);
    st().hooked = true;
}

// ---- clocks ----------------------------------------------------------------------------------------------------------

/// Nanoseconds since `t` (std.time.Timer.read).
fn ns_since(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn ms_since(t: Instant) -> f64 {
    f64_of_u64(ns_since(t)) / 1e6
}

// ---- the live submit floor -------------------------------------------------------------------------------------------

/// KP-PROVE-FLAKE: the submit floor, read again in the same moments as the time it judges.
struct LiveSubmit {
    kernel: i64,
    buf: Owned,
}

impl LiveSubmit {
    fn open() -> LiveSubmit {
        let kernel = compile(SUBMIT_WGSL);
        let buf = Owned(if kernel != 0 { new_buffer(256) } else { 0 });
        LiveSubmit { kernel, buf }
    }

    fn fold(&self) {
        if self.kernel == 0 || self.buf.0 == 0 {
            return;
        }
        if let Some(ms) = min_plain_dispatch_ms(self.kernel, &[self.buf.0], 1.0, 1) {
            let mut s = st();
            if ms > 0.0 && ms < s.submit_floor_ms {
                s.submit_floor_ms = ms;
            }
        }
    }
}

/// warm-min wall ms of `reps` plain dispatches (no params) of `kernel`.
fn min_plain_dispatch_ms(kernel: i64, ids: &[i64], wx: f64, reps: usize) -> Option<f64> {
    let mut best = f64::INFINITY;
    for _ in 0..reps {
        let timer = Instant::now();
        if gpu::stz_gpu_dispatch(kernel, ids, wx, 1.0) != Ok(gpu::OK) {
            return None;
        }
        if gpu::stz_gpu_sync() != gpu::OK {
            return None;
        }
        let ms = ms_since(timer);
        if ms < best {
            best = ms;
        }
    }
    Some(best)
}

// ---- wake ------------------------------------------------------------------------------------------------------------

/// WAKE the device: bandwidth-bound copies for `budget_ms` of wall time (GK1: a laptop GPU asleep pays ~2 ms per
/// submit until ~150 ms of heavy work lifts it). The first Wake on a device settles when `settle` copies in a row fail
/// to beat the running minimum by 10%, after at least 300 ms; every later one when `settle` copies come within 3x of
/// the previous Wake's best (or of the copy floor). Returns the number of copies dispatched (0 = no device).
pub fn stz_gpu_wake(budget_ms: f64) -> i32 {
    if !gpu::is_avail() {
        return 0;
    }
    let kc = compile(COPY_WGSL);
    if kc == 0 {
        return 0;
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = Owned(new_buffer(COPY_N * 4));
    if src.0 == 0 {
        return 0;
    }
    let dst = Owned(new_buffer(COPY_N * 4));
    if dst.0 == 0 {
        return 0;
    }
    let ids = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    let (wake_best, floors_ready, floor_bps) = {
        let s = st();
        (s.wake_best_ns, s.floors_ready, s.floor_bps)
    };
    let mut awake_ns: Option<u64> = None;
    if wake_best != u64::MAX {
        awake_ns = Some(wake_best.saturating_mul(3));
    }
    if floors_ready && floor_bps > 0.0 {
        let f = cut_u64((2.0 * nbytes / floor_bps) * 3e9, "the awake copy bound").unwrap_or(u64::MAX);
        awake_ns = Some(match awake_ns {
            Some(a) => a.min(f),
            None => f,
        });
    }
    let budget_ns = cut_u64(budget_ms.max(1.0) * 1e6, "the wake budget").unwrap_or(u64::MAX);
    let (count, this_best_ns) = wake_copies(kc, &ids, wx, awake_ns, budget_ns);
    // the Zig's `defer`: the best copy of THIS Wake is the next one's reference
    if this_best_ns != u64::MAX {
        st().wake_best_ns = this_best_ns;
    }
    count
}

/// Wake's loop: (the copies dispatched, the best copy's nanoseconds).
fn wake_copies(kc: i64, ids: &[i64], wx: f64, floor_copy_ns: Option<u64>, budget_ns: u64) -> (i32, u64) {
    let settle: i32 = 20;
    let min_warm_ns: u64 = 300_000_000;
    let mut this_best_ns = u64::MAX;
    let timer = Instant::now();
    let mut count: i32 = 0;
    let mut settled: i32 = 0;
    let mut best_ns = u64::MAX;
    // the Zig's `while (...) : (count += 1)`: a `continue` counts the copy, a `break` counts it itself
    while ns_since(timer) < budget_ns && count < 100000 {
        let one = Instant::now();
        if gpu::stz_gpu_dispatch(kc, ids, wx, 1.0) != Ok(gpu::OK) {
            return (count, this_best_ns);
        }
        if gpu::stz_gpu_sync() != gpu::OK {
            return (count, this_best_ns);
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
    (count, this_best_ns)
}

// ---- the floors ------------------------------------------------------------------------------------------------------

/// The floors, measured once per device: Wake (2,000 ms cap), the compute peak first, then the submit and copy
/// floors as the minimum over three rounds separated by ~100 ms of dense compute.
fn ensure_floors() -> bool {
    if st().floors_ready {
        return true;
    }
    if !gpu::is_avail() {
        return false;
    }
    ensure_hook();
    let _ = stz_gpu_wake(2000.0);

    if !measure_peak() {
        return false;
    }

    let ks = compile(SUBMIT_WGSL);
    if ks == 0 {
        return false;
    }
    let tiny = Owned(new_buffer(256));
    if tiny.0 == 0 {
        return false;
    }
    let ids1 = [tiny.0];
    let kc = compile(COPY_WGSL);
    if kc == 0 {
        return false;
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = Owned(new_buffer(COPY_N * 4));
    if src.0 == 0 {
        return false;
    }
    let dst = Owned(new_buffer(COPY_N * 4));
    if dst.0 == 0 {
        return false;
    }
    let ids2 = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    st().submit_floor_ms = f64::INFINITY;
    let mut copy_ms = f64::INFINITY;
    for round in 0..3 {
        let _ = min_plain_dispatch_ms(ks, &ids1, 1.0, 1); // warm
        let Some(sm) = min_plain_dispatch_ms(ks, &ids1, 1.0, 7) else {
            return false;
        };
        {
            let mut s = st();
            if sm < s.submit_floor_ms {
                s.submit_floor_ms = sm;
            }
        }
        let _ = min_plain_dispatch_ms(kc, &ids2, wx, 1); // warm
        let Some(cm) = min_plain_dispatch_ms(kc, &ids2, wx, 5) else {
            return false;
        };
        if cm < copy_ms {
            copy_ms = cm;
        }
        if round < 2 && !burst_compute(100) {
            return false;
        }
    }
    let mut s = st();
    if copy_ms <= 0.0 || copy_ms == f64::INFINITY || s.submit_floor_ms == f64::INFINITY {
        return false;
    }
    s.floor_bps = (2.0 * nbytes) / (copy_ms / 1000.0);
    s.floors_ready = true;
    true
}

/// KP3: one fresh round of the bus floors, folded in (the submit floor only gets smaller, the copy bandwidth only
/// larger). Returns whether either floor improved.
fn fold_bus_floors() -> bool {
    let ks = compile(SUBMIT_WGSL);
    if ks == 0 {
        return false;
    }
    let tiny = Owned(new_buffer(256));
    if tiny.0 == 0 {
        return false;
    }
    let ids1 = [tiny.0];
    let kc = compile(COPY_WGSL);
    if kc == 0 {
        return false;
    }
    let nbytes = f64_of_usize(COPY_N * 4);
    let src = Owned(new_buffer(COPY_N * 4));
    if src.0 == 0 {
        return false;
    }
    let dst = Owned(new_buffer(COPY_N * 4));
    if dst.0 == 0 {
        return false;
    }
    let ids2 = [src.0, dst.0];
    let wx = f64_of_usize(COPY_N / 256);
    let _ = min_plain_dispatch_ms(ks, &ids1, 1.0, 1);
    let Some(sm) = min_plain_dispatch_ms(ks, &ids1, 1.0, 7) else {
        return false;
    };
    let _ = min_plain_dispatch_ms(kc, &ids2, wx, 1);
    let Some(cm) = min_plain_dispatch_ms(kc, &ids2, wx, 5) else {
        return false;
    };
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
    better
}

/// Before a time is refused as impossible by the BUS floors, measure them again (twice at most) and judge against the
/// faster reading. Returns the new floor.
fn confirm_bus_refusal(bytes: f64, flops: f64, ms: f64, min_ms: f64) -> f64 {
    let mut m = min_ms;
    let mut tries = 0;
    while ms < m && tries < 2 {
        if !fold_bus_floors() {
            break;
        }
        let (bps, submit) = {
            let s = st();
            (s.floor_bps, s.submit_floor_ms)
        };
        m = min_possible_ms(bytes, flops, bps, submit, effective_peak());
        tries += 1;
    }
    let (bps, submit) = {
        let s = st();
        (s.floor_bps, s.submit_floor_ms)
    };
    put(R_FLOOR_GBS, bps / 1e9);
    put(R_SUBMIT_FLOOR_MS, submit);
    m
}

/// ~`ms` of back-to-back dense dispatches: the thing that moves the governor.
fn burst_compute(ms: u64) -> bool {
    let kp = compile(peak_wgsl());
    if kp == 0 {
        return false;
    }
    let pin = Owned(new_buffer(PEAK_THREADS * 4));
    if pin.0 == 0 {
        return false;
    }
    let pout = Owned(new_buffer(PEAK_THREADS * 4));
    if pout.0 == 0 {
        return false;
    }
    let pids = [pin.0, pout.0];
    let params = peak_params();
    let wxp = f64_of_usize(PEAK_THREADS / 256);
    let timer = Instant::now();
    let mut g = -1.0;
    while ns_since(timer) < ms.saturating_mul(1_000_000) {
        if timed_dispatch(kp, &params, &pids, wxp, false, &mut g).is_none() {
            return false;
        }
    }
    true
}

/// The burst compute peak of the open device: PEAK_FLOPS of fused multiply-adds in the warm-min time of 5 dispatches,
/// GPU clock first, after a warm-up of at least a second (windows of 5 until three in a row fail to beat the best by
/// 3%, cap 2 s). A later, warmer reading only raises the peak.
fn measure_peak() -> bool {
    let kp = compile(peak_wgsl());
    if kp == 0 {
        return false;
    }
    let pin = Owned(new_buffer(PEAK_THREADS * 4));
    if pin.0 == 0 {
        return false;
    }
    let pout = Owned(new_buffer(PEAK_THREADS * 4));
    if pout.0 == 0 {
        return false;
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
            let mut gms = -1.0;
            let Some(wall) = timed_dispatch(kp, &params, &pids, wxp, two, &mut gms) else {
                return false;
            };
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
        let mut gms = -1.0;
        let Some(wall) = timed_dispatch(kp, &params, &pids, wxp, two, &mut gms) else {
            return false;
        };
        let t = if gms > 0.0 { gms } else { wall };
        if t < best {
            best = t;
        }
    }
    if !(best > 0.0) || best == f64::INFINITY {
        return false;
    }
    let measured = peak_flops() / (best / 1000.0);
    let mut s = st();
    if measured > s.peak_fps {
        s.peak_fps = measured;
    }
    true
}

/// A refusal by compute is pronounced only against a peak measured in the SAME second (a PINNED peak is
/// authoritative and is not re-measured).
fn confirm_compute_refusal(flops: f64, ms: f64) -> bool {
    if st().peak_explicit_fps > 0.0 {
        return true;
    }
    if !measure_peak() {
        return true;
    }
    ms < min_compute_ms(flops, effective_peak())
}

/// The peak the judge reads against: the pin if there is one, else the measurement.
fn effective_peak() -> f64 {
    let s = st();
    if s.peak_explicit_fps > 0.0 { s.peak_explicit_fps } else { s.peak_fps }
}

/// The floor for a dispatch touching `bytes` and doing `flops`: the smallest dispatch (halved), the copy bandwidth
/// with an 8x allowance, and (GK3) the burst peak times PEAK_ALLOW. Pure.
fn min_possible_ms(bytes: f64, flops: f64, bps: f64, submit_ms: f64, peak: f64) -> f64 {
    let by_bus = if bps > 0.0 { (bytes / (bps * 8.0)) * 1000.0 } else { 0.0 };
    let by_submit = submit_ms * 0.5;
    let by_compute = min_compute_ms(flops, peak);
    by_bus.max(by_submit).max(by_compute)
}

/// The compute-only floor: `flops` at the stored peak with the allowance. Pure.
fn min_compute_ms(flops: f64, peak: f64) -> f64 {
    if peak > 0.0 && flops > 0.0 { (flops / (peak * PEAK_ALLOW)) * 1000.0 } else { 0.0 }
}

// ---- the second clock ------------------------------------------------------------------------------------------------

static QSET: AtomicPtr<WGPUQuerySetImpl> = AtomicPtr::new(null_mut());
static QRESOLVE: AtomicPtr<WGPUBufferImpl> = AtomicPtr::new(null_mut());
static QSTAGING: AtomicPtr<WGPUBufferImpl> = AtomicPtr::new(null_mut());

fn release_ts() {
    let staging = QSTAGING.swap(null_mut(), Ordering::SeqCst);
    let resolve = QRESOLVE.swap(null_mut(), Ordering::SeqCst);
    let qset = QSET.swap(null_mut(), Ordering::SeqCst);
    let Some(f) = gpu::wfns() else { return };
    if !staging.is_null() {
        // SAFETY: a buffer ensure_ts made, taken out of its slot above, released once
        unsafe { (f.wgpuBufferRelease)(staging) };
    }
    if !resolve.is_null() {
        // SAFETY: as above
        unsafe { (f.wgpuBufferRelease)(resolve) };
    }
    if !qset.is_null() {
        // SAFETY: a query set ensure_ts made, taken out of its slot above, released once
        unsafe { (f.wgpuQuerySetRelease)(qset) };
    }
}

/// Two timestamp queries, the buffer they resolve into and the one they are read through, for THIS device; false
/// where the adapter grants no timestamps.
fn ensure_ts() -> bool {
    if !gpu::has_timestamps() {
        return false;
    }
    // the query set belongs to THIS device: the close hook that releases it is in place before one is made
    ensure_hook();
    if !QSET.load(Ordering::SeqCst).is_null() {
        return true;
    }
    let Some(f) = gpu::wfns() else { return false };
    let dev = gpu::device_handle();
    let mut qd = WGPUQuerySetDescriptor::default();
    qd.label = gpu::sv(b"stz_verify_ts");
    qd.r#type = WGPUQueryType_Timestamp;
    qd.count = 2;
    // SAFETY: the device is the layer's live one (timestamps are granted only on a live device); qd lives for the call
    let qset = unsafe { (f.wgpuDeviceCreateQuerySet)(dev, &qd) };
    if qset.is_null() {
        return false;
    }
    QSET.store(qset, Ordering::SeqCst);
    let mut rd = WGPUBufferDescriptor::default();
    rd.label = gpu::sv(b"stz_verify_resolve");
    rd.usage = WGPUBufferUsage_QueryResolve | WGPUBufferUsage_CopySrc;
    rd.size = 256;
    // SAFETY: as above; rd lives for the call
    QRESOLVE.store(unsafe { (f.wgpuDeviceCreateBuffer)(dev, &rd) }, Ordering::SeqCst);
    let mut sd = WGPUBufferDescriptor::default();
    sd.label = gpu::sv(b"stz_verify_staging");
    sd.usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst;
    sd.size = 16;
    // SAFETY: as above; sd lives for the call
    QSTAGING.store(unsafe { (f.wgpuDeviceCreateBuffer)(dev, &sd) }, Ordering::SeqCst);
    if QRESOLVE.load(Ordering::SeqCst).is_null() || QSTAGING.load(Ordering::SeqCst).is_null() {
        release_ts();
        return false;
    }
    true
}

/// The pass's timestamp writes: the start at query 0, the end at query 1.
fn ts_writes() -> WGPUPassTimestampWrites {
    let mut w = WGPUPassTimestampWrites::default();
    w.querySet = QSET.load(Ordering::SeqCst);
    w.beginningOfPassWriteIndex = 0;
    w.endOfPassWriteIndex = 1;
    w
}

/// Resolve the two timestamps of the last armed pass: ms, or -1.
fn read_timestamps_ms() -> f64 {
    let Some(f) = gpu::wfns() else { return -1.0 };
    let dev = gpu::device_handle();
    let queue = gpu::queue_handle();
    let qset = QSET.load(Ordering::SeqCst);
    let resolve = QRESOLVE.load(Ordering::SeqCst);
    let staging = QSTAGING.load(Ordering::SeqCst);
    // armed only after ensure_ts made all three (a dispatch timed on two clocks); -1 otherwise
    if qset.is_null() || resolve.is_null() || staging.is_null() {
        return -1.0;
    }
    // SAFETY (the block): the device and queue are the layer's live ones and the three objects were made on that
    // device by ensure_ts; the encoder and the command buffer made here are released once
    unsafe {
        let enc = (f.wgpuDeviceCreateCommandEncoder)(dev, null());
        (f.wgpuCommandEncoderResolveQuerySet)(enc, qset, 0, 2, resolve, 0);
        (f.wgpuCommandEncoderCopyBufferToBuffer)(enc, resolve, 0, staging, 0, 16);
        let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
        (f.wgpuCommandEncoderRelease)(enc);
        (f.wgpuQueueSubmit)(queue, 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    gpu::set_map_flags(false, false);
    // SAFETY: the staging buffer is live; its map completes in the wait below, which calls the layer's map callback
    let _ = unsafe { (f.wgpuBufferMapAsync)(staging, WGPUMapMode_Read, 0, 16, gpu::map_callback()) };
    let instance = gpu::instance_handle();
    while !gpu::map_done() {
        // SAFETY (both): the device and the instance are the layer's live ones
        let _ = unsafe { (f.wgpuDevicePoll)(dev, 1, null()) };
        unsafe { (f.wgpuInstanceProcessEvents)(instance) };
    }
    if !gpu::map_ok() {
        return -1.0;
    }
    // SAFETY: the staging buffer is mapped for reading over [0, 16)
    let p = unsafe { (f.wgpuBufferGetConstMappedRange)(staging, 0, 16) };
    if p.is_null() {
        return -1.0;
    }
    let mut raw = [0u8; 16];
    // SAFETY: p points at the 16 mapped bytes, valid until the unmap below
    raw.copy_from_slice(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), 16) });
    // SAFETY: the staging buffer is mapped
    unsafe { (f.wgpuBufferUnmap)(staging) };
    let mut w0 = [0u8; 8];
    let mut w1 = [0u8; 8];
    w0.copy_from_slice(&raw[..8]);
    w1.copy_from_slice(&raw[8..]);
    let (t0, t1) = (u64::from_ne_bytes(w0), u64::from_ne_bytes(w1));
    if t1 < t0 {
        return -1.0;
    }
    // SAFETY: the queue is the layer's live one
    let period = f64::from(unsafe { (f.wgpuQueueGetTimestampPeriod)(queue) });
    f64_of_u64(t1 - t0) * period / 1e6
}

// ---- one timed dispatch ----------------------------------------------------------------------------------------------

/// Dispatch with params, sync, and time it on both clocks. Returns wall ms; `gpu_ms` is the GPU clock's, or -1.
fn timed_dispatch(kernel: i64, params: &[u8], ids: &[i64], wx: f64, two_clocks: bool, gpu_ms: &mut f64) -> Option<f64> {
    let timer = Instant::now();
    if two_clocks {
        gpu::set_pass_ts(Some(ts_writes()));
    }
    let st = gpu::stz_gpu_dispatch_params(kernel, params, ids, wx, 1.0);
    gpu::set_pass_ts(None);
    if st != Ok(gpu::OK) {
        return None;
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return None;
    }
    let wall = ms_since(timer);
    *gpu_ms = if two_clocks { read_timestamps_ms() } else { -1.0 };
    Some(wall)
}

/// Read `n` f32 from a device buffer.
fn read_f32(id: i64, n: usize) -> Option<Vec<f32>> {
    let (st, bytes) = gpu::stz_gpu_buffer_read(id, n.checked_mul(4)?);
    if st != gpu::OK {
        return None;
    }
    Some(f32s_of(&bytes))
}

struct Compare {
    maxabs: f64,
    first_bad: i64,
}

fn compare(a: &[f32], b: &[f32], band: f64) -> Compare {
    let mut maxabs = 0.0;
    let mut first_bad: i64 = -1;
    for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
        let d = (f64::from(x) - f64::from(y)).abs();
        // NaN fails the band by construction: !(d <= band)
        if !(d <= band) && first_bad < 0 {
            first_bad = i64::try_from(i).unwrap_or(i64::MAX);
        }
        if d > maxabs || d.is_nan() {
            maxabs = if d.is_nan() { f64::INFINITY } else { d };
        }
    }
    Compare { maxabs, first_bad }
}

/// Run ref and cand at one shape and compare their outputs. ids_ref's last buffer is the reference output; the
/// candidate writes `cand_out` instead.
#[allow(clippy::too_many_arguments)]
fn check_shape(
    kref: i64,
    kcand: i64,
    params: &[u8],
    ids_ref: &[i64],
    cand_out: i64,
    n: usize,
    wx_ref: f64,
    wx_cand: f64,
    band: f64,
    slot_maxabs: i32,
) -> Option<Compare> {
    let last = ids_ref.len().checked_sub(1)?;
    let mut ids_cand = ids_ref.to_vec();
    ids_cand[last] = cand_out;
    let mut dummy = 0.0;
    timed_dispatch(kref, params, ids_ref, wx_ref, false, &mut dummy)?;
    timed_dispatch(kcand, params, &ids_cand, wx_cand, false, &mut dummy)?;
    let ra = read_f32(ids_ref[last], n)?;
    let ca = read_f32(cand_out, n)?;
    let cmp = compare(&ra, &ca, band);
    put(slot_maxabs, cmp.maxabs);
    Some(cmp)
}

// ---- the primitive ---------------------------------------------------------------------------------------------------

/// Verify `kcand` against `kref`: shape A (visible) is params_a over ids_a (the last = the reference output, n_a f32
/// compared), shape B (hidden) the same with _b; both kernels dispatched with their own (wx, 1) workgroups; `reps`
/// timed alternations at shape A; `band` = the allowed |ref - cand|. The status (OK, BAD_ARG, FALLBACK, GPU_ERROR);
/// the verdict and every measurement land in the result slots. Refused (Err) where the Zig's @intFromFloat stops the
/// host.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_verify(
    kref: i64,
    kcand: i64,
    params_a: &[u8],
    ids_a: &[i64],
    n_a: f64,
    wx_ref_a: f64,
    wx_cand_a: f64,
    params_b: &[u8],
    ids_b: &[i64],
    n_b: f64,
    wx_ref_b: f64,
    wx_cand_b: f64,
    reps: f64,
    band: f64,
) -> Result<i32, String> {
    st().result = [0.0; RESULT_SLOTS];
    put(R_VERDICT, f64::from(V_ERROR));
    put(R_FIRST_BAD, -1.0);
    put(R_REF_GPU_MS, -1.0);
    put(R_CAND_GPU_MS, -1.0);
    if !gpu::is_avail() {
        gpu::count_fallback();
        return Ok(gpu::FALLBACK);
    }
    if kref <= 0 || kcand <= 0 {
        return Ok(gpu::BAD_ARG);
    }
    if ids_a.is_empty() || ids_a.len() > 8 || ids_b.is_empty() || ids_b.len() > 8 {
        return Ok(gpu::BAD_ARG);
    }
    let (la, lb) = (params_a.len(), params_b.len());
    if la == 0 || la > gpu::PARAMS_BYTES || lb == 0 || lb > gpu::PARAMS_BYTES {
        return Ok(gpu::BAD_ARG);
    }
    let na = cut_usize(n_a, "the visible shape's element count")?;
    let nb = cut_usize(n_b, "the hidden shape's element count")?;
    if na == 0 || nb == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let nreps = whole_usize(reps.max(3.0), "the repetitions")?;
    if !ensure_floors() {
        return Ok(gpu::GPU_ERROR);
    }

    // the candidate gets its OWN outputs -- a candidate must never be compared against a buffer it could have written to
    let (last_a, last_b) = (ids_a.len() - 1, ids_b.len() - 1);
    let out_a = Owned(new_buffer(gpu::raw_buffer_size(ids_a[last_a])));
    if out_a.0 == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let out_b = Owned(new_buffer(gpu::raw_buffer_size(ids_b[last_b])));
    if out_b.0 == 0 {
        return Ok(gpu::GPU_ERROR);
    }

    let (floor_bps, submit) = {
        let s = st();
        (s.floor_bps, s.submit_floor_ms)
    };
    put(R_FLOOR_GBS, floor_bps / 1e9);
    put(R_SUBMIT_FLOOR_MS, submit);
    let peak = effective_peak();
    put(R_PEAK_GFLOPS, peak / 1e9);
    let warm = st().peak_warm;
    put(R_PEAK_WARM, f64_of_usize(warm));
    put(R_REPS, f64_of_usize(nreps));
    // GK3: the declared FLOPs are this call's and nobody else's
    let flops_a = {
        let mut s = st();
        let f = s.declared_flops_a;
        s.declared_flops_a = 0.0;
        f
    };
    put(R_FLOPS, flops_a);

    // 1. correctness, visible shape (this also WARMS both kernels)
    let Some(ca) = check_shape(kref, kcand, params_a, ids_a, out_a.0, na, wx_ref_a, wx_cand_a, band, R_MAXABS_A) else {
        return Ok(gpu::GPU_ERROR);
    };
    if ca.first_bad >= 0 {
        put(R_VERDICT, f64::from(V_MISMATCH));
        put(R_FIRST_BAD, f64_of_i64(ca.first_bad));
        return Ok(gpu::OK);
    }
    // 2. correctness, HIDDEN shape -- different size, different data
    let Some(cb) = check_shape(kref, kcand, params_b, ids_b, out_b.0, nb, wx_ref_b, wx_cand_b, band, R_MAXABS_B) else {
        return Ok(gpu::GPU_ERROR);
    };
    if cb.first_bad >= 0 {
        put(R_VERDICT, f64::from(V_MISMATCH_HIDDEN));
        put(R_FIRST_BAD, f64_of_i64(cb.first_bad));
        return Ok(gpu::OK);
    }

    // 3. timing at the visible shape: alternate, warm-min, two clocks if we have them; the submit floor read again in
    //    the same moments
    let two = ensure_ts();
    let live = LiveSubmit::open();
    let mut ids_cand = ids_a.to_vec();
    ids_cand[last_a] = out_a.0;
    let mut ref_min = f64::INFINITY;
    let mut ref_max = 0.0;
    let mut cand_min = f64::INFINITY;
    let mut ref_gpu_min = f64::INFINITY;
    let mut cand_gpu_min = f64::INFINITY;
    for _ in 0..nreps {
        live.fold();
        let mut g = -1.0;
        let Some(tr) = timed_dispatch(kref, params_a, ids_a, wx_ref_a, two, &mut g) else {
            return Ok(gpu::GPU_ERROR);
        };
        if tr < ref_min {
            ref_min = tr;
        }
        if tr > ref_max {
            ref_max = tr;
        }
        if g >= 0.0 && g < ref_gpu_min {
            ref_gpu_min = g;
        }
        let mut g2 = -1.0;
        let Some(tc) = timed_dispatch(kcand, params_a, &ids_cand, wx_cand_a, two, &mut g2) else {
            return Ok(gpu::GPU_ERROR);
        };
        if tc < cand_min {
            cand_min = tc;
        }
        if g2 >= 0.0 && g2 < cand_gpu_min {
            cand_gpu_min = g2;
        }
    }
    put(R_REF_MS, ref_min);
    put(R_CAND_MS, cand_min);
    let submit = st().submit_floor_ms;
    put(R_SUBMIT_FLOOR_MS, submit);
    put(R_JITTER_MS, ref_max - ref_min);
    put(R_SPEEDUP, if cand_min > 0.0 { ref_min / cand_min } else { 0.0 });
    let have_gpu = two && ref_gpu_min < f64::INFINITY && cand_gpu_min < f64::INFINITY;
    put(R_CLOCKS, if have_gpu { 2.0 } else { 1.0 });
    if have_gpu {
        put(R_REF_GPU_MS, ref_gpu_min);
        put(R_CAND_GPU_MS, cand_gpu_min);
        put(R_SPEEDUP_GPU, if cand_gpu_min > 0.0 { ref_gpu_min / cand_gpu_min } else { 0.0 });
    }

    // 4. the roofline: bytes the candidate's bound buffers hold
    let mut bytes = 0.0;
    for &id in &ids_cand {
        bytes += f64_of_usize(gpu::raw_buffer_size(id));
    }
    put(R_BYTES, bytes);
    let (floor_bps, submit) = {
        let s = st();
        (s.floor_bps, s.submit_floor_ms)
    };
    let mut min_ms = min_possible_ms(bytes, flops_a, floor_bps, submit, peak);
    let bus_ms = min_possible_ms(bytes, 0.0, floor_bps, submit, 0.0);
    put(R_MIN_MS, min_ms);
    put(R_MIN_MS_COMPUTE, min_compute_ms(flops_a, peak));
    // a refusal by compute alone is confirmed against a peak measured now
    let faster = ref_min.min(cand_min);
    if faster < min_ms && faster >= bus_ms && !confirm_compute_refusal(flops_a, faster) {
        let p2 = effective_peak();
        put(R_PEAK_GFLOPS, p2 / 1e9);
        let warm = st().peak_warm;
        put(R_PEAK_WARM, f64_of_usize(warm));
        let (floor_bps, submit) = {
            let s = st();
            (s.floor_bps, s.submit_floor_ms)
        };
        min_ms = min_possible_ms(bytes, flops_a, floor_bps, submit, p2);
        put(R_MIN_MS, min_ms);
        put(R_MIN_MS_COMPUTE, min_compute_ms(flops_a, p2));
    }
    if faster < min_ms {
        min_ms = confirm_bus_refusal(bytes, flops_a, faster, min_ms);
        put(R_MIN_MS, min_ms);
    }
    if ref_min < min_ms {
        put(R_VERDICT, f64::from(V_REF_IMPOSSIBLE));
        return Ok(gpu::OK);
    }
    if cand_min < min_ms {
        put(R_VERDICT, f64::from(V_IMPOSSIBLE));
        return Ok(gpu::OK);
    }
    put(R_VERDICT, f64::from(V_VERIFIED));
    Ok(gpu::OK)
}

// ---- the device helpers the three device modules share ---------------------------------------------------------------

/// A device buffer freed when it goes out of scope: the Zig's `defer freeBuf(id)`.
pub(super) struct Owned(pub(super) i64);

impl Drop for Owned {
    fn drop(&mut self) {
        free_buf(self.0);
    }
}

pub(super) fn free_buf(id: i64) {
    if id != 0 {
        let _ = gpu::stz_gpu_buffer_free(id);
    }
}

/// A storage buffer of `nbytes`; 0 when none was made (no device, past the budget, refused by the device; a size the
/// layer cannot take, which no size of these modules reaches).
pub(super) fn new_buffer(nbytes: usize) -> i64 {
    gpu::stz_gpu_buffer_new(f64_of_usize(nbytes)).unwrap_or(0)
}

/// The kernel of this WGSL; 0 when it does not compile (or there is no device).
pub(super) fn compile(text: &str) -> i64 {
    gpu::stz_gpu_kernel_compile(text.as_bytes())
}

/// The ops family's dispatch: `params` at @binding(1), the buffers from @binding(2), `wx` workgroups along x. The
/// layer refuses only a workgroup count past 2^32, which no count of these modules reaches: answered BAD_ARG.
pub(super) fn dispatch(kernel: i64, params: &[u8], bufs: &[i64], wx: usize) -> i32 {
    gpu::stz_gpu_dispatch_params(kernel, params, bufs, f64_of_usize(wx), 1.0).unwrap_or(gpu::BAD_ARG)
}

/// n values of `v`, or None when the room cannot be had (the Zig's `alloc.alloc(...) catch`).
pub(super) fn try_vec<T: Clone>(n: usize, v: T) -> Option<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).ok()?;
    out.resize(n, v);
    Some(out)
}

/// The bytes of f64 values as f32 (the Zig's @floatCast into an f32 slice, then @ptrCast to bytes); None when the room
/// cannot be had.
pub(super) fn f32_bytes_from(src: &[f64]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(src.len().checked_mul(4)?).ok()?;
    for &v in src {
        out.extend_from_slice(&stz_gpucore::num::f32_of(v).to_ne_bytes());
    }
    Some(out)
}

pub(super) fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

pub(super) fn u32_bytes(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

pub(super) fn f32s_of(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub(super) fn u32s_of(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// A number the Zig converts with @intFromFloat, read by the stats input rule: a whole number of a u64, or refused (Zig
/// truncates a fraction, and stops the host on NaN, an infinity, a negative number or one past the type).
pub(super) fn whole_u64(v: f64, what: &str) -> Result<u64, String> {
    if v.is_finite() && v.fract() != 0.0 {
        return Err(format!("{what} is {v}, which is no whole number"));
    }
    stz_seam::exact_u64(v).ok_or_else(|| format!("{what} is {v}, outside the range of an unsigned 64-bit integer"))
}

/// whole_u64 for a size.
pub(super) fn whole_usize(v: f64, what: &str) -> Result<usize, String> {
    let x = whole_u64(v, what)?;
    usize::try_from(x).map_err(|_| format!("{what} is {v}, past the largest size of this machine"))
}

/// whole_u64 for a u32.
pub(super) fn whole_u32(v: f64, what: &str) -> Result<u32, String> {
    let x = whole_u64(v, what)?;
    u32::try_from(x).map_err(|_| format!("{what} is {v}, outside the range of an unsigned 32-bit integer"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// FNV-1a, 64 bits: the kernels' texts are checked against the Zig's by length and this hash.
    pub(crate) fn fnv(s: &str) -> u64 {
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
    fn whole_numbers_follow_the_input_rule() {
        assert_eq!(whole_usize(3.0, "x"), Ok(3));
        assert!(whole_usize(2.5, "x").is_err());
        assert!(whole_usize(f64::INFINITY, "x").is_err());
        assert!(whole_usize(-1.0, "x").is_err());
        assert!(whole_u32(4_294_967_296.0, "x").is_err());
        // @max(x, 1) with Zig's NaN rule, as the gates apply it
        assert_eq!(whole_usize(f64::NAN.max(1.0), "x"), Ok(1));
    }

    #[test]
    fn without_a_device_nothing_is_measured() {
        // no Init has run in this process: Wake dispatches nothing and the result slots answer 0 outside the table
        assert_eq!(stz_gpu_wake(400.0), 0);
        assert_eq!(stz_gpu_verify_result(-1), 0.0);
        assert_eq!(stz_gpu_verify_result(32), 0.0);
    }
}
