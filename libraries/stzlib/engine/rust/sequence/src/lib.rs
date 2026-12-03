//! stz_sequence -- the Rust twin of the engine's sequence group (`engine/src/sequence.zig`,
//! `ring_bridge_sequence.zig`, `stz_sequence_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! The 10 names are registered from `seam.decl` by stz_bridgegen: nine generated, and the counter fill, which answers
//! a list, written by hand in `native.rs`.

pub mod native;
pub mod sequence;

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
