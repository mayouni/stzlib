//! stz_natlang -- the Rust twin of the engine's natlang group, behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen; the three that answer lists are written by hand
//! (`native.rs`).
//!
//! As natlang's bridge imports ngram.zig, which imports unicode.zig, this crate takes the unicode group's own port of
//! unicode.zig and of its C interface by #[path] -- the same source, over the utf8proc build.rs builds here -- so the
//! n-gram model lowercases a word exactly as the unicode group does.

#[path = "../../unicode/src/ffi.rs"]
mod ffi;
pub mod natlang;
/// The natives that answer a list (vocab, most_frequent, top_terms).
pub mod native;
#[path = "../../unicode/src/unicode.rs"]
pub mod unicode;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered.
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
