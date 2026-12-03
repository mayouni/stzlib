//! The marshalling heap, as stz_wasm_entry.zig keeps it: the page asks for room (stz_alloc), writes its arrays there,
//! calls with (offset, length), and reclaims everything at once (stz_reset). Two parts:
//! * NEAR: a 64 KiB arena right after the module's image (`__heap_base`, past its data and its stack), for the small
//!   marshalling most pages do;
//! * FAR: for anything larger, pages this allocator grows itself at the end of the memory -- never pages the page
//!   grew for its own use (stz-music.js claims the region above the module): when the memory has grown since, the far
//!   region starts afresh at its new end.
//!
//! Every block is 16-aligned (so f64 views are aligned); 0 means "no room". stz_free frees nothing: the arena is
//! reclaimed whole by stz_reset, as in the Zig. The state is the Zig's four file-level numbers; the module is single-
//! threaded, so they are plain atomics read and written in order.

use std::sync::atomic::{AtomicUsize, Ordering};

const NEAR: usize = 64 * 1024;
const PAGE: usize = 65536;

static NEAR_OFF: AtomicUsize = AtomicUsize::new(0);
static FAR_BASE: AtomicUsize = AtomicUsize::new(0);
static FAR_END: AtomicUsize = AtomicUsize::new(0);
static FAR_OFF: AtomicUsize = AtomicUsize::new(0);

fn align16(v: usize) -> Option<usize> {
    v.checked_add(15).map(|x| x & !15)
}

#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    /// The first address past the module's data and stack (wasm-ld's symbol)
    static __heap_base: u8;
}

#[cfg(target_arch = "wasm32")]
fn heap_base() -> usize {
    (&raw const __heap_base).addr()
}

/// The linear memory's size in bytes, now (mem.rs bounds every region the page names by it).
#[cfg(target_arch = "wasm32")]
pub(crate) fn memory_bytes() -> usize {
    core::arch::wasm32::memory_size(0).saturating_mul(PAGE)
}

/// Grows the memory by `pages`: false when it cannot (memory.grow's -1).
#[cfg(target_arch = "wasm32")]
fn grow(pages: usize) -> bool {
    core::arch::wasm32::memory_grow(0, pages) != usize::MAX
}

#[cfg(not(target_arch = "wasm32"))]
fn heap_base() -> usize {
    0
}

#[cfg(not(target_arch = "wasm32"))]
fn memory_bytes() -> usize {
    0
}

/// Off wasm32 there is no linear memory to grow: no room.
#[cfg(not(target_arch = "wasm32"))]
fn grow(_: usize) -> bool {
    false
}

fn alloc(n: usize) -> Option<usize> {
    if !cfg!(target_arch = "wasm32") {
        return None;
    }
    let start = align16(heap_base())?;
    let nb = align16(NEAR_OFF.load(Ordering::Relaxed))?;
    if nb.checked_add(n)? <= NEAR {
        NEAR_OFF.store(nb + n, Ordering::Relaxed);
        return start.checked_add(nb);
    }
    let mut far_base = FAR_BASE.load(Ordering::Relaxed);
    let mut far_end = FAR_END.load(Ordering::Relaxed);
    let mut fb = align16(FAR_OFF.load(Ordering::Relaxed))?;
    if far_end != 0 && far_base.checked_add(fb)?.checked_add(n)? <= far_end {
        FAR_OFF.store(fb + n, Ordering::Relaxed);
        return far_base.checked_add(fb);
    }
    let size = memory_bytes();
    if far_end == 0 || far_end != size {
        // the first far request, or the page grew the memory after us: a fresh region at the end
        far_base = size;
        far_end = size;
        FAR_OFF.store(0, Ordering::Relaxed);
        fb = 0;
    }
    let need = far_base.checked_add(fb)?.checked_add(n)? - far_end;
    let pages = need.checked_add(PAGE - 1)? / PAGE;
    if !grow(pages) {
        return None;
    }
    far_end = far_end.checked_add(pages.checked_mul(PAGE)?)?;
    FAR_BASE.store(far_base, Ordering::Relaxed);
    FAR_END.store(far_end, Ordering::Relaxed);
    FAR_OFF.store(fb + n, Ordering::Relaxed);
    far_base.checked_add(fb)
}

/// Room for `n` bytes, 16-aligned: its offset, or 0 when there is none.
#[unsafe(no_mangle)]
pub extern "C" fn stz_alloc(n: usize) -> u32 {
    alloc(n).and_then(|a| u32::try_from(a).ok()).unwrap_or(0)
}

/// Frees nothing: the arena is reclaimed whole by stz_reset.
#[unsafe(no_mangle)]
pub extern "C" fn stz_free(_ptr: u32, _n: usize) {}

/// Every block given since the last reset is reclaimed.
#[unsafe(no_mangle)]
pub extern "C" fn stz_reset() {
    NEAR_OFF.store(0, Ordering::Relaxed);
    FAR_OFF.store(0, Ordering::Relaxed);
}

/// The probe the bridge calls to confirm it loaded a stz.wasm.
#[unsafe(no_mangle)]
pub extern "C" fn stz_abi_version() -> i32 {
    1
}
