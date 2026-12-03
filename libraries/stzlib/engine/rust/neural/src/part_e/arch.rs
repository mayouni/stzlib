//! The Gemma 4 and LFM3 decoders' contracts (neural_gen.zig's `g4Read` / `g4Ok`, lines 2537-2667, and `l3Read` /
//! `l3Ok`, lines 3009-3142, at stzlib 9f08c4dec): every tensor each graph reads present and shaped to the file's own
//! sizes, checked once per model generation, before ggml sees any of it (SECURITY-MODELDATA-01's rule), and the shape
//! a forward pass and a kept prefix need. Also the cache shape of the model in place (`modelKvShape`, lines 2397-2412).
//!
//! The verdicts are the Zig's file-level `g_g4_gen / g_g4_ok / g_g4` and `g_l3_*`: one cache for the process, keyed on
//! the generation of the model in place (a drafter or a slot swapped in has its own, so its verdict is read again),
//! behind this module's own lock. Lock order: part D's (held by the forward pass that asks), then this one, then part
//! C's (each metadata read takes and releases it). This lock is never held while part D's is taken.

use crate::gguf_read::GgufFile;
use crate::part_d::meta;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_ggml::ffi as g;

/// The most layers either wiring takes (the Zig's fixed [256] arrays).
pub const MAX_LAYERS: usize = 256;

/// Gemma 4's shape, read from the file (the Zig's G4).
#[derive(Clone, Copy)]
pub struct G4 {
    pub n_layer: usize,
    /// n_embd
    pub d: usize,
    /// query heads
    pub h: usize,
    /// kv heads
    pub kv: usize,
    pub hd_g: usize,
    pub hd_s: usize,
    pub f: usize,
    /// the per-layer embedding's width
    pub p: usize,
    /// layers with their own cache: n_layer - shared_kv_layers
    pub own: usize,
    pub window: usize,
    pub base_g: f32,
    pub base_s: f32,
    pub eps: f32,
    pub softcap: f32,
    pub n_ctx_train: i32,
    /// the vocabulary rows of token_embd
    pub rows: i64,
    pub swa: [bool; MAX_LAYERS],
}

/// LFM3's shape, read from the file (the Zig's L3).
#[derive(Clone, Copy)]
pub struct L3 {
    pub n_layer: usize,
    pub d: usize,
    pub h: usize,
    pub kv: usize,
    pub hd: usize,
    pub f: usize,
    /// l_cache - 1
    pub dconv: usize,
    pub window: usize,
    pub base_g: f32,
    pub base_s: f32,
    pub eps: f32,
    pub n_ctx_train: i32,
    pub rows: i64,
    pub n_attn: usize,
    pub n_conv: usize,
    pub post: bool,
    pub attn: [bool; MAX_LAYERS],
    pub swa: [bool; MAX_LAYERS],
    /// the layer's place in its kind's cache
    pub idx: [usize; MAX_LAYERS],
}

/// g4Hd: the head width of layer il.
pub fn g4_hd(d: &G4, il: usize) -> usize {
    if d.swa[il] { d.hd_s } else { d.hd_g }
}

/// g4Src: the layer whose cache layer il reads (a shared layer reads the last own layer of its kind).
pub fn g4_src(d: &G4, il: usize) -> usize {
    if il < d.own {
        return il;
    }
    d.own - if d.swa[il] { 2 } else { 1 }
}

struct Cache {
    g4_gen: usize,
    g4: Option<G4>,
    l3_gen: usize,
    l3: Option<L3>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { g4_gen: usize::MAX, g4: None, l3_gen: usize::MAX, l3: None });

fn cache() -> MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// isGemma4: the model in place is a Gemma 4 decoder (general.architecture = "gemma4").
pub fn is_gemma4() -> bool {
    meta::arch_now() == b"gemma4"
}

/// isLfm3: the model in place is an LFM3 decoder (general.architecture = "lfm3").
pub fn is_lfm3() -> bool {
    meta::arch_now() == b"lfm3"
}

/// g4Ok: Gemma 4's shape when the model in place keeps its contract, read once per model generation.
pub fn g4_ok() -> Option<G4> {
    let m = meta::model_ctx();
    let generation = meta::generation();
    let mut c = cache();
    if c.g4_gen != generation {
        c.g4_gen = generation;
        c.g4 = if m.is_null() { None } else { meta::with(|f| g4_read(f, m)).flatten() };
    }
    c.g4
}

/// l3Ok: LFM3's shape when the model in place keeps its contract, read once per model generation.
pub fn l3_shape() -> Option<L3> {
    let m = meta::model_ctx();
    let generation = meta::generation();
    let mut c = cache();
    if c.l3_gen != generation {
        c.l3_gen = generation;
        c.l3 = if m.is_null() { None } else { meta::with(|f| l3_read(f, m)).flatten() };
    }
    c.l3
}

/// l3Ok(mctx()), as neural_model_has_generator asks it for an LFM3 file.
pub fn l3_ok() -> bool {
    l3_shape().is_some()
}

// ---- reading the file ---------------------------------------------------------------------------------------------------

/// "<arch><suffix>", or None when the architecture is empty or the key would pass the Zig's 96-byte buffer (its
/// bufPrintZ fails there).
fn arch_key(f: &GgufFile, suffix: &str) -> Option<CString> {
    let mut k = meta::arch(f);
    if k.is_empty() || k.len() + suffix.len() + 1 > 96 {
        return None;
    }
    k.extend_from_slice(suffix.as_bytes());
    CString::new(k).ok()
}

fn i64_of(n: usize) -> Option<i64> {
    i64::try_from(n).ok()
}

/// A size read by kvArchInt (from 0 to i32's largest, or its default 0).
fn size(f: &GgufFile, suffix: &str) -> usize {
    meta::arch_usize(f, suffix, 0)
}

/// kvArchInt(suffix, dflt) == want, with want a size of the file's own.
fn int_is(f: &GgufFile, suffix: &str, want: usize) -> bool {
    let Some(w) = i64_of(want) else { return false };
    meta::arch_int(f, suffix, w) == w
}

/// The n_ctx_train a rope is told: the trained context clamped to 1..2^24.
fn n_ctx_train(f: &GgufFile) -> i32 {
    let v = meta::arch_int(f, ".context_length", 2048).clamp(1, 1 << 24);
    i32::try_from(v).expect("clamped to 2^24")
}

fn ne(t: *mut g::GgmlTensor) -> Option<[i64; 4]> {
    if t.is_null() {
        return None;
    }
    // SAFETY: a live tensor of the model's weights (part D's lock is held by the forward pass, or part E's by a load,
    // and the model is freed only through them).
    Some(unsafe { (*t).ne })
}

/// g4Mat: a tensor of exactly [ne0, ne1, 1, 1].
fn mat(m: *mut g::GgmlContext, name: &str, ne0: usize, ne1: usize) -> bool {
    match (ne(meta::tensor_in(m, name)), i64_of(ne0), i64_of(ne1)) {
        (Some(n), Some(a), Some(b)) => n == [a, b, 1, 1],
        _ => false,
    }
}

/// g4Vec: an f32 vector of exactly n.
fn vec_f32(m: *mut g::GgmlContext, name: &str, n: usize) -> bool {
    let t = meta::tensor_in(m, name);
    let (Some(sizes), Some(n)) = (ne(t), i64_of(n)) else { return false };
    // SAFETY: a live tensor (ne answered Some for it).
    let ty = unsafe { (*t).type_ };
    ty == g::GGML_TYPE_F32 && sizes == [n, 1, 1, 1]
}

fn has(m: *mut g::GgmlContext, name: &str) -> bool {
    !meta::tensor_in(m, name).is_null()
}

/// The token table's rows when it is [D, rows >= 1, 1] (the fourth size is not checked, as in the Zig).
fn token_rows(m: *mut g::GgmlContext, d: usize) -> Option<i64> {
    let te = ne(meta::tensor_in(m, "token_embd.weight"))?;
    if Some(te[0]) != i64_of(d) || te[1] < 1 || te[2] != 1 {
        return None;
    }
    Some(te[1])
}

/// g4Read: Gemma 4's shape, or None when the file does not keep the wiring's contract.
fn g4_read(f: &GgufFile, m: *mut g::GgmlContext) -> Option<G4> {
    let l = meta::arch_int(f, ".block_count", 0);
    if !(2..=256).contains(&l) {
        return None;
    }
    let n_layer = usize::try_from(l).ok()?;
    let d = size(f, ".embedding_length");
    let h = size(f, ".attention.head_count");
    let kv = size(f, ".attention.head_count_kv");
    let hd_g = size(f, ".attention.key_length");
    let hd_s = size(f, ".attention.key_length_swa");
    let ff = size(f, ".feed_forward_length");
    let p = size(f, ".embedding_length_per_layer_input");
    let shared = size(f, ".attention.shared_kv_layers");
    let window = size(f, ".attention.sliding_window");
    if d == 0 || h == 0 || kv == 0 || h % kv != 0 || hd_g == 0 || hd_s == 0 || hd_s > hd_g || ff == 0 || p == 0 || window == 0 {
        return None;
    }
    if shared + 2 > n_layer {
        return None;
    }
    if d > 1 << 16 || ff > 1 << 18 || hd_g > 4096 || h > 1024 {
        return None;
    }
    if !int_is(f, ".attention.value_length", hd_g) || !int_is(f, ".attention.value_length_swa", hd_s) {
        return None;
    }
    let own = n_layer - shared;
    let base_g = meta::arch_f32(f, ".rope.freq_base", 10000.0);
    let base_s = meta::arch_f32(f, ".rope.freq_base_swa", 10000.0);
    let eps = meta::arch_f32(f, ".attention.layer_norm_rms_epsilon", 1e-6);
    let softcap = meta::arch_f32(f, ".final_logit_softcapping", 0.0);
    if !(eps >= 0.0) || !(softcap >= 0.0) || !(base_g > 0.0) || !(base_s > 0.0) {
        return None;
    }
    let n_ctx = n_ctx_train(f);
    // the rope turns the whole head of each kind (dimension_count = key_length): another split is not this wiring
    if !int_is(f, ".rope.dimension_count", hd_g) || !int_is(f, ".rope.dimension_count_swa", hd_s) {
        return None;
    }
    let pk = arch_key(f, ".attention.sliding_window_pattern")?;
    let pat = f.arr_bool(f.find(&pk))?;
    if pat.len() != n_layer {
        return None;
    }
    let mut d4 = G4 {
        n_layer,
        d,
        h,
        kv,
        hd_g,
        hd_s,
        f: ff,
        p,
        own,
        window,
        base_g,
        base_s,
        eps,
        softcap,
        n_ctx_train: n_ctx,
        rows: 0,
        swa: [false; MAX_LAYERS],
    };
    for (i, &b) in pat.iter().enumerate() {
        d4.swa[i] = b != 0;
    }
    // a shared layer reads the last own layer of its kind: that layer must be of its kind
    for il in own..n_layer {
        if d4.swa[g4_src(&d4, il)] != d4.swa[il] {
            return None;
        }
    }

    let pl = p * n_layer;
    d4.rows = token_rows(m, d)?;
    let v = usize::try_from(d4.rows).ok()?;
    if has(m, "output.weight") && !mat(m, "output.weight", d, v) {
        return None;
    }
    if !mat(m, "per_layer_token_embd.weight", pl, v) || !mat(m, "per_layer_model_proj.weight", d, pl) {
        return None;
    }
    if !vec_f32(m, "per_layer_proj_norm.weight", p) || !vec_f32(m, "output_norm.weight", d) {
        return None;
    }
    for il in 0..n_layer {
        let b = |s: &str| format!("blk.{il}.{s}");
        let hd = g4_hd(&d4, il);
        if !vec_f32(m, &b("attn_norm.weight"), d) {
            return None;
        }
        if !mat(m, &b("attn_q.weight"), d, h * hd) || !vec_f32(m, &b("attn_q_norm.weight"), hd) {
            return None;
        }
        if !mat(m, &b("attn_output.weight"), h * hd, d) {
            return None;
        }
        if il < own {
            if !mat(m, &b("attn_k.weight"), d, kv * hd) || !vec_f32(m, &b("attn_k_norm.weight"), hd) {
                return None;
            }
            if has(m, &b("attn_v.weight")) && !mat(m, &b("attn_v.weight"), d, kv * hd) {
                return None;
            }
        }
        if !d4.swa[il] && !vec_f32(m, "rope_freqs.weight", hd / 2) {
            return None;
        }
        if !vec_f32(m, &b("post_attention_norm.weight"), d) || !vec_f32(m, &b("ffn_norm.weight"), d) {
            return None;
        }
        if !mat(m, &b("ffn_gate.weight"), d, ff) || !mat(m, &b("ffn_up.weight"), d, ff) {
            return None;
        }
        if !mat(m, &b("ffn_down.weight"), ff, d) || !vec_f32(m, &b("post_ffw_norm.weight"), d) {
            return None;
        }
        if !mat(m, &b("inp_gate.weight"), d, p) || !mat(m, &b("proj.weight"), p, d) {
            return None;
        }
        if !vec_f32(m, &b("post_norm.weight"), d) {
            return None;
        }
        if has(m, &b("layer_output_scale.weight")) && !vec_f32(m, &b("layer_output_scale.weight"), 1) {
            return None;
        }
        // the mixture-of-experts variant: not this wiring
        if has(m, &b("ffn_gate_inp.weight")) {
            return None;
        }
    }
    Some(d4)
}

/// l3Read: LFM3's shape, or None when the file does not keep the wiring's contract.
fn l3_read(f: &GgufFile, m: *mut g::GgmlContext) -> Option<L3> {
    let l = meta::arch_int(f, ".block_count", 0);
    if !(2..=256).contains(&l) {
        return None;
    }
    let n_layer = usize::try_from(l).ok()?;
    let d = size(f, ".embedding_length");
    let h = size(f, ".attention.head_count");
    let hd = size(f, ".attention.key_length");
    let ff = size(f, ".feed_forward_length");
    let lc = meta::arch_int(f, ".shortconv.l_cache", 0);
    if !(2..=64).contains(&lc) {
        return None;
    }
    let dconv = usize::try_from(lc - 1).ok()?;
    let window = size(f, ".attention.sliding_window");
    if d == 0 || h == 0 || hd == 0 || ff == 0 || window == 0 {
        return None;
    }
    if d > 1 << 16 || ff > 1 << 18 || hd > 4096 || h > 1024 {
        return None;
    }
    if !int_is(f, ".attention.value_length", hd) || !int_is(f, ".rope.dimension_count", hd) {
        return None;
    }
    // the decision variant (non-causal attention) is another graph
    let ck = arch_key(f, ".attention.causal")?;
    if f.find(&ck) >= 0 && !f.bool_or(&ck, true) {
        return None;
    }
    let base_g = meta::arch_f32(f, ".rope.freq_base", 10000.0);
    let base_s = meta::arch_f32(f, ".rope.freq_base_swa", 10000.0);
    let eps = meta::arch_f32(f, ".attention.layer_norm_rms_epsilon", 1e-5);
    if !(eps >= 0.0) || !(base_g > 0.0) || !(base_s > 0.0) {
        return None;
    }
    let n_ctx = n_ctx_train(f);
    // the per-layer kv heads (0: a convolution) and the sliding pattern
    let kid = f.find(&arch_key(f, ".attention.head_count_kv")?);
    let mut kvs = [0i64; MAX_LAYERS];
    if let Some(a) = f.arr_of::<u32>(kid) {
        if a.len() != n_layer {
            return None;
        }
        for (i, &x) in a.iter().enumerate() {
            kvs[i] = i64::from(x);
        }
    } else if let Some(a) = f.arr_of::<i32>(kid) {
        if a.len() != n_layer {
            return None;
        }
        for (i, &x) in a.iter().enumerate() {
            kvs[i] = i64::from(x);
        }
    } else {
        return None;
    }
    let pat = f.arr_bool(f.find(&arch_key(f, ".attention.sliding_window_pattern")?))?;
    if pat.len() != n_layer {
        return None;
    }
    let mut d3 = L3 {
        n_layer,
        d,
        h,
        kv: 0,
        hd,
        f: ff,
        dconv,
        window,
        base_g,
        base_s,
        eps,
        n_ctx_train: n_ctx,
        rows: 0,
        n_attn: 0,
        n_conv: 0,
        post: false,
        attn: [false; MAX_LAYERS],
        swa: [false; MAX_LAYERS],
        idx: [0; MAX_LAYERS],
    };
    for i in 0..n_layer {
        d3.swa[i] = pat[i] != 0;
        if kvs[i] < 0 {
            return None;
        }
        d3.attn[i] = kvs[i] > 0;
        if d3.attn[i] {
            let k = usize::try_from(kvs[i]).ok()?;
            if d3.kv == 0 {
                d3.kv = k;
            } else if k != d3.kv {
                return None;
            }
            d3.idx[i] = d3.n_attn;
            d3.n_attn += 1;
        } else {
            if d3.swa[i] {
                return None;
            }
            d3.idx[i] = d3.n_conv;
            d3.n_conv += 1;
        }
    }
    if d3.n_attn == 0 || d3.kv == 0 || h % d3.kv != 0 {
        return None;
    }

    d3.rows = token_rows(m, d)?;
    let v = usize::try_from(d3.rows).ok()?;
    if has(m, "output.weight") && !mat(m, "output.weight", d, v) {
        return None;
    }
    if !vec_f32(m, "output_norm.weight", d) {
        return None;
    }
    d3.post = has(m, "blk.0.post_attention_norm.weight");
    let (kv, dc) = (d3.kv, d3.dconv);
    for il in 0..n_layer {
        let b = |s: &str| format!("blk.{il}.{s}");
        if !vec_f32(m, &b("attn_norm.weight"), d) || !vec_f32(m, &b("ffn_norm.weight"), d) {
            return None;
        }
        if d3.post {
            if !vec_f32(m, &b("post_attention_norm.weight"), d) || !vec_f32(m, &b("post_ffw_norm.weight"), d) {
                return None;
            }
        } else if has(m, &b("post_attention_norm.weight")) || has(m, &b("post_ffw_norm.weight")) {
            return None;
        }
        if !mat(m, &b("ffn_gate.weight"), d, ff) || !mat(m, &b("ffn_up.weight"), d, ff) {
            return None;
        }
        if !mat(m, &b("ffn_down.weight"), ff, d) {
            return None;
        }
        if d3.attn[il] {
            if !mat(m, &b("attn_q.weight"), d, h * hd) || !mat(m, &b("attn_k.weight"), d, kv * hd) {
                return None;
            }
            if !mat(m, &b("attn_v.weight"), d, kv * hd) || !mat(m, &b("attn_output.weight"), h * hd, d) {
                return None;
            }
            if !vec_f32(m, &b("attn_q_norm.weight"), hd) || !vec_f32(m, &b("attn_k_norm.weight"), hd) {
                return None;
            }
            if !mat(m, &b("attn_gate.weight"), d, h) {
                return None;
            }
            if !d3.swa[il] && !vec_f32(m, "rope_freqs.weight", hd / 2) {
                return None;
            }
        } else {
            let cw = meta::tensor_in(m, &b("shortconv.conv.weight"));
            let sizes = ne(cw)?;
            // SAFETY: a live tensor (ne answered Some for it).
            let ty = unsafe { (*cw).type_ };
            if ty != g::GGML_TYPE_F32 || Some(sizes[0]) != i64_of(dc + 1) || Some(sizes[1]) != i64_of(d) || sizes[2] != 1 {
                return None;
            }
            if !mat(m, &b("shortconv.in_proj.weight"), d, 3 * d) || !mat(m, &b("shortconv.out_proj.weight"), d, d) {
                return None;
            }
        }
    }
    Some(d3)
}

/// modelKvShape: the cache shape this model's forward uses, [layers with a cache, kv heads, head width]; None when the
/// model in place states none (or, for Gemma 4, does not keep its contract).
pub fn model_kv_shape() -> Option<[usize; 3]> {
    if meta::model_ctx().is_null() {
        return None;
    }
    if is_gemma4() {
        let d = g4_ok()?;
        return Some([d.own, d.kv, d.hd_g]);
    }
    meta::with(|f| {
        let n_embd = size(f, ".embedding_length");
        let n_head = size(f, ".attention.head_count");
        let n_layer = size(f, ".block_count");
        if n_embd == 0 || n_head == 0 || n_layer == 0 {
            return None;
        }
        let n_kv = meta::arch_usize(f, ".attention.head_count_kv", i64_of(n_head)?);
        let hd = meta::arch_usize(f, ".attention.key_length", i64_of(n_embd / n_head)?);
        if n_kv == 0 || hd == 0 {
            return None;
        }
        Some([n_layer, n_kv, hd])
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g4(own: usize, n_layer: usize, swa: &[bool]) -> G4 {
        let mut d = G4 {
            n_layer,
            d: 8,
            h: 2,
            kv: 1,
            hd_g: 8,
            hd_s: 4,
            f: 16,
            p: 2,
            own,
            window: 4,
            base_g: 1.0,
            base_s: 1.0,
            eps: 0.0,
            softcap: 0.0,
            n_ctx_train: 1,
            rows: 1,
            swa: [false; MAX_LAYERS],
        };
        d.swa[..swa.len()].copy_from_slice(swa);
        d
    }

    /// A shared layer reads the last own layer of its kind: the last own layer for a global one, the one before it for
    /// a sliding one (Gemma 4's pattern ends every block of layers with a global layer).
    #[test]
    fn a_shared_layer_reads_the_last_own_layer_of_its_kind() {
        let d = g4(4, 6, &[true, false, true, false, true, false]);
        assert_eq!((g4_src(&d, 1), g4_src(&d, 3)), (1, 3));
        assert_eq!(g4_src(&d, 4), 2);
        assert_eq!(g4_src(&d, 5), 3);
        assert_eq!((g4_hd(&d, 4), g4_hd(&d, 5)), (4, 8));
    }
}
