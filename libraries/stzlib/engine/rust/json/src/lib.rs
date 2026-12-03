//! stz_json -- the Rust twin of the engine's json group (`engine/src/json.zig`, `ring_bridge_json.zig`,
//! `stz_json_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! The 19 names are generated from `seam.decl` by stz_bridgegen, but for `stzenginejsonparsetolist`, which answers a
//! list and is written by hand (`native.rs`) and registered through the same file. A parsed document crosses as a
//! handle.

pub mod json;
pub mod native;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 19 names registered.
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
