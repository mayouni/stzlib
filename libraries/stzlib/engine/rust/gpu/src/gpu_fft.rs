//! gpu_fft.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): FFT convolution as an op of the
//! device. out[0 .. na + nb - 1) = the linear convolution of a[0..na) and b[0..nb), f32 buffers: both operands packed
//! to complex and zero-padded to the transform size m (the power of two at or above na + nb - 1, at least 2),
//! Stockham radix-2 stages (one dispatch each, ping-ponging), a pointwise product, the inverse chain, the real part
//! scaled by 1/m -- 4 + 3 * log2(m) dispatches in one batched submit. The twiddles exp(-i pi k / (m/2)) come from a
//! table computed in f64 and uploaded as f32 (one cached entry, rebuilt when m changes, forgotten when the device
//! closes).
//!
//! Difference from the Zig column: a size whose sum or product passes usize (na + nb, the bytes of na, nb, na + nb - 1,
//! or a transform size past 2^63) answers BAD_ARG, where the Zig's arithmetic overflows and stops the host (or, for
//! the transform size, loops); `convolve_size` refuses it.

use crate::bridge_f::{Owned, WG, ceil_div, check_bytes, compile, dispatch_p, free_buffer, new_buffer, no_device, params, u32_of};
use crate::gpu;
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_usize, f32_of, f64_of_usize};
use stz_zmath::ZigMath;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

// real f32 -> complex (re, 0), zero-padded to m
const WGSL_PACK: &str = concat!(
    prelude!(),
    r"struct P { n : u32, m : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<f32>;
@group(0) @binding(3) var<storage, read_write> dst : array<vec2<f32>>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.m) { return; }
  var x = 0.0;
  if (i < p.n) { x = src[i]; }
  dst[i] = vec2<f32>(x, 0.0);
}"
);

// one Stockham stage; tw[k] = exp(-i*pi*k/half); sign +1 forward, -1 inverse
const WGSL_STAGE: &str = concat!(
    prelude!(),
    r"struct P { n : u32, ns : u32, sign : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<vec2<f32>>;
@group(0) @binding(3) var<storage, read_write> dst : array<vec2<f32>>;
@group(0) @binding(4) var<storage, read> tw : array<vec2<f32>>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let t = gid.x + tile.xoff * 256u;
  let half = p.n >> 1u;
  if (t >= half) { return; }
  let ns = p.ns;
  let j = t & (ns - 1u);
  let base = (t - j) << 1u;
  let a = src[t];
  let b = src[t + half];
  let w0 = tw[j * (half / ns)];
  let w = vec2<f32>(w0.x, p.sign * w0.y);
  let bw = vec2<f32>(b.x * w.x - b.y * w.y, b.x * w.y + b.y * w.x);
  dst[base + j] = a + bw;
  dst[base + j + ns] = a - bw;
}"
);

// pointwise complex product, a <- a * b
const WGSL_CMUL: &str = concat!(
    prelude!(),
    r"struct P { n : u32, p0 : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> b : array<vec2<f32>>;
@group(0) @binding(3) var<storage, read_write> a : array<vec2<f32>>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let x = a[i];
  let y = b[i];
  a[i] = vec2<f32>(x.x * y.x - x.y * y.y, x.x * y.y + x.y * y.x);
}"
);

// the real part, scaled, for the first nout samples
const WGSL_UNPACK: &str = concat!(
    prelude!(),
    r"struct P { nout : u32, pad : u32, scale : f32, pad2 : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<vec2<f32>>;
@group(0) @binding(3) var<storage, read_write> out : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.nout) { return; }
  out[i] = src[i].x * p.scale;
}"
);

/// The power of two at or above n, at least 2; None past usize.
fn next_pow2(n: usize) -> Option<usize> {
    let mut m: usize = 2;
    while m < n {
        m = m.checked_mul(2)?;
    }
    Some(m)
}

fn log2int(m: usize) -> usize {
    let mut s = 0;
    let mut v = m;
    while v > 1 {
        v >>= 1;
        s += 1;
    }
    s
}

// ---- the twiddle table ----------------------------------------------------------------------------------------------

struct Twiddles {
    id: i64,
    m: usize,
    hooked: bool,
}

static TWIDDLES: Mutex<Twiddles> = Mutex::new(Twiddles { id: 0, m: 0, hooked: false });

fn twiddles() -> MutexGuard<'static, Twiddles> {
    TWIDDLES.lock().unwrap_or_else(|p| p.into_inner())
}

fn on_device_close() {
    let mut t = twiddles();
    t.id = 0;
    t.m = 0;
}

/// exp(-i*pi*k/half) for k in [0, half), computed in f64, held as f32 on the device; 0 when it cannot be made.
fn ensure_twiddles(m: usize) -> i64 {
    let mut t = twiddles();
    if !t.hooked {
        gpu::register_device_close_hook(on_device_close);
        t.hooked = true;
    }
    if t.m == m && t.id != 0 && gpu::stz_gpu_buffer_size(t.id) >= 0.0 {
        return t.id;
    }
    free_buffer(t.id);
    t.id = 0;
    t.m = 0;
    let half = m / 2;
    let mut host = Vec::with_capacity(half * 8);
    for k in 0..half {
        let ang = -std::f64::consts::PI * f64_of_usize(k) / f64_of_usize(half);
        host.extend_from_slice(&f32_of(ang.zcos()).to_le_bytes());
        host.extend_from_slice(&f32_of(ang.zsin()).to_le_bytes());
    }
    let id = new_buffer(half * 8);
    if id == 0 {
        return 0;
    }
    if gpu::stz_gpu_buffer_write(id, &host) != gpu::OK {
        free_buffer(id);
        return 0;
    }
    t.id = id;
    t.m = m;
    id
}

/// stzenginegpuconvolvesize(na, nb): the transform size the op uses for na + nb - 1 samples (4 + 3 * log2 of it is
/// its dispatch count); 0 when na or nb is 0.
pub fn stz_gpu_convolve_size(naf: f64, nbf: f64) -> Result<f64, String> {
    let na = cut_usize(naf, "the first length")?;
    let nb = cut_usize(nbf, "the second length")?;
    if na == 0 || nb == 0 {
        return Ok(0.0);
    }
    let m = na
        .checked_add(nb)
        .and_then(|s| next_pow2(s - 1))
        .ok_or_else(|| String::from("the lengths' transform size passes this machine's sizes"))?;
    Ok(f64_of_usize(m))
}

/// stzenginegpuopconvolvereal(a, na, b, nb, out): out[0 .. na + nb - 1) = the linear convolution of a[0..na) and
/// b[0..nb). Submits one batched pass and returns; a read (or Sync) establishes completion.
pub fn stz_gpu_op_convolve_real(a: i64, naf: f64, b: i64, nbf: f64, out: i64) -> Result<i32, String> {
    if no_device() {
        return Ok(gpu::FALLBACK);
    }
    let na = cut_usize(naf, "the first length")?;
    let nb = cut_usize(nbf, "the second length")?;
    if na == 0 || nb == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let Some(need) = na.checked_add(nb).map(|s| s - 1) else { return Ok(gpu::BAD_ARG) };
    let Some(m) = next_pow2(need) else { return Ok(gpu::BAD_ARG) };
    let stages = log2int(m);
    for (id, n) in [(a, na), (b, nb), (out, need)] {
        // a size the buffer cannot hold, as gpu_fft.zig compares it (a stale id's size is -1: BAD_ARG, not STALE)
        if check_bytes(id, n.checked_mul(4)) != gpu::OK {
            return Ok(gpu::BAD_ARG);
        }
    }
    let k_pack = compile(WGSL_PACK);
    let k_stage = compile(WGSL_STAGE);
    let k_cmul = compile(WGSL_CMUL);
    let k_unpack = compile(WGSL_UNPACK);
    if k_pack == 0 || k_stage == 0 || k_cmul == 0 || k_unpack == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let tw = ensure_twiddles(m);
    if tw == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let Some(bytes) = m.checked_mul(8) else { return Ok(gpu::BAD_ARG) };
    let work = Owned((0..4).map(|_| new_buffer(bytes)).collect());
    if work.0.contains(&0) {
        return Ok(gpu::GPU_ERROR);
    }
    let (a0, a1, b0, b1) = (work.0[0], work.0[1], work.0[2], work.0[3]);
    let wx_full = ceil_div(m, WG);
    let wx_half = ceil_div(m / 2, WG);
    let m32 = u32_of(m);

    let _ = gpu::stz_gpu_batch_begin();
    let mut st = dispatch_p(k_pack, &params([u32_of(na), m32, 0, 0]), &[a, a0], wx_full);
    if st == gpu::OK {
        st = dispatch_p(k_pack, &params([u32_of(nb), m32, 0, 0]), &[b, b0], wx_full);
    }
    // forward chains, both operands
    let mut ns: u32 = 1;
    let mut s = 0;
    while st == gpu::OK && s < stages {
        let (src_a, dst_a, src_b, dst_b) = if s % 2 == 0 { (a0, a1, b0, b1) } else { (a1, a0, b1, b0) };
        let pf = params([m32, ns, 1.0f32.to_bits(), 0.0f32.to_bits()]);
        st = dispatch_p(k_stage, &pf, &[src_a, dst_a, tw], wx_half);
        if st == gpu::OK {
            st = dispatch_p(k_stage, &pf, &[src_b, dst_b, tw], wx_half);
        }
        ns <<= 1;
        s += 1;
    }
    // the spectra sit in a0/b0 iff the stage count is even
    let (spec_a, spec_b) = if stages % 2 == 0 { (a0, b0) } else { (a1, b1) };
    if st == gpu::OK {
        st = dispatch_p(k_cmul, &params([m32, 0, 0, 0]), &[spec_b, spec_a], wx_full);
    }
    // the inverse chain starts where the product sits and, phase-shifted by stages % 2, lands in a0 for either parity
    ns = 1;
    s = 0;
    while st == gpu::OK && s < stages {
        let (isrc, idst) = if (stages + s) % 2 == 0 { (a0, a1) } else { (a1, a0) };
        let pi = params([m32, ns, (-1.0f32).to_bits(), 0.0f32.to_bits()]);
        st = dispatch_p(k_stage, &pi, &[isrc, idst, tw], wx_half);
        ns <<= 1;
        s += 1;
    }
    if st == gpu::OK {
        // 1 / m in f32, as the Zig divides it; m is a power of two, exact as an f32
        let scale = 1.0f32 / f32_of(f64_of_usize(m));
        st = dispatch_p(k_unpack, &params([u32_of(need), 0, scale.to_bits(), 0.0f32.to_bits()]), &[a0, out], wx_full);
    }
    let st_end = gpu::stz_gpu_batch_end();
    // the work buffers go once the batch is submitted (the submitted pass holds its own references)
    drop(work);
    if st != gpu::OK {
        return Ok(st);
    }
    Ok(st_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_fft.zig's own test
    #[test]
    fn transform_sizes_and_stage_counts() {
        assert_eq!(next_pow2(4), Some(4));
        assert_eq!(next_pow2(5), Some(8));
        assert_eq!(next_pow2(48000 + 48000 - 1), Some(131072));
        assert_eq!(log2int(131072), 17);
        assert_eq!(stz_gpu_convolve_size(2880000.0, 48000.0), Ok(4194304.0));
        assert_eq!(stz_gpu_convolve_size(1.0, 1.0), Ok(2.0));
        assert_eq!(stz_gpu_convolve_size(0.0, 5.0), Ok(0.0));
        assert!(stz_gpu_convolve_size(-1.0, 5.0).is_err());
    }
}
