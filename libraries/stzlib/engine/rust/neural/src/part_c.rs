//! NEURAL-SPLIT-01 part C: the text model -- load, model information, the tokenizer, the embedding on the CPU, NER and
//! rerank -- ported from engine/src/neural_embed.zig and the bridge functions of ring_bridge_neural.zig that call it,
//! at stzlib 9f08c4dec, function for function.
//!
//! One model is in place for the process (the Zig's file-level vars, one static Mutex here): its GGUF metadata, its
//! weights in a ggml context read whole into memory, its architecture, its generation (a number no other model had,
//! which caches key on), its SHA-256 (verified before any parser sees a byte, part A0's model_digest) and the file it
//! came from. The tokenizer is WordPiece in two schemes, classic "##" and SentencePiece metaspace, chosen by the
//! vocabulary's majority, and a SentencePiece unigram (Viterbi over the pieces' scores) for a "t5" vocabulary. The
//! backbone is built as a ggml graph from the model's own tensors, after a CONTRACT check of every tensor it reads
//! (SECURITY-MODELDATA-01b): absent, of more than two dimensions, or of a shape that disagrees with the model's own
//! hyperparameters, and the graph is not built; every id it looks up is a row of its table.
//!
//! Reading the model: the weights come from one gguf_init_from_file with no_alloc false (the Zig's one call), whose
//! GGUF context answers the key names and tensor names by index; every typed metadata value is read through part A1's
//! `GgufFile` (gguf_read, the one way the library reads a GGUF value), which opens the same file for its metadata only.
//! So the file is parsed twice at load, where the Zig parses it once.
//!
//! The parts around this one: the text slot's file is kept in part A0's ledger (`set_slot_file`), each run writes its
//! record there (`ran_slot`); part E's generation module puts its slot back before a load and releases its caches at a
//! free (`set_gen_hooks`, no-ops until part E registers them); part I's GPU route takes the embedding when it is
//! faster (`set_embed_route`, the CPU route until part I registers one); parts E and I reach the model in place through
//! the public functions below (the Zig's `swapModel`, `loadedPath`, `heldBytes`, `model_generation`, and its
//! `neural_model_load` and `neural_model_free` as `model_load_into` and `model_free`, ...), and part E's
//! slot and drafter loads set the load-refused-as-shut flag (`set_load_shut`).
//!
//! Differences from the Zig, each in part C's report:
//! * the Zig stops the host on a negative index of ner_text / ner_type (@intCast before the test): refused here;
//! * fixed buffers the Zig cuts are kept whole here: a word of more than 256 bytes (the tokenizer reads its first 256),
//!   the file's path (1,024 bytes), the architecture's name (64 bytes, and an architecture key past 96 bytes answers
//!   the default in the Zig);
//! * the pools of the graphs are allocated fallibly (part A1's Pool), so memory the Zig's ggml_init would abort the host
//!   for answers 0; an arithmetic the Zig's ReleaseSafe stops on (a graph's size past usize, from a model's metadata)
//!   answers 0 too;
//! * an entity's text and type are answered whole, where the Zig's C string ends at a zero byte.

use crate::ggml_mem::Pool;
use crate::gguf_read::{self as gr, GgufFile};
use crate::ledger;
use crate::model_digest as digest;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_ggml::ffi as g;

// ---------------------------------------------------------------- the model in place

/// The tokenizer of an embedding model: built from THIS model's tokens, so it travels with the model.
struct Vocab {
    map: HashMap<Vec<u8>, i32>,
    cls: i32,
    sep: i32,
    unk: i32,
    /// the vocabulary has uppercase pieces: the text is not lower-cased (NER needs casing)
    cased: bool,
    /// classic WordPiece ("##" continuation); false is SentencePiece metaspace ("▁" word-initial)
    wp_classic: bool,
    /// a SentencePiece UNIGRAM vocabulary ("t5", with scores): a word is cut where the pieces' scores sum highest
    unigram: bool,
    scores: Vec<f32>,
}

/// A model: its GGUF, its weights, its architecture, generation, digest, file and tokenizer. The model in place is
/// one; a part that holds a model aside (part E's slots and drafter) holds another and swaps them (`swap_model`).
#[derive(Default)]
pub struct ModelSlot {
    /// the GGUF context of the weights' read (key and tensor names by index), by address
    gguf: usize,
    /// the ggml context holding the weights, by address
    ctx: usize,
    /// the metadata, read through gguf_read
    meta: Option<GgufFile>,
    arch: Vec<u8>,
    generation: usize,
    hex: Option<[u8; 64]>,
    path: Vec<u8>,
    vocab: Option<Vocab>,
}

impl ModelSlot {
    fn gguf_ptr(&self) -> *mut g::GgufContext {
        std::ptr::with_exposed_provenance_mut(self.gguf)
    }
    fn ctx_ptr(&self) -> *mut g::GgmlContext {
        std::ptr::with_exposed_provenance_mut(self.ctx)
    }
}

/// The contract's verdict for one generation, and the rows of the three lookup tables.
struct Backbone {
    generation: usize,
    ok: bool,
    tok_rows: i64,
    /// 0: no position table (ALiBi)
    pos_rows: i64,
    typ_rows: i64,
}

struct State {
    m: ModelSlot,
    /// generations are ISSUED from a counter that only grows; m.generation names the model in place
    gen_issued: usize,
    load_status: i32,
    /// the last load was refused because its model is shut (SECURITY-R18c); part E's loads set it too
    load_shut: bool,
    tok_ids: Vec<i32>,
    emb: Vec<f32>,
    tok_emb: Vec<f32>,
    tok_emb_ntok: usize,
    tok_emb_ndim: usize,
    ner_texts: Vec<Vec<u8>>,
    ner_types: Vec<Vec<u8>>,
    seg: Vec<i32>,
    bb: Backbone,
}

// SAFETY: a model's GGUF and ggml contexts (by address, and inside GgufFile) are owned by the one ModelSlot that holds
// them and reached only through its owner's lock -- this part's Mutex for the model in place, the holding part's for a
// model set aside -- one caller at a time: the Zig's single-threaded contract, kept by the locks.
unsafe impl Send for ModelSlot {}

static STATE: Mutex<State> = Mutex::new(State {
    m: ModelSlot { gguf: 0, ctx: 0, meta: None, arch: Vec::new(), generation: 0, hex: None, path: Vec::new(), vocab: None },
    gen_issued: 0,
    load_status: 0,
    load_shut: false,
    tok_ids: Vec::new(),
    emb: Vec::new(),
    tok_emb: Vec::new(),
    tok_emb_ntok: 0,
    tok_emb_ndim: 0,
    ner_texts: Vec::new(),
    ner_types: Vec::new(),
    seg: Vec::new(),
    bb: Backbone { generation: usize::MAX, ok: false, tok_rows: 0, pos_rows: 0, typ_rows: 0 },
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------- what the other parts register

/// Part E's: put the model slot in place back (neural_slot_select("")) and release the generation caches
/// (neural_gen_release). Called with no lock of this part held.
struct GenHooks {
    slot_select_none: fn(),
    gen_release: fn(),
}

static GEN_HOOKS: Mutex<Option<GenHooks>> = Mutex::new(None);
static EMBED_ROUTE: Mutex<Option<fn(&[u8]) -> i32>> = Mutex::new(None);

/// Part E registers what a load and a free ask of its module (the Zig bridge calls gen.neural_slot_select("") before a
/// load and at a free, and gen.neural_gen_release() at a free).
pub fn set_gen_hooks(slot_select_none: fn(), gen_release: fn()) {
    *GEN_HOOKS.lock().unwrap_or_else(PoisonError::into_inner) = Some(GenHooks { slot_select_none, gen_release });
}

/// Part I registers the embedding seam (neural_backbone.zig's neural_embed_routed): the GPU backbone past its measured
/// token threshold, the CPU (`embed_cpu_route`) below it.
pub fn set_embed_route(route: fn(&[u8]) -> i32) {
    *EMBED_ROUTE.lock().unwrap_or_else(PoisonError::into_inner) = Some(route);
}

fn hook_slot_select_none() {
    let f = GEN_HOOKS.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|h| h.slot_select_none);
    if let Some(f) = f {
        f();
    }
}

fn hook_gen_release() {
    let f = GEN_HOOKS.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|h| h.gen_release);
    if let Some(f) = f {
        f();
    }
}

/// The load refused because the model is shut: what stzengineneuralmodelloadstatus answers as -4.
pub fn set_load_shut(shut: bool) {
    state().load_shut = shut;
}

// ---------------------------------------------------------------- the model in place, for the other parts

/// The file the model in place was read from (empty when none).
pub fn loaded_path() -> Vec<u8> {
    state().m.path.clone()
}

/// The bytes a model's weights hold (its ggml context; the GGUF read whole into memory, never mapped).
fn bytes_of(m: &ModelSlot) -> usize {
    if m.ctx == 0 {
        return 0;
    }
    // SAFETY: a live ggml context of the model.
    unsafe { g::ggml_get_mem_size(m.ctx_ptr()) }
}

/// The bytes the model in place holds.
pub fn held_bytes() -> usize {
    bytes_of(&state().m)
}

/// The bytes a slot's model holds.
pub fn slot_bytes(s: &ModelSlot) -> usize {
    bytes_of(s)
}

/// Frees a model's contexts and empties it.
fn free_model(m: &mut ModelSlot) {
    m.meta = None;
    // SAFETY: the contexts this model's load made, each freed once (the addresses are cleared below).
    unsafe {
        if m.gguf != 0 {
            g::gguf_free(m.gguf_ptr());
        }
        if m.ctx != 0 {
            g::ggml_free(m.ctx_ptr());
        }
    }
    *m = ModelSlot::default();
}

/// Free the model a slot holds (never the one in place).
pub fn free_slot(s: &mut ModelSlot) {
    free_model(s);
}

/// Exchange the model in place with the one in the slot: two swaps restore both; nothing is read, copied or freed.
pub fn swap_model(s: &mut ModelSlot) {
    let mut st = state();
    std::mem::swap(&mut st.m, s);
    GENERATION_NOW.store(st.m.generation, Ordering::Release);
}

/// The generation of the model in place: a number no other model had.
pub fn model_generation() -> usize {
    state().m.generation
}

/// The generation of the model in place, mirrored outside this part's lock: written (under the lock) at each change --
/// a load, a free, a swap -- and read without it. Part I's GPU hook reads it inside a ggml computation, where this
/// part's lock may be held by the caller that started the computation (the Zig's hook reads neural_embed.zig's global).
static GENERATION_NOW: AtomicUsize = AtomicUsize::new(0);

/// `model_generation`, read without this part's lock (see GENERATION_NOW).
pub fn model_generation_now() -> usize {
    GENERATION_NOW.load(Ordering::Acquire)
}

/// The SHA-256 of the model in place, verified at its load.
pub fn model_hex() -> Option<[u8; 64]> {
    state().m.hex
}

/// The ggml context of the model in place (its weights), by address; 0 when none.
pub fn ctx_handle() -> usize {
    state().m.ctx
}

/// The GGUF context of the model in place, by address; 0 when none.
pub fn gguf_handle() -> usize {
    state().m.gguf
}

/// A reading of the model in place's metadata (through gguf_read); None when no model is in place.
pub fn with_meta<R>(f: impl FnOnce(&GgufFile) -> R) -> Option<R> {
    state().m.meta.as_ref().map(f)
}

// ---------------------------------------------------------------- load, free, information

fn issue_generation(st: &mut State) {
    st.gen_issued = st.gen_issued.max(st.m.generation) + 1;
    st.m.generation = st.gen_issued;
    GENERATION_NOW.store(st.m.generation, Ordering::Release);
}

fn free_in(st: &mut State) {
    issue_generation(st);
    let generation = st.m.generation;
    free_model(&mut st.m);
    st.m.generation = generation;
    st.tok_ids = Vec::new();
    st.emb = Vec::new();
    st.tok_emb = Vec::new();
    st.tok_emb_ntok = 0;
    st.tok_emb_ndim = 0;
    st.ner_texts = Vec::new();
    st.ner_types = Vec::new();
    st.seg = Vec::new();
}

/// Load a GGUF model, metadata and WEIGHTS: 1, or 0 with the reason kept for model_load_status. The file's SHA-256 must
/// match a RECORDED digest before the GGUF parser sees a byte.
fn load_in(st: &mut State, path: &[u8]) -> i32 {
    free_in(st);
    st.load_status = digest::verify(path);
    if st.load_status != digest::OK {
        return 0;
    }
    let Ok(cpath) = CString::new(path) else {
        st.load_status = digest::ERR_UNREADABLE;
        return 0;
    };
    let mut mctx: *mut g::GgmlContext = std::ptr::null_mut();
    let params = g::GgufInitParams { no_alloc: false, ctx: &raw mut mctx };
    // SAFETY: a C string, and a place for the ggml context the weights are read into.
    let gguf = unsafe { g::gguf_init_from_file(cpath.as_ptr(), params) };
    if gguf.is_null() {
        st.load_status = if crate::memory::ran_out() { digest::ERR_NO_MEMORY } else { digest::ERR_UNREADABLE };
        return 0;
    }
    let Some(meta) = GgufFile::open(&cpath) else {
        // SAFETY: the two contexts made just above, freed once.
        unsafe {
            g::gguf_free(gguf);
            if !mctx.is_null() {
                g::ggml_free(mctx);
            }
        }
        st.load_status = if crate::memory::ran_out() { digest::ERR_NO_MEMORY } else { digest::ERR_UNREADABLE };
        return 0;
    };
    st.m.gguf = gguf.expose_provenance();
    st.m.ctx = mctx.expose_provenance();
    st.m.arch.clear();
    issue_generation(st);
    st.m.hex = digest::last_hex();
    st.m.path = path.to_vec();
    if let Some(a) = meta.str(c"general.architecture") {
        st.m.arch = a.to_bytes().to_vec();
    }
    st.m.meta = Some(meta);
    1
}

/// The Zig's neural_model_load, for part E's slot and drafter loads: the model at `path` loaded into this part's place
/// (1), or 0 with the reason kept for model_load_status -- without the bridge's shut-list check, slot file and
/// select-default hook, which model_load adds. Takes this part's lock inside.
pub fn model_load_into(path: &[u8]) -> i32 {
    load_in(&mut state(), path)
}

/// The Zig's neural_model_free, for part E: the model in place freed (its generation moved on) -- without the bridge's
/// slot-file and hook calls, which model_free_name adds. Takes this part's lock inside.
pub fn model_free() {
    free_in(&mut state());
}

/// The key "<arch><suffix>", or None when no architecture is known.
fn arch_key(st: &State, suffix: &str) -> Option<CString> {
    if st.m.arch.is_empty() {
        return None;
    }
    let mut k = st.m.arch.clone();
    k.extend_from_slice(suffix.as_bytes());
    CString::new(k).ok()
}

/// An integer for an ARCH-PREFIXED key suffix (".embedding_length" -> "bert.embedding_length"); a size is never
/// negative and must fit an i32: anything else is the default.
fn kv_arch_int(st: &State, suffix: &str, dflt: i64) -> i64 {
    let Some(meta) = st.m.meta.as_ref() else { return dflt };
    let Some(key) = arch_key(st, suffix) else { return dflt };
    let Some(v) = meta.int_at(meta.find(&key)) else { return dflt };
    if v < 0 || v > i128::from(i32::MAX) {
        return dflt;
    }
    i64::try_from(v).unwrap_or(dflt)
}

fn kv_arch_f32(st: &State, suffix: &str, dflt: f32) -> f32 {
    let Some(meta) = st.m.meta.as_ref() else { return dflt };
    let Some(key) = arch_key(st, suffix) else { return dflt };
    meta.float(&key, dflt)
}

fn i32_of(v: i64) -> i32 {
    // kv_arch_int answers 0 .. i32::MAX
    i32::try_from(v).unwrap_or(0)
}

fn n_embd(st: &State) -> i32 {
    i32_of(kv_arch_int(st, ".embedding_length", 0))
}
fn n_layers(st: &State) -> i32 {
    i32_of(kv_arch_int(st, ".block_count", 0))
}
fn n_heads(st: &State) -> i32 {
    i32_of(kv_arch_int(st, ".attention.head_count", 0))
}
fn n_ctx(st: &State) -> i32 {
    i32_of(kv_arch_int(st, ".context_length", 0))
}

/// The model's LayerNorm epsilon (part I's GPU backbone normalizes with the same constant).
pub fn neural_model_ln_eps() -> f32 {
    kv_arch_f32(&state(), ".attention.layer_norm_epsilon", 1e-12)
}

/// A tensor of the model's weights by name; null when absent.
fn tensor(mctx: *mut g::GgmlContext, name: &str) -> *mut g::GgmlTensor {
    let Ok(c) = CString::new(name) else { return std::ptr::null_mut() };
    // SAFETY: a live ggml context and a C string.
    unsafe { g::ggml_get_tensor(mctx, c.as_ptr()) }
}

/// A C string the GGUF answers, as bytes (empty for null).
fn cbytes(p: *const c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: a C string owned by a live GGUF context.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

// ---------------------------------------------------------------- the tokenizer

const META: [u8; 3] = [0xE2, 0x96, 0x81];
/// bytes of one word handled at once by the unigram; a longer run is cut into such spans
const UNI_MAX: usize = 1024;
/// the longest piece looked up, in bytes
const UNI_PIECE: usize = 96;

fn kv_i32(meta: &GgufFile, key: &CStr, dflt: i32) -> i32 {
    meta.int_as::<i32>(key, dflt)
}

/// The vocabulary of the model in place, built once.
fn build_vocab(st: &mut State) -> bool {
    if st.m.vocab.is_some() {
        return true;
    }
    let Some(meta) = st.m.meta.as_ref() else { return false };
    let tid = meta.find(c"tokenizer.ggml.tokens");
    let Some(n) = meta.arr_n(tid, gr::T_STR) else { return false };
    if n == 0 || n > usize::try_from(i32::MAX).unwrap_or(usize::MAX) {
        return false;
    }
    if !crate::memory::room_for_words(n) {
        return false;
    }
    let mut map: HashMap<Vec<u8>, i32> = HashMap::new();
    let (mut hash_count, mut meta_count, mut upper_count) = (0usize, 0usize, 0usize);
    for i in 0..n {
        let Some(tok) = meta.arr_str(tid, i) else { return false };
        let s = tok.to_bytes();
        map.insert(s.to_vec(), i32::try_from(i).unwrap_or(i32::MAX));
        // the scheme is the vocab's MAJORITY
        if s.len() >= 2 && s[0] == b'#' && s[1] == b'#' {
            hash_count += 1;
        }
        if s.len() >= 3 && s[..3] == META {
            meta_count += 1;
        }
        // cased detection: regular tokens carrying an uppercase letter (special tokens like [CLS] skipped)
        if s.is_empty() || s[0] == b'[' {
            continue;
        }
        if s.iter().any(u8::is_ascii_uppercase) {
            upper_count += 1;
        }
    }
    let cased = upper_count > 32;
    let wp_classic = hash_count > 0 && hash_count >= meta_count;
    let mut unigram = false;
    let mut scores: Vec<f32> = Vec::new();
    if meta.str(c"tokenizer.ggml.model").is_some_and(|m| m.to_bytes() == b"t5")
        && let Some(sc) = meta.arr_of::<f32>(meta.find(c"tokenizer.ggml.scores"))
        && sc.len() == n
    {
        scores = sc.to_vec();
        unigram = true;
    }
    let cls = kv_i32(meta, c"tokenizer.ggml.cls_token_id", kv_i32(meta, c"tokenizer.ggml.bos_token_id", 101));
    let sep = kv_i32(meta, c"tokenizer.ggml.seperator_token_id", kv_i32(meta, c"tokenizer.ggml.eos_token_id", 102));
    let unk = kv_i32(meta, c"tokenizer.ggml.unknown_token_id", 100);
    st.m.vocab = Some(Vocab { map, cls, sep, unk, cased, wp_classic, unigram, scores });
    true
}

fn is_punct(ch: u8) -> bool {
    (b'!'..=b'/').contains(&ch) || (b':'..=b'@').contains(&ch) || (b'['..=b'`').contains(&ch) || (b'{'..=b'~').contains(&ch)
}

fn is_space(ch: u8) -> bool {
    ch == b' ' || ch == b'\t' || ch == b'\n' || ch == b'\r'
}

/// Zig's std.unicode.utf8ByteSequenceLength, `catch 1`.
fn utf8_len_or_1(b: u8) -> usize {
    match b {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    }
}

impl Vocab {
    /// Greedy longest-match WordPiece for one basic token, in both schemes.
    fn wordpiece(&self, word: &[u8], out: &mut Vec<i32>) {
        if word.is_empty() {
            return;
        }
        let mut start = 0;
        while start < word.len() {
            let mut end = word.len();
            let mut found: i32 = -1;
            let mut matched_end = start;
            while end > start {
                let sub = &word[start..end];
                let key: Vec<u8> = if self.wp_classic {
                    if start != 0 { [b"##".as_slice(), sub].concat() } else { sub.to_vec() }
                } else if start == 0 {
                    [META.as_slice(), sub].concat()
                } else {
                    sub.to_vec()
                };
                if let Some(&id) = self.map.get(&key) {
                    found = id;
                    matched_end = end;
                    break;
                }
                end -= 1;
            }
            if found < 0 {
                // no subword matched: the whole word is [UNK]
                out.push(self.unk);
                return;
            }
            out.push(found);
            start = matched_end;
        }
    }

    /// SentencePiece unigram: the word with its metaspace prefix, cut where the pieces' scores sum highest; a
    /// character no piece covers is one [UNK] (a run of them is one).
    fn unigram_word(&self, word: &[u8], first: bool, unk_score: f32, out: &mut Vec<i32>) {
        let mut buf: Vec<u8> = Vec::with_capacity(UNI_MAX + 3);
        if first {
            buf.extend_from_slice(&META);
        }
        let take = word.len().min(UNI_MAX);
        buf.extend_from_slice(&word[..take]);
        let n = buf.len();
        let neg = f32::NEG_INFINITY;
        let mut best = vec![neg; n + 1];
        let mut from = vec![0usize; n + 1];
        let mut piece = vec![0i32; n + 1];
        best[0] = 0.0;
        for st in 0..n {
            if best[st] == neg {
                continue;
            }
            let lim = n.min(st + UNI_PIECE);
            for e in st + 1..=lim {
                if let Some(&id) = self.map.get(&buf[st..e]) {
                    let ix = usize::try_from(id).unwrap_or(usize::MAX);
                    let v = best[st] + if ix < self.scores.len() { self.scores[ix] } else { unk_score };
                    if v > best[e] {
                        best[e] = v;
                        from[e] = st;
                        piece[e] = id;
                    }
                }
            }
            // one whole UTF-8 character as [UNK]
            let ce = n.min(st + utf8_len_or_1(buf[st]));
            let v = best[st] + unk_score;
            if v > best[ce] {
                best[ce] = v;
                from[ce] = st;
                piece[ce] = self.unk;
            }
        }
        // back from the end, then out in order
        let mut rev: Vec<i32> = Vec::new();
        let mut at = n;
        while at > 0 {
            rev.push(piece[at]);
            at = from[at];
        }
        let mut last_unk = false;
        for &id in rev.iter().rev() {
            if id == self.unk && last_unk {
                continue;
            }
            last_unk = id == self.unk;
            out.push(id);
        }
        if word.len() > take {
            self.unigram_word(&word[take..], false, unk_score, out);
        }
    }

    /// A run of non-space, non-punctuation bytes from `i`, ASCII-lower-cased unless the model is cased; the index
    /// past it. (The Zig reads the first 256 bytes of the run; the whole run is read here.)
    fn word_at(&self, text: &[u8], mut i: usize) -> (Vec<u8>, usize) {
        let mut w = Vec::new();
        while i < text.len() && !is_space(text[i]) && !is_punct(text[i]) {
            let b = text[i];
            w.push(if !self.cased && b.is_ascii_uppercase() { b + 32 } else { b });
            i += 1;
        }
        (w, i)
    }

    /// [CLS] tokens [SEP].
    fn tokenize_into(&self, text: &[u8], out: &mut Vec<i32>) {
        out.push(self.cls);
        if self.unigram {
            // SentencePiece splits on whitespace only; punctuation stays inside the word for the scores to cut
            let mut min_score: f32 = 0.0;
            for &v in &self.scores {
                min_score = min_score.min(v);
            }
            let unk_score = min_score - 10.0;
            let mut i = 0;
            while i < text.len() {
                if is_space(text[i]) {
                    i += 1;
                    continue;
                }
                let b0 = i;
                while i < text.len() && !is_space(text[i]) {
                    i += 1;
                }
                self.unigram_word(&text[b0..i], true, unk_score, out);
            }
            out.push(self.sep);
            return;
        }
        let mut i = 0;
        while i < text.len() {
            let ch = text[i];
            if is_space(ch) {
                i += 1;
                continue;
            }
            if is_punct(ch) {
                // punctuation is its own token
                self.wordpiece(&text[i..i + 1], out);
                i += 1;
                continue;
            }
            let (w, next) = self.word_at(text, i);
            i = next;
            self.wordpiece(&w, out);
        }
        out.push(self.sep);
    }
}

fn len_i32(n: usize) -> Result<i32, String> {
    i32::try_from(n).map_err(|_| format!("the count {n} passes a 32-bit integer (the Zig's @intCast stops the host there)"))
}

fn tokenize_st(st: &mut State, text: &[u8]) -> Result<i32, String> {
    if !build_vocab(st) {
        return Ok(0);
    }
    st.tok_ids.clear();
    if !text.is_empty() {
        let mut ids = std::mem::take(&mut st.tok_ids);
        if let Some(v) = st.m.vocab.as_ref() {
            v.tokenize_into(text, &mut ids);
        }
        st.tok_ids = ids;
    }
    len_i32(st.tok_ids.len())
}

/// Tokenize into the shared id buffer: the token count.
pub fn neural_tokenize(text: &[u8]) -> Result<i32, String> {
    tokenize_st(&mut state(), text)
}

/// Token id i of the last tokenization; -1 outside.
pub fn neural_token_at(i: i32) -> i32 {
    let st = state();
    usize::try_from(i).ok().and_then(|k| st.tok_ids.get(k).copied()).unwrap_or(-1)
}

// ---------------------------------------------------------------- the backbone

/// The tensor at `t` (non-null, of a live context).
fn ne(t: *mut g::GgmlTensor) -> [i64; 4] {
    // SAFETY: a tensor of a live ggml context.
    unsafe { (*t).ne }
}

fn ttype(t: *mut g::GgmlTensor) -> g::ggml_type {
    // SAFETY: as above.
    unsafe { (*t).type_ }
}

fn two_d(t: *mut g::GgmlTensor, ne0: i64) -> bool {
    let n = ne(t);
    n[0] == ne0 && n[1] >= 1 && n[2] == 1 && n[3] == 1
}

fn bb_mat(m: *mut g::GgmlContext, name: &str, ne0: i64, ne1: i64) -> bool {
    let t = tensor(m, name);
    !t.is_null() && two_d(t, ne0) && ne(t)[1] == ne1
}

/// A bias or a norm: added or multiplied in f32, so stored as f32, of n items.
fn bb_vec(m: *mut g::GgmlContext, name: &str, n: i64) -> bool {
    let t = tensor(m, name);
    if t.is_null() {
        return false;
    }
    let s = ne(t);
    ttype(t) == g::GGML_TYPE_F32 && s[0] == n && s[1] == 1 && s[2] == 1 && s[3] == 1
}

/// THE BACKBONE'S CONTRACT: every tensor the backbone reads is present, of at most two dimensions, and shaped to
/// n_embd / n_ff; the rows of the three lookup tables are kept.
fn backbone_contract(st: &mut State) -> bool {
    let m = st.m.ctx_ptr();
    let e = i64::from(n_embd(st));
    let h = i64::from(n_heads(st));
    let l = i64::from(n_layers(st));
    if e <= 0 || h <= 0 || l <= 0 || l > 4096 || e % h != 0 {
        return false;
    }
    let te = tensor(m, "token_embd.weight");
    let ty = tensor(m, "token_types.weight");
    if te.is_null() || ty.is_null() || !two_d(te, e) || !two_d(ty, e) {
        return false;
    }
    st.bb.tok_rows = ne(te)[1];
    st.bb.typ_rows = ne(ty)[1];
    st.bb.pos_rows = 0;
    let p = tensor(m, "position_embd.weight");
    if !p.is_null() {
        if !two_d(p, e) {
            return false;
        }
        st.bb.pos_rows = ne(p)[1];
    }
    if !bb_vec(m, "token_embd_norm.weight", e) || !bb_vec(m, "token_embd_norm.bias", e) {
        return false;
    }
    let has_gate = !tensor(m, "blk.0.ffn_gate.weight").is_null();
    let up0 = tensor(m, "blk.0.ffn_up.weight");
    if up0.is_null() {
        return false;
    }
    let f = ne(up0)[1];
    for layer in 0..l {
        for w in ["q", "k", "v", "output"] {
            if !bb_mat(m, &format!("blk.{layer}.attn_{w}.weight"), e, e) || !bb_vec(m, &format!("blk.{layer}.attn_{w}.bias"), e) {
                return false;
            }
        }
        if !bb_vec(m, &format!("blk.{layer}.attn_output_norm.weight"), e) || !bb_vec(m, &format!("blk.{layer}.attn_output_norm.bias"), e) {
            return false;
        }
        if !bb_mat(m, &format!("blk.{layer}.ffn_up.weight"), e, f) {
            return false;
        }
        if has_gate {
            if !bb_mat(m, &format!("blk.{layer}.ffn_gate.weight"), e, f) {
                return false;
            }
        } else if !bb_vec(m, &format!("blk.{layer}.ffn_up.bias"), f) {
            return false;
        }
        if !bb_mat(m, &format!("blk.{layer}.ffn_down.weight"), f, e) || !bb_vec(m, &format!("blk.{layer}.ffn_down.bias"), e) {
            return false;
        }
        if !bb_vec(m, &format!("blk.{layer}.layer_output_norm.weight"), e) || !bb_vec(m, &format!("blk.{layer}.layer_output_norm.bias"), e) {
            return false;
        }
    }
    true
}

fn backbone_ok(st: &mut State) -> bool {
    if st.bb.generation != st.m.generation {
        st.bb.ok = backbone_contract(st);
        st.bb.generation = st.m.generation;
    }
    st.bb.ok
}

/// Every id the graph will look up is a row of its table.
fn ids_in_range(ids: &[i32], rows: i64) -> bool {
    ids.iter().all(|&v| v >= 0 && i64::from(v) < rows)
}

/// For part I's GPU route: the model in place keeps the contract and these token ids (types 0, positions 0..n-1) are
/// rows of their tables -- the same test the CPU graph makes.
pub fn backbone_ready(ids: &[i32]) -> bool {
    let mut st = state();
    if st.m.ctx == 0 || !backbone_ok(&mut st) {
        return false;
    }
    if !ids_in_range(ids, st.bb.tok_rows) {
        return false;
    }
    st.bb.pos_rows == 0 || i64::try_from(ids.len()).is_ok_and(|n| n <= st.bb.pos_rows)
}

/// A non-null tensor, or None (ggml answers null only past what its context can hold, where it asserts first).
fn nn(t: *mut g::GgmlTensor) -> Option<*mut g::GgmlTensor> {
    if t.is_null() { None } else { Some(t) }
}

fn i64_of(n: usize) -> Option<i64> {
    i64::try_from(n).ok()
}

/// LayerNorm: norm, then * w + b.
///
/// # Safety
/// A live compute context and tensors of live contexts.
unsafe fn layer_norm(ctx: *mut g::GgmlContext, x: *mut g::GgmlTensor, w: *mut g::GgmlTensor, b: *mut g::GgmlTensor, eps: f32) -> Option<*mut g::GgmlTensor> {
    // SAFETY: as this function's contract says.
    unsafe {
        let t = nn(g::ggml_norm(ctx, x, eps))?;
        let t = nn(g::ggml_mul(ctx, t, w))?;
        nn(g::ggml_add(ctx, t, b))
    }
}

/// The inputs of one forward pass: token ids, positions 0..n-1, segment ids.
struct Inputs<'a> {
    tokens: &'a [i32],
    types: &'a [i32],
}

/// A 1-D i32 tensor holding `vals`.
///
/// # Safety
/// A live compute context with room for it.
unsafe fn i32_tensor(ctx: *mut g::GgmlContext, vals: &[i32]) -> Option<*mut g::GgmlTensor> {
    // SAFETY: as this function's contract says; the tensor's data is vals.len() i32s, contiguous.
    unsafe {
        let t = nn(g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, i64_of(vals.len())?))?;
        let d = (*t).data.cast::<i32>();
        for (k, &v) in vals.iter().enumerate() {
            *d.add(k) = v;
        }
        Some(t)
    }
}

/// Build the transformer backbone in `ctx` and answer the final per-token hidden states [n_embd, n_tok]; it
/// AUTO-ADAPTS: learned positions or none (ALiBi in the softmax), a standard FFN or GEGLU. None when the model breaks
/// the contract or an input id is not a row of its table.
///
/// # Safety
/// A live compute context.
unsafe fn build_backbone(st: &mut State, ctx: *mut g::GgmlContext, inp: &Inputs, n_embd: usize, n_head: usize, n_layer: usize, eps: f32) -> Option<*mut g::GgmlTensor> {
    if !backbone_ok(st) {
        return None;
    }
    let n_tok = inp.tokens.len();
    let positions: Vec<i32> = (0..n_tok).map(|i| i32::try_from(i).unwrap_or(i32::MAX)).collect();
    if !ids_in_range(inp.tokens, st.bb.tok_rows) || !ids_in_range(inp.types, st.bb.typ_rows) {
        return None;
    }
    if st.bb.pos_rows > 0 && !ids_in_range(&positions, st.bb.pos_rows) {
        return None;
    }
    let mctx = st.m.ctx_ptr();
    let head_dim = n_embd / n_head;
    let (tok_n, emb_n, head_n, hd_n) = (i64_of(n_tok)?, i64_of(n_embd)?, i64_of(n_head)?, i64_of(head_dim)?);
    let w = |name: &str| nn(tensor(mctx, name));

    let pos_w = tensor(mctx, "position_embd.weight");
    let has_gate = !tensor(mctx, "blk.0.ffn_gate.weight").is_null();
    // no learned positions -> ALiBi (jina-bert-v2); max_bias 8 is the standard
    let max_bias: f32 = if pos_w.is_null() { 8.0 } else { 0.0 };
    let scale: f32 = 1.0 / f32::from(u16::try_from(head_dim).ok()?).sqrt();

    // SAFETY (the block): a live compute context with room for the graph (the pool is sized as the Zig sizes it), the
    // model's tensors of its live weights' context, and the input tensors made here.
    unsafe {
        let tokens = i32_tensor(ctx, inp.tokens)?;
        let pos = i32_tensor(ctx, &positions)?;
        let types = i32_tensor(ctx, inp.types)?;
        // ALiBi mask: soft_max_ext applies slope_h * mask[q][k] per head; the mask carries -|q - k|
        let mut alibi: *mut g::GgmlTensor = std::ptr::null_mut();
        if max_bias > 0.0 {
            let m = nn(g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, tok_n, tok_n))?;
            let md = (*m).data.cast::<f32>();
            for q in 0..n_tok {
                for k in 0..n_tok {
                    let dist = q.abs_diff(k);
                    *md.add(q * n_tok + k) = -f32::from(u16::try_from(dist).ok()?);
                }
            }
            alibi = m;
        }

        // embeddings + LayerNorm
        let mut cur = nn(g::ggml_get_rows(ctx, w("token_embd.weight")?, tokens))?;
        cur = nn(g::ggml_add(ctx, cur, nn(g::ggml_get_rows(ctx, w("token_types.weight")?, types))?))?;
        if !pos_w.is_null() {
            cur = nn(g::ggml_add(ctx, cur, nn(g::ggml_get_rows(ctx, pos_w, pos))?))?;
        }
        cur = layer_norm(ctx, cur, w("token_embd_norm.weight")?, w("token_embd_norm.bias")?, eps)?;

        for l in 0..n_layer {
            let inp_l = cur;
            let mm = |name: &str, x: *mut g::GgmlTensor| -> Option<*mut g::GgmlTensor> {
                nn(g::ggml_mul_mat(ctx, w(name)?, x))
            };
            let q = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.attn_q.weight"), cur)?, w(&format!("blk.{l}.attn_q.bias"))?))?;
            let k = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.attn_k.weight"), cur)?, w(&format!("blk.{l}.attn_k.bias"))?))?;
            let v = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.attn_v.weight"), cur)?, w(&format!("blk.{l}.attn_v.bias"))?))?;
            let q = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, q, hd_n, head_n, tok_n))?, 0, 2, 1, 3))?))?;
            let k = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, k, hd_n, head_n, tok_n))?, 0, 2, 1, 3))?))?;
            let v = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, v, hd_n, head_n, tok_n))?, 1, 2, 0, 3))?))?;
            let mut kq = nn(g::ggml_mul_mat(ctx, k, q))?;
            // soft_max_ext folds in the 1/sqrt(d) scale AND (when max_bias > 0) ALiBi
            kq = nn(g::ggml_soft_max_ext(ctx, kq, alibi, scale, max_bias))?;
            let mut kqv = nn(g::ggml_mul_mat(ctx, v, kq))?;
            kqv = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, kqv, 0, 2, 1, 3))?))?;
            kqv = nn(g::ggml_reshape_2d(ctx, kqv, emb_n, tok_n))?;
            let mut attn = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.attn_output.weight"), kqv)?, w(&format!("blk.{l}.attn_output.bias"))?))?;
            attn = nn(g::ggml_add(ctx, attn, inp_l))?;
            attn = layer_norm(ctx, attn, w(&format!("blk.{l}.attn_output_norm.weight"))?, w(&format!("blk.{l}.attn_output_norm.bias"))?, eps)?;

            let mut ff;
            if has_gate {
                // GEGLU: gelu(gate(x)) * up(x) -> down (+bias); no bias on up/gate
                let up = mm(&format!("blk.{l}.ffn_up.weight"), attn)?;
                let gate = mm(&format!("blk.{l}.ffn_gate.weight"), attn)?;
                ff = nn(g::ggml_mul(ctx, nn(g::ggml_gelu(ctx, gate))?, up))?;
                ff = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.ffn_down.weight"), ff)?, w(&format!("blk.{l}.ffn_down.bias"))?))?;
            } else {
                ff = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.ffn_up.weight"), attn)?, w(&format!("blk.{l}.ffn_up.bias"))?))?;
                ff = nn(g::ggml_gelu(ctx, ff))?;
                ff = nn(g::ggml_add(ctx, mm(&format!("blk.{l}.ffn_down.weight"), ff)?, w(&format!("blk.{l}.ffn_down.bias"))?))?;
            }
            ff = nn(g::ggml_add(ctx, ff, attn))?;
            cur = layer_norm(ctx, ff, w(&format!("blk.{l}.layer_output_norm.weight"))?, w(&format!("blk.{l}.layer_output_norm.bias"))?, eps)?;
        }
        Some(cur)
    }
}

/// Compute the graph ending at `out` with 4 threads; false when it did not compute, or its work buffer cannot be had.
///
/// # Safety
/// A live compute context holding `out`.
unsafe fn compute(ctx: *mut g::GgmlContext, out: *mut g::GgmlTensor) -> bool {
    // SAFETY: as this function's contract says; the work buffer lives until the compute returns.
    unsafe {
        let graph = g::ggml_new_graph(ctx);
        if graph.is_null() {
            return false;
        }
        g::ggml_build_forward_expand(graph, out);
        let mut plan = g::ggml_graph_plan(graph, 4, std::ptr::null_mut());
        let Some(mut wbuf) = crate::ggml_mem::zeroed::<u8>(plan.work_size) else {
            return false;
        };
        if plan.work_size > 0 {
            plan.work_data = wbuf.as_mut_ptr();
        }
        crate::ggml_mem::compute(graph, &mut plan)
    }
}

/// The pool a pass needs: base + n_tok^2 * n_head * n_layer * per; None past usize.
fn pool_size(base: usize, n_tok: usize, n_head: usize, n_layer: usize, per: usize) -> Option<usize> {
    n_tok.checked_mul(n_tok)?.checked_mul(n_head)?.checked_mul(n_layer)?.checked_mul(per)?.checked_add(base)
}

/// The width, heads, layers and epsilon of the model in place; None when one is 0.
fn dims(st: &State) -> Option<(usize, usize, usize, f32)> {
    let e = usize::try_from(n_embd(st)).ok()?;
    let h = usize::try_from(n_heads(st)).ok()?;
    let l = usize::try_from(n_layers(st)).ok()?;
    if e == 0 || h == 0 || l == 0 {
        return None;
    }
    Some((e, h, l, kv_arch_f32(st, ".attention.layer_norm_epsilon", 1e-12)))
}

/// Run the forward pass and leave the RAW per-token hidden states in tok_emb; false on any failure.
fn forward_tokens(st: &mut State, text: &[u8]) -> bool {
    if !build_vocab(st) || st.m.ctx == 0 {
        return false;
    }
    st.tok_ids.clear();
    if text.is_empty() {
        return false;
    }
    let mut ids = std::mem::take(&mut st.tok_ids);
    if let Some(v) = st.m.vocab.as_ref() {
        v.tokenize_into(text, &mut ids);
    }
    st.tok_ids = ids;
    let n_tok = st.tok_ids.len().min(256); // cap sequence length
    if st.tok_ids.len() < 2 {
        return false;
    }
    let Some((n_embd, n_head, n_layer, eps)) = dims(st) else { return false };
    let Some(mem) = pool_size(48 * 1024 * 1024, n_tok, n_head, n_layer, 64) else { return false };
    let Some(pool) = Pool::new(mem) else { return false };
    let tokens: Vec<i32> = st.tok_ids[..n_tok].to_vec();
    let types = vec![0i32; n_tok];
    let inp = Inputs { tokens: &tokens, types: &types };
    // SAFETY: the pool's live context; the backbone's tensors live in it until it drops at the end of this function,
    // after the hidden states are copied out.
    unsafe {
        let Some(cur) = build_backbone(st, pool.ctx(), &inp, n_embd, n_head, n_layer, eps) else { return false };
        if !compute(pool.ctx(), cur) {
            return false;
        }
        let total = n_tok * n_embd;
        let mut out: Vec<f32> = Vec::new();
        if out.try_reserve_exact(total).is_err() {
            return false;
        }
        // cur is contiguous [n_embd, n_tok]: token-major
        out.extend_from_slice(std::slice::from_raw_parts((*cur).data.cast::<f32>().cast_const(), total));
        st.tok_emb = out;
    }
    st.tok_emb_ntok = n_tok;
    st.tok_emb_ndim = n_embd;
    true
}

fn embed_text_st(st: &mut State, text: &[u8]) -> i32 {
    if !forward_tokens(st, text) {
        return 0;
    }
    let (n_tok, n_embd) = (st.tok_emb_ntok, st.tok_emb_ndim);
    let mut emb: Vec<f32> = Vec::new();
    if emb.try_reserve_exact(n_embd).is_err() {
        return 0;
    }
    let ntf = f32::from(u16::try_from(n_tok).unwrap_or(u16::MAX));
    let mut norm: f32 = 0.0;
    for e in 0..n_embd {
        let mut s: f32 = 0.0;
        for t in 0..n_tok {
            s += st.tok_emb[t * n_embd + e];
        }
        let m = s / ntf;
        emb.push(m);
        norm += m * m;
    }
    norm = norm.sqrt();
    if norm == 0.0 {
        norm = 1.0;
    }
    for v in &mut emb {
        *v /= norm;
    }
    st.emb = emb;
    i32::try_from(n_embd).unwrap_or(0)
}

/// Embed `text` -> a normalized SENTENCE vector (mean-pool of the per-token hidden states): its dimension, 0 on
/// failure (the last vector stays).
pub fn neural_embed_text(text: &[u8]) -> i32 {
    embed_text_st(&mut state(), text)
}

/// The CPU route of the embedding seam: tokenize, then embed on the CPU (what neural_embed_routed does below its
/// threshold, and always without a device).
pub fn embed_cpu_route(text: &[u8]) -> i32 {
    let mut st = state();
    let _ = tokenize_st(&mut st, text);
    embed_text_st(&mut st, text)
}

/// Install a sentence vector computed ELSEWHERE (part I's GPU backbone); the per-token states are invalidated.
pub fn install_embedding(vec: &[f32]) -> bool {
    let mut st = state();
    let mut v: Vec<f32> = Vec::new();
    if v.try_reserve_exact(vec.len()).is_err() {
        return false;
    }
    v.extend_from_slice(vec);
    st.emb = v;
    st.tok_emb.clear();
    st.tok_emb_ntok = 0;
    st.tok_emb_ndim = 0;
    true
}

// ---------------------------------------------------------------- NER

fn ner_label(st: &State, k: usize) -> Vec<u8> {
    let Some(meta) = st.m.meta.as_ref() else { return b"O".to_vec() };
    meta.arr_str(meta.find(c"ner.labels"), k).map_or_else(|| b"O".to_vec(), |s| s.to_bytes().to_vec())
}

fn norm_type(t: &[u8]) -> Vec<u8> {
    match t {
        b"PER" => b"PERSON".to_vec(),
        b"ORG" => b"ORGANIZATION".to_vec(),
        b"LOC" => b"LOCATION".to_vec(),
        _ => t.to_vec(),
    }
}

#[derive(PartialEq)]
enum TagKind {
    Outside,
    Begin,
    Inside,
}

fn parse_label(label: &[u8]) -> (TagKind, Vec<u8>) {
    if label.is_empty() || label == b"O" {
        return (TagKind::Outside, Vec::new());
    }
    if label.len() >= 2 && label[1] == b'-' {
        let t = norm_type(&label[2..]);
        return match label[0] {
            b'I' | b'L' | b'E' => (TagKind::Inside, t),
            _ => (TagKind::Begin, t),
        };
    }
    (TagKind::Begin, norm_type(label))
}

fn argmax_tag(ld: &[f32], t: usize, n_labels: usize) -> usize {
    let mut best = 0;
    let mut bestv = ld[t * n_labels];
    for k in 1..n_labels {
        let v = ld[t * n_labels + k];
        if v > bestv {
            bestv = v;
            best = k;
        }
    }
    best
}

fn ner_st(st: &mut State, text: &[u8]) -> Result<i32, String> {
    if !build_vocab(st) || st.m.ctx == 0 {
        return Ok(0);
    }
    let mctx = st.m.ctx_ptr();
    let wt = tensor(mctx, "ner.classifier.weight");
    let bt = tensor(mctx, "ner.classifier.bias");
    if wt.is_null() || bt.is_null() {
        return Ok(0);
    }
    // the head must read the backbone's width and give one score per label
    let (wn, bn) = (ne(wt), ne(bt));
    if !two_d(wt, i64::from(n_embd(st))) || ttype(bt) != g::GGML_TYPE_F32 || bn[0] != wn[1] || bn[1] != 1 {
        return Ok(0);
    }
    let Ok(n_labels) = usize::try_from(wn[1]) else { return Ok(0) };
    if n_labels < 2 || text.is_empty() {
        return Ok(0);
    }
    let Some(vocab) = st.m.vocab.as_ref() else { return Ok(0) };

    // tokenize with word tracking
    let mut ids: Vec<i32> = vec![vocab.cls];
    let mut word_text: Vec<Vec<u8>> = Vec::new();
    let mut word_first: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let ch = text[i];
        if is_space(ch) {
            i += 1;
            continue;
        }
        if is_punct(ch) {
            word_first.push(ids.len());
            word_text.push(text[i..i + 1].to_vec());
            vocab.wordpiece(&text[i..i + 1], &mut ids);
            i += 1;
            continue;
        }
        let wstart = i;
        let (w, next) = vocab.word_at(text, i);
        i = next;
        word_first.push(ids.len());
        word_text.push(text[wstart..i].to_vec()); // the original, cased text
        vocab.wordpiece(&w, &mut ids);
    }
    ids.push(vocab.sep);
    st.tok_ids = ids;

    let n_tok = st.tok_ids.len().min(256);
    if st.tok_ids.len() < 2 {
        return Ok(0);
    }
    let Some((n_embd, n_head, n_layer, eps)) = dims(st) else { return Ok(0) };
    let Some(mem) = pool_size(48 * 1024 * 1024, n_tok, n_head, n_layer, 64) else { return Ok(0) };
    let Some(pool) = Pool::new(mem) else { return Ok(0) };
    let tokens: Vec<i32> = st.tok_ids[..n_tok].to_vec();
    let types = vec![0i32; n_tok];
    let inp = Inputs { tokens: &tokens, types: &types };
    // SAFETY: the pool's live context; the logits are read before it drops.
    let logits: Vec<f32> = unsafe {
        let Some(cur) = build_backbone(st, pool.ctx(), &inp, n_embd, n_head, n_layer, eps) else { return Ok(0) };
        // classifier head: logits = W . cur + b -> [n_labels, n_tok]
        let Some(l) = nn(g::ggml_mul_mat(pool.ctx(), wt, cur)) else { return Ok(0) };
        let Some(l) = nn(g::ggml_add(pool.ctx(), l, bt)) else { return Ok(0) };
        if !compute(pool.ctx(), l) {
            return Ok(0);
        }
        std::slice::from_raw_parts((*l).data.cast::<f32>().cast_const(), n_tok * n_labels).to_vec()
    };

    // BIO decode over words (a word's tag = the argmax label at its first subword)
    st.ner_texts.clear();
    st.ner_types.clear();
    let nw = word_first.len();
    let mut wi = 0;
    while wi < nw {
        let ft = word_first[wi];
        if ft >= n_tok {
            break; // cut by the cap
        }
        let (kind, type_name) = parse_label(&ner_label(st, argmax_tag(&logits, ft, n_labels)));
        if kind == TagKind::Outside {
            wi += 1;
            continue;
        }
        let mut ent = word_text[wi].clone();
        let mut wj = wi + 1;
        while wj < nw && word_first[wj] < n_tok {
            let (k2, t2) = parse_label(&ner_label(st, argmax_tag(&logits, word_first[wj], n_labels)));
            if k2 == TagKind::Inside && t2 == type_name {
                ent.push(b' ');
                ent.extend_from_slice(&word_text[wj]);
                wj += 1;
            } else {
                break;
            }
        }
        st.ner_texts.push(ent);
        st.ner_types.push(type_name);
        wi = wj;
    }
    len_i32(st.ner_texts.len())
}

// ---------------------------------------------------------------- rerank

/// The cross-encoder relevance score of (query, doc): [CLS] q [SEP] doc [SEP] -> backbone -> the [CLS] state -> the
/// cls head. 0 without a head, or on failure.
fn rerank_st(st: &mut State, q: &[u8], d: &[u8]) -> f64 {
    if !build_vocab(st) || st.m.ctx == 0 {
        return 0.0;
    }
    let mctx = st.m.ctx_ptr();
    let wt = tensor(mctx, "cls.weight");
    if wt.is_null() {
        return 0.0;
    }
    let bt = tensor(mctx, "cls.bias");
    if !two_d(wt, i64::from(n_embd(st))) {
        return 0.0;
    }
    if !bt.is_null() {
        let (bn, wn) = (ne(bt), ne(wt));
        if ttype(bt) != g::GGML_TYPE_F32 || bn[0] != wn[1] || bn[1] != 1 {
            return 0.0;
        }
    }
    let Ok(n_out) = usize::try_from(ne(wt)[1]) else { return 0.0 };
    if n_out == 0 {
        return 0.0;
    }
    let Some(vocab) = st.m.vocab.as_ref() else { return 0.0 };
    let mut ids: Vec<i32> = vec![vocab.cls];
    let mut seg: Vec<i32> = vec![0];
    let add = |text: &[u8], s: i32, ids: &mut Vec<i32>, seg: &mut Vec<i32>| {
        let mut i = 0;
        while i < text.len() {
            let ch = text[i];
            if is_space(ch) {
                i += 1;
                continue;
            }
            let before = ids.len();
            if is_punct(ch) {
                vocab.wordpiece(&text[i..i + 1], ids);
                i += 1;
            } else {
                let (w, next) = vocab.word_at(text, i);
                i = next;
                vocab.wordpiece(&w, ids);
            }
            for _ in before..ids.len() {
                seg.push(s);
            }
        }
    };
    add(q, 0, &mut ids, &mut seg);
    ids.push(vocab.sep);
    seg.push(0);
    add(d, 1, &mut ids, &mut seg);
    ids.push(vocab.sep);
    seg.push(1);
    st.tok_ids = ids;
    st.seg = seg;

    let n_tok = st.tok_ids.len().min(256);
    if st.tok_ids.len() < 3 {
        return 0.0;
    }
    let Some((n_embd, n_head, n_layer, eps)) = dims(st) else { return 0.0 };
    let Some(mem) = pool_size(96 * 1024 * 1024, n_tok, n_head, n_layer, 24) else { return 0.0 };
    let Some(pool) = Pool::new(mem) else { return 0.0 };
    let tokens: Vec<i32> = st.tok_ids[..n_tok].to_vec();
    let types: Vec<i32> = st.seg[..n_tok].to_vec();
    let inp = Inputs { tokens: &tokens, types: &types };
    let Some(emb_n) = i64_of(n_embd) else { return 0.0 };
    // SAFETY: the pool's live context; the score is read before it drops.
    unsafe {
        let Some(cur) = build_backbone(st, pool.ctx(), &inp, n_embd, n_head, n_layer, eps) else { return 0.0 };
        // the [CLS] state = token 0 = the first n_embd contiguous floats -> the cls head
        let Some(cls_h) = nn(g::ggml_view_1d(pool.ctx(), cur, emb_n, 0)) else { return 0.0 };
        let Some(mut score) = nn(g::ggml_mul_mat(pool.ctx(), wt, cls_h)) else { return 0.0 };
        if !bt.is_null() {
            let Some(s2) = nn(g::ggml_add(pool.ctx(), score, bt)) else { return 0.0 };
            score = s2;
        }
        if !compute(pool.ctx(), score) {
            return 0.0;
        }
        f64::from(*(*score).data.cast::<f32>().add(n_out - 1))
    }
}

// ---------------------------------------------------------------- the 29 names

/// stzengineneuralmodelload(cPath) -> 1 when the model is loaded, else 0 (modelloadstatus says why). A shut model is
/// never read, and the model in place stays as it was. The ordinary load replaces the DEFAULT model: a slot in place is
/// put back first (part E's).
pub fn model_load(path: &[u8]) -> i32 {
    let shut = !ledger::allowed(path);
    state().load_shut = shut;
    if shut {
        return 0;
    }
    ledger::clear_slot_file();
    hook_slot_select_none();
    let r = load_in(&mut state(), path);
    if r == 1 {
        ledger::set_slot_file(path);
    }
    r
}

/// stzengineneuralmodelloadstatus() -> why the last load was refused: 0 ok, -1 unreadable, -2 digest mismatch, -3 no
/// recorded digest, -4 shut by an advisory, -5 not enough memory (the load itself is then refused)
pub fn model_load_status() -> i32 {
    let st = state();
    if st.load_shut { -4 } else { st.load_status }
}

/// stzengineneuralmodelfree() -> 1
pub fn model_free_name() -> i32 {
    ledger::clear_slot_file();
    hook_slot_select_none();
    hook_gen_release();
    free_in(&mut state());
    1
}

/// stzengineneuralmodelloaded() -> 1 when a model is in place
pub fn model_loaded() -> i32 {
    i32::from(state().m.gguf != 0)
}

/// stzengineneuralmodelarch() -> general.architecture, "" when none
pub fn model_arch() -> Vec<u8> {
    let st = state();
    st.m.meta.as_ref().and_then(|m| m.str(c"general.architecture")).map(|s| s.to_bytes().to_vec()).unwrap_or_default()
}

pub fn model_n_embd() -> i32 {
    n_embd(&state())
}

pub fn model_n_layers() -> i32 {
    n_layers(&state())
}

pub fn model_n_heads() -> i32 {
    n_heads(&state())
}

pub fn model_n_ctx() -> i32 {
    n_ctx(&state())
}

/// The length of tokenizer.ggml.tokens.
pub fn model_n_vocab() -> i32 {
    let st = state();
    let Some(meta) = st.m.meta.as_ref() else { return 0 };
    meta.arr_n(meta.find(c"tokenizer.ggml.tokens"), gr::T_STR).map_or(0, |n| i32::try_from(n).unwrap_or(i32::MAX))
}

pub fn model_n_tensors() -> i32 {
    let st = state();
    if st.m.gguf == 0 {
        return 0;
    }
    // SAFETY: the live GGUF context of the model in place.
    i32::try_from(unsafe { g::gguf_get_n_tensors(st.m.gguf_ptr()) }).unwrap_or(i32::MAX)
}

pub fn model_kv_count() -> i32 {
    let st = state();
    if st.m.gguf == 0 {
        return 0;
    }
    // SAFETY: as above.
    i32::try_from(unsafe { g::gguf_get_n_kv(st.m.gguf_ptr()) }).unwrap_or(i32::MAX)
}

/// stzengineneuralmodelkey(i) -> the i-th key's name, "" outside
pub fn model_key(i: i32) -> Vec<u8> {
    let st = state();
    if st.m.gguf == 0 || i < 0 {
        return Vec::new();
    }
    let g = st.m.gguf_ptr();
    // SAFETY: the live GGUF context; the index is checked against its count before gguf_get_key reads it.
    unsafe {
        if i64::from(i) >= g::gguf_get_n_kv(g) {
            return Vec::new();
        }
        cbytes(g::gguf_get_key(g, i64::from(i)))
    }
}

/// stzengineneuralmodelkeytype(i) -> the i-th value's GGUF type (9 for an array), -1 outside or with no model
pub fn model_key_type(i: i32) -> i32 {
    let st = state();
    st.m.meta.as_ref().map_or(-1, |m| m.kind_of(i64::from(i)))
}

/// stzengineneuralmodeltensorname(i) -> the i-th tensor's name, "" outside
pub fn model_tensor_name(i: i32) -> Vec<u8> {
    let st = state();
    if st.m.gguf == 0 || i < 0 {
        return Vec::new();
    }
    let g = st.m.gguf_ptr();
    // SAFETY: as model_key.
    unsafe {
        if i64::from(i) >= g::gguf_get_n_tensors(g) {
            return Vec::new();
        }
        cbytes(g::gguf_get_tensor_name(g, i64::from(i)))
    }
}

/// stzengineneuralvocabtoken(i) -> the vocabulary's i-th token, "" outside
pub fn vocab_token(i: i32) -> Vec<u8> {
    let st = state();
    let Some(meta) = st.m.meta.as_ref() else { return Vec::new() };
    let Ok(k) = usize::try_from(i) else { return Vec::new() };
    meta.arr_str(meta.find(c"tokenizer.ggml.tokens"), k).map(|s| s.to_bytes().to_vec()).unwrap_or_default()
}

/// stzengineneuraltokenize(cText) -> the token count, [CLS] and [SEP] included (0 for the empty text)
pub fn tokenize(text: &[u8]) -> Result<i32, String> {
    neural_tokenize(text)
}

/// stzengineneuraltokenat(i) -> the i-th id of the last tokenization, -1 outside
pub fn token_at(i: i32) -> i32 {
    neural_token_at(i)
}

/// stzengineneuralembed(cText) -> the embedding's dimension, 0 on failure: the seam every embedding comes through. A
/// run writes its record first; a shut model does not run.
pub fn embed(text: &[u8]) -> i32 {
    if !ledger::ran_slot("embed", text.len()) {
        return 0;
    }
    let route = *EMBED_ROUTE.lock().unwrap_or_else(PoisonError::into_inner);
    match route {
        Some(f) => f(text),
        None => embed_cpu_route(text),
    }
}

/// stzengineneuralembedat(i) -> the i-th value of the last embedding, 0 outside
pub fn embed_at(i: i32) -> f64 {
    let st = state();
    usize::try_from(i).ok().and_then(|k| st.emb.get(k)).map_or(0.0, |&v| f64::from(v))
}

/// stzengineneuralembedtokens(cText) -> the token count of the forward pass (its raw per-token states kept), 0 on
/// failure
pub fn embed_tokens(text: &[u8]) -> Result<i32, String> {
    if !ledger::ran_slot("embed-tokens", text.len()) {
        return Ok(0);
    }
    let mut st = state();
    if !forward_tokens(&mut st, text) {
        return Ok(0);
    }
    len_i32(st.tok_emb_ntok)
}

/// stzengineneuraltokendim() -> the width of the kept per-token states, 0 when none
pub fn token_dim() -> i32 {
    i32::try_from(state().tok_emb_ndim).unwrap_or(0)
}

/// stzengineneuraltokenvalue(t, d) -> token t's state at dimension d, 0 outside
pub fn token_value(t: i32, d: i32) -> f64 {
    let st = state();
    let (Ok(t), Ok(d)) = (usize::try_from(t), usize::try_from(d)) else { return 0.0 };
    if t >= st.tok_emb_ntok || d >= st.tok_emb_ndim {
        return 0.0;
    }
    f64::from(st.tok_emb[t * st.tok_emb_ndim + d])
}

/// stzengineneuralmodelhasner() -> 1 when the model carries a token-classification head
pub fn model_has_ner() -> i32 {
    let st = state();
    if st.m.ctx == 0 {
        return 0;
    }
    i32::from(!tensor(st.m.ctx_ptr(), "ner.classifier.weight").is_null())
}

/// stzengineneuralner(cText) -> the entity count, 0 without a head or on failure
pub fn ner(text: &[u8]) -> Result<i32, String> {
    if !ledger::ran_slot("ner", text.len()) {
        return Ok(0);
    }
    ner_st(&mut state(), text)
}

fn ner_item(i: i32, which: fn(&State) -> &Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    if i < 0 {
        return Err(format!("the index {i} is below 0 (the Zig's @intCast stops the host there)"));
    }
    let st = state();
    Ok(usize::try_from(i).ok().and_then(|k| which(&st).get(k).cloned()).unwrap_or_default())
}

/// stzengineneuralnertext(i) -> the i-th entity's text, "" past the last
pub fn ner_text(i: i32) -> Result<Vec<u8>, String> {
    ner_item(i, |st| &st.ner_texts)
}

/// stzengineneuralnertype(i) -> the i-th entity's type (PERSON, ORGANIZATION, LOCATION, MISC, ...), "" past the last
pub fn ner_type(i: i32) -> Result<Vec<u8>, String> {
    ner_item(i, |st| &st.ner_types)
}

/// stzengineneuralmodelhasreranker() -> 1 when the model carries a cross-encoder head
pub fn model_has_reranker() -> i32 {
    let st = state();
    if st.m.ctx == 0 {
        return 0;
    }
    i32::from(!tensor(st.m.ctx_ptr(), "cls.weight").is_null())
}

/// stzengineneuralrerank(cQuery, cDoc) -> the relevance score, higher more relevant; 0 without a head
pub fn rerank(q: &[u8], d: &[u8]) -> f64 {
    if !ledger::ran_slot("rerank", q.len() + d.len()) {
        return 0.0;
    }
    rerank_st(&mut state(), q, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(tokens: &[&str], classic: bool) -> Vocab {
        let map = tokens.iter().enumerate().map(|(i, t)| (t.as_bytes().to_vec(), i32::try_from(i).unwrap())).collect();
        Vocab { map, cls: 1, sep: 2, unk: 3, cased: false, wp_classic: classic, unigram: false, scores: Vec::new() }
    }

    #[test]
    fn classic_wordpiece_as_the_fixture_reference() {
        // tiny_bert.gguf's vocabulary and two of its reference tokenizations (bert_parity_expected.ring)
        let v = vocab(
            &[
                "[PAD]", "[CLS]", "[SEP]", "[UNK]", "the", "cat", "sat", "on", "mat", "dog", "ran", "fast", "hello", "world",
                "a", "big", "red", "sun", "##s", "##ing", ".", ",", "run", "walk",
            ],
            true,
        );
        let mut out = Vec::new();
        v.tokenize_into(b"the dog runs fast", &mut out);
        assert_eq!(out, vec![1, 4, 9, 22, 18, 11, 2]);
        out.clear();
        v.tokenize_into(b"The ZEBRA ran", &mut out);
        assert_eq!(out, vec![1, 4, 3, 10, 2]);
    }

    #[test]
    fn metaspace_words_begin_with_the_metaspace() {
        let v = vocab(&["[PAD]", "[CLS]", "[SEP]", "[UNK]", "\u{2581}hello", "\u{2581}world", "\u{2581},", "s"], false);
        let mut out = Vec::new();
        v.tokenize_into(b"Hello, worlds", &mut out);
        assert_eq!(out, vec![1, 4, 6, 5, 7, 2]);
    }

    #[test]
    fn labels_parse_as_bio() {
        assert!(parse_label(b"O").0 == TagKind::Outside);
        let (k, t) = parse_label(b"B-PER");
        assert!(k == TagKind::Begin && t == b"PERSON");
        let (k, t) = parse_label(b"I-LOC");
        assert!(k == TagKind::Inside && t == b"LOCATION");
        let (k, t) = parse_label(b"MISC");
        assert!(k == TagKind::Begin && t == b"MISC");
    }
}
