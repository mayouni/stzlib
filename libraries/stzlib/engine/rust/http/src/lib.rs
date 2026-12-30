//! stz_http -- the Rust twin of the engine's http group (`engine/src/http.zig`, `curlcore.zig`, `dns.zig`, the outlier
//! part of `resilience.zig`, `cred_broker.zig`, `seclog_door.zig`, `ring_bridge_http.zig`, `stz_http_entry.zig`), behind
//! the seam Haro loads the Zig library through.
//!
//! The Zig group is a wrapper of the vendored libcurl; this twin is an HTTP client on std::net (client.rs, and h2.rs for HTTP/2) with
//! the same verbs, options and answers, https over the vendored Mbed TLS (stz_tls, HTTP-HTTPS-01). Its 36 names are
//! generated from `seam.decl` by stz_bridgegen; the parallel GET, which takes one to five arguments, is written by hand
//! (native.rs).

mod address;
mod broker;
mod client;
mod cookies;
mod decode;
mod dns;
mod h2;
mod hpack;
mod loopback;
pub mod http;
pub mod native;
pub mod outlier;
pub mod seclog_door;
mod sha256;
mod uri;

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
