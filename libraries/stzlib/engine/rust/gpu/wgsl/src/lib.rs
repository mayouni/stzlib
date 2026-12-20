//! stz_wgsl: the port of engine/src/gpu_wgsl.zig at stzlib 9f08c4dec -- the W-string -> WGSL transpiler, the spec
//! interpreter and its sanitizer, and the fragment stage -- as a crate of its own, so the two places the Zig compiles
//! gpu_wgsl.zig into read ONE Rust source (RUSTPORT-WASM-01):
//!
//! * stz_gpu.dll (ring_bridge_gpu.zig), which re-exports these three modules under the paths they always had there
//!   (`stz_gpu::wgsl`, `stz_gpu::wgsl_interp`, `stz_gpu::wgsl_fragment`), so its bridge, its checker and its fuzzer
//!   name them unchanged;
//! * stz.wasm (stz_wasm_entry.zig), the browser build, for wasm32, where stz_gpu cannot go (it links HarfBuzz, C++,
//!   and loads wgpu at run time).
//!
//! Pure Rust: the standard library and stz_gpunum (the number conversions, which stz_gpucore re-exports as `num`);
//! no C, no call to the system, no device. The three files were parts D1 and D2 of GPU-SPLIT-01 in stz_gpu's `src/`
//! and moved here as they were; their own heads say what each ports and where each differs from the Zig.
//! `host` (gpu_host.zig, the host contract's numbers: pure arithmetic) joined them from stz_gpu's `src/` with
//! GPUOPS-SHARED-01, so the checker stz_gpuops and the browser build read it here.

// the host contract's numbers (gpu_host.zig), which the checker, the fuzzer and the browser build all ask
pub mod host;
pub mod wgsl;
// part D2: the spec interpreter and its sanitizer, the fragment stage
pub mod wgsl_fragment;
pub mod wgsl_interp;
