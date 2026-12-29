//! The engine's record of every model run, and the shut list (NEURAL-SPLIT-01, part A0).
//!
//! Ported from the head of `engine/src/ring_bridge_neural.zig` at stzlib 9f08c4dec (SECURITY-R18b, R18c). The Ring
//! doors write `model.call`, but a direct StzEngineNeural* call passes none of them, so every entry point that runs a
//! model calls `ran` FIRST, before the model's file is read: one `model.run` record per run, in the process ledger
//! stz_seclog keeps, written by the engine itself. Before that record, `allowed` asks stz_seclog whether an advisory
//! has shut this model (kind "model", the model file's name without its folder, ASCII letters lower-cased): a shut
//! model does not run, its entry point answers its own failure value, the record is `capability.refused` with the
//! advisory as its origin, and `refusal` gives the sentence. The two loads ask `allowed` too.
//!
//! What uses this: every part that runs or loads a model (C to I) calls `ran`, `ran_slot` or `allowed` at the place
//! the Zig bridge does; parts C and E keep the text slot's file with `set_slot_file` and `clear_slot_file`. Part A0
//! registers the two names that read it: stzengineneuralrefusal and stzengineneuralrunrecords.
//!
//! The counters and texts are the Zig bridge's file-level variables: one static `Mutex`. Differences from the Zig
//! column, each a text Zig cuts and this keeps whole: the model's name (256 bytes in Zig), the slot's file (its last
//! 256 bytes), the refusal sentence (320; a longer one is EMPTY in Zig), the record's `what` (160) and the advisory's
//! name (64).
//!
//! Added here, with no Zig twin (SUBSTRATE-CPULEVEL-RECORD-01): the record's `what` ends in the arithmetic the run will
//! use, and `arithmetic` answers which one computed the last run.

use crate::ocr_error;
use crate::seclog_door as door;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

struct Ledger {
    /// runs asked
    run_records: u64,
    /// runs refused because their model is shut
    refused_records: u64,
    /// the last refusal's sentence; empty when the last check let the model run
    refusal: Vec<u8>,
    /// the last run was the operating system's own reader, and none of this library's arithmetic
    by_system: bool,
    /// the graphics card's work (`gpu_work`) when the last run began
    gpu_before: u64,
    /// the text slot's model: the file StzEngineNeuralModelLoad last loaded
    slot_file: Vec<u8>,
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger {
    run_records: 0,
    refused_records: 0,
    refusal: Vec::new(),
    by_system: false,
    gpu_before: 0,
    slot_file: Vec::new(),
});

/// Whole passes computed on the graphics card: the text encoder (part_i::backbone) and the picture tower (part_i::vit).
static GPU_PASSES: AtomicU64 = AtomicU64::new(0);

/// A whole pass was computed on the graphics card, and its answer is used.
pub fn gpu_pass() {
    GPU_PASSES.fetch_add(1, Ordering::AcqRel);
}

/// The graphics card's work since the process began: whole passes, and single products of the per-node router.
fn gpu_work() -> u64 {
    GPU_PASSES.load(Ordering::Acquire) + crate::part_i::router::touched_total()
}

fn ledger() -> MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The model file's name as the shut list and the ledger know it: no folder, ASCII letters lower-cased.
pub fn base_lower(file: &[u8]) -> Vec<u8> {
    let cut = file.iter().rposition(|&c| c == b'\\' || c == b'/').map_or(0, |i| i + 1);
    let base = &file[cut..];
    if base.is_empty() {
        return b"(no model loaded)".to_vec();
    }
    base.to_ascii_lowercase()
}

/// False when an advisory has shut this model: the refusal is recorded and its sentence kept (the OCR graphs' error
/// text says it too, as in Zig). True when it may run, and then the last refusal is cleared.
pub fn allowed(file: &[u8]) -> bool {
    let subject = base_lower(file);
    let Some(advisory) = door::is_shut(b"model", &subject) else {
        ledger().refusal.clear();
        return true;
    };
    let mut msg = b"refused: the model '".to_vec();
    msg.extend_from_slice(&subject);
    msg.extend_from_slice(b"' is shut by advisory ");
    msg.extend_from_slice(&advisory);
    {
        let mut l = ledger();
        l.refused_records += 1;
        l.refusal = msg.clone();
    }
    ocr_error::set(&msg);
    door::record_fact(b"capability.refused", b"stzNeuralModel", &subject, &advisory, b"shut by stzExposureResponder");
    false
}

/// True when the model may run, and then its `model.run` record is written; false when it is shut.
pub fn ran(faculty: &str, file: &[u8], n_bytes: usize) -> bool {
    ran_with(faculty, file, n_bytes, false)
}

/// `ran` for a reader that is the operating system's own.
pub fn ran_by_system(faculty: &str, file: &[u8], n_bytes: usize) -> bool {
    ran_with(faculty, file, n_bytes, true)
}

/// The record is written before the run, so it names the processor's arithmetic: whether the graphics card will take a
/// part is known only after (`arithmetic`).
fn ran_with(faculty: &str, file: &[u8], n_bytes: usize, by_system: bool) -> bool {
    if !allowed(file) {
        return false;
    }
    let subject = base_lower(file);
    let own = if by_system { SYSTEM } else { stz_ggml::level::name() };
    let what = format!("{faculty}: {n_bytes} bytes in; arithmetic {own}");
    {
        let mut l = ledger();
        l.run_records += 1;
        l.by_system = by_system;
        l.gpu_before = gpu_work();
    }
    door::record_fact(b"model.run", b"stz_neural", &subject, b"", what.as_bytes());
    true
}

/// `ran` for the text slot's model.
pub fn ran_slot(faculty: &str, n_bytes: usize) -> bool {
    let file = ledger().slot_file.clone();
    ran(faculty, &file, n_bytes)
}

/// What `arithmetic` answers for a run of the operating system's own reader.
const SYSTEM: &str = "system";

/// stzengineneuralarithmetic() -> which arithmetic computed the last run: "x86-64-v3" or "x86-64-v2", the copy of ggml's
/// that this process uses; with "+gpu" when the graphics card computed a part (or its scalar stand-in did, when the card
/// failed in the middle); "system" when the run was the operating system's own reader. Before any run, the processor's.
/// Each rounds in its own way, so a record that names the model, the input and this says how to have the answer again.
pub fn arithmetic() -> String {
    let (by_system, before) = {
        let l = ledger();
        (l.by_system, l.gpu_before)
    };
    if by_system {
        return SYSTEM.to_owned();
    }
    let part = if gpu_work() > before { "+gpu" } else { "" };
    format!("{}{part}", stz_ggml::level::name())
}

/// Keeps the file StzEngineNeuralModelLoad loaded, for the records of the runs that use it.
pub fn set_slot_file(path: &[u8]) {
    ledger().slot_file = path.to_vec();
}

/// The text slot holds no model.
pub fn clear_slot_file() {
    ledger().slot_file.clear();
}

/// stzengineneuralrefusal() -> why the last model run or load was refused ("refused: the model '<file>' is shut by
/// advisory <id>"), or "" when it was not
pub fn refusal() -> Vec<u8> {
    ledger().refusal.clone()
}

/// A count as Haro's double: exact below 2^53, the nearest double above.
fn count(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).expect("the high half of a u64 fits a u32");
    let lo = u32::try_from(n & 0xFFFF_FFFF).expect("the low half of a u64 fits a u32");
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// stzengineneuralrunrecords() -> [ runs asked, records written, records missed, runs refused (a shut model), shut
/// checks that could not reach the list ] in this process
pub fn run_records() -> [f64; 5] {
    let (runs, refused) = {
        let l = ledger();
        (l.run_records, l.refused_records)
    };
    [count(runs), count(door::written_count()), count(door::missed_count()), count(refused), count(door::shut_unknown_count())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_name_is_its_lower_case_base() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(b"bge-small.gguf".to_vec(), base_lower(b"C:\\Models/BGE-Small.GGUF"));
        assert_eq!(b"m.gguf".to_vec(), base_lower(b"dir\\M.gguf"));
        assert_eq!(b"(no model loaded)".to_vec(), base_lower(b""));
        assert_eq!(b"(no model loaded)".to_vec(), base_lower(b"dir/"));
        assert_eq!(5.0_f64.to_bits(), count(5).to_bits());
        assert_eq!(9_007_199_254_740_992.0_f64.to_bits(), count(1 << 53).to_bits());
    }
}
