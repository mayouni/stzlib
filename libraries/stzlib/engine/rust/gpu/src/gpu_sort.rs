//! gpu_sort.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): the radix sort on the device.
//! n f32 keys, ascending or descending, STABLY, alone, with values that follow them, or as the permutation that
//! sorts them (indices from 0, as f32). Least-significant-digit radix sort, four bits a digit, eight passes, each a
//! LOCAL sort of a group's 256 keys, an exclusive SCAN of the digit table (gpu_scan) and a SCATTER; the key turned
//! into an unsigned integer ordered like the float first (so -0 sorts before +0, a positive NaN after +inf and a
//! negative one before -inf) and back last. One batched submit of 2 + 8 * (2 + the table's scan) dispatches. n at
//! most 16,777,216 (TOO_LARGE past it). The ping-pong vectors and the tables are kept between calls, given back by
//! `stz_gpu_sort_release`, forgotten when the device closes.

use crate::bridge_f::{Owned, WG, ceil_div, check_buf, compile, dispatch_p, free_buffer, new_buffer, no_device, params, u32_of};
use crate::gpu;
use crate::gpu_scan;
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_usize, f64_of_usize};

const BINS: usize = 16;
const PASSES: usize = 8;
pub const MAX_N: usize = 1 << 24;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

// keys -> orderable unsigned integers into X; the values follow (mode 1) or become the index (mode 2)
const WGSL_PREP: &str = concat!(
    prelude!(),
    r"struct P { n : u32, desc : u32, mode : u32, c : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> kin : array<u32>;
@group(0) @binding(3) var<storage, read> vin : array<f32>;
@group(0) @binding(4) var<storage, read_write> xk : array<u32>;
@group(0) @binding(5) var<storage, read_write> xv : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let u = kin[i];
  var o = u ^ select(0x80000000u, 0xFFFFFFFFu, (u >> 31u) == 1u);
  if (p.desc == 1u) { o = ~o; }
  xk[i] = o;
  if (p.mode == 1u) { xv[i] = vin[i]; }
  if (p.mode == 2u) { xv[i] = f32(i); }
}"
);

// one pass, phase one: a group sorts its keys by the digit, in place, and counts the digits (SORT-V2: each key ranked
// among its digit's keys by a bit mask)
const WGSL_LOCAL: &str = concat!(
    prelude!(),
    r"struct P { n : u32, shift : u32, nb : u32, pairs : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read_write> xk : array<u32>;
@group(0) @binding(3) var<storage, read_write> xv : array<f32>;
@group(0) @binding(4) var<storage, read_write> counts : array<f32>;
@group(0) @binding(5) var<storage, read_write> starts : array<f32>;
var<workgroup> masks : array<atomic<u32>, 128>;
var<workgroup> tot : array<u32, 16>;
var<workgroup> st : array<u32, 16>;
var<workgroup> kb : array<u32, 256>;
var<workgroup> vb : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let g = wid.x + tile.xoff;
  let i = g * 256u + l;
  var k = 0xFFFFFFFFu;
  var v = 0.0;
  if (i < p.n) {
    k = xk[i];
    if (p.pairs == 1u) { v = xv[i]; }
  }
  if (l < 128u) { atomicStore(&masks[l], 0u); }
  workgroupBarrier();
  let d = (k >> p.shift) & 15u;
  let row = l / 32u;
  let lane = l % 32u;
  atomicOr(&masks[row * 16u + d], 1u << lane);
  workgroupBarrier();
  let r = countOneBits(atomicLoad(&masks[row * 16u + d]) & ((1u << lane) - 1u));
  workgroupBarrier();
  if (l < 16u) {
    var run = 0u;
    for (var w = 0u; w < 8u; w = w + 1u) {
      let c = countOneBits(atomicLoad(&masks[w * 16u + l]));
      atomicStore(&masks[w * 16u + l], run);
      run = run + c;
    }
    tot[l] = run;
  }
  workgroupBarrier();
  if (l == 0u) {
    var run = 0u;
    for (var t = 0u; t < 16u; t = t + 1u) { st[t] = run; run = run + tot[t]; }
  }
  workgroupBarrier();
  let pos = st[d] + atomicLoad(&masks[row * 16u + d]) + r;
  kb[pos] = k;
  if (p.pairs == 1u) { vb[pos] = v; }
  if (l < 16u) {
    counts[l * p.nb + g] = f32(tot[l]);
    starts[l * p.nb + g] = f32(st[l]);
  }
  workgroupBarrier();
  if (i < p.n) {
    xk[i] = kb[l];
    if (p.pairs == 1u) { xv[i] = vb[l]; }
  }
}"
);

// one pass, phase three: every key lands at its group's offset for its digit plus its place in the group's run
const WGSL_SCATTER: &str = concat!(
    prelude!(),
    r"struct P { n : u32, shift : u32, nb : u32, pairs : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> xk : array<u32>;
@group(0) @binding(3) var<storage, read> xv : array<f32>;
@group(0) @binding(4) var<storage, read> offs : array<f32>;
@group(0) @binding(5) var<storage, read> starts : array<f32>;
@group(0) @binding(6) var<storage, read_write> yk : array<u32>;
@group(0) @binding(7) var<storage, read_write> yv : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let g = i / 256u;
  let l = i % 256u;
  let k = xk[i];
  let d = (k >> p.shift) & 15u;
  let dest = u32(offs[d * p.nb + g]) + l - u32(starts[d * p.nb + g]);
  yk[dest] = k;
  if (p.pairs == 1u) { yv[dest] = xv[i]; }
}"
);

// orderable integers back to floats; the keys out (modes 0, 1), the values out (modes 1, 2)
const WGSL_FINISH: &str = concat!(
    prelude!(),
    r"struct P { n : u32, desc : u32, mode : u32, c : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> xk : array<u32>;
@group(0) @binding(3) var<storage, read> xv : array<f32>;
@group(0) @binding(4) var<storage, read_write> ok : array<u32>;
@group(0) @binding(5) var<storage, read_write> ov : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  var o = xk[i];
  if (p.desc == 1u) { o = ~o; }
  if (p.mode != 2u) { ok[i] = o ^ select(0xFFFFFFFFu, 0x80000000u, (o >> 31u) == 1u); }
  if (p.mode != 0u) { ov[i] = xv[i]; }
}"
);

/// The key a float becomes: an unsigned integer ordered like the float, ascending or descending.
pub fn orderable(bits: u32, desc: bool) -> u32 {
    let o = bits ^ if bits >> 31 == 1 { 0xFFFF_FFFF } else { 0x8000_0000 };
    if desc { !o } else { o }
}

/// The float bits a key came from.
pub fn unorderable(key: u32, desc: bool) -> u32 {
    let o = if desc { !key } else { key };
    o ^ if o >> 31 == 1 { 0x8000_0000 } else { 0xFFFF_FFFF }
}

/// stzenginegpusortdispatches(n): how many dispatches a sort of n elements makes -- the keys in, eight passes of a
/// local sort, a scan of the table and a scatter, and the keys out; 0 for n = 0.
pub fn stz_gpu_sort_dispatches(nf: f64) -> Result<f64, String> {
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(0.0);
    }
    let table = f64_of_usize(BINS * ceil_div(n, WG));
    Ok(2.0 + 8.0 * (2.0 + gpu_scan::stz_gpu_scan_dispatches(table)?))
}

// ---- the scratch: two ping-pong vectors of keys and of values, three tables, kept between calls ---------------------

struct Scratch {
    xk: i64,
    yk: i64,
    xv: i64,
    yv: i64,
    counts: i64,
    starts: i64,
    offs: i64,
    /// elements the vectors hold
    cap: usize,
    /// whether the value vectors are real
    pairs: bool,
    hooked: bool,
}

static SCRATCH: Mutex<Scratch> =
    Mutex::new(Scratch { xk: 0, yk: 0, xv: 0, yv: 0, counts: 0, starts: 0, offs: 0, cap: 0, pairs: false, hooked: false });

fn scratch() -> MutexGuard<'static, Scratch> {
    SCRATCH.lock().unwrap_or_else(|p| p.into_inner())
}

fn forget(s: &mut Scratch) {
    s.xk = 0;
    s.yk = 0;
    s.xv = 0;
    s.yv = 0;
    s.counts = 0;
    s.starts = 0;
    s.offs = 0;
    s.cap = 0;
    s.pairs = false;
}

fn on_device_close() {
    forget(&mut scratch());
}

fn scratch_free(s: &mut Scratch) {
    for id in [s.xk, s.yk, s.xv, s.yv, s.counts, s.starts, s.offs] {
        free_buffer(id);
    }
    forget(s);
}

fn alive(id: i64) -> bool {
    id != 0 && gpu::stz_gpu_buffer_size(id) >= 0.0
}

fn all_alive(s: &Scratch) -> bool {
    alive(s.xk) && alive(s.yk) && alive(s.xv) && alive(s.yv) && alive(s.counts) && alive(s.starts) && alive(s.offs)
}

/// The ids of the scratch: xk, yk, xv, yv, counts, starts, offs.
type Ids = [i64; 7];

fn ensure_scratch(n: usize, pairs: bool) -> Result<Ids, i32> {
    let mut s = scratch();
    if !s.hooked {
        gpu::register_device_close_hook(on_device_close);
        s.hooked = true;
    }
    let live = all_alive(&s);
    if live && s.cap >= n && (s.pairs || !pairs) {
        return Ok([s.xk, s.yk, s.xv, s.yv, s.counts, s.starts, s.offs]);
    }
    if live {
        scratch_free(&mut s);
    } else {
        forget(&mut s);
    }
    let vbytes = if pairs { n * 4 } else { 4 };
    let tbytes = BINS * ceil_div(n, WG) * 4;
    s.xk = new_buffer(n * 4);
    s.yk = new_buffer(n * 4);
    s.xv = new_buffer(vbytes);
    s.yv = new_buffer(vbytes);
    s.counts = new_buffer(tbytes);
    s.starts = new_buffer(tbytes);
    s.offs = new_buffer(tbytes);
    if !all_alive(&s) {
        let dead = gpu::stz_gpu_is_available() == 0;
        scratch_free(&mut s);
        return Err(if dead { gpu::FALLBACK } else { gpu::TOO_LARGE });
    }
    s.cap = n;
    s.pairs = pairs;
    Ok([s.xk, s.yk, s.xv, s.yv, s.counts, s.starts, s.offs])
}

/// stzenginegpusortrelease(): give the scratch back; the next sort makes it again.
pub fn stz_gpu_sort_release() {
    scratch_free(&mut scratch());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Keys,
    Pairs,
    Arg,
}

/// The shared driver. kin: the keys; vin: the values of a pairs sort (else 0); ok / ov: the outputs (ok is 0 for an
/// argsort, ov is 0 for a keys-only sort).
fn drive(mode: Mode, kin: i64, vin: i64, ok: i64, ov: i64, n: usize, desc: bool) -> i32 {
    if no_device() {
        return gpu::FALLBACK;
    }
    if n == 0 {
        return gpu::BAD_ARG;
    }
    if n > MAX_N {
        return gpu::TOO_LARGE;
    }
    // every buffer the caller names must be a different one: WebGPU forbids a buffer read and written in one dispatch
    let ids = [kin, vin, ok, ov];
    for (i, &a) in ids.iter().enumerate() {
        if a == 0 {
            continue;
        }
        if ids[i + 1..].iter().any(|&b| b != 0 && a == b) {
            return gpu::BAD_ARG;
        }
    }
    let mut st = check_buf(kin, n);
    if st != gpu::OK {
        return st;
    }
    for id in [vin, ok, ov] {
        if id != 0 {
            st = check_buf(id, n);
            if st != gpu::OK {
                return st;
            }
        }
    }
    let k_prep = compile(WGSL_PREP);
    let k_local = compile(WGSL_LOCAL);
    let k_scatter = compile(WGSL_SCATTER);
    let k_finish = compile(WGSL_FINISH);
    if k_prep == 0 || k_local == 0 || k_scatter == 0 || k_finish == 0 {
        return gpu::GPU_ERROR;
    }
    let pairs = mode != Mode::Keys;
    let [xk, yk, xv, yv, counts, starts, offs] = match ensure_scratch(n, pairs) {
        Ok(ids) => ids,
        Err(st) => return st,
    };
    let nb = ceil_div(n, WG);
    let table = BINS * nb;
    let pl = match gpu_scan::plan_new(table) {
        Ok(pl) => pl,
        Err(st) => return st,
    };
    // stand-ins for the buffers a mode does not use, distinct from each other and from everything else
    let mut dummy = Owned::default();
    if vin == 0 || ok == 0 || ov == 0 {
        dummy.0.push(new_buffer(4));
        dummy.0.push(new_buffer(4));
        if dummy.0.contains(&0) {
            return gpu::TOO_LARGE;
        }
    }
    let d0 = dummy.0.first().copied().unwrap_or(0);
    let d1 = dummy.0.get(1).copied().unwrap_or(0);
    let in_v = if vin != 0 { vin } else { d0 };
    let out_k = if ok != 0 { ok } else { d0 };
    let out_v = if ov != 0 { ov } else { d1 };

    let wx = ceil_div(n, WG);
    let mode_word: u32 = match mode {
        Mode::Keys => 0,
        Mode::Pairs => 1,
        Mode::Arg => 2,
    };
    let p0 = params([u32_of(n), u32::from(desc), mode_word, 0]);
    let _ = gpu::stz_gpu_batch_begin();
    st = dispatch_p(k_prep, &p0, &[kin, in_v, xk, xv], wx);
    let mut pass = 0;
    while st == gpu::OK && pass < PASSES {
        let (src_k, dst_k, src_v, dst_v) = if pass % 2 == 0 { (xk, yk, xv, yv) } else { (yk, xk, yv, xv) };
        let pp = params([u32_of(n), u32_of(4 * pass), u32_of(nb), u32::from(pairs)]);
        st = dispatch_p(k_local, &pp, &[src_k, src_v, counts, starts], wx);
        if st == gpu::OK {
            st = gpu_scan::record(&pl, counts, offs, 1);
        }
        if st == gpu::OK {
            st = dispatch_p(k_scatter, &pp, &[src_k, src_v, offs, starts, dst_k, dst_v], wx);
        }
        pass += 1;
    }
    // eight passes is even: the sorted keys are back in the buffer they began in
    if st == gpu::OK {
        st = dispatch_p(k_finish, &p0, &[xk, xv, out_k, out_v], wx);
    }
    let st_end = gpu::stz_gpu_batch_end();
    drop(dummy);
    drop(pl);
    if st != gpu::OK { st } else { st_end }
}

/// stzenginegpuopsort(in, out, n, desc): out = the n keys of in, sorted (ascending, or descending when desc is not
/// 0), stably.
pub fn stz_gpu_op_sort(input: i64, out: i64, nf: f64, descf: f64) -> Result<i32, String> {
    if out == 0 || input == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let n = cut_usize(nf, "the count")?;
    Ok(drive(Mode::Keys, input, 0, out, 0, n, descf != 0.0))
}

/// stzenginegpuopsortpairs(keys, vals, outKeys, outVals, n, desc): the keys sorted into outKeys, each value carried
/// with its key into outVals.
pub fn stz_gpu_op_sort_pairs(keys: i64, vals: i64, out_keys: i64, out_vals: i64, nf: f64, descf: f64) -> Result<i32, String> {
    if keys == 0 || vals == 0 || out_keys == 0 || out_vals == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let n = cut_usize(nf, "the count")?;
    Ok(drive(Mode::Pairs, keys, vals, out_keys, out_vals, n, descf != 0.0))
}

/// stzenginegpuopargsort(keys, outIdx, n, desc): outIdx[k] = the 0-based place in keys of the k-th smallest (largest)
/// key, ties in their original order.
pub fn stz_gpu_op_argsort(keys: i64, out_idx: i64, nf: f64, descf: f64) -> Result<i32, String> {
    if keys == 0 || out_idx == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let n = cut_usize(nf, "the count")?;
    Ok(drive(Mode::Arg, keys, 0, 0, out_idx, n, descf != 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_sort.zig's own tests
    #[test]
    fn the_orderable_key_orders_like_the_float_and_turns_back() {
        let f = [f32::NEG_INFINITY, -3.5, -1.0, -f32::MIN_POSITIVE, -0.0, 0.0, f32::MIN_POSITIVE, 1.0, 2.5, f32::INFINITY];
        for w in f.windows(2) {
            assert!(orderable(w[0].to_bits(), false) < orderable(w[1].to_bits(), false));
            assert!(orderable(w[0].to_bits(), true) > orderable(w[1].to_bits(), true));
        }
        for x in f {
            assert_eq!(unorderable(orderable(x.to_bits(), false), false), x.to_bits());
            assert_eq!(unorderable(orderable(x.to_bits(), true), true), x.to_bits());
        }
        assert!(orderable(0x7FC0_0000, false) > orderable(f32::INFINITY.to_bits(), false));
        assert!(orderable(0xFFC0_0000, false) < orderable(f32::NEG_INFINITY.to_bits(), false));
    }

    #[test]
    fn a_sort_is_a_handful_of_passes() {
        assert_eq!(stz_gpu_sort_dispatches(0.0), Ok(0.0));
        assert_eq!(stz_gpu_sort_dispatches(100.0), Ok(26.0));
        assert_eq!(stz_gpu_sort_dispatches(128.0 * 256.0), Ok(26.0));
        assert_eq!(stz_gpu_sort_dispatches(129.0 * 256.0), Ok(2.0 + 8.0 * 5.0));
        assert_eq!(stz_gpu_sort_dispatches(16777216.0), Ok(2.0 + 8.0 * 5.0));
    }
}
