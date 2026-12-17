//! The generation session: the generator's detection, the prompt window, the stream (start, next token, chunk),
//! the blocking generations, the probabilities of chosen tokens, the grammar's switch and counters, the termination
//! aids' settings and the tokenizer probe (neural_gen.zig lines 141-168, 1190-1253, 1255-1283, 1329-1355, 1437-1562,
//! 1705-1836 and 3496-3517).
//!
//! THE PROMPT WINDOW. A prompt is read in chunks of at most PREFILL_CHUNK tokens, through the path a chat turn takes,
//! so no part of it is dropped; the window is the model's trained context (`.context_length`) or a lower limit the
//! caller set. A prompt that does not fit is REFUSED with a code (last_error 2), never trimmed; a generation that runs
//! into the end of the window stops and says so (truncated).
//!
//! THE STREAM. A start reads the prompt; each next produces ONE token (its text in the chunk): 1 a token was produced,
//! 0 finished (end of generation, the token budget, the window). The blocking generations are the same session run to
//! completion. A fresh prompt keeps what the cache already holds of it (decoder::prefix_keep) and reads the rest.
//!
//! Every function here takes the locked state (`&mut Gen`) and never locks it: part D's natives lock once, and parts E
//! and H call these with the guard they hold.

use super::bpe;
use super::decoder;
use super::hooks;
use super::meta;
use super::sampler;
use super::state::{Gen, Prng};
use crate::grammar;
use stz_zmath::ZigMath;

/// The prefill's chunk, in tokens: the pool is quadratic in it (kv_len * n_new), so chunking also bounds memory.
pub const PREFILL_CHUNK: usize = 256;

/// Why the last start did not begin.
pub const GEN_OK: i32 = 0;
pub const GEN_NO_GENERATOR: i32 = 1;
pub const GEN_PROMPT_TOO_LONG: i32 = 2;
pub const GEN_FORWARD_FAILED: i32 = 3;
/// a follow-up turn on rows another caller wrote (RADAR-INFERENCECHANNEL-01 (b))
pub const GEN_OTHER_CALLER: i32 = 4;

/// A count answered as a c_int: at most 2,000,000,000 (the Zig's @min before its @intCast).
fn capped(n: usize) -> i32 {
    i32::try_from(n.min(2_000_000_000)).expect("capped below i32's largest")
}

/// A count the Zig answers with a bare @intCast (a value past i32 stops its host; refused here).
fn exact_i32(n: usize) -> i32 {
    i32::try_from(n).expect("the count fits a c_int (the Zig's @intCast)")
}

// ---- the generator -----------------------------------------------------------------------------------------------------

/// neural_model_has_generator: 1 when the model in place is a DECODER this library runs -- a known architecture with
/// a causal backbone (attn_norm, output_norm, every layer's attn_q), dense: a mixture of experts, or layers that
/// differ in KV heads, is no generator (an LFM3 model answers by its own contract, part E's).
pub fn has_generator() -> i32 {
    if !meta::loaded() {
        return 0;
    }
    let m = meta::model_ctx();
    let arch = meta::arch_now();
    if arch == b"lfm3" {
        return i32::from(hooks::l3_ok());
    }
    let known = [&b"llama"[..], b"qwen2", b"qwen3", b"smollm", b"granite", b"gemma4"].contains(&arch.as_slice());
    if !known {
        return 0;
    }
    if meta::tensor_in(m, "blk.0.attn_norm.weight").is_null() || meta::tensor_in(m, "output_norm.weight").is_null() {
        return 0;
    }
    let shape = meta::with(|f| {
        (meta::arch_int(f, ".expert_count", 0), meta::arch_irregular_array(f, ".attention.head_count_kv"), meta::arch_int(f, ".block_count", 0))
    });
    let Some((experts, irregular, n_layers)) = shape else {
        return 0;
    };
    if experts > 0 || irregular {
        return 0;
    }
    let n_layers = usize::try_from(n_layers.max(0)).expect("not negative");
    for li in 0..n_layers {
        if meta::tensor_in(m, &format!("blk.{li}.attn_q.weight")).is_null() {
            return 0;
        }
    }
    1
}

/// contextWindow: the trained context (at least 1; 2,048 when the model does not state it), or the lower limit set.
pub fn context_window(g: &Gen) -> usize {
    let train_i = meta::with(|f| meta::arch_int(f, ".context_length", 2048)).unwrap_or(2048).max(1);
    let train = usize::try_from(train_i).expect("at least 1");
    if g.ctx_limit != 0 && g.ctx_limit < train { g.ctx_limit } else { train }
}

/// neural_gen_context_window: tokens the loaded generator can hold at once (0 when none).
pub fn gen_context_window(g: &Gen) -> i32 {
    if has_generator() == 0 {
        return 0;
    }
    capped(context_window(g))
}

/// neural_gen_set_context_limit: lower the window below the trained context (0 restores it); the window now in force.
pub fn set_context_limit(g: &mut Gen, n: i32) -> i32 {
    g.ctx_limit = usize::try_from(n).ok().filter(|&x| x > 0).unwrap_or(0);
    gen_context_window(g)
}

// ---- the termination aids' settings ------------------------------------------------------------------------------------

/// neural_gen_set_termination: rep_penalty <= 1, stop_repeat <= 0 and end_bias = 0 mean "off" for that aid; a
/// rep_last_n <= 0 is 64.
pub fn set_termination(g: &mut Gen, rep_penalty: f64, rep_last_n: i32, stop_repeat: i32, end_bias: f64) {
    g.rep_penalty = if rep_penalty > 1.0 { meta::narrow(rep_penalty) } else { 1.0 };
    g.rep_last_n = usize::try_from(rep_last_n).ok().filter(|&x| x > 0).unwrap_or(64);
    g.stop_repeat = usize::try_from(stop_repeat).ok().filter(|&x| x > 0).unwrap_or(0);
    g.end_bias = meta::narrow(end_bias);
}

/// neural_gen_clear_termination.
pub fn clear_termination(g: &mut Gen) {
    set_termination(g, 1.0, 64, 0, 0.0);
}

/// resetTermination: what a start clears (part H's starts with picture rows call it too).
pub fn reset_termination(g: &mut Gen) {
    g.hist.clear();
    g.line_hashes.clear();
    g.line_cur.clear();
    g.line_prev.clear();
    g.line_run = 0;
    g.stopped_on_repeat = false;
    g.show_controls = false;
}

// ---- the grammar's switch ----------------------------------------------------------------------------------------------

/// neural_gen_set_grammar: install a grammar for the generations that follow. 0 installed; part B's refusal code
/// (its sentence in grammar_refusal); -100 when there is no tokenizer to mask over (no model, or no vocabulary). An
/// empty text clears the grammar and answers 0.
pub fn set_grammar(g: &mut Gen, text: &[u8]) -> i32 {
    if text.is_empty() {
        clear_grammar(g);
        return 0;
    }
    let rc = grammar::machine().set(text);
    if rc != 0 {
        g.gram_on = false;
        return rc;
    }
    if !sampler::build_pieces(g) {
        g.gram_on = false;
        grammar::machine().clear();
        return -100;
    }
    g.gram_on = true;
    g.gram_masked = 0;
    g.gram_seen = 0;
    g.gram_steps = 0;
    g.gram_stalled = false;
    0
}

/// neural_gen_clear_grammar.
pub fn clear_grammar(g: &mut Gen) {
    g.gram_on = false;
    grammar::machine().clear();
}

/// neural_gen_grammar_complete: the grammar is SATISFIED where generation stopped (0 when none is on).
pub fn grammar_complete(g: &Gen) -> i32 {
    if !g.gram_on {
        return 0;
    }
    grammar::machine().can_end()
}

// ---- the stream ----------------------------------------------------------------------------------------------------------

/// neural_gen_start: a fresh prefill.
#[allow(clippy::too_many_arguments)]
pub fn gen_start(g: &mut Gen, text: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32) -> i32 {
    gen_start_x(g, text, max_new, temp, top_p, top_k, seed, 1)
}

/// neural_gen_start_x: reset 1 reads a fresh prompt (a single shot, a first chat turn), keeping what the cache already
/// holds of it; reset 0 APPENDS to the cache (a follow-up turn), without the BOS the encoder puts first. 1 when the
/// stream is ready; 0 with last_error saying why (or with 0, for an empty prompt).
#[allow(clippy::too_many_arguments)]
pub fn gen_start_x(g: &mut Gen, text: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32, reset: i32) -> i32 {
    g.stream_active = false;
    g.last_error = GEN_OK;
    g.truncated = false;
    g.last_prompt_tokens = 0;
    reset_termination(g);
    if has_generator() == 0 || !bpe::build_bpe(g) {
        g.last_error = GEN_NO_GENERATOR;
        return 0;
    }
    if text.is_empty() {
        return 0;
    }
    let mut ids: Vec<i32> = Vec::new();
    bpe::encode(&g.st, text, &mut ids);
    if ids.is_empty() {
        return 0;
    }
    // a follow-up turn continues the rows the cache holds: only the caller who wrote them may
    if reset == 0 && g.st.n_past > 0 && g.st.kv_caller != decoder::caller() {
        g.last_error = GEN_OTHER_CALLER;
        return 0;
    }
    let mut from = 0usize;
    // a follow-up turn drops the leading BOS the encoder prepends (history already opened the sequence)
    if reset == 0 && g.st.add_bos && ids[0] == g.st.bos {
        from = 1;
    }
    g.last_prompt_tokens = ids.len() - from;
    g.reused = 0;
    if reset != 0 {
        let keep = decoder::prefix_keep(g, &ids[from..]);
        if keep == 0 {
            decoder::reset_kv(&mut g.st);
        } else {
            g.st.n_past = keep;
            g.st.kv_ids.truncate(keep);
            from += keep;
            g.reused = keep;
        }
    }
    let prompt = &ids[from..];
    // the prompt, what is already cached, and room for one new token must fit the window: otherwise REFUSE (never trim)
    if g.st.n_past + prompt.len() >= context_window(g) {
        g.last_error = GEN_PROMPT_TOO_LONG;
        return 0;
    }
    let mut off = 0;
    while off < prompt.len() {
        let end = (off + PREFILL_CHUNK).min(prompt.len());
        if !decoder::forward_decode(g, &prompt[off..end]) {
            g.last_error = GEN_FORWARD_FAILED;
            return 0;
        }
        off = end;
    }
    g.stream_max = usize::try_from(max_new).ok().filter(|&x| x > 0).unwrap_or(64);
    g.stream_n = 0;
    g.stream_temp = meta::narrow(temp);
    g.stream_topp = meta::narrow(top_p);
    g.stream_topk = top_k;
    // the seed space is 32-bit, as the exported ABI's c_int is: the seed's bits, widened (DefaultPrng.init(@as(u32,
    // @bitCast(seed))))
    g.prng = Prng::new(u64::from(seed.cast_unsigned()));
    // a grammar constrains THIS generation from its first token: the machine back to its start, the counters to zero
    if g.gram_on {
        let _ = grammar::machine().reset();
        g.gram_masked = 0;
        g.gram_seen = 0;
        g.gram_steps = 0;
        g.gram_stalled = false;
    }
    g.stream_active = true;
    1
}

/// neural_gen_next: ONE token (its text in the chunk). 1 a token was produced; 0 finished.
pub fn gen_next(g: &mut Gen) -> i32 {
    if !g.stream_active {
        return 0;
    }
    if g.stream_n >= g.stream_max {
        g.stream_active = false;
        return 0;
    }
    if g.st.n_past >= context_window(g) {
        g.truncated = true;
        g.stream_active = false;
        return 0;
    }
    if g.rep_penalty > 1.0 {
        sampler::apply_repeat_penalty(g);
    }
    let (temp, top_p, top_k) = (g.stream_temp, g.stream_topp, g.stream_topk);
    let id = if g.gram_on {
        sampler::sample_id_constrained(g, temp, top_p, top_k)
    } else {
        sampler::sample_id(g, temp, top_p, top_k)
    };
    if id < 0 || sampler::is_eog(&g.st, id) {
        g.stream_active = false;
        return 0;
    }
    let idu = usize::try_from(id).expect("checked not negative just above");
    // the machine really moves here; it cannot refuse: the candidate was drawn from the set it judged a moment ago
    if g.gram_on {
        let _ = grammar::machine().accept_bytes(sampler::token_piece(g, idu));
        g.gram_steps += 1;
    }
    let mut chunk: Vec<u8> = Vec::new();
    bpe::decode_into(g, &[id], &mut chunk);
    g.chunk = chunk;
    g.stream_n += 1;
    if g.rep_penalty > 1.0 {
        g.hist.push(id);
    }
    if g.stop_repeat > 0 && !g.chunk.is_empty() {
        let piece = g.chunk.clone();
        sampler::track_lines(g, &piece);
    }
    if g.stopped_on_repeat {
        // the token is drawn and is returned; the cache still takes it, so a following chat turn continues from a
        // consistent state
        let _ = decoder::forward_decode(g, &[id]);
        g.stream_active = false;
        return 1;
    }
    if !decoder::forward_decode(g, &[id]) {
        g.stream_active = false;
        g.last_error = GEN_FORWARD_FAILED;
        return 1; // the produced chunk is still valid
    }
    1
}

/// neural_gen_chunk: the last token's text.
pub fn gen_chunk(g: &Gen) -> &[u8] {
    &g.chunk
}

/// neural_gen_active.
pub fn gen_active(g: &Gen) -> i32 {
    i32::from(g.stream_active)
}

/// neural_gen_cached: tokens in the KV cache (the conversation's length so far).
pub fn gen_cached(g: &Gen) -> i32 {
    exact_i32(g.st.n_past)
}

/// The rest of a started stream, into gen_text: its byte length, or -1 when the start refused.
fn run_to_end(g: &mut Gen, started: i32) -> i32 {
    if started == 0 {
        return -1;
    }
    g.gen_text.clear();
    while gen_next(g) == 1 {
        if !g.chunk.is_empty() {
            let c = std::mem::take(&mut g.chunk);
            g.gen_text.extend_from_slice(&c);
            g.chunk = c;
        }
    }
    exact_i32(g.gen_text.len())
}

/// neural_generate_cont: continue from the CURRENT cache (no reset), the multi-turn primitive.
#[allow(clippy::too_many_arguments)]
pub fn generate_cont(g: &mut Gen, text: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32) -> i32 {
    let s = gen_start_x(g, text, max_new, temp, top_p, top_k, seed, 0);
    run_to_end(g, s)
}

/// neural_generate_xt: blocking generation with sampling options; temperature 0 is greedy.
#[allow(clippy::too_many_arguments)]
pub fn generate_xt(g: &mut Gen, text: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32) -> i32 {
    let s = gen_start(g, text, max_new, temp, top_p, top_k, seed);
    run_to_end(g, s)
}

/// neural_generate: greedy (deterministic) generation, the temperature-0 case of generate_xt.
pub fn generate(g: &mut Gen, text: &[u8], max_new: i32) -> i32 {
    generate_xt(g, text, max_new, 0.0, 1.0, 0, 0)
}

/// neural_gen_text: the last generation's text (or the last probe's, which writes the same buffer).
pub fn gen_text(g: &Gen) -> &[u8] {
    &g.gen_text
}

// ---- the probabilities of chosen tokens --------------------------------------------------------------------------------

/// neural_gen_prefill_logits: the prompt read as a fresh sequence, its next-token logits kept; no stream is left open.
pub fn prefill_logits(g: &mut Gen, text: &[u8]) -> i32 {
    let ok = gen_start_x(g, text, 1, 0.0, 1.0, 0, 0, 1);
    g.stream_active = false;
    ok
}

/// neural_gen_logit_at: one token's logit after the last forward, -1e30 when out of range.
pub fn logit_at(g: &Gen, id: i32) -> f64 {
    usize::try_from(id).ok().and_then(|i| g.st.logits.get(i)).map_or(-1.0e30, |&v| f64::from(v))
}

/// neural_gen_logit_lse: the log-sum-exp of all logits (the softmax's normaliser), 0 when there are none.
pub fn logit_lse(g: &Gen) -> f64 {
    if g.st.logits.is_empty() {
        return 0.0;
    }
    let mut mx: f32 = -3.4e38;
    for &v in &g.st.logits {
        if v > mx {
            mx = v;
        }
    }
    let mut sum: f64 = 0.0;
    for &v in &g.st.logits {
        sum += f64::from(v - mx).zexp();
    }
    f64::from(mx) + sum.zln()
}

// ---- the threads, the pool, the phases ---------------------------------------------------------------------------------

/// neural_gen_set_threads: the threads of a one-token step and of a pass over several tokens, each clamped to 1..64.
pub fn set_threads(g: &mut Gen, one: i32, many: i32) {
    g.threads_one = one.clamp(1, 64);
    g.threads_many = many.clamp(1, 64);
}

/// neural_gen_last_pool_bytes: the bytes the last forward pass's graph needed (0 before any).
#[allow(clippy::cast_precision_loss)]
pub fn last_pool_bytes(g: &Gen) -> f64 {
    // @floatFromInt
    g.last_pool_bytes as f64
}

/// neural_gen_step_phase for 0..6: ms of the last decoder forward's shape pass, pool allocation, second build, compute,
/// cache record and logits read.
pub fn step_phases(g: &Gen) -> [f64; 6] {
    g.phase
}

// ---- the tokenizer probe -----------------------------------------------------------------------------------------------

/// neural_gen_tokenize: the text BPE-encoded into the probe; the count of ids (0 when there is no tokenizer).
pub fn tokenize(g: &mut Gen, text: &[u8]) -> i32 {
    if !bpe::build_bpe(g) {
        return 0;
    }
    let mut ids = Vec::new();
    if !text.is_empty() {
        bpe::encode(&g.st, text, &mut ids);
    }
    g.probe_ids = ids;
    exact_i32(g.probe_ids.len())
}

/// neural_gen_token_at: the probe's id i, or -1 past its end. A negative index is refused (the Zig's @intCast stops
/// its host there).
pub fn token_at(g: &Gen, i: i32) -> i32 {
    let idx = usize::try_from(i).expect("a token index is not negative (the Zig's @intCast)");
    g.probe_ids.get(idx).copied().unwrap_or(-1)
}

/// neural_gen_probe_text: the probe's ids decoded as generation decodes them (a round trip), written into gen_text.
pub fn probe_text(g: &mut Gen) -> Vec<u8> {
    let mut out = Vec::new();
    bpe::decode_into(g, &g.probe_ids, &mut out);
    g.gen_text = out.clone();
    out
}
