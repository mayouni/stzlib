//! THE RESIDENT BACKBONE: neural_backbone.zig at stzlib 9f08c4dec, function for function -- a whole BERT encoder forward
//! pass on the GPU, one upload in and one small readback out: the embeddings go up once, every LayerNorm, projection,
//! attention and FFN runs as a dispatch inside ONE batched pass, and only the pooled sentence vector comes back. Five
//! kernels (the op library's matmul with a fused bias, the fused attention, add + LayerNorm, GELU, pool + L2) -- their
//! texts in kernels.rs -- and the attention's variants under the checker (the attention foundry).
//!
//! Scope, the Zig's: classic BERT / MiniLM only -- learned positions, a standard (non-gated) FFN, no ALiBi, 2 to 256
//! tokens, F32 / F16 / Q8_0 weights; anything else answers "not run" and the caller keeps its CPU path. GELU is the tanh
//! form in f32 (ggml's CPU table differs): the two agree semantically, not bitwise.
//!
//! The Zig's file-level vars are one static Mutex (`BB`); the vision tower (vit.rs) borrows its matmul, LayerNorm and
//! dispatch through the same state, as neural_vit.zig calls them. The model's weights are read through part C (its
//! context, its generation, its sizes), never while part C computes.
//!
//! Differences from the Zig:
//! * a token's position past the model's position table declines the forward (BackboneEmbed reaches the forward
//!   without part C's contract check, and the Zig then reads past the table);
//! * a size the Zig casts with @intCast to a kernel's u32 field (a model's FFN width times its tokens, say), or a
//!   product past the machine's sizes, declines the forward where the Zig stops the host; in the attention foundry,
//!   whose sizes come from its caller, the same is a refusal;
//! * the foundry's repetitions are read by the checker the stats library ports (a fraction refused, under 3 is 3).

use crate::part_c;
use crate::part_i::kernels::{WGSL_ADD_LN, WGSL_ATTENTION, WGSL_GELU, WGSL_POOL_L2, att_red_source};
use crate::part_i::router::{self, T, dequant_rows, dim, f32_bytes, read, try_floats};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;
use stz_gpucore::gpu;
use stz_gpucore::num::{cut_i32, cut_u32, cut_usize, f32_of, f64_of_u64, f64_of_usize};
use stz_gpuops::helpers::whole_usize;
use stz_gpuops::{ops, verify};

pub const MAX_SEQ: usize = 256;
const WG: usize = 256;

// ---------------------------------------------------------------- the attention variants

pub const ATT_GENERIC: usize = 0;
pub const ATT_RED64: usize = 1;
pub const ATT_RED128: usize = 2;
pub const ATT_RED256: usize = 3;
pub const ATT_BROKEN: usize = 4;
pub const ATT_REAL: usize = 4;
pub const ATT_VARIANTS: usize = 5;
pub const ATT_VARIANT_NAMES: [&str; ATT_VARIANTS] = ["scan64", "red64", "red128", "red256", "broken"];

static RED_SRC: [OnceLock<String>; 4] = [const { OnceLock::new() }; 4];

fn att_source(v: usize) -> &'static str {
    match v {
        ATT_RED64 => RED_SRC[0].get_or_init(|| att_red_source(64, false)),
        ATT_RED128 => RED_SRC[1].get_or_init(|| att_red_source(128, false)),
        ATT_RED256 => RED_SRC[2].get_or_init(|| att_red_source(256, false)),
        ATT_BROKEN => RED_SRC[3].get_or_init(|| att_red_source(64, true)),
        _ => WGSL_ATTENTION,
    }
}

pub fn att_variant_eligible(v: usize, n_tok: usize, head_dim: usize) -> bool {
    if n_tok == 0 || n_tok > 256 || head_dim == 0 {
        return false;
    }
    let w: usize = match v {
        ATT_GENERIC => return true,
        ATT_RED64 | ATT_BROKEN => 64,
        ATT_RED128 => 128,
        ATT_RED256 => 256,
        _ => return false,
    };
    head_dim <= w && w % head_dim == 0
}

// ---------------------------------------------------------------- the foundry's result slots

pub const AF_COUNT: usize = 0;
pub const AF_REF_GPU_MS: usize = 1;
pub const AF_REF_WALL_MS: usize = 2;
pub const AF_WINNER: usize = 3;
pub const AF_WINNER_RATIO: usize = 4;
pub const AF_CLOCKS: usize = 5;
pub const AF_HIDDEN_N: usize = 6;
/// per variant v: AF_BASE + v * 5 + {verified, gpu_ms, wall_ms, ratio_gpu, ratio_wall}
pub const AF_BASE: usize = 8;
pub const AF_STRIDE: usize = 5;
pub const AF_SLOTS: usize = AF_BASE + ATT_VARIANTS * AF_STRIDE;
pub const AF_MARGIN: f64 = 1.3;

// ---------------------------------------------------------------- the state

const SLOTS: usize = 256;

#[derive(Clone, Copy, Default)]
struct Slot {
    ptr: usize,
    id: i64,
    transposed: bool,
    half: bool,
    qkv: bool,
}

pub(crate) struct Bb {
    k_att: [i64; ATT_VARIANTS],
    att_variant_used: usize,
    af_result: [f64; AF_SLOTS],
    merge_qkv: bool,
    want_f16: bool,
    /// this forward's choice: wanted AND granted
    pub(crate) half: bool,
    half_last: bool,
    /// bytes of the weight matrices the last forward bound
    weight_bytes_last: f64,
    dispatches_last: f64,
    phase_ms: [f64; 5],
    slots: [Slot; SLOTS],
    slot_n: usize,
    model_gen: usize,
    bufs: [i64; 8],
    buf_cap: [usize; 8],
    min_tokens: f64,
    used_backbone: f64,
    used_cpu: f64,
    kernels: [i64; 5],
}

static BB: Mutex<Bb> = Mutex::new(Bb {
    k_att: [0; ATT_VARIANTS],
    att_variant_used: 0,
    af_result: [0.0; AF_SLOTS],
    merge_qkv: true,
    want_f16: false,
    half: false,
    half_last: false,
    weight_bytes_last: 0.0,
    dispatches_last: 0.0,
    phase_ms: [0.0; 5],
    slots: [Slot { ptr: 0, id: 0, transposed: false, half: false, qkv: false }; SLOTS],
    slot_n: 0,
    model_gen: usize::MAX,
    bufs: [0; 8],
    buf_cap: [0; 8],
    min_tokens: 32.0,
    used_backbone: 0.0,
    used_cpu: 0.0,
    kernels: [0; 5],
});

pub(crate) fn bb() -> MutexGuard<'static, Bb> {
    BB.lock().unwrap_or_else(PoisonError::into_inner)
}

fn att_kernel_for(b: &mut Bb, v: usize) -> i64 {
    if b.k_att[v] == 0 {
        b.k_att[v] = gpu::stz_gpu_kernel_compile(att_source(v).as_bytes());
    }
    b.k_att[v]
}

/// The table's choice for (n_tok, n_embd, head_dim), degraded to an eligible one.
fn att_variant_for(n_tok: usize, n_embd: usize, head_dim: usize) -> usize {
    let got = ops::stz_gpu_variant_get(b"attention", f64_of_usize(n_tok), f64_of_usize(n_embd), f64_of_usize(head_dim));
    // the table holds a u8 (see ops.rs), so this cut always fits
    let want = cut_usize(got, "the table's variant").unwrap_or(ATT_GENERIC);
    let mut v = if want < ATT_REAL { want } else { ATT_GENERIC };
    while v > ATT_GENERIC && !att_variant_eligible(v, n_tok, head_dim) {
        v -= 1;
    }
    v
}

// ---------------------------------------------------------------- the knobs

pub fn attention_variant_used() -> i32 {
    i32::try_from(bb().att_variant_used).unwrap_or(0)
}

/// The name of attention variant vf (a value under 0, or NaN, is 0); the empty text past the last.
pub fn attention_variant_name(vf: f64) -> Result<Vec<u8>, String> {
    let i = cut_usize(vf.max(0.0), "the variant")?;
    Ok(ATT_VARIANT_NAMES.get(i).map(|s| s.as_bytes().to_vec()).unwrap_or_default())
}

pub fn attention_foundry_result(idx: i32) -> f64 {
    usize::try_from(idx).ok().and_then(|i| bb().af_result.get(i).copied()).unwrap_or(0.0)
}

pub fn set_merge_qkv(on: i32) {
    bb().merge_qkv = on != 0;
}

pub fn merge_qkv() -> i32 {
    i32::from(bb().merge_qkv)
}

pub fn set_weights_f16(on: i32) {
    bb().want_f16 = on != 0;
}

/// 1 when the last forward ran on f16 weights.
pub fn weights_f16() -> i32 {
    i32::from(bb().half_last)
}

/// 1 when this library's device was granted shader-f16 (brings the device up).
pub fn f16_available() -> i32 {
    if !router::ensure_device_pub() {
        return 0;
    }
    i32::from(gpu::has_f16())
}

pub fn weight_bytes() -> f64 {
    bb().weight_bytes_last
}

pub fn dispatches() -> f64 {
    bb().dispatches_last
}

/// The last forward's wall time in ms: 0 the gather and upload, 1 the encoding, 2 the device wait, 3 the readback,
/// 4 the whole; -1 for another index.
pub fn phase_ms(which: i32) -> f64 {
    usize::try_from(which).ok().and_then(|i| bb().phase_ms.get(i).copied()).unwrap_or(-1.0)
}

pub fn set_min_tokens(n: f64) {
    if n >= 2.0 {
        bb().min_tokens = n;
    }
}

pub fn min_tokens() -> f64 {
    bb().min_tokens
}

/// 0: embeddings served by the backbone; any other: served by the CPU forward.
pub fn route_count(which: i32) -> f64 {
    let b = bb();
    if which == 0 { b.used_backbone } else { b.used_cpu }
}

pub fn route_reset() {
    let mut b = bb();
    b.used_backbone = 0.0;
    b.used_cpu = 0.0;
}

// ---------------------------------------------------------------- params and dispatch

fn u32_of(n: usize) -> Option<u32> {
    u32::try_from(n).ok()
}

fn le4(w: [u32; 4]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// MmParams { m, k, n, has_bias }
fn mm_params(m: usize, k: usize, n: usize, has_bias: u32) -> Option<Vec<u8>> {
    Some(le4([u32_of(m)?, u32_of(k)?, u32_of(n)?, has_bias]))
}

/// AttParams { n_tok, n_embd, n_head, head_dim, scale, 0, 0, 0 }
pub(crate) fn att_params(n_tok: usize, n_embd: usize, n_head: usize, head_dim: usize, scale: f32) -> Option<Vec<u8>> {
    let mut b = le4([u32_of(n_tok)?, u32_of(n_embd)?, u32_of(n_head)?, u32_of(head_dim)?]);
    b.extend(le4([scale.to_bits(), 0, 0, 0]));
    Some(b)
}

/// LnParams { n_tok, n_embd, use_res, 0, eps, 0, 0, 0 }
fn ln_params(n_tok: usize, n_embd: usize, use_res: u32, eps: f32) -> Option<Vec<u8>> {
    let mut b = le4([u32_of(n_tok)?, u32_of(n_embd)?, use_res, 0]);
    b.extend(le4([eps.to_bits(), 0, 0, 0]));
    Some(b)
}

/// GeluParams / AddParams / PoolParams: four u32s
pub(crate) fn n_params(a: usize, b: usize) -> Option<Vec<u8>> {
    Some(le4([u32_of(a)?, u32_of(b)?, 0, 0]))
}

pub(crate) fn dispatch_p(kernel: i64, params: &[u8], bufs: &[i64], wx: usize, wy: usize) -> bool {
    gpu::stz_gpu_dispatch_params(kernel, params, bufs, f64_of_usize(wx), f64_of_usize(wy)) == Ok(gpu::OK)
}

pub(crate) fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

// ---------------------------------------------------------------- the attention foundry

fn new_buffer(nbytes: usize) -> i64 {
    gpu::stz_gpu_buffer_new(f64_of_usize(nbytes)).unwrap_or(0)
}

/// Buffers made for one call, freed when it ends (the Zig's `defer`).
struct Owned(Vec<i64>);

impl Drop for Owned {
    fn drop(&mut self) {
        for &id in &self.0 {
            if id != 0 {
                let _ = gpu::stz_gpu_buffer_free(id);
            }
        }
    }
}

fn fill_lcg(id: i64, count: usize, seed: u32) -> bool {
    let Some(mut host) = try_floats(count) else { return false };
    let mut r: u32 = seed;
    for x in host.iter_mut() {
        r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *x = f32_of(f64::from(r >> 8)) / 16_777_216.0 - 0.5;
    }
    gpu::stz_gpu_buffer_write(id, &f32_bytes(&host)) == gpu::OK
}

fn past(what: &str) -> String {
    format!("{what} passes the machine's sizes (the Zig's ReleaseSafe arithmetic stops the host there)")
}

fn u32_field(n: usize, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} is {n}, past a u32 (the Zig's @intCast stops the host there)"))
}

/// Run the enumeration at (n_tok, n_embd, n_head): each variant against the generic on the same Q, K, V at this shape
/// and at a hidden odd token count, on the GPU clock, the device awake; the winner past 1.3x into AF_WINNER. `maskf`
/// selects variants (bit v); 0 is every real one.
pub fn attention_foundry(ntf: f64, nef: f64, nhf: f64, reps: f64, maskf: f64) -> Result<i32, String> {
    let mut b = bb();
    b.af_result = [0.0; AF_SLOTS];
    if !router::ensure_device_pub() {
        return Ok(gpu::FALLBACK);
    }
    let n_tok = cut_usize(ntf, "the token count")?;
    let n_embd = cut_usize(nef, "the width")?;
    let n_head = cut_usize(nhf, "the head count")?;
    if !(2..=256).contains(&n_tok) || n_embd == 0 || n_head == 0 || n_embd % n_head != 0 {
        return Ok(gpu::BAD_ARG);
    }
    let head_dim = n_embd / n_head;
    let mut mask = cut_u32(maskf, "the mask")?;
    if mask == 0 {
        mask = (1u32 << ATT_REAL) - 2;
    }
    let n_tok2 = 3.max(((n_tok * 5) / 7) | 1);
    b.af_result[AF_COUNT] = f64_of_usize(ATT_REAL - 1);
    b.af_result[AF_HIDDEN_N] = f64_of_usize(n_tok2);
    let _ = verify::stz_gpu_wake(400.0);
    let na = n_tok.checked_mul(n_embd).ok_or_else(|| past("the token count times the width"))?;
    let nb = n_tok2.checked_mul(n_embd).ok_or_else(|| past("the hidden token count times the width"))?;
    let act = na.checked_mul(4).ok_or_else(|| past("the buffer's bytes"))?;
    let act2 = nb.checked_mul(4).ok_or_else(|| past("the buffer's bytes"))?;
    let ids = Owned(vec![
        new_buffer(act),
        new_buffer(act),
        new_buffer(act),
        new_buffer(act),
        new_buffer(act2),
        new_buffer(act2),
        new_buffer(act2),
        new_buffer(act2),
    ]);
    let id = &ids.0;
    if id.contains(&0) {
        return Ok(gpu::GPU_ERROR);
    }
    for (i, n, seed) in [(0, na, 101), (1, na, 202), (2, na, 303), (4, nb, 404), (5, nb, 505), (6, nb, 606)] {
        if !fill_lcg(id[i], n, seed) {
            return Ok(gpu::GPU_ERROR);
        }
    }
    let kref = att_kernel_for(&mut b, ATT_GENERIC);
    if kref == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let scale: f32 = 1.0 / f32_of(f64_of_usize(head_dim)).sqrt();
    // n_tok and n_tok2 are 256 or less and head_dim is n_embd or less: only the width can pass a u32 field
    u32_field(n_embd, "the width")?;
    let pa = att_params(n_tok, n_embd, n_head, head_dim, scale).ok_or_else(|| past("the attention's params"))?;
    let pb = att_params(n_tok2, n_embd, n_head, head_dim, scale).ok_or_else(|| past("the attention's params"))?;
    let ids_a = [id[0], id[1], id[2], id[3]];
    let ids_b = [id[4], id[5], id[6], id[7]];
    let wx_a = n_head.checked_mul(n_tok).ok_or_else(|| past("the workgroup count"))?;
    let wx_b = n_head.checked_mul(n_tok2).ok_or_else(|| past("the workgroup count"))?;
    // softmax weights in [0, 1] over a context of values in [-0.5, 0.5]: the summation orders differ (serial against a
    // tree); the band is f32's
    let band = 1e-4;
    let mut best_v = 0usize;
    let mut best_ratio = 1.0f64;
    for v in 1..ATT_VARIANTS {
        let base = AF_BASE + v * AF_STRIDE;
        if mask & (1u32 << v) == 0 {
            b.af_result[base] = -2.0;
            continue;
        }
        if !att_variant_eligible(v, n_tok, head_dim) {
            b.af_result[base] = -1.0;
            continue;
        }
        let kv = att_kernel_for(&mut b, v);
        if kv == 0 {
            return Ok(gpu::GPU_ERROR);
        }
        // the repetitions come from the caller of the foundry and are read by the seam's input rule, at the point
        // where the port of the checker this library compiled before read them (after its gates, which no call from
        // here fails: the device is up, both kernels compiled, four buffers and the params a shape, no count 0): a
        // fraction is refused (the Zig truncates it), NaN or anything under 3 is 3 (@max(reps, 3)), an infinity or a
        // number past a size is refused (the Zig stops the host). The shared checker cuts a fraction instead.
        let nreps = whole_usize(reps.max(3.0), "the repetitions")?;
        let (fa, fb) = (f64_of_usize(wx_a), f64_of_usize(wx_b));
        let shape_a = verify::Shape { params: &pa, ids: &ids_a, n: f64_of_usize(na), wx_ref: fa, wx_cand: fa };
        let shape_b = verify::Shape { params: &pb, ids: &ids_b, n: f64_of_usize(nb), wx_ref: fb, wx_cand: fb };
        let st = verify::stz_gpu_verify(kref, kv, &shape_a, &shape_b, f64_of_usize(nreps), band)?;
        if st != gpu::OK {
            return Ok(st);
        }
        let verdict = cut_i32(verify::result(verify::R_VERDICT), "the verdict")?;
        let clocks = verify::result(verify::R_CLOCKS);
        b.af_result[AF_CLOCKS] = clocks;
        b.af_result[AF_REF_WALL_MS] = verify::result(verify::R_REF_MS);
        b.af_result[AF_REF_GPU_MS] = verify::result(verify::R_REF_GPU_MS);
        if verdict != verify::V_VERIFIED {
            b.af_result[base] = 0.0;
            continue;
        }
        b.af_result[base] = 1.0;
        b.af_result[base + 1] = verify::result(verify::R_CAND_GPU_MS);
        b.af_result[base + 2] = verify::result(verify::R_CAND_MS);
        b.af_result[base + 3] = verify::result(verify::R_SPEEDUP_GPU);
        b.af_result[base + 4] = verify::result(verify::R_SPEEDUP);
        let ratio = if clocks >= 2.0 { b.af_result[base + 3] } else { b.af_result[base + 4] };
        if v < ATT_REAL && ratio > best_ratio {
            best_ratio = ratio;
            best_v = v;
        }
    }
    b.af_result[AF_WINNER] = if best_v != 0 && best_ratio >= AF_MARGIN { f64_of_usize(best_v) } else { 0.0 };
    b.af_result[AF_WINNER_RATIO] = best_ratio;
    Ok(gpu::OK)
}

// ---------------------------------------------------------------- f16

/// f32 to f16 bits, rounded to nearest with ties to even, an overflow to an infinity: Zig's @floatCast.
pub(crate) fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign: u16 = if b >> 31 == 1 { 0x8000 } else { 0 };
    let exp = (b >> 23) & 0xff;
    let man = b & 0x7f_ffff;
    let low16 = |v: u32| u16::try_from(v & 0xffff).unwrap_or(0);
    if exp == 0xff {
        return sign | 0x7c00 | if man != 0 { 0x200 | low16(man >> 13) } else { 0 };
    }
    let e = i32::try_from(exp).unwrap_or(0) - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = man | 0x80_0000;
        let shift = u32::try_from(14 - e).unwrap_or(31);
        let mut r = m >> shift;
        let rem = m & ((1u32 << shift) - 1);
        let halfway = 1u32 << (shift - 1);
        if rem > halfway || (rem == halfway && r & 1 == 1) {
            r += 1;
        }
        return sign | low16(r);
    }
    let mut r = (u32::try_from(e).unwrap_or(0) << 10) | (man >> 13);
    let rem = man & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && r & 1 == 1) {
        r += 1;
    }
    sign | low16(r)
}

// ---------------------------------------------------------------- residency

fn reset_residency(b: &mut Bb) {
    for s in b.slots.iter_mut() {
        if s.ptr != 0 {
            let _ = gpu::stz_gpu_buffer_free(s.id);
        }
        *s = Slot::default();
    }
    b.slot_n = 0;
    for i in 0..b.bufs.len() {
        if b.bufs[i] != 0 {
            let _ = gpu::stz_gpu_buffer_free(b.bufs[i]);
        }
        b.bufs[i] = 0;
        b.buf_cap[i] = 0;
    }
}

/// A new device buffer holding `vals`, as f16 (rounded once, an odd count padded with one zero) or f32.
fn upload_matrix(vals: &[f32], half: bool) -> Option<i64> {
    let bytes: Vec<u8> = if half {
        let mut hb: Vec<u8> = Vec::new();
        hb.try_reserve_exact(vals.len().checked_mul(2)?.checked_add(2)?).ok()?;
        for &x in vals {
            hb.extend_from_slice(&f16_bits(x).to_le_bytes());
        }
        if vals.len() & 1 == 1 {
            hb.extend_from_slice(&[0, 0]);
        }
        hb
    } else {
        f32_bytes(vals)
    };
    let id = new_buffer(bytes.len());
    if id == 0 {
        return None;
    }
    if gpu::stz_gpu_buffer_write(id, &bytes) != gpu::OK {
        let _ = gpu::stz_gpu_buffer_free(id);
        return None;
    }
    Some(id)
}

/// A tensor, resident: a 2-D weight TRANSPOSED to [k][n] (matmul's B), f16 when this forward is; a 1-D vector (bias,
/// LayerNorm weight) as it is. 0 on any failure.
///
/// # Safety
/// `w` describes a live tensor of the model in place.
pub(crate) unsafe fn resident(b: &mut Bb, w: &T, transpose: bool) -> i64 {
    let key = w.data.addr();
    let half = transpose && b.half;
    for s in &b.slots[..b.slot_n] {
        if s.ptr == key && s.transposed == transpose && s.half == half && !s.qkv {
            return s.id;
        }
    }
    if b.slot_n == SLOTS {
        return 0;
    }
    let k = dim(w.ne[0]);
    let n = if w.ne[1] > 0 { dim(w.ne[1]) } else { 1 };
    let Some(total) = k.checked_mul(n) else { return 0 };
    let Some(mut rows) = try_floats(total) else { return 0 };
    // SAFETY: as this function's contract says.
    if !unsafe { dequant_rows(w, &mut rows, k, n) } {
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
    let Some(id) = upload_matrix(&upload, half) else { return 0 };
    let at = b.slot_n;
    b.slots[at] = Slot { ptr: key, id, transposed: transpose, half, qkv: false };
    b.slot_n += 1;
    id
}

/// GQ1: layer L's Q, K and V weights side by side, resident: row i of the product's B is [Wq^T i | Wk^T i | Wv^T i]
/// (k x 3n), f16 when this forward is, keyed by Wq's data.
///
/// # Safety
/// The three describe live tensors of the model in place.
unsafe fn resident_qkv(b: &mut Bb, wq: &T, wk: &T, wv: &T) -> i64 {
    let key = wq.data.addr();
    let half = b.half;
    for s in &b.slots[..b.slot_n] {
        if s.ptr == key && s.qkv && s.transposed && s.half == half {
            return s.id;
        }
    }
    if b.slot_n == SLOTS {
        return 0;
    }
    let k = dim(wq.ne[0]);
    let n = dim(wq.ne[1]);
    let (Some(kn), Some(k3n)) = (k.checked_mul(n), k.checked_mul(n).and_then(|v| v.checked_mul(3))) else { return 0 };
    let (Some(mut rows), Some(mut merged)) = (try_floats(kn), try_floats(k3n)) else { return 0 };
    for (j, w) in [wq, wk, wv].into_iter().enumerate() {
        if w.ne[0] != wq.ne[0] || w.ne[1] != wq.ne[1] {
            return 0;
        }
        // SAFETY: as this function's contract says.
        if !unsafe { dequant_rows(w, &mut rows, k, n) } {
            return 0;
        }
        // rows is n rows of k (out x in); B wants k rows of 3n (in x out), this weight at columns [j n, (j+1) n)
        for o in 0..n {
            for i in 0..k {
                merged[i * 3 * n + j * n + o] = rows[o * k + i];
            }
        }
    }
    let Some(id) = upload_matrix(&merged, half) else { return 0 };
    let at = b.slot_n;
    b.slots[at] = Slot { ptr: key, id, transposed: true, half, qkv: true };
    b.slot_n += 1;
    id
}

/// The matching [bq | bk | bv] (3n, always f32), keyed by bq's data.
///
/// # Safety
/// The three describe live tensors of the model in place.
unsafe fn resident_qkv_bias(b: &mut Bb, bq: &T, bk: &T, bv: &T) -> i64 {
    let key = bq.data.addr();
    for s in &b.slots[..b.slot_n] {
        if s.ptr == key && s.qkv && !s.transposed {
            return s.id;
        }
    }
    if b.slot_n == SLOTS {
        return 0;
    }
    let n = dim(bq.ne[0]);
    let Some(n3) = n.checked_mul(3) else { return 0 };
    let Some(mut all) = try_floats(n3) else { return 0 };
    for (j, t) in [bq, bk, bv].into_iter().enumerate() {
        if t.ne[0] != bq.ne[0] {
            return 0;
        }
        // SAFETY: as this function's contract says.
        if !unsafe { dequant_rows(t, &mut all[j * n..(j + 1) * n], n, 1) } {
            return 0;
        }
    }
    let Some(id) = upload_matrix(&all, false) else { return 0 };
    let at = b.slot_n;
    b.slots[at] = Slot { ptr: key, id, transposed: false, half: false, qkv: true };
    b.slot_n += 1;
    id
}

fn scratch(b: &mut Bb, i: usize, need: usize) -> i64 {
    if b.bufs[i] != 0 && b.buf_cap[i] >= need {
        return b.bufs[i];
    }
    if b.bufs[i] != 0 {
        let _ = gpu::stz_gpu_buffer_free(b.bufs[i]);
    }
    b.bufs[i] = new_buffer(need);
    b.buf_cap[i] = if b.bufs[i] != 0 { need } else { 0 };
    b.bufs[i]
}

// ---------------------------------------------------------------- model access

/// A tensor of a ggml context by name; None when absent.
pub(crate) fn tensor(ctx: usize, name: &str) -> Option<T> {
    if ctx == 0 {
        return None;
    }
    let c = CString::new(name).ok()?;
    // SAFETY: a live ggml context (the model in place's, or a projector's) and a C string.
    let t = unsafe { g::ggml_get_tensor(std::ptr::with_exposed_provenance_mut::<g::GgmlContext>(ctx), c.as_ptr()) };
    if t.is_null() {
        return None;
    }
    // SAFETY: a tensor of that context.
    Some(unsafe { read(t) })
}

/// Is the model in place the shape the backbone handles? Learned positions, a standard FFN, no gate.
pub fn supported() -> i32 {
    supported_in(part_c::ctx_handle())
}

fn supported_in(ctx: usize) -> i32 {
    if ctx == 0
        || tensor(ctx, "position_embd.weight").is_none()
        || tensor(ctx, "blk.0.ffn_gate.weight").is_some()
        || tensor(ctx, "blk.0.ffn_up.weight").is_none()
        || tensor(ctx, "blk.0.ffn_up.bias").is_none()
    {
        return 0;
    }
    1
}

/// Row `row` of a table as f32: k = ne[0] values. False for a row past the table (see the module note).
///
/// # Safety
/// `t` describes a live tensor.
unsafe fn gather_row(t: &T, row: usize, out: &mut [f32]) -> bool {
    let k = dim(t.ne[0]);
    if out.len() < k || row >= dim(t.ne[1]).max(1) {
        return false;
    }
    if t.ty == g::GGML_TYPE_F32 {
        let Some(off) = row.checked_mul(k).and_then(|v| v.checked_mul(4)) else { return false };
        // SAFETY: row `row` of an F32 table of k values a row, inside the table (checked above).
        unsafe { std::ptr::copy_nonoverlapping(t.data.cast::<u8>().add(off), out.as_mut_ptr().cast::<u8>(), k * 4) };
        return true;
    }
    // SAFETY: ggml's static table of type traits.
    let traits = unsafe { g::ggml_get_type_traits(t.ty) };
    if traits.is_null() {
        return false;
    }
    // SAFETY: as above.
    let Some(to_float) = (unsafe { (*traits).to_float }) else { return false };
    let (Some(off), Ok(kk)) = (row.checked_mul(t.nb1), i64::try_from(k)) else { return false };
    // SAFETY: row `row` of the table, nb[1] bytes a row, inside the table; out holds k floats.
    unsafe { to_float(t.data.cast::<u8>().add(off).cast(), out.as_mut_ptr(), kk) };
    true
}

// ---------------------------------------------------------------- the routing gate

/// THE routed entry point of the embedding seam (registered with part C at load): the same contract as part C's
/// embedding (the dimension, the vector readable through embedat), sent to the GPU backbone when the sequence is long
/// enough to pay for it. Any refusal -- an architecture it does not handle, no device, a failed dispatch -- falls through
/// to the CPU forward with the same answer.
pub fn embed_routed(text: &[u8]) -> i32 {
    let n_tok = part_c::neural_tokenize(text).unwrap_or(0);
    let min = bb().min_tokens;
    if f64::from(n_tok) >= min && supported() == 1 {
        let n_embd = usize::try_from(part_c::model_n_embd()).unwrap_or(0);
        if n_embd > 0 {
            let ids: Vec<i32> = (0..n_tok).map(part_c::neural_token_at).collect();
            if let Some(mut vec) = try_floats(n_embd)
                && part_c::backbone_ready(&ids)
                && forward(&ids, &mut vec) == 1
                && part_c::install_embedding(&vec)
            {
                bb().used_backbone += 1.0;
                return i32::try_from(n_embd).unwrap_or(0);
            }
        }
    }
    bb().used_cpu += 1.0;
    part_c::neural_embed_text(text)
}

// ---------------------------------------------------------------- the pass

fn kernels(b: &mut Bb) -> bool {
    let srcs = [ops::mm_source(ops::MM_GENERIC, true), WGSL_ATTENTION, WGSL_ADD_LN, WGSL_GELU, WGSL_POOL_L2];
    for (i, src) in srcs.into_iter().enumerate() {
        b.kernels[i] = gpu::stz_gpu_kernel_compile(src.as_bytes());
        if b.kernels[i] == 0 {
            return false;
        }
    }
    true
}

fn ms_of(ns: u64) -> f64 {
    f64_of_u64(ns) / 1e6
}

fn ns_since(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Run the whole encoder on the device for these token ids and leave the pooled, L2-normalised sentence vector in
/// `out` (n_embd floats): 1, or 0 for "not run" (the caller uses its CPU path).
pub fn forward(ids: &[i32], out: &mut [f32]) -> i32 {
    let mut b = bb();
    // a refused forward reads as zeros, never as the last forward that ran
    b.phase_ms = [0.0; 5];
    if !router::ensure_device_pub() {
        return 0;
    }
    let model_gen = part_c::model_generation();
    let ctx = part_c::ctx_handle();
    if supported_in(ctx) == 0 {
        return 0;
    }
    let n_tok = ids.len();
    if !(2..=MAX_SEQ).contains(&n_tok) {
        return 0;
    }
    let n_embd = usize::try_from(part_c::model_n_embd()).unwrap_or(0);
    let n_head = usize::try_from(part_c::model_n_heads()).unwrap_or(0);
    let n_layer = usize::try_from(part_c::model_n_layers()).unwrap_or(0);
    if n_embd == 0 || n_head == 0 || n_layer == 0 {
        return 0;
    }
    let head_dim = n_embd / n_head;
    if head_dim * n_head != n_embd || n_embd > 4096 || out.len() < n_embd {
        return 0;
    }
    let Some(up0) = tensor(ctx, "blk.0.ffn_up.weight") else { return 0 };
    let n_ffn = dim(up0.ne[1]);
    if !kernels(&mut b) {
        return 0;
    }
    if b.model_gen != model_gen {
        reset_residency(&mut b);
        b.model_gen = model_gen;
    }
    b.half = b.want_f16 && gpu::has_f16();
    b.weight_bytes_last = 0.0;
    let disp0 = gpu::stz_gpu_counter(0);
    let t0 = Instant::now();
    let ok = pass(&mut b, ctx, ids, out, n_tok, n_embd, n_head, n_layer, head_dim, n_ffn, t0);
    if ok {
        b.half_last = b.half;
        b.dispatches_last = gpu::stz_gpu_counter(0) - disp0;
        crate::ledger::gpu_pass();
    }
    i32::from(ok)
}

#[allow(clippy::too_many_arguments)]
fn pass(
    b: &mut Bb,
    ctx: usize,
    ids: &[i32],
    out: &mut [f32],
    n_tok: usize,
    n_embd: usize,
    n_head: usize,
    n_layer: usize,
    head_dim: usize,
    n_ffn: usize,
    t0: Instant,
) -> bool {
    // ---- the CPU-side embedding gather (tiny: n_tok rows), then ONE upload
    let (Some(tok_w), Some(typ_w), Some(pos_w)) =
        (tensor(ctx, "token_embd.weight"), tensor(ctx, "token_types.weight"), tensor(ctx, "position_embd.weight"))
    else {
        return false;
    };
    let n_vocab = dim(tok_w.ne[1]);
    let Some(act_n) = n_tok.checked_mul(n_embd) else { return false };
    let (Some(mut host), Some(mut row), Some(mut trow), Some(mut prow)) =
        (try_floats(act_n), try_floats(n_embd), try_floats(n_embd), try_floats(n_embd))
    else {
        return false;
    };
    // SAFETY (the gathers): tables of the model in place, read row by row inside each table.
    if !unsafe { gather_row(&typ_w, 0, &mut trow) } {
        return false;
    }
    for (t, &idv) in ids.iter().enumerate() {
        let Ok(id) = usize::try_from(idv) else { return false };
        if id >= n_vocab {
            return false;
        }
        // SAFETY: the token and position tables of the model in place, each row inside its table.
        if !unsafe { gather_row(&tok_w, id, &mut row) } || !unsafe { gather_row(&pos_w, t, &mut prow) } {
            return false;
        }
        for e in 0..n_embd {
            host[t * n_embd + e] = row[e] + trow[e] + prow[e];
        }
    }
    let Some(act) = act_n.checked_mul(4) else { return false };
    let Some(ffn_bytes) = n_tok.checked_mul(n_ffn).and_then(|v| v.checked_mul(4)) else { return false };
    let bx = scratch(b, 0, act);
    let by = scratch(b, 1, act);
    let bq = scratch(b, 2, act);
    let bk = scratch(b, 3, act);
    let bv = scratch(b, 4, act);
    let bf = scratch(b, 5, ffn_bytes);
    let bp = scratch(b, 6, n_embd * 4);
    if [bx, by, bq, bk, bv, bf, bp].contains(&0) {
        return false;
    }
    if gpu::stz_gpu_buffer_write(bx, &f32_bytes(&host)) != gpu::OK {
        return false;
    }
    let eps = part_c::neural_model_ln_eps();
    let scale: f32 = 1.0 / f32_of(f64_of_usize(head_dim)).sqrt();
    let k_mm = b.kernels[0];
    let k_att = b.kernels[1];
    let k_ln = b.kernels[2];
    let k_gelu = b.kernels[3];
    let k_pool = b.kernels[4];
    let ph_gathered = ns_since(t0);

    // one batched pass for the WHOLE encoder
    if gpu::stz_gpu_batch_begin() != gpu::OK {
        return false;
    }
    // SAFETY (every `tid` below): the tensors are the model in place's, live for the pass.
    let tid = |b: &mut Bb, name: String, transpose: bool| -> i64 {
        match tensor(ctx, &name) {
            Some(t) => unsafe { resident(b, &t, transpose) },
            None => 0,
        }
    };
    let mut ok = true;
    // the embedding LayerNorm (no residual): by = LN(bx)
    if ok {
        let w = tid(b, "token_embd_norm.weight".into(), false);
        let bb_ = tid(b, "token_embd_norm.bias".into(), false);
        ok = ln_step(k_ln, bx, bx, w, bb_, by, n_tok, n_embd, eps, 0);
    }
    let mut l = 0;
    while l < n_layer && ok {
        // Q, K, V from by: one product writing the three (GQ1), or three products
        if b.merge_qkv {
            ok = ok && mm_qkv(b, ctx, l, by, bq, bk, bv, n_tok, n_embd);
        } else {
            for (which, out_id) in [("q", bq), ("k", bk), ("v", bv)] {
                if ok {
                    let w = tid(b, format!("blk.{l}.attn_{which}.weight"), true);
                    let bias = tid(b, format!("blk.{l}.attn_{which}.bias"), false);
                    ok = mm_bias(b, k_mm, by, w, bias, out_id, n_tok, n_embd, n_embd);
                }
            }
        }
        // the fused attention -> bx, by the table's variant for this shape (GK2c)
        let Some(ap) = att_params(n_tok, n_embd, n_head, head_dim, scale) else { ok = false; break };
        let v_att = att_variant_for(n_tok, n_embd, head_dim);
        let mut k_use = k_att;
        if v_att != ATT_GENERIC {
            k_use = att_kernel_for(b, v_att);
            if k_use == 0 {
                k_use = k_att;
            }
        }
        b.att_variant_used = if k_use == k_att { ATT_GENERIC } else { v_att };
        if k_use != k_att {
            gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
        }
        ok = ok && dispatch_p(k_use, &ap, &[bq, bk, bv, bx], n_head * n_tok, 1);
        // attn_output projection -> bq (reused), then LN(bq + by) -> bx
        if ok {
            let w = tid(b, format!("blk.{l}.attn_output.weight"), true);
            let bias = tid(b, format!("blk.{l}.attn_output.bias"), false);
            ok = mm_bias(b, k_mm, bx, w, bias, bq, n_tok, n_embd, n_embd);
        }
        if ok {
            let w = tid(b, format!("blk.{l}.attn_output_norm.weight"), false);
            let bias = tid(b, format!("blk.{l}.attn_output_norm.bias"), false);
            ok = ln_step(k_ln, bq, by, w, bias, bx, n_tok, n_embd, eps, 1);
        }
        // FFN: bf = gelu(bx @ Wup + bup); bq = bf @ Wdn + bdn
        if ok {
            let w = tid(b, format!("blk.{l}.ffn_up.weight"), true);
            let bias = tid(b, format!("blk.{l}.ffn_up.bias"), false);
            ok = mm_bias(b, k_mm, bx, w, bias, bf, n_tok, n_embd, n_ffn);
        }
        if ok {
            let n = n_tok * n_ffn;
            ok = match n_params(n, 0) {
                Some(gp) => dispatch_p(k_gelu, &gp, &[bf], ceil_div(n, WG), 1),
                None => false,
            };
        }
        if ok {
            let w = tid(b, format!("blk.{l}.ffn_down.weight"), true);
            let bias = tid(b, format!("blk.{l}.ffn_down.bias"), false);
            ok = mm_bias(b, k_mm, bf, w, bias, bq, n_tok, n_ffn, n_embd);
        }
        // LN(bq + bx) -> by (the next layer's input)
        if ok {
            let w = tid(b, format!("blk.{l}.layer_output_norm.weight"), false);
            let bias = tid(b, format!("blk.{l}.layer_output_norm.bias"), false);
            ok = ln_step(k_ln, bq, bx, w, bias, by, n_tok, n_embd, eps, 1);
        }
        l += 1;
    }
    // pool + L2 on the device -> bp (n_embd floats)
    ok = ok
        && match n_params(n_tok, n_embd) {
            Some(pp) => dispatch_p(k_pool, &pp, &[by, bp], 1, 1),
            None => false,
        };
    let _ = gpu::stz_gpu_batch_end();
    let ph_encoded = ns_since(t0);
    if !ok {
        return false;
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return false;
    }
    let ph_waited = ns_since(t0);
    let (st, bytes) = gpu::stz_gpu_buffer_read(bp, n_embd * 4);
    if st != gpu::OK || bytes.len() != n_embd * 4 {
        return false;
    }
    for (o, c) in out.iter_mut().zip(bytes.chunks_exact(4)) {
        *o = f32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
    }
    let ph_read = ns_since(t0);
    b.phase_ms = [
        ms_of(ph_gathered),
        ms_of(ph_encoded - ph_gathered),
        ms_of(ph_waited - ph_encoded),
        ms_of(ph_read - ph_waited),
        ms_of(ph_read),
    ];
    true
}

/// C = A * B + bias by the table's variant for this shape class, compiled with the bias fused (f16 weights when this
/// forward is); `bias` 0 binds B again and adds nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mm_bias(b: &mut Bb, kern_generic: i64, a: i64, bw: i64, bias: i64, out: i64, m: usize, k: usize, n: usize) -> bool {
    if bw == 0 || out == 0 {
        return false;
    }
    let Ok(v) = ops::mm_variant_for(m, k, n) else { return false };
    let mut kern = kern_generic;
    let mut geo_v = v;
    if b.half {
        // GK5: the same variant reading f16 weights (the generic too: its f32 kernel cannot read an f16 buffer)
        kern = gpu::stz_gpu_kernel_compile(ops::mm_source_w(v, true, true).as_bytes());
        if kern == 0 {
            return false;
        }
        if v != ops::MM_GENERIC {
            gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
        }
    } else if v != ops::MM_GENERIC {
        kern = gpu::stz_gpu_kernel_compile(ops::mm_source(v, true).as_bytes());
        if kern == 0 {
            kern = kern_generic;
        }
        if kern != kern_generic {
            gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
        }
        if kern == kern_generic {
            geo_v = ops::MM_GENERIC;
        }
    } else {
        geo_v = ops::MM_GENERIC;
    }
    let Some(kn) = k.checked_mul(n).and_then(|v| v.checked_mul(if b.half { 2 } else { 4 })) else { return false };
    b.weight_bytes_last += f64_of_usize(kn);
    let has_bias: u32 = if bias != 0 { 1 } else { 0 };
    let Some(p) = mm_params(m, k, n, has_bias) else { return false };
    let bb_ = if bias != 0 { bias } else { bw };
    let Ok(geo) = ops::mm_geometry(geo_v, m, n) else { return false };
    dispatch_p(kern, &p, &[a, bw, bb_, out], geo.wx, geo.wy)
}

/// GQ1: layer L's Q, K and V as one product of n_tok x n_embd x 3 n_embd, the table's variant for that shape, written
/// straight into bq, bk and bv.
#[allow(clippy::too_many_arguments)]
fn mm_qkv(b: &mut Bb, ctx: usize, l: usize, a: i64, bq: i64, bk: i64, bv: i64, n_tok: usize, n_embd: usize) -> bool {
    let names = ["q", "k", "v"].map(|x| (format!("blk.{l}.attn_{x}.weight"), format!("blk.{l}.attn_{x}.bias")));
    let (Some(wq), Some(wk), Some(wv)) = (tensor(ctx, &names[0].0), tensor(ctx, &names[1].0), tensor(ctx, &names[2].0)) else {
        return false;
    };
    let (Some(tq), Some(tk), Some(tv)) = (tensor(ctx, &names[0].1), tensor(ctx, &names[1].1), tensor(ctx, &names[2].1)) else {
        return false;
    };
    // SAFETY: tensors of the model in place, live for the pass.
    let w = unsafe { resident_qkv(b, &wq, &wk, &wv) };
    // SAFETY: as above.
    let bias = unsafe { resident_qkv_bias(b, &tq, &tk, &tv) };
    if w == 0 || bias == 0 {
        return false;
    }
    let n3 = 3 * n_embd;
    let Ok(v) = ops::mm_variant_for(n_tok, n_embd, n3) else { return false };
    let kern = gpu::stz_gpu_kernel_compile(ops::mm_source_tri(v, b.half).as_bytes());
    if kern == 0 {
        return false;
    }
    if v != ops::MM_GENERIC {
        gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
    }
    b.weight_bytes_last += f64_of_usize(n_embd * n3 * if b.half { 2 } else { 4 });
    let Some(nb) = u32_of(n_embd) else { return false };
    let Some(p) = mm_params(n_tok, n_embd, n3, 1 | (nb << 1)) else { return false };
    let Ok(geo) = ops::mm_geometry(v, n_tok, n3) else { return false };
    dispatch_p(kern, &p, &[a, w, bias, bq, bk, bv], geo.wx, geo.wy)
}

/// out = LayerNorm(x + res) * w + b, one workgroup a token row; use_res 0 leaves the residual out.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ln_step(kern: i64, x: i64, res: i64, w: i64, b: i64, out: i64, n_tok: usize, n_embd: usize, eps: f32, use_res: u32) -> bool {
    if w == 0 || b == 0 {
        return false;
    }
    let Some(p) = ln_params(n_tok, n_embd, use_res, eps) else { return false };
    dispatch_p(kern, &p, &[x, res, w, b, out], n_tok, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_rounds_to_nearest_even_as_zigs_float_cast() {
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.0), 0x0000);
        assert_eq!(f16_bits(-0.0), 0x8000);
        assert_eq!(f16_bits(65504.0), 0x7bff);
        assert_eq!(f16_bits(65520.0), 0x7c00); // half-way past the largest: to even, the infinity
        assert_eq!(f16_bits(65519.0), 0x7bff);
        assert_eq!(f16_bits(f32::INFINITY), 0x7c00);
        assert_eq!(f16_bits(1.0 / 3.0), 0x3555);
        assert_eq!(f16_bits(0.1), 0x2e66);
        assert_eq!(f16_bits(f32::from_bits(0x3380_0000)), 0x0001); // 2^-24, the smallest subnormal
        assert_eq!(f16_bits(f32::from_bits(0x3300_0000)), 0x0000); // 2^-25: half-way, to even
        assert_eq!(f16_bits(f32::from_bits(0x3340_0000)), 0x0001); // 3 * 2^-26 rounds up
        assert_eq!(f16_bits(f32::from_bits(0x3880_0000)), 0x0400); // 2^-14, the smallest normal
        assert_eq!(f16_bits(1.0 + f32::from_bits(0x3a00_0000)), 0x3c00); // 1 + 2^-11: half-way, to even (down)
        assert_eq!(f16_bits(1.0 + 3.0 * f32::from_bits(0x3a00_0000)), 0x3c02); // 1 + 3 * 2^-11: to even (up)
        assert_eq!(f16_bits(f32::NAN) & 0x7c00, 0x7c00);
    }

    #[test]
    fn the_attention_variants_and_their_eligibility() {
        assert!(att_variant_eligible(ATT_GENERIC, 1, 1));
        assert!(!att_variant_eligible(ATT_GENERIC, 0, 1));
        assert!(!att_variant_eligible(ATT_GENERIC, 257, 1));
        assert!(att_variant_eligible(ATT_RED64, 14, 32));
        assert!(att_variant_eligible(ATT_RED64, 14, 64));
        assert!(!att_variant_eligible(ATT_RED64, 14, 128));
        assert!(!att_variant_eligible(ATT_RED64, 14, 48)); // 64 % 48 != 0
        assert!(att_variant_eligible(ATT_RED128, 14, 128));
        assert!(att_variant_eligible(ATT_RED256, 256, 16));
        assert!(!att_variant_eligible(5, 14, 16));
        assert_eq!(attention_variant_name(1.9), Ok(b"red64".to_vec()));
        assert_eq!(attention_variant_name(-3.0), Ok(b"scan64".to_vec()));
        assert_eq!(attention_variant_name(f64::NAN), Ok(b"scan64".to_vec()));
        assert_eq!(attention_variant_name(5.0), Ok(Vec::new()));
        assert!(attention_variant_name(f64::INFINITY).is_err());
        assert!(std::ptr::eq(att_source(ATT_RED64), att_source(ATT_RED64))); // built once
        assert!(att_source(ATT_BROKEN).contains("0.001 * sum"));
        assert!(!att_source(ATT_RED64).contains("0.001 * sum"));
    }

    #[test]
    fn the_params_blobs_are_the_zigs_extern_structs() {
        assert_eq!(mm_params(1, 2, 3, 1), Some(vec![1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]));
        let a = att_params(14, 32, 2, 16, 0.25).unwrap();
        assert_eq!(a.len(), 32);
        assert_eq!(&a[16..20], &0.25f32.to_bits().to_le_bytes());
        assert_eq!(&a[20..32], &[0u8; 12]);
        let l = ln_params(3, 4, 1, 1e-12).unwrap();
        assert_eq!(l.len(), 32);
        assert_eq!(&l[16..20], &1e-12f32.to_bits().to_le_bytes());
        assert_eq!(mm_params(1 << 32, 1, 1, 0), None);
        let mut lcg = 101u32;
        lcg = lcg.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // the first value fill_lcg writes for seed 101: (r >> 8) / 2^24 - 0.5
        assert_eq!(lcg, 1_182_021_248);
        assert_eq!(f32_of(f64::from(lcg >> 8)) / 16_777_216.0 - 0.5, -0.224_789_26);
    }

    #[test]
    fn the_route_counters_and_the_knobs() {
        let _t = crate::part_i::tests::turn();
        set_min_tokens(1.5);
        set_min_tokens(f64::NAN);
        assert_eq!(min_tokens(), 32.0);
        set_min_tokens(40.0);
        assert_eq!(min_tokens(), 40.0);
        set_min_tokens(32.0);
        assert_eq!(phase_ms(-1), -1.0);
        assert_eq!(phase_ms(5), -1.0);
        assert_eq!(merge_qkv(), 1);
        set_merge_qkv(0);
        assert_eq!(merge_qkv(), 0);
        set_merge_qkv(7);
        assert_eq!(merge_qkv(), 1);
    }
}
