//! stz_logic -- the Rust twin of the engine's logic group, behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen; every native is written by hand in `native.rs`.
//!
//! Four parts, as the Zig group has them (stzlib 9f08c4dec): tier 1, rules evaluated bottom-up to a fixed point
//! (`logic`); the vendored SAT solver Kissat 4.0.4 (`sat`, over `ffi`); tier 2, questions answered top-down with
//! tabling (`query`); tier 3, constraints over finite domains, by search or by SAT (`fd`). `common` holds what tiers 1
//! and 2 share.

pub mod common;
pub mod fd;
pub mod ffi;
pub mod logic;
pub mod native;
pub mod query;
pub mod sat;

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
