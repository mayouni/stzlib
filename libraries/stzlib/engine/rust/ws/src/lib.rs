//! stz_ws -- the Rust twin of the engine's ws group (`engine/src/ws.zig`, `ws_server.zig`, `ws_echo.zig`,
//! `ws_deflate.zig`, `dns.zig`, `ring_bridge_ws.zig`, `stz_ws_entry.zig`), behind the seam Haro loads the Zig library
//! through: a WebSocket client and server (RFC 6455) with permessage-deflate (RFC 7692) over the vendored zlib, and the
//! loopback echo server the guards drive. wss is owed (WS-HTTPS-01).
//!
//! Its 62 names are generated from `seam.decl` by stz_bridgegen; four, which count their arguments or read a list, are
//! written by hand (native.rs).

mod deflate;
mod dns;
pub mod echo;
mod ffi;
pub mod native;
mod poll;
pub mod server;
mod util;
pub mod ws;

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
