//! stz_image -- the Rust twin of the engine's image group (image.zig, image_ops.zig, image_geom.zig, image_core.zig,
//! png_encode.zig, tiff_decode.zig, fft.zig, codes.zig, codes_1d.zig, image_quality.zig and ring_bridge_image.zig at
//! stzlib 9f08c4dec), behind the seam Haro loads the Zig library through, over the same vendored C: zlib, stb_image and
//! stb_image_write, libwebp's decoder and quirc. Its names are generated from `seam.decl` by stz_bridgegen.

pub mod codefit;
pub mod codes;
/// The engine's one colour module, stz_gpu's own source (as the Zig library compiles color.zig into both).
#[path = "../../gpu/src/color.rs"]
pub mod color;
pub mod ffi;
pub mod fft;
pub mod geom;
pub mod image;
pub mod imcore;
pub mod lens;
pub mod native;
pub mod oned;
pub mod ops;
pub mod pixcolor;
pub mod png;
pub mod quality;
pub mod thin;
pub mod tiff;
pub mod zmath;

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
