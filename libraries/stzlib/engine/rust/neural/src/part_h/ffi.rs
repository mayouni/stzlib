//! The ggml.h functions part H calls that stz_ggml does not declare (whisper.zig's encoder and decoder), declared here
//! from vendor/ggml/include/ggml.h at 0.29.0 and listed in the part's report.

use std::ffi::c_int;
use stz_ggml::ffi::{GgmlContext, GgmlTensor, ggml_type};

unsafe extern "C" {
    pub fn ggml_new_tensor(ctx: *mut GgmlContext, type_: ggml_type, n_dims: c_int, ne: *const i64) -> *mut GgmlTensor;
    pub fn ggml_dup_tensor(ctx: *mut GgmlContext, src: *const GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_set_output(tensor: *mut GgmlTensor);
    pub fn ggml_conv_1d(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor, s0: c_int, p0: c_int, d0: c_int)
    -> *mut GgmlTensor;
    pub fn ggml_diag_mask_inf(ctx: *mut GgmlContext, a: *mut GgmlTensor, n_past: c_int) -> *mut GgmlTensor;
}
