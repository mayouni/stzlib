//! Memory that runs out is a refusal, and never the end of the program (NEURAL-NOMEMORY-01).
//!
//! Three things ended it. ggml asserted that it got a model's memory; a C++ std::bad_alloc reached Rust, which cannot
//! catch it; and a request of Rust's own that has no way to fail (a Vec that grows, a map's key) aborted. The first two
//! are repaired in the vendored ggml (its NOTICE: each failure is counted, and answered as one). This module does the
//! third, and turns every one of them into a refusal a program catches:
//!
//! * the library's allocator keeps a RESERVE. A small request the system refuses is served from it, so the work under
//!   way goes on to the next request that can fail, and fails there;
//! * every native runs through `call`, which counts the requests refused while it ran. A call that met one is refused,
//!   whatever its body answered: the bodies answer 0 or an empty text for "it did not work", which a program reads as
//!   an answer;
//! * the reserve is taken again before each call. While it cannot be, only the natives that give memory back, or say
//!   what happened, run.
//!
//! What it does not cover: a table larger than the reserve built of small pieces, which asks `room_for_words` first; and
//! memory another program takes between that question and the pieces.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_int;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use stz_seam::{Answer, Args, Refusal, RppVal};

/// The reserve: committed, never written.
const RESERVE: usize = 16 << 20;
/// The largest request the reserve serves; a larger one is made by code that reads the failure.
const SMALL: usize = 4 << 20;

static HELD: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
/// The requests refused since the process began.
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// What `failures` read when the native call under way began.
static AT_START: AtomicU64 = AtomicU64::new(0);

fn reserve_layout() -> Layout {
    Layout::new::<[u128; RESERVE / 16]>()
}

/// Gives the reserve back to the system; false when it was not held.
fn release() -> bool {
    let p = HELD.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if p.is_null() {
        return false;
    }
    // SAFETY: a block `take` got from System with this layout; the swap gave it to this caller alone.
    unsafe { System.dealloc(p, reserve_layout()) };
    true
}

/// Holds the reserve; false when the system has no memory for it.
fn take() -> bool {
    if !HELD.load(Ordering::Acquire).is_null() {
        return true;
    }
    // SAFETY: the layout's size is not 0.
    let p = unsafe { System.alloc(reserve_layout()) };
    if p.is_null() {
        return false;
    }
    if HELD.compare_exchange(std::ptr::null_mut(), p, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // SAFETY: another thread took the reserve first; this block is the one just made, which nobody else saw.
        unsafe { System.dealloc(p, reserve_layout()) };
    }
    true
}

/// The system's allocator, with the reserve behind it.
struct Reserved;

/// A request of `size` bytes the system refused: asked again without the reserve when it is small, else counted.
#[cold]
fn short(size: usize, again: impl Fn() -> *mut u8) -> *mut u8 {
    if size <= SMALL && release() {
        let p = again();
        if !p.is_null() {
            return p;
        }
    }
    REFUSED.fetch_add(1, Ordering::Relaxed);
    std::ptr::null_mut()
}

// SAFETY: every method is System's, asked twice at most; nothing here allocates through this allocator, or unwinds.
unsafe impl GlobalAlloc for Reserved {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's promise, passed on.
        let p = unsafe { System.alloc(l) };
        // SAFETY: as above.
        if p.is_null() { short(l.size(), || unsafe { System.alloc(l) }) } else { p }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's promise, passed on.
        let p = unsafe { System.alloc_zeroed(l) };
        // SAFETY: as above.
        if p.is_null() { short(l.size(), || unsafe { System.alloc_zeroed(l) }) } else { p }
    }
    unsafe fn realloc(&self, old: *mut u8, l: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's promise, passed on.
        let p = unsafe { System.realloc(old, l, size) };
        // SAFETY: as above; a realloc that failed left the old block as it was.
        if p.is_null() { short(size, || unsafe { System.realloc(old, l, size) }) } else { p }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: the caller's promise, passed on.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Reserved = Reserved;

/// The requests refused since the process began: this library's and ggml's.
fn failures() -> u64 {
    REFUSED.load(Ordering::Relaxed) + u64::from(stz_ggml::ffi::stz_ggml_alloc_failures().unsigned_abs())
}

/// Whether a request was refused since the native call under way began.
pub fn ran_out() -> bool {
    failures() != AT_START.load(Ordering::Relaxed)
}

/// Runs `f` with the reserve given back to the system, for the C code in it that cannot fail (a thread's stack).
pub fn lend<T>(f: impl FnOnce() -> T) -> T {
    release();
    let r = f();
    take();
    r
}

/// Whether there is memory for a table of `n` words, each a key of its own in a map: asked before the table is built of
/// small pieces, none of which can fail. 256 bytes a word, by reckoning: the key's block, its place in a map while the
/// map grows, and the text.
pub fn room_for_words(n: usize) -> bool {
    let Some(bytes) = n.checked_mul(256) else { return false };
    let mut v: Vec<u8> = Vec::new();
    // past SMALL, so that the reserve does not answer for it
    v.try_reserve_exact(bytes.max(SMALL + 1)).is_ok()
}

/// The natives that run without the reserve, and whose answer stands: they give memory back, or say what happened.
fn always_runs(native: &str) -> bool {
    ["free", "clear", "reset", "status", "error", "version", "stats"].iter().any(|w| native.contains(w))
}

fn refusal(native: &str) -> Refusal {
    Refusal(format!("{native}: there is not enough memory for this call"))
}

/// `stz_seam::call`, for a library that can run out of memory: the call is refused when a request was refused while it
/// ran, or when the reserve cannot be held. A refusal of the body's own is kept.
///
/// # Safety
/// As `stz_seam::call`.
pub unsafe fn call(
    native: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Answer, Refusal>,
) -> c_int {
    let ready = take() || always_runs(native);
    AT_START.store(failures(), Ordering::Relaxed);
    let run = |a: &Args| {
        if !ready {
            return Err(refusal(native));
        }
        let r = body(a)?;
        if ran_out() && !always_runs(native) { Err(refusal(native)) } else { Ok(r) }
    };
    // SAFETY: as this function's contract says.
    unsafe { stz_seam::call(native, args, argc, out, run) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_with_no_memory_is_counted_and_answered() {
        let before = failures();
        let mut v: Vec<u8> = Vec::new();
        assert!(v.try_reserve_exact(1 << 46).is_err());
        assert!(failures() > before);
        assert!(!room_for_words(1 << 40));
        assert!(!room_for_words(usize::MAX));
        assert!(room_for_words(1000));
    }

    #[test]
    fn ggml_answers_null_for_a_pool_it_cannot_have() {
        use stz_ggml::ffi as g;
        let before = failures();
        let params = g::GgmlInitParams { mem_size: 1 << 46, mem_buffer: std::ptr::null_mut(), no_alloc: false };
        // SAFETY: ggml.h's parameters; ggml is to answer null.
        assert!(unsafe { g::ggml_init(params) }.is_null());
        assert!(failures() > before);
    }

    #[test]
    fn a_small_request_is_served_and_a_large_one_is_not_asked_again() {
        let mut served = std::ptr::null_mut();
        for _ in 0..100 {
            // (another test's thread may take the reserve between the two calls)
            assert!(take());
            served = short(64, std::ptr::dangling_mut::<u8>);
            if !served.is_null() {
                break;
            }
        }
        assert!(!served.is_null());
        assert!(short(SMALL + 1, std::ptr::dangling_mut::<u8>).is_null());
        assert_eq!(lend(|| 7), 7);
    }

    #[test]
    fn the_names_that_always_run() {
        assert!(always_runs("stzengineneuralmodelfree") && always_runs("stzengineneuralgenlasterror"));
        assert!(!always_runs("stzengineneuralmodelload") && !always_runs("stzengineneuralgenerate"));
    }
}
