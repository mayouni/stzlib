//! stz_geo -- the Rust twin of the engine's geo group (`engine/src/stz_geo_entry.zig`, `ring_bridge_geo.zig` and the
//! nine files the entry imports), behind the seam Haro loads the Zig library through.
//!
//! One module per Zig file: geo (geo.zig), geo_projection, geo_stats, geo_field, geo_interp, geo_geodesy,
//! geo_process, geo_distortion and geo_furniture; zig holds what the group needs of Zig's own semantics (`@mod`,
//! `math.clamp`, `math.pow`, `@intFromFloat`, the DefaultPrng, `parseFloat`). The 105 names are registered from
//! `seam.decl` by stz_bridgegen: 28 generated, and the 77 that take or answer a list written by hand in native.rs.

pub mod geo;
pub mod geo_distortion;
pub mod geo_field;
pub mod geo_furniture;
pub mod geo_geodesy;
pub mod geo_interp;
pub mod geo_locate;
pub mod geo_process;
pub mod geo_projection;
pub mod geo_stats;
pub mod native;
pub mod zig;

#[cfg(test)]
mod tests;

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
