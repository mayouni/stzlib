//! A named-parameter store with type tracking, for Softanza's named-params paradigm (`:param = value`): up to 256
//! variables in one store of the process, each a name of 1 to 64 bytes, a type, a number and a text of at most 256
//! bytes.
//!
//! Ported from `engine/src/namedvars.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_namedvars.zig`. As in the Zig, every number is kept as a double (an integer past 2^53 is rounded when it
//! is set); a set answers the slot, or -1 for a name outside 1 to 64 bytes, -3 for a text past 256 bytes, -2 when no
//! slot is free; a slot keeps the fields a later set of another type does not write, as the Zig's does.
//!
//! One difference from the Zig, a divergence in the batch's report: `nv_get_int` of a double no i64 holds (infinity,
//! NaN, a magnitude from 2^63) is refused, where namedvars.zig's `@intFromFloat` stops the host process (ReleaseSafe).
//!
//! The Zig's process-wide store (`var` at file level) is a static `Mutex`, taken back when poisoned.

use std::sync::{Mutex, MutexGuard};

const MAX_VARS: usize = 256;
const MAX_NAME: usize = 64;
const MAX_VAL: usize = 256;

// namedvars.zig's VarType
const NONE: i32 = 0;
const INT_T: i32 = 1;
const FLOAT_T: i32 = 2;
const STRING_T: i32 = 3;
const BOOL_T: i32 = 4;

#[derive(Clone, Copy)]
struct NamedVar {
    name: [u8; MAX_NAME],
    name_len: usize,
    str_val: [u8; MAX_VAL],
    str_len: usize,
    num_val: f64,
    var_type: i32,
    active: bool,
}

impl NamedVar {
    const EMPTY: NamedVar = NamedVar {
        name: [0; MAX_NAME],
        name_len: 0,
        str_val: [0; MAX_VAL],
        str_len: 0,
        num_val: 0.0,
        var_type: NONE,
        active: false,
    };
}

static VARS: Mutex<[NamedVar; MAX_VARS]> = Mutex::new([NamedVar::EMPTY; MAX_VARS]);

fn vars() -> MutexGuard<'static, [NamedVar; MAX_VARS]> {
    // Nothing here panics while the store is held; were it to, each slot is whole between two statements, so the
    // store is taken back rather than refused for good.
    VARS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The slot of the active variable named `name`.
fn find_var(vars: &[NamedVar; MAX_VARS], name: &[u8]) -> Option<usize> {
    let nlen = name.len();
    (0..MAX_VARS).find(|&i| vars[i].active && vars[i].name_len == nlen && vars[i].name[..nlen] == *name)
}

/// The slot a set writes: the name's own, else the first free one; None when every slot is taken.
fn slot_for(vars: &[NamedVar; MAX_VARS], name: &[u8]) -> Option<usize> {
    find_var(vars, name).or_else(|| (0..MAX_VARS).find(|&i| !vars[i].active))
}

/// A slot as the answer of a set: below MAX_VARS (256), so it always fits.
fn slot_answer(idx: usize) -> i32 {
    i32::try_from(idx).unwrap_or(-2)
}

fn name_ok(name: &[u8]) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME
}

/// Writes the name of a set into its slot and marks it active with `var_type`.
fn write_name(v: &mut NamedVar, name: &[u8], var_type: i32) {
    v.name[..name.len()].copy_from_slice(name);
    v.name_len = name.len();
    v.var_type = var_type;
    v.active = true;
}

/// Zig's `@floatFromInt` of an i64: the nearest double, ties to even. Rust's `as` from i64 to f64 rounds the same way,
/// and no `try_from` exists for this conversion.
fn float_from_int(val: i64) -> f64 {
    val as f64
}

pub fn nv_set_int(name: &[u8], val: i64) -> i32 {
    if !name_ok(name) {
        return -1;
    }
    let mut vars = vars();
    let Some(idx) = slot_for(&vars, name) else { return -2 };
    let v = &mut vars[idx];
    write_name(v, name, INT_T);
    v.num_val = float_from_int(val);
    slot_answer(idx)
}

pub fn nv_set_float(name: &[u8], val: f64) -> i32 {
    if !name_ok(name) {
        return -1;
    }
    let mut vars = vars();
    let Some(idx) = slot_for(&vars, name) else { return -2 };
    let v = &mut vars[idx];
    write_name(v, name, FLOAT_T);
    v.num_val = val;
    slot_answer(idx)
}

pub fn nv_set_string(name: &[u8], val: &[u8]) -> i32 {
    if !name_ok(name) {
        return -1;
    }
    if val.len() > MAX_VAL {
        return -3;
    }
    let mut vars = vars();
    let Some(idx) = slot_for(&vars, name) else { return -2 };
    let v = &mut vars[idx];
    write_name(v, name, STRING_T);
    v.str_val[..val.len()].copy_from_slice(val);
    v.str_len = val.len();
    slot_answer(idx)
}

pub fn nv_set_bool(name: &[u8], val: i32) -> i32 {
    if !name_ok(name) {
        return -1;
    }
    let mut vars = vars();
    let Some(idx) = slot_for(&vars, name) else { return -2 };
    let v = &mut vars[idx];
    write_name(v, name, BOOL_T);
    v.num_val = if val != 0 { 1.0 } else { 0.0 };
    slot_answer(idx)
}

pub fn nv_get_type(name: &[u8]) -> i32 {
    if name.is_empty() {
        return 0;
    }
    let vars = vars();
    find_var(&vars, name).map_or(0, |idx| vars[idx].var_type)
}

/// The variable's number rounded toward zero, as Zig's `@intFromFloat`; refused when no i64 holds it.
pub fn nv_get_int(name: &[u8]) -> Result<i64, String> {
    if name.is_empty() {
        return Ok(0);
    }
    let vars = vars();
    let Some(idx) = find_var(&vars, name) else { return Ok(0) };
    let f = vars[idx].num_val;
    stz_seam::exact_i64(f.trunc()).ok_or_else(|| format!("the variable's value {f} is outside the range of a 64-bit integer"))
}

pub fn nv_get_float(name: &[u8]) -> f64 {
    if name.is_empty() {
        return 0.0;
    }
    let vars = vars();
    find_var(&vars, name).map_or(0.0, |idx| vars[idx].num_val)
}

pub fn nv_get_string(name: &[u8]) -> Vec<u8> {
    if name.is_empty() {
        return Vec::new();
    }
    let vars = vars();
    match find_var(&vars, name) {
        Some(idx) => vars[idx].str_val[..vars[idx].str_len].to_vec(),
        None => Vec::new(),
    }
}

pub fn nv_has(name: &[u8]) -> i32 {
    if name.is_empty() {
        return 0;
    }
    if find_var(&vars(), name).is_some() { 1 } else { 0 }
}

pub fn nv_remove(name: &[u8]) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let mut vars = vars();
    let Some(idx) = find_var(&vars, name) else { return -2 };
    vars[idx].active = false;
    0
}

pub fn nv_count() -> i32 {
    let mut c: i32 = 0;
    for v in vars().iter() {
        if v.active {
            c += 1;
        }
    }
    c
}

pub fn nv_clear() {
    let mut vars = vars();
    for v in vars.iter_mut() {
        *v = NamedVar::EMPTY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The six test blocks of namedvars.zig. The store is one for the process, so they run as one test, in order.
    #[test]
    fn the_test_blocks_of_namedvars_zig() {
        nv_clear();
        nv_set_int(b"count", 42);
        assert_eq!(nv_get_int(b"count"), Ok(42));
        assert_eq!(nv_get_type(b"count"), 1);

        nv_clear();
        nv_set_string(b"name", b"Alice");
        assert_eq!(nv_get_string(b"name"), b"Alice");

        // the Zig block sets 3.14; 3.25 is a double exactly, and is not a constant clippy reads as a rounded pi
        nv_clear();
        nv_set_float(b"ratio", 3.25);
        assert!((nv_get_float(b"ratio") - 3.25).abs() < 0.001);

        nv_clear();
        nv_set_int(b"x", 10);
        assert_eq!(nv_has(b"x"), 1);
        nv_remove(b"x");
        assert_eq!(nv_has(b"x"), 0);

        nv_clear();
        nv_set_int(b"a", 1);
        nv_set_int(b"b", 2);
        assert_eq!(nv_count(), 2);
        nv_clear();
        assert_eq!(nv_count(), 0);

        nv_clear();
        nv_set_int(b"x", 10);
        nv_set_int(b"x", 20);
        assert_eq!(nv_get_int(b"x"), Ok(20));
        assert_eq!(nv_count(), 1);

        // the bounds, the rounding, and the divergence
        nv_clear();
        assert_eq!(nv_set_int(&[b'n'; 65], 1), -1);
        assert_eq!(nv_set_string(b"v", &[b'v'; 257]), -3);
        nv_set_float(b"neg", -3.75);
        assert_eq!(nv_get_int(b"neg"), Ok(-3));
        nv_set_int(b"max", i64::MAX);
        assert!(nv_get_int(b"max").is_err());
        nv_set_float(b"nan", f64::NAN);
        assert!(nv_get_int(b"nan").is_err());
        nv_clear();
    }
}
