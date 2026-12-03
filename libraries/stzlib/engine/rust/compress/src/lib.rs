//! stz_compress -- the Rust twin of the engine's compress group (`engine/src/compressor.zig`, `zip_archive.zig`,
//! `ring_bridge_compress.zig`, `stz_compress_entry.zig`) over the vendored zlib 1.3.1, behind the seam Haro loads the
//! Zig library through.
//!
//! zlib is built from the engine's vendor folder by stz_cbuild (build.rs), with Zig as the C compiler; the 12 names
//! are generated from `seam.decl` by stz_bridgegen. The C exports of compressor.zig (stz_compress_crc32, ...) are not
//! carried: no host loads them, Haro reaches the group through the registered names.

pub mod compress;
mod ffi;
pub mod zip;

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
