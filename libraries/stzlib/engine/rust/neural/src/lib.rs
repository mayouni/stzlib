//! stz_neural -- the Rust twin of the engine's neural group (`engine/src/stz_neural_entry.zig`,
//! `ring_bridge_neural.zig` and the 31 Zig files they reach), behind the seam Haro loads the Zig library through.
//!
//! The group is too large for one port, so NEURAL-SPLIT-01 cuts it in eleven parts, each in its own module, and the
//! library registers all 204 names of the Zig Reg table, in its order:
//!
//! * part A0 -- the foundation every part shares: the engine's record of every model run and the shut list
//!   (`ledger`, over `seclog_door`), model digests (`model_digest`, over `sha256`), the OCR graphs' error text the shut
//!   list also writes (`ocr_error`), and the list answers of hand-written natives until SEAM-LIST-01 (`lists`,
//!   `native`);
//! * part A1 -- the ggml foundation, over the shared crate stz_ggml (its llamafile build, RUSTPORT-CPP-01): the smoke
//!   tests, the version and the GGUF export and inspection (`part_a1`), GGUF metadata read safely (`gguf_read`), ggml
//!   contexts over memory allocated fallibly (`ggml_mem`), and the hook ggml calls for every matrix product
//!   (`gpu_hook`, handing each to part I's router);
//! * part B -- schema -> GBNF (`gbnf`) and the GBNF stack machine (`grammar`), pure Rust;
//! * part C -- the text model: load, information, tokenizer, the embedding on the CPU, NER, rerank (`part_c`);
//! * parts D and E -- generation: the decoder, sampling, grammar-constrained decoding, the stream (`part_d`); speculative
//!   decoding, the kept prompt, the Gemma 4 and LFM3 decoders, the model slots (`part_e`);
//! * parts F1 and F2 -- the graphs the OCR and picture models run on (`part_f1`), and OCR (`part_f2`);
//! * part G -- vision: classification, faces, objects, CLIP, OWL, depth, SAM (`part_g`);
//! * part H -- the vision-language model and speech (`part_h`);
//! * part I -- the GPU routes: the per-node router, the resident backbone, the vision tower (`part_i`, over the GPU
//!   plane's shared crate stz_gpucore).
//!
//! At load (`rpp_init`) part I registers its routes with part C, and part E its two hooks (a load puts a model slot
//! back first; a free releases the generation caches).
//!
//! Memory that cannot be had is a refusal and not the end of the program (`memory`, NEURAL-NOMEMORY-01): every native
//! runs through `memory::call`, the generated ones too (build.rs).
//!
//! Since part A1 the library links C++ (the vendored ggml) and builds for x86_64-pc-windows-gnullvm only
//! (engine/rust/CPP-TARGET.md), in a cargo command of its own: never with stz_matrix (see Cargo.toml).

pub mod gbnf;
pub mod ggml_mem;
pub mod gguf_read;
pub mod gpu_hook;
pub mod grammar;
pub mod ledger;
pub mod lists;
pub mod memory;
pub mod model_digest;
pub mod native;
pub mod ocr_error;
pub mod part_a1;
pub mod part_c;
pub mod part_d;
pub mod part_e;
pub mod part_f1;
pub mod part_f2;
pub mod part_g;
pub mod part_h;
pub mod part_i;
pub mod seclog_door;
pub mod sha256;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 204 names registered.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    part_i::register();
    part_c::set_gen_hooks(part_e::e_slot_select_none, part_e::e_gen_release);
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
