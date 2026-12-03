//! stz_html -- the Rust twin of the engine's html group (`engine/src/html.zig`, `html_dom.zig`,
//! `ring_bridge_html.zig`, `stz_html_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! The 20 names are registered from `seam.decl` by stz_bridgegen: nineteen generated, and the class pairs, which
//! answer a list, written by hand in `native.rs`. A parsed document crosses as a handle.

pub mod dom;
pub mod html;
pub mod native;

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
