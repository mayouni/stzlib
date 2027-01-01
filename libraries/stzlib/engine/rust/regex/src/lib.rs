//! stz_regex -- the Rust twin of the engine's regex group (`engine/src/regex.zig`, `ring_bridge_regex.zig`,
//! `stz_regex_entry.zig`) over the vendored pcre2 10.47, behind the seam Haro loads the Zig library through.
//!
//! pcre2 is the crate stz_pcre2, which compiles it from the engine's vendor folder; the 17 names
//! are generated from `seam.decl` by stz_bridgegen; a compiled pattern crosses as a handle.

use stz_pcre2 as ffi;
pub mod regex;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// Registers every name of this group with the host. The library's `rpp_init` calls it, and so does a program that holds
/// several groups at once, such as the browser's.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
pub unsafe fn register(host: *const stz_seam::HostApi) -> c_int {
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// What Haro calls when it loads the library: the 17 names registered.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[cfg(not(feature = "embedded"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { register(host) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[cfg(not(feature = "embedded"))]
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
