//! stz_testsrv -- the Rust twin of the engine's testsrv group (`engine/src/testserver.zig`, `seclog_door.zig`,
//! `ring_bridge_testsrv.zig`, `stz_testsrv_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! Its four names are generated from `seam.decl` by stz_bridgegen and answered by `testsrv.rs`: the engine door's
//! test probe (`seclog_door.rs`) and the loopback HTTP server (`testserver.rs`), both ported from stzlib 9f08c4dec.

pub mod seclog_door;
pub mod testserver;
pub mod testsrv;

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
