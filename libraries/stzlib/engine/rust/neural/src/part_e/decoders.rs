//! The Gemma 4 and LFM3 decoders: their graphs and their forward passes (neural_gen.zig's `buildGemma4Graph`,
//! `forwardGemma4`, `readLogits`, lines 2673-2884, and the LFM3 conv cache, `buildLfm3Graph` and `forwardLfm3`, lines
//! 3144-3355, at stzlib 9f08c4dec), called by part D's forward pass for a model of either architecture (part D's
//! hooks.rs), with part D's lock held: every function here takes the guard's target and never locks part D.
//!
//! GEMMA 4 (E4B, and NVIDIA's Nemotron 3.5 Bolt E4B), as llama.cpp b12283 wires it: the token rows scaled by
//! sqrt(n_embd); per-layer embeddings (a second table, plus a normed projection of the token's row, scaled by
//! 1/sqrt(2)) multiplied into a gated branch of every block; sliding and global attention layers by the file's pattern,
//! Q and K RMS-normed per head, V normed without weights, attention scale 1, NEOX rope (the global layers with the
//! file's frequency factors); the last shared_kv_layers layers read the cache of the last own layer of their kind;
//! norms after attention and after the GELU-gated feed-forward; a per-layer output scale; logits soft-capped.
//!
//! LFM3, as llama.cpp b12283 wires it: layers of two kinds by the file's per-layer head_count_kv -- a SHORT
//! CONVOLUTION (in_proj gives b, c and x; b*x through a causal convolution of width l_cache per channel; c times that;
//! out_proj), whose b*x is KEPT for every position in a cache shaped as the attention's (one [cap, n_embd] tensor a
//! layer, dconv zero rows first), so a reused prefix, a rollback and a drafter's cut work on it as on K and V -- and
//! ATTENTION (Q and K normed per head, NEOX rope, scale 1/sqrt(head), every head's output gated by sigmoid(attn_gate
//! x)); post-norms when the file has them; a SiLU-gated feed-forward; no logit cap.
//!
//! Both attend over the padded width (part D's pad_kv), so a token's numbers do not depend on how many tokens were read
//! with it, and both build their graph twice: for its shape in a context that allocates nothing, then in a pool of
//! exactly the size measured.
//!
//! Differences from the Zig, by rule: the pools (the second pass's, the conv cache) are allocated fallibly (part A1's
//! Pool), so memory the Zig's ggml_init would stop the host for fails the pass; the phases are timed on the monotonic
//! clock. The shape pass's 64 MB buffer is allocated per pass, as the Zig's ggml_init allocates it, and never written
//! by Rust (ggml writes only the headers it places there).

use super::arch::{self, G4, L3};
use crate::ggml_mem::Pool;
use crate::part_d::decoder::{self, DECODE_GRAPH_NODES, pad_kv};
use crate::part_d::meta;
use crate::part_d::state::{Gen, GenState};
use std::time::Instant;
use stz_ggml::ffi as g;

type Ctx = *mut g::GgmlContext;
type T = *mut g::GgmlTensor;

/// The shape pass's context: headers only, in this much memory.
const META_BYTES: usize = 64 * 1024 * 1024;

fn i64_of(n: usize) -> i64 {
    i64::try_from(n).expect("a size fits an i64 (the Zig's @intCast)")
}

fn c_int_of(n: usize) -> i32 {
    i32::try_from(n).expect("a size fits a c_int (the Zig's @intCast)")
}

/// @floatFromInt of a size, to f32 (the nearest).
#[allow(clippy::cast_precision_loss)]
fn f32_of(n: usize) -> f32 {
    n as f32
}

/// A ggml constructor's answer, which ggml never leaves null but on a misuse.
fn nn(p: T, what: &str) -> T {
    assert!(!p.is_null(), "ggml answered no tensor for {what}");
    p
}

fn ptr(addr: usize) -> T {
    std::ptr::with_exposed_provenance_mut(addr)
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// getT: a tensor of the model the contract guarantees.
fn get_t(m: Ctx, name: &str) -> T {
    let t = meta::tensor_in(m, name);
    assert!(!t.is_null(), "the model has no tensor {name}");
    t
}

/// g4Norm: RMS norm, then the weights.
///
/// # Safety
/// `ctx` is a live context holding the graph, `x` and `w` tensors ggml may combine.
unsafe fn norm(ctx: Ctx, x: T, w: T, eps: f32) -> T {
    // SAFETY: as this function's contract says.
    unsafe { nn(g::ggml_mul(ctx, nn(g::ggml_rms_norm(ctx, x, eps), "rms_norm"), w), "norm mul") }
}

/// NEOX rope over a whole head, as both wirings turn it.
///
/// # Safety
/// As `norm`; `ff` is a tensor of frequency factors or null.
unsafe fn rope(ctx: Ctx, x: T, positions: T, ff: T, hd: usize, n_ctx: i32, base: f32) -> T {
    // SAFETY: as this function's contract says.
    unsafe {
        nn(
            g::ggml_rope_ext(ctx, x, positions, ff, c_int_of(hd), g::GGML_ROPE_TYPE_NEOX, n_ctx, base, 1.0, 0.0, 1.0, 0.0, 0.0),
            "rope",
        )
    }
}

/// The inputs of a graph: the token ids, their positions, and the global and sliding masks [kv_len, n*grp] (query x
/// is token x % n at position n_past + x % n; a key W or more positions back is out of the sliding window: llama.cpp's
/// LLAMA_SWA_TYPE_STANDARD).
///
/// # Safety
/// `ctx` is a live context; with `fill`, it allocates the tensors' data.
unsafe fn inputs(ctx: Ctx, ids: &[i32], n_past: usize, grp: usize, window: usize, fill: bool) -> (T, T, T, T) {
    let n = ids.len();
    let kv_len = pad_kv(n_past + n);
    // SAFETY: as this function's contract says; data is written only when `fill`, each tensor within its own size.
    unsafe {
        let tokens = nn(g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, i64_of(n)), "tokens");
        let positions = nn(g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, i64_of(n)), "positions");
        let mask_g = nn(g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, i64_of(kv_len), i64_of(n * grp)), "mask_g");
        let mask_s = nn(g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, i64_of(kv_len), i64_of(n * grp)), "mask_s");
        if fill {
            let td = std::slice::from_raw_parts_mut((*tokens).data.cast::<i32>(), n);
            let pd = std::slice::from_raw_parts_mut((*positions).data.cast::<i32>(), n);
            for i in 0..n {
                td[i] = ids[i];
                pd[i] = c_int_of(n_past + i);
            }
            let mg = std::slice::from_raw_parts_mut((*mask_g).data.cast::<f32>(), kv_len * n * grp);
            let ms = std::slice::from_raw_parts_mut((*mask_s).data.cast::<f32>(), kv_len * n * grp);
            for x in 0..n * grp {
                let q = n_past + x % n;
                for k in 0..kv_len {
                    let seen = k <= q;
                    mg[x * kv_len + k] = if seen { 0.0 } else { -1.0e9 };
                    ms[x * kv_len + k] = if seen && q - k < window { 0.0 } else { -1.0e9 };
                }
            }
        }
        (tokens, positions, mask_g, mask_s)
    }
}

/// The cache writes of one attention layer: the new K as is and V transposed, through views at n_past.
///
/// # Safety
/// `kt` and `vt` are a layer's cache tensors, sized for n_past + n keys of width >= hd.
#[allow(clippy::too_many_arguments)]
unsafe fn write_kv(ctx: Ctx, kt: T, vt: T, k3: T, v3: T, hd: usize, n: usize, kv: usize, n_past: usize, kouts: &mut Vec<T>) {
    // SAFETY: as this function's contract says.
    unsafe {
        let kcur = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, k3, 0, 2, 1, 3), "permute")), "kcur");
        let vcur = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, v3, 0, 2, 1, 3), "permute")), "vcur");
        let (knb1, knb2) = ((*kt).nb[1], (*kt).nb[2]);
        let (vnb0, vnb1, vnb2) = ((*vt).nb[0], (*vt).nb[1], (*vt).nb[2]);
        let kview = nn(g::ggml_view_3d(ctx, kt, i64_of(hd), i64_of(n), i64_of(kv), knb1, knb2, n_past * knb1), "kview");
        let vview = nn(g::ggml_view_3d(ctx, vt, i64_of(n), i64_of(hd), i64_of(kv), vnb1, vnb2, n_past * vnb0), "vview");
        kouts.push(nn(g::ggml_cpy(ctx, kcur, kview), "cpy k"));
        kouts.push(nn(g::ggml_cpy(ctx, nn(g::ggml_permute(ctx, vcur, 1, 0, 2, 3), "permute"), vview), "cpy v"));
    }
}

/// Group-query attention over the cache's padded width: [hd*h, n] out.
///
/// # Safety
/// As `write_kv`, with q3 [hd, h, n].
#[allow(clippy::too_many_arguments)]
unsafe fn attend(ctx: Ctx, kt: T, vt: T, q3: T, mask: T, scale: f32, hd: usize, n: usize, h: usize, kv: usize, kv_len: usize) -> T {
    let grp = h / kv;
    // SAFETY: as this function's contract says.
    unsafe {
        let (knb1, knb2) = ((*kt).nb[1], (*kt).nb[2]);
        let (vnb1, vnb2) = ((*vt).nb[1], (*vt).nb[2]);
        let k_all = nn(g::ggml_view_3d(ctx, kt, i64_of(hd), i64_of(kv_len), i64_of(kv), knb1, knb2, 0), "k_all");
        let v_t = nn(g::ggml_view_3d(ctx, vt, i64_of(kv_len), i64_of(hd), i64_of(kv), vnb1, vnb2, 0), "vt");
        let qp = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, q3, 0, 2, 1, 3), "permute")), "qp"); // [hd, n, h]
        let qv = nn(g::ggml_reshape_3d(ctx, qp, i64_of(hd), i64_of(n * grp), i64_of(kv)), "qv");
        let mut kq = nn(g::ggml_mul_mat(ctx, k_all, qv), "kq");
        kq = nn(g::ggml_soft_max_ext(ctx, kq, mask, scale, 0.0), "softmax");
        let mut kqv = nn(g::ggml_mul_mat(ctx, v_t, kq), "kqv");
        kqv = nn(g::ggml_reshape_3d(ctx, kqv, i64_of(hd), i64_of(n), i64_of(h)), "kqv3");
        nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, kqv, 0, 2, 1, 3), "permute")), "kqv cont") // [hd, h, n]
    }
}

/// The last rows' logits and the graph: the cache writes expanded first, in layer order, then the logits.
///
/// # Safety
/// `ctx` holds x_f [d, n]; `m` is the model's weights.
#[allow(clippy::too_many_arguments)]
unsafe fn finish(ctx: Ctx, m: Ctx, x_f: T, d: usize, n: usize, rows_out: usize, softcap: f32, kouts: &[T]) -> Option<(*mut g::GgmlCgraph, T)> {
    // SAFETY: as this function's contract says.
    unsafe {
        let n_out = rows_out.min(n).max(1);
        let xnb1 = (*x_f).nb[1];
        let last =
            nn(g::ggml_cont(ctx, nn(g::ggml_view_2d(ctx, x_f, i64_of(d), i64_of(n_out), xnb1, (n - n_out) * xnb1), "last")), "last cont");
        let out_w = meta::tensor_in(m, "output.weight");
        let lm_w = if out_w.is_null() { get_t(m, "token_embd.weight") } else { out_w };
        let mut logits = nn(g::ggml_mul_mat(ctx, lm_w, last), "logits");
        if softcap > 0.0 {
            logits = nn(g::ggml_scale(ctx, logits, 1.0 / softcap), "softcap");
            logits = nn(g::ggml_tanh(ctx, logits), "tanh");
            logits = nn(g::ggml_scale(ctx, logits, softcap), "softcap");
        }
        let graph = g::ggml_new_graph_custom(ctx, DECODE_GRAPH_NODES, false);
        if graph.is_null() {
            return None;
        }
        for &t in kouts {
            g::ggml_build_forward_expand(graph, t);
        }
        g::ggml_build_forward_expand(graph, logits);
        Some((graph, logits))
    }
}

// ---- Gemma 4 ------------------------------------------------------------------------------------------------------------

/// buildGemma4Graph: one Gemma 4 forward's graph; with `fill` false, for its shape only. `kt` and `vt` are the cache's
/// tensors (the own layers').
#[allow(clippy::too_many_arguments)]
fn build_gemma4(
    ctx: Ctx,
    m: Ctx,
    ids: &[i32],
    d: &G4,
    n_past: usize,
    rows_out: usize,
    kt: &[usize],
    vt: &[usize],
    fill: bool,
    kouts: &mut Vec<T>,
) -> Option<(*mut g::GgmlCgraph, T)> {
    let n = ids.len();
    let kv_len = pad_kv(n_past + n);
    let grp = d.h / d.kv;
    let dd = d.d;
    let (p, l) = (d.p, d.n_layer);
    // SAFETY: ggml's API on `ctx` (made by the caller, holding this graph), the model's weights `m` (whose every tensor
    // read here the contract checked) and the cache's tensors (sized by ensure_kv for kv_len keys of width hd_g).
    unsafe {
        let (tokens, positions, mask_g, mask_s) = inputs(ctx, ids, n_past, grp, d.window, fill);
        // the token rows, scaled by sqrt(n_embd)
        let mut inp_l = nn(g::ggml_get_rows(ctx, get_t(m, "token_embd.weight"), tokens), "get_rows");
        inp_l = nn(g::ggml_scale(ctx, inp_l, f32_of(dd).sqrt()), "scale");

        // the per-layer inputs [P, n, L]: the table's rows plus the normed projection of the scaled token row
        let mut ple = nn(g::ggml_get_rows(ctx, get_t(m, "per_layer_token_embd.weight"), tokens), "ple rows");
        ple = nn(g::ggml_scale(ctx, ple, f32_of(p).sqrt() / std::f32::consts::SQRT_2), "ple scale");
        ple = nn(g::ggml_reshape_3d(ctx, ple, i64_of(p), i64_of(l), i64_of(n)), "ple 3d");
        let mut proj = nn(g::ggml_mul_mat(ctx, get_t(m, "per_layer_model_proj.weight"), inp_l), "proj");
        proj = nn(g::ggml_reshape_3d(ctx, proj, i64_of(p), i64_of(l), i64_of(n)), "proj 3d");
        proj = nn(g::ggml_rms_norm(ctx, proj, d.eps * f32_of(dd)), "proj norm"); // eps / (1/sqrt(D))^2
        let pnorm = nn(g::ggml_scale(ctx, get_t(m, "per_layer_proj_norm.weight"), std::f32::consts::FRAC_1_SQRT_2), "pnorm");
        proj = nn(g::ggml_mul(ctx, proj, pnorm), "proj mul");
        ple = nn(g::ggml_add(ctx, proj, ple), "ple add");
        ple = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, ple, 0, 2, 1, 3), "permute")), "ple cont"); // [P, n, L]
        let (ple_nb1, ple_nb2) = ((*ple).nb[1], (*ple).nb[2]);

        let rope_f = meta::tensor_in(m, "rope_freqs.weight");
        for il in 0..l {
            let b = |s: &str| format!("blk.{il}.{s}");
            let hd = arch::g4_hd(d, il);
            let is_swa = d.swa[il];
            let base = if is_swa { d.base_s } else { d.base_g };
            let ff = if is_swa { std::ptr::null_mut() } else { rope_f };

            let mut cur = norm(ctx, inp_l, get_t(m, &b("attn_norm.weight")), d.eps);
            let mut q = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_q.weight")), cur), "q");
            q = nn(g::ggml_reshape_3d(ctx, q, i64_of(hd), i64_of(d.h), i64_of(n)), "q3");
            q = norm(ctx, q, get_t(m, &b("attn_q_norm.weight")), d.eps);
            q = rope(ctx, q, positions, ff, hd, d.n_ctx_train, base);

            let src = arch::g4_src(d, il);
            let ktt = ptr(kt[src]);
            let vtt = ptr(vt[src]);
            if il < d.own {
                let mut k = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_k.weight")), cur), "k");
                let wv = meta::tensor_in(m, &b("attn_v.weight"));
                let v = if wv.is_null() { k } else { nn(g::ggml_mul_mat(ctx, wv, cur), "v") };
                k = nn(g::ggml_reshape_3d(ctx, k, i64_of(hd), i64_of(d.kv), i64_of(n)), "k3");
                k = norm(ctx, k, get_t(m, &b("attn_k_norm.weight")), d.eps);
                k = rope(ctx, k, positions, ff, hd, d.n_ctx_train, base);
                let mut v3 = nn(g::ggml_reshape_3d(ctx, v, i64_of(hd), i64_of(d.kv), i64_of(n)), "v3");
                v3 = nn(g::ggml_rms_norm(ctx, v3, d.eps), "v norm");
                write_kv(ctx, ktt, vtt, k, v3, hd, n, d.kv, n_past, kouts);
            }
            let mask = if is_swa { mask_s } else { mask_g };
            let mut kqv = attend(ctx, ktt, vtt, q, mask, 1.0, hd, n, d.h, d.kv, kv_len);
            kqv = nn(g::ggml_reshape_2d(ctx, kqv, i64_of(hd * d.h), i64_of(n)), "kqv2");
            cur = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_output.weight")), kqv), "attn out");
            cur = norm(ctx, cur, get_t(m, &b("post_attention_norm.weight")), d.eps);
            let attn_out = nn(g::ggml_add(ctx, cur, inp_l), "residual");

            // the GELU-gated feed-forward, normed before and after
            let mut h2 = norm(ctx, attn_out, get_t(m, &b("ffn_norm.weight")), d.eps);
            let up = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_up.weight")), h2), "up");
            let gate = nn(g::ggml_gelu(ctx, nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_gate.weight")), h2), "gate")), "gelu");
            h2 = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_down.weight")), nn(g::ggml_mul(ctx, gate, up), "geglu")), "down");
            h2 = norm(ctx, h2, get_t(m, &b("post_ffw_norm.weight")), d.eps);
            cur = nn(g::ggml_add(ctx, h2, attn_out), "residual");

            // the per-layer embedding branch
            let mut pe = nn(g::ggml_gelu(ctx, nn(g::ggml_mul_mat(ctx, get_t(m, &b("inp_gate.weight")), cur), "inp gate")), "gelu");
            let slice = nn(g::ggml_view_2d(ctx, ple, i64_of(p), i64_of(n), ple_nb1, il * ple_nb2), "ple slice");
            pe = nn(g::ggml_mul(ctx, pe, slice), "pe mul");
            pe = nn(g::ggml_mul_mat(ctx, get_t(m, &b("proj.weight")), pe), "pe proj");
            pe = norm(ctx, pe, get_t(m, &b("post_norm.weight")), d.eps);
            cur = nn(g::ggml_add(ctx, cur, pe), "pe add");

            let os = meta::tensor_in(m, &b("layer_output_scale.weight"));
            if !os.is_null() {
                cur = nn(g::ggml_mul(ctx, cur, os), "output scale");
            }
            inp_l = cur;
        }

        let x_f = norm(ctx, inp_l, get_t(m, "output_norm.weight"), d.eps);
        finish(ctx, m, x_f, dd, n, rows_out, d.softcap, kouts)
    }
}

/// forwardGemma4: one Gemma 4 forward over `ids` with the current cache; the last token's logits in st.logits (and each
/// row's best token when rows_out asks for several).
pub fn forward_gemma4(g: &mut Gen, ids: &[i32]) -> bool {
    let m = meta::model_ctx();
    if m.is_null() || ids.is_empty() {
        return false;
    }
    let Some(d) = arch::g4_ok() else {
        return false;
    };
    if ids.iter().any(|&t| t < 0 || i64::from(t) >= d.rows) {
        return false;
    }
    let need = pad_kv(g.st.n_past + ids.len());
    if !decoder::ensure_kv(&mut g.st, d.own, d.kv, d.hd_g, need) {
        return false;
    }
    let n_past = g.st.n_past;
    let (kt, vt) = (g.st.kt.clone(), g.st.vt.clone());
    let rows_out = g.rows_out;
    let build = |ctx: Ctx, fill: bool, kouts: &mut Vec<T>| build_gemma4(ctx, m, ids, &d, n_past, rows_out, &kt, &vt, fill, kouts);
    run(g, ids, n_past, false, &build)
}

// ---- LFM3 ---------------------------------------------------------------------------------------------------------------

/// resetConv: no conv cache.
pub fn reset_conv(st: &mut GenState) {
    st.cvctx = None;
    st.cv.clear();
    st.cv_cap = 0;
    st.cv_shape = [0, 0];
}

/// ensureConv: the conv cache holds `need` rows (the dconv zero rows and every position) of n_conv layers x d channels
/// -- allocated (zeroed), or grown by doubling with the rows held copied across. False when the memory cannot be had.
pub fn ensure_conv(st: &mut GenState, n_conv: usize, d: usize, dconv: usize, need: usize) -> bool {
    if st.cv.len() == n_conv && st.cv_shape == [d, dconv] && st.cv_cap >= need {
        return true;
    }
    if !st.cv.is_empty() && (st.cv.len() != n_conv || st.cv_shape != [d, dconv]) {
        reset_conv(st);
    }
    let mut cap: usize = if st.cv_cap == 0 { 256 } else { st.cv_cap };
    while cap < need {
        cap *= 2;
    }
    // SAFETY: ggml_tensor_overhead reads two constants.
    let overhead = unsafe { g::ggml_tensor_overhead() };
    let bytes = n_conv * (cap * d * 4 + overhead + 128) + 65536;
    // zeroed (Pool): the dconv rows before position 0 must read 0
    let Some(pool) = Pool::new(bytes) else {
        return false;
    };
    let mut nt: Vec<usize> = Vec::with_capacity(n_conv);
    for _ in 0..n_conv {
        // SAFETY: a tensor made in the pool's own context, sized above to hold them all.
        let t = unsafe { g::ggml_new_tensor_2d(pool.ctx(), g::GGML_TYPE_F32, i64_of(cap), i64_of(d)) };
        if t.is_null() {
            return false;
        }
        nt.push(t.expose_provenance());
    }
    if st.cvctx.is_some() && st.cv.len() == n_conv {
        let keep = (dconv + st.n_past).min(st.cv_cap); // the zero rows and every position held
        let old_cap = st.cv_cap;
        for l in 0..n_conv {
            // SAFETY: two f32 tensors [old_cap, d] and [cap, d], cap >= old_cap; each channel's first `keep` <= old_cap
            // floats are inside both.
            unsafe {
                let o = (*ptr(st.cv[l])).data.cast::<f32>();
                let nw = (*ptr(nt[l])).data.cast::<f32>();
                for ch in 0..d {
                    std::ptr::copy_nonoverlapping(o.add(old_cap * ch), nw.add(cap * ch), keep);
                }
            }
        }
    }
    st.cv = nt;
    st.cvctx = Some(pool);
    st.cv_cap = cap;
    st.cv_shape = [d, dconv];
    true
}

/// buildLfm3Graph: one LFM3 forward's graph; with `fill` false, for its shape only.
#[allow(clippy::too_many_arguments)]
fn build_lfm3(
    ctx: Ctx,
    m: Ctx,
    ids: &[i32],
    d: &L3,
    n_past: usize,
    rows_out: usize,
    kt: &[usize],
    vt: &[usize],
    cv: &[usize],
    fill: bool,
    kouts: &mut Vec<T>,
) -> Option<(*mut g::GgmlCgraph, T)> {
    let n = ids.len();
    let kv_len = pad_kv(n_past + n);
    let grp = d.h / d.kv;
    let (dd, hd) = (d.d, d.hd);
    // SAFETY: as build_gemma4's; the conv cache's tensors are [cap, d] with cap >= dconv + n_past + n (ensure_conv).
    unsafe {
        let (tokens, positions, mask_g, mask_s) = inputs(ctx, ids, n_past, grp, d.window, fill);
        let mut inp_l = nn(g::ggml_get_rows(ctx, get_t(m, "token_embd.weight"), tokens), "get_rows");
        let rope_f = meta::tensor_in(m, "rope_freqs.weight");
        let scale: f32 = 1.0 / f32_of(hd).sqrt();
        for il in 0..d.n_layer {
            let b = |s: &str| format!("blk.{il}.{s}");
            let cur_in = norm(ctx, inp_l, get_t(m, &b("attn_norm.weight")), d.eps);
            let mut cur;
            if d.attn[il] {
                let is_swa = d.swa[il];
                let base = if is_swa { d.base_s } else { d.base_g };
                let ff = if is_swa { std::ptr::null_mut() } else { rope_f };
                let mut q = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_q.weight")), cur_in), "q");
                q = nn(g::ggml_reshape_3d(ctx, q, i64_of(hd), i64_of(d.h), i64_of(n)), "q3");
                q = norm(ctx, q, get_t(m, &b("attn_q_norm.weight")), d.eps);
                q = rope(ctx, q, positions, ff, hd, d.n_ctx_train, base);
                let mut k = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_k.weight")), cur_in), "k");
                k = nn(g::ggml_reshape_3d(ctx, k, i64_of(hd), i64_of(d.kv), i64_of(n)), "k3");
                k = norm(ctx, k, get_t(m, &b("attn_k_norm.weight")), d.eps);
                k = rope(ctx, k, positions, ff, hd, d.n_ctx_train, base);
                let v = nn(
                    g::ggml_reshape_3d(
                        ctx,
                        nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_v.weight")), cur_in), "v"),
                        i64_of(hd),
                        i64_of(d.kv),
                        i64_of(n),
                    ),
                    "v3",
                );
                let ktt = ptr(kt[d.idx[il]]);
                let vtt = ptr(vt[d.idx[il]]);
                write_kv(ctx, ktt, vtt, k, v, hd, n, d.kv, n_past, kouts);
                let mask = if is_swa { mask_s } else { mask_g };
                let mut kqv = attend(ctx, ktt, vtt, q, mask, scale, hd, n, d.h, d.kv, kv_len); // [hd, h, n]
                // every head's output scaled by sigmoid(attn_gate x)
                let mut gate =
                    nn(g::ggml_sigmoid(ctx, nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_gate.weight")), cur_in), "gate")), "sigmoid");
                gate = nn(g::ggml_reshape_3d(ctx, gate, 1, i64_of(d.h), i64_of(n)), "gate3");
                kqv = nn(g::ggml_mul(ctx, kqv, gate), "gated");
                kqv = nn(g::ggml_reshape_2d(ctx, kqv, i64_of(hd * d.h), i64_of(n)), "kqv2");
                cur = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_output.weight")), kqv), "attn out");
            } else {
                let bcx = nn(g::ggml_mul_mat(ctx, get_t(m, &b("shortconv.in_proj.weight")), cur_in), "bcx"); // [3D, n]
                let es = g::ggml_element_size(bcx);
                let bnb1 = (*bcx).nb[1];
                let bb = nn(g::ggml_view_2d(ctx, bcx, i64_of(dd), i64_of(n), bnb1, 0), "b");
                let cc = nn(g::ggml_view_2d(ctx, bcx, i64_of(dd), i64_of(n), bnb1, dd * es), "c");
                let x = nn(g::ggml_view_2d(ctx, bcx, i64_of(dd), i64_of(n), bnb1, 2 * dd * es), "x");
                let bx_t = nn(g::ggml_cont(ctx, nn(g::ggml_transpose(ctx, nn(g::ggml_mul(ctx, bb, x), "bx")), "transpose")), "bxT"); // [n, D]
                let ct = ptr(cv[d.idx[il]]);
                let (cnb0, cnb1) = ((*ct).nb[0], (*ct).nb[1]);
                let cview = nn(g::ggml_view_2d(ctx, ct, i64_of(n), i64_of(dd), cnb1, (d.dconv + n_past) * cnb0), "cview");
                kouts.push(nn(g::ggml_cpy(ctx, bx_t, cview), "cpy conv"));
                // the window: the dconv values before this read and the n it writes (the cache's zero rows stand before
                // position 0)
                let win = nn(
                    g::ggml_cont(ctx, nn(g::ggml_view_2d(ctx, ct, i64_of(d.dconv + n), i64_of(dd), cnb1, n_past * cnb0), "win")),
                    "win cont",
                );
                let sx = nn(g::ggml_reshape_3d(ctx, win, i64_of(d.dconv + n), i64_of(dd), 1), "sx");
                let conv = nn(g::ggml_ssm_conv(ctx, sx, get_t(m, &b("shortconv.conv.weight"))), "ssm_conv"); // [D, n, 1]
                let y = nn(g::ggml_mul(ctx, cc, nn(g::ggml_reshape_2d(ctx, conv, i64_of(dd), i64_of(n)), "conv2")), "y");
                cur = nn(g::ggml_mul_mat(ctx, get_t(m, &b("shortconv.out_proj.weight")), y), "out proj");
            }
            if d.post {
                cur = norm(ctx, cur, get_t(m, &b("post_attention_norm.weight")), d.eps);
            }
            cur = nn(g::ggml_add(ctx, inp_l, cur), "residual");
            let fn_ = norm(ctx, cur, get_t(m, &b("ffn_norm.weight")), d.eps);
            let up = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_up.weight")), fn_), "up");
            let gt = nn(g::ggml_silu(ctx, nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_gate.weight")), fn_), "gate")), "silu");
            let mut ffo = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_down.weight")), nn(g::ggml_mul(ctx, gt, up), "swiglu")), "down");
            if d.post {
                ffo = norm(ctx, ffo, get_t(m, &b("post_ffw_norm.weight")), d.eps);
            }
            inp_l = nn(g::ggml_add(ctx, cur, ffo), "residual");
        }
        let x_f = norm(ctx, inp_l, get_t(m, "output_norm.weight"), d.eps);
        finish(ctx, m, x_f, dd, n, rows_out, 0.0, kouts)
    }
}

/// forwardLfm3: one LFM3 forward over `ids` with the current caches (attention and convolution).
pub fn forward_lfm3(g: &mut Gen, ids: &[i32]) -> bool {
    let m = meta::model_ctx();
    if m.is_null() || ids.is_empty() {
        return false;
    }
    let Some(d) = arch::l3_shape() else {
        return false;
    };
    if ids.iter().any(|&t| t < 0 || i64::from(t) >= d.rows) {
        return false;
    }
    let n_new = ids.len();
    let need = pad_kv(g.st.n_past + n_new);
    if !decoder::ensure_kv(&mut g.st, d.n_attn, d.kv, d.hd, need) {
        return false;
    }
    let rows = d.dconv + g.st.n_past + n_new;
    if d.n_conv > 0 && !ensure_conv(&mut g.st, d.n_conv, d.d, d.dconv, rows) {
        return false;
    }
    let n_past = g.st.n_past;
    let (kt, vt, cv) = (g.st.kt.clone(), g.st.vt.clone(), g.st.cv.clone());
    let rows_out = g.rows_out;
    let build = |ctx: Ctx, fill: bool, kouts: &mut Vec<T>| build_lfm3(ctx, m, ids, &d, n_past, rows_out, &kt, &vt, &cv, fill, kouts);
    run(g, ids, n_past, true, &build)
}

// ---- the pass -----------------------------------------------------------------------------------------------------------

type Build<'a> = dyn Fn(Ctx, bool, &mut Vec<T>) -> Option<(*mut g::GgmlCgraph, T)> + 'a;

/// The two builds, the compute, the record of the ids and the logits read back, as forwardGemma4 and forwardLfm3 time
/// them (Gemma 4: phases 0, 1, 2, 3, 5; LFM3: 0, 2 counting the pool's allocation, 3, 5).
fn run(g: &mut Gen, ids: &[i32], n_past: usize, lfm3: bool, build: &Build) -> bool {
    let n_new = ids.len();
    let mut kouts: Vec<T> = Vec::new();

    // pass 1: the graph's shape, in a context that holds headers and no data
    let mut tp = Instant::now();
    let pool_bytes;
    {
        let mut buf: Vec<u128> = Vec::new();
        if buf.try_reserve_exact(META_BYTES / 16).is_err() {
            return false;
        }
        let params = g::GgmlInitParams { mem_size: META_BYTES, mem_buffer: buf.as_mut_ptr().cast(), no_alloc: true };
        // SAFETY: an allocation of META_BYTES bytes, 16-aligned, alive until after the context is freed below; ggml
        // writes only its object headers there, and Rust never reads it.
        let meta_ctx = unsafe { g::ggml_init(params) };
        if meta_ctx.is_null() {
            return false;
        }
        let built = build(meta_ctx, false, &mut kouts);
        pool_bytes = decoder::graph_pool_bytes(meta_ctx);
        // SAFETY: the context made above, freed once; its buffer is ours, dropped after.
        unsafe { g::ggml_free(meta_ctx) };
        if built.is_none() {
            return false;
        }
    }
    kouts.clear();
    g.last_pool_bytes = pool_bytes;
    g.phase[0] = ms_since(tp);
    tp = Instant::now();

    // pass 2: the same graph, in a pool of exactly the size pass 1 measured
    let Some(pool) = Pool::new(pool_bytes + 64 * 1024) else {
        return false;
    };
    if !lfm3 {
        g.phase[1] = ms_since(tp);
        tp = Instant::now();
    }
    let Some((graph, logits)) = build(pool.ctx(), true, &mut kouts) else {
        return false;
    };
    g.phase[2] = ms_since(tp);
    tp = Instant::now();
    let threads = if n_new > 1 { g.threads_many } else { g.threads_one };
    // SAFETY: a graph of the pool's context, planned for `threads` threads with no threadpool.
    let mut plan = unsafe { g::ggml_graph_plan(graph, threads, std::ptr::null_mut()) };
    let mut work: Vec<u8> = Vec::new();
    if plan.work_size > 0 {
        if work.try_reserve_exact(plan.work_size).is_err() {
            return false;
        }
        work.resize(plan.work_size, 0);
        plan.work_data = work.as_mut_ptr();
    }
    // SAFETY: the graph and its plan, with a work buffer of the plan's size alive for the call.
    let _ = unsafe { g::ggml_graph_compute(graph, &raw mut plan) };
    g.phase[3] = ms_since(tp);
    g.st.n_past = n_past + n_new;
    decoder::kv_ids_set(&mut g.st, n_past, ids, false);
    let ok = read_logits(g, logits);
    drop(pool);
    ok
}

/// readLogits: the last row's logits into st.logits, and each row's best token into row_best when there are several.
fn read_logits(g: &mut Gen, logits: T) -> bool {
    let tp = Instant::now();
    // SAFETY: the logits tensor of the computed graph: [n_vocab, n_rows] f32s, contiguous, in the pool still held.
    let (n_vocab_t, n_rows, all) = unsafe {
        let nv = usize::try_from((*logits).ne[0]).expect("a tensor's size is not negative");
        let nr = usize::try_from((*logits).ne[1]).expect("a tensor's size is not negative");
        (nv, nr, std::slice::from_raw_parts((*logits).data.cast::<f32>(), nv * nr))
    };
    g.row_best.clear();
    if n_rows > 1 {
        for r in 0..n_rows {
            let row = &all[r * n_vocab_t..(r + 1) * n_vocab_t];
            let mut best = 0usize;
            let mut bestv: f32 = -3.4e38;
            for (i, &v) in row.iter().enumerate() {
                if v > bestv {
                    bestv = v;
                    best = i;
                }
            }
            g.row_best.push(i32::try_from(best).expect("a token id fits an i32"));
        }
    }
    let last = &all[(n_rows - 1) * n_vocab_t..n_rows * n_vocab_t];
    g.st.logits.clear();
    g.st.logits.extend_from_slice(last);
    g.phase[5] = ms_since(tp);
    true
}
