//! The SigLIP vision tower resident on the GPU: neural_vit.zig at stzlib 9f08c4dec, function for function (IM8a). The
//! page's patches go up once, every LayerNorm, projection, attention, GELU and residual join of the layers is a dispatch
//! in batched passes (a submit every three layers, as a precaution against Windows' 2-second device reset), and only
//! the hidden state comes back, for the connector's pixel shuffle on the host and its one matmul.
//!
//! Built from the backbone's kernels (backbone.rs), plus an elementwise ADD (the pre-LayerNorm residual joins and the
//! position embedding) and the FLASH attention (32 query rows of one head a workgroup, keys and values in 16-key tiles
//! through workgroup memory, the softmax online), whose texts are in kernels.rs. The tower's caller is part H's
//! vision-language model (vlm.zig's encode), which hands it the projector's ggml context and sizes (`Spec`) and runs the
//! CPU graph whenever this answers false.
//!
//! The Zig's file-level vars are one static Mutex; the backbone's state (its matmul's f16 switch and weight bytes) is
//! borrowed for the pass, the tower's lock taken first.
//!
//! Difference from the Zig: the GPU layer's first error of a declined pass is kept whole (the Zig keeps 600 bytes).

use crate::part_i::backbone::{self, Bb, ceil_div, dispatch_p, ln_step, mm_bias, n_params};
use crate::part_i::kernels::{WGSL_ADD, WGSL_ADD_LN, WGSL_FLASH, WGSL_GELU};
use crate::part_i::router::{self, T, dequant_rows, dim, f32_bytes, try_floats};
use stz_gpuops::ops;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;
use stz_gpucore::gpu;
use stz_gpucore::num::{f32_of, f64_of_u64, f64_of_usize};

pub const MAX_PATCHES: usize = 1024;

/// What the tower is, read from the projector by part H.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// the projector's ggml context (its tensors, by name), by address
    pub ctx: usize,
    pub n_layer: usize,
    pub hidden: usize,
    pub heads: usize,
    pub image: usize,
    pub patch: usize,
    pub scale: usize,
    pub eps: f32,
    pub n_out: usize,
}

const K_MM: usize = 0;
const K_LN: usize = 2;
const K_GELU: usize = 3;
const K_ADD: usize = 4;
const SLOTS: usize = 256;

#[derive(Clone, Copy, Default)]
struct Slot {
    key: usize,
    id: i64,
    transposed: bool,
}

struct Vit {
    /// ON by default (measured 2.6 to 3.5 times faster on a page, IM8a)
    on: bool,
    views: f64,
    last_ms: f64,
    /// the stage the last forward reached: 0 none, 1 eligible, 2 device, 3 kernels, 4 weights named, 5 buffers, 6 pass
    /// enqueued, 7 synced, 8 hidden read, 9 connector enqueued, 10 done
    stage: f64,
    msg: Vec<u8>,
    /// ms of the last forward: the host's im2col and upload, the GPU pass, the readback + shuffle + connector
    phase: [f64; 3],
    /// PROFILING ONLY: kernel families left out (1 attention, 2 LayerNorm, 4 GELU, 8 add, 16 matmul)
    skip: u32,
    /// the first step of the pass that returned false (0 none)
    fail: f64,
    att_kernel: i64,
    kernels: [i64; 5],
    variants_done: bool,
    slots: [Slot; SLOTS],
    slot_n: usize,
    bufs: [i64; 9],
    buf_cap: [usize; 9],
}

static VIT: Mutex<Vit> = Mutex::new(Vit {
    on: true,
    views: 0.0,
    last_ms: 0.0,
    stage: 0.0,
    msg: Vec::new(),
    phase: [0.0; 3],
    skip: 0,
    fail: 0.0,
    att_kernel: 0,
    kernels: [0; 5],
    variants_done: false,
    slots: [Slot { key: 0, id: 0, transposed: false }; SLOTS],
    slot_n: 0,
    bufs: [0; 9],
    buf_cap: [0; 9],
});

fn vit() -> MutexGuard<'static, Vit> {
    VIT.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------- knobs and counters

pub fn set_enabled(on: bool) {
    vit().on = on;
}

pub fn enabled() -> bool {
    vit().on
}

pub fn set_skip(m: u32) {
    vit().skip = m;
}

/// The GPU layer's first error of the last forward (what a declined pass said), empty when none.
pub fn message() -> Vec<u8> {
    vit().msg.clone()
}

/// [views made, ms of the last, the stage it reached, its first failed step, its three phases]
pub fn stats() -> [f64; 7] {
    let v = vit();
    [v.views, v.last_ms, v.stage, v.fail, v.phase[0], v.phase[1], v.phase[2]]
}

/// The projector was freed or another one loaded: its weights are not valid any more.
pub fn invalidate() {
    let mut v = vit();
    for i in 0..v.slot_n {
        let _ = gpu::stz_gpu_buffer_free(v.slots[i].id);
    }
    v.slots = [Slot::default(); SLOTS];
    v.slot_n = 0;
}

// ---------------------------------------------------------------- kernels, residency

fn att_kernel(v: &mut Vit) -> i64 {
    if v.att_kernel == 0 {
        v.att_kernel = gpu::stz_gpu_kernel_compile(WGSL_FLASH.as_bytes());
    }
    v.att_kernel
}

fn kernels(v: &mut Vit) -> bool {
    if v.kernels[0] != 0 {
        return true;
    }
    // slot 1 repeats the LayerNorm text: the attention kernel is compiled by att_kernel()
    let srcs = [ops::mm_source(ops::MM_GENERIC, true), WGSL_ADD_LN, WGSL_ADD_LN, WGSL_GELU, WGSL_ADD];
    for (i, src) in srcs.into_iter().enumerate() {
        v.kernels[i] = gpu::stz_gpu_kernel_compile(src.as_bytes());
        if v.kernels[i] == 0 {
            v.kernels[0] = 0;
            return false;
        }
    }
    true
}

/// The tower's shapes MEASURED 6.3 times faster at the register-tiled 8 x 8 variant: the first forward files it for
/// any of them the table leaves at the generic; a verdict someone else filed is never overwritten.
fn prefer_reg8(m: usize, n: usize, k: usize) {
    let (fm, fn_, fk) = (f64_of_usize(m), f64_of_usize(n), f64_of_usize(k));
    if ops::stz_gpu_variant_get(b"matmul", fm, fn_, fk) == 0.0 {
        let _ = ops::stz_gpu_variant_set(b"matmul", fm, fn_, fk, f64_of_usize(ops::MM_REG8));
    }
}

fn scratch(v: &mut Vit, i: usize, need: usize) -> i64 {
    if v.bufs[i] != 0 && v.buf_cap[i] >= need {
        return v.bufs[i];
    }
    if v.bufs[i] != 0 {
        let _ = gpu::stz_gpu_buffer_free(v.bufs[i]);
    }
    v.bufs[i] = gpu::stz_gpu_buffer_new(f64_of_usize(need)).unwrap_or(0);
    v.buf_cap[i] = if v.bufs[i] != 0 { need } else { 0 };
    v.bufs[i]
}

/// A weight on the device: as an n-row matrix of k floats (a 4-D patch kernel is read as the matrix its memory order
/// is: ne0 * ne1 * ne2 floats a row, ne3 rows, F32 only), transposed to [k][n] when it is a matmul's B.
///
/// # Safety
/// `w` describes a live tensor of the projector.
unsafe fn resident(v: &mut Vit, w: &T, transpose: bool) -> i64 {
    let key = w.data.addr();
    for s in &v.slots[..v.slot_n] {
        if s.key == key && s.transposed == transpose {
            return s.id;
        }
    }
    if v.slot_n == SLOTS {
        return 0;
    }
    let mut k = dim(w.ne[0]);
    let mut n = if w.ne[1] > 0 { dim(w.ne[1]) } else { 1 };
    let four_d = w.ne[3] > 1 || w.ne[2] > 1;
    if four_d {
        // the patch kernel: only F32 is read this way (its rows are not ggml rows of one type block)
        if w.ty != g::GGML_TYPE_F32 {
            return 0;
        }
        let Some(kk) = dim(w.ne[0]).checked_mul(dim(w.ne[1])).and_then(|x| x.checked_mul(dim(w.ne[2]))) else { return 0 };
        k = kk;
        n = dim(w.ne[3]);
    }
    let Some(total) = k.checked_mul(n) else { return 0 };
    let Some(mut rows) = try_floats(total) else { return 0 };
    if four_d {
        // SAFETY: an F32 tensor of total values at data.
        unsafe { std::ptr::copy_nonoverlapping(w.data.cast::<u8>(), rows.as_mut_ptr().cast::<u8>(), total * 4) };
    } else if !unsafe { dequant_rows(w, &mut rows, k, n) } {
        // SAFETY (the call above): as this function's contract says
        return 0;
    }
    let upload = if transpose {
        let Some(mut t) = try_floats(total) else { return 0 };
        for row in 0..n {
            for col in 0..k {
                t[col * n + row] = rows[row * k + col];
            }
        }
        t
    } else {
        rows
    };
    let id = gpu::stz_gpu_buffer_new(f64_of_usize(total * 4)).unwrap_or(0);
    if id == 0 {
        return 0;
    }
    if gpu::stz_gpu_buffer_write(id, &f32_bytes(&upload)) != gpu::OK {
        let _ = gpu::stz_gpu_buffer_free(id);
        return 0;
    }
    let at = v.slot_n;
    v.slots[at] = Slot { key, id, transposed: transpose };
    v.slot_n += 1;
    id
}

fn ms_since(t: Instant) -> f64 {
    f64_of_u64(u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)) / 1e6
}

// ---------------------------------------------------------------- the pass

/// The tower and the connector for one picture: `input` is 3 x image x image floats (channel-major), `out` is
/// (image / patch / scale)^2 rows of n_out floats. True when the device did it; false leaves `out` untouched and the
/// caller runs the CPU graph.
pub fn forward(s: &Spec, input: &[f32], out: &mut [f32]) -> bool {
    let mut v = vit();
    if !v.on {
        return false;
    }
    let t0 = Instant::now();
    v.stage = 0.0;
    v.fail = 0.0;
    v.msg.clear();
    gpu::clear_errors();
    let d = s.hidden;
    let sz = s.image;
    let p = s.patch;
    if p == 0 {
        return false;
    }
    let gside = sz / p;
    let n_pat = gside * gside;
    let h = s.heads;
    if n_pat > MAX_PATCHES || n_pat == 0 || d == 0 || h == 0 || d % h != 0 || s.scale == 0 || gside % s.scale != 0 {
        return false;
    }
    let hd = d / h;
    if hd != 64 {
        // the attention kernel is written for 64-wide heads
        return false;
    }
    let k_in = 3 * p * p;
    let n_tok_out = n_pat / (s.scale * s.scale);
    let (Some(in_len), Some(out_len)) = (sz.checked_mul(sz).and_then(|x| x.checked_mul(3)), n_tok_out.checked_mul(s.n_out)) else {
        return false;
    };
    if input.len() != in_len || out.len() != out_len {
        return false;
    }
    v.stage = 1.0;
    if !router::ensure_device_pub() {
        return false;
    }
    v.stage = 2.0;
    if !kernels(&mut v) {
        return false;
    }
    v.stage = 3.0;
    let mut b = backbone::bb();
    b.half = false;
    let ctx = s.ctx;

    // the MLP's two layers are named either way round in a projector file: the one that reads D is the first
    let (Some(up0), Some(dn0)) = (backbone::tensor(ctx, "v.blk.0.ffn_up.weight"), backbone::tensor(ctx, "v.blk.0.ffn_down.weight")) else {
        return false;
    };
    let swap = i64::try_from(d).map_or(true, |dd| up0.ne[0] != dd);
    let n_ffn = dim(if swap { dn0.ne[1] } else { up0.ne[1] });

    v.stage = 4.0;
    let mut tp = Instant::now();
    // ---- the patches, im2col'd on the host: row (py, px) = the 3 x P x P pixels under that patch, channel-major
    let Some(mut a) = n_pat.checked_mul(k_in).and_then(try_floats) else { return false };
    for py in 0..gside {
        for px in 0..gside {
            let row = py * gside + px;
            for ch in 0..3 {
                for kh in 0..p {
                    let src = ch * sz * sz + (py * p + kh) * sz + px * p;
                    let dst = row * k_in + ch * p * p + kh * p;
                    a[dst..dst + p].copy_from_slice(&input[src..src + p]);
                }
            }
        }
    }
    let Some(act) = n_pat.checked_mul(d).and_then(|x| x.checked_mul(4)) else { return false };
    let Some(ffn_bytes) = n_pat.checked_mul(n_ffn).and_then(|x| x.checked_mul(4)) else { return false };
    let bx = scratch(&mut v, 0, act);
    let by = scratch(&mut v, 1, act);
    let bq = scratch(&mut v, 2, act);
    let bk = scratch(&mut v, 3, act);
    let bv = scratch(&mut v, 4, act);
    let bt = scratch(&mut v, 5, act);
    let bf = scratch(&mut v, 6, ffn_bytes);
    let ba = scratch(&mut v, 7, n_pat * k_in * 4);
    if [bx, by, bq, bk, bv, bt, bf, ba].contains(&0) {
        return false;
    }
    if gpu::stz_gpu_buffer_write(ba, &f32_bytes(&a)) != gpu::OK {
        return false;
    }

    v.stage = 5.0;
    if !v.variants_done {
        // the patch embedding and the four projections (n = D, k = D or K)
        prefer_reg8(n_pat, d, k_in);
        prefer_reg8(n_pat, d, d);
        prefer_reg8(n_pat, n_ffn, d);
        prefer_reg8(n_pat, d, n_ffn);
        prefer_reg8(n_tok_out, s.n_out, d * s.scale * s.scale);
        v.variants_done = true;
    }
    let scale: f32 = 1.0 / f32_of(f64_of_usize(hd)).sqrt();
    let skip = v.skip;
    let skipped = |bit: u32| skip & bit != 0;
    let mut ok = true;
    v.phase[0] = ms_since(tp);
    tp = Instant::now();
    if gpu::stz_gpu_batch_begin() != gpu::OK {
        return false;
    }
    let km = v.kernels[K_MM];
    let kln = v.kernels[K_LN];
    let kgelu = v.kernels[K_GELU];
    let kadd = v.kernels[K_ADD];
    // a weight of the projector, resident (0 when it is not there)
    // SAFETY (each call): the projector's tensors, live while part H holds it for this encode.
    let rid = |v: &mut Vit, name: String, transpose: bool| -> i64 {
        match backbone::tensor(ctx, &name) {
            Some(t) => unsafe { resident(v, &t, transpose) },
            None => 0,
        }
    };
    let Some(addp) = n_params(n_pat * d, 0) else { return false };
    let add_wg = ceil_div(n_pat * d, 256);
    let fail_at = |v: &mut Vit, ok: bool, step: f64| {
        if !ok && v.fail == 0.0 {
            v.fail = step;
        }
    };
    // a matmul of the pass: the weight and its bias made resident only when the step runs (the Zig's `and` / `or`)
    let mm = |v: &mut Vit, b: &mut Bb, wname: String, bname: String, a: i64, out: i64, m: usize, k: usize, n: usize| -> bool {
        let w = rid(v, wname, true);
        let bi = rid(v, bname, false);
        mm_bias(b, km, a, w, bi, out, m, k, n)
    };
    let ln = |v: &mut Vit, wname: String, bname: String| -> bool {
        let w = rid(v, wname, false);
        let bi = rid(v, bname, false);
        ln_step(kln, bx, bx, w, bi, by, n_pat, d, s.eps, 0)
    };
    // the patch embedding (a matmul over the patches) and the position embedding
    ok = ok && (skipped(16) || mm(&mut v, &mut b, "v.patch_embd.weight".into(), "v.patch_embd.bias".into(), ba, bx, n_pat, k_in, d));
    fail_at(&mut v, ok, 1.0);
    let pos = rid(&mut v, "v.position_embd.weight".into(), false);
    if pos == 0 {
        ok = false;
    }
    ok = ok && (skipped(8) || dispatch_p(kadd, &addp, &[bx, pos], add_wg, 1));
    fail_at(&mut v, ok, 2.0);

    let mut l = 0;
    while l < s.n_layer && ok {
        // x = x + O(attention(LN1(x)))
        ok = ok && (skipped(2) || ln(&mut v, format!("v.blk.{l}.ln1.weight"), format!("v.blk.{l}.ln1.bias")));
        fail_at(&mut v, ok, 3.0);
        for (step, which, out_id) in [(4.0, "q", bq), (5.0, "k", bk), (6.0, "v", bv)] {
            ok = ok
                && (skipped(16)
                    || mm(&mut v, &mut b, format!("v.blk.{l}.attn_{which}.weight"), format!("v.blk.{l}.attn_{which}.bias"), by, out_id, n_pat, d, d));
            fail_at(&mut v, ok, step);
        }
        ok = ok
            && (skipped(1)
                || match backbone::att_params(n_pat, d, h, hd, scale) {
                    Some(ap) => {
                        let katt = att_kernel(&mut v);
                        dispatch_p(katt, &ap, &[bq, bk, bv, bt], h * ceil_div(n_pat, 32), 1)
                    }
                    None => false,
                });
        fail_at(&mut v, ok, 7.0);
        ok = ok && (skipped(16) || mm(&mut v, &mut b, format!("v.blk.{l}.attn_out.weight"), format!("v.blk.{l}.attn_out.bias"), bt, bq, n_pat, d, d));
        fail_at(&mut v, ok, 8.0);
        ok = ok && (skipped(8) || dispatch_p(kadd, &addp, &[bx, bq], add_wg, 1));
        fail_at(&mut v, ok, 9.0);
        // x = x + MLP(LN2(x))
        ok = ok && (skipped(2) || ln(&mut v, format!("v.blk.{l}.ln2.weight"), format!("v.blk.{l}.ln2.bias")));
        fail_at(&mut v, ok, 10.0);
        let (first, step1) = if swap { ("ffn_down", 11.0) } else { ("ffn_up", 12.0) };
        ok = ok && (skipped(16) || mm(&mut v, &mut b, format!("v.blk.{l}.{first}.weight"), format!("v.blk.{l}.{first}.bias"), by, bf, n_pat, d, n_ffn));
        fail_at(&mut v, ok, step1);
        ok = ok
            && (skipped(4)
                || match n_params(n_pat * n_ffn, 0) {
                    Some(gp) => dispatch_p(kgelu, &gp, &[bf], ceil_div(n_pat * n_ffn, 256), 1),
                    None => false,
                });
        fail_at(&mut v, ok, 13.0);
        let (second, step2) = if swap { ("ffn_up", 14.0) } else { ("ffn_down", 15.0) };
        ok = ok && (skipped(16) || mm(&mut v, &mut b, format!("v.blk.{l}.{second}.weight"), format!("v.blk.{l}.{second}.bias"), bf, bq, n_pat, n_ffn, d));
        fail_at(&mut v, ok, step2);
        ok = ok && (skipped(8) || dispatch_p(kadd, &addp, &[bx, bq], add_wg, 1));
        fail_at(&mut v, ok, 16.0);
        // A SUBMIT EVERY THREE LAYERS, as a precaution: Windows resets a device whose submit runs past about 2 s, and
        // a reset kills every client of the adapter
        if ok && (l + 1) % 3 == 0 && l + 1 < s.n_layer {
            let _ = gpu::stz_gpu_batch_end();
            if gpu::stz_gpu_sync() != gpu::OK {
                ok = false;
            }
            if ok && gpu::stz_gpu_batch_begin() != gpu::OK {
                ok = false;
            }
            fail_at(&mut v, ok, 18.0);
        }
        l += 1;
    }
    // the post-LayerNorm
    ok = ok && (skipped(2) || ln(&mut v, "v.post_ln.weight".into(), "v.post_ln.bias".into()));
    fail_at(&mut v, ok, 17.0);
    let _ = gpu::stz_gpu_batch_end();
    v.stage = 6.0;
    if !ok {
        v.msg = gpu::first_error();
        return false;
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return false;
    }
    v.stage = 7.0;
    v.phase[1] = ms_since(tp);
    tp = Instant::now();

    // ---- the connector: the hidden state back (n_pat x D), the pixel shuffle on the host, then one matmul
    let (st, hid_bytes) = gpu::stz_gpu_buffer_read(by, act);
    if st != gpu::OK || hid_bytes.len() != act {
        return false;
    }
    let hid: Vec<f32> = hid_bytes.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
    v.stage = 8.0;
    let sf = s.scale;
    let feat = d * sf * sf;
    let gb = gside / sf;
    let Some(mut sh) = n_tok_out.checked_mul(feat).and_then(try_floats) else { return false };
    // token (hb, wb) = the sf x sf block of patches at rows sf*hb.., cols sf*wb..; its feature is (rl, cl, channel)
    for hb in 0..gb {
        for wb in 0..gb {
            let tok = hb * gb + wb;
            for rl in 0..sf {
                for cl in 0..sf {
                    let patch = (hb * sf + rl) * gside + (wb * sf + cl);
                    let dst = tok * feat + (rl * sf + cl) * d;
                    sh[dst..dst + d].copy_from_slice(&hid[patch * d..patch * d + d]);
                }
            }
        }
    }
    let bs = scratch(&mut v, 8, n_tok_out * feat * 4);
    let bo = gpu::stz_gpu_buffer_new(f64_of_usize(out_len * 4)).unwrap_or(0);
    struct Free(i64);
    impl Drop for Free {
        fn drop(&mut self) {
            if self.0 != 0 {
                let _ = gpu::stz_gpu_buffer_free(self.0);
            }
        }
    }
    let _bo_freed = Free(bo);
    if bs == 0 || bo == 0 {
        return false;
    }
    if gpu::stz_gpu_buffer_write(bs, &f32_bytes(&sh)) != gpu::OK {
        return false;
    }
    if gpu::stz_gpu_batch_begin() != gpu::OK {
        return false;
    }
    v.stage = 9.0;
    let fc = rid(&mut v, "mm.model.fc.weight".into(), true);
    let ok = mm_bias(&mut b, km, bs, fc, 0, bo, n_tok_out, feat, s.n_out);
    let _ = gpu::stz_gpu_batch_end();
    if !ok || gpu::stz_gpu_sync() != gpu::OK {
        return false;
    }
    let (st, ob) = gpu::stz_gpu_buffer_read(bo, out_len * 4);
    if st != gpu::OK || ob.len() != out_len * 4 {
        return false;
    }
    for (o, c) in out.iter_mut().zip(ob.chunks_exact(4)) {
        *o = f32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
    }
    v.phase[2] = ms_since(tp);
    v.stage = 10.0;
    v.views += 1.0;
    v.last_ms = ms_since(t0);
    crate::ledger::gpu_pass();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knobs_and_a_declined_forward_on_no_device() {
        let _t = crate::part_i::tests::turn();
        assert!(enabled());
        set_enabled(false);
        assert!(!enabled());
        let s = Spec { ctx: 0, n_layer: 1, hidden: 128, heads: 2, image: 32, patch: 16, scale: 1, eps: 1e-6, n_out: 4 };
        let input = vec![0.0f32; 3 * 32 * 32];
        let mut out = vec![7.0f32; 4 * 4];
        assert!(!forward(&s, &input, &mut out)); // off: nothing touched
        set_enabled(true);
        // heads 64 wide; a wrong input length declines before the device
        assert!(!forward(&s, &input[1..], &mut out));
        assert_eq!(stats()[2], 0.0);
        assert_eq!(out, vec![7.0f32; 16]);
        // a head width other than 64 declines too
        let s2 = Spec { heads: 4, ..s };
        assert!(!forward(&s2, &input, &mut out));
        set_skip(3);
        assert_eq!(vit().skip, 3);
        set_skip(0);
        assert_eq!(message(), Vec::<u8>::new());
    }
}
