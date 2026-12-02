//! stz_numtheory -- the Rust twin of the engine's numtheory group (`engine/src/numtheory.zig`,
//! `ring_bridge_numtheory.zig`, `stz_numtheory_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! The library registers the sixteen names of the Zig Reg table when Haro calls `rpp_init`; its natives are
//! generated from `seam.decl` by stz_bridgegen (build.rs). It exports the sixteen C functions of the Zig file
//! (`abi.rs`). The arithmetic is `numtheory.rs`, carried from the October 2026 proof of concept (substrate-poc
//! c8623e8), whose Zig source is unchanged at stzlib 9f08c4dec.

pub mod abi;
pub mod numtheory;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the sixteen names registered.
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
