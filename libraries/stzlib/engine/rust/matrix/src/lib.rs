//! stz_matrix -- the Rust twin of the engine's matrix group (`engine/src/stz_matrix_entry.zig`,
//! `ring_bridge_matrix.zig`, and the files they import: matrix.zig, linalg.zig, eigen_general.zig, sparse.zig,
//! neural_matmul.zig, calib.zig), behind the seam Haro loads the Zig library through.
//!
//! The 88 names are registered from `seam.decl` by stz_bridgegen: 85 generated, two written by hand in `native.rs`
//! (SvdFull answers a list, NewFromList takes one), and MulGgmlStats, which answers a list, in `ggml.rs`. The three
//! names that reach ggml (`ggml.rs`) call the shared crate stz_ggml, the vendored ggml built as build.zig builds it.
//!
//! Since ggml is C++, this crate builds for x86_64-pc-windows-gnullvm, linked by zig (engine/rust/CPP-TARGET.md,
//! RUSTPORT-CPP-01); stz_ggml's build script refuses any other target before a compiler runs.

pub mod eigen;
pub mod ggml;
pub mod linalg;
pub mod matrix;
pub mod native;
pub mod sparse;
pub mod zmath;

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
