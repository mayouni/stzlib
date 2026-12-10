//! The model in place, as part D reads it: through part C, which loads it and owns it.
//!
//! neural_gen.zig reads the loaded model through neural_embed.zig: `ggufHandle()`, `ctxHandle()` and
//! `model_generation`. Their Rust twins are part C's `gguf_handle`, `ctx_handle`, `model_generation` and `with_meta`
//! (a reading of the metadata through part A1's GgufFile, the one way the library reads a GGUF value). Part D reads them
//! at each entry and never keeps them across calls, so a model part C or part E swaps in is the one the next call sees.
//! Lock order: part D's lock, then part C's (each of part C's functions takes and releases its own).
//!
//! The architecture's keys are neural_gen.zig's readers (kvArchInt, kvArchIrregularArray, kvArchF32), written over a
//! GgufFile: an integer key that is a size or a count, a per-layer array that counts only when every entry agrees, a
//! float that falls back to its default when it is anything but a finite f32.

use crate::gguf_read::{GgufFile, T_ARR};
use crate::part_c;
use std::ffi::{CString, c_int};
use stz_ggml::ffi as g;

/// f64 to f32, nearest: Zig's @floatCast (the one narrowing a float has).
#[allow(clippy::cast_possible_truncation)]
pub fn narrow(v: f64) -> f32 {
    v as f32
}

/// A model is in place: both its contexts (neural_model_has_generator's first test).
pub fn loaded() -> bool {
    part_c::gguf_handle() != 0 && part_c::ctx_handle() != 0
}

/// The generation of the model in place: every cache part D keys on a model is keyed on it.
pub fn generation() -> usize {
    part_c::model_generation()
}

/// A reading of the model in place's metadata; None when no model is in place.
pub fn with<R>(f: impl FnOnce(&GgufFile) -> R) -> Option<R> {
    part_c::with_meta(f)
}

/// The weights' ggml context of the model in place, or null.
pub fn model_ctx() -> *mut g::GgmlContext {
    std::ptr::with_exposed_provenance_mut(part_c::ctx_handle())
}

/// A tensor of the weights of the model in place by name (getTOpt), or null; null too when no model is in place.
pub fn tensor(name: &str) -> *mut g::GgmlTensor {
    tensor_in(model_ctx(), name)
}

/// A tensor of `ctx` (a model's weights, read once per forward pass) by name, or null.
pub fn tensor_in(ctx: *mut g::GgmlContext, name: &str) -> *mut g::GgmlTensor {
    if ctx.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(c) = CString::new(name) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the live ggml context of the model in place (part D's lock is held, and a model is freed only by part
    // C's natives, which never run inside it), and a C string.
    unsafe { g::ggml_get_tensor(ctx, c.as_ptr()) }
}

/// general.architecture, or empty (archName).
pub fn arch(f: &GgufFile) -> Vec<u8> {
    f.str(c"general.architecture").map(|s| s.to_bytes().to_vec()).unwrap_or_default()
}

/// The architecture of the model in place, or empty.
pub fn arch_now() -> Vec<u8> {
    with(arch).unwrap_or_default()
}

/// "<arch><suffix>", or None when the architecture is empty or the key would pass the Zig's 96-byte buffer (arch +
/// suffix + its zero byte), where the Zig answers the default.
fn arch_key(f: &GgufFile, suffix: &str) -> Option<CString> {
    let mut k = arch(f);
    if k.is_empty() || k.len() + suffix.len() + 1 > 96 {
        return None;
    }
    k.extend_from_slice(suffix.as_bytes());
    CString::new(k).ok()
}

/// uniformArrayValue: when every entry of a u32 or i32 array is the same, that value; None for an empty or irregular
/// array, or one of another element type.
fn uniform_array_value(f: &GgufFile, id: i64) -> Option<i64> {
    if let Some(a) = f.arr_of::<u32>(id) {
        let first = *a.first()?;
        return if a.iter().all(|&x| x == first) { Some(i64::from(first)) } else { None };
    }
    if let Some(a) = f.arr_of::<i32>(id) {
        let first = *a.first()?;
        return if a.iter().all(|&x| x == first) { Some(i64::from(first)) } else { None };
    }
    None
}

/// kvArchInt: an architecture key that is a size or a count -- an integer, or a uniform per-layer array -- from 0 to
/// the largest i32; `dflt` for anything else.
pub fn arch_int(f: &GgufFile, suffix: &str, dflt: i64) -> i64 {
    let Some(key) = arch_key(f, suffix) else {
        return dflt;
    };
    let id = f.find(&key);
    if id < 0 {
        return dflt;
    }
    let kind: c_int = f.kind_of(id);
    let v: i128 = if kind == T_ARR {
        match uniform_array_value(f, id) {
            Some(x) => i128::from(x),
            None => return dflt,
        }
    } else {
        match f.int_at(id) {
            Some(x) => x,
            None => return dflt,
        }
    };
    if v < 0 || v > i128::from(i32::MAX) {
        return dflt;
    }
    i64::try_from(v).expect("checked into i32's range just above")
}

/// kvArchIrregularArray: the key is an array whose entries differ (or that holds no u32 or i32).
pub fn arch_irregular_array(f: &GgufFile, suffix: &str) -> bool {
    let Some(key) = arch_key(f, suffix) else {
        return false;
    };
    let id = f.find(&key);
    if id < 0 || f.kind_of(id) != T_ARR {
        return false;
    }
    uniform_array_value(f, id).is_none()
}

/// kvArchF32.
pub fn arch_f32(f: &GgufFile, suffix: &str, dflt: f32) -> f32 {
    match arch_key(f, suffix) {
        Some(key) => f.float(&key, dflt),
        None => dflt,
    }
}

/// A size read by kvArchInt, as usize (never negative: kvArchInt answers 0 to i32's largest, or its default).
pub fn arch_usize(f: &GgufFile, suffix: &str, dflt: i64) -> usize {
    usize::try_from(arch_int(f, suffix, dflt)).expect("a size read by kvArchInt is not negative")
}
