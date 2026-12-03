//! stz_process -- the Rust twin of the engine's process group, behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen: the process's own facts (`process.rs`) and the operating
//! system's boundary (`boundary.rs`, whose calls to Windows are all in `win.rs`).

pub mod boundary;
pub mod process;
#[cfg(windows)]
mod win;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the uptime's baseline captured, so it counts from the library's load (as
/// ring_bridge_process.zig's registerAll calls process_init), then every name registered.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    process::init();
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
