//! NEURAL-SPLIT-01 part F1: the graphs -- the GGUF graph interpreter the OCR and picture models run on, the tensor
//! instruments, the float comparison -- ported from ocr_graph.zig, weights.zig, image_core.zig and their bridges in
//! ring_bridge_neural.zig at stzlib 9f08c4dec, over the shared crate stz_ggml.
//!
//! The modules: `ocr_graph` (the runner: load, the program built into a ggml graph and computed, the parity files,
//! the cache of loaded models, the fuzzer's door), `weights` (a tensor's names, shape, values and digest, and the
//! remove-direction patch), `image_core` (the pixel kernels parts F2 and G call) and `zigparse` (Zig's number
//! parsing, which a program's attributes and a direction are read with).
//!
//! The nine names, each a native written by hand (a list answer, or a text the list natives answer beside), reading
//! its arguments through the seam -- the count checked, a value a parameter cannot hold refused, naming the native:
//! * ocrgraphinfo(cModel) -> [ cKind, nOps, nConstants, nParams ], [] when the file is not one (ocrgrapherror says
//!   why);
//! * ocrgraphparity(cModel, cInputBin, cExpectedBin, cOutputBin, nThreads) -> [ n, nMaxAbs, nMeanAbs, nCosine, nMs,
//!   nArgmaxAgree ]; [] on failure, or a list holding the failure's name when no sentence says why; a run of a model
//!   (its model.run record is written first, and a model an advisory has shut answers []). nThreads below 1 is 4;
//! * ocrgrapherror() -> the last sentence of the graphs and the weights instruments, "" when there is none;
//! * tensornames(cModel), tensorinfo(cModel, cTensor) -> [ nRank, ne0, ne1, ne2, ne3, nType, nValues ],
//!   tensorslice(cModel, cTensor, nStart0, nCount), tensordigest(cModel, cTensor) -> 64 hex characters, "" when there
//!   is no such tensor, and patchremovedirection(cModel, cOut, cTensor, nCol0, nCols, cDirection) -> [ nValuesChanged,
//!   nCols, wdFirst, wdAbsSum ]: [] (or "") on failure, and the sentence is "weights: <name of the failure>" when the
//!   instrument set none;
//! * f32compare(cA, cB) -> [ cosine, largest difference, largest magnitude in cA ] of two float32 buffers of one
//!   length, [] otherwise.
//!
//! Differences from the Zig column, each by rule: a number the Zig reads with @intFromFloat (nThreads, nStart0, nCount,
//! nCol0, nCols) is refused when it is not a whole number its parameter holds -- the Zig cuts a fraction and stops the
//! host on a negative size; nThreads past 512 (ggml's GGML_MAX_N_THREADS) is refused, where ggml starts that many
//! threads; every text is answered whole (the modules' own differences are in their headers).

pub mod image_core;
pub mod ocr_graph;
pub mod weights;
/// Zig's parseInt and parseFloat (f32, f64): part F2 reads its boxes and STZ_OCR_CROP_PAD with them too (public, so
/// a function no part calls yet is no dead code).
pub mod zigparse;

#[cfg(test)]
mod graph_tests;

use crate::ledger;
use crate::lists::{Item, Reply, native};
use ocr_graph::{GraphError, dbl, dbl_i, last_error, set_error, txt};
use std::ffi::c_int;
use stz_seam::{Answer, RppVal};

/// ggml.h's GGML_MAX_N_THREADS.
const MAX_THREADS: i32 = 512;

/// A weights instrument failed: its sentence, or "weights: <name of the failure>" when it set none.
fn weights_failed(e: GraphError) {
    if last_error().is_empty() {
        set_error(&txt!("weights: ", e.0));
    }
}

/// `stzengineneuralocrgraphinfo(cModel)` -> [ cKind, nOps, nConstants, nParams ], [] when the file is not one
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuralocrgraphinfo(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralocrgraphinfo", args, argc, out, |a| {
            a.expect(1)?;
            let items = match ocr_graph::info(a.bytes(1)?) {
                Ok(i) => vec![Item::Text(i.kind), Item::Num(dbl(i.ops)), Item::Num(dbl(i.consts)), Item::Num(dbl(i.params))],
                Err(_) => Vec::new(),
            };
            Ok(Reply::List(items))
        })
    }
}

/// `stzengineneuralocrgraphparity(cModel, cInputBin, cExpectedBin, cOutputBin, nThreads)` -> [ n, nMaxAbs, nMeanAbs,
/// nCosine, nMs, nArgmaxAgree ], [] on failure (ocrgrapherror says why), or [ cFailure ] when no sentence does
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuralocrgraphparity(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralocrgraphparity", args, argc, out, |a| {
            a.expect(5)?;
            let (model, input, expected, written) = (a.bytes(1)?, a.bytes(2)?, a.bytes(3)?, a.bytes(4)?);
            let threads = a.i32(5)?;
            if threads > MAX_THREADS {
                return Err(a.refuse(format!(
                    "argument 5 is {threads}, past the {MAX_THREADS} threads ggml runs (GGML_MAX_N_THREADS)"
                )));
            }
            if !ledger::ran("ocr-parity", model, input.len()) {
                return Ok(Reply::List(Vec::new()));
            }
            let n = if threads < 1 { 4 } else { threads };
            let items = match ocr_graph::parity(model, input, expected, written, n) {
                Ok(r) => vec![
                    Item::Num(dbl(r.n)),
                    Item::Num(r.max_abs),
                    Item::Num(r.mean_abs),
                    Item::Num(r.cosine),
                    Item::Num(r.ms),
                    Item::Num(r.argmax_agree),
                ],
                Err(e) if last_error().is_empty() => vec![Item::Text(e.0.as_bytes().to_vec())],
                Err(_) => Vec::new(),
            };
            Ok(Reply::List(items))
        })
    }
}

/// `stzengineneuralocrgrapherror()` -> the last sentence of the graphs and the weights instruments, whole
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuralocrgrapherror(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralocrgrapherror", args, argc, out, |a| {
            a.expect(0)?;
            Ok(Reply::Value(Answer::Text(last_error())))
        })
    }
}

/// `stzengineneuraltensornames(cModel)` -> the names of the tensors the GGUF holds, in file order
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuraltensornames(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuraltensornames", args, argc, out, |a| {
            a.expect(1)?;
            let items = match weights::names(a.bytes(1)?) {
                Ok(v) => v.into_iter().map(Item::Text).collect(),
                Err(e) => {
                    weights_failed(e);
                    Vec::new()
                }
            };
            Ok(Reply::List(items))
        })
    }
}

/// `stzengineneuraltensorinfo(cModel, cTensor)` -> [ nRank, ne0, ne1, ne2, ne3, nType, nValues ]; [] when there is no
/// such tensor
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuraltensorinfo(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuraltensorinfo", args, argc, out, |a| {
            a.expect(2)?;
            let items = match weights::info(a.bytes(1)?, a.bytes(2)?) {
                Ok(i) => {
                    let mut v = vec![Item::Num(f64::from(i.rank))];
                    v.extend(i.ne.iter().map(|&d| Item::Num(dbl_i(d))));
                    v.push(Item::Num(f64::from(i.ty)));
                    v.push(Item::Num(dbl(i.n)));
                    v
                }
                Err(e) => {
                    weights_failed(e);
                    Vec::new()
                }
            };
            Ok(Reply::List(items))
        })
    }
}

/// `stzengineneuraltensorslice(cModel, cTensor, nStart0, nCount)` -> nCount values of an F32 tensor from the 0-based
/// flat index, in ggml order (fewer when the tensor ends first); [] on failure
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuraltensorslice(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuraltensorslice", args, argc, out, |a| {
            a.expect(4)?;
            let (model, name) = (a.bytes(1)?, a.bytes(2)?);
            let (start, count) = (a.usize(3)?, a.usize(4)?);
            let items = match weights::slice(model, name, start, count) {
                Ok(v) => v.into_iter().map(|x| Item::Num(f64::from(x))).collect(),
                Err(e) => {
                    weights_failed(e);
                    Vec::new()
                }
            };
            Ok(Reply::List(items))
        })
    }
}

/// `stzengineneuraltensordigest(cModel, cTensor)` -> the SHA-256 of the tensor's bytes, 64 hex characters; "" when
/// there is no such tensor
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuraltensordigest(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuraltensordigest", args, argc, out, |a| {
            a.expect(2)?;
            let text = match weights::digest(a.bytes(1)?, a.bytes(2)?) {
                Ok(h) => h.into_bytes(),
                Err(e) => {
                    weights_failed(e);
                    Vec::new()
                }
            };
            Ok(Reply::Value(Answer::Text(text)))
        })
    }
}

/// The values of a direction, separated by spaces, tabs or line ends, each read as Zig's parseFloat(f32) reads it;
/// None when one is no number.
fn direction(text: &[u8]) -> Option<Vec<f32>> {
    text.split(|c| b" \t\r\n".contains(c))
        .filter(|t| !t.is_empty())
        .map(|t| zigparse::parse_f32(t).ok())
        .collect()
}

/// `stzengineneuralpatchremovedirection(cModel, cOut, cTensor, nCol0, nCols, cDirection)` -> [ nValuesChanged, nCols,
/// wdFirst, wdAbsSum ]; [] on refusal
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuralpatchremovedirection(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralpatchremovedirection", args, argc, out, |a| {
            a.expect(6)?;
            let (model, written, name) = (a.bytes(1)?, a.bytes(2)?, a.bytes(3)?);
            let (col0, ncols) = (a.usize(4)?, a.usize(5)?);
            let Some(dir) = direction(a.bytes(6)?) else {
                set_error(b"weights: the direction is not a list of numbers");
                return Ok(Reply::List(Vec::new()));
            };
            let items = match weights::remove_direction(model, written, name, col0, ncols, &dir) {
                Ok(r) => vec![
                    Item::Num(dbl(r.changed)),
                    Item::Num(dbl(r.cols)),
                    Item::Num(f64::from(r.wd_first)),
                    Item::Num(r.wd_abs_sum),
                ],
                Err(e) => {
                    weights_failed(e);
                    Vec::new()
                }
            };
            Ok(Reply::List(items))
        })
    }
}

/// [ cosine, largest |a - b|, largest |a| ] of two float32 buffers of one length (a multiple of 4, not 0); None
/// otherwise. The cosine is dot / sqrt(|a|^2 |b|^2), 0 when either is all zeros.
pub fn f32_compare(x: &[u8], y: &[u8]) -> Option<[f64; 3]> {
    if x.len() != y.len() || x.is_empty() || x.len() % 4 != 0 {
        return None;
    }
    let (mut dot, mut na, mut nb, mut dmax, mut amax) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (p, q) in x.chunks_exact(4).zip(y.chunks_exact(4)) {
        let u = f64::from(f32::from_ne_bytes([p[0], p[1], p[2], p[3]]));
        let v = f64::from(f32::from_ne_bytes([q[0], q[1], q[2], q[3]]));
        dot += u * v;
        na += u * u;
        nb += v * v;
        dmax = dmax.max((u - v).abs());
        amax = amax.max(u.abs());
    }
    let cosine = if na > 0.0 && nb > 0.0 { dot / (na * nb).sqrt() } else { 0.0 };
    Some([cosine, dmax, amax])
}

/// `stzengineneuralf32compare(cA, cB)` -> [ cosine, largest difference, largest magnitude in cA ] of two float32
/// buffers of one length ([] otherwise): a guard's parity with a reference's output
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn neuralf32compare(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        native("stzengineneuralf32compare", args, argc, out, |a| {
            a.expect(2)?;
            Ok(match f32_compare(a.bytes(1)?, a.bytes(2)?) {
                Some(v) => Reply::numbers(v),
                None => Reply::List(Vec::new()),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_ne_bytes()).collect()
    }

    #[test]
    fn the_float_comparison_by_hand() {
        let _serial = crate::ocr_error::serial();
        // [1, 2] against [1, 3]: dot 7, |a|^2 5, |b|^2 10 -> 7 / sqrt(50); the largest difference 1, the largest |a| 2
        let r = f32_compare(&f32s(&[1.0, 2.0]), &f32s(&[1.0, 3.0])).expect("one length");
        assert_eq!(r, [7.0 / 50.0f64.sqrt(), 1.0, 2.0]);
        assert_eq!(f32_compare(&f32s(&[0.0, 0.0]), &f32s(&[1.0, 2.0])), Some([0.0, 2.0, 0.0]));
        assert_eq!(f32_compare(&f32s(&[1.0]), &f32s(&[1.0, 2.0])), None);
        assert_eq!(f32_compare(b"abc", b"abd"), None);
        assert_eq!(f32_compare(b"", b""), None);
    }

    #[test]
    fn a_direction_is_numbers_between_blanks() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(direction(b" 1  0.5\t-2\r\n"), Some(vec![1.0, 0.5, -2.0]));
        assert_eq!(direction(b""), Some(Vec::new()));
        assert_eq!(direction(b"1 x"), None);
        assert_eq!(direction(b"1,2"), None);
    }
}
