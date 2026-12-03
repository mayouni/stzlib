//! stz_seclog -- the Rust twin of the engine's seclog group (`engine/src/seclog.zig`, `seclog_durable.zig`,
//! `door_shut.zig`, `ring_bridge_seclog.zig`, `stz_seclog_entry.zig`) over the vendored SQLite 3.53.4, behind the seam
//! Haro loads the Zig library through.
//!
//! 31 names are generated from `seam.decl` by stz_bridgegen; `stzengineseclogcreate` and `stzengineseclogcurrent`,
//! which keep a ledger's one id, are written by hand (native.rs). The library also exports the engine door's two C
//! functions, `stz_seclog_door_fact` and `stz_seclog_door_shut_query` (door.rs), which other engine libraries find by
//! name. SQLite is built by stz_cbuild (build.rs) with build.zig's addSqlite definitions; SHA-256 is written here.

pub mod door;
mod durable;
mod ffi;
pub mod native;
pub mod seclog;
mod sha256;
pub mod shut;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 33 names registered.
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
