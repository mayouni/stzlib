//! stz_histogram -- the Rust twin of the engine's histogram group (`engine/src/histogram.zig`,
//! `ring_bridge_histogram.zig`, `stz_histogram_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! Its seven names are generated from `seam.decl` by stz_bridgegen; a histogram crosses as a handle in Haro's one
//! handle table. The arithmetic is `histogram.rs`, ported from `histogram.zig` at stzlib 9f08c4dec.

pub mod histogram;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the seven names registered.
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
