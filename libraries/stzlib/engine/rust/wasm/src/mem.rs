//! The linear memory as the exports see it: an array is an offset and a length, written there by JavaScript (after
//! stz_alloc) or by the page's own code. Every read and write of the page's memory is here, each with its reason.
//!
//! Offset 0 with a length reads as an empty array and takes no write: stz_alloc answers 0 for "no room", never for a
//! block, and Rust cannot read through a null pointer. Arrays of numbers are read and written element by element,
//! unaligned, so an offset the page did not align still reads what the Zig reads; an array handed on as a slice
//! (`f32s`, `f32s_mut`) is a view of the page's memory only where the offset is aligned, and a copy where it is not.
//! A region is never taken past the end of the linear memory, where the Zig's access would trap: it is cut there.

#![allow(dead_code)]

use std::borrow::Cow;

fn addr<T>(ptr: *const T) -> usize {
    ptr.addr()
}

/// The bytes from address `a` to the end of the linear memory.
#[cfg(target_arch = "wasm32")]
fn room_from(a: usize) -> usize {
    crate::heap::memory_bytes().saturating_sub(a)
}

/// Off wasm32 there is no linear memory, and a pointer is an address of this process (the crate's own tests hand
/// their arrays so): no end to cut at.
#[cfg(not(target_arch = "wasm32"))]
fn room_from(_: usize) -> usize {
    usize::MAX
}

/// How many values of T, of the `len` the page names, lie between `ptr` and the end of the linear memory.
fn fit<T>(ptr: *const T, len: usize) -> usize {
    if ptr.is_null() {
        return 0;
    }
    len.min(room_from(addr(ptr)) / size_of::<T>().max(1))
}

/// The `len` bytes at `ptr`.
pub fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    let n = fit(ptr, len);
    if n == 0 {
        return &[];
    }
    // SAFETY: the page hands an offset of its linear memory with the length of what it wrote there, as the Zig's
    // [*]const u8 takes it, and `fit` keeps the region inside the memory; the bytes are read for the call only.
    unsafe { std::slice::from_raw_parts(ptr, n) }
}

/// Element `i` of the f64 array at `ptr` (the caller keeps `i` below the array's length).
pub fn f64_at(ptr: *const f64, i: usize) -> f64 {
    if ptr.is_null() {
        return 0.0;
    }
    // SAFETY: as for `bytes`: the page wrote at least i + 1 doubles from `ptr`; read unaligned, so no alignment is
    // assumed of the offset.
    unsafe { ptr.add(i).read_unaligned() }
}

/// Element `i` of the f32 array at `ptr`.
pub fn f32_at(ptr: *const f32, i: usize) -> f32 {
    if ptr.is_null() {
        return 0.0;
    }
    // SAFETY: as for f64_at
    unsafe { ptr.add(i).read_unaligned() }
}

/// Element `i` of the u32 array at `ptr`.
pub fn u32_at(ptr: *const u32, i: usize) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: as for f64_at
    unsafe { ptr.add(i).read_unaligned() }
}

/// Byte `i` of the array at `ptr`.
pub fn u8_at(ptr: *const u8, i: usize) -> u8 {
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: as for f64_at (a byte has no alignment)
    unsafe { ptr.add(i).read() }
}

/// `data` written at `ptr`, which has room for it (the caller bounds `data` by the room the page gave).
pub fn write_bytes(ptr: *mut u8, data: &[u8]) {
    if ptr.is_null() || data.is_empty() {
        return;
    }
    // SAFETY: the page gave `ptr` with room for at least data.len() bytes (the caller bounds data by that room), and
    // the region is the page's, not this module's.
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len()) };
}

/// `v` written as element `i` of the u32 array at `ptr`.
pub fn write_u32(ptr: *mut u32, i: usize, v: u32) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: as for write_bytes: the page gave room for at least i + 1 values
    unsafe { ptr.add(i).write_unaligned(v) };
}

/// `v` written as element `i` of the f32 array at `ptr`.
pub fn write_f32(ptr: *mut f32, i: usize, v: f32) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: as for write_u32
    unsafe { ptr.add(i).write_unaligned(v) };
}

/// The `len` f32s at `ptr`, to read: a view of the page's memory where the offset is aligned, a copy read element by
/// element where it is not; empty at offset 0, and cut at the end of the memory.
pub fn f32s<'a>(ptr: *const f32, len: usize) -> Cow<'a, [f32]> {
    let n = fit(ptr, len);
    if n == 0 {
        return Cow::Borrowed(&[]);
    }
    if !ptr.is_aligned() {
        return Cow::Owned((0..n).map(|i| f32_at(ptr, i)).collect());
    }
    // SAFETY: as for `bytes`, and the offset is aligned for f32; the view is read while the export runs, and the
    // export writes nothing of the page's memory until the view is dropped.
    Cow::Borrowed(unsafe { std::slice::from_raw_parts(ptr, n) })
}

/// The `len` f32s at `ptr`, to write in place: a view of the page's memory where the offset is aligned, None where
/// it is not (the caller then works on a copy, `copy_f32s`, and writes it back, `write_f32s`); empty at offset 0, and
/// cut at the end of the memory.
pub fn f32s_mut<'a>(ptr: *mut f32, len: usize) -> Option<&'a mut [f32]> {
    let n = fit(ptr.cast_const(), len);
    if n == 0 {
        return Some(&mut []);
    }
    if !ptr.is_aligned() {
        return None;
    }
    // SAFETY: as for `bytes`, aligned for f32; the caller holds no other view of this region while it writes (it
    // checks that the regions it takes this way do not overlap), and the region is the page's, not this module's.
    Some(unsafe { std::slice::from_raw_parts_mut(ptr, n) })
}

/// A copy of the `len` f32s at `ptr`, read element by element; empty at offset 0, cut at the end of the memory.
pub fn copy_f32s(ptr: *const f32, len: usize) -> Vec<f32> {
    (0..fit(ptr, len)).map(|i| f32_at(ptr, i)).collect()
}

/// A copy of the `len` f64s at `ptr`.
pub fn copy_f64s(ptr: *const f64, len: usize) -> Vec<f64> {
    (0..fit(ptr, len)).map(|i| f64_at(ptr, i)).collect()
}

/// A copy of the `len` u32s at `ptr`.
pub fn copy_u32s(ptr: *const u32, len: usize) -> Vec<u32> {
    (0..fit(ptr, len)).map(|i| u32_at(ptr, i)).collect()
}

/// A copy of the `len` bytes at `ptr`.
pub fn copy_bytes(ptr: *const u8, len: usize) -> Vec<u8> {
    (0..fit(ptr, len)).map(|i| u8_at(ptr, i)).collect()
}

/// `data` written at `ptr`, element by element, unaligned (a copy taken with `copy_f32s` going back).
pub fn write_f32s(ptr: *mut f32, data: &[f32]) {
    for (i, &v) in data.iter().enumerate() {
        write_f32(ptr, i, v);
    }
}

/// Whether the `a_len` bytes from `a` and the `b_len` bytes from `b` share a byte.
pub fn overlap(a: usize, a_len: usize, b: usize, b_len: usize) -> bool {
    a_len != 0 && b_len != 0 && a < b.saturating_add(b_len) && b < a.saturating_add(a_len)
}

/// The pointer an offset of the linear memory names (the Zig's @ptrFromInt).
pub fn at<T>(offset: u32) -> *const T {
    std::ptr::with_exposed_provenance(usize::try_from(offset).unwrap_or(0))
}

pub fn at_mut<T>(offset: u32) -> *mut T {
    std::ptr::with_exposed_provenance_mut(usize::try_from(offset).unwrap_or(0))
}

/// An offset as the exports answer it (u32), from an address.
pub fn offset_of<T>(ptr: *const T) -> u32 {
    u32::try_from(addr(ptr)).unwrap_or(0)
}
