//! The OCR graphs' last error: the text StzEngineNeuralOcrGraphError answers (`ocr_graph.zig`'s `last_error`,
//! `setError`, `lastError`). Part A0 creates it because the shut list writes its refusal here as well (ledger.rs, as
//! ring_bridge_neural.zig's `allowed` calls `ocrg.setError`); part F1, which ports ocr_graph.zig, owns it from then on
//! and adds its own failures. One static `Mutex`, the Zig file-level text.
//!
//! Difference from the Zig column: the text is kept whole (ocr_graph.zig writes it into a fixed buffer).

use std::sync::{Mutex, MutexGuard, PoisonError};

static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn last() -> MutexGuard<'static, Vec<u8>> {
    LAST_ERROR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets the last error.
pub fn set(text: &[u8]) {
    *last() = text.to_vec();
}

/// The last error; empty when there was none.
pub fn get() -> Vec<u8> {
    last().clone()
}

/// No error.
pub fn clear() {
    last().clear();
}
