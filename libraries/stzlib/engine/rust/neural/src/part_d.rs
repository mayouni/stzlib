//! NEURAL-SPLIT-01 part D: generation I -- the KV cache, the decoder graph, sampling, grammar-constrained decoding
//! (through part B's GBNF machine), the stream session, the prompt window, termination, and the probabilities of
//! chosen tokens. Ported from neural_gen.zig (lines 1-1563 and 1705-1837, and the tokenizer probe, lines 3496-3517)
//! and the bridge functions of ring_bridge_neural.zig that call them, at stzlib 9f08c4dec.
//!
//! The modules: `state` (the Zig's file-level variables: GenState, the model's, swapped by part E; Gen, the session's),
//! `meta` (the model in place, read through part C), `bpe` (the tokenizer), `decoder` (the KV cache, the contract, the
//! graph, the forward pass), `sampler` (sampling, the grammar's masking, the termination aids), `session` (the
//! generator's detection, the window, the stream, the blocking generations, the logits, the probe) and `hooks` (what
//! part D asks of part E: the Gemma 4 and LFM3 decoders and the LLAMA3 cut). Parts E and H call the public functions
//! of these modules with the guard of `state::lock()`.
//!
//! The 29 natives below are written by hand (each `part_d::<name>!` in seam.decl), as part B's list-answering native
//! is: each reads and checks its arguments through the seam first, then, for the three that run a model (generate,
//! generatext, prefilllogits), writes the run's record in part A0's ledger (`ran_slot`: a model shut by an advisory
//! answers "" or 0 and does not run), then takes part D's lock once.
//!
//! Differences from the Zig column, each by rule (no host stop, no text cut, a value a parameter cannot hold refused):
//! * an argument is read as the seam reads it: a number for a text, a text for a number, a fraction or a value past 32
//!   bits for an integer parameter (nMaxNew, nTopK, nSeed, nTokenId, the thread counts, the limits), and a wrong
//!   count of arguments, are refused naming the native, where the Zig reads them through Ring's API (@intFromFloat
//!   truncates a fraction, and stops the host past i32); and the arguments are read before the run's record is
//!   written, where the Zig bridge writes it first;
//! * gentokenat(i) with i negative stops the Zig host (@intCast before the test): refused here;
//! * texts are answered whole: a generated text, a probe's text and a chunk holding a zero byte end there in the Zig
//!   (C strings), and the grammar's refusal sentence is read through 512 bytes in the Zig;
//! * memory: the KV cache and the forward pass's pool are allocated fallibly (part A1's Pool), so memory the Zig's
//!   ggml_init would stop the host for fails the pass (last error 3); the shape pass's 64 MB buffer is kept for the
//!   process;
//! * Gemma 4 and LFM3, and a model cut by the LLAMA3 pattern, run through part E's code (hooks.rs);
//! * the vocabulary's strings are copied when the tokenizer is built (the Zig reads them from the GGUF at each decode).

pub mod bpe;
pub mod decoder;
#[cfg(test)]
mod difftest;
pub mod hooks;
pub mod meta;
pub mod sampler;
pub mod session;
pub mod state;

use crate::ledger;
use crate::lists::{Reply, native};
use state::lock;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// A native written by hand: `body` reads the arguments through `Args` and answers.
macro_rules! part_d_native {
    ($(#[$doc:meta])* $f:ident, $name:literal, |$a:ident| $body:block) => {
        $(#[$doc])*
        ///
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $f(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: as this function's contract says.
            unsafe { native($name, args, argc, out, |$a: &Args| -> Result<Reply, Refusal> { $body }) }
        }
    };
}

fn int(x: i32) -> Result<Reply, Refusal> {
    Ok(Reply::Value(Answer::Int(i64::from(x))))
}

fn num(x: f64) -> Result<Reply, Refusal> {
    Ok(Reply::Value(Answer::Num(x)))
}

fn text(t: Vec<u8>) -> Result<Reply, Refusal> {
    Ok(Reply::Value(Answer::Text(t)))
}

// ---- the grammar (ring_NeuralSetGrammar ... ring_NeuralGrammarRefusal) -------------------------------------------------

part_d_native!(
    /// stzengineneuralsetgrammar(cGrammar) -> 0 installed for the generations that follow; part B's refusal code (its
    /// sentence in stzengineneuralgrammarrefusal); -100 with no tokenizer to mask over (no model, or no vocabulary).
    /// An empty text clears the grammar and answers 0.
    neuralsetgrammar,
    "stzengineneuralsetgrammar",
    |a| {
        a.expect(1)?;
        let t = a.bytes(1)?;
        int(session::set_grammar(&mut lock(), t))
    }
);

part_d_native!(
    /// stzengineneuralcleargrammar() -> 1
    neuralcleargrammar,
    "stzengineneuralcleargrammar",
    |a| {
        a.expect(0)?;
        session::clear_grammar(&mut lock());
        int(1)
    }
);

part_d_native!(
    /// stzengineneuralgrammaractive() -> 1 while a grammar constrains generation
    neuralgrammaractive,
    "stzengineneuralgrammaractive",
    |a| {
        a.expect(0)?;
        int(i32::from(lock().gram_on))
    }
);

part_d_native!(
    /// stzengineneuralgrammarmasked() -> candidates the grammar refused during the last generation (at most 2e9)
    neuralgrammarmasked,
    "stzengineneuralgrammarmasked",
    |a| {
        a.expect(0)?;
        int(i32::try_from(lock().gram_masked.min(2_000_000_000)).expect("capped"))
    }
);

part_d_native!(
    /// stzengineneuralgrammarjudged() -> candidates the grammar judged during the last generation (at most 2e9)
    neuralgrammarjudged,
    "stzengineneuralgrammarjudged",
    |a| {
        a.expect(0)?;
        int(i32::try_from(lock().gram_seen.min(2_000_000_000)).expect("capped"))
    }
);

part_d_native!(
    /// stzengineneuralgrammarsteps() -> tokens the grammar's machine moved through during the last generation
    neuralgrammarsteps,
    "stzengineneuralgrammarsteps",
    |a| {
        a.expect(0)?;
        int(i32::try_from(lock().gram_steps).expect("the steps fit a c_int (the Zig's @intCast)"))
    }
);

part_d_native!(
    /// stzengineneuralgrammarstalled() -> 1 when some step had NO legal token: the generation stopped there
    neuralgrammarstalled,
    "stzengineneuralgrammarstalled",
    |a| {
        a.expect(0)?;
        int(i32::from(lock().gram_stalled))
    }
);

part_d_native!(
    /// stzengineneuralgrammarcomplete() -> 1 when the grammar is SATISFIED where generation stopped (0 with none on)
    neuralgrammarcomplete,
    "stzengineneuralgrammarcomplete",
    |a| {
        a.expect(0)?;
        int(session::grammar_complete(&lock()))
    }
);

part_d_native!(
    /// stzengineneuralgrammarrefusal() -> the sentence of the machine's last refusal, whole ("" when none)
    neuralgrammarrefusal,
    "stzengineneuralgrammarrefusal",
    |a| {
        a.expect(0)?;
        let _g = lock();
        text(crate::grammar::machine().last_refusal())
    }
);

// ---- the generator and generation ---------------------------------------------------------------------------------------

part_d_native!(
    /// stzengineneuralhasgenerator() -> 1 when the model in place is a decoder this library runs
    neuralhasgenerator,
    "stzengineneuralhasgenerator",
    |a| {
        a.expect(0)?;
        let _g = lock();
        int(session::has_generator())
    }
);

part_d_native!(
    /// stzengineneuralgenerate(cPrompt, nMaxNew) -> the generated text (greedy); "" when it did not start (see
    /// stzengineneuralgenlasterror) or the model is shut by an advisory
    neuralgenerate,
    "stzengineneuralgenerate",
    |a| {
        a.expect(2)?;
        let prompt = a.bytes(1)?;
        let max_new = a.i32(2)?;
        if !ledger::ran_slot("generate", prompt.len()) {
            return text(Vec::new());
        }
        let mut g = lock();
        let n = session::generate(&mut g, prompt, max_new);
        text(if n < 0 { Vec::new() } else { g.gen_text.clone() })
    }
);

part_d_native!(
    /// stzengineneuralgensetthreads(nOneToken, nManyTokens) -> 1: the decoder's threads for a one-token step and for a
    /// pass over several tokens, each clamped to 1..64 (4 and 4 until set)
    neuralgensetthreads,
    "stzengineneuralgensetthreads",
    |a| {
        a.expect(2)?;
        let one = a.i32(1)?;
        let many = a.i32(2)?;
        session::set_threads(&mut lock(), one, many);
        int(1)
    }
);

part_d_native!(
    /// stzengineneuralgentokenize(cText) -> the count of ids the generator's tokenizer makes of the text (0 with no
    /// tokenizer); the ids through stzengineneuralgentokenat
    neuralgentokenize,
    "stzengineneuralgentokenize",
    |a| {
        a.expect(1)?;
        let t = a.bytes(1)?;
        int(session::tokenize(&mut lock(), t))
    }
);

part_d_native!(
    /// stzengineneuralgentokenat(nIndex) -> the probe's id at that 0-based index, -1 past its end; a negative index is
    /// refused
    neuralgentokenat,
    "stzengineneuralgentokenat",
    |a| {
        a.expect(1)?;
        let i = a.i32(1)?;
        if i < 0 {
            return Err(a.refuse(format!("argument 1 is {i}, and a token's index is not negative")));
        }
        int(session::token_at(&lock(), i))
    }
);

part_d_native!(
    /// stzengineneuralgenprobetext() -> the text of the ids stzengineneuralgentokenize last produced, decoded as
    /// generation decodes them (a round trip)
    neuralgenprobetext,
    "stzengineneuralgenprobetext",
    |a| {
        a.expect(0)?;
        text(session::probe_text(&mut lock()))
    }
);

part_d_native!(
    /// stzengineneuralgeneratext(cPrompt, nMaxNew, nTemp, nTopP, nTopK, nSeed) -> the generated text; temperature 0 is
    /// greedy; "" when it did not start or the model is shut
    neuralgeneratext,
    "stzengineneuralgeneratext",
    |a| {
        a.expect(6)?;
        let prompt = a.bytes(1)?;
        let max_new = a.i32(2)?;
        let temp = a.f64(3)?;
        let top_p = a.f64(4)?;
        let top_k = a.i32(5)?;
        let seed = a.i32(6)?;
        if !ledger::ran_slot("generate", prompt.len()) {
            return text(Vec::new());
        }
        let mut g = lock();
        let n = session::generate_xt(&mut g, prompt, max_new, temp, top_p, top_k, seed);
        text(if n < 0 { Vec::new() } else { g.gen_text.clone() })
    }
);

part_d_native!(
    /// stzengineneuralgencontextwindow() -> tokens the loaded generator can hold (0 if none)
    neuralgencontextwindow,
    "stzengineneuralgencontextwindow",
    |a| {
        a.expect(0)?;
        int(session::gen_context_window(&lock()))
    }
);

part_d_native!(
    /// stzengineneuralgensetcontextlimit(n) -> the window now in force (0 or less restores the trained context)
    neuralgensetcontextlimit,
    "stzengineneuralgensetcontextlimit",
    |a| {
        a.expect(1)?;
        let n = a.i32(1)?;
        int(session::set_context_limit(&mut lock(), n))
    }
);

part_d_native!(
    /// stzengineneuralgenlasterror() -> 0 none, 1 no generator, 2 the prompt does not fit the window, 3 a forward pass
    /// failed
    neuralgenlasterror,
    "stzengineneuralgenlasterror",
    |a| {
        a.expect(0)?;
        int(lock().last_error)
    }
);

part_d_native!(
    /// stzengineneuralgentruncated() -> 1 when the last generation stopped because the window filled
    neuralgentruncated,
    "stzengineneuralgentruncated",
    |a| {
        a.expect(0)?;
        int(i32::from(lock().truncated))
    }
);

part_d_native!(
    /// stzengineneuralgenprompttokens() -> tokens in the last prompt handed to a start (BOS included on a fresh one)
    neuralgenprompttokens,
    "stzengineneuralgenprompttokens",
    |a| {
        a.expect(0)?;
        int(i32::try_from(lock().last_prompt_tokens.min(2_000_000_000)).expect("capped"))
    }
);

part_d_native!(
    /// stzengineneuralgenlastpool() -> bytes the last forward pass's graph needed (0 before any)
    neuralgenlastpool,
    "stzengineneuralgenlastpool",
    |a| {
        a.expect(0)?;
        num(session::last_pool_bytes(&lock()))
    }
);

part_d_native!(
    /// stzengineneuralgenstepphases() -> [ shape pass, pool allocation, build, compute, cache record, logits read ] ms
    /// of the last decoder forward
    neuralgenstepphases,
    "stzengineneuralgenstepphases",
    |a| {
        a.expect(0)?;
        Ok(Reply::numbers(session::step_phases(&lock())))
    }
);

// ---- the termination aids ----------------------------------------------------------------------------------------------

part_d_native!(
    /// stzengineneuralsettermination(nRepeatPenalty, nRepeatLastN, nStopOnRepeat, nEndBias) -> 1, for the generations
    /// that follow (a penalty <= 1, a stop <= 0 and a bias of 0 are "off"; a window <= 0 is 64)
    neuralsettermination,
    "stzengineneuralsettermination",
    |a| {
        a.expect(4)?;
        let rp = a.f64(1)?;
        let rl = a.i32(2)?;
        let sr = a.i32(3)?;
        let eb = a.f64(4)?;
        session::set_termination(&mut lock(), rp, rl, sr, eb);
        int(1)
    }
);

part_d_native!(
    /// stzengineneuralcleartermination() -> 1: every aid off
    neuralcleartermination,
    "stzengineneuralcleartermination",
    |a| {
        a.expect(0)?;
        session::clear_termination(&mut lock());
        int(1)
    }
);

part_d_native!(
    /// stzengineneuralstoppedonrepeat() -> 1 when the last generation was ended by stop-on-repeat
    neuralstoppedonrepeat,
    "stzengineneuralstoppedonrepeat",
    |a| {
        a.expect(0)?;
        int(i32::from(lock().stopped_on_repeat))
    }
);

// ---- the probabilities of chosen tokens --------------------------------------------------------------------------------

part_d_native!(
    /// stzengineneuralprefilllogits(cPrompt) -> 1 when the prompt was read as a fresh sequence and its next-token logits
    /// are kept; 0 when not (stzengineneuralgenlasterror) or the model is shut
    neuralprefilllogits,
    "stzengineneuralprefilllogits",
    |a| {
        a.expect(1)?;
        let prompt = a.bytes(1)?;
        if !ledger::ran_slot("prefill", prompt.len()) {
            return int(0);
        }
        int(session::prefill_logits(&mut lock(), prompt))
    }
);

part_d_native!(
    /// stzengineneurallogitat(nTokenId) -> that token's logit after the last prefill (-1e30 when out of range)
    neurallogitat,
    "stzengineneurallogitat",
    |a| {
        a.expect(1)?;
        let id = a.i32(1)?;
        num(session::logit_at(&lock(), id))
    }
);

part_d_native!(
    /// stzengineneurallogitlse() -> the log-sum-exp of all logits, the softmax's normaliser (0 with none)
    neurallogitlse,
    "stzengineneurallogitlse",
    |a| {
        a.expect(0)?;
        num(session::logit_lse(&lock()))
    }
);
