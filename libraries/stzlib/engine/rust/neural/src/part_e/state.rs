//! Part E's state: neural_gen.zig's file-level variables of lines 1916-1943 (the drafter and the statistics of a drafted
//! run), 2391 (the kept prefix's status) and 3566-3574 (the model slots), and ring_bridge_neural.zig's `draft_file`, as
//! one struct behind one lock.
//!
//! A model held aside -- the drafter, a slot, the default model while a slot is in place -- is the two halves the Zig
//! keeps: part C's `ModelSlot` (the weights, the metadata, the generation) and part D's `GenState` (the tokenizer, the
//! prompt cache, the last logits). Selecting one EXCHANGES it with the halves in place (part C's swap_model, part D's
//! Gen::swap_state), so it runs through the very code the default model runs, and nothing is rebuilt.
//!
//! LOCK ORDER: this lock first, then part D's (`part_d::state::lock`), then part C's (taken inside each of part C's
//! functions). The hooks part D calls (the decoders, the LLAMA3 cut) never take this lock.

use crate::part_c::ModelSlot;
use crate::part_d::state::GenState;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// The slots one process holds.
pub const MAX_SLOTS: usize = 32;
/// No slot: the default model is in place.
pub const SLOT_NONE: usize = usize::MAX;

/// One slot: its name and file, whether its model is held in memory, when it was last used, and its model's two halves
/// while it is not in place (empty while it is: its state lives in place).
#[derive(Default)]
pub struct SlotRec {
    pub used: bool,
    pub name: Vec<u8>,
    pub path: Vec<u8>,
    pub resident: bool,
    pub last_use: u64,
    pub model: ModelSlot,
    pub genst: GenState,
}

/// Part E's whole state.
pub struct EState {
    // ---- speculative decoding (RADAR-NVIDIA-SPECDEC-01)
    pub draft_model: ModelSlot,
    pub draft_gen: GenState,
    pub draft_ready: bool,
    pub draft_sig: u64,
    pub target_sig: u64,
    pub target_sig_gen: usize,
    pub spec_status: i32,
    /// [rounds, tokens drafted, drafts taken, target passes, drafter passes, ms, tokens produced, ms in the target's
    /// verification passes, ms in the drafter]
    pub spec_stats: [f64; 9],
    /// the bridge's: the drafter's file, for the records of the runs that use it
    pub draft_file: Vec<u8>,
    // ---- the read prompt kept (RADAR-SNAPSHOT-PREFIXKV-01)
    pub prefix_status: i32,
    // ---- the model slots (RADAR-TPUSYNC-BUDGET-01 b)
    pub slots: Vec<SlotRec>,
    pub in_place: usize,
    pub default_model: ModelSlot,
    pub default_gen: GenState,
    /// bytes; 0: no budget
    pub budget: usize,
    pub tick: u64,
    pub slot_status: i32,
    /// [slot loads, reads back after an eviction, evictions, selects that changed the model in place, files read]
    pub slot_stats: [usize; 5],
    /// the last slot read was refused by the budget, before its file was read
    pub read_over: bool,
}

impl EState {
    /// The Zig's initial values.
    fn new() -> EState {
        EState {
            draft_model: ModelSlot::default(),
            draft_gen: GenState::new(),
            draft_ready: false,
            draft_sig: 0,
            target_sig: 0,
            target_sig_gen: usize::MAX,
            spec_status: 0,
            spec_stats: [0.0; 9],
            draft_file: Vec::new(),
            prefix_status: 0,
            slots: (0..MAX_SLOTS).map(|_| SlotRec::default()).collect(),
            in_place: SLOT_NONE,
            default_model: ModelSlot::default(),
            default_gen: GenState::new(),
            budget: 0,
            tick: 0,
            slot_status: 0,
            slot_stats: [0; 5],
            read_over: false,
        }
    }
}

static STATE: LazyLock<Mutex<EState>> = LazyLock::new(|| Mutex::new(EState::new()));

/// Part E's state, locked; a poisoned lock is taken back.
pub fn lock() -> MutexGuard<'static, EState> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}
