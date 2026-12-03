//! stz_unicode -- the Rust twin of the engine's unicode group (`engine/src/unicode.zig`, `ring_bridge_unicode.zig`,
//! `stz_unicode_entry.zig`) over the vendored utf8proc 2.11.3, behind the seam Haro loads the Zig library through.
//!
//! utf8proc is built from the engine's vendor folder by stz_cbuild (build.rs); the 40 names are generated from
//! `seam.decl` by stz_bridgegen.

mod ffi;
pub mod unicode;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 40 names registered.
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
