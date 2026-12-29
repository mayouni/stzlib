//! A ggml context over memory this library allocates itself (NEURAL-SPLIT-01, part A1), so running out of memory is
//! an answer and never a stop of the host.
//!
//! ggml_init allocates a context's pool with ggml's own allocator and ASSERTS that it got it, and a tensor that does
//! not fit what is left of a pool is an assertion too (ggml_new_tensor_impl, `GGML_ASSERT(obj_new)`): a failed
//! GGML_ASSERT ends the process. A `Pool` allocates the pool first, fallibly (`zeroed`), aligned to
//! GGML_MEM_ALIGN, and hands it to ggml_init, which then allocates nothing but its own small header. The caller sizes
//! the pool for what it will put there (`for_tensor`), and the context is freed when the Pool is dropped, before its
//! memory.

use stz_ggml::ffi as g;

/// GGML_MEM_ALIGN bytes, aligned to GGML_MEM_ALIGN: the unit a pool is allocated in.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct Chunk([u8; g::GGML_MEM_ALIGN]);

/// A type whose value with every byte 0 is a valid one, and which owns nothing.
///
/// # Safety
/// Implemented only for such types.
pub unsafe trait ZeroBytes: Copy {}
// SAFETY: a byte, and an array of bytes.
unsafe impl ZeroBytes for u8 {}
// SAFETY: as above.
unsafe impl ZeroBytes for Chunk {}

/// `n` zeros, or None when the memory cannot be had. The system hands out large blocks already zero, a page at a time as
/// each is first used, so a pool larger than what a graph needs costs nothing for the rest. Writing the zeros here
/// instead cost about 9 ms for each short text embedded (a 48 MB pool; SUBSTRATE-CPU-SPEED-01).
pub fn zeroed<T: ZeroBytes>(n: usize) -> Option<Vec<T>> {
    let layout = std::alloc::Layout::array::<T>(n).ok()?;
    if layout.size() == 0 {
        return Some(Vec::new());
    }
    // SAFETY: the layout's size is not 0.
    let p = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<T>();
    if p.is_null() {
        return None;
    }
    // SAFETY: a block of the global allocator with exactly the layout a Vec<T> of capacity n has; its n values are all
    // zero bytes, valid for T by ZeroBytes.
    Some(unsafe { Vec::from_raw_parts(p, n, n) })
}

/// Computes a planned graph; false when it did not compute (its answer is then not to be read). The library's reserve of
/// memory is lent for the time of it: ggml starts its threads here, with its own allocator.
///
/// # Safety
/// `graph` is a graph of a live context, and `plan` its plan, with a work buffer of the plan's size alive for the call.
#[must_use]
pub unsafe fn compute(graph: *mut g::GgmlCgraph, plan: &mut g::GgmlCplan) -> bool {
    // SAFETY: as this function's contract says.
    crate::memory::lend(|| unsafe { g::ggml_graph_compute(graph, plan) }) == g::GGML_STATUS_SUCCESS
}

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
        let mut mem: Vec<Chunk> = zeroed(n)?;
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
    fn zeroed_memory_is_zero_and_too_much_is_none() {
        // a block written, freed and asked for again is zero again, small and large
        for n in [0usize, 1, 100, 3 << 20] {
            for _ in 0..3 {
                let mut v: Vec<u8> = zeroed(n).expect("a few megabytes");
                assert_eq!((v.len(), v.iter().all(|b| *b == 0)), (n, true));
                v.fill(0xA5);
            }
        }
        assert!(zeroed::<Chunk>(usize::MAX / 8).is_none());
        assert!(zeroed::<Chunk>(1 << 56).is_none());
    }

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
