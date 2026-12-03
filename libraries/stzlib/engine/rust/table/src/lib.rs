//! stz_table -- the Rust twin of the engine's table group (`engine/src/table.zig`, `pivot.zig`,
//! `ring_bridge_table.zig`, `stz_table_entry.zig`), behind the seam Haro loads the Zig library through. Its names are
//! generated from `seam.decl` by stz_bridgegen, but for the four that take or answer a list (native.rs). A table
//! crosses as a handle; a value CountInCol, ContainsInCol and FilterRows compare with is stz_valuecore's, the type
//! stz_value makes, so a value handle of that library is read here. Column names and the cells the finds search with
//! case ignored go through casefold.rs, over the vendored utf8proc (ffi.rs); rows are ordered by Zig's own pdq sort
//! (pdq.rs).

pub mod casefold;
pub mod ffi;
pub mod native;
pub mod pdq;
pub mod pivot;
pub mod table;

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
