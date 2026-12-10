//! Reading a model file's metadata -- the one way the library reads a GGUF value (SECURITY-MODELDATA-01b), ported from
//! engine/src/gguf_read.zig at stzlib 9f08c4dec (NEURAL-SPLIT-01, part A1).
//!
//! ggml's typed getters (gguf_get_val_str, gguf_get_val_u32, gguf_get_arr_str, ...) do not answer "wrong type": they
//! ASSERT, and a failed GGML_ASSERT ends the process. A model file is outside input, so a key of the wrong type would
//! bring the program down at load, and gguf_get_arr_str does not check its index at all. Every method here checks the
//! key's type, the array's element type and the index BEFORE calling a typed getter, and answers None (or the caller's
//! default) for anything else. Integers are range-checked into the type the caller asks for.
//!
//! The Zig takes the context as anytype; here a `GgufFile` owns one, opened for its metadata and freed when dropped,
//! and every answer borrows from it. One difference: `arr_of` answers None for an array whose data is not aligned for
//! its item type, where the Zig's @alignCast stops the process.

use std::ffi::{CStr, c_int};
use std::ptr::NonNull;
use stz_ggml::ffi as g;

pub const T_U8: c_int = g::GGUF_TYPE_UINT8;
pub const T_I8: c_int = g::GGUF_TYPE_INT8;
pub const T_U16: c_int = g::GGUF_TYPE_UINT16;
pub const T_I16: c_int = g::GGUF_TYPE_INT16;
pub const T_U32: c_int = g::GGUF_TYPE_UINT32;
pub const T_I32: c_int = g::GGUF_TYPE_INT32;
pub const T_F32: c_int = g::GGUF_TYPE_FLOAT32;
pub const T_BOOL: c_int = g::GGUF_TYPE_BOOL;
pub const T_STR: c_int = g::GGUF_TYPE_STRING;
pub const T_ARR: c_int = g::GGUF_TYPE_ARRAY;
pub const T_U64: c_int = g::GGUF_TYPE_UINT64;
pub const T_I64: c_int = g::GGUF_TYPE_INT64;
pub const T_F64: c_int = g::GGUF_TYPE_FLOAT64;

/// A scalar type a GGUF array can hold, with its type number.
pub trait Scalar: Copy {
    const KIND: c_int;
}
impl Scalar for u8 {
    const KIND: c_int = T_U8;
}
impl Scalar for i8 {
    const KIND: c_int = T_I8;
}
impl Scalar for u16 {
    const KIND: c_int = T_U16;
}
impl Scalar for i16 {
    const KIND: c_int = T_I16;
}
impl Scalar for u32 {
    const KIND: c_int = T_U32;
}
impl Scalar for i32 {
    const KIND: c_int = T_I32;
}
impl Scalar for f32 {
    const KIND: c_int = T_F32;
}
impl Scalar for u64 {
    const KIND: c_int = T_U64;
}
impl Scalar for i64 {
    const KIND: c_int = T_I64;
}
impl Scalar for f64 {
    const KIND: c_int = T_F64;
}

/// f64 to f32, nearest, as Zig's @floatCast (a float has no narrowing conversion but this one).
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// A GGUF file opened for its metadata (no tensor data read), freed when dropped.
pub struct GgufFile {
    ctx: NonNull<g::GgufContext>,
}

impl Drop for GgufFile {
    fn drop(&mut self) {
        // SAFETY: the context gguf_init_from_file made in `open`, freed once.
        unsafe { g::gguf_free(self.ctx.as_ptr()) };
    }
}

impl GgufFile {
    /// The file's metadata, or None when ggml cannot read it as GGUF (it says why on the error stream).
    pub fn open(path: &CStr) -> Option<GgufFile> {
        let params = g::GgufInitParams { no_alloc: true, ctx: std::ptr::null_mut() };
        // SAFETY: path is a C string; no_alloc with no context out reads the metadata only.
        let ctx = unsafe { g::gguf_init_from_file(path.as_ptr(), params) };
        NonNull::new(ctx).map(|ctx| GgufFile { ctx })
    }

    fn raw(&self) -> *const g::GgufContext {
        self.ctx.as_ptr().cast_const()
    }

    /// The number of tensors the file declares.
    pub fn n_tensors(&self) -> i64 {
        // SAFETY: a live context.
        unsafe { g::gguf_get_n_tensors(self.raw()) }
    }

    /// The key's id, or -1 when it is absent.
    pub fn find(&self, key: &CStr) -> i64 {
        // SAFETY: a live context and a C string.
        unsafe { g::gguf_find_key(self.raw(), key.as_ptr()) }
    }

    fn valid(&self, id: i64) -> bool {
        // SAFETY: a live context.
        id >= 0 && id < unsafe { g::gguf_get_n_kv(self.raw()) }
    }

    /// The value's type (T_ARR for any array), or -1 for an id that is not a key.
    pub fn kind_of(&self, id: i64) -> c_int {
        if !self.valid(id) {
            return -1;
        }
        // SAFETY: a live context and a valid id.
        unsafe { g::gguf_get_kv_type(self.raw(), id) }
    }

    /// A STRING value by id; None for any other type.
    pub fn str_at(&self, id: i64) -> Option<&CStr> {
        if self.kind_of(id) != T_STR {
            return None;
        }
        // SAFETY: a valid id of a string value: gguf_get_val_str answers its C string, which lives with the context.
        let p = unsafe { g::gguf_get_val_str(self.raw(), id) };
        if p.is_null() {
            return None;
        }
        // SAFETY: a C string owned by the context, which `self` borrows.
        Some(unsafe { CStr::from_ptr(p) })
    }

    /// A STRING value by key; None when absent or of another type.
    pub fn str(&self, key: &CStr) -> Option<&CStr> {
        self.str_at(self.find(key))
    }

    /// As `str`, its bytes; `dflt` when absent or of another type.
    pub fn str_or<'a>(&'a self, key: &CStr, dflt: &'a [u8]) -> &'a [u8] {
        self.str(key).map_or(dflt, CStr::to_bytes)
    }

    /// Any integer value by id, widened to i128 so no source value is out of range; None for a non-integer.
    pub fn int_at(&self, id: i64) -> Option<i128> {
        let g = self.raw();
        // SAFETY (every arm): a live context and a valid id whose value has the type the getter reads.
        unsafe {
            match self.kind_of(id) {
                T_U8 => Some(i128::from(g::gguf_get_val_u8(g, id))),
                T_I8 => Some(i128::from(g::gguf_get_val_i8(g, id))),
                T_U16 => Some(i128::from(g::gguf_get_val_u16(g, id))),
                T_I16 => Some(i128::from(g::gguf_get_val_i16(g, id))),
                T_U32 => Some(i128::from(g::gguf_get_val_u32(g, id))),
                T_I32 => Some(i128::from(g::gguf_get_val_i32(g, id))),
                T_U64 => Some(i128::from(g::gguf_get_val_u64(g, id))),
                T_I64 => Some(i128::from(g::gguf_get_val_i64(g, id))),
                _ => None,
            }
        }
    }

    /// An integer value by id, as T when it fits in T; `dflt` for absent, non-integer or out of T's range.
    pub fn int_at_as<T: TryFrom<i128>>(&self, id: i64, dflt: T) -> T {
        self.int_at(id).and_then(|v| T::try_from(v).ok()).unwrap_or(dflt)
    }

    /// An integer value by key, as T when it fits in T; `dflt` otherwise.
    pub fn int_as<T: TryFrom<i128>>(&self, key: &CStr, dflt: T) -> T {
        self.int_at_as(self.find(key), dflt)
    }

    /// A float value by id (f32 or f64), or `dflt`; a NaN, an infinity or a value past f32's range is `dflt` too.
    pub fn float_at(&self, id: i64, dflt: f32) -> f32 {
        let g = self.raw();
        // SAFETY (each arm): a live context and a valid id of that type.
        let v: f64 = match self.kind_of(id) {
            T_F32 => f64::from(unsafe { g::gguf_get_val_f32(g, id) }),
            T_F64 => unsafe { g::gguf_get_val_f64(g, id) },
            _ => return dflt,
        };
        if !v.is_finite() || v.abs() > f64::from(f32::MAX) {
            return dflt;
        }
        narrow(v)
    }

    /// A float value by key, or `dflt`.
    pub fn float(&self, key: &CStr, dflt: f32) -> f32 {
        self.float_at(self.find(key), dflt)
    }

    /// A BOOL value by key, or `dflt`.
    pub fn bool_or(&self, key: &CStr, dflt: bool) -> bool {
        let id = self.find(key);
        if self.kind_of(id) != T_BOOL {
            return dflt;
        }
        // SAFETY: a live context and a valid id of a bool value.
        unsafe { g::gguf_get_val_bool(self.raw(), id) }
    }

    /// The number of items of an ARRAY whose items are of type `elem`; None for anything else.
    pub fn arr_n(&self, id: i64, elem: c_int) -> Option<usize> {
        if self.kind_of(id) != T_ARR {
            return None;
        }
        let g = self.raw();
        // SAFETY: a live context and a valid id of an array.
        if unsafe { g::gguf_get_arr_type(g, id) } != elem {
            return None;
        }
        // SAFETY: as above.
        Some(unsafe { g::gguf_get_arr_n(g, id) })
    }

    /// Item i of an array of strings; None when id is not one or i is past its end (ggml does not check i).
    pub fn arr_str(&self, id: i64, i: usize) -> Option<&CStr> {
        let n = self.arr_n(id, T_STR)?;
        if i >= n {
            return None;
        }
        // SAFETY: an array of strings with more than i items.
        let p = unsafe { g::gguf_get_arr_str(self.raw(), id, i) };
        if p.is_null() {
            return None;
        }
        // SAFETY: a C string owned by the context, which `self` borrows.
        Some(unsafe { CStr::from_ptr(p) })
    }

    /// An array of booleans (one byte each in GGUF), or None when the key is not one.
    pub fn arr_bool(&self, id: i64) -> Option<&[u8]> {
        self.arr_items::<u8>(id, T_BOOL)
    }

    /// The items of an array of T (a scalar type), as a slice of the file's own memory; None for any other shape, and
    /// for data not aligned for T.
    pub fn arr_of<T: Scalar>(&self, id: i64) -> Option<&[T]> {
        self.arr_items::<T>(id, T::KIND)
    }

    fn arr_items<T: Copy>(&self, id: i64, elem: c_int) -> Option<&[T]> {
        let n = self.arr_n(id, elem)?;
        if n == 0 {
            return Some(&[]);
        }
        // SAFETY: an array of n items of type `elem`, whose size is T's.
        let p = unsafe { g::gguf_get_arr_data(self.raw(), id) }.cast::<T>();
        if p.is_null() || !p.is_aligned() {
            return None;
        }
        // SAFETY: n items of T at p, aligned, owned by the context, which `self` borrows.
        Some(unsafe { std::slice::from_raw_parts(p, n) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with no tensors and one key, general.architecture, written as a u32 (7), padded to 64 bytes: ggml reads
    /// it, and the architecture is no text.
    #[test]
    fn a_key_of_another_type_is_no_text() {
        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(b"GGUF");
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&0i64.to_le_bytes());
        b.extend_from_slice(&1i64.to_le_bytes());
        b.extend_from_slice(&20u64.to_le_bytes());
        b.extend_from_slice(b"general.architecture");
        b.extend_from_slice(&4i32.to_le_bytes());
        b.extend_from_slice(&7u32.to_le_bytes());
        b.resize(64, 0);
        let dir = std::env::temp_dir().join(format!("stz_neural_gguf_read_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        let file = dir.join("hand.gguf");
        std::fs::write(&file, &b).expect("written");
        let path = std::ffi::CString::new(file.to_str().expect("UTF-8")).expect("no zero byte");
        let f = GgufFile::open(&path).expect("ggml reads it");
        assert_eq!(f.n_tensors(), 0);
        let id = f.find(c"general.architecture");
        assert_eq!(f.kind_of(id), T_U32);
        assert!(f.str(c"general.architecture").is_none());
        assert_eq!(f.str_or(c"general.architecture", b"none"), b"none");
        assert_eq!(f.int_as::<u32>(c"general.architecture", 0), 7);
        assert_eq!(f.int_as::<u8>(c"general.architecture", 9), 7);
        assert_eq!(f.int_as::<u32>(c"general.name", 5), 5);
        assert_eq!(f.float(c"general.architecture", 1.5), 1.5);
        assert!(f.arr_of::<u32>(id).is_none());
        assert!(f.arr_str(id, 0).is_none());
        assert_eq!(f.kind_of(1), -1);
        drop(f);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
