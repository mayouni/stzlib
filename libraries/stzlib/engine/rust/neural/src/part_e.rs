//! NEURAL-SPLIT-01 part E: generation II -- the model slots, speculative decoding, drafting from the text, the read
//! prompt kept in memory and on disk, the stream's six names whose bridges sit in this part, and the Gemma 4 and LFM3
//! decoders with the SPM and LLAMA3 tokenizers they reach. Ported from neural_gen.zig (lines 1838-3959, with
//! clip_text.zig's Unicode classes) and the bridge functions of ring_bridge_neural.zig that call them, at stzlib
//! 9f08c4dec, function for function.
//!
//! The modules: `state` (the Zig's file-level variables of this part, and the bridge's draft_file, behind one lock),
//! `slots` (the model slots and their budget), `spec` (the drafter, speculative decoding, prompt lookup), `prefix` (the
//! read prompt kept on disk, over `prefix_file`, its format and checks), `arch` (the Gemma 4 and LFM3 contracts),
//! `decoders` (their graphs and forward passes), and the pieces that hold no model: `wyhash` (Zig's std.hash.Wyhash),
//! `lookup` (the drafts of prompt lookup), `pretok` (the LLAMA3 cut and the Unicode classes, over part G's utf8proc),
//! `spm` (Gemma 4's SPM-style BPE, which part D's tokenizer calls).
//!
//! WHAT PART D CALLS (part D's hooks.rs): `is_gemma4`, `is_lfm3`, `l3_ok`, `forward_gemma4`, `forward_lfm3` and
//! `llama3_segment`, with part D's lock held; none of them takes part E's lock. WHAT PART C CALLS (registered by
//! rpp_init through part C's set_gen_hooks): `e_slot_select_none` before a load and at a free, and `e_gen_release` at a
//! free, with no lock held.
//!
//! THE 31 NAMES are typed in seam.decl: the seam reads and checks every argument first (a number past 32 bits, a
//! fraction for an integer, a text for a number, a wrong count -- each refused naming the native), then the function
//! below does what the Zig bridge does, in its order: the shut list's checks (part A0's ledger), the run records
//! (`ran_slot` for the slot's model: stream start, cont, spec and lookup ask one run each, spec one more for the
//! drafter; loads ask none), then part E's lock, then part D's. After every slot operation the text slot's file is the
//! file of the model in place (the bridge's slotFileFromEngine).
//!
//! Differences from the Zig column, each by rule (no host stop, no text cut, a value a parameter cannot hold refused):
//! * the arguments are read before the run's record is written (the Zig bridge writes it first); a number past 32 bits
//!   or a fraction where the Zig's @intFromFloat takes a c_int (slotnameat, slotstat, the max_new, k, ngram, top_k
//!   and seed of the generations, prefixreuse, prefixsave's n) is refused, where the Zig truncates the fraction and
//!   stops its host past i32; slotsetbudget refuses NaN, the infinities and 2^64 or more (the Zig stops its host);
//! * texts are answered whole: the generated text, the chunk, a slot's name (the Zig's are C strings, which end at a
//!   zero byte), and names and paths are taken whole (the Zig's cspan stops at a zero byte); the text slot's file and
//!   the drafter's file are kept whole (the Zig keeps their last 256 bytes);
//! * the shut list's check before a drafted run reads the text slot's file as the file of the model in place (part C's
//!   loaded_path), which is the file part A0's ledger keeps in every state the library reaches;
//! * memory: the decoders' pools and the conv cache are allocated fallibly (a pass fails where the Zig's ggml_init stops
//!   its host); the drafter's and slots' states are dropped, and so freed, where the Zig overwrites them;
//! * times are read on the monotonic clock (the Zig reads the wall clock).

pub mod arch;
pub mod decoders;
pub mod lookup;
pub mod prefix;
pub mod prefix_file;
pub mod pretok;
pub mod slots;
pub mod spec;
pub mod spm;
pub mod state;
pub mod wyhash;

use crate::ledger;
use crate::part_c;
use crate::part_d::state::{Gen, GenState, lock as d_lock};
use crate::part_d::{bpe, session};
use crate::part_g::unicode::Utf8proc;
use state::lock as e_lock;

// ---- what part D calls --------------------------------------------------------------------------------------------------

pub use arch::{is_gemma4, is_lfm3, l3_ok};

/// forwardGemma4: one Gemma 4 forward over `ids` (part D's lock held).
pub fn forward_gemma4(g: &mut Gen, ids: &[i32]) -> bool {
    decoders::forward_gemma4(g, ids)
}

/// forwardLfm3: one LFM3 forward over `ids` (part D's lock held).
pub fn forward_lfm3(g: &mut Gen, ids: &[i32]) -> bool {
    decoders::forward_lfm3(g, ids)
}

/// llama3Segment: the text cut by the LLAMA3 pattern; a piece the vocabulary holds whole is that one token
/// (ignore_merges), any other goes through the merges (part D's bpe_word).
pub fn llama3_segment(st: &GenState, text: &[u8], out: &mut Vec<i32>) {
    let mut mapped: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let n = pretok::llama3_piece_len(&Utf8proc, text, i).max(1);
        let piece = &text[i..text.len().min(i + n)];
        i += n;
        mapped.clear();
        for &b in piece {
            if let Some(c) = char::from_u32(bpe::byte_unicode(b)) {
                let mut ub = [0u8; 4];
                mapped.extend_from_slice(c.encode_utf8(&mut ub).as_bytes());
            }
        }
        if let Some(&id) = st.tok_map.get(&mapped) {
            out.push(id);
            continue;
        }
        bpe::bpe_word(st, piece, out);
    }
}

// ---- what part C calls --------------------------------------------------------------------------------------------------

/// neural_slot_select(""): the default model back in place (part C's load and free ask it first).
pub fn e_slot_select_none() {
    let mut e = e_lock();
    let _ = slots::select(&mut e, &mut d_lock(), b"");
}

/// neural_gen_release: the decoder's state for the model in place freed (part C's free asks it).
pub fn e_gen_release() {
    slots::gen_release(&mut d_lock());
}

// ---- the hashes ---------------------------------------------------------------------------------------------------------

/// neural_gen_logits_hash: a 32-bit hash of the whole last logits vector, bit for bit (Wyhash, seed 0x10917, over the
/// floats' bytes as they lie in memory, cut to its low 32 bits), as a number.
pub fn logits_hash(logits: &[f32]) -> f64 {
    let bytes: Vec<u8> = logits.iter().flat_map(|x| x.to_ne_bytes()).collect();
    let h = wyhash::Wyhash::hash(0x10917, &bytes);
    f64::from(u32::try_from(h & 0xffff_ffff).expect("the low 32 bits"))
}

/// vocabSignature: a vocabulary's identity -- its size (as a usize's bytes), every token string in order each followed
/// by a 0 byte, then bos, eos and the end-of-generation ids (each an i32's bytes) -- under Wyhash seed 0x5eed_d1ce.
/// Two models whose signatures differ number their vocabularies differently, and a draft id of one means nothing to
/// the other.
pub fn vocab_signature<'a>(n_vocab: usize, token: impl Fn(usize) -> &'a [u8], bos: i32, eos: i32, eog: &[i32]) -> u64 {
    let mut h = wyhash::Wyhash::new(0x5eed_d1ce);
    h.update(&n_vocab.to_ne_bytes());
    for i in 0..n_vocab {
        h.update(token(i));
        h.update(&[0]);
    }
    h.update(&bos.to_ne_bytes());
    h.update(&eos.to_ne_bytes());
    for e in eog {
        h.update(&e.to_ne_bytes());
    }
    h.finish()
}

// ---- the bridge's helpers -----------------------------------------------------------------------------------------------

/// A count as Haro's double (@floatFromInt): exact below 2^53, the nearest double above.
fn count(n: usize) -> f64 {
    let n = u64::try_from(n).expect("a usize fits a u64");
    let hi = u32::try_from(n >> 32).expect("the high half of a u64 fits a u32");
    let lo = u32::try_from(n & 0xFFFF_FFFF).expect("the low half of a u64 fits a u32");
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// slotFileFromEngine: the text slot's file is the file of the model in place.
fn slot_file_from_engine() {
    ledger::set_slot_file(&part_c::loaded_path());
}

/// The text slot's file, as the shut list is asked about it before a drafted run (part C's loaded_path: the file part
/// A0's ledger keeps, in every state the library reaches).
fn slot_file() -> Vec<u8> {
    part_c::loaded_path()
}

/// The last generation's text, or "" when it refused (n < 0).
fn text_or_empty(g: &Gen, n: i32) -> Vec<u8> {
    if n < 0 { Vec::new() } else { g.gen_text.clone() }
}

// ---- the 31 names, in the Reg table's order -------------------------------------------------------------------------------

/// stzengineneuralslotload(cName, cPath) -> 1 when the file is loaded into the slot cName and in place, else 0
/// (slotstatus says why; modelloadstatus why a digest refused the file, -4 when its model is shut)
pub fn slot_load(name: &[u8], path: &[u8]) -> i32 {
    let allowed = ledger::allowed(path);
    part_c::set_load_shut(!allowed);
    if !allowed {
        return 0;
    }
    let r = {
        let mut e = e_lock();
        slots::load(&mut e, &mut d_lock(), name, path)
    };
    slot_file_from_engine();
    r
}

/// stzengineneuralslotselect(cName) -> 1 when the slot cName is in place ("" puts the default model back), reading its
/// file again if it was evicted; 0 when unknown, refused by the budget, or its model is shut
pub fn slot_select(name: &[u8]) -> i32 {
    if !name.is_empty() {
        let path = slots::slot_path(&e_lock(), name);
        if !path.is_empty() && !ledger::allowed(&path) {
            return 0;
        }
    }
    let r = {
        let mut e = e_lock();
        slots::select(&mut e, &mut d_lock(), name)
    };
    slot_file_from_engine();
    r
}

/// stzengineneuralslotfree(cName) -> 1 freed and forgotten (the default model is put back if it was in place), 0 unknown
pub fn slot_free(name: &[u8]) -> i32 {
    let r = {
        let mut e = e_lock();
        slots::free(&mut e, &mut d_lock(), name)
    };
    slot_file_from_engine();
    r
}

/// stzengineneuralslotsetbudget(nBytes) -> 1 within it (least recently used slots evicted to fit), 0 when the model in
/// place and the default are over it alone; 0 or less: no budget; a fraction is cut toward zero
pub fn slot_set_budget(bytes: f64) -> Result<i32, String> {
    let Some(budget) = slots::budget_of(bytes) else {
        return Err(format!("argument 1 is {bytes}, and a budget is a number of bytes this machine can hold"));
    };
    let mut e = e_lock();
    Ok(slots::set_budget(&mut e, &mut d_lock(), budget))
}

/// stzengineneuralslotbudget() -> the budget in bytes, 0 for none
pub fn slot_budget() -> f64 {
    count(e_lock().budget)
}

/// stzengineneuralslotheldbytes() -> the bytes every model holds now (the default, the slot in place, every resident slot)
pub fn slot_held_bytes() -> f64 {
    let e = e_lock();
    count(slots::held_bytes(&e, &d_lock()))
}

/// stzengineneuralslotbytes(cName) -> the bytes the slot holds, 0 when evicted; "" names the default model
pub fn slot_bytes(name: &[u8]) -> f64 {
    let e = e_lock();
    count(slots::slot_bytes(&e, &d_lock(), name))
}

/// stzengineneuralslotresident(cName) -> 1 held in memory, 0 evicted to its file, -1 no such slot
pub fn slot_resident(name: &[u8]) -> i32 {
    slots::resident(&e_lock(), name)
}

/// stzengineneuralslotcount() -> the slots in use
pub fn slot_count() -> i32 {
    slots::count(&e_lock())
}

/// stzengineneuralslotnameat(n) -> the n-th slot's name (from 1), "" past the last
pub fn slot_name_at(n: i32) -> Vec<u8> {
    slots::name_at(&e_lock(), n)
}

/// stzengineneuralslotinplace() -> the name of the slot in place, "" when the default model is
pub fn slot_in_place() -> Vec<u8> {
    slots::in_place(&e_lock())
}

/// stzengineneuralslotstatus() -> 0 ok, 1 unknown name, 2 all 32 slots taken, 3 the file did not load, 4 bad name or
/// path, 5 over the budget, 6 an evicted slot's file no longer loads
pub fn slot_status() -> i32 {
    e_lock().slot_status
}

/// stzengineneuralslotstat(k) -> 1 slot loads, 2 reads back after an eviction, 3 evictions, 4 selects that changed the
/// model in place, 5 model files read (a file the budget refuses is not read); 0 for another k
pub fn slot_stat(k: i32) -> f64 {
    count(slots::stat(&e_lock(), k))
}

/// stzengineneuraldraftload(cPath) -> 1 when the drafter is ready beside the loaded model, else 0 (specstatus says why;
/// modelloadstatus why a digest refused it, -4 when its model is shut)
pub fn draft_load(path: &[u8]) -> i32 {
    let allowed = ledger::allowed(path);
    part_c::set_load_shut(!allowed);
    if !allowed {
        return 0;
    }
    let mut e = e_lock();
    e.draft_file.clear();
    let r = spec::draft_load(&mut e, &mut d_lock(), path);
    if r == 1 {
        e.draft_file = path.to_vec();
    }
    r
}

/// stzengineneuraldraftfree() -> 1
pub fn draft_free() -> i32 {
    let mut e = e_lock();
    e.draft_file.clear();
    spec::draft_free(&mut e, &mut d_lock());
    1
}

/// stzengineneuralgeneratespec(cPrompt, nMaxNew, nDraft) -> the target's greedy text, drafted nDraft tokens at a time
/// ("" on a refusal: specstatus). Two models run, so two model.run records are written.
pub fn generate_spec(prompt: &[u8], max_new: i32, k: i32) -> Vec<u8> {
    let draft = e_lock().draft_file.clone();
    if !ledger::allowed(&slot_file()) || !ledger::allowed(&draft) {
        return Vec::new();
    }
    let _ = ledger::ran_slot("generate-spec", prompt.len());
    let _ = ledger::ran("draft", &draft, prompt.len());
    let mut e = e_lock();
    let mut g = d_lock();
    let n = spec::generate_spec(&mut e, &mut g, prompt, max_new, k);
    text_or_empty(&g, n)
}

/// stzengineneuralgeneratelookup(cPrompt, nMaxNew, nK, nNgram) -> the greedy text, drafting up to nK tokens a pass from
/// the text itself (matched on up to nNgram tokens); "" on a refusal (specstatus says why)
pub fn generate_lookup(prompt: &[u8], max_new: i32, k: i32, ngram: i32) -> Vec<u8> {
    if !ledger::allowed(&slot_file()) {
        return Vec::new();
    }
    let _ = ledger::ran_slot("generate-lookup", prompt.len());
    let mut e = e_lock();
    let mut g = d_lock();
    let n = spec::generate_lookup(&mut e, &mut g, prompt, max_new, k, ngram);
    text_or_empty(&g, n)
}

/// stzengineneuralspecstatus() -> 0 ok, 1 no drafter, 2 drafter refused, 3 vocabularies differ, 4 not greedy, 5 the
/// target refused the prompt, 6 a forward failed
pub fn spec_status() -> i32 {
    e_lock().spec_status
}

/// stzengineneuralgensetprefixreuse(n) -> 1: a fresh prompt keeps what the cache holds of it (nonzero, the default) or
/// not (0)
pub fn gen_set_prefix_reuse(on: i32) -> i32 {
    d_lock().prefix_reuse = on != 0;
    1
}

/// stzengineneuralgensetcaller(text) -> 1: the caller of the reads that follow; the cache keeps nothing of another's
/// rows and refuses a follow-up turn on them. An empty name is the process's own caller.
pub fn gen_set_caller(name: &[u8]) -> i32 {
    crate::part_d::decoder::set_caller(name);
    1
}

/// stzengineneuralgencachegpurows() -> 1 when the GPU hook computed rows the cache holds (none of them is kept or saved)
pub fn gen_cache_gpu_rows() -> i32 {
    i32::from(d_lock().st.kv_gpu)
}

/// stzengineneuralgenreusedtokens() -> the tokens of the last fresh prompt the cache already held
pub fn gen_reused_tokens() -> i32 {
    i32::try_from(d_lock().reused).expect("the tokens reused fit a c_int (the Zig's @intCast)")
}

/// stzengineneuralgenlogitshash() -> a 32-bit hash of the whole last logits vector (equal: equal to the bit)
pub fn gen_logits_hash() -> f64 {
    logits_hash(&d_lock().st.logits)
}

/// stzengineneuralgenprefixsave(cPath, nTokens) -> 1 written (nTokens <= 0: all the cache holds), 0 refused
pub fn gen_prefix_save(path: &[u8], n: i32) -> i32 {
    let mut e = e_lock();
    prefix::save(&mut e, &mut d_lock(), path, n)
}

/// stzengineneuralgenprefixload(cPath) -> tokens restored, 0 refused (prefixstatus: 1 unreadable, 2 not a prefix file, 3
/// another model, 4 another cache shape, 5 wrong size, 6 bad values)
pub fn gen_prefix_load(path: &[u8]) -> i32 {
    let mut e = e_lock();
    prefix::load(&mut e, &mut d_lock(), path)
}

/// stzengineneuralgenprefixstatus() -> why the last prefix save or load refused (0 ok, ..., 7 nothing to save)
pub fn gen_prefix_status() -> i32 {
    e_lock().prefix_status
}

/// stzengineneuralspecstats() -> [ rounds, tokens drafted, drafts taken, target passes, drafter passes, ms, tokens
/// produced, ms in the target's verification passes, ms in the drafter ]
pub fn spec_stats() -> Vec<f64> {
    spec::stats(&e_lock()).to_vec()
}

/// stzengineneuralgenstart(cPrompt, nMaxNew, nTemp, nTopP, nTopK, nSeed) -> 1 when the stream is ready, else 0 (and 0
/// when the model is shut)
pub fn gen_start(prompt: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32) -> i32 {
    if !ledger::ran_slot("generate-stream", prompt.len()) {
        return 0;
    }
    session::gen_start(&mut d_lock(), prompt, max_new, temp, top_p, top_k, seed)
}

/// stzengineneuralgennext() -> 1 a token was produced (its text in genchunk), 0 finished
pub fn gen_next() -> i32 {
    session::gen_next(&mut d_lock())
}

/// stzengineneuralgenchunk() -> the last token's text, whole
pub fn gen_chunk() -> Vec<u8> {
    session::gen_chunk(&d_lock()).to_vec()
}

/// stzengineneuralgenactive() -> 1 while the stream produces
pub fn gen_active() -> i32 {
    session::gen_active(&d_lock())
}

/// stzengineneuralgeneratecont(cPrompt, nMaxNew, nTemp, nTopP, nTopK, nSeed) -> the text generated after the prompt,
/// read onto the CURRENT cache (the multi-turn primitive); "" when it did not start or the model is shut
pub fn generate_cont(prompt: &[u8], max_new: i32, temp: f64, top_p: f64, top_k: i32, seed: i32) -> Vec<u8> {
    if !ledger::ran_slot("generate-cont", prompt.len()) {
        return Vec::new();
    }
    let mut g = d_lock();
    let n = session::generate_cont(&mut g, prompt, max_new, temp, top_p, top_k, seed);
    text_or_empty(&g, n)
}

/// stzengineneuralgencached() -> the tokens the prompt cache holds
pub fn gen_cached() -> i32 {
    session::gen_cached(&d_lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values Zig 0.15.2 computes for the same inputs, the way neural_gen.zig computes them (a program run once
    /// with `zig run`, before these tests were written).
    #[test]
    fn the_hashes_as_zig_computes_them() {
        assert_eq!(logits_hash(&[1.0, -2.5, 0.0, 3.25]), 3_658_185_910.0);
        let big: Vec<f32> = (0..100u8).map(|i| f32::from(i) * 0.25 - 7.0).collect();
        assert_eq!(logits_hash(&big), 2_869_510_206.0);
        let toks: [&[u8]; 3] = [b"a", b"bc", b""];
        assert_eq!(vocab_signature(3, |i| toks[i], 1, 2, &[2, 5]), 11_712_921_912_333_635_863);
    }

    /// No logits: the number the guard reads with no model (1082656974, computed with Zig 0.15.2).
    #[test]
    fn no_logits_hash_as_the_guard_reads_it() {
        assert_eq!(logits_hash(&[]), 1_082_656_974.0);
    }

    #[test]
    fn a_count_is_exact_below_2_pow_53() {
        assert_eq!(count(0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(count(1_000_000).to_bits(), 1_000_000.0_f64.to_bits());
        assert_eq!(count(1 << 53).to_bits(), 9_007_199_254_740_992.0_f64.to_bits());
    }

    fn runs() -> f64 {
        ledger::run_records()[0]
    }

    /// The guard's EClean, without the grammar (part B's machine, which other tests use).
    fn clean() {
        assert_eq!(slot_select(b""), 1);
        for _ in 0..slot_count() {
            assert_eq!(slot_free(&slot_name_at(1)), 1);
        }
        assert_eq!(draft_free(), 1);
        assert_eq!(part_c::model_free_name(), 1);
        assert_eq!(slot_set_budget(0.0), Ok(1));
        session::clear_termination(&mut d_lock());
        assert_eq!(gen_set_prefix_reuse(1), 1);
    }

    /// Scenes E0, E1 and E2 of neural_guard_e.haro, call for call, at the functions the seam calls (no model, no
    /// library run: the seam's own refusals, scene E3, are the guard's to see).
    #[test]
    fn the_scenes_without_a_model_answer_as_the_guard_says() {
        part_c::set_gen_hooks(e_slot_select_none, e_gen_release);
        let tmp = std::env::temp_dir().join(format!("stzneural_e_unit_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let path = |f: &str| tmp.join(f).to_str().unwrap().as_bytes().to_vec();
        let ghost = path("no_such_model.gguf");
        let none: [u8; 0] = [];

        // E0, in order: each value follows from the calls before it
        clean();
        assert_eq!(slot_load(b"e0", b""), 0);
        assert_eq!(slot_select(b""), 1);
        assert_eq!(slot_free(b"nosuchslot"), 0);
        assert_eq!(slot_set_budget(0.0), Ok(1));
        assert_eq!((slot_budget(), slot_held_bytes(), slot_bytes(b"")), (0.0, 0.0, 0.0));
        assert_eq!((slot_resident(b"nosuchslot"), slot_count()), (-1, 0));
        assert_eq!((slot_name_at(1), slot_in_place()), (Vec::new(), Vec::new()));
        assert_eq!((slot_status(), slot_stat(1)), (0, 0.0));
        assert_eq!((draft_load(b""), draft_free()), (0, 1));
        assert_eq!(generate_spec(b"hi", 4, 2), none);
        assert_eq!(generate_lookup(b"hi", 4, 2, 2), none);
        assert_eq!(spec_status(), 5);
        assert_eq!(gen_set_prefix_reuse(1), 1);
        assert_eq!(gen_logits_hash(), 1_082_656_974.0);
        let kv0 = path("e0.kv");
        assert_eq!((gen_prefix_save(&kv0, 0), gen_prefix_load(&kv0), gen_prefix_status()), (0, 0, 1));
        assert_eq!(spec_stats(), vec![0.0; 9]);
        assert_eq!((gen_start(b"hi", 4, 0.0, 1.0, 0, 0), gen_next(), gen_active()), (0, 0, 0));
        assert_eq!(generate_cont(b"hi", 4, 0.0, 1.0, 0, 0), none);
        assert_eq!(gen_cached(), 0);

        // E1: the slots with no model file
        clean();
        assert_eq!((slot_load(b"", &ghost), slot_status()), (0, 4));
        assert_eq!((slot_load(&[b'n'; 64], &ghost), slot_status()), (0, 4));
        assert_eq!((slot_load(&[b'n'; 63], &ghost), slot_status()), (0, 3));
        assert_eq!((slot_load(b"x", b""), slot_status()), (0, 4));
        assert_eq!((slot_load(b"x", &[b'p'; 1024]), slot_status()), (0, 4));
        let read = slot_stat(5);
        assert_eq!((slot_load(b"ghost", &ghost), slot_status()), (0, 3));
        assert_eq!(slot_stat(5) - read, 1.0);
        assert_eq!((slot_count(), slot_resident(b"ghost"), slot_in_place()), (0, -1, Vec::new()));
        assert_eq!((slot_select(b"ghost"), slot_status()), (0, 1));
        assert_eq!((slot_free(b"ghost"), slot_status()), (0, 1));
        assert_eq!(slot_bytes(b"ghost"), 0.0);
        assert_eq!((slot_set_budget(-5.0), slot_budget()), (Ok(1), 0.0));
        assert_eq!((slot_set_budget(1_000_000.0), slot_budget(), slot_status()), (Ok(1), 1_000_000.0, 0));
        assert_eq!((slot_set_budget(2.9), slot_budget()), (Ok(1), 2.0));
        assert!(slot_set_budget(1e300).is_err());
        assert_eq!(slot_held_bytes(), 0.0);
        assert_eq!((slot_stat(0), slot_stat(6)), (0.0, 0.0));
        assert!(slot_name_at(0).is_empty() && slot_name_at(-1).is_empty() && slot_name_at(5).is_empty());
        let sel = slot_stat(4);
        assert_eq!((slot_select(b""), slot_status(), slot_stat(4) - sel), (1, 0, 0.0));
        assert_eq!(slot_set_budget(0.0), Ok(1));

        // E2: generation II with no model
        clean();
        let n_runs = runs();
        assert_eq!((draft_load(&path("no_such_drafter.gguf")), spec_status()), (0, 2));
        assert_eq!((generate_spec(b"hi", 4, 2), spec_status()), (Vec::new(), 1));
        session::set_termination(&mut d_lock(), 1.5, 64, 0, 0.0);
        assert_eq!((generate_lookup(b"hi", 4, 2, 2), spec_status()), (Vec::new(), 4));
        assert_eq!((generate_spec(b"hi", 4, 2), spec_status()), (Vec::new(), 1));
        session::clear_termination(&mut d_lock());
        assert_eq!((generate_lookup(b"hi", 4, 2, 2), spec_status()), (Vec::new(), 5));
        assert_eq!(spec_stats(), vec![0.0; 9]);
        assert_eq!(runs() - n_runs, 6.0);
        assert_eq!((gen_start(b"hi", 4, 0.0, 1.0, 0, 0), runs() - n_runs), (0, 7.0));
        assert_eq!((gen_active(), gen_next(), gen_cached()), (0, 0, 0));
        assert_eq!((generate_cont(b"hi", 4, 0.0, 1.0, 0, 0), runs() - n_runs), (Vec::new(), 8.0));
        assert_eq!((gen_set_prefix_reuse(0), gen_set_prefix_reuse(1), gen_set_prefix_reuse(7)), (1, 1, 1));
        let kv = path("e2.kv");
        assert_eq!((gen_prefix_save(&kv, 0), gen_prefix_status()), (0, 7));
        assert!(!tmp.join("e2.kv").exists());
        assert_eq!((gen_prefix_load(&kv), gen_prefix_status()), (0, 1));
        std::fs::write(tmp.join("e2.kv"), b"STZKV001").unwrap();
        assert_eq!((gen_prefix_load(&kv), gen_prefix_status()), (0, 1));
        std::fs::remove_file(tmp.join("e2.kv")).unwrap();
        assert_eq!(gen_logits_hash(), 1_082_656_974.0);
        assert_eq!((draft_free(), draft_free()), (1, 1));
        assert_eq!((draft_load(b""), spec_status()), (0, 2));
        assert_eq!((generate_spec(b"hi", 4, 2), spec_status()), (Vec::new(), 1));
        assert_eq!(runs() - n_runs, 10.0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The LLAMA3 cut over a vocabulary: a piece held whole is its token; any other goes through the merges.
    #[test]
    fn the_llama3_cut_takes_a_whole_piece_first() {
        let mut st = GenState::new();
        // the byte map writes a space as U+0120
        for (i, t) in ["I", "'m", "\u{120}here", "h", "e", "r"].iter().enumerate() {
            st.tok_map.insert(t.as_bytes().to_vec(), i32::try_from(i).unwrap());
        }
        st.n_vocab = 6;
        let mut out = Vec::new();
        llama3_segment(&st, b"I'm here", &mut out);
        assert_eq!(out, vec![0, 1, 2]);
    }
}
