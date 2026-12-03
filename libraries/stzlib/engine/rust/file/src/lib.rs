//! stz_file -- the Rust twin of the engine's file group (`engine/src/file.zig`, `ring_bridge_file.zig`,
//! `stz_file_entry.zig`), behind the seam Haro loads the Zig library through. stk_file (the core twin) is the same
//! code built a second time: it takes these modules by path and generates from this crate's seam.decl.
//!
//! The 38 names are generated from `seam.decl` by stz_bridgegen; the seven that answer a list or count their
//! arguments are written by hand in native.rs. The PDF reader the bridge also serves (pdf.zig) is not carried yet:
//! file.rs says what its names answer meanwhile.

mod ffi;
pub mod file;
pub mod native;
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
