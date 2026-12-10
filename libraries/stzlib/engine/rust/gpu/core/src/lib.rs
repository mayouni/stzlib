//! stz_gpucore: the GPU plane's shared machinery, gpu.zig at stzlib 9f08c4dec -- wgpu-native loaded at run time, the
//! instance, adapters and device, the GPU lease, the generation-keyed id tables of buffers, textures and kernels,
//! the WGSL compile cache, dispatch, batches, frames, calibration, counters and error slots.
//!
//! stz_gpu is its first consumer; stz_neural and stz_stats carry the same code in the Zig engine and will depend on
//! this crate, as hashmap and value depend on value/core. Each library that links it has its own copy of the state,
//! as each Zig DLL has its own.
//!
//! * `wgpu` -- the C interface of wgpu-native v29.0.1.1 that the group calls, declared by hand from its headers;
//! * `win` -- the Windows functions declared by hand (loading a library, the lease's byte lock);
//! * `gpu` -- the lifecycle layer itself;
//! * `num` -- the number conversions, each as the Zig makes it: the pure crate stz_gpunum (gpu/num), re-exported
//!   under its old path, which stz_wgsl and stz.wasm read too (RUSTPORT-WASM-01).

pub mod gpu;
pub use stz_gpunum as num;
pub mod win;
pub mod wgpu;
