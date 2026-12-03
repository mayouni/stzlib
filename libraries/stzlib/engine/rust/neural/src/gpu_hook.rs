//! The hook the vendored ggml calls for every MUL_MAT node (NEURAL-SPLIT-01: the symbol is part A1's, the route part I's).
//!
//! Softanza's patch to ggml's traits.cpp offers each matrix product to `stz_neural_gpu_try_mul_mat` before ggml's CPU
//! kernel runs it, on every worker thread; an answer of 1 means "computed here", 0 "not taken". stz_ggml is built for
//! this library without its stub (`default-features = false`), so the library exports the hook itself, and it hands
//! every node to part I's router (`part_i::router::try_mul_mat`, neural_gpu.zig's): a product of a resident weight's
//! shape and at least the threshold's work (m * k * n, 1.5e9 by default) runs on the wgpu plane when a device is
//! there; any other product, and every product when no device starts, stays ggml's, on the CPU.

use std::ffi::c_int;
use stz_ggml::ffi::GgmlTensor;

/// `extern "C" int stz_neural_gpu_try_mul_mat(int ith, struct ggml_tensor * op)`: 1 when part I's router computes the
/// node (or is computing it, on a thread other than 0), 0 when ggml's CPU kernel keeps it.
#[unsafe(no_mangle)]
pub extern "C" fn stz_neural_gpu_try_mul_mat(ith: c_int, op: *mut GgmlTensor) -> c_int {
    crate::part_i::router::try_mul_mat(ith, op)
}
