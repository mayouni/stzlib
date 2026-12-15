//! Part D's state: neural_gen.zig's file-level variables, as one struct behind one lock.
//!
//! `GenState` is the Zig's GenSlot (neural_gen.zig lines 1856-1884): everything that belongs to the model in place --
//! its prompt cache, its tokenizer maps, its decoder contract's verdict, its last logits. Part E's drafter and model
//! slots hold another model's GenState aside and exchange it with the one in place (`Gen::swap_state`), as the Zig's
//! swapGen does, so each model keeps its own tokenizer and cache. The conv cache (cvctx, cv, cv_cap, cv_shape) is the
//! LFM3 decoder's, which part E fills; it lives here so that one swap moves everything.
//!
//! `Gen` is the rest: the session's globals (the stream, the grammar's counters, the termination aids, the window, the
//! threads, the texts answered) and the GenState in place. One static Mutex holds it (`lock`); a poisoned lock is
//! taken back. Every function of part D that parts E and H call takes the guard's target (`&mut Gen` or `&mut
//! GenState`) and never locks, so a caller holding the guard can call them in any order.

use crate::ggml_mem::Pool;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, DefaultHasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// A CONTROL (type 3) or USER-DEFINED (type 4) token, matched literally when encoding. `hidden`: a control token never
/// appears in decoded text; a user-defined one (<think>, <tool_call>) is still shown, as llama.cpp does.
#[derive(Clone)]
pub struct Special {
    pub(crate) s: Vec<u8>,
    pub(crate) id: i32,
    pub(crate) hidden: bool,
}

/// A tokenizer map: a string to an id or a rank, hashed the same way in every process (SipHash with fixed keys).
pub type Map = HashMap<Vec<u8>, i32, BuildHasherDefault<DefaultHasher>>;

/// The state that belongs to the model in place (the Zig's GenSlot), with the Zig's initial values.
pub struct GenState {
    // the KV cache: per layer, K as [hd, cap, n_kv] and V transposed as [cap, hd, n_kv], tensors of `kvctx`
    pub(crate) kvctx: Option<Pool>,
    /// tensor addresses in kvctx (a raw pointer is not Send, and this sits in a static Mutex)
    pub(crate) kt: Vec<usize>,
    pub(crate) vt: Vec<usize>,
    pub(crate) cap: usize,
    /// n_kv, hd of the allocated cache
    pub(crate) kv_shape: [usize; 2],
    pub(crate) n_past: usize,
    /// the token ids the cache holds, in order (-1: a picture's row); see decoder::prefix_keep
    pub(crate) kv_ids: Vec<i32>,
    /// the caller whose reads wrote the rows the cache holds; it travels with the cache (RADAR-INFERENCECHANNEL-01)
    pub(crate) kv_caller: u64,
    /// a row the cache holds was computed by the GPU hook (or its scalar fallback)
    pub(crate) kv_gpu: bool,
    // the LFM3 conv cache (part E's)
    pub(crate) cvctx: Option<Pool>,
    pub(crate) cv: Vec<usize>,
    pub(crate) cv_cap: usize,
    pub(crate) cv_shape: [usize; 2],
    /// the text is cut by the LLAMA3 pattern (tokenizer.ggml.pre = "lfm2")
    pub(crate) pre_llama3: bool,
    /// the last position's logits after the latest forward
    pub(crate) logits: Vec<f32>,
    // the tokenizer, built once per model generation
    pub(crate) bpe_built: bool,
    pub(crate) bpe_gen: usize,
    /// token string -> id (a string that appears twice keeps its LAST id, as the Zig's put does)
    pub(crate) tok_map: Map,
    /// "left right" -> rank (a merge that appears twice keeps its LAST rank)
    pub(crate) merge_map: Map,
    /// the vocabulary's strings, copied when the tokenizer is built (the Zig reads them from the GGUF at each decode)
    pub(crate) tokens: Vec<Vec<u8>>,
    pub(crate) n_vocab: usize,
    pub(crate) bos: i32,
    pub(crate) eos: i32,
    pub(crate) add_bos: bool,
    pub(crate) specials: Vec<Special>,
    /// end-of-generation ids (eos, <|im_end|>, <|endoftext|>, <turn|>)
    pub(crate) eog: Vec<i32>,
    /// the model tokenizes SPM-style (tokenizer.ggml.model = "gemma4")
    pub(crate) spm: bool,
    // the decoder's contract, checked once per model generation (SECURITY-MODELDATA-01b)
    pub(crate) dc_gen: usize,
    pub(crate) dc_ok: bool,
    /// the rows of the token table: every id fed to the graph must be one of them
    pub(crate) dc_rows: i64,
}

impl GenState {
    /// The Zig's GenSlot{} values.
    pub const fn new() -> GenState {
        GenState {
            kvctx: None,
            kt: Vec::new(),
            vt: Vec::new(),
            cap: 0,
            kv_shape: [0, 0],
            n_past: 0,
            kv_ids: Vec::new(),
            kv_caller: 0,
            kv_gpu: false,
            cvctx: None,
            cv: Vec::new(),
            cv_cap: 0,
            cv_shape: [0, 0],
            pre_llama3: false,
            logits: Vec::new(),
            bpe_built: false,
            bpe_gen: 0,
            tok_map: HashMap::with_hasher(BuildHasherDefault::new()),
            merge_map: HashMap::with_hasher(BuildHasherDefault::new()),
            tokens: Vec::new(),
            n_vocab: 0,
            bos: -1,
            eos: -1,
            add_bos: false,
            specials: Vec::new(),
            eog: Vec::new(),
            spm: false,
            dc_gen: usize::MAX,
            dc_ok: false,
            dc_rows: 0,
        }
    }
}

impl Default for GenState {
    fn default() -> Self {
        GenState::new()
    }
}

/// Xoshiro256++ seeded through SplitMix64: Zig's std.Random.DefaultPrng (lib/std/Random/Xoshiro256.zig, Zig 0.15.2),
/// so a seed draws the same numbers in both libraries.
#[derive(Clone, Copy)]
pub struct Prng {
    s: [u64; 4],
}

impl Prng {
    /// Xoshiro256.init(seed): four outputs of SplitMix64 from the seed.
    pub fn new(seed: u64) -> Prng {
        let mut sm = seed;
        let mut next = || {
            sm = sm.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Prng { s: [next(), next(), next(), next()] }
    }

    /// Xoshiro256.next.
    pub fn next_u64(&mut self) -> u64 {
        let r = self.s[0].wrapping_add(self.s[3]).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }

    /// Random.int(u32): the four low bytes of one output (Xoshiro256.fill writes an output's bytes little-endian).
    fn next_u32(&mut self) -> u32 {
        u32::try_from(self.next_u64() & 0xFFFF_FFFF).expect("masked to 32 bits")
    }

    /// Random.float(f32): 23 random bits for the mantissa, the leading zeros of the rest for the exponent, more bits
    /// drawn when all 41 are zero -- the Zig's algorithm, value for value.
    pub fn float_f32(&mut self) -> f32 {
        let rand = self.next_u64();
        let mut rand_lz = rand.leading_zeros();
        if rand_lz >= 41 {
            rand_lz = 41 + self.next_u64().leading_zeros();
            if rand_lz == 41 + 64 {
                rand_lz += (self.next_u32() | 0x7FF).leading_zeros();
            }
        }
        let mantissa = u32::try_from(rand & 0x7F_FFFF).expect("masked to 23 bits");
        let exponent = (126 - rand_lz) << 23;
        f32::from_bits(exponent | mantissa)
    }
}

/// Part D's whole state: the session's globals and the GenState in place.
pub struct Gen {
    /// the state of the model in place
    pub(crate) st: GenState,
    /// THREADS: a one-token step is bound by memory (4 were measured enough); a pass over several tokens by compute
    pub(crate) threads_one: i32,
    pub(crate) threads_many: i32,
    /// a fresh prompt keeps what the cache already holds of it (part E's setter; on by default)
    pub(crate) prefix_reuse: bool,
    /// tokens of the last fresh prompt the cache already held
    pub(crate) reused: usize,
    /// rows of logits a forward computes: 1, or k+1 for speculative decoding's verification (part E)
    pub(crate) rows_out: usize,
    /// the best token of each of those rows (filled only when there are several)
    pub(crate) row_best: Vec<i32>,
    /// the pool the last forward pass asked for, in bytes
    pub(crate) last_pool_bytes: usize,
    /// where the last decoder forward's time went, in ms: the shape pass, the pool allocation, the second build, the
    /// compute, the cache's record of the ids, the logits read back
    pub(crate) phase: [f64; 6],
    /// the sampler's draws, seeded at each start
    pub(crate) prng: Prng,
    // grammar-constrained decoding
    pub(crate) gram_on: bool,
    /// candidates refused across this generation
    pub(crate) gram_masked: usize,
    /// candidates judged across this generation
    pub(crate) gram_seen: usize,
    pub(crate) gram_steps: usize,
    /// the grammar admitted NO token at some step
    pub(crate) gram_stalled: bool,
    /// every token's decoded bytes, once per model generation
    pub(crate) piece_buf: Vec<u8>,
    pub(crate) piece_off: Vec<u32>,
    pub(crate) pieces_gen: usize,
    pub(crate) pieces_ready: bool,
    // the stream session
    pub(crate) stream_active: bool,
    pub(crate) stream_max: usize,
    pub(crate) stream_n: usize,
    pub(crate) stream_temp: f32,
    pub(crate) stream_topp: f32,
    pub(crate) stream_topk: i32,
    /// the last token's decoded text (the Zig's g_chunk without its terminating zero byte)
    pub(crate) chunk: Vec<u8>,
    /// the last generation's text (the Zig's g_gen_text without its terminating zero byte)
    pub(crate) gen_text: Vec<u8>,
    // the termination aids
    pub(crate) rep_penalty: f32,
    pub(crate) rep_last_n: usize,
    pub(crate) stop_repeat: usize,
    pub(crate) end_bias: f32,
    pub(crate) stopped_on_repeat: bool,
    /// tokens THIS generation has produced
    pub(crate) hist: Vec<i32>,
    /// scratch: one flag per vocabulary id
    pub(crate) seen: Vec<u8>,
    pub(crate) line_cur: Vec<u8>,
    pub(crate) line_prev: Vec<u8>,
    pub(crate) line_run: usize,
    pub(crate) line_hashes: Vec<u64>,
    /// a stream started with a document model's segments shows its control tokens (part H)
    pub(crate) show_controls: bool,
    // the prompt window
    pub(crate) last_error: i32,
    pub(crate) truncated: bool,
    /// 0 = the model's own trained context
    pub(crate) ctx_limit: usize,
    pub(crate) last_prompt_tokens: usize,
    /// the ids the last tokenizer probe produced
    pub(crate) probe_ids: Vec<i32>,
}

impl Gen {
    const fn new() -> Gen {
        Gen {
            st: GenState::new(),
            threads_one: 4,
            threads_many: 4,
            prefix_reuse: true,
            reused: 0,
            rows_out: 1,
            row_best: Vec::new(),
            last_pool_bytes: 0,
            phase: [0.0; 6],
            prng: Prng { s: [0; 4] },
            gram_on: false,
            gram_masked: 0,
            gram_seen: 0,
            gram_steps: 0,
            gram_stalled: false,
            piece_buf: Vec::new(),
            piece_off: Vec::new(),
            pieces_gen: 0,
            pieces_ready: false,
            stream_active: false,
            stream_max: 0,
            stream_n: 0,
            stream_temp: 0.0,
            stream_topp: 1.0,
            stream_topk: 0,
            chunk: Vec::new(),
            gen_text: Vec::new(),
            rep_penalty: 1.0,
            rep_last_n: 64,
            stop_repeat: 0,
            end_bias: 0.0,
            stopped_on_repeat: false,
            hist: Vec::new(),
            seen: Vec::new(),
            line_cur: Vec::new(),
            line_prev: Vec::new(),
            line_run: 0,
            line_hashes: Vec::new(),
            show_controls: false,
            last_error: 0,
            truncated: false,
            ctx_limit: 0,
            last_prompt_tokens: 0,
            probe_ids: Vec::new(),
        }
    }

    /// The Zig's swapGen: exchange the state in place with the one held aside; two swaps restore both.
    pub fn swap_state(&mut self, other: &mut GenState) {
        std::mem::swap(&mut self.st, other);
    }
}

static GEN: Mutex<Gen> = Mutex::new(Gen::new());

/// Part D's state, locked; a poisoned lock is taken back (a refused call leaves the state as a Zig call that ended
/// there would, and the next call starts from it).
pub fn lock() -> MutexGuard<'static, Gen> {
    GEN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SplitMix64 from 0: its published first output (0xe220a8397b1dcdaf), which Xoshiro256.init(0) takes as s[0].
    #[test]
    fn the_seed_expands_as_splitmix64() {
        let p = Prng::new(0);
        assert_eq!(p.s[0], 0xe220_a839_7b1d_cdaf);
    }
}
