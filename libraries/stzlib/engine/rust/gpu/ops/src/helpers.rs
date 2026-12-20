//! What the checker, the op library and their callers share: the thin wrappers over the lifecycle layer that
//! gpu_ops.zig, gpu_verify.zig and the device modules of the stats and neural libraries each write for themselves in
//! the Zig, in one copy (they were stz_gpu's bridge_f.rs, stz_neural's ops.rs and stz_stats's gpu_verify.rs).

use stz_gpucore::gpu;
use stz_gpucore::num::f64_of_usize;

/// The kernel of this WGSL; 0 when it does not compile (or there is no device).
pub fn compile(text: &str) -> i64 {
    gpu::stz_gpu_kernel_compile(text.as_bytes())
}

/// A buffer of `nbytes`; 0 when none could be made (no device, too large, or a size past what the layer takes).
pub fn new_buffer(nbytes: usize) -> i64 {
    gpu::stz_gpu_buffer_new(f64_of_usize(nbytes)).unwrap_or(0)
}

pub fn free_buffer(id: i64) {
    if id != 0 {
        let _ = gpu::stz_gpu_buffer_free(id);
    }
}

/// A device buffer freed when it goes out of scope: the Zig's `defer ... buffer_free(id)`. An id of 0 is no buffer.
pub struct Owned(pub i64);

impl Drop for Owned {
    fn drop(&mut self) {
        free_buffer(self.0);
    }
}

/// The ops family's dispatch: the params at @binding(1), the buffers from @binding(2), `wx` workgroups along x.
/// The layer refuses only a workgroup count it cannot hold, which no count of its callers is: answered BAD_ARG.
pub fn dispatch_p(kernel: i64, p: &[u8], bufs: &[i64], wx: usize) -> i32 {
    gpu::stz_gpu_dispatch_params(kernel, p, bufs, f64_of_usize(wx), 1.0).unwrap_or(gpu::BAD_ARG)
}

/// STALE for an id that is not live, BAD_ARG for a buffer smaller than `nbytes` (or a size past usize, which no
/// buffer reaches), else OK.
pub fn check_bytes(id: i64, nbytes: Option<usize>) -> i32 {
    let sz = gpu::stz_gpu_buffer_size(id);
    if sz < 0.0 {
        return gpu::STALE;
    }
    match nbytes {
        Some(nb) if f64_of_usize(nb) <= sz => gpu::OK,
        _ => gpu::BAD_ARG,
    }
}

/// The ops' refusal for want of a device, counted where it is refused: FALLBACK when there is no device.
pub fn no_device() -> bool {
    if gpu::stz_gpu_is_available() == 0 {
        gpu::count_fallback();
        return true;
    }
    false
}

// ---- an argument read as a whole number ------------------------------------------------------------------------------

/// A number the Zig converts with @intFromFloat, read by the seam's input rule: a whole number of a u64, or refused
/// (the Zig truncates a fraction, and stops the host on NaN, an infinity, a negative number or one past the type).
/// The foundries of the stats and neural libraries read their own arguments this way before they call the checker.
pub fn whole_u64(v: f64, what: &str) -> Result<u64, String> {
    if v.is_finite() && v.fract() != 0.0 {
        return Err(format!("{what} is {v}, which is no whole number"));
    }
    stz_seam::exact_u64(v).ok_or_else(|| format!("{what} is {v}, outside the range of an unsigned 64-bit integer"))
}

/// whole_u64 for a size.
pub fn whole_usize(v: f64, what: &str) -> Result<usize, String> {
    let x = whole_u64(v, what)?;
    usize::try_from(x).map_err(|_| format!("{what} is {v}, past the largest size of this machine"))
}

/// whole_u64 for a u32.
pub fn whole_u32(v: f64, what: &str) -> Result<u32, String> {
    let x = whole_u64(v, what)?;
    u32::try_from(x).map_err(|_| format!("{what} is {v}, outside the range of an unsigned 32-bit integer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_follow_the_input_rule() {
        assert_eq!(whole_usize(3.0, "x"), Ok(3));
        assert!(whole_usize(2.5, "x").is_err());
        assert!(whole_usize(f64::INFINITY, "x").is_err());
        assert!(whole_usize(-1.0, "x").is_err());
        assert!(whole_u32(4_294_967_296.0, "x").is_err());
        // @max(x, 1) with Zig's NaN rule, as the gates apply it
        assert_eq!(whole_usize(f64::NAN.max(1.0), "x"), Ok(1));
    }
}
