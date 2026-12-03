//! stz_audiodev -- the Rust twin of the engine's audiodev group (`engine/src/stz_audiodev_entry.zig`,
//! `ring_bridge_audiodev.zig`, `audiodev.zig` and `soundring.zig`), behind the seam Haro loads the Zig library through.
//! Its names are generated from `seam.decl` by stz_bridgegen.
//!
//! * `audiodev` -- the device tier: what devices there are, the playback sink, capture;
//! * `ring` -- the ring buffer whose address crosses from stz_sound, the SAME source file as stz_sound's
//!   (`sound/src/ring.rs`), as the Zig compiles soundring.zig into both DLLs;
//! * `ffi` -- the C functions of csrc/ma_shim.c, which reach miniaudio (built from engine/vendor/miniaudio).

pub mod audiodev;
pub mod ffi;
#[path = "../../sound/src/ring.rs"]
pub mod ring;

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
