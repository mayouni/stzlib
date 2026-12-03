//! stz_fswatch -- the Rust twin of the engine's fswatch group (`engine/src/fswatch.zig`, `ring_bridge_fswatch.zig`,
//! `stz_fswatch_entry.zig`): a folder watched by a thread that lists it every 250 ms, behind the seam Haro loads the
//! Zig library through.
//!
//! The 4 names are generated from `seam.decl` by stz_bridgegen; a watcher crosses as a handle.

pub mod fswatch;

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
