//! stz_neural -- the Rust twin of the engine's neural group (`engine/src/stz_neural_entry.zig`,
//! `ring_bridge_neural.zig` and the 31 Zig files they reach), behind the seam Haro loads the Zig library through.
//!
//! The group is too large for one port, so NEURAL-SPLIT-01 cuts it in eleven parts, and this skeleton registers all
//! 202 names of the Zig Reg table, in its order, from the first day. Ported:
//!
//! * part A0 -- the foundation every part shares: the engine's record of every model run and the shut list
//!   (`ledger`, over `seclog_door`), model digests (`model_digest`, over `sha256`), the OCR graphs' error text the shut
//!   list also writes (`ocr_error`), and the list answers of hand-written natives until SEAM-LIST-01 (`lists`,
//!   `native`);
//! * part B -- schema -> GBNF (`gbnf`) and the GBNF stack machine (`grammar`), pure Rust.
//!
//! Not ported yet, each name refusing "stzengine<name>: not ported yet" from its part's module: A1 the ggml foundation
//! (waits for RUSTPORT-CPP-01), C the text model, D and E generation, F1 the graphs, F2 OCR, G vision, H the
//! vision-language model and speech, I the GPU routes (waits for stz_gpucore).

pub mod gbnf;
pub mod grammar;
pub mod ledger;
pub mod lists;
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

/// What Haro calls when it loads the library: the 202 names registered.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
