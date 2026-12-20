//! stz_gpu -- the Rust twin of the engine's GPU group (`engine/src/ring_bridge_gpu.zig` and the 26 files of its
//! import closure, stzlib 9f08c4dec), behind the seam Haro loads the Zig library through.
//!
//! Ported in eleven parts (GPU-SPLIT-01), in the order A, B, D1, D2, G, E, F, H, C, I, J: A the lifecycle layer
//! (gpu.zig) and the frame; B the colour science, host contract, 3D math, meshes and PNG codec; C shaped text and
//! the glyph atlas (harfbuzz, SheenBidi: waits for C++ in stz_cbuild, RUSTPORT-CPP-01); D1 the WGSL transpiler; D2 the
//! WGSL interpreter, fragment generator and spec readers; E the op library and foundry; F scan, compact, sort,
//! segmented scan, FFT, SpMV; G the checker; H the fuzzer; I render passes, surfaces and the 3D scene; J the 2D scene.
//!
//! The lifecycle layer itself is the crate stz_gpucore (gpu/core), shared with stz_neural and stz_stats, which carry
//! the same code in the Zig engine; it is re-exported here as `gpu`, the name the Zig's modules import it by. Each
//! part owns its own module files; seam.decl, this file, bridge_a.rs and native_a.rs are part A's, and a later part
//! edited seam.decl only to replace its own names' lines.
//!
//! The 258 entries of the Zig Reg table are generated from `seam.decl` by stz_bridgegen, every one now ported (the
//! names that take or answer a list are natives written by hand, native_*.rs). Until the last part landed, the names
//! not yet ported were the refusing natives of a skeleton module, which went with its last name.
//!
//! Library code calls 178 of the 258 names (31 of part A's), by this rule (GPU-SPLIT-01): a name is called when
//! `git grep -o -i -E "stzengine(gpu|color|png)\w*" 9f08c4dec -- "libraries/stzlib/base/*.haro"
//! "libraries/stzlib/base/*.ring"` finds it in a file whose path holds no `/test/` or `/tests/` folder. The engine's
//! own loader (engine/stz_gpu.haro, which names every entry) is outside base/ and not counted; nor are the tests.

pub use stz_gpucore::gpu;

pub mod bridge_a;
pub mod native_a;
// parts D1 and D2: the transpiler, the spec interpreter and its sanitizer, the fragment stage -- the pure crate
// stz_wgsl (gpu/wgsl), which stz.wasm compiles in too, re-exported under the paths they had here (RUSTPORT-WASM-01)
pub use stz_wgsl::{wgsl, wgsl_fragment, wgsl_interp};

// GPUOPS-SHARED-01: the host contract (part B) is stz_wgsl's, and the op library (part E) and the checker (part G)
// are the crate stz_gpuops (gpu/ops), shared with stz_stats and stz_neural -- each re-exported under the path it had
// here, so the bridge, the natives and the other parts name them unchanged
pub use stz_gpuops::{ops as gpu_ops, verify as gpu_verify};
pub use stz_wgsl::host as gpu_host;

// part B: the colour science, the host contract, 3D math, meshes and the PNG codec (zlib and stb_image)
pub mod bridge_b;
pub mod color;
pub mod ffi_b;
pub mod gpu_math;
pub mod gpu_mesh;
pub mod native_b;
pub mod png_encode;
pub mod render_cpu;
pub mod zparse;

// part F: scan, compact, sort, segmented scan, FFT and SpMV
pub mod bridge_f;
pub mod gpu_compact;
pub mod gpu_fft;
pub mod gpu_scan;
pub mod gpu_segscan;
pub mod gpu_sort;
pub mod gpu_spmv;

// part G: the checker's natives (the checker itself is stz_gpuops's `verify`, above)
pub mod native_g;

// part H: the random-kernel fuzz (fuzzrun reads part D1's transpiler and part D2's interpreter)
pub mod gpu_fuzz;

// part C: shaped text and the glyph atlas (HarfBuzz and SheenBidi, C++ inside the DLL: engine/rust/CPP-TARGET.md)
pub mod bridge_c;
pub mod ffi_c;
pub mod gpu_atlas;
pub mod gpu_text;
/// Zig's `{d:.N}` of an f64, shared by gpu_scene.rs and gpu_text.rs (and compiled by stz_gui with gpu_text.rs).
pub mod zig_fmt;

// part E: the foundry, and the bridge of the op library and the variant table (the foundry runs under part G's
// checker; the op library itself is stz_gpuops's `ops`, above)
pub mod bridge_e;
pub mod gpu_foundry;
pub mod native_e;

// part I: render passes, surfaces and the 3D scene
pub mod bridge_i;
pub mod gpu_render;
pub mod gpu_scene3d;
pub mod gpu_surface;
pub mod native_i;

// part J: the 2D scene
pub mod bridge_j;
pub mod gpu_scene;
pub mod native_j;
// The colour name that takes a list (stzlib d4868a85a).
pub mod native_k;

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
