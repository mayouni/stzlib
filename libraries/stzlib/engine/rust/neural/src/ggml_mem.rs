//! A ggml context over memory this library allocates itself (NEURAL-SPLIT-01, part A1), so running out of memory is
//! an answer and never a stop of the host.
//!
//! ggml_init allocates a context's pool with ggml's own allocator and ASSERTS that it got it, and a tensor that does
//! not fit what is left of a pool is an assertion too (ggml_new_tensor_impl, `GGML_ASSERT(obj_new)`): a failed
//! GGML_ASSERT ends the process. A `Pool` allocates the pool first, fallibly (`try_reserve_exact`), aligned to
//! GGML_MEM_ALIGN, and hands it to ggml_init, which then allocates nothing but its own small header. The caller sizes
//! the pool for what it will put there (`for_tensor`), and the context is freed when the Pool is dropped, before its
//! memory.

use stz_ggml::ffi as g;

/// GGML_MEM_ALIGN bytes, aligned to GGML_MEM_ALIGN: the unit a pool is allocated in.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Chunk([u8; g::GGML_MEM_ALIGN]);

/// A ggml context and the memory it holds its objects in.
pub struct Pool {
    /// the context, by address (a raw pointer is not Send, and a pool may sit in a static Mutex)
    ctx: usize,
    mem: Vec<Chunk>,
}

impl Pool {
    /// A context over a pool of at least `bytes` bytes; None when that memory cannot be had.
    pub fn new(bytes: usize) -> Option<Pool> {
        let n = bytes.div_ceil(g::GGML_MEM_ALIGN).max(1);
        let size = n.checked_mul(g::GGML_MEM_ALIGN)?;
        let mut mem: Vec<Chunk> = Vec::new();
        mem.try_reserve_exact(n).ok()?;
        mem.resize(n, Chunk([0; g::GGML_MEM_ALIGN]));
        let params = g::GgmlInitParams { mem_size: size, mem_buffer: mem.as_mut_ptr().cast(), no_alloc: false };
        // SAFETY: the buffer is `size` bytes, aligned to GGML_MEM_ALIGN (Chunk), and lives in this Pool as long as the
        // context does: Drop frees the context first. Moving the Vec does not move its heap memory.
        let ctx = unsafe { g::ggml_init(params) };
        if ctx.is_null() {
            return None;
        }
        Some(Pool { ctx: ctx.expose_provenance(), mem })
    }

    /// The bytes a pool needs to hold one tensor of `data_bytes` bytes and nothing else: ggml's object header, the
    /// tensor, and its data padded to GGML_MEM_ALIGN (ggml_new_object); None past usize.
    pub fn for_tensor(data_bytes: usize) -> Option<usize> {
        // SAFETY: ggml_tensor_overhead reads nothing but two constants.
        let overhead = unsafe { g::ggml_tensor_overhead() };
        data_bytes.checked_next_multiple_of(g::GGML_MEM_ALIGN)?.checked_add(overhead)
    }

    /// The context.
    pub fn ctx(&self) -> *mut g::GgmlContext {
        std::ptr::with_exposed_provenance_mut(self.ctx)
    }

    /// The pool's size in bytes.
    pub fn size(&self) -> usize {
        self.mem.len() * g::GGML_MEM_ALIGN
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the context ggml_init made in `new`, freed once; ggml does not free a pool it was handed.
        unsafe { g::ggml_free(self.ctx()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_sized_for_one_tensor_holds_it() {
        let want = 1000 * 4;
        let p = Pool::new(Pool::for_tensor(want).expect("small")).expect("4 KB");
        assert_eq!(p.size() % g::GGML_MEM_ALIGN, 0);
        // SAFETY: the context is live; the tensor fits the pool, sized for exactly it.
        let t = unsafe { g::ggml_new_tensor_1d(p.ctx(), g::GGML_TYPE_F32, 1000) };
        assert!(!t.is_null());
        // SAFETY: t is a tensor of the live context.
        assert_eq!(unsafe { g::ggml_nbytes(t) }, want);
    }
}
