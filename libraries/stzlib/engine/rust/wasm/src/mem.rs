//! The linear memory as the exports see it: an array is an offset and a length, written there by JavaScript (after
//! stz_alloc) or by the page's own code. Every read and write of the page's memory is here, each with its reason.
//!
//! Offset 0 with a length reads as an empty array and takes no write: stz_alloc answers 0 for "no room", never for a
//! block, and Rust cannot read through a null pointer. Arrays of numbers are read and written element by element,
//! unaligned, so an offset the page did not align still reads what the Zig reads.

#![allow(dead_code)]

fn addr<T>(ptr: *const T) -> usize {
    ptr.addr()
}

/// The `len` bytes at `ptr`.
pub fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: the page hands an offset of its linear memory with the length of what it wrote there, as the Zig's
    // [*]const u8 takes it; the bytes are read for the call only.
    unsafe { std::slice::from_raw_parts(ptr, len) }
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
