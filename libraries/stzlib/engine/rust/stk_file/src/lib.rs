//! stk_file -- the file group built a second time (the core twin, stk_file.dll), behind the seam Haro loads the Zig
//! library through. Its names are generated from the file crate's `seam.decl` by stz_bridgegen.
//!
//! The twin check, at stzlib 9f08c4dec: stk_file_entry.zig and stz_file_entry.zig both export ring_bridge_file.zig's
//! ringlib_init, so both libraries register the same 38 names in the same order; they differ only in the C exports
//! (stz_file_exists, ...), which no host loads and which are not carried. So this crate takes the file crate's
//! modules by path and its seam.decl as it is.

#[path = "../../file/src/ffi.rs"]
mod ffi;
#[path = "../../file/src/file.rs"]
pub mod file;
#[path = "../../file/src/native.rs"]
pub mod native;
#[path = "../../file/src/pdf/mod.rs"]
pub mod pdf;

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
