//! stz_ggml -- the vendored ggml (0.29.0 with Softanza's patches, CPU only, x86), built as the engine's build.zig
//! builds it at stzlib 9f08c4dec, and declared by hand for the groups that call it: matrix (neural_matmul.zig's
//! product) and neural (neural.zig, neural_backbone.zig, neural_embed.zig, neural_gen.zig, neural_gpu.zig,
//! neural_vit.zig, ocr_graph.zig, gguf_export.zig). One crate, so the two libraries link one ggml built one way.
//!
//! Every function those Zig files call through `@cImport("ggml.h" ...)` is declared in `ffi`, read from
//! vendor/ggml/include (ggml.h, ggml-cpu.h, gguf.h, ggml-alloc.h, ggml-backend.h). The structures a caller reads or
//! builds -- ggml_tensor, ggml_init_params, ggml_cplan, gguf_init_params, ggml_type_traits -- are declared field by
//! field; their sizes and offsets, and every constant here, are asserted twice: below, of these declarations, at
//! compile time; and in build.rs, of the headers, by the C compiler, before ggml is compiled. A difference stops the
//! build.
//!
//! The patched traits.cpp offers every MUL_MAT node to `stz_neural_gpu_try_mul_mat` first. With the default feature
//! `gpu-hook-stub` this crate answers 0 there, so every product stays on ggml's CPU kernels -- stz_matrix's stub in
//! neural_matmul.zig; a library with its own GPU path (stz_neural) turns the feature off and exports its own.

pub mod ffi;
#[cfg(feature = "two-levels")]
pub mod level;

/// The hook the patched traits.cpp calls for each MUL_MAT node (`extern "C" int stz_neural_gpu_try_mul_mat(int ith,
/// struct ggml_tensor * op)`): 0, "not taken here", so ggml computes the product on the CPU.
#[cfg(feature = "gpu-hook-stub")]
#[unsafe(no_mangle)]
pub extern "C" fn stz_neural_gpu_try_mul_mat(_ith: std::ffi::c_int, _op: *mut ffi::GgmlTensor) -> std::ffi::c_int {
    0
}

#[cfg(test)]
mod tests {
    use crate::ffi::*;
    use std::ptr;

    /// A small product through ggml, as neural_matmul.zig builds it: (2 x 3) * (3 x 2), small integers, exact in f32.
    #[test]
    fn a_product_through_ggml() {
        // SAFETY: the calls follow ggml.h: a context is made, two tensors are made in it and filled through their data
        // pointers (ne0 * ne1 f32 each, contiguous), the product's graph is planned and computed, and the context freed.
        unsafe {
            let ctx = ggml_init(GgmlInitParams { mem_size: 4 << 20, mem_buffer: ptr::null_mut(), no_alloc: false });
            assert!(!ctx.is_null());
            // X = B transposed into columns (k = 3, n = 2), Y = A's rows (k = 3, m = 2)
            let x = ggml_new_tensor_2d(ctx, GGML_TYPE_F32, 3, 2);
            let y = ggml_new_tensor_2d(ctx, GGML_TYPE_F32, 3, 2);
            let xd = std::slice::from_raw_parts_mut((*x).data.cast::<f32>(), 6);
            let yd = std::slice::from_raw_parts_mut((*y).data.cast::<f32>(), 6);
            xd.copy_from_slice(&[7.0, 9.0, 11.0, 8.0, 10.0, 12.0]);
            yd.copy_from_slice(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
            let r = ggml_mul_mat(ctx, x, y);
            let g = ggml_new_graph(ctx);
            ggml_build_forward_expand(g, r);
            let mut plan = ggml_graph_plan(g, 4, ptr::null_mut());
            let mut work = vec![0u8; plan.work_size];
            if plan.work_size > 0 {
                plan.work_data = work.as_mut_ptr();
            }
            assert_eq!(ggml_graph_compute(g, &raw mut plan), GGML_STATUS_SUCCESS);
            assert_eq!((*r).ne[0], 2);
            assert_eq!((*r).ne[1], 2);
            let rd = std::slice::from_raw_parts((*r).data.cast::<f32>(), 4);
            assert_eq!(rd, &[58.0, 64.0, 139.0, 154.0]);
            ggml_free(ctx);
        }
    }

    #[test]
    fn the_version_is_the_engines() {
        // SAFETY: ggml_version answers a static C string.
        let v = unsafe { std::ffi::CStr::from_ptr(ggml_version()) };
        assert_eq!(v.to_str().unwrap(), "0.0.0-stz");
    }
}
