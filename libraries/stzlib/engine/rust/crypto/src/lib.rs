//! stz_crypto -- the Rust twin of the engine's crypto group (`engine/src/crypto.zig`, `webauthn.zig`, `xml.zig`,
//! `xmldsig.zig`, `x509.zig`, `secret_cell.zig`, `ring_bridge_crypto.zig`, `stz_crypto_entry.zig`) over the vendored
//! Mbed TLS 3.6.7, behind the seam Haro loads the Zig library through.
//!
//! Mbed TLS is built from the engine's vendor folder by stz_cbuild (build.rs), every library/*.c as build.zig's
//! addMbedtls builds them; 60 names are generated from `seam.decl` by stz_bridgegen, and `stzenginesecretislocked`,
//! which reads a released secret as "not locked", is written by hand (native.rs). A secret crosses as a handle.

mod aead;
mod argon2;
mod codec;
#[cfg(windows)]
mod crt;
pub mod crypto;
mod ffi;
mod mbed;
pub mod native;
pub mod secret;
mod sha256;
#[cfg(test)]
mod vectors;
pub mod webauthn;
pub mod x509;
pub mod xml;
pub mod xmldoc;
pub mod xmldsig;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 58 names registered.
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
