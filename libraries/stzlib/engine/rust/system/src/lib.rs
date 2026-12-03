//! stz_system -- the Rust twin of the engine's system group (`engine/src/system.zig`, `ring_bridge_system.zig`,
//! `stz_system_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! The 28 names are generated from `seam.decl` by stz_bridgegen; the four that answer a list or one of two kinds are
//! written by hand in native.rs. A child process crosses as a handle; the null handle 0 is "no process", as the Zig
//! answers it. The C exports of stz_system_entry.zig (stz_system_run, ...) are not carried: no host loads them.

mod ffi;
pub mod native;
pub mod system;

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
