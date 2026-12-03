//! Adverbs: named sets of flags that modify an operation -- the suffixes of Softanza's method names (CS caseless, XT
//! extended, Q fluent, IB index-based, Z reversed, ZZ reversed and deep, W widened, U unique, S sorted, B bounded) kept
//! as bits that compose. One table for the process: 64 adverbs, each a name of 1 to 32 bytes and 32 bits of flags.
//!
//! Ported from `engine/src/adverb.zig` and `ring_bridge_adverb.zig` at stzlib 9f08c4dec, function for function. The
//! Zig file-level `var adverbs` is one static `Mutex` here, taken back when poisoned. Names are compared as bytes. The
//! Zig bridge converts a name's length to an i32 with `@intCast`; so does this port, where a name past 2^31 bytes is
//! refused at the seam instead of stopping the host.

use std::sync::{Mutex, MutexGuard};

const MAX_ADVERBS: usize = 64;
const MAX_NAME: i32 = 32;

/// The flag bits, as adverb.zig's `Flags` names them.
pub mod flags {
    pub const CASELESS: u32 = 1;
    pub const REVERSED: u32 = 2;
    pub const UNIQUE: u32 = 4;
    pub const SORTED: u32 = 8;
    pub const BOUNDED: u32 = 16;
    pub const FLUENT: u32 = 32;
    pub const EXTENDED: u32 = 64;
    pub const INDEX_BASED: u32 = 128;
    pub const DEEP: u32 = 256;
    pub const WIDENED: u32 = 512;
}

struct Adverb {
    name: Vec<u8>,
    flag_bits: u32,
    active: bool,
}

impl Adverb {
    const EMPTY: Adverb = Adverb { name: Vec::new(), flag_bits: 0, active: false };
}

type Table = [Adverb; MAX_ADVERBS];

static ADVERBS: Mutex<Table> = Mutex::new([const { Adverb::EMPTY }; MAX_ADVERBS]);

fn table() -> MutexGuard<'static, Table> {
    // the table is whole after any panic, so a poisoned lock is taken back
    ADVERBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A name's length as the i32 the Zig bridge makes of it (`@intCast`).
fn name_len(name: &[u8]) -> i32 {
    i32::try_from(name.len()).expect("a name past 2^31 bytes")
}

fn find_adverb(t: &Table, name: &[u8]) -> Option<usize> {
    t.iter().position(|a| a.active && a.name == name)
}

fn define_in(t: &mut Table, name: &[u8], flags: u32) -> i32 {
    let len = name_len(name);
    if len <= 0 || len > MAX_NAME {
        return -1;
    }
    let idx = match find_adverb(t, name) {
        Some(i) => i,
        None => match t.iter().position(|a| !a.active) {
            Some(i) => i,
            None => return -2,
        },
    };
    let a = &mut t[idx];
    a.name.clear();
    a.name.extend_from_slice(name);
    a.flag_bits = flags;
    a.active = true;
    i32::try_from(idx).expect("an index of the table is below 64")
}

fn flags_in(t: &Table, name: &[u8]) -> u32 {
    if name_len(name) <= 0 {
        return 0;
    }
    match find_adverb(t, name) {
        Some(idx) => t[idx].flag_bits,
        None => 0,
    }
}

fn clear_in(t: &mut Table) {
    for a in t.iter_mut() {
        *a = Adverb::EMPTY;
    }
}

/// Defines `name` with `flags`, or redefines it in its place: its index in the table; -1 for a name of 0 or more than
/// 32 bytes; -2 when the 64 places are taken and `name` is not one of them.
pub fn adv_define(name: &[u8], flags: u32) -> i32 {
    define_in(&mut table(), name, flags)
}

/// The flags of `name`; 0 for a name not defined.
pub fn adv_flags(name: &[u8]) -> u32 {
    flags_in(&table(), name)
}

/// 1 when `name` carries any of the bits of `flag`.
pub fn adv_has_flag(name: &[u8], flag: u32) -> i32 {
    let f = adv_flags(name);
    if f & flag != 0 { 1 } else { 0 }
}

/// The flags of both names, together.
pub fn adv_compose(a_name: &[u8], b_name: &[u8]) -> u32 {
    let fa = adv_flags(a_name);
    let fb = adv_flags(b_name);
    fa | fb
}

pub fn adv_count() -> i32 {
    let t = table();
    let mut c: i32 = 0;
    for a in t.iter() {
        if a.active {
            c += 1;
        }
    }
    c
}

pub fn adv_clear() {
    clear_in(&mut table());
}

/// Empties the table and defines Softanza's ten suffixes, in adverb.zig's order.
pub fn adv_init_defaults() {
    let mut t = table();
    clear_in(&mut t);
    define_in(&mut t, b"CS", flags::CASELESS);
    define_in(&mut t, b"XT", flags::EXTENDED);
    define_in(&mut t, b"Q", flags::FLUENT);
    define_in(&mut t, b"IB", flags::INDEX_BASED);
    define_in(&mut t, b"Z", flags::REVERSED);
    define_in(&mut t, b"ZZ", flags::REVERSED | flags::DEEP);
    define_in(&mut t, b"W", flags::WIDENED);
    define_in(&mut t, b"U", flags::UNIQUE);
    define_in(&mut t, b"S", flags::SORTED);
    define_in(&mut t, b"B", flags::BOUNDED);
}
