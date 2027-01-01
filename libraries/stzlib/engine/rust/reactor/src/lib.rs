//! stz_reactor -- the Rust twin of the engine's reactor group (`engine/src/reactor.zig`, `stzm.zig`,
//! `http_framing.zig`, `calib.zig`, `ring_bridge_reactor.zig`, `stz_reactor_entry.zig`), behind the seam Haro loads the
//! Zig library through: timers, TCP requests, child processes and HTTP requests run off the caller's thread; servers
//! and client channels whose events the caller drains; the STZM message frames. TLS runs over the vendored Mbed TLS
//! through stz_tls (REACTOR-HTTPS-01).
//!
//! Its 47 names are generated from `seam.decl` by stz_bridgegen; four, which read a value of any kind or answer a
//! list, are written by hand (native.rs). The HTTP requests run on stz_http's own transport, its client.rs and
//! every module client.rs uses compiled in here as they are, so both libraries speak HTTP the same way.

#[allow(dead_code)]
#[path = "../../http/src/address.rs"]
mod address;
#[allow(dead_code)]
#[path = "../../http/src/client.rs"]
mod client;
#[allow(dead_code)]
#[path = "../../http/src/cookies.rs"]
mod cookies;
#[allow(dead_code)]
#[path = "../../http/src/decode.rs"]
mod decode;
#[allow(dead_code)]
#[path = "../../http/src/h2.rs"]
mod h2;
#[path = "../../http/src/hpack.rs"]
mod hpack;
#[path = "../../http/src/loopback.rs"]
mod loopback;

mod calib;
mod framing;
pub mod native;
mod poll;
pub mod reactor;
pub mod server;
pub mod stzm;
pub mod tls;
mod uv;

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
