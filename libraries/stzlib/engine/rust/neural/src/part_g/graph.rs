//! Part G's door to part F1's graph runner (`crate::part_f1::ocr_graph`, ocr_graph.zig): the models kept per path for
//! the process (its `model_for`, the cache vision.zig keeps, shared with the weights instruments), and the three ways a
//! graph is run. Everything part G asks of a graph goes through here, so part F1's public items are named in this one
//! file.
//!
//! A failure answers its sentence: the one the runner set (it sets the Zig's), or "vision: <the Zig's error name>" when
//! it set none, as the Zig bridges write it. The runner's error text is cleared before each call, so a sentence is the
//! failure's own and never an earlier one's.

use crate::part_f1::ocr_graph::{self, GraphError};
pub use crate::part_f1::ocr_graph::{Model, Output};
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

/// A path as the system takes it; None when it is not UTF-8 or holds a zero byte.
pub fn path_of(bytes: &[u8]) -> Option<&Path> {
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(Path::new)
}

/// A path as a C string; None when it holds a zero byte.
pub fn c_path(bytes: &[u8]) -> Option<CString> {
    CString::new(bytes).ok()
}

/// The sentence of a runner's failure.
fn sentence(e: GraphError) -> String {
    let t = ocr_graph::last_error();
    if t.is_empty() { format!("vision: {}", e.0) } else { String::from_utf8_lossy(&t).into_owned() }
}

/// The model of a path, loaded once per process (its digest verified before it is parsed).
pub fn model_for(path: &[u8]) -> Result<Arc<Model>, String> {
    ocr_graph::clear_error();
    ocr_graph::model_for(path).map_err(sentence)
}

/// The model's fixed input side, or `dflt` when it has none.
pub fn side_of(m: &Model, dflt: usize) -> usize {
    match usize::try_from(m.input_w) {
        Ok(w) if w > 0 => w,
        _ => dflt,
    }
}

/// Runs the model on one input tensor given in ONNX order [N, C, H, W] (data NCHW, row-major).
pub fn run(m: &Model, input: &[f32], dims: [i64; 4], n_threads: i32) -> Result<Output, String> {
    ocr_graph::clear_error();
    ocr_graph::run(m, input, dims, n_threads).map_err(sentence)
}

/// Runs a token-id model on one sequence of ids.
pub fn run_ids(m: &Model, ids: &[i32], n_threads: i32) -> Result<Output, String> {
    ocr_graph::clear_error();
    ocr_graph::run_ids(m, ids, n_threads).map_err(sentence)
}

/// Runs a graph whose inputs have fixed dimensions, one float array per input in the order the GGUF lists them.
pub fn run_inputs(m: &Model, data: &[&[f32]], n_threads: i32) -> Result<Output, String> {
    ocr_graph::clear_error();
    ocr_graph::run_inputs(m, data, n_threads).map_err(sentence)
}
