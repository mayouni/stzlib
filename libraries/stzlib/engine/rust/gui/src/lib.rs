//! stz_gui -- the Rust twin of the engine's gui group (`engine/src/ring_bridge_gui.zig`, gui.zig, gui_font.zig and
//! stz_rmlui.cpp, stzlib 9f08c4dec), behind the seam Haro loads the Zig library through: layout and markup by RmlUi
//! 6.2, measured by the house's own text pipeline, answered as a display list.
//!
//! What it is made of, as the Zig library is:
//! * RmlUi and the C ABI over it, cpp/stz_rmlui.cpp: C++, compiled by build.rs from the same files with the same
//!   flags (the crate builds for x86_64-pc-windows-gnullvm, engine/rust/CPP-TARGET.md);
//! * gui.rs: the 33 names, the declarations and wrappers of gui.zig with the bridge's reading and answering;
//! * gui_font.rs: the four C functions the C++ font engine measures with (gui_font.zig);
//! * the text pipeline those four call, stz_gpu's own files (gpu/src/gpu_text.rs and its declarations of HarfBuzz,
//!   SheenBidi and stb_truetype, gpu/src/ffi_c.rs), compiled here a second time by path and never edited from here,
//!   as gui_font.zig compiles gpu_text.zig a second time: two libraries, two copies of the pipeline, no call between
//!   them.
//!
//! The 33 entries of the Zig Reg table are generated from `seam.decl` by stz_bridgegen, in its order.

#[path = "../../gpu/src/ffi_c.rs"]
pub mod ffi_c;
#[path = "../../gpu/src/gpu_text.rs"]
pub mod gpu_text;
#[path = "../../gpu/src/zig_fmt.rs"]
pub mod zig_fmt;

pub mod gui;
pub mod gui_font;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered, in the Zig Reg table's order.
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
