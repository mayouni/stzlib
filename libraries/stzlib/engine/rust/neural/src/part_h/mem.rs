//! Part H's ggml contexts: the graphs' METADATA contexts (no_alloc, tensors and graph only, their data placed by the
//! graph allocator) over memory allocated fallibly, beside part A1's Pool for the contexts that hold data. ggml_init
//! with ggml's own allocator asserts that it got its memory, which ends the process; here a context that cannot have
//! its memory is an OutOfMemory answer.

use crate::ggml_mem::Pool;
use stz_ggml::ffi as g;

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Chunk([u8; g::GGML_MEM_ALIGN]);

/// A no_alloc ggml context: its tensors' and its graph's headers, in memory this module allocated.
pub struct MetaCtx {
    ctx: usize,
    _mem: Vec<Chunk>,
}

impl MetaCtx {
    /// A metadata context of at least `bytes` bytes; None when the memory cannot be had.
    pub fn new(bytes: usize) -> Option<MetaCtx> {
        let n = bytes.div_ceil(g::GGML_MEM_ALIGN).max(1);
        let size = n.checked_mul(g::GGML_MEM_ALIGN)?;
        let mut mem: Vec<Chunk> = Vec::new();
        mem.try_reserve_exact(n).ok()?;
        mem.resize(n, Chunk([0; g::GGML_MEM_ALIGN]));
        let params = g::GgmlInitParams { mem_size: size, mem_buffer: mem.as_mut_ptr().cast(), no_alloc: true };
        // SAFETY: the buffer is `size` bytes, aligned to GGML_MEM_ALIGN, and lives in this struct as long as the
        // context: Drop frees the context first. Moving the Vec does not move its heap memory.
        let ctx = unsafe { g::ggml_init(params) };
        if ctx.is_null() {
            return None;
        }
        Some(MetaCtx { ctx: ctx.expose_provenance(), _mem: mem })
    }

    pub fn ctx(&self) -> *mut g::GgmlContext {
        std::ptr::with_exposed_provenance_mut(self.ctx)
    }
}

impl Drop for MetaCtx {
    fn drop(&mut self) {
        // SAFETY: the context `new` made, freed once; ggml does not free a buffer it was handed.
        unsafe { g::ggml_free(self.ctx()) };
    }
}

/// The bytes a graph's metadata context needs for `nodes` nodes (ggml_tensor_overhead per node, the graph, 1 MB more),
/// as vlm.zig and whisper.zig size theirs.
pub fn meta_bytes(nodes: usize) -> usize {
    // SAFETY: both read constants only.
    let (t, gr) = unsafe { (g::ggml_tensor_overhead(), g::ggml_graph_overhead_custom(nodes, false)) };
    t * nodes + gr + (1 << 20)
}

/// `n` zeros, allocated fallibly ("OutOfMemory", where the Zig's allocator answers error.OutOfMemory).
pub fn zeros<T: Copy + Default>(n: usize) -> Result<Vec<T>, &'static str> {
    let mut v: Vec<T> = Vec::new();
    v.try_reserve_exact(n).map_err(|_| "OutOfMemory")?;
    v.resize(n, T::default());
    Ok(v)
}

/// A data context holding `n` floats (or bytes, with `elem` 1) and two tensor headers, as the Zig sizes its input
/// contexts (n * elem + 2 overheads + 4096).
pub fn data_pool(n: usize, elem: usize) -> Option<Pool> {
    // SAFETY: reads a constant.
    let over = unsafe { g::ggml_tensor_overhead() };
    Pool::new(n.checked_mul(elem)?.checked_add(over * 2 + 4096)?)
}
