//! stz_tcp -- the Rust twin of the engine's tcp group (`engine/src/tcp.zig`, `ring_bridge_tcp.zig`,
//! `stz_tcp_entry.zig`): blocking TCP over std::net, behind the seam Haro loads the Zig library through.
//!
//! Seven names are generated from `seam.decl` by stz_bridgegen; `stzenginetcpaccept`, which takes two forms, is
//! written by hand (`native.rs`) and registered through the same file.

pub mod native;
mod poll;
pub mod tcp;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 8 names registered.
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
