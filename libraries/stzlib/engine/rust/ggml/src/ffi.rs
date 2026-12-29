//! The ggml and gguf functions the matrix and neural groups call, declared by hand from vendor/ggml/include at
//! 0.29.0 (ggml.h, ggml-cpu.h, gguf.h, ggml-alloc.h, ggml-backend.h): every `c.ggml_*` and `c.gguf_*` name of
//! neural_matmul.zig, neural.zig, neural_backbone.zig, neural_embed.zig, neural_gen.zig, neural_gpu.zig,
//! neural_vit.zig, ocr_graph.zig and gguf_export.zig at stzlib 9f08c4dec, the functions gguf_read.zig declares for
//! itself (its typed getters, `extern fn`), gguf_find_tensor (the GGUF export's check for a name already added), and
//! the structures and constants they use.
//!
//! The sizes and field offsets of the structures, and the constants, are asserted here at compile time; build.rs
//! asserts the same numbers of the headers with the C compiler (`LAYOUT`).

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};
use std::mem::{offset_of, size_of};

// ---- opaque structures

macro_rules! opaque {
    ($($name:ident),*) => {$(
        #[repr(C)]
        pub struct $name {
            _opaque: [u8; 0],
        }
    )*};
}
opaque!(GgmlContext, GgmlCgraph, GgufContext, GgmlThreadpool, GgmlBackendBuffer, GgmlBackendBufferType, GgmlGallocr);

/// `ggml_backend_buffer_type_t`
pub type ggml_backend_buffer_type_t = *mut GgmlBackendBufferType;
/// `ggml_backend_buffer_t`
pub type ggml_backend_buffer_t = *mut GgmlBackendBuffer;
/// `ggml_gallocr_t`
pub type ggml_gallocr_t = *mut GgmlGallocr;

// ---- constants (ggml.h, gguf.h)

pub const GGML_MAX_DIMS: usize = 4;
pub const GGML_MAX_SRC: usize = 10;
pub const GGML_MAX_NAME: usize = 64;
pub const GGML_MAX_OP_PARAMS: usize = 64;
pub const GGML_MEM_ALIGN: usize = 16;
pub const GGML_DEFAULT_N_THREADS: c_int = 4;
pub const GGML_DEFAULT_GRAPH_SIZE: usize = 2048;

/// `enum ggml_type` (an int)
pub type ggml_type = c_int;
pub const GGML_TYPE_F32: ggml_type = 0;
pub const GGML_TYPE_F16: ggml_type = 1;
pub const GGML_TYPE_Q8_0: ggml_type = 8;
pub const GGML_TYPE_I32: ggml_type = 26;

/// `enum ggml_op` (an int)
pub type ggml_op = c_int;
pub const GGML_OP_NONE: ggml_op = 0;
pub const GGML_OP_MUL_MAT: ggml_op = 29;

/// `enum ggml_op_pool`
pub type ggml_op_pool = c_int;
pub const GGML_OP_POOL_MAX: ggml_op_pool = 0;
pub const GGML_OP_POOL_AVG: ggml_op_pool = 1;

/// `enum ggml_status`
pub type ggml_status = c_int;
pub const GGML_STATUS_SUCCESS: ggml_status = 0;

pub const GGML_ROPE_TYPE_NORMAL: c_int = 0;
pub const GGML_ROPE_TYPE_NEOX: c_int = 2;

/// `enum ggml_scale_mode` and `enum ggml_scale_flag`, combined in ggml_interpolate's `mode`
pub const GGML_SCALE_MODE_NEAREST: u32 = 0;
pub const GGML_SCALE_MODE_BILINEAR: u32 = 1;
pub const GGML_SCALE_MODE_COUNT: u32 = 3;
pub const GGML_SCALE_FLAG_ANTIALIAS: u32 = 1 << 9;

/// `enum gguf_type`
pub type gguf_type = c_int;
pub const GGUF_TYPE_UINT8: gguf_type = 0;
pub const GGUF_TYPE_INT8: gguf_type = 1;
pub const GGUF_TYPE_UINT16: gguf_type = 2;
pub const GGUF_TYPE_INT16: gguf_type = 3;
pub const GGUF_TYPE_UINT32: gguf_type = 4;
pub const GGUF_TYPE_INT32: gguf_type = 5;
pub const GGUF_TYPE_FLOAT32: gguf_type = 6;
pub const GGUF_TYPE_BOOL: gguf_type = 7;
pub const GGUF_TYPE_STRING: gguf_type = 8;
pub const GGUF_TYPE_ARRAY: gguf_type = 9;
pub const GGUF_TYPE_UINT64: gguf_type = 10;
pub const GGUF_TYPE_INT64: gguf_type = 11;
pub const GGUF_TYPE_FLOAT64: gguf_type = 12;

/// gguf.h: the alignment of a file that names none, and the version gguf_init_empty writes
pub const GGUF_DEFAULT_ALIGNMENT: usize = 32;
pub const GGUF_VERSION: u32 = 3;

// ---- structures

/// `struct ggml_tensor` (ggml.h)
#[repr(C)]
pub struct GgmlTensor {
    pub type_: ggml_type,
    pub buffer: *mut GgmlBackendBuffer,
    pub ne: [i64; GGML_MAX_DIMS],
    pub nb: [usize; GGML_MAX_DIMS],
    pub op: ggml_op,
    pub op_params: [i32; GGML_MAX_OP_PARAMS / 4],
    pub flags: i32,
    pub src: [*mut GgmlTensor; GGML_MAX_SRC],
    pub view_src: *mut GgmlTensor,
    pub view_offs: usize,
    pub data: *mut c_void,
    pub name: [c_char; GGML_MAX_NAME],
    pub extra: *mut c_void,
    pub padding: [c_char; 8],
}

/// `struct ggml_init_params` (ggml.h)
#[repr(C)]
pub struct GgmlInitParams {
    pub mem_size: usize,
    pub mem_buffer: *mut c_void,
    pub no_alloc: bool,
}

/// `ggml_abort_callback`
pub type ggml_abort_callback = Option<unsafe extern "C" fn(data: *mut c_void) -> bool>;

/// `struct ggml_cplan` (ggml-cpu.h)
#[repr(C)]
pub struct GgmlCplan {
    pub work_size: usize,
    pub work_data: *mut u8,
    pub n_threads: c_int,
    pub threadpool: *mut GgmlThreadpool,
    pub abort_callback: ggml_abort_callback,
    pub abort_callback_data: *mut c_void,
    pub use_ref: bool,
}

/// `struct gguf_init_params` (gguf.h)
#[repr(C)]
pub struct GgufInitParams {
    pub no_alloc: bool,
    pub ctx: *mut *mut GgmlContext,
}

/// `ggml_to_float_t`
pub type ggml_to_float_t = Option<unsafe extern "C" fn(x: *const c_void, y: *mut f32, k: i64)>;
/// `ggml_from_float_t`
pub type ggml_from_float_t = Option<unsafe extern "C" fn(x: *const f32, y: *mut c_void, k: i64)>;

/// `struct ggml_type_traits` (ggml.h)
#[repr(C)]
pub struct GgmlTypeTraits {
    pub type_name: *const c_char,
    pub blck_size: i64,
    pub blck_size_interleave: i64,
    pub type_size: usize,
    pub is_quantized: bool,
    pub to_float: ggml_to_float_t,
    pub from_float_ref: ggml_from_float_t,
}

// ---- the layout, asserted (the same numbers build.rs asserts of the headers)

const _: () = {
    assert!(size_of::<GgmlTensor>() == 336);
    assert!(offset_of!(GgmlTensor, type_) == 0);
    assert!(offset_of!(GgmlTensor, buffer) == 8);
    assert!(offset_of!(GgmlTensor, ne) == 16);
    assert!(offset_of!(GgmlTensor, nb) == 48);
    assert!(offset_of!(GgmlTensor, op) == 80);
    assert!(offset_of!(GgmlTensor, op_params) == 84);
    assert!(offset_of!(GgmlTensor, flags) == 148);
    assert!(offset_of!(GgmlTensor, src) == 152);
    assert!(offset_of!(GgmlTensor, view_src) == 232);
    assert!(offset_of!(GgmlTensor, view_offs) == 240);
    assert!(offset_of!(GgmlTensor, data) == 248);
    assert!(offset_of!(GgmlTensor, name) == 256);
    assert!(offset_of!(GgmlTensor, extra) == 320);
    assert!(offset_of!(GgmlTensor, padding) == 328);
    assert!(size_of::<GgmlInitParams>() == 24);
    assert!(offset_of!(GgmlInitParams, mem_size) == 0);
    assert!(offset_of!(GgmlInitParams, mem_buffer) == 8);
    assert!(offset_of!(GgmlInitParams, no_alloc) == 16);
    assert!(size_of::<GgmlCplan>() == 56);
    assert!(offset_of!(GgmlCplan, work_size) == 0);
    assert!(offset_of!(GgmlCplan, work_data) == 8);
    assert!(offset_of!(GgmlCplan, n_threads) == 16);
    assert!(offset_of!(GgmlCplan, threadpool) == 24);
    assert!(offset_of!(GgmlCplan, abort_callback) == 32);
    assert!(offset_of!(GgmlCplan, abort_callback_data) == 40);
    assert!(offset_of!(GgmlCplan, use_ref) == 48);
    assert!(size_of::<GgufInitParams>() == 16);
    assert!(offset_of!(GgufInitParams, no_alloc) == 0);
    assert!(offset_of!(GgufInitParams, ctx) == 8);
    assert!(size_of::<GgmlTypeTraits>() == 56);
    assert!(offset_of!(GgmlTypeTraits, type_name) == 0);
    assert!(offset_of!(GgmlTypeTraits, blck_size) == 8);
    assert!(offset_of!(GgmlTypeTraits, blck_size_interleave) == 16);
    assert!(offset_of!(GgmlTypeTraits, type_size) == 24);
    assert!(offset_of!(GgmlTypeTraits, is_quantized) == 32);
    assert!(offset_of!(GgmlTypeTraits, to_float) == 40);
    assert!(offset_of!(GgmlTypeTraits, from_float_ref) == 48);
    assert!(size_of::<ggml_type>() == 4);
    assert!(size_of::<bool>() == 1);
};

// ---- the functions

/// The two calls into ggml's arithmetic, through the choice of a processor level.
#[cfg(feature = "two-levels")]
pub use crate::level::{ggml_graph_compute, ggml_graph_plan};

unsafe extern "C" {
    // context and memory (ggml.h)
    pub fn ggml_init(params: GgmlInitParams) -> *mut GgmlContext;
    pub fn ggml_free(ctx: *mut GgmlContext);
    pub fn ggml_get_mem_size(ctx: *const GgmlContext) -> usize;
    pub fn ggml_get_mem_buffer(ctx: *const GgmlContext) -> *mut c_void;
    pub fn ggml_tensor_overhead() -> usize;
    /// how many of ggml's requests found no memory since the process began (our patch, NEURAL-NOMEMORY-01)
    pub safe fn stz_ggml_alloc_failures() -> c_int;
    pub fn ggml_graph_overhead_custom(size: usize, grads: bool) -> usize;
    pub fn ggml_version() -> *const c_char;
    pub fn ggml_type_name(type_: ggml_type) -> *const c_char;
    pub fn ggml_op_desc(t: *const GgmlTensor) -> *const c_char;
    pub fn ggml_get_type_traits(type_: ggml_type) -> *const GgmlTypeTraits;

    // tensors
    pub fn ggml_new_tensor_1d(ctx: *mut GgmlContext, type_: ggml_type, ne0: i64) -> *mut GgmlTensor;
    pub fn ggml_new_tensor_2d(ctx: *mut GgmlContext, type_: ggml_type, ne0: i64, ne1: i64) -> *mut GgmlTensor;
    pub fn ggml_new_tensor_3d(ctx: *mut GgmlContext, type_: ggml_type, ne0: i64, ne1: i64, ne2: i64) -> *mut GgmlTensor;
    pub fn ggml_new_tensor_4d(ctx: *mut GgmlContext, type_: ggml_type, ne0: i64, ne1: i64, ne2: i64, ne3: i64)
    -> *mut GgmlTensor;
    pub fn ggml_get_tensor(ctx: *mut GgmlContext, name: *const c_char) -> *mut GgmlTensor;
    pub fn ggml_get_first_tensor(ctx: *const GgmlContext) -> *mut GgmlTensor;
    pub fn ggml_get_next_tensor(ctx: *const GgmlContext, tensor: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_set_name(tensor: *mut GgmlTensor, name: *const c_char) -> *mut GgmlTensor;
    pub fn ggml_nelements(tensor: *const GgmlTensor) -> i64;
    pub fn ggml_nbytes(tensor: *const GgmlTensor) -> usize;
    pub fn ggml_element_size(tensor: *const GgmlTensor) -> usize;
    pub fn ggml_is_contiguous(tensor: *const GgmlTensor) -> bool;
    pub fn ggml_is_transposed(tensor: *const GgmlTensor) -> bool;
    pub fn ggml_can_repeat(t0: *const GgmlTensor, t1: *const GgmlTensor) -> bool;

    // operations
    pub fn ggml_add(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_sub(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_mul(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_div(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_mul_mat(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_cpy(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_cont(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_transpose(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_permute(ctx: *mut GgmlContext, a: *mut GgmlTensor, axis0: c_int, axis1: c_int, axis2: c_int, axis3: c_int)
    -> *mut GgmlTensor;
    pub fn ggml_reshape_1d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64) -> *mut GgmlTensor;
    pub fn ggml_reshape_2d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, ne1: i64) -> *mut GgmlTensor;
    pub fn ggml_reshape_3d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, ne1: i64, ne2: i64) -> *mut GgmlTensor;
    pub fn ggml_reshape_4d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, ne1: i64, ne2: i64, ne3: i64)
    -> *mut GgmlTensor;
    pub fn ggml_view_1d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, offset: usize) -> *mut GgmlTensor;
    pub fn ggml_view_2d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, ne1: i64, nb1: usize, offset: usize)
    -> *mut GgmlTensor;
    pub fn ggml_view_3d(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        ne0: i64,
        ne1: i64,
        ne2: i64,
        nb1: usize,
        nb2: usize,
        offset: usize,
    ) -> *mut GgmlTensor;
    pub fn ggml_view_4d(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        ne0: i64,
        ne1: i64,
        ne2: i64,
        ne3: i64,
        nb1: usize,
        nb2: usize,
        nb3: usize,
        offset: usize,
    ) -> *mut GgmlTensor;
    pub fn ggml_repeat_4d(ctx: *mut GgmlContext, a: *mut GgmlTensor, ne0: i64, ne1: i64, ne2: i64, ne3: i64)
    -> *mut GgmlTensor;
    pub fn ggml_concat(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor, dim: c_int) -> *mut GgmlTensor;
    pub fn ggml_get_rows(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_scale(ctx: *mut GgmlContext, a: *mut GgmlTensor, s: f32) -> *mut GgmlTensor;
    pub fn ggml_scale_bias(ctx: *mut GgmlContext, a: *mut GgmlTensor, s: f32, b: f32) -> *mut GgmlTensor;
    pub fn ggml_clamp(ctx: *mut GgmlContext, a: *mut GgmlTensor, min: f32, max: f32) -> *mut GgmlTensor;
    pub fn ggml_abs(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_sqr(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_sqrt(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_sin(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_cos(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_tanh(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_relu(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_gelu(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_gelu_erf(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_silu(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_sigmoid(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_hardswish(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_mean(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_norm(ctx: *mut GgmlContext, a: *mut GgmlTensor, eps: f32) -> *mut GgmlTensor;
    pub fn ggml_rms_norm(ctx: *mut GgmlContext, a: *mut GgmlTensor, eps: f32) -> *mut GgmlTensor;
    pub fn ggml_soft_max(ctx: *mut GgmlContext, a: *mut GgmlTensor) -> *mut GgmlTensor;
    pub fn ggml_soft_max_ext(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        mask: *mut GgmlTensor,
        scale: f32,
        max_bias: f32,
    ) -> *mut GgmlTensor;
    pub fn ggml_rope_ext(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        b: *mut GgmlTensor,
        c: *mut GgmlTensor,
        n_dims: c_int,
        mode: c_int,
        n_ctx_orig: c_int,
        freq_base: f32,
        freq_scale: f32,
        ext_factor: f32,
        attn_factor: f32,
        beta_fast: f32,
        beta_slow: f32,
    ) -> *mut GgmlTensor;
    pub fn ggml_conv_2d(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        b: *mut GgmlTensor,
        s0: c_int,
        s1: c_int,
        p0: c_int,
        p1: c_int,
        d0: c_int,
        d1: c_int,
    ) -> *mut GgmlTensor;
    pub fn ggml_conv_2d_direct(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        b: *mut GgmlTensor,
        s0: c_int,
        s1: c_int,
        p0: c_int,
        p1: c_int,
        d0: c_int,
        d1: c_int,
    ) -> *mut GgmlTensor;
    pub fn ggml_conv_2d_dw_direct(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        b: *mut GgmlTensor,
        stride0: c_int,
        stride1: c_int,
        pad0: c_int,
        pad1: c_int,
        dilation0: c_int,
        dilation1: c_int,
    ) -> *mut GgmlTensor;
    pub fn ggml_conv_transpose_2d_p0(ctx: *mut GgmlContext, a: *mut GgmlTensor, b: *mut GgmlTensor, stride: c_int)
    -> *mut GgmlTensor;
    pub fn ggml_pool_2d(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        op: ggml_op_pool,
        k0: c_int,
        k1: c_int,
        s0: c_int,
        s1: c_int,
        p0: f32,
        p1: f32,
    ) -> *mut GgmlTensor;
    pub fn ggml_pad(ctx: *mut GgmlContext, a: *mut GgmlTensor, p0: c_int, p1: c_int, p2: c_int, p3: c_int)
    -> *mut GgmlTensor;
    pub fn ggml_pad_ext(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        lp0: c_int,
        rp0: c_int,
        lp1: c_int,
        rp1: c_int,
        lp2: c_int,
        rp2: c_int,
        lp3: c_int,
        rp3: c_int,
    ) -> *mut GgmlTensor;
    pub fn ggml_interpolate(
        ctx: *mut GgmlContext,
        a: *mut GgmlTensor,
        ne0: i64,
        ne1: i64,
        ne2: i64,
        ne3: i64,
        mode: u32,
    ) -> *mut GgmlTensor;
    pub fn ggml_ssm_conv(ctx: *mut GgmlContext, sx: *mut GgmlTensor, c: *mut GgmlTensor) -> *mut GgmlTensor;

    // graphs (ggml.h, ggml-cpu.h)
    pub fn ggml_new_graph(ctx: *mut GgmlContext) -> *mut GgmlCgraph;
    pub fn ggml_new_graph_custom(ctx: *mut GgmlContext, size: usize, grads: bool) -> *mut GgmlCgraph;
    pub fn ggml_build_forward_expand(cgraph: *mut GgmlCgraph, tensor: *mut GgmlTensor);
    pub fn ggml_graph_n_nodes(cgraph: *mut GgmlCgraph) -> c_int;
    pub fn ggml_graph_node(cgraph: *mut GgmlCgraph, i: c_int) -> *mut GgmlTensor;
    #[cfg(not(feature = "two-levels"))]
    pub fn ggml_graph_plan(cgraph: *const GgmlCgraph, n_threads: c_int, threadpool: *mut GgmlThreadpool) -> GgmlCplan;
    #[cfg(not(feature = "two-levels"))]
    pub fn ggml_graph_compute(cgraph: *mut GgmlCgraph, cplan: *mut GgmlCplan) -> ggml_status;

    // the graph allocator and the CPU buffer (ggml-alloc.h, ggml-backend.h)
    pub fn ggml_gallocr_new(buft: ggml_backend_buffer_type_t) -> ggml_gallocr_t;
    pub fn ggml_gallocr_free(galloc: ggml_gallocr_t);
    pub fn ggml_gallocr_alloc_graph(galloc: ggml_gallocr_t, graph: *mut GgmlCgraph) -> bool;
    pub fn ggml_gallocr_get_buffer_size(galloc: ggml_gallocr_t, buffer_id: c_int) -> usize;
    pub fn ggml_backend_cpu_buffer_type() -> ggml_backend_buffer_type_t;
    pub fn ggml_backend_buffer_clear(buffer: ggml_backend_buffer_t, value: u8);

    // gguf (gguf.h)
    pub fn gguf_init_empty() -> *mut GgufContext;
    pub fn gguf_init_from_file(fname: *const c_char, params: GgufInitParams) -> *mut GgufContext;
    pub fn gguf_free(ctx: *mut GgufContext);
    pub fn gguf_get_n_kv(ctx: *const GgufContext) -> i64;
    pub fn gguf_find_key(ctx: *const GgufContext, key: *const c_char) -> i64;
    pub fn gguf_get_key(ctx: *const GgufContext, key_id: i64) -> *const c_char;
    pub fn gguf_get_kv_type(ctx: *const GgufContext, key_id: i64) -> gguf_type;
    pub fn gguf_get_val_str(ctx: *const GgufContext, key_id: i64) -> *const c_char;
    pub fn gguf_get_val_bool(ctx: *const GgufContext, key_id: i64) -> bool;
    // gguf_read.zig's own declarations: the typed getters it calls once it has checked the key's type
    pub fn gguf_get_val_u8(ctx: *const GgufContext, key_id: i64) -> u8;
    pub fn gguf_get_val_i8(ctx: *const GgufContext, key_id: i64) -> i8;
    pub fn gguf_get_val_u16(ctx: *const GgufContext, key_id: i64) -> u16;
    pub fn gguf_get_val_i16(ctx: *const GgufContext, key_id: i64) -> i16;
    pub fn gguf_get_val_u32(ctx: *const GgufContext, key_id: i64) -> u32;
    pub fn gguf_get_val_i32(ctx: *const GgufContext, key_id: i64) -> i32;
    pub fn gguf_get_val_f32(ctx: *const GgufContext, key_id: i64) -> f32;
    pub fn gguf_get_val_u64(ctx: *const GgufContext, key_id: i64) -> u64;
    pub fn gguf_get_val_i64(ctx: *const GgufContext, key_id: i64) -> i64;
    pub fn gguf_get_val_f64(ctx: *const GgufContext, key_id: i64) -> f64;
    pub fn gguf_get_arr_type(ctx: *const GgufContext, key_id: i64) -> gguf_type;
    pub fn gguf_get_arr_n(ctx: *const GgufContext, key_id: i64) -> usize;
    pub fn gguf_get_arr_data(ctx: *const GgufContext, key_id: i64) -> *const c_void;
    pub fn gguf_get_arr_str(ctx: *const GgufContext, key_id: i64, i: usize) -> *const c_char;
    pub fn gguf_find_tensor(ctx: *const GgufContext, name: *const c_char) -> i64;
    pub fn gguf_get_n_tensors(ctx: *const GgufContext) -> i64;
    pub fn gguf_get_tensor_name(ctx: *const GgufContext, tensor_id: i64) -> *const c_char;
    pub fn gguf_set_val_str(ctx: *mut GgufContext, key: *const c_char, val: *const c_char);
    pub fn gguf_add_tensor(ctx: *mut GgufContext, tensor: *const GgmlTensor);
    pub fn gguf_write_to_file(ctx: *const GgufContext, fname: *const c_char, only_meta: bool) -> bool;
}
