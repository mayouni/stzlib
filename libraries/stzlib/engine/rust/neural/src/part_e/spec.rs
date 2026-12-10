//! Speculative decoding (RADAR-NVIDIA-SPECDEC-01) and drafting from the text itself (prompt lookup,
//! RADAR-BATCHDECODE-01 (b)): neural_gen.zig lines 1838-2316 at stzlib 9f08c4dec, function for function.
//!
//! A small DRAFTER of the same family proposes k tokens one by one; the TARGET then reads the k+1 tokens [x0, d1..dk]
//! in ONE forward, keeping its own greedy choice after each of them (part D's rows_out / row_best). The drafts are taken
//! while they equal the target's choice; the first that differs is replaced by the target's own token, and the cache is
//! cut back to what was taken. So the text is the TARGET's greedy text: the drafter only decides how many tokens one
//! target pass may confirm. Greedy only: a grammar, a repeat penalty or stop-on-repeat is refused, not approximated.
//!
//! THE TWO MODELS. The drafter's state lives beside the model in place (part C's ModelSlot, part D's GenState, in part
//! E's state) and swap_in / swap_out EXCHANGE the two, so the drafter runs through exactly the code the target runs.
//!
//! THE SAME TOKENIZER, OR NOTHING. A draft is an id; it means the same word to the target only if both number the
//! same vocabulary the same way: a signature over every token string, bos, eos and the end-of-generation set is taken
//! from each, and a target whose signature differs from the drafter's is refused.
//!
//! PROMPT LOOKUP has no drafter: the drafts are what followed the latest earlier occurrence of the text's last tokens
//! (lookup.rs); the target reads them as it reads a drafter's.
//!
//! Every function takes part E's state and part D's, locked by the caller (part E's first). Differences from the Zig:
//! the times are read on the monotonic clock (the Zig reads the wall clock); the drafter's state is put in place and
//! back to be emptied even when it is empty (the Zig skips that; the two exchanges change nothing then).

use super::lookup::lookup_drafts;
use super::state::EState;
use super::vocab_signature;
use crate::part_c::{self, ModelSlot};
use crate::part_d::state::{Gen, GenState};
use crate::part_d::{bpe, decoder, sampler, session};
use std::time::Instant;

pub const SPEC_OK: i32 = 0;
/// no drafter is loaded
pub const SPEC_NO_DRAFTER: i32 = 1;
/// the drafter file did not load as a generator (digest, shape, arch)
pub const SPEC_DRAFTER_REFUSED: i32 = 2;
/// the target numbers its vocabulary differently from the drafter
pub const SPEC_VOCAB_DIFFERS: i32 = 3;
/// grammar, repeat penalty or stop-on-repeat is set: refused, not approximated
pub const SPEC_NOT_GREEDY: i32 = 4;
/// the target refused the prompt (part D's last error says why)
pub const SPEC_TARGET_FAILED: i32 = 5;
pub const SPEC_FORWARD_FAILED: i32 = 6;

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// A count as a double (@floatFromInt: the nearest).
fn f64_of(n: usize) -> f64 {
    super::count(n)
}

/// vocabSignature of the state in place.
fn signature(st: &GenState) -> u64 {
    vocab_signature(st.n_vocab, |i| bpe::vocab_token(st, i), st.bos, st.eos, &st.eog)
}

/// swapIn: the drafter in place, the target aside.
fn swap_in(e: &mut EState, g: &mut Gen) {
    part_c::swap_model(&mut e.draft_model);
    g.swap_state(&mut e.draft_gen);
}

/// swapOut: the target back in place.
fn swap_out(e: &mut EState, g: &mut Gen) {
    g.swap_state(&mut e.draft_gen);
    part_c::swap_model(&mut e.draft_model);
}

/// freeDrafter: the drafter's tokenizer, cache and logits, then its model.
fn free_drafter(e: &mut EState, g: &mut Gen) {
    swap_in(e, g);
    bpe::free_bpe(g);
    decoder::reset_kv(&mut g.st);
    g.st.logits = Vec::new();
    swap_out(e, g);
    part_c::free_slot(&mut e.draft_model);
    e.draft_model = ModelSlot::default();
    e.draft_gen = GenState::new();
    e.draft_ready = false;
    e.draft_sig = 0;
}

/// neural_gen_draft_free: free the drafter (the target in place is untouched).
pub fn draft_free(e: &mut EState, g: &mut Gen) {
    free_drafter(e, g);
}

/// neural_gen_draft_load: load the drafter beside the model in place -- digest-checked as every model is, a generator
/// this decoder knows, its tokenizer read. 1 when ready; 0 with the status SPEC_DRAFTER_REFUSED.
pub fn draft_load(e: &mut EState, g: &mut Gen, path: &[u8]) -> i32 {
    free_drafter(e, g);
    e.spec_status = SPEC_OK;
    swap_in(e, g);
    let ok = part_c::model_load_into(path) == 1 && session::has_generator() == 1 && bpe::build_bpe(g);
    if ok {
        e.draft_sig = signature(&g.st);
    }
    swap_out(e, g);
    if !ok {
        free_drafter(e, g);
        e.spec_status = SPEC_DRAFTER_REFUSED;
        return 0;
    }
    e.draft_ready = true;
    1
}

/// neural_gen_spec_stat(i), all nine.
pub fn stats(e: &EState) -> [f64; 9] {
    e.spec_stats
}

/// specCommit: a produced token, its text appended to the generation's.
fn commit(g: &mut Gen, id: i32, out: &mut Vec<i32>) {
    out.push(id);
    let mut c = Vec::new();
    bpe::decode_into(g, &[id], &mut c);
    g.gen_text.extend_from_slice(&c);
    g.chunk = c;
}

/// The generation's length, or -1 when the status is not OK.
fn result(e: &EState, g: &Gen) -> i32 {
    if e.spec_status != SPEC_OK {
        return -1;
    }
    i32::try_from(g.gen_text.len()).expect("a generated text's length fits a c_int (the Zig's @intCast)")
}

/// The target reads x0 and the drafts in ONE pass, keeping its choice after each: the choices (one row: the plain
/// last-token choice), or None when the pass failed.
fn verify(e: &mut EState, g: &mut Gen, x0: i32, drafts: &[i32]) -> Option<Vec<i32>> {
    let mut batch = Vec::with_capacity(drafts.len() + 1);
    batch.push(x0);
    batch.extend_from_slice(drafts);
    g.rows_out = batch.len();
    let tv = Instant::now();
    let ok = decoder::forward_decode(g, &batch);
    e.spec_stats[7] += ms_since(tv);
    g.rows_out = 1;
    if !ok {
        e.spec_status = SPEC_FORWARD_FAILED;
        g.last_error = session::GEN_FORWARD_FAILED;
        return None;
    }
    e.spec_stats[0] += 1.0;
    e.spec_stats[1] += f64_of(drafts.len());
    e.spec_stats[3] += 1.0;
    Some(if batch.len() > 1 { g.row_best.clone() } else { vec![sampler::argmax_logits(&g.st)] })
}

/// The drafter's round: it catches up on what was produced since its last round, then proposes one token at a time,
/// up to kk (stopping after an end-of-generation). False when a forward failed.
#[allow(clippy::too_many_arguments)]
fn draft_round(e: &mut EState, g: &mut Gen, n_prompt_d: usize, d_have: &mut usize, out: &[i32], kk: usize, drafts: &mut Vec<i32>) -> bool {
    // what the drafter took last round, cut to what the target kept
    g.st.n_past = n_prompt_d + *d_have;
    if !decoder::prefill_ids(g, &out[*d_have..]) {
        return false;
    }
    e.spec_stats[4] += 1.0;
    *d_have = out.len();
    while drafts.len() < kk {
        let d = sampler::argmax_logits(&g.st);
        drafts.push(d);
        if sampler::is_eog(&g.st, d) || drafts.len() == kk {
            break;
        }
        if !decoder::forward_decode(g, &[d]) {
            return false;
        }
        e.spec_stats[4] += 1.0;
    }
    true
}

/// neural_generate_spec: greedy generation with the drafter proposing up to k tokens per target pass. The text is the
/// target's own greedy text (part D's gen_text); the run's counts in the statistics. Its length, or -1 (the status).
pub fn generate_spec(e: &mut EState, g: &mut Gen, text: &[u8], max_new: i32, k_in: i32) -> i32 {
    let t0 = Instant::now();
    e.spec_status = SPEC_OK;
    e.spec_stats = [0.0; 9];
    g.gen_text.clear();
    if !e.draft_ready {
        e.spec_status = SPEC_NO_DRAFTER;
        return -1;
    }
    if g.gram_on || g.rep_penalty > 1.0 || g.stop_repeat > 0 {
        e.spec_status = SPEC_NOT_GREEDY;
        return -1;
    }
    let k = usize::try_from(k_in.clamp(1, 16)).expect("clamped to 1..16");
    let max = usize::try_from(max_new).ok().filter(|&m| m > 0).unwrap_or(64);

    // the target reads the prompt (fresh sequence, greedy); its last logits give the first token
    if session::gen_start(g, text, max_new, 0.0, 1.0, 0, 0) == 0 {
        e.spec_status = SPEC_TARGET_FAILED;
        return -1;
    }
    g.stream_active = false; // this function drives the target, not gen_next
    let generation = part_c::model_generation();
    if e.target_sig_gen != generation {
        e.target_sig = signature(&g.st);
        e.target_sig_gen = generation;
    }
    if e.target_sig != e.draft_sig {
        e.spec_status = SPEC_VOCAB_DIFFERS;
        return -1;
    }
    let mut prompt: Vec<i32> = Vec::new();
    bpe::encode(&g.st, text, &mut prompt);

    // the drafter reads the same prompt into its own cache
    let n_prompt_d = prompt.len();
    swap_in(e, g);
    decoder::reset_kv(&mut g.st);
    let dok = decoder::prefill_ids(g, &prompt);
    swap_out(e, g);
    if !dok {
        e.spec_status = SPEC_FORWARD_FAILED;
        return -1;
    }

    let mut out: Vec<i32> = Vec::new();
    let mut drafts: Vec<i32> = Vec::new();
    let mut d_have: usize = 0; // produced tokens the drafter's cache already holds
    let mut x0 = sampler::argmax_logits(&g.st);
    loop {
        if x0 < 0 || sampler::is_eog(&g.st, x0) {
            break;
        }
        let window = session::context_window(g);
        if g.st.n_past >= window {
            g.truncated = true;
            break;
        }
        commit(g, x0, &mut out);
        if out.len() >= max {
            break;
        }

        // the drafter proposes: first it catches up on what was produced, then one token at a time
        let room = window - g.st.n_past; // >= 1 here: x0 still has to go into the target's cache
        let kk = k.min(room - 1).min(max - out.len());
        drafts.clear();
        if kk > 0 {
            let td = Instant::now();
            swap_in(e, g);
            let ok = draft_round(e, g, n_prompt_d, &mut d_have, &out, kk, &mut drafts);
            swap_out(e, g);
            if !ok {
                e.spec_status = SPEC_FORWARD_FAILED;
            }
            e.spec_stats[8] += ms_since(td);
            if !ok {
                break;
            }
        }

        let base = g.st.n_past;
        let Some(best) = verify(e, g, x0, &drafts) else {
            break;
        };
        let mut a = 0;
        let mut stop = false;
        while a < drafts.len() && drafts[a] == best[a] {
            let d = drafts[a];
            if sampler::is_eog(&g.st, d) {
                stop = true;
                break;
            }
            a += 1;
            commit(g, d, &mut out);
            if out.len() >= max {
                stop = true;
                break;
            }
        }
        e.spec_stats[2] += f64_of(a);
        // the target keeps x0 and the drafts it took; the drafter, at most what it was fed
        g.st.n_past = base + 1 + a;
        d_have = (d_have + a).min(d_have + drafts.len().saturating_sub(1));
        if stop {
            break;
        }
        x0 = best[a];
    }
    e.spec_stats[6] = f64_of(out.len());
    e.spec_stats[5] = ms_since(t0);
    result(e, g)
}

/// neural_generate_lookup: greedy generation drafting from the text itself, up to k drafts a pass matched on up to
/// `ngram` tokens. The same text as part D's generate at temperature 0; its length, or -1 (the status).
pub fn generate_lookup(e: &mut EState, g: &mut Gen, text: &[u8], max_new: i32, k_in: i32, ngram_in: i32) -> i32 {
    let t0 = Instant::now();
    e.spec_status = SPEC_OK;
    e.spec_stats = [0.0; 9];
    g.gen_text.clear();
    if g.gram_on || g.rep_penalty > 1.0 || g.stop_repeat > 0 {
        e.spec_status = SPEC_NOT_GREEDY;
        return -1;
    }
    let k = usize::try_from(k_in.clamp(1, 16)).expect("clamped to 1..16");
    let ngram = usize::try_from(ngram_in.clamp(1, 8)).expect("clamped to 1..8");
    let max = usize::try_from(max_new).ok().filter(|&m| m > 0).unwrap_or(64);
    if session::gen_start(g, text, max_new, 0.0, 1.0, 0, 0) == 0 {
        e.spec_status = SPEC_TARGET_FAILED;
        return -1;
    }
    g.stream_active = false; // this function drives the decoder, not gen_next

    let mut hist: Vec<i32> = Vec::new();
    bpe::encode(&g.st, text, &mut hist);
    let mut out: Vec<i32> = Vec::new();
    let mut x0 = sampler::argmax_logits(&g.st);
    loop {
        if x0 < 0 || sampler::is_eog(&g.st, x0) {
            break;
        }
        let window = session::context_window(g);
        if g.st.n_past >= window {
            g.truncated = true;
            break;
        }
        commit(g, x0, &mut out);
        hist.push(x0);
        if out.len() >= max {
            break;
        }
        let room = window - g.st.n_past;
        let kk = k.min(room - 1).min(max - out.len());
        let drafts = lookup_drafts(&hist, ngram, kk);

        let base = g.st.n_past;
        let Some(best) = verify(e, g, x0, &drafts) else {
            break;
        };
        let mut a = 0;
        let mut stop = false;
        while a < drafts.len() && drafts[a] == best[a] {
            let d = drafts[a];
            if sampler::is_eog(&g.st, d) {
                stop = true;
                break;
            }
            a += 1;
            commit(g, d, &mut out);
            hist.push(d);
            if out.len() >= max {
                stop = true;
                break;
            }
        }
        e.spec_stats[2] += f64_of(a);
        g.st.n_past = base + 1 + a;
        if stop {
            break;
        }
        x0 = best[a];
    }
    e.spec_stats[6] = f64_of(out.len());
    e.spec_stats[5] = ms_since(t0);
    result(e, g)
}
