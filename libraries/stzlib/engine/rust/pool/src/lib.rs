//! stz_pool -- the Rust twin of the engine's pool group, behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen. Job kind 0, an HTTP GET, is in `http.rs`: https over
//! stz_tls, gzip and deflate bodies over the vendored zlib (POOL-HTTPS-01).

mod http;
/// zlib's C interface, as stz_ws declares it (its file, compiled in here)
#[allow(dead_code)]
#[path = "../../ws/src/ffi.rs"]
mod zffi;
pub mod pool;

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
