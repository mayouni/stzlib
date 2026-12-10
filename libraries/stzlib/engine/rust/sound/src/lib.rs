//! stz_sound -- the Rust twin of the engine's sound group (`engine/src/stz_sound_entry.zig`, `ring_bridge_sound.zig`
//! and the files they reach: sound.zig, sounddsp.zig, soundinstr.zig, soundgraph.zig, soundwasm.zig, soundanalysis.zig,
//! fft.zig, soundring.zig), behind the seam Haro loads the Zig library through: the PORTABLE half of the sound plane,
//! no audio hardware anywhere in it (the device tier is stz_audiodev).
//!
//! The group is too large for one port, so SOUND-SPLIT-01 cuts it in four parts, one module each; all 117 names are
//! ported, and the four parts passed the sound guard together (754 of 754 on the Rust's first run, revision 2).
//!
//! * `buffers` -- the sample-buffer table, the counters and the last error every part shares (sound.zig's state);
//! * `ring` -- the ring buffer whose address crosses to stz_audiodev, laid out as soundring.zig's extern struct; the
//!   same file is compiled into stz_audiodev, as the Zig compiles soundring.zig into both DLLs;
//! * `num` -- the Zig's number conversions, written once;
//! * `ffi` -- miniaudio's decoder and encoder, through csrc/ma_shim.c;
//! * `part_a` -- buffers, files, conversion and the recorder (29 names);
//! * `part_b` -- synthesis and instruments (22 names);
//! * `part_c` -- the graph, the stream and the timeline (46 names);
//! * `part_d` -- analysis (20 names).

pub mod buffers;
pub mod ffi;
// the pure crate stz_sounddsp (sound/dsp), which stz.wasm compiles in too, re-exported (RUSTPORT-WASM-01)
pub use stz_sounddsp::num;
pub mod part_a;
pub mod part_b;
pub mod part_c;
pub mod part_d;
pub mod ring;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 117 names registered.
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
