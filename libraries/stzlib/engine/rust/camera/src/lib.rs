//! stz_camera -- the Rust twin of the engine's camera group, behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen.

pub mod camera;
mod pixels;

// The system's cameras: one file for each interface, all with the same names (TIER, list, Device).
#[cfg(windows)]
#[path = "win.rs"]
mod device;
#[cfg(target_os = "linux")]
#[path = "lin.rs"]
mod device;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "none.rs"]
mod device;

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
