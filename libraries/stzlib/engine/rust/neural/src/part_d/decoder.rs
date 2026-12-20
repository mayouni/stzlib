//! The decoder: the KV cache, the decoder's contract, the graph of one forward pass and the pass itself
//! (neural_gen.zig lines 452-1003, and the read prompt's two helpers, lines 2348-2367).
//!
//! THE DECODER covers the llama family (llama: SmolLM2, TinyLlama; qwen2: Qwen2.5; qwen3; smollm; granite):
//! RMSNorm + RoPE + grouped-query causal attention + SwiGLU FFN + a (tied) lm_head, over a KV cache. Gemma 4 and LFM3
//! have their own graphs, part E's (hooks.rs).
//!
//! THE KV CACHE (IM8b). Each layer owns two persistent tensors in the layout the attention reads: K as [hd, cap, n_kv]
//! and V TRANSPOSED as [cap, hd, n_kv], `cap` the capacity in tokens, doubled when a prompt outgrows it (the valid part
//! copied across). The graph writes the new K and V into them through views and attends over views of them, so nothing
//! is copied but the new tokens. The cache is zeroed when allocated: the padded attention reads keys no token wrote
//! yet, masked, and 0 times what was there must be 0.
//!
//! THE ATTENTION'S WIDTH IS PADDED to a multiple of 64 keys, the extra keys masked, so a token's numbers do not depend
//! on how many tokens were read with it (RADAR-NVIDIA-SPECDEC-01).
//!
//! THE POOL IS MEASURED, NOT ESTIMATED: the graph is built twice, first in a context that allocates nothing, which is
//! enough to know every tensor's size, then in a pool of exactly that size.
//!
//! THE DECODER'S CONTRACT (SECURITY-MODELDATA-01b): before the first graph of a model, every tensor the graph reads is
//! checked against the sizes its metadata states, and every id fed to the graph must be a row of the token table.
//!
//! Differences from the Zig, by rule: the cache and the second pass's pool are allocated fallibly (part A1's Pool), so
//! memory the Zig's ggml_init would stop the host for fails the pass (error 3); the first pass's 64 MB buffer is
//! allocated once and kept for the process (the Zig allocates it per pass); the phases are timed on the monotonic
//! clock (the Zig reads the wall clock).

use super::hooks;
use super::meta;
use super::state::{Gen, GenState};
use crate::ggml_mem::Pool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;

/// The attention's width is a multiple of this many keys.
pub const KV_PAD: usize = 64;
/// The node capacity of a decode graph.
pub const DECODE_GRAPH_NODES: usize = 8192;
/// The shape pass's context: headers only, in this much memory.
const META_BYTES: usize = 64 * 1024 * 1024;

/// padKv.
pub fn pad_kv(n: usize) -> usize {
    n.div_ceil(KV_PAD) * KV_PAD
}

fn i64_of(n: usize) -> i64 {
    i64::try_from(n).expect("a size fits an i64 (the Zig's @intCast)")
}

fn usize_of(n: i64) -> usize {
    usize::try_from(n).expect("a tensor's size is not negative (the Zig's @intCast)")
}

fn c_int_of(n: usize) -> i32 {
    i32::try_from(n).expect("a size fits a c_int (the Zig's @intCast)")
}

/// A ggml constructor's answer, which ggml never leaves null but on a misuse.
fn nn<T>(p: *mut T, what: &str) -> *mut T {
    assert!(!p.is_null(), "ggml answered no tensor for {what}");
    p
}

fn ptr<T>(addr: usize) -> *mut T {
    std::ptr::with_exposed_provenance_mut(addr)
}

/// The ms since `t`.
fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

// ---- the cache -----------------------------------------------------------------------------------------------------------

/// resetKv: no cache (and no LFM3 conv cache: resetConv, whose fields part E fills).
pub fn reset_kv(st: &mut GenState) {
    st.kvctx = None;
    st.kt.clear();
    st.vt.clear();
    st.cap = 0;
    st.kv_shape = [0, 0];
    st.n_past = 0;
    st.kv_ids.clear();
    st.kv_gpu = false;
    st.kv_caller = caller();
    st.cvctx = None;
    st.cv.clear();
    st.cv_cap = 0;
    st.cv_shape = [0, 0];
}

// ---- whose rows the cache holds (RADAR-INFERENCECHANNEL-01 (b), (c); neural_gen.zig at stzlib 542e81acc) -----------------
//
// THE CACHE IS ONE CALLER'S, AND KEEPS ONLY WHAT A FULL READ WOULD COMPUTE THE SAME WAY. Two callers of one process
// shared the prefix cache, so the second could time what the first had read, token by token. The rows now carry the
// caller who wrote them (GenState::kv_caller), and another caller keeps none. And rows the GPU hook computed, kept under
// a continuation the CPU computes, gave logits neither backend gives: a prefix is kept only when no row of it was
// computed by the hook (GenState::kv_gpu) and the hook cannot reach this read (hook_reaches).
//
// The caller now and the hook's count at the start of the forward now running are the process's, not a model's: they
// are statics here, outside the GenState the drafter and the model slots exchange.

/// the caller now (set_caller); 0 until one is named
static CALLER: AtomicU64 = AtomicU64::new(0);
/// the hook's count when the forward now running began: what it adds is this forward's
static FWD_TOUCHED: AtomicU64 = AtomicU64::new(0);

pub fn caller() -> u64 {
    CALLER.load(Ordering::Acquire)
}

/// neural_gen_set_caller: names the caller of the reads that follow. An empty name is the process's own caller (0).
/// The Zig keys a name with Wyhash; no value of the key leaves the engine, so FNV-1a (64 bits) serves here. A name
/// whose hash is 0 takes 1, so a named caller is never the process's own.
pub fn set_caller(key: &[u8]) {
    let mut h: u64 = 0;
    if !key.is_empty() {
        h = 0xcbf2_9ce4_8422_2325;
        for &b in key {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        if h == 0 {
            h = 1;
        }
    }
    CALLER.store(h, Ordering::Release);
}

/// The first line of every forward (forwardDecodeX): the hook's count now.
pub fn forward_begins() {
    FWD_TOUCHED.store(crate::part_i::router::touched_total(), Ordering::Release);
}

/// hookReaches: whether the GPU hook could claim a product of a full read of a prompt of `n_prompt` tokens. Counted
/// exactly, since the library names the runtime at every load and the hook is then armed in every program: a weight
/// of a type the hook never takes does not count; the embedding tables are read by row, not multiplied; the output
/// weight ("output.weight", or the token table when the two are tied) multiplies only the rows of logits a forward
/// computes; every other weight multiplies at most one chunk of the prompt's rows.
pub fn hook_reaches(n_prompt: usize, rows_out: usize) -> bool {
    use crate::part_i::router;
    let m = meta::model_ctx();
    if m.is_null() {
        return false;
    }
    let rows = f64_of(n_prompt.min(super::session::PREFILL_CHUNK));
    let rows_out = f64_of(rows_out.max(1));
    let (mut widest, mut out_kn, mut embd_kn, mut has_output) = (0.0f64, 0.0f64, 0.0f64, false);
    // SAFETY: the model's live context; its tensors are walked with ggml's own iterator and only read. A tensor's
    // name is a zero-terminated text inside its fixed array.
    unsafe {
        let mut t = g::ggml_get_first_tensor(m);
        while !t.is_null() {
            if router::type_claimable((*t).type_) {
                let name = std::ffi::CStr::from_ptr((*t).name.as_ptr()).to_bytes();
                #[allow(clippy::cast_precision_loss)]
                let kn = ((*t).ne[0] as f64) * ((*t).ne[1] as f64);
                if name == b"output.weight" {
                    has_output = true;
                    out_kn = kn;
                } else if name == b"token_embd.weight" {
                    embd_kn = kn;
                } else if !name.windows(10).any(|w| w == b"token_embd") && kn > widest {
                    widest = kn;
                }
            }
            t = g::ggml_get_next_tensor(m, t);
        }
    }
    let out = if has_output { out_kn } else { embd_kn };
    router::could_claim(rows * widest) || router::could_claim(rows_out * out)
}

#[allow(clippy::cast_precision_loss)]
fn f64_of(n: usize) -> f64 {
    n as f64
}

/// ensureKv: the cache holds `need` tokens of n_layer layers x n_kv heads x hd -- allocated, or grown by doubling with
/// the valid part copied across. A different model shape starts a new cache. False when the memory cannot be had.
pub fn ensure_kv(st: &mut GenState, n_layer: usize, n_kv: usize, hd: usize, need: usize) -> bool {
    if st.kt.len() == n_layer && st.kv_shape == [n_kv, hd] && st.cap >= need {
        return true;
    }
    if !st.kt.is_empty() && (st.kt.len() != n_layer || st.kv_shape != [n_kv, hd]) {
        reset_kv(st);
    }
    let mut cap: usize = if st.cap == 0 { 256 } else { st.cap };
    while cap < need {
        cap *= 2;
    }
    let per = hd * cap * n_kv * 4;
    // SAFETY: ggml_tensor_overhead reads two constants.
    let overhead = unsafe { g::ggml_tensor_overhead() };
    let bytes = 2 * n_layer * (per + overhead + 128) + 65536;
    // zeroed (Pool): the padded attention reads keys no token wrote yet, masked, and 0 * (whatever was there) is 0
    let Some(pool) = Pool::new(bytes) else {
        return false;
    };
    let mut nk: Vec<usize> = Vec::with_capacity(n_layer);
    let mut nv: Vec<usize> = Vec::with_capacity(n_layer);
    for _ in 0..n_layer {
        // SAFETY: tensors made in the pool's own context, sized above to hold them all.
        let (kt, vt) = unsafe {
            (
                g::ggml_new_tensor_3d(pool.ctx(), g::GGML_TYPE_F32, i64_of(hd), i64_of(cap), i64_of(n_kv)),
                g::ggml_new_tensor_3d(pool.ctx(), g::GGML_TYPE_F32, i64_of(cap), i64_of(hd), i64_of(n_kv)),
            )
        };
        if kt.is_null() || vt.is_null() {
            return false;
        }
        nk.push(kt.expose_provenance());
        nv.push(vt.expose_provenance());
    }
    if st.kvctx.is_some() && st.n_past > 0 && st.kt.len() == n_layer {
        let np = st.n_past;
        let old_cap = st.cap;
        for l in 0..n_layer {
            // SAFETY: four f32 tensors of n_kv heads: the old K [hd, old_cap, n_kv] and V [old_cap, hd, n_kv], the new
            // ones with cap >= old_cap; every range copied is inside both (np <= old_cap, the cache's valid part).
            unsafe {
                let ok_ = (*ptr::<g::GgmlTensor>(st.kt[l])).data.cast::<f32>();
                let nk_ = (*ptr::<g::GgmlTensor>(nk[l])).data.cast::<f32>();
                let ov = (*ptr::<g::GgmlTensor>(st.vt[l])).data.cast::<f32>();
                let nv_ = (*ptr::<g::GgmlTensor>(nv[l])).data.cast::<f32>();
                for gi in 0..n_kv {
                    std::ptr::copy_nonoverlapping(ok_.add(hd * old_cap * gi), nk_.add(hd * cap * gi), hd * np);
                    for d in 0..hd {
                        std::ptr::copy_nonoverlapping(ov.add(old_cap * (d + hd * gi)), nv_.add(cap * (d + hd * gi)), np);
                    }
                }
            }
        }
    }
    st.kt = nk;
    st.vt = nv;
    st.kvctx = Some(pool);
    st.cap = cap;
    st.kv_shape = [n_kv, hd];
    true
}

/// kvIdsSet: the record of the ids the cache holds, after n_past of them, `ids` read (rows: a picture's rows, -1).
/// A gap clears it: the record cannot say what the cache holds any more.
pub fn kv_ids_set(st: &mut GenState, n_past: usize, ids: &[i32], rows: bool) {
    // the rows this forward wrote: whose, and whether the GPU hook computed any of them (its count moved since the
    // forward began: products it computed for other work between forwards are not counted)
    if crate::part_i::router::touched_total() != FWD_TOUCHED.load(Ordering::Acquire) {
        st.kv_gpu = true;
    }
    st.kv_caller = caller();
    if st.kv_ids.len() > n_past {
        st.kv_ids.truncate(n_past);
    }
    if st.kv_ids.len() != n_past {
        st.kv_ids.clear();
        return;
    }
    st.kv_ids.extend(ids.iter().map(|&t| if rows { -1 } else { t }));
}

/// prefixKeep: how much of `prompt` the cache already holds, leaving at least its last token to read: nothing of another
/// caller's rows, of rows the GPU hook computed, or while the hook could compute this read (RADAR-INFERENCECHANNEL-01).
pub fn prefix_keep(g: &Gen, prompt: &[i32]) -> usize {
    let st = &g.st;
    if !g.prefix_reuse || prompt.len() < 2 || st.kv_ids.len() < st.n_past {
        return 0;
    }
    if st.kv_caller != caller() || st.kv_gpu || hook_reaches(prompt.len(), g.rows_out) {
        return 0;
    }
    let held = &st.kv_ids[..st.n_past];
    let mut n = 0;
    while n < held.len() && n < prompt.len() - 1 && held[n] >= 0 && held[n] == prompt[n] {
        n += 1;
    }
    n
}

// ---- the model's shape and contract --------------------------------------------------------------------------------------

/// The model's shape, read once per forward and handed to the graph builder.
#[derive(Clone, Copy)]
pub struct Dims {
    pub n_embd: usize,
    pub n_head: usize,
    pub n_kv: usize,
    pub n_layer: usize,
    pub hd: usize,
    pub grp: usize,
    pub eps: f32,
    pub rope_base: f32,
    pub n_ctx_train: i32,
    pub rope_type: i32,
    pub n_past: usize,
    // granite's four scalars, no-ops for every other architecture (1, 0 = use 1/sqrt(hd), 1, 1)
    pub emb_scale: f32,
    pub att_scale: f32,
    pub res_scale: f32,
    pub logit_scale: f32,
}

/// The shape of the model in place, or None when its sizes are missing (forwardDecodeX's reading).
fn dims_now(n_past: usize) -> Option<Dims> {
    meta::with(|f| {
        let n_embd = meta::arch_usize(f, ".embedding_length", 0);
        let n_head = meta::arch_usize(f, ".attention.head_count", 0);
        let n_kv = meta::arch_usize(f, ".attention.head_count_kv", i64_of(n_head));
        let n_layer = meta::arch_usize(f, ".block_count", 0);
        if n_embd == 0 || n_head == 0 || n_layer == 0 || n_kv == 0 {
            return None;
        }
        let arch = meta::arch(f);
        Some(Dims {
            n_embd,
            n_head,
            n_kv,
            n_layer,
            // Qwen3 decouples the head width from hidden/heads (`.attention.key_length`); without it, n_embd / n_head
            hd: meta::arch_usize(f, ".attention.key_length", i64_of(n_embd / n_head)),
            grp: n_head / n_kv,
            eps: meta::arch_f32(f, ".attention.layer_norm_rms_epsilon", 1e-5),
            rope_base: meta::arch_f32(f, ".rope.freq_base", 10000.0),
            n_ctx_train: i32::try_from(meta::arch_int(f, ".context_length", 2048)).expect("kvArchInt answers an i32"),
            // llama-family GGUFs are converted with PERMUTED Q/K weights, so NORMAL (interleaved) rope applies;
            // qwen2/qwen3 use the NeoX layout
            rope_type: if arch == b"qwen2" || arch == b"qwen3" { g::GGML_ROPE_TYPE_NEOX } else { g::GGML_ROPE_TYPE_NORMAL },
            n_past,
            emb_scale: meta::arch_f32(f, ".embedding_scale", 1.0),
            att_scale: meta::arch_f32(f, ".attention.scale", 0.0),
            res_scale: meta::arch_f32(f, ".residual_scale", 1.0),
            logit_scale: meta::arch_f32(f, ".logit_scale", 1.0),
        })
    })
    .flatten()
}

/// A tensor's four sizes, or None for a null one.
fn ne(t: *mut g::GgmlTensor) -> Option<[i64; 4]> {
    if t.is_null() {
        return None;
    }
    // SAFETY: a live tensor of the model's context.
    Some(unsafe { (*t).ne })
}

/// dMat: a 2-D tensor of exactly [ne0, ne1].
fn d_mat(m: *mut g::GgmlContext, name: &str, ne0: i64, ne1: i64) -> bool {
    ne(meta::tensor_in(m, name)).is_some_and(|n| n == [ne0, ne1, 1, 1])
}

/// dVec: a vector of n f32s; `optional`: an absent one is fine (the graph reads it only when present).
fn d_vec(m: *mut g::GgmlContext, name: &str, n: i64, optional: bool) -> bool {
    let t = meta::tensor_in(m, name);
    if t.is_null() {
        return optional;
    }
    // SAFETY: a live tensor of the model's context.
    let (ty, sizes) = unsafe { ((*t).type_, (*t).ne) };
    ty == g::GGML_TYPE_F32 && sizes == [n, 1, 1, 1]
}

/// decoderContract: every tensor the graph reads has the sizes the metadata states. Sets st.dc_rows (the token table's
/// rows) as soon as the table is read, as the Zig does.
fn decoder_contract(st: &mut GenState, m: *mut g::GgmlContext, d: &Dims) -> bool {
    if d.n_kv > d.n_head || d.n_head % d.n_kv != 0 || d.hd == 0 || d.n_layer > 4096 {
        return false;
    }
    let e = i64_of(d.n_embd);
    let q = i64_of(d.n_head * d.hd);
    let kv = i64_of(d.n_kv * d.hd);
    let hd = i64_of(d.hd);
    let Some(te) = ne(meta::tensor_in(m, "token_embd.weight")) else {
        return false;
    };
    if te[0] != e || te[1] < 1 || te[2] != 1 || te[3] != 1 {
        return false;
    }
    st.dc_rows = te[1];
    if let Some(o) = ne(meta::tensor_in(m, "output.weight"))
        && (o[0] != e || o[1] < 1 || o[2] != 1 || o[3] != 1)
    {
        return false;
    }
    if !d_vec(m, "output_norm.weight", e, false) {
        return false;
    }
    let Some(g0) = ne(meta::tensor_in(m, "blk.0.ffn_gate.weight")) else {
        return false;
    };
    let ff = g0[1];
    for l in 0..d.n_layer {
        let b = |s: &str| format!("blk.{l}.{s}");
        if !d_vec(m, &b("attn_norm.weight"), e, false) {
            return false;
        }
        if !d_mat(m, &b("attn_q.weight"), e, q) || !d_vec(m, &b("attn_q.bias"), q, true) {
            return false;
        }
        if !d_mat(m, &b("attn_k.weight"), e, kv) || !d_vec(m, &b("attn_k.bias"), kv, true) {
            return false;
        }
        if !d_mat(m, &b("attn_v.weight"), e, kv) || !d_vec(m, &b("attn_v.bias"), kv, true) {
            return false;
        }
        if !d_vec(m, &b("attn_q_norm.weight"), hd, true) || !d_vec(m, &b("attn_k_norm.weight"), hd, true) {
            return false;
        }
        if !d_mat(m, &b("attn_output.weight"), q, e) || !d_vec(m, &b("attn_output.bias"), e, true) {
            return false;
        }
        if !d_vec(m, &b("ffn_norm.weight"), e, false) {
            return false;
        }
        if !d_mat(m, &b("ffn_gate.weight"), e, ff) || !d_mat(m, &b("ffn_up.weight"), e, ff) {
            return false;
        }
        if !d_mat(m, &b("ffn_down.weight"), ff, e) {
            return false;
        }
    }
    true
}

/// decoderOk: the contract's verdict, kept for the model in place.
fn decoder_ok(st: &mut GenState, m: *mut g::GgmlContext, d: &Dims) -> bool {
    let generation = meta::generation();
    if st.dc_gen != generation {
        st.dc_ok = decoder_contract(st, m, d);
        st.dc_gen = generation;
    }
    st.dc_ok
}

// ---- the graph -----------------------------------------------------------------------------------------------------------

/// graphPoolBytes: what a graph needs from its context, EXACTLY -- every tensor's header, the data of each tensor that
/// owns data (a view borrows its source's), and the graph object -- read off a graph built with no_alloc.
pub fn graph_pool_bytes(ctx: *mut g::GgmlContext) -> usize {
    let align_mask: usize = g::GGML_MEM_ALIGN - 1;
    // SAFETY: a live context; its tensors are walked with ggml's own iterator and only read.
    unsafe {
        let overhead = g::ggml_tensor_overhead();
        let mut total = g::ggml_graph_overhead_custom(DECODE_GRAPH_NODES, false);
        let mut t = g::ggml_get_first_tensor(ctx);
        while !t.is_null() {
            total += overhead;
            if (*t).view_src.is_null() {
                total += (g::ggml_nbytes(t) + align_mask) & !align_mask;
            }
            t = g::ggml_get_next_tensor(ctx, t);
        }
        total
    }
}

/// A tensor of the model by name that the contract guarantees (getT).
fn get_t(m: *mut g::GgmlContext, name: &str) -> *mut g::GgmlTensor {
    let t = meta::tensor_in(m, name);
    assert!(!t.is_null(), "the model has no tensor {name}");
    t
}

/// buildDecodeGraph: everything one decoder forward puts in its graph. With fill false the graph is built for its
/// SHAPE only (tensors carry no data). The cache writes are listed in `kouts`, in layer order, K then V.
#[allow(clippy::too_many_arguments)]
fn build_decode_graph(
    ctx: *mut g::GgmlContext,
    m: *mut g::GgmlContext,
    st: &GenState,
    ids: &[i32],
    embd: Option<&[f32]>,
    d: &Dims,
    rows_out: usize,
    fill: bool,
    kouts: &mut Vec<*mut g::GgmlTensor>,
) -> Option<(*mut g::GgmlCgraph, *mut g::GgmlTensor)> {
    let n_new = ids.len();
    let n_past = d.n_past;
    let kv_len = pad_kv(n_past + n_new); // the attention's width; keys past n_past+n_new are masked
    let (n_embd, n_head, n_kv, n_layer, hd, grp) = (d.n_embd, d.n_head, d.n_kv, d.n_layer, d.hd, d.grp);
    let f32_t = g::GGML_TYPE_F32;
    // SAFETY: every call below is ggml's API on `ctx` (made by the caller, holding this graph), the model's weights `m`
    // and the cache's tensors (st.kt, st.vt, sized by ensure_kv for kv_len keys); data is written only when `fill`,
    // into tensors of ctx that then own their data, each within its own size.
    unsafe {
        let tokens = nn(g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, i64_of(n_new)), "tokens");
        let positions = nn(g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, i64_of(n_new)), "positions");
        if fill {
            let td = std::slice::from_raw_parts_mut((*tokens).data.cast::<i32>(), n_new);
            let pd = std::slice::from_raw_parts_mut((*positions).data.cast::<i32>(), n_new);
            for i in 0..n_new {
                td[i] = ids[i];
                pd[i] = c_int_of(n_past + i);
            }
        }

        // the causal mask [kv_len, n_new*grp]: query x (token t = x % n_new, position n_past+t) attends keys 0..=n_past+t
        let mask = nn(g::ggml_new_tensor_2d(ctx, f32_t, i64_of(kv_len), i64_of(n_new * grp)), "mask");
        if fill {
            let mkd = std::slice::from_raw_parts_mut((*mask).data.cast::<f32>(), kv_len * n_new * grp);
            for x in 0..n_new * grp {
                let t = x % n_new;
                for k in 0..kv_len {
                    mkd[x * kv_len + k] = if k <= n_past + t { 0.0 } else { -1.0e9 };
                }
            }
        }

        // the input rows: each token's embedding, or the rows the caller gives (a picture's) in their place
        let mut cur = match embd {
            Some(e) => {
                let t = nn(g::ggml_new_tensor_2d(ctx, f32_t, i64_of(n_embd), i64_of(n_new)), "rows");
                if fill {
                    std::ptr::copy_nonoverlapping(e.as_ptr(), (*t).data.cast::<f32>(), n_embd * n_new);
                }
                t
            }
            None => nn(g::ggml_get_rows(ctx, get_t(m, "token_embd.weight"), tokens), "get_rows"),
        };
        if d.emb_scale != 1.0 {
            cur = nn(g::ggml_scale(ctx, cur, d.emb_scale), "scale");
        }

        // granite states its attention scale; everything else uses 1/sqrt(head_dim)
        // (hd as f32: @floatFromInt)
        #[allow(clippy::cast_precision_loss)]
        let scale: f32 = if d.att_scale > 0.0 { d.att_scale } else { 1.0 / (hd as f32).sqrt() };

        for l in 0..n_layer {
            let b = |s: &str| format!("blk.{l}.{s}");
            let opt = |s: &str| meta::tensor_in(m, &b(s));
            let inp_l = cur;
            let mut h = nn(g::ggml_rms_norm(ctx, cur, d.eps), "rms_norm");
            h = nn(g::ggml_mul(ctx, h, get_t(m, &b("attn_norm.weight"))), "mul");

            let mut q = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_q.weight")), h), "q");
            let bq = opt("attn_q.bias");
            if !bq.is_null() {
                q = nn(g::ggml_add(ctx, q, bq), "q bias");
            }
            let mut k = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_k.weight")), h), "k");
            let bk = opt("attn_k.bias");
            if !bk.is_null() {
                k = nn(g::ggml_add(ctx, k, bk), "k bias");
            }
            let mut v = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_v.weight")), h), "v");
            let bv = opt("attn_v.bias");
            if !bv.is_null() {
                v = nn(g::ggml_add(ctx, v, bv), "v bias");
            }

            // RoPE on Q and K, shaped [hd, heads, n_new]; qwen3 first normalises each head's Q and K with a learned
            // [hd] weight (the tensors exist only in such models)
            let mut q3 = nn(g::ggml_reshape_3d(ctx, q, i64_of(hd), i64_of(n_head), i64_of(n_new)), "q3");
            let qn = opt("attn_q_norm.weight");
            if !qn.is_null() {
                q3 = nn(g::ggml_mul(ctx, nn(g::ggml_rms_norm(ctx, q3, d.eps), "q norm"), qn), "q norm mul");
            }
            q3 = nn(
                g::ggml_rope_ext(
                    ctx,
                    q3,
                    positions,
                    std::ptr::null_mut(),
                    c_int_of(hd),
                    d.rope_type,
                    d.n_ctx_train,
                    d.rope_base,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                ),
                "rope q",
            );
            let mut k3 = nn(g::ggml_reshape_3d(ctx, k, i64_of(hd), i64_of(n_kv), i64_of(n_new)), "k3");
            let kn = opt("attn_k_norm.weight");
            if !kn.is_null() {
                k3 = nn(g::ggml_mul(ctx, nn(g::ggml_rms_norm(ctx, k3, d.eps), "k norm"), kn), "k norm mul");
            }
            k3 = nn(
                g::ggml_rope_ext(
                    ctx,
                    k3,
                    positions,
                    std::ptr::null_mut(),
                    c_int_of(hd),
                    d.rope_type,
                    d.n_ctx_train,
                    d.rope_base,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                ),
                "rope k",
            );

            // Kcur/Vcur [hd, n_new, heads_kv], written into the persistent cache in place, K as is and V transposed
            let kcur = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, k3, 0, 2, 1, 3), "permute")), "kcur");
            let v3 = nn(g::ggml_reshape_3d(ctx, v, i64_of(hd), i64_of(n_kv), i64_of(n_new)), "v3");
            let vcur = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, v3, 0, 2, 1, 3), "permute")), "vcur");
            let kt = ptr::<g::GgmlTensor>(st.kt[l]);
            let vt = ptr::<g::GgmlTensor>(st.vt[l]);
            let (knb1, knb2) = ((*kt).nb[1], (*kt).nb[2]);
            let (vnb0, vnb1, vnb2) = ((*vt).nb[0], (*vt).nb[1], (*vt).nb[2]);
            let kview = nn(
                g::ggml_view_3d(ctx, kt, i64_of(hd), i64_of(n_new), i64_of(n_kv), knb1, knb2, n_past * knb1),
                "kview",
            );
            let vview = nn(
                g::ggml_view_3d(ctx, vt, i64_of(n_new), i64_of(hd), i64_of(n_kv), vnb1, vnb2, n_past * vnb0),
                "vview",
            );
            // the writes are listed in LAYER ORDER, K then V: the graph is built by expanding them first, so every
            // layer's attention, which reads the cache through the views below, comes after its own writes
            kouts.push(nn(g::ggml_cpy(ctx, kcur, kview), "cpy k"));
            kouts.push(nn(g::ggml_cpy(ctx, nn(g::ggml_permute(ctx, vcur, 1, 0, 2, 3), "permute"), vview), "cpy v"));
            let k_all = nn(g::ggml_view_3d(ctx, kt, i64_of(hd), i64_of(kv_len), i64_of(n_kv), knb1, knb2, 0), "k_all");
            let v_t = nn(g::ggml_view_3d(ctx, vt, i64_of(kv_len), i64_of(hd), i64_of(n_kv), vnb1, vnb2, 0), "vt");

            // attention: group-query through the reshape trick (consecutive q-heads share a kv head)
            let qp = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, q3, 0, 2, 1, 3), "permute")), "qp"); // [hd, n_new, n_head]
            let qv = nn(g::ggml_reshape_3d(ctx, qp, i64_of(hd), i64_of(n_new * grp), i64_of(n_kv)), "qv");
            let mut kq = nn(g::ggml_mul_mat(ctx, k_all, qv), "kq"); // [kv_len, n_new*grp, n_kv]
            kq = nn(g::ggml_soft_max_ext(ctx, kq, mask, scale, 0.0), "softmax");
            let mut kqv = nn(g::ggml_mul_mat(ctx, v_t, kq), "kqv"); // [hd, n_new*grp, n_kv]
            kqv = nn(g::ggml_reshape_3d(ctx, kqv, i64_of(hd), i64_of(n_new), i64_of(n_head)), "kqv3");
            kqv = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, kqv, 0, 2, 1, 3), "permute")), "kqv cont");
            kqv = nn(g::ggml_reshape_2d(ctx, kqv, i64_of(hd * n_head), i64_of(n_new)), "kqv2");

            let mut attn = nn(g::ggml_mul_mat(ctx, get_t(m, &b("attn_output.weight")), kqv), "attn");
            let bo = opt("attn_output.bias");
            if !bo.is_null() {
                attn = nn(g::ggml_add(ctx, attn, bo), "attn bias");
            }
            if d.res_scale != 1.0 {
                attn = nn(g::ggml_scale(ctx, attn, d.res_scale), "res scale");
            }
            cur = nn(g::ggml_add(ctx, attn, inp_l), "residual");

            // SwiGLU FFN
            let mut h2 = nn(g::ggml_rms_norm(ctx, cur, d.eps), "ffn norm");
            h2 = nn(g::ggml_mul(ctx, h2, get_t(m, &b("ffn_norm.weight"))), "ffn norm mul");
            let gate = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_gate.weight")), h2), "gate");
            let up = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_up.weight")), h2), "up");
            let mut ff = nn(g::ggml_mul(ctx, nn(g::ggml_silu(ctx, gate), "silu"), up), "swiglu");
            ff = nn(g::ggml_mul_mat(ctx, get_t(m, &b("ffn_down.weight")), ff), "down");
            if d.res_scale != 1.0 {
                ff = nn(g::ggml_scale(ctx, ff, d.res_scale), "res scale");
            }
            cur = nn(g::ggml_add(ctx, cur, ff), "residual");
        }

        let mut x_f = nn(g::ggml_rms_norm(ctx, cur, d.eps), "output norm");
        x_f = nn(g::ggml_mul(ctx, x_f, get_t(m, "output_norm.weight")), "output norm mul");
        // lm_head on the LAST token only (untied output.weight, else tied embeddings) -- or on the last rows_out
        // tokens, when speculative decoding's verification needs the target's choice after each of them
        let n_out = rows_out.min(n_new).max(1);
        let xnb1 = (*x_f).nb[1];
        let last = nn(g::ggml_view_2d(ctx, x_f, i64_of(n_embd), i64_of(n_out), xnb1, (n_new - n_out) * xnb1), "last");
        let lastc = nn(g::ggml_cont(ctx, last), "last cont");
        let out_w = meta::tensor_in(m, "output.weight");
        let lm_w = if out_w.is_null() { get_t(m, "token_embd.weight") } else { out_w };
        let mut logits = nn(g::ggml_mul_mat(ctx, lm_w, lastc), "logits");
        // granite divides the logits by a stated factor
        if d.logit_scale != 1.0 && d.logit_scale > 0.0 {
            logits = nn(g::ggml_scale(ctx, logits, 1.0 / d.logit_scale), "logit scale");
        }

        let graph = g::ggml_new_graph_custom(ctx, DECODE_GRAPH_NODES, false);
        if graph.is_null() {
            return None;
        }
        // the cache writes FIRST, in layer order, then the logits: every read of the cache is ordered after its write
        for &t in kouts.iter() {
            g::ggml_build_forward_expand(graph, t);
        }
        g::ggml_build_forward_expand(graph, logits);
        Some((graph, logits))
    }
}

/// The shape pass's buffer: allocated once, fallibly, and kept (u128: 16-byte aligned, GGML_MEM_ALIGN).
static META_BUF: Mutex<Vec<u128>> = Mutex::new(Vec::new());

// ---- the forward pass ----------------------------------------------------------------------------------------------------

/// forwardDecode: one decoder forward over `ids` with the current cache.
pub fn forward_decode(g: &mut Gen, ids: &[i32]) -> bool {
    forward_decode_x(g, ids, None)
}

/// forwardDecodeX: one forward over `ids`, or over the rows `embd` gives in their place (n_embd floats per id: a
/// picture's, part H). Leaves the last token's logits in st.logits, appends K and V to the cache, and records the ids.
pub fn forward_decode_x(g: &mut Gen, ids: &[i32], embd: Option<&[f32]>) -> bool {
    forward_begins(); // RADAR-INFERENCECHANNEL-01 (c): see kv_ids_set
    if hooks::is_gemma4() {
        // GEMMA4-01: its own graph, text rows only
        return embd.is_none() && hooks::forward_gemma4(g, ids);
    }
    if hooks::is_lfm3() {
        // LFM3: its own graph, text rows only
        return embd.is_none() && hooks::forward_lfm3(g, ids);
    }
    let m = meta::model_ctx();
    if m.is_null() {
        return false;
    }
    let n_new = ids.len();
    if n_new == 0 {
        return false;
    }
    let Some(dims) = dims_now(g.st.n_past) else {
        return false;
    };

    // the model keeps the decoder's contract, and what is fed in fits it (SECURITY-MODELDATA-01b)
    if !decoder_ok(&mut g.st, m, &dims) {
        return false;
    }
    if let Some(e) = embd {
        if e.len() < dims.n_embd * n_new {
            return false;
        }
    } else if ids.iter().any(|&t| t < 0 || i64::from(t) >= g.st.dc_rows) {
        return false;
    }

    // the persistent cache, sized for this forward (a new model shape starts a new cache, which zeroes n_past)
    let need = pad_kv(g.st.n_past + n_new);
    if !ensure_kv(&mut g.st, dims.n_layer, dims.n_kv, dims.hd, need) {
        return false;
    }
    let n_past = g.st.n_past;
    let mut d = dims;
    d.n_past = n_past;
    let mut kouts: Vec<*mut g::GgmlTensor> = Vec::new();

    // pass 1: the graph's shape, in a context that holds headers and no data
    let mut tp = Instant::now();
    let pool_bytes;
    {
        let mut buf = META_BUF.lock().unwrap_or_else(PoisonError::into_inner);
        if buf.is_empty() {
            let n = META_BYTES / 16;
            if buf.try_reserve_exact(n).is_err() {
                return false;
            }
            buf.resize(n, 0);
        }
        let params = g::GgmlInitParams { mem_size: META_BYTES, mem_buffer: buf.as_mut_ptr().cast(), no_alloc: true };
        // SAFETY: a buffer of META_BYTES bytes, 16-aligned, held (locked) until the context is freed below.
        let meta_ctx = unsafe { g::ggml_init(params) };
        if meta_ctx.is_null() {
            return false;
        }
        let built = build_decode_graph(meta_ctx, m, &g.st, ids, embd, &d, g.rows_out, false, &mut kouts);
        pool_bytes = graph_pool_bytes(meta_ctx);
        // SAFETY: the context made above, freed once; its buffer is ours.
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
    g.phase[1] = ms_since(tp);
    tp = Instant::now();
    let Some((graph, logits)) = build_decode_graph(pool.ctx(), m, &g.st, ids, embd, &d, g.rows_out, true, &mut kouts) else {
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
    tp = Instant::now();

    g.st.n_past = n_past + n_new;
    kv_ids_set(&mut g.st, n_past, ids, embd.is_some());
    g.phase[4] = ms_since(tp);
    tp = Instant::now();

    // the last token's logits (and, for a verification pass, the best token of every row)
    // SAFETY: the logits tensor of the computed graph: [n_vocab, n_rows] f32s, contiguous, in the pool still held.
    let (n_vocab_t, n_rows, all) = unsafe {
        let nv = usize_of((*logits).ne[0]);
        let nr = usize_of((*logits).ne[1]);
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
    drop(pool);
    true
}

/// prefillIds: ids read in chunks of PREFILL_CHUNK through the same path a chat turn takes.
pub fn prefill_ids(g: &mut Gen, ids: &[i32]) -> bool {
    let mut off = 0;
    while off < ids.len() {
        let end = (off + super::session::PREFILL_CHUNK).min(ids.len());
        if !forward_decode(g, &ids[off..end]) {
            return false;
        }
        off = end;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_pads_to_64() {
        assert_eq!(pad_kv(1), 64);
        assert_eq!(pad_kv(64), 64);
        assert_eq!(pad_kv(65), 128);
        assert_eq!(pad_kv(0), 0);
    }

    #[test]
    fn the_record_of_ids_keeps_a_prefix_and_clears_on_a_gap() {
        let mut st = GenState::new();
        kv_ids_set(&mut st, 0, &[5, 6, 7], false);
        assert_eq!(st.kv_ids, vec![5, 6, 7]);
        kv_ids_set(&mut st, 2, &[9], false);
        assert_eq!(st.kv_ids, vec![5, 6, 9]);
        kv_ids_set(&mut st, 3, &[1, 2], true);
        assert_eq!(st.kv_ids, vec![5, 6, 9, -1, -1]);
        kv_ids_set(&mut st, 9, &[1], false);
        assert!(st.kv_ids.is_empty());
    }
}
