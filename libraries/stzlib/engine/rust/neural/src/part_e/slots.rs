//! The model slots (RADAR-TPUSYNC-BUDGET-01 b): several models held at once, one budget across them --
//! neural_gen.zig lines 3518-3959 at stzlib 9f08c4dec, function for function.
//!
//! The decoder keeps ONE model's state in place, which every neural function reads. A slot is a named place beside it
//! holding another model's whole state (part C's ModelSlot, part D's GenState). Selecting a slot EXCHANGES states, so
//! the selected model runs through the very code the default model runs, and nothing is rebuilt: each model keeps its
//! generation number, its tokenizer and the prompt it last read. The model loaded the ordinary way (part C's
//! model_load) is the DEFAULT, in place when no slot is selected; it is never evicted.
//!
//! THE BUDGET. Every model's weights are read whole into memory, so a model costs its file's size plus its prompt
//! cache. With a budget set, a slot load or a select that brings the held total over it EVICTS the slot used least
//! recently (never the one in place, never the default): its memory is freed and the slot keeps its name and its file,
//! to be read back when it is selected again. Room for a file's size is made BEFORE it is read, so what is held never
//! passes the budget; a model too large for the budget beside the default alone is refused unread.
//!
//! THE INVARIANT. The storage of whatever is in place -- a slot or the default -- is always empty: its state lives in
//! place. A select parks the state in place into its own storage, then brings the chosen one out of its storage.
//!
//! Every function takes part E's state and part D's, both locked by the caller (part E's lock first); part C's
//! functions take part C's lock inside.

use super::state::{EState, MAX_SLOTS, SLOT_NONE, SlotRec};
use crate::part_c::{self, ModelSlot};
use crate::part_d::bpe;
use crate::part_d::decoder;
use crate::part_d::state::{Gen, GenState};
use crate::ggml_mem::Pool;
use std::path::Path;
use stz_ggml::ffi as g;

pub const SLOT_OK: i32 = 0;
/// no slot has that name
pub const SLOT_UNKNOWN: i32 = 1;
/// all 32 slots are taken
pub const SLOT_FULL: i32 = 2;
/// the file did not load (part C's model_load_status says why)
pub const SLOT_LOAD_REFUSED: i32 = 3;
/// a name is 1 to 63 bytes, a path 1 to 1023
pub const SLOT_BAD_NAME: i32 = 4;
/// the model, beside the default alone, is over the budget
pub const SLOT_OVER_BUDGET: i32 = 5;
/// an evicted slot's file no longer loads (changed, moved, digest)
pub const SLOT_RELOAD_REFUSED: i32 = 6;

/// A path as the file system takes it (a text that is not UTF-8 names no file here, as in the Zig on Windows).
pub fn path_of(bytes: &[u8]) -> Option<&Path> {
    std::str::from_utf8(bytes).ok().map(Path::new)
}

/// The storage of slot i, or of the default model.
fn store(e: &mut EState, i: usize) -> (&mut ModelSlot, &mut GenState) {
    if i == SLOT_NONE {
        (&mut e.default_model, &mut e.default_gen)
    } else {
        let r = &mut e.slots[i];
        (&mut r.model, &mut r.genst)
    }
}

/// slotExchange: the state in place and slot i's storage change places.
fn exchange(e: &mut EState, g: &mut Gen, i: usize) {
    let (m, s) = store(e, i);
    part_c::swap_model(m);
    g.swap_state(s);
}

/// slotPlace: put slot (or default) `to` in place; the state in place goes back into its own storage.
pub fn place(e: &mut EState, g: &mut Gen, to: usize) {
    if to == e.in_place {
        return;
    }
    let from = e.in_place;
    exchange(e, g, from);
    exchange(e, g, to);
    e.in_place = to;
}

/// neural_gen_release: free the decoder's state for the model in place -- its tokenizer, its prompt cache, its last
/// logits (their memory too: the budget counts it).
pub fn gen_release(g: &mut Gen) {
    bpe::free_bpe(g);
    decoder::reset_kv(&mut g.st);
    g.st.kv_ids = Vec::new();
    g.st.logits = Vec::new();
}

/// freeInPlace: the decoder's and the model's state in place freed, leaving them empty.
fn free_in_place(g: &mut Gen) {
    gen_release(g);
    part_c::model_free();
}

fn pool_bytes(p: Option<&Pool>) -> usize {
    // SAFETY: a live context of the pool.
    p.map_or(0, |p| unsafe { g::ggml_get_mem_size(p.ctx()) })
}

/// genBytes: the bytes a prompt cache and the last logits hold.
fn gen_bytes(s: &GenState) -> usize {
    s.logits.capacity() * 4 + s.kv_ids.capacity() * 4 + pool_bytes(s.kvctx.as_ref()) + pool_bytes(s.cvctx.as_ref())
}

fn bytes_in_place(g: &Gen) -> usize {
    part_c::held_bytes() + gen_bytes(&g.st)
}

fn bytes_stored(e: &EState, i: usize) -> usize {
    let (m, s) = if i == SLOT_NONE { (&e.default_model, &e.default_gen) } else { (&e.slots[i].model, &e.slots[i].genst) };
    part_c::slot_bytes(m) + gen_bytes(s)
}

fn bytes_of(e: &EState, g: &Gen, i: usize) -> usize {
    if i == e.in_place { bytes_in_place(g) } else { bytes_stored(e, i) }
}

/// heldTotal: the default, the slot in place, every resident slot.
fn held_total(e: &EState, g: &Gen) -> usize {
    let mut n = bytes_of(e, g, SLOT_NONE);
    for i in 0..MAX_SLOTS {
        if e.slots[i].used && e.slots[i].resident {
            n += bytes_of(e, g, i);
        }
    }
    n
}

/// slotEvict: free a slot's model; the slot keeps its name and file. Never called on the slot in place.
fn evict(e: &mut EState, g: &mut Gen, i: usize) {
    exchange(e, g, i); // its state in place, the state in place in its storage
    free_in_place(g);
    exchange(e, g, i); // back: the state in place again, its storage empty
    let r = &mut e.slots[i];
    r.model = ModelSlot::default();
    r.genst = GenState::new();
    r.resident = false;
}

/// The resident slot used least recently, not the one in place.
fn lru(e: &EState) -> usize {
    let mut lru = SLOT_NONE;
    for i in 0..MAX_SLOTS {
        let r = &e.slots[i];
        if !r.used || !r.resident || i == e.in_place {
            continue;
        }
        if lru == SLOT_NONE || r.last_use < e.slots[lru].last_use {
            lru = i;
        }
    }
    lru
}

/// slotFit: evict the least recently used resident slots until the held total is within the budget. False when what
/// is left -- the slot in place and the default -- is over it alone.
fn fit(e: &mut EState, g: &mut Gen) -> bool {
    if e.budget == 0 {
        return true;
    }
    while held_total(e, g) > e.budget {
        let l = lru(e);
        if l == SLOT_NONE {
            return false;
        }
        evict(e, g, l);
        e.slot_stats[2] += 1;
    }
    true
}

/// placeBack: put back what was in place before a refused call; a slot the budget evicted meanwhile gives way to the
/// default.
fn place_back(e: &mut EState, g: &mut Gen, before: usize) {
    if before != SLOT_NONE && !(e.slots[before].used && e.slots[before].resident) {
        place(e, g, SLOT_NONE);
    } else {
        place(e, g, before);
    }
}

/// fitsAlone: the model in place fits the budget beside the default alone, so evicting other slots can make room.
fn fits_alone(e: &EState, g: &Gen) -> bool {
    if e.budget == 0 {
        return true;
    }
    let dflt = if e.in_place == SLOT_NONE { 0 } else { bytes_stored(e, SLOT_NONE) };
    bytes_in_place(g) + dflt <= e.budget
}

/// slotFind: the slot of that name, or SLOT_NONE.
pub fn find(e: &EState, name: &[u8]) -> usize {
    (0..MAX_SLOTS).find(|&i| e.slots[i].used && e.slots[i].name == name).unwrap_or(SLOT_NONE)
}

/// makeRoom: evict least recently used slots until `need` more bytes fit the budget. False when they cannot -- the
/// default and what nothing may evict are over it already -- and then nothing is read.
fn make_room(e: &mut EState, g: &mut Gen, need: usize) -> bool {
    if e.budget == 0 {
        return true;
    }
    // beside the default alone it must fit, or nothing is evicted for it
    match need.checked_add(bytes_of(e, g, SLOT_NONE)) {
        Some(n) if n <= e.budget => {}
        _ => return false,
    }
    while held_total(e, g).saturating_add(need) > e.budget {
        let l = lru(e);
        if l == SLOT_NONE {
            return false;
        }
        evict(e, g, l);
        e.slot_stats[2] += 1;
    }
    true
}

/// slotRead: read slot i's file into it and put it in place. True when it loaded; false leaves it in place, empty.
/// ROOM FIRST: the weights are read whole, so their file's size is made room for before the file is read.
fn read(e: &mut EState, g: &mut Gen, i: usize) -> bool {
    let path = e.slots[i].path.clone();
    e.read_over = false;
    place(e, g, i);
    let size = path_of(&path)
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| usize::try_from(m.len()).ok())
        .unwrap_or(0);
    if !make_room(e, g, size) {
        e.read_over = true;
        return false;
    }
    e.slot_stats[4] += 1;
    if part_c::model_load_into(&path) != 1 {
        free_in_place(g);
        return false;
    }
    e.slots[i].resident = true;
    true
}

/// neural_slot_load: load a model file into the slot `name` (a slot of that name is replaced) and put it in place. 1
/// when it is in place; 0 with the status saying why, the model in place before the call left in place.
pub fn load(e: &mut EState, g: &mut Gen, name: &[u8], path: &[u8]) -> i32 {
    if name.is_empty() || name.len() > 63 || path.is_empty() || path.len() > 1023 {
        e.slot_status = SLOT_BAD_NAME;
        return 0;
    }
    if find(e, name) != SLOT_NONE {
        let _ = free(e, g, name);
    }
    let before = e.in_place;
    let Some(i) = (0..MAX_SLOTS).find(|&k| !e.slots[k].used) else {
        e.slot_status = SLOT_FULL;
        return 0;
    };
    e.slots[i] = SlotRec { used: true, name: name.to_vec(), path: path.to_vec(), ..SlotRec::default() };
    if !read(e, g, i) {
        place_back(e, g, before);
        e.slots[i] = SlotRec::default();
        e.slot_status = if e.read_over { SLOT_OVER_BUDGET } else { SLOT_LOAD_REFUSED };
        return 0;
    }
    e.tick += 1;
    e.slots[i].last_use = e.tick;
    e.slot_stats[0] += 1;
    if !fits_alone(e, g) || !fit(e, g) {
        free_in_place(g);
        e.slots[i].resident = false;
        place_back(e, g, before);
        e.slots[i] = SlotRec::default();
        e.slot_status = SLOT_OVER_BUDGET;
        return 0;
    }
    e.slot_status = SLOT_OK;
    1
}

/// neural_slot_select: put the slot `name` in place ("" puts the default model back), reading its file again if it was
/// evicted. 1 when it is in place; 0 with the status saying why, the model in place left as it was.
pub fn select(e: &mut EState, g: &mut Gen, name: &[u8]) -> i32 {
    if name.is_empty() {
        if e.in_place != SLOT_NONE {
            e.slot_stats[3] += 1;
        }
        place(e, g, SLOT_NONE);
        e.slot_status = SLOT_OK;
        return 1;
    }
    let i = find(e, name);
    if i == SLOT_NONE {
        e.slot_status = SLOT_UNKNOWN;
        return 0;
    }
    let before = e.in_place;
    if i != before {
        e.slot_stats[3] += 1;
    }
    if e.slots[i].resident {
        place(e, g, i);
    } else {
        if !read(e, g, i) {
            place_back(e, g, before);
            e.slots[i].model = ModelSlot::default();
            e.slots[i].genst = GenState::new();
            e.slot_status = if e.read_over { SLOT_OVER_BUDGET } else { SLOT_RELOAD_REFUSED };
            return 0;
        }
        e.slot_stats[1] += 1;
    }
    e.tick += 1;
    e.slots[i].last_use = e.tick;
    if !fits_alone(e, g) || !fit(e, g) {
        // only a budget lowered since it was loaded can refuse it: evict it, put back what was in place
        if i != before {
            place_back(e, g, before);
            if e.in_place != i {
                evict(e, g, i);
            }
        }
        e.slot_status = SLOT_OVER_BUDGET;
        return 0;
    }
    e.slot_status = SLOT_OK;
    1
}

/// neural_slot_free: free the slot `name` and forget it; when it is in place, the default model is put back in place.
/// 1 freed, 0 unknown.
pub fn free(e: &mut EState, g: &mut Gen, name: &[u8]) -> i32 {
    let i = find(e, name);
    if i == SLOT_NONE {
        e.slot_status = SLOT_UNKNOWN;
        return 0;
    }
    if e.in_place == i {
        place(e, g, SLOT_NONE);
    }
    if e.slots[i].resident {
        evict(e, g, i);
    }
    e.slots[i] = SlotRec::default();
    e.slot_status = SLOT_OK;
    1
}

/// The budget a number of bytes sets: 0 for none (0 or less), else the number cut toward zero; None for a number no
/// size of this machine holds (NaN, an infinity, 2^64 or more), where the Zig's @intFromFloat stops its host.
pub fn budget_of(bytes: f64) -> Option<usize> {
    if bytes <= 0.0 {
        return Some(0);
    }
    if !bytes.is_finite() || bytes >= 18_446_744_073_709_551_616.0 {
        return None;
    }
    // exact: a finite whole number from 0 up to below 2^64, checked above (the Zig's @intFromFloat cuts toward zero)
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = bytes.trunc() as u64;
    usize::try_from(whole).ok()
}

/// neural_slot_set_budget: set the budget across every model held and evict down to it. 1 within it; 0 when the model
/// in place and the default are over it alone (nothing in place is evicted).
pub fn set_budget(e: &mut EState, g: &mut Gen, budget: usize) -> i32 {
    e.budget = budget;
    if !fit(e, g) {
        e.slot_status = SLOT_OVER_BUDGET;
        return 0;
    }
    e.slot_status = SLOT_OK;
    1
}

/// neural_slot_held_bytes: the bytes every model holds now.
pub fn held_bytes(e: &EState, g: &Gen) -> usize {
    held_total(e, g)
}

/// neural_slot_bytes: the bytes the slot `name` holds (0 when evicted or unknown); "" names the default model.
pub fn slot_bytes(e: &EState, g: &Gen, name: &[u8]) -> usize {
    if name.is_empty() {
        return bytes_of(e, g, SLOT_NONE);
    }
    let i = find(e, name);
    if i == SLOT_NONE || !e.slots[i].resident {
        return 0;
    }
    bytes_of(e, g, i)
}

/// neural_slot_resident: 1 held in memory, 0 evicted to its file, -1 no slot of that name.
pub fn resident(e: &EState, name: &[u8]) -> i32 {
    let i = find(e, name);
    if i == SLOT_NONE {
        return -1;
    }
    i32::from(e.slots[i].resident)
}

/// neural_slot_count: the slots in use.
pub fn count(e: &EState) -> i32 {
    let n = e.slots.iter().filter(|r| r.used).count();
    i32::try_from(n).expect("at most 32 slots")
}

/// neural_slot_name_at: the name of the n-th slot in use (from 1), "" past the last (and for n below 1).
pub fn name_at(e: &EState, n: i32) -> Vec<u8> {
    let mut k: i32 = 0;
    for r in &e.slots {
        if !r.used {
            continue;
        }
        k += 1;
        if k == n {
            return r.name.clone();
        }
    }
    Vec::new()
}

/// neural_slot_in_place: the name of the slot in place ("" when the default model is).
pub fn in_place(e: &EState) -> Vec<u8> {
    if e.in_place == SLOT_NONE { Vec::new() } else { e.slots[e.in_place].name.clone() }
}

/// neural_slot_path: the file of the slot `name` ("" when no slot has that name).
pub fn slot_path(e: &EState, name: &[u8]) -> Vec<u8> {
    let i = find(e, name);
    if i == SLOT_NONE { Vec::new() } else { e.slots[i].path.clone() }
}

/// neural_slot_stat: k from 1 -- 1 slot loads, 2 reads back after an eviction, 3 evictions, 4 selects that changed the
/// model in place, 5 model files read; 0 for another k.
pub fn stat(e: &EState, k: i32) -> usize {
    match usize::try_from(k) {
        Ok(k @ 1..=5) => e.slot_stats[k - 1],
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_is_cut_toward_zero_and_refused_past_a_size() {
        assert_eq!(budget_of(0.0), Some(0));
        assert_eq!(budget_of(-5.0), Some(0));
        assert_eq!(budget_of(-0.5), Some(0));
        assert_eq!(budget_of(2.9), Some(2));
        assert_eq!(budget_of(1_000_000.0), Some(1_000_000));
        assert_eq!(budget_of(1e300), None);
        assert_eq!(budget_of(f64::INFINITY), None);
        assert_eq!(budget_of(f64::NAN), None);
        assert_eq!(budget_of(f64::NEG_INFINITY), Some(0));
    }
}
