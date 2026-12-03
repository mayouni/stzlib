//! stz_polyglot -- the Rust twin of the engine's polyglot group (`engine/src/tree_sitter.zig`,
//! `ring_bridge_treesitter.zig`, `stz_polyglot_entry.zig`) over the vendored tree-sitter runtime and its Python and
//! JavaScript grammars, behind the seam Haro loads the Zig library through.
//!
//! tree-sitter is built from the engine's vendor folder by build.rs with build.zig's flags; the two names are generated
//! from `seam.decl` by stz_bridgegen.

mod ffi;
pub mod polyglot;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the two names registered.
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
