//! stz_gpuops: the GPU result checker and the GPU op library as ONE crate (GPUOPS-SHARED-01), the ports of
//! engine/src/gpu_verify.zig and engine/src/gpu_ops.zig at stzlib 9f08c4dec.
//!
//! The Zig engine compiles those two files into three DLLs (stz_gpu, stz_stats, stz_neural). The Rust engine carried
//! three copies of the checker and two of the op library until this crate; the three libraries now read one source:
//!
//! * stz_gpu re-exports `ops` as `gpu_ops` and `verify` as `gpu_verify`, the paths its bridge and its modules always
//!   named, and its part F (bridge_f) reads `helpers`;
//! * stz_stats calls `verify` from its k-NN foundry and `helpers` from its three device modules;
//! * stz_neural calls `verify` from its attention foundry and `ops` from its router, backbone and vision tower.
//!
//! Each library that links this crate has its own copy of its state (the checker's floors and result slots, the op
//! library's variant table), as each Zig DLL has its own, and as each has its own stz_gpucore.
//!
//! * `helpers` -- what the checker, the op library and their callers share: compile, buffers, the ops family's
//!   dispatch, the size check, the device gate, and the whole-number reading of an argument;
//! * `ops` -- the op library;
//! * `verify` -- the checker. Its NaN margin is the host contract's, `stz_wgsl::host`, and its copy and peak kernels
//!   are `stz_wgsl::wgsl`'s.

pub mod helpers;
pub mod ops;
pub mod verify;
