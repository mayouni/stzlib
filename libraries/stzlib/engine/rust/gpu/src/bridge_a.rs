//! Part A's bridge functions that do more than call the lifecycle layer: each is ring_bridge_gpu.zig's own at stzlib
//! 9f08c4dec (its doc line names the registered name). The rest of part A's names call stz_gpucore::gpu directly
//! (seam.decl).

use crate::gpu;

/// stzenginegpuinit(cPath): load wgpu-native from the path and open a device; 1 when one is open, 0 otherwise.
pub fn init(path: &[u8]) -> i32 {
    // the Zig bridge hands the path on as a NUL-terminated copy, so the path ends at its first NUL byte
    let end = path.iter().position(|&b| b == 0).unwrap_or(path.len());
    gpu::stz_gpu_init(&path[..end])
}

/// stzenginegpushutdown(): the device goes; answers 1.
pub fn shutdown() -> i32 {
    gpu::stz_gpu_shutdown();
    1
}

/// stzenginegpucountersreset(): every counter back to 0 but the live gauges; answers 1.
pub fn counters_reset() -> i32 {
    gpu::stz_gpu_counters_reset();
    1
}

/// stzenginegpuerrorclear(): both error slots emptied; answers 1.
pub fn error_clear() -> i32 {
    gpu::stz_gpu_error_clear();
    1
}

/// stzenginegpubufferfilli32(id, nValue, nCount): nCount i32s of one value, little-endian; a status. 0 items is
/// BAD_ARG before anything else, as the bridge answers; the bytes are made only once the device, the id and the size
/// are checked (the Zig makes them first, and answers BAD_ARG when it cannot).
pub fn buffer_fill_i32(id: i64, value: i32, count: usize) -> i32 {
    if count == 0 {
        return gpu::BAD_ARG;
    }
    let Some(nbytes) = count.checked_mul(4) else {
        return gpu::BAD_ARG;
    };
    gpu::stz_gpu_buffer_write_with(id, nbytes, || value.to_le_bytes().repeat(count))
}

/// stzenginegpucalibset(cOp, nThreshold): set the op's crossover explicitly; answers 1.
pub fn calib_set(name: &[u8], threshold: f64) -> i32 {
    gpu::stz_gpu_calib_set(name, threshold);
    1
}

/// stzenginegpucalibfill(cOp, nThreshold): fill the op's crossover where none is set; answers 1.
pub fn calib_fill(name: &[u8], threshold: f64) -> i32 {
    gpu::stz_gpu_calib_fill(name, threshold);
    1
}

/// stzenginegpucalibsetshaped(cOp, n, d, nRatio): record the ratio of the class of (n, d) explicitly; answers 1.
pub fn calib_set_shaped(name: &[u8], n: f64, d: f64, ratio: f64) -> i32 {
    gpu::stz_gpu_calib_set_shaped(name, n, d, ratio);
    1
}

/// stzenginegpucalibfillshaped(cOp, n, d, nRatio): the same where the class is unmeasured; answers 1.
pub fn calib_fill_shaped(name: &[u8], n: f64, d: f64, ratio: f64) -> i32 {
    gpu::stz_gpu_calib_fill_shaped(name, n, d, ratio);
    1
}
