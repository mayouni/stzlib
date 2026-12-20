//! A graph model's tensors READ, DIGESTED and PATCHED by name (NEURAL-SPLIT-01 part F1), ported from
//! engine/src/weights.zig at stzlib 9f08c4dec (WSP-SPIKE-01; SOFTANZA_WEIGHT_SPACE_GOVERNANCE.md, section 3).
//!
//! The first instruments of the pattern ladder over weights: a tensor's shape and values, its SHA-256 (the negative
//! sibling of a patch: every tensor a patch did not name must digest the same before and after), and the patch itself,
//! ONE op of a closed catalogue, `remove-direction`: for each named column w of a tensor, w' = w - (w . d) d / |d|^2, so
//! the column stops reading the direction d. The patch loads its own copy of the model (never the cached one the
//! other calls read), writes the patched GGUF -- the original file byte for byte with that tensor's bytes replaced --
//! and says how many values it covered. Layout: ggml's ne[0] is the contiguous dimension, so a tensor stored
//! [768, k] is k columns of 768 values, column j at j * 768.
//!
//! The reads go through the cache of loaded models (ocr_graph::model_for, vision.zig's modelFor in the Zig): a model
//! read once is not read again, and a file changed after its first read is not seen.
//!
//! Differences from the Zig column, each by rule: a tensor name holding a zero byte names no tensor (the Zig cuts it
//! there and finds the tensor of the shorter name); the values are read and written byte by byte, so a file whose
//! alignment leaves f32 data unaligned is read, where the Zig's @alignCast stops the host; a tensor whose first
//! dimension is 0 has 0 columns, where the Zig divides by zero.

use super::ocr_graph::{self, GraphError, Model, R, Weight, io_err, os_path, txt};
use crate::model_digest;
use crate::sha256::{Sha256, hex};
use std::ffi::{CString, c_int};
use std::io::{Seek, SeekFrom, Write};
use stz_ggml::ffi as g;

// gguf.h functions stz_ggml does not declare: this module's own (listed in the part's report).
unsafe extern "C" {
    fn gguf_get_data_offset(ctx: *const g::GgufContext) -> usize;
    fn gguf_get_tensor_offset(ctx: *const g::GgufContext, tensor_id: i64) -> usize;
}

/// A tensor's rank (trailing 1s dropped, at least 1), its ne, its ggml type, its number of values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TensorInfo {
    pub rank: u32,
    pub ne: [i64; 4],
    pub ty: c_int,
    pub n: usize,
}

fn tensor_of<'m>(m: &'m Model, name: &[u8]) -> R<Weight<'m>> {
    m.weight(name).ok_or_else(|| {
        ocr_graph::set_error(&txt!("weights: no tensor named ", name));
        GraphError("NoSuchTensor")
    })
}

fn rank_of(ne: [i64; 4]) -> u32 {
    let mut r = 4usize;
    while r > 1 && ne[r - 1] == 1 {
        r -= 1;
    }
    u32::try_from(r).unwrap_or(4)
}

/// The tensor's shape and type.
pub fn info(model_path: &[u8], name: &[u8]) -> R<TensorInfo> {
    let m = ocr_graph::model_for(model_path)?;
    let t = tensor_of(&m, name)?;
    let ne = t.ne();
    Ok(TensorInfo { rank: rank_of(ne), ne, ty: t.ty(), n: usize::try_from(t.nelements()).unwrap_or(0) })
}

/// The names of every tensor the GGUF holds, in file order.
pub fn names(model_path: &[u8]) -> R<Vec<Vec<u8>>> {
    let m = ocr_graph::model_for(model_path)?;
    let gg = m.gguf_ptr();
    // SAFETY: the model's live GGUF context.
    let n = unsafe { g::gguf_get_n_tensors(gg) };
    let mut out: Vec<Vec<u8>> = Vec::new();
    out.try_reserve_exact(usize::try_from(n).unwrap_or(0)).map_err(|_| GraphError("OutOfMemory"))?;
    for i in 0..n {
        // SAFETY: a tensor id of the live context: its name is a C string the context owns.
        let p = unsafe { g::gguf_get_tensor_name(gg, i) };
        if p.is_null() {
            out.push(Vec::new());
        } else {
            // SAFETY: as above.
            out.push(unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes().to_vec());
        }
    }
    Ok(out)
}

/// `count` values of an F32 tensor from flat index `start` (0-based), in ggml order: fewer when the tensor ends first.
pub fn slice(model_path: &[u8], name: &[u8], start: usize, count: usize) -> R<Vec<f32>> {
    let m = ocr_graph::model_for(model_path)?;
    let t = tensor_of(&m, name)?;
    if t.ty() != g::GGML_TYPE_F32 {
        ocr_graph::set_error(&txt!("weights: ", name, " is not F32 (type ", t.ty(), ")"));
        return Err(GraphError("NotF32"));
    }
    let n = usize::try_from(t.nelements()).unwrap_or(0);
    if start >= n {
        return Err(GraphError("OutOfRange"));
    }
    let take = count.min(n - start);
    let bytes = &t.bytes()[start * 4..(start + take) * 4];
    let mut out: Vec<f32> = Vec::new();
    out.try_reserve_exact(take).map_err(|_| GraphError("OutOfMemory"))?;
    out.extend(bytes.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])));
    Ok(out)
}

/// The SHA-256 of a tensor's bytes, as 64 lowercase hex characters.
pub fn digest(model_path: &[u8], name: &[u8]) -> R<String> {
    let m = ocr_graph::model_for(model_path)?;
    let t = tensor_of(&m, name)?;
    let mut h = Sha256::new();
    h.update(t.bytes());
    Ok(hex(&h.finish()))
}

/// What a patch did: the values its columns hold, the columns, the first column's coefficient (f32) and the sum of
/// every column's |coefficient|.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patched {
    pub changed: usize,
    pub cols: usize,
    pub wd_first: f32,
    pub wd_abs_sum: f64,
}

/// f64 to f32, nearest, as Zig's @floatCast (a float has no narrowing conversion but this one).
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// remove-direction: columns col0 .. col0 + ncols - 1 of tensor `name` lose their component along `dir` (unit or not:
/// the projection divides by |d|^2), and the model is written to `out_path` as a byte copy of the original with that
/// tensor's bytes replaced; the written file is trusted in this process.
pub fn remove_direction(model_path: &[u8], out_path: &[u8], name: &[u8], col0: usize, ncols: usize, dir: &[f32]) -> R<Patched> {
    let mut m = ocr_graph::load(model_path)?;
    let t = tensor_of(&m, name)?;
    if t.ty() != g::GGML_TYPE_F32 {
        ocr_graph::set_error(&txt!("weights: ", name, " is not F32"));
        return Err(GraphError("NotF32"));
    }
    let inner = usize::try_from(t.ne()[0]).unwrap_or(0);
    let cols = usize::try_from(t.nelements()).unwrap_or(0).checked_div(inner).unwrap_or(0);
    if dir.len() != inner {
        ocr_graph::set_error(&txt!("weights: the direction has ", dir.len(), " values, the tensor's columns have ", inner));
        return Err(GraphError("DirectionLength"));
    }
    let end = col0.saturating_add(ncols);
    if col0 >= cols || end > cols {
        ocr_graph::set_error(&txt!("weights: columns ", col0, "..", end, " are outside the tensor's ", cols));
        return Err(GraphError("OutOfRange"));
    }
    let mut dd: f64 = 0.0;
    for &v in dir {
        dd += f64::from(v) * f64::from(v);
    }
    if dd == 0.0 {
        return Err(GraphError("ZeroDirection"));
    }
    let data = m.weight_bytes_mut(name).ok_or(GraphError("NoSuchTensor"))?;
    let get = |b: &[u8], i: usize| f32::from_ne_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut first: f32 = 0.0;
    let mut abs_sum: f64 = 0.0;
    for j in col0..end {
        let base = j * inner;
        let mut wd: f64 = 0.0;
        for (i, &b) in dir.iter().enumerate() {
            wd += f64::from(get(&*data, base + i)) * f64::from(b);
        }
        let k = narrow(wd / dd);
        if j == col0 {
            first = k;
        }
        abs_sum += (wd / dd).abs();
        for (i, &b) in dir.iter().enumerate() {
            let a = get(&*data, base + i) - k * b;
            data[(base + i) * 4..(base + i) * 4 + 4].copy_from_slice(&a.to_ne_bytes());
        }
    }
    // the patched file is the ORIGINAL file, byte for byte, with the one tensor's bytes overwritten at their offset:
    // every other tensor is identical by construction, and no writer re-serialises what it did not touch
    let zname = CString::new(name).map_err(|_| GraphError("NoSuchTensor"))?;
    let gg = m.gguf_ptr();
    // SAFETY: the model's live GGUF context and a C string.
    let tid = unsafe { g::gguf_find_tensor(gg, zname.as_ptr()) };
    if tid < 0 {
        return Err(GraphError("NoSuchTensor"));
    }
    // SAFETY: the live context and a tensor id of it.
    let at = unsafe { gguf_get_data_offset(gg) }.saturating_add(unsafe { gguf_get_tensor_offset(gg, tid) });
    let at = u64::try_from(at).map_err(|_| GraphError("WriteFailed"))?;
    std::fs::copy(os_path(model_path)?, os_path(out_path)?).map_err(io_err)?;
    let bytes = m.weight(name).ok_or(GraphError("NoSuchTensor"))?.bytes();
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(os_path(out_path)?) else {
        ocr_graph::set_error(&txt!("weights: could not open ", out_path, " for writing"));
        return Err(GraphError("WriteFailed"));
    };
    if f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(bytes)).is_err() {
        ocr_graph::set_error(&txt!("weights: could not write ", out_path));
        return Err(GraphError("WriteFailed"));
    }
    drop(f);
    // the patched file is one this process just wrote from a verified original: trusted in this process
    model_digest::trust_written(out_path);
    Ok(Patched { changed: ncols * inner, cols: ncols, wd_first: first, wd_abs_sum: abs_sum })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_drop_trailing_ones() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(rank_of([3, 2, 1, 1]), 2);
        assert_eq!(rank_of([8, 1, 1, 1]), 1);
        assert_eq!(rank_of([1, 1, 1, 1]), 1);
        assert_eq!(rank_of([3, 3, 3, 8]), 4);
        assert_eq!(rank_of([1, 1, 8, 1]), 3);
    }
}
