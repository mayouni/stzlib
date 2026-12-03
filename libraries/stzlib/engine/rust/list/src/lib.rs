//! stz_list -- the Rust twin of the engine's list group (`engine/src/list.zig`, `ring_bridge_list.zig`,
//! `stz_list_entry.zig`, and what they reach: value.zig through stz_valuecore, casefold.zig, expr.zig with ascii.zig,
//! char.zig and unicode.zig, and stats.zig's summation), behind the seam Haro loads the Zig library through.
//!
//! Its 154 names are generated from `seam.decl` by stz_bridgegen, the hand-written ones registered from native.rs. The
//! list object itself is stz_listcore's (list/core), shared with the libraries that take stz_list's handles.

pub mod basic;
pub mod casefold;
pub mod expr;
pub mod exprops;
pub mod ffi;
pub mod list;
pub mod marshal;
pub mod native;
pub mod numeric;
pub mod rng;
pub mod sets;
pub mod shape;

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
