//! stz_unidata -- the Rust twin of the engine's unidata group (`engine/src/unicode_data.zig`, `ref_data.zig`,
//! `ring_bridge_unidata.zig`, `ring_bridge_refdata.zig`, `stz_unidata_entry.zig`) over the vendored SQLite 3.53.4,
//! behind the seam Haro loads the Zig library through.
//!
//! SQLite is built from the engine's vendor folder by stz_cbuild (build.rs), with Zig as the C compiler; the 34 names
//! are generated from `seam.decl` by stz_bridgegen. The data files are the engine's (`engine/data/*.db`), found as
//! db.rs says.

mod db;
mod ffi;
pub mod refdata;
pub mod unidata;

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
