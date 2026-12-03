//! gpu_compact.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): stream compaction on the
//! device. Keep some of n f32s, packed IN ORDER at the front of the output, and say how many: `compact` keeps in[i]
//! where mask[i] is not 0 (NaN is not 0), `compact_where` where `in[i] cmp threshold` holds (0 gt, 1 ge, 2 lt, 3 le,
//! 4 eq, 5 ne; NaN compares false but for ne). FLAGS, an EXCLUSIVE SCAN of the flags (gpu_scan), a SCATTER that also
//! writes the count, in ONE submit; the count read back through a 4-byte buffer. n at most 16,777,216 (TOO_LARGE past
//! it: the scan and the count are f32); the output past the count is not written.
//!
//! The flags, the places and the count's buffer are kept between calls (the scratch), grown for a larger input,
//! given back by `stz_gpu_compact_release` and forgotten when the device closes.

use crate::bridge_f::{WG, ceil_div, check_buf, compile, dispatch_p, free_buffer, new_buffer, no_device, params, u32_of};
use crate::gpu;
use crate::gpu_scan;
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_u32, cut_usize, f32_of};

pub const MAX_N: usize = 1 << 24;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

// flags from a mask buffer: 1.0 where it is not 0
const WGSL_FLAGS_MASK: &str = concat!(
    prelude!(),
    r"struct P { n : u32, cmp : u32, thr : f32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> mask : array<f32>;
@group(0) @binding(3) var<storage, read_write> flags : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  flags[i] = select(0.0, 1.0, mask[i] != 0.0);
}"
);

// flags from a comparison of the input with a threshold
const WGSL_FLAGS_CMP: &str = concat!(
    prelude!(),
    r"struct P { n : u32, cmp : u32, thr : f32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<f32>;
@group(0) @binding(3) var<storage, read_write> flags : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let x = src[i];
  var k = false;
  switch (p.cmp) {
    case 0u: { k = x > p.thr; }
    case 1u: { k = x >= p.thr; }
    case 2u: { k = x < p.thr; }
    case 3u: { k = x <= p.thr; }
    case 4u: { k = x == p.thr; }
    default: { k = x != p.thr; }
  }
  flags[i] = select(0.0, 1.0, k);
}"
);

// a kept element writes itself at its scanned place; the last thread writes the count
const WGSL_SCATTER: &str = concat!(
    prelude!(),
    r"struct P { n : u32, cmp : u32, thr : f32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<f32>;
@group(0) @binding(3) var<storage, read> flags : array<f32>;
@group(0) @binding(4) var<storage, read> pos : array<f32>;
@group(0) @binding(5) var<storage, read_write> outv : array<f32>;
@group(0) @binding(6) var<storage, read_write> cnt : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  if (flags[i] != 0.0) { outv[u32(pos[i])] = src[i]; }
  if (i == p.n - 1u) { cnt[0] = pos[i] + flags[i]; }
}"
);

/// stzenginegpucompactdispatches(n): how many dispatches a compaction of n elements makes -- the flags, the scan's,
/// the scatter; 0 for n = 0.
pub fn stz_gpu_compact_dispatches(nf: f64) -> Result<f64, String> {
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(0.0);
    }
    Ok(2.0 + gpu_scan::stz_gpu_scan_dispatches(nf)?)
}

// ---- the scratch: the flags and the places, as long as the input, and the count's 4 bytes ---------------------------

struct Scratch {
    flags: i64,
    pos: i64,
    cnt: i64,
    /// elements the two vectors hold
    cap: usize,
    hooked: bool,
}

static SCRATCH: Mutex<Scratch> = Mutex::new(Scratch { flags: 0, pos: 0, cnt: 0, cap: 0, hooked: false });

fn scratch() -> MutexGuard<'static, Scratch> {
    SCRATCH.lock().unwrap_or_else(|p| p.into_inner())
}

fn forget(s: &mut Scratch) {
    s.flags = 0;
    s.pos = 0;
    s.cnt = 0;
    s.cap = 0;
}

/// The device-close hook: the ids die with the device.
fn on_device_close() {
    forget(&mut scratch());
}

fn scratch_free(s: &mut Scratch) {
    free_buffer(s.flags);
    free_buffer(s.pos);
    free_buffer(s.cnt);
    forget(s);
}

/// The scratch for n elements: (flags, places, count), or the status that stopped it.
fn ensure_scratch(n: usize) -> Result<(i64, i64, i64), i32> {
    let mut s = scratch();
    if !s.hooked {
        gpu::register_device_close_hook(on_device_close);
        s.hooked = true;
    }
    let live = s.flags != 0
        && gpu::stz_gpu_buffer_size(s.flags) >= 0.0
        && gpu::stz_gpu_buffer_size(s.pos) >= 0.0
        && gpu::stz_gpu_buffer_size(s.cnt) >= 0.0;
    if live && s.cap >= n {
        return Ok((s.flags, s.pos, s.cnt));
    }
    if live {
        scratch_free(&mut s);
    } else {
        forget(&mut s);
    }
    s.flags = new_buffer(n * 4);
    s.pos = new_buffer(n * 4);
    s.cnt = new_buffer(4);
    if s.flags == 0 || s.pos == 0 || s.cnt == 0 {
        let dead = gpu::stz_gpu_is_available() == 0;
        scratch_free(&mut s);
        return Err(if dead { gpu::FALLBACK } else { gpu::TOO_LARGE });
    }
    s.cap = n;
    Ok((s.flags, s.pos, s.cnt))
}

/// stzenginegpucompactrelease(): give the scratch back; the next compaction makes it again.
pub fn stz_gpu_compact_release() {
    scratch_free(&mut scratch());
}

/// The shared driver: the status, and the kept count when it is OK. `mask` is 0 for the comparison form.
fn drive(input: i64, mask: i64, out: i64, n: usize, cmp: u32, thr: f32, count: &mut f64) -> i32 {
    if no_device() {
        return gpu::FALLBACK;
    }
    if n == 0 {
        return gpu::BAD_ARG;
    }
    if n > MAX_N {
        return gpu::TOO_LARGE;
    }
    if input == out || (mask != 0 && mask == out) {
        return gpu::BAD_ARG;
    }
    let mut st = check_buf(input, n);
    if st != gpu::OK {
        return st;
    }
    st = check_buf(out, n);
    if st != gpu::OK {
        return st;
    }
    if mask != 0 {
        st = check_buf(mask, n);
        if st != gpu::OK {
            return st;
        }
    }
    let k_flags = if mask != 0 { compile(WGSL_FLAGS_MASK) } else { compile(WGSL_FLAGS_CMP) };
    let k_scatter = compile(WGSL_SCATTER);
    if k_flags == 0 || k_scatter == 0 {
        return gpu::GPU_ERROR;
    }
    let (flags, pos, cnt) = match ensure_scratch(n) {
        Ok(ids) => ids,
        Err(st) => return st,
    };
    let pl = match gpu_scan::plan_new(n) {
        Ok(pl) => pl,
        Err(st) => return st,
    };
    let p = params([u32_of(n), cmp, thr.to_bits(), 0]);
    let wx = ceil_div(n, WG);
    let _ = gpu::stz_gpu_batch_begin();
    st = if mask != 0 { dispatch_p(k_flags, &p, &[mask, flags], wx) } else { dispatch_p(k_flags, &p, &[input, flags], wx) };
    if st == gpu::OK {
        st = gpu_scan::record(&pl, flags, pos, 1);
    }
    if st == gpu::OK {
        st = dispatch_p(k_scatter, &p, &[input, flags, pos, out, cnt], wx);
    }
    let st_end = gpu::stz_gpu_batch_end();
    if st != gpu::OK {
        return st;
    }
    if st_end != gpu::OK {
        return st_end;
    }
    let (rst, bytes) = gpu::stz_gpu_buffer_read(cnt, 4);
    if rst != gpu::OK {
        return rst;
    }
    let c = f32::from_le_bytes(bytes[..4].try_into().expect("four bytes read"));
    *count = f64::from(c);
    drop(pl);
    gpu::OK
}

/// stzenginegpuopcompact(in, mask, out, n): keep in[i] where mask[i] is not 0, packed in order at the front of out;
/// the status and the kept count (0 unless OK). in, mask and out distinct buffers of at least n f32s.
pub fn stz_gpu_op_compact(input: i64, mask: i64, out: i64, nf: f64) -> Result<(i32, f64), String> {
    let n = cut_usize(nf, "the count")?;
    if mask == 0 || mask == input {
        return Ok((gpu::BAD_ARG, 0.0));
    }
    let mut cnt = 0.0;
    let st = drive(input, mask, out, n, 0, 0.0, &mut cnt);
    Ok((st, cnt))
}

/// stzenginegpuopcompactwhere(in, out, n, cmp, threshold): keep in[i] where `in[i] cmp threshold` (the threshold
/// the nearest f32); the status and the kept count.
pub fn stz_gpu_op_compact_where(input: i64, out: i64, nf: f64, cmpf: f64, thr: f64) -> Result<(i32, f64), String> {
    if cmpf < 0.0 || cmpf > 5.0 || cmpf != cmpf.floor() {
        return Ok((gpu::BAD_ARG, 0.0));
    }
    let n = cut_usize(nf, "the count")?;
    let cmp = cut_u32(cmpf, "the comparison")?;
    let mut cnt = 0.0;
    let st = drive(input, 0, out, n, cmp, f32_of(thr), &mut cnt);
    Ok((st, cnt))
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_compact.zig's own test
    #[test]
    fn a_compaction_is_two_passes_and_a_scan() {
        assert_eq!(stz_gpu_compact_dispatches(100.0), Ok(3.0));
        assert_eq!(stz_gpu_compact_dispatches(2048.0), Ok(3.0));
        assert_eq!(stz_gpu_compact_dispatches(2049.0), Ok(5.0));
        assert_eq!(stz_gpu_compact_dispatches(0.0), Ok(0.0));
        assert_eq!(MAX_N, 16777216);
    }

    #[test]
    fn the_arguments_refused_before_the_device_is_asked() {
        // no device in a unit test: what is answered before the device is asked, and the fallback after
        assert_eq!(stz_gpu_op_compact(1, 0, 2, 4.0), Ok((gpu::BAD_ARG, 0.0)));
        assert_eq!(stz_gpu_op_compact(1, 1, 2, 4.0), Ok((gpu::BAD_ARG, 0.0)));
        assert!(stz_gpu_op_compact(1, 3, 2, -1.0).is_err());
        assert_eq!(stz_gpu_op_compact(1, 3, 2, 4.0), Ok((gpu::FALLBACK, 0.0)));
        assert_eq!(stz_gpu_op_compact_where(1, 2, 4.0, 6.0, 0.0), Ok((gpu::BAD_ARG, 0.0)));
        assert_eq!(stz_gpu_op_compact_where(1, 2, 4.0, 1.5, 0.0), Ok((gpu::BAD_ARG, 0.0)));
        assert_eq!(stz_gpu_op_compact_where(1, 2, 4.0, f64::NAN, 0.0), Ok((gpu::BAD_ARG, 0.0)));
        assert_eq!(stz_gpu_op_compact_where(1, 2, 4.0, 5.0, 0.0), Ok((gpu::FALLBACK, 0.0)));
    }
}
