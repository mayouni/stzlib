//! NEURAL-SPLIT-01 part I: the GPU routes -- the per-node router (neural_gpu.zig), the resident backbone and the
//! attention foundry (neural_backbone.zig), the vision tower (neural_vit.zig), and the matmul variant table their
//! names reach (gpu_ops.zig), with the bridge functions of ring_bridge_neural.zig that call them, at stzlib 9f08c4dec.
//!
//! The device layer is stz_gpucore (gpu.zig's port); this library links its own copy, as the Zig DLL compiles its own
//! gpu.zig, so its device, buffers, kernels and counters are this library's, and the first GPU path that comes up
//! opens the device under the GPU lease through the router's one start (`router::ensure_device_pub`), with the
//! wgpu-native library stzengineneuralgpuruntimepath named.
//!
//! The modules:
//! * `router` -- neural_gpu.zig: the knobs, the state, and the body of the hook ggml calls for every MUL_MAT node
//!   (gpu_hook.rs's `stz_neural_gpu_try_mul_mat`);
//! * `backbone` -- neural_backbone.zig: the knobs, the routed embedding (`embed_routed`, registered with part C's
//!   embedding seam by `register`, which rpp_init calls), the forward pass and the attention foundry;
//! * `vit` -- neural_vit.zig: the tower part H's vision-language model runs on the GPU (`vit::forward`, `vit::invalidate`);
//! * `kernels` -- the WGSL texts of the two, generated from the Zig sources;
//! * `ops` -- gpu_ops.zig: a copy of stz_gpu's port (see its head);
//! * `gpu_verify` -- the part of gpu_verify.zig the attention foundry calls (wake, verify, the result slots): the
//!   stats library's port of the same subset (engine/rust/stats/src/part_e/gpu_verify.rs), compiled here by path and
//!   never edited from here, as stz_stats's own umap foundry calls it.
//!
//! Every name refuses as the seam's input rule does; past it, the differences from the Zig are each module's note, and
//! here: the runtime path is kept whole (the Zig keeps 511 bytes), the tower's message whole (600 bytes), and a skip
//! mask or a counter index the Zig casts past its type (where it stops the host) is refused.

use crate::{ledger, part_c};
use stz_gpucore::num::cut_u32;

pub mod backbone;
#[allow(dead_code)]
#[path = "../../stats/src/part_e/gpu_verify.rs"]
pub mod gpu_verify;
pub mod kernels;
pub mod ops;
pub mod router;
pub mod vit;

/// Registers part I's route with part C's embedding seam (called once, by rpp_init).
pub fn register() {
    part_c::set_embed_route(backbone::embed_routed);
}

// ---------------------------------------------------------------- the vision tower

/// stzengineneuralvisiongpu(nOn): the tower on the GPU (1 or more) or on the CPU graph (0 to 1); a value under 0, or
/// NaN, changes nothing. The setting now.
pub fn vision_gpu(a: f64) -> i32 {
    if a >= 0.0 {
        vit::set_enabled(a >= 1.0);
    }
    i32::from(vit::enabled())
}

/// stzengineneuralvisiongpustats: [views the GPU tower made, the ms of the last one, the stage the last call reached
/// (10 = done), its first failed step, its three phases in ms]
pub fn vision_gpu_stats() -> Vec<f64> {
    vit::stats().to_vec()
}

/// stzengineneuralvisiongpumessage: the GPU layer's first error of the last tower call, "" when none
pub fn vision_gpu_message() -> Vec<u8> {
    vit::message()
}

/// stzengineneuralvisiongpuskip(nMask): PROFILING ONLY -- kernel families the pass leaves out (1 attention, 2
/// LayerNorm, 4 GELU, 8 add, 16 matmul); 0 puts everything back. Answers 0.
pub fn vision_gpu_skip(m: f64) -> Result<i32, String> {
    vit::set_skip(cut_u32(m.max(0.0), "the mask")?);
    Ok(0)
}

// ---------------------------------------------------------------- the backbone

/// stzengineneuralbackboneembed(cText): the pooled vector of the GPU backbone, [] when it did not run (a shut model,
/// fewer than 2 tokens, no device, a model shape it does not handle, any refusal). Tokenized by part C's tokenizer, as
/// the CPU route is.
pub fn backbone_embed(text: &[u8]) -> Result<Vec<f64>, String> {
    if !ledger::ran_slot("embed-backbone", text.len()) {
        return Ok(Vec::new());
    }
    let n_tok = part_c::neural_tokenize(text)?;
    let n_embd = usize::try_from(part_c::model_n_embd()).unwrap_or(0);
    if n_tok < 2 || n_embd == 0 {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = (0..n_tok).map(part_c::neural_token_at).collect();
    let Some(mut vec) = router::try_floats(n_embd) else { return Ok(Vec::new()) };
    if backbone::forward(&ids, &mut vec) == 1 {
        return Ok(vec.into_iter().map(f64::from).collect());
    }
    Ok(Vec::new())
}

pub fn backbone_supported() -> i32 {
    backbone::supported()
}

/// stzengineneuralbackbonesetmintokens(n): the routing line in tokens, taken when it is 2 or more. Answers 1.
pub fn backbone_set_min_tokens(n: f64) -> i32 {
    backbone::set_min_tokens(n);
    1
}

pub fn backbone_min_tokens() -> f64 {
    backbone::min_tokens()
}

/// stzengineneuralbackbonesetweightsf16(bOn): the weight matrices at f16 in VRAM when the device grants shader-f16.
/// Answers nothing, as the Zig bridge does.
pub fn backbone_set_weights_f16(on: i32) {
    backbone::set_weights_f16(on);
}

pub fn backbone_weights_f16() -> i32 {
    backbone::weights_f16()
}

pub fn backbone_f16_available() -> i32 {
    backbone::f16_available()
}

pub fn backbone_weight_bytes() -> f64 {
    backbone::weight_bytes()
}

pub fn backbone_dispatches() -> f64 {
    backbone::dispatches()
}

pub fn backbone_phase_ms(which: i32) -> f64 {
    backbone::phase_ms(which)
}

/// stzengineneuralbackbonesetmergeqkv(bOn): Q, K and V as one product (any number but 0) or three (0). Answers
/// nothing, as the Zig bridge does.
pub fn backbone_set_merge_qkv(on: i32) {
    backbone::set_merge_qkv(on);
}

pub fn backbone_merge_qkv() -> i32 {
    backbone::merge_qkv()
}

/// stzengineneuralbackboneroutecount(n): 0 the embeddings the backbone served, any other the CPU's.
pub fn backbone_route_count(which: i32) -> f64 {
    backbone::route_count(which)
}

/// Answers 1.
pub fn backbone_route_reset() -> i32 {
    backbone::route_reset();
    1
}

// ---------------------------------------------------------------- the attention foundry and the variant table

pub fn attention_foundry(nt: f64, ne: f64, nh: f64, reps: f64, mask: f64) -> Result<i32, String> {
    backbone::attention_foundry(nt, ne, nh, reps, mask)
}

pub fn attention_foundry_result(idx: i32) -> f64 {
    backbone::attention_foundry_result(idx)
}

pub fn attention_variant_name(v: f64) -> Result<Vec<u8>, String> {
    backbone::attention_variant_name(v)
}

pub fn attention_variant_used() -> i32 {
    backbone::attention_variant_used()
}

/// stzengineneuralvariantset(cOp, nM, nN, nD, nVariant): records a variant for the op's shape class in THIS library's
/// table (OK; BAD_ARG for a test variant or one past the op's list).
pub fn variant_set(op: &[u8], m: f64, n: f64, d: f64, v: f64) -> Result<i32, String> {
    ops::stz_gpu_variant_set(op, m, n, d, v)
}

pub fn variant_get(op: &[u8], m: f64, n: f64, d: f64) -> f64 {
    ops::stz_gpu_variant_get(op, m, n, d)
}

/// Answers 1.
pub fn variant_clear() -> i32 {
    ops::stz_gpu_variant_clear();
    1
}

// ---------------------------------------------------------------- the router

/// stzengineneuralgpuruntimepath(cPath): the wgpu-native library the device opens with ("" changes nothing). Answers 1.
pub fn gpu_runtime_path(path: &[u8]) -> i32 {
    router::set_runtime_path(path);
    1
}

/// stzengineneuralgpusetthreshold(nWork): the router's work line (m * k * n), taken when it is 1 or more. Answers 1.
pub fn gpu_set_threshold(work: f64) -> i32 {
    router::set_threshold(work);
    1
}

pub fn gpu_threshold() -> f64 {
    router::threshold()
}

/// 0 untried, 1 live, 2 failed or absent.
pub fn gpu_state() -> i32 {
    router::state()
}

/// stzengineneuralgpucounter(n): 0 nodes claimed, 1 scalar fallbacks, 2.. the GPU layer's counter n - 2.
pub fn gpu_counter(which: i32) -> Result<f64, String> {
    router::counter(which)
}

/// Answers 1.
pub fn gpu_counters_reset() -> i32 {
    router::counters_reset();
    1
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    static TURN: Mutex<()> = Mutex::new(());

    /// One test of part I at a time where they share a module's state (the knobs, the variant table, the tower).
    pub(crate) fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn the_variant_table_answers_through_the_names() {
        let _t = turn();
        assert_eq!(super::variant_clear(), 1);
        assert_eq!(super::variant_get(b"matmul", 1024.0, 768.0, 768.0), 0.0);
        assert_eq!(super::variant_set(b"matmul", 1024.0, 768.0, 768.0, 6.0), Ok(0));
        assert_eq!(super::variant_get(b"matmul", 1024.0, 768.0, 768.0), 6.0);
        // the test-only variant 4 is refused for matmul, and anything at 4 or past for another op
        assert_eq!(super::variant_set(b"matmul", 1.0, 1.0, 1.0, 4.0), Ok(3));
        assert_eq!(super::variant_set(b"attention", 14.0, 384.0, 32.0, 4.0), Ok(3));
        assert_eq!(super::variant_set(b"attention", 14.0, 384.0, 32.0, 2.0), Ok(0));
        assert_eq!(super::variant_get(b"attention", 14.0, 384.0, 32.0), 2.0);
        assert!(super::variant_set(b"matmul", 1.0, 1.0, 1.0, f64::INFINITY).is_err());
        assert_eq!(super::variant_clear(), 1);
        assert_eq!(super::variant_get(b"attention", 14.0, 384.0, 32.0), 0.0);
    }

    #[test]
    fn the_tower_knobs_through_the_names() {
        let _t = turn();
        assert_eq!(super::vision_gpu(-1.0), 1);
        assert_eq!(super::vision_gpu(f64::NAN), 1);
        assert_eq!(super::vision_gpu(0.5), 0);
        assert_eq!(super::vision_gpu(-0.5), 0);
        assert_eq!(super::vision_gpu(1.0), 1);
        assert_eq!(super::vision_gpu_skip(-3.0), Ok(0));
        assert_eq!(super::vision_gpu_skip(f64::NAN), Ok(0));
        assert!(super::vision_gpu_skip(4_294_967_296.0).is_err());
        assert_eq!(super::vision_gpu_skip(0.0), Ok(0));
        assert_eq!(super::vision_gpu_stats().len(), 7);
    }
}
