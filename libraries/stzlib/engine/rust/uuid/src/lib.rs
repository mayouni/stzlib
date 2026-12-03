//! stz_uuid -- the Rust twin of the engine's uuid group (`engine/src/uuid.zig`, `ring_bridge_uuid.zig`,
//! `stz_uuid_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! Its six names are generated from `seam.decl` by stz_bridgegen. The functions are `uuid.rs`, ported from `uuid.zig`
//! at stzlib 9f08c4dec.

pub mod uuid;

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
