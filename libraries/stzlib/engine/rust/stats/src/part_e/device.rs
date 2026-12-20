//! What the three device modules (tsne_gpu, umap_gpu, kmeans_gpu) share: each Zig file carries its own copy of the
//! few it needs.
//!
//! The checker (`verify`: stz_gpu_wake before a fit's first dispatch, stz_gpu_verify and its result slots for
//! umap_gpu's k-NN foundry) and the device helpers (compile, buffers, the ops family's dispatch, the whole-number
//! reading of an argument) are the shared crate stz_gpuops (GPUOPS-SHARED-01), the one port of gpu_verify.zig that
//! stz_gpu and stz_neural read too; they are named here under the names these modules always called them by. Until
//! that crate, this library carried its own port of the part of gpu_verify.zig it calls (part_e/gpu_verify.rs).
//!
//! The device layer is stz_gpucore (gpu.zig's port); the stats library links its own copy, and its own copy of the
//! checker's state, as the Zig DLL compiles its own gpu.zig and gpu_verify.zig. The compute-peak pin and the declared
//! FLOPs are state the verdict reads; their setters have no bridge in the stats library, so both stay 0 here, as they
//! do in the Zig DLL.
//!
//! What is this file's own: the conversions between host numbers and a device buffer's bytes.

pub(super) use stz_gpuops::helpers::{
    Owned, compile, dispatch_p as dispatch, free_buffer as free_buf, new_buffer, whole_u32, whole_u64, whole_usize,
};
pub(super) use stz_gpuops::verify;

/// n values of `v`, or None when the room cannot be had (the Zig's `alloc.alloc(...) catch`).
pub(super) fn try_vec<T: Clone>(n: usize, v: T) -> Option<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).ok()?;
    out.resize(n, v);
    Some(out)
}

/// The bytes of f64 values as f32 (the Zig's @floatCast into an f32 slice, then @ptrCast to bytes); None when the room
/// cannot be had.
pub(super) fn f32_bytes_from(src: &[f64]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(src.len().checked_mul(4)?).ok()?;
    for &v in src {
        out.extend_from_slice(&stz_gpucore::num::f32_of(v).to_ne_bytes());
    }
    Some(out)
}

pub(super) fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

pub(super) fn u32_bytes(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

pub(super) fn f32s_of(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub(super) fn u32s_of(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// FNV-1a, 64 bits: the kernels' texts are checked against the Zig's by length and this hash.
    pub(crate) fn fnv(s: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in s.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    #[test]
    fn numbers_cross_into_a_buffer_as_their_bytes() {
        assert_eq!(f32_bytes_from(&[1.0, -2.5]), Some(f32_bytes(&[1.0, -2.5])));
        assert_eq!(f32s_of(&f32_bytes(&[0.5, 3.0])), vec![0.5, 3.0]);
        assert_eq!(u32s_of(&u32_bytes(&[7, 4_000_000_000])), vec![7, 4_000_000_000]);
        assert_eq!(try_vec(3, 0u8), Some(vec![0, 0, 0]));
    }

    #[test]
    fn without_a_device_the_shared_checker_measures_nothing() {
        // no Init has run in this process: Wake dispatches nothing and the result slots answer 0 outside the table
        assert_eq!(verify::stz_gpu_wake(400.0), Ok(0));
        assert_eq!(verify::stz_gpu_verify_result(-1), 0.0);
        assert_eq!(verify::stz_gpu_verify_result(32), 0.0);
    }
}
