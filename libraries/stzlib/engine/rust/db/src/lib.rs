//! stz_db -- the Rust twin of the engine's db group (`engine/src/db.zig`, `ring_bridge_db.zig`, `stz_db_entry.zig`)
//! over the vendored SQLite 3.53.4, behind the seam Haro loads the Zig library through.
//!
//! SQLite is built from the engine's vendor folder by stz_cbuild (build.rs) with build.zig's addSqlite definitions;
//! ten names are generated from `seam.decl` by stz_bridgegen, and the two bound verbs, which take and answer lists, are
//! written by hand (native.rs).

pub mod db;
mod ffi;
pub mod native;
#[cfg(test)]
mod tests;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 12 names registered.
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
