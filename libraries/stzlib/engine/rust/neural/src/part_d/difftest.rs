//! Part D against the Zig library, function by function, on real models: an instrument of the port, not the guard.
//!
//! The Zig library (STZ_ZIG_NEURAL_DLL, the engine's stz_neural.dll built from the same neural sources, aa2898dda =
//! 9f08c4dec for neural_gen.zig, neural_embed.zig, gbnf_machine.zig, gguf_read.zig and ggml) is loaded in this test
//! process with LoadLibraryW and its exported C functions called directly (neural_model_load, neural_generate_xt,
//! neural_gen_logits_hash, ...); the same model is loaded on the Rust side through part C, and every answer is
//! compared: texts byte for byte, ids, counters, and the whole last logits vector through the Zig's own 32-bit hash.
//! No Haro program loads either library.
//!
//!   STZ_ZIG_NEURAL_DLL=<stz_neural.dll> STZ_DIFF_MODELS=<model.gguf>;<model.gguf> \
//!     cargo test --release -p stz_neural --target x86_64-pc-windows-gnullvm --lib part_d::difftest -- --ignored --test-threads=1 --nocapture
//!
//! Each model needs its SHA-256 recorded (a SHA256SUMS line in its folder), as both loaders require.

use super::session;
use super::state::lock;
use crate::part_e::wyhash::Wyhash;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
}

type FLoad = unsafe extern "C" fn(*const c_char) -> c_int;
type FText = unsafe extern "C" fn() -> *const c_char;
type FGenXt = unsafe extern "C" fn(*const u8, usize, c_int, f64, f64, c_int, c_int) -> c_int;
type FTextLen = unsafe extern "C" fn(*const u8, usize) -> c_int;
type FIntArg = unsafe extern "C" fn(c_int) -> c_int;
type FInt = unsafe extern "C" fn() -> c_int;
type FF64 = unsafe extern "C" fn() -> f64;
type FF64Arg = unsafe extern "C" fn(c_int) -> f64;
type FTerm = unsafe extern "C" fn(f64, c_int, c_int, f64);
type FVoid = unsafe extern "C" fn();
type FThreads = unsafe extern "C" fn(c_int, c_int);

struct Zig {
    module: *mut c_void,
}

impl Zig {
    fn open(path: &str) -> Zig {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: a zero-ended UTF-16 path (an OS call).
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        assert!(!module.is_null(), "the Zig library loads: {path}");
        Zig { module }
    }

    fn sym(&self, name: &str) -> *const c_void {
        let c = CString::new(name).expect("a name");
        // SAFETY: a loaded module and a C string (an OS call).
        let p = unsafe { GetProcAddress(self.module, c.as_ptr().cast()) };
        assert!(!p.is_null(), "the Zig library exports {name}");
        p
    }
}

/// A Zig export by name, as a function of type F.
macro_rules! zfn {
    ($z:expr, $name:literal, $ty:ty) => {{
        let p = $z.sym($name);
        // SAFETY: the export's C signature, read from neural_gen.zig / neural_embed.zig at 9f08c4dec, is $ty.
        unsafe { std::mem::transmute::<*const c_void, $ty>(p) }
    }};
}

fn zig_text(f: FText) -> Vec<u8> {
    // SAFETY: the export answers a zero-ended text it owns, valid until the next call into it.
    unsafe { CStr::from_ptr(f()) }.to_bytes().to_vec()
}

/// The Zig's neural_gen_logits_hash over the Rust logits: Wyhash(0x10917) of their bytes, truncated to 32 bits.
fn rust_logits_hash() -> f64 {
    let g = lock();
    let mut bytes = Vec::with_capacity(g.st.logits.len() * 4);
    for v in &g.st.logits {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    f64::from(u32::try_from(Wyhash::hash(0x10917, &bytes) & 0xFFFF_FFFF).expect("masked"))
}

fn show(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace('\n', "\\n")
}

#[test]
#[ignore = "needs the Zig library and model files: run by hand (see the module's head)"]
fn part_d_answers_as_the_zig_does() {
    let dll = std::env::var("STZ_ZIG_NEURAL_DLL").expect("STZ_ZIG_NEURAL_DLL");
    let models = std::env::var("STZ_DIFF_MODELS").expect("STZ_DIFF_MODELS");
    let z = Zig::open(&dll);
    let z_load: FLoad = zfn!(z, "neural_model_load", FLoad);
    let z_gen_xt: FGenXt = zfn!(z, "neural_generate_xt", FGenXt);
    let z_text: FText = zfn!(z, "neural_gen_text", FText);
    let z_tokenize: FTextLen = zfn!(z, "neural_gen_tokenize", FTextLen);
    let z_token_at: FIntArg = zfn!(z, "neural_gen_token_at", FIntArg);
    let z_probe: FText = zfn!(z, "neural_gen_probe_text", FText);
    let z_prefill: FTextLen = zfn!(z, "neural_gen_prefill_logits", FTextLen);
    let z_logit_at: FF64Arg = zfn!(z, "neural_gen_logit_at", FF64Arg);
    let z_lse: FF64 = zfn!(z, "neural_gen_logit_lse", FF64);
    let z_hash: FF64 = zfn!(z, "neural_gen_logits_hash", FF64);
    let z_set_grammar: FTextLen = zfn!(z, "neural_gen_set_grammar", FTextLen);
    let z_clear_grammar: FVoid = zfn!(z, "neural_gen_clear_grammar", FVoid);
    let z_masked: FInt = zfn!(z, "neural_gen_grammar_masked", FInt);
    let z_judged: FInt = zfn!(z, "neural_gen_grammar_judged", FInt);
    let z_steps: FInt = zfn!(z, "neural_gen_grammar_steps", FInt);
    let z_stalled: FInt = zfn!(z, "neural_gen_grammar_stalled", FInt);
    let z_complete: FInt = zfn!(z, "neural_gen_grammar_complete", FInt);
    let z_set_term: FTerm = zfn!(z, "neural_gen_set_termination", FTerm);
    let z_clear_term: FVoid = zfn!(z, "neural_gen_clear_termination", FVoid);
    let z_stopped: FInt = zfn!(z, "neural_gen_stopped_on_repeat", FInt);
    let z_window: FInt = zfn!(z, "neural_gen_context_window", FInt);
    let z_limit: FIntArg = zfn!(z, "neural_gen_set_context_limit", FIntArg);
    let z_last_error: FInt = zfn!(z, "neural_gen_last_error", FInt);
    let z_truncated: FInt = zfn!(z, "neural_gen_truncated", FInt);
    let z_prompt_tokens: FInt = zfn!(z, "neural_gen_last_prompt_tokens", FInt);
    let z_pool: FF64 = zfn!(z, "neural_gen_last_pool_bytes", FF64);
    let z_has: FInt = zfn!(z, "neural_model_has_generator", FInt);
    let z_threads: FThreads = zfn!(z, "neural_gen_set_threads", FThreads);
    let _ = z_threads;

    let mut failures = 0usize;
    let mut checks = 0usize;
    let mut check = |what: &str, zig: String, rust: String| {
        checks += 1;
        if zig == rust {
            println!("  same  {what}: {}", if zig.len() > 160 { format!("{}...", &zig[..160]) } else { zig.clone() });
        } else {
            failures += 1;
            println!("  DIFF  {what}\n        zig  [{zig}]\n        rust [{rust}]");
        }
    };

    for model in models.split(';').filter(|m| !m.is_empty()) {
        println!("== model {model}");
        let cpath = CString::new(model).expect("a path");
        // SAFETY: a C string path.
        assert_eq!(unsafe { z_load(cpath.as_ptr()) }, 1, "the Zig library loads the model");
        assert_eq!(crate::part_c::model_load(model.as_bytes()), 1, "part C loads the model");
        // SAFETY: no arguments.
        check("has_generator", unsafe { z_has() }.to_string(), session::has_generator().to_string());
        // SAFETY: no arguments.
        check("context window", unsafe { z_window() }.to_string(), session::gen_context_window(&lock()).to_string());

        // the tokenizer, both ways
        for t in [
            &b"Hello, world! The quick brown fox jumps over 13 lazy dogs."[..],
            "H\u{e9}llo w\u{f6}rld \u{1f600} \u{4f60}\u{597d}  tabs\tand\nnewlines\r\n".as_bytes(),
            b"<|im_start|>user\nhi<|im_end|>\n<|im_start|>assistant\n",
            b"   leading spaces and trailing   ",
            b"x",
        ] {
            // SAFETY: the text's bytes and length.
            let zn = unsafe { z_tokenize(t.as_ptr(), t.len()) };
            let rn = session::tokenize(&mut lock(), t);
            let zi: Vec<i32> = (0..zn).map(|i| unsafe { z_token_at(i) }).collect();
            let ri: Vec<i32> = (0..rn).map(|i| session::token_at(&lock(), i)).collect();
            check(&format!("ids of [{}]", show(t)), format!("{zi:?}"), format!("{ri:?}"));
            check(&format!("probe text of [{}]", show(t)), show(&zig_text(z_probe)), show(&session::probe_text(&mut lock())));
        }

        // generation: greedy, sampled, chunked prefill, the window
        let long: Vec<u8> = b"One two three four five six seven eight nine ten. ".repeat(40);
        let cases: Vec<(&str, Vec<u8>, i32, f64, f64, i32, i32)> = vec![
            ("greedy", b"The capital of France is".to_vec(), 24, 0.0, 1.0, 0, 0),
            ("greedy chatml", b"<|im_start|>user\nWrite one short sentence about the sea.<|im_end|>\n<|im_start|>assistant\n".to_vec(), 40, 0.0, 1.0, 0, 0),
            ("sampled seed 42", b"Once upon a time".to_vec(), 40, 0.8, 0.9, 40, 42),
            ("sampled seed -7", b"Once upon a time".to_vec(), 40, 1.1, 0.95, 0, -7),
            ("sampled top-k 1", b"Once upon a time".to_vec(), 20, 0.7, 1.0, 1, 3),
            ("long prompt (chunked prefill)", long.clone(), 8, 0.0, 1.0, 0, 0),
        ];
        for (name, p, max_new, temp, top_p, top_k, seed) in &cases {
            // SAFETY: the prompt's bytes and length, and plain numbers.
            let zn = unsafe { z_gen_xt(p.as_ptr(), p.len(), *max_new, *temp, *top_p, *top_k, *seed) };
            let zt = zig_text(z_text);
            let (rn, rt) = {
                let mut g = lock();
                let n = session::generate_xt(&mut g, p, *max_new, *temp, *top_p, *top_k, *seed);
                (n, g.gen_text.clone())
            };
            check(&format!("{name}: length"), zn.to_string(), rn.to_string());
            check(&format!("{name}: text"), show(&zt), show(&rt));
            // SAFETY: no arguments.
            check(&format!("{name}: prompt tokens"), unsafe { z_prompt_tokens() }.to_string(), lock().last_prompt_tokens.to_string());
            // SAFETY: no arguments.
            check(&format!("{name}: last pool bytes"), unsafe { z_pool() }.to_string(), session::last_pool_bytes(&lock()).to_string());
            // SAFETY: no arguments.
            check(&format!("{name}: logits hash"), unsafe { z_hash() }.to_string(), rust_logits_hash().to_string());
        }

        // the logits of a prefill
        for p in [&b"The answer is"[..], b"<|im_start|>user\nIs water wet? Answer yes or no.<|im_end|>\n<|im_start|>assistant\n"] {
            // SAFETY: the prompt's bytes and length.
            let zr = unsafe { z_prefill(p.as_ptr(), p.len()) };
            let rr = session::prefill_logits(&mut lock(), p);
            check(&format!("prefill [{}]", show(p)), zr.to_string(), rr.to_string());
            // SAFETY: no arguments.
            check("prefill logits hash", unsafe { z_hash() }.to_string(), rust_logits_hash().to_string());
            // SAFETY: no arguments.
            check("logit lse", unsafe { z_lse() }.to_bits().to_string(), session::logit_lse(&lock()).to_bits().to_string());
            for id in [-1, 0, 1, 100, 49151, 1_000_000] {
                // SAFETY: a plain number.
                check(&format!("logit at {id}"), unsafe { z_logit_at(id) }.to_bits().to_string(), session::logit_at(&lock(), id).to_bits().to_string());
            }
        }

        // the grammar
        let gram: &[u8] = b"root ::= (\"yes\" | \"no\") \".\"";
        // SAFETY: the grammar's bytes and length.
        check("set grammar", unsafe { z_set_grammar(gram.as_ptr(), gram.len()) }.to_string(), session::set_grammar(&mut lock(), gram).to_string());
        for seed in [0, 5] {
            let p: &[u8] = b"<|im_start|>user\nIs the sky blue?<|im_end|>\n<|im_start|>assistant\n";
            // SAFETY: the prompt's bytes and length, and plain numbers.
            let zn = unsafe { z_gen_xt(p.as_ptr(), p.len(), 12, if seed == 0 { 0.0 } else { 0.9 }, 1.0, 0, seed) };
            let zt = zig_text(z_text);
            let (rn, rt) = {
                let mut g = lock();
                let n = session::generate_xt(&mut g, p, 12, if seed == 0 { 0.0 } else { 0.9 }, 1.0, 0, seed);
                (n, g.gen_text.clone())
            };
            check(&format!("grammar seed {seed}: text"), format!("{zn} {}", show(&zt)), format!("{rn} {}", show(&rt)));
            // SAFETY: no arguments (each).
            let zc = unsafe { (z_masked(), z_judged(), z_steps(), z_stalled(), z_complete()) };
            let rc = {
                let g = lock();
                (g.gram_masked, g.gram_seen, g.gram_steps, i32::from(g.gram_stalled), session::grammar_complete(&g))
            };
            check(&format!("grammar seed {seed}: masked, judged, steps, stalled, complete"), format!("{zc:?}"), format!("{rc:?}"));
        }
        // SAFETY: no arguments.
        unsafe { z_clear_grammar() };
        session::clear_grammar(&mut lock());

        // the termination aids
        for (rp, rl, sr, eb) in [(1.3, 64, 0, 0.0), (1.0, 64, 2, 0.0), (1.5, 8, 3, 0.0)] {
            // SAFETY: plain numbers.
            unsafe { z_set_term(rp, rl, sr, eb) };
            session::set_termination(&mut lock(), rp, rl, sr, eb);
            let p: &[u8] = b"List the numbers:\n1\n1\n1\n1\n1\n";
            // SAFETY: the prompt's bytes and length, and plain numbers.
            let zn = unsafe { z_gen_xt(p.as_ptr(), p.len(), 48, 0.0, 1.0, 0, 0) };
            let zt = zig_text(z_text);
            let (rn, rt) = {
                let mut g = lock();
                let n = session::generate_xt(&mut g, p, 48, 0.0, 1.0, 0, 0);
                (n, g.gen_text.clone())
            };
            check(&format!("termination {rp} {rl} {sr}: text"), format!("{zn} {}", show(&zt)), format!("{rn} {}", show(&rt)));
            // SAFETY: no arguments.
            check(&format!("termination {rp} {rl} {sr}: stopped on repeat"), unsafe { z_stopped() }.to_string(), i32::from(lock().stopped_on_repeat).to_string());
        }
        // SAFETY: no arguments.
        unsafe { z_clear_term() };
        session::clear_termination(&mut lock());

        // the window: a prompt that does not fit, and a generation the window ends
        for (limit, max_new) in [(8, 4), (24, 40)] {
            // SAFETY: a plain number.
            check(&format!("limit {limit}"), unsafe { z_limit(limit) }.to_string(), session::set_context_limit(&mut lock(), limit).to_string());
            let p: &[u8] = b"Tell me a long story about a dragon and a knight.";
            // SAFETY: the prompt's bytes and length, and plain numbers.
            let zn = unsafe { z_gen_xt(p.as_ptr(), p.len(), max_new, 0.0, 1.0, 0, 0) };
            let zt = zig_text(z_text);
            let (rn, rt) = {
                let mut g = lock();
                let n = session::generate_xt(&mut g, p, max_new, 0.0, 1.0, 0, 0);
                (n, g.gen_text.clone())
            };
            check(&format!("limit {limit}: text"), format!("{zn} {}", show(&zt)), format!("{rn} {}", show(&rt)));
            // SAFETY: no arguments.
            let ze = unsafe { (z_last_error(), z_truncated()) };
            let re = {
                let g = lock();
                (g.last_error, i32::from(g.truncated))
            };
            check(&format!("limit {limit}: last error, truncated"), format!("{ze:?}"), format!("{re:?}"));
        }
        // SAFETY: a plain number.
        unsafe { z_limit(0) };
        session::set_context_limit(&mut lock(), 0);
    }
    println!("{checks} checks, {failures} differ");
    assert_eq!(failures, 0, "part D answers as the Zig does");
}

/// The numeric claims neural_gen.zig's comments make and part D's guard leans on, checked on this build alone: a prompt
/// the cache already holds gives the same logits, bit for bit (kv_pad); one thread or four give the same text.
#[test]
#[ignore = "needs a model file: run by hand (see the module's head)"]
fn the_numeric_claims_hold_on_this_build() {
    let models = std::env::var("STZ_DIFF_MODELS").expect("STZ_DIFF_MODELS");
    let model = models.split(';').next().expect("a model");
    assert_eq!(crate::part_c::model_load(model.as_bytes()), 1);
    let p: &[u8] = b"The answer is";
    assert_eq!(session::prefill_logits(&mut lock(), p), 1);
    let first = lock().st.logits.clone();
    assert_eq!(session::prefill_logits(&mut lock(), p), 1);
    let (second, reused) = {
        let g = lock();
        (g.st.logits.clone(), g.reused)
    };
    println!("reused {reused} tokens");
    assert!(reused > 0);
    assert!(first.iter().zip(&second).all(|(a, b)| a.to_bits() == b.to_bits()), "the logits after a kept prefix");
    let chat: &[u8] = b"<|im_start|>user\nName a color.<|im_end|>\n<|im_start|>assistant\n";
    let four = {
        let mut g = lock();
        session::generate(&mut g, chat, 12);
        g.gen_text.clone()
    };
    let one = {
        let mut g = lock();
        session::set_threads(&mut g, 1, 1);
        session::generate(&mut g, chat, 12);
        let t = g.gen_text.clone();
        session::set_threads(&mut g, 4, 4);
        t
    };
    println!("four threads [{}], one [{}]", show(&four), show(&one));
    assert_eq!(four, one);
}
