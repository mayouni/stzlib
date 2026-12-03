//! StzHashMap: a map from text keys (bytes) to values, kept in insertion order, with a lookup index on the exact key.
//!
//! Ported from `engine/src/hashmap.zig` and its bridge `ring_bridge_hashmap.zig` at stzlib 9f08c4dec, function for
//! function. The values are stz_valuecore's nodes, the type stz_value makes, so a value handle made by stz_value can be
//! put, and a value this map answers can be read by stz_value. A key compared with case ignored goes through the
//! engine's one fold (casefold.rs, over utf8proc), scanning the entries in order, as hashmap.zig does.
//!
//! What the bridge adds: positions count from 1, and a position of 0 is read as 1 (`if (idx > 0) idx - 1 else 0`), as
//! the Zig bridge reads it; the null handle (0, or Haro's empty value) is a null map pointer, and each function answers
//! what hashmap.zig answers for one.
//!
//! Divergences from the Zig column, each by design:
//! * `get_string` and `keys` answer whole. The Zig bridge copies a text value into 8,192 bytes and the keys into
//!   65,536, and cuts what does not fit;
//! * a value `get`, `get_cs` or `value_at` answers shares the map's node: a change made through it is a change of the
//!   map's value, as in Zig, but it stays readable after the map is freed, cleared or the key put again, where the Zig
//!   handle points at freed memory; freeing it drops one share, where Zig frees the map's own value;
//! * a float value read by `get_int` whose integer part no i64 holds is refused, where Zig's @intFromFloat stops the
//!   host.

use crate::casefold;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_valuecore as core;

/// The object a value handle holds, in either library.
pub use stz_valuecore::Node;

struct Entries {
    /// the ORDER: keys and values in insertion order
    entries: Vec<(Vec<u8>, Node)>,
    /// the LOOKUP on the exact key: key -> position in `entries`
    index: HashMap<Vec<u8>, usize>,
}

/// The object a map handle holds.
pub struct StzHashMap {
    inner: Mutex<Entries>,
}

impl StzHashMap {
    fn empty() -> StzHashMap {
        StzHashMap { inner: Mutex::new(Entries { entries: Vec::new(), index: HashMap::new() }) }
    }

    /// The entries, locked; a poisoned lock is taken back, since no operation panics half-way through a change.
    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Entries {
    /// hashmap.zig's `findIndex`: the index answers an exact key; a key with case ignored is a scan in order.
    fn find(&self, key: &[u8], case_sensitive: bool) -> Option<usize> {
        if case_sensitive {
            return self.index.get(key).copied();
        }
        self.entries.iter().position(|(k, _)| casefold::eql(k, key))
    }

    /// An upsert: a key already there keeps its position and takes the new value; a new key goes at the end.
    fn put(&mut self, key: &[u8], node: Node) {
        if let Some(i) = self.find(key, true) {
            self.entries[i].1 = node;
            return;
        }
        self.entries.push((key.to_vec(), node));
        self.index.insert(key.to_vec(), self.entries.len() - 1);
    }
}

fn from_one(index: usize) -> usize {
    if index > 0 { index - 1 } else { 0 }
}

/// The value at `key`, shared, with the map's lock released.
fn node_at(m: Option<&StzHashMap>, key: &[u8], case_sensitive: bool) -> Option<Node> {
    let e = m?.lock();
    let i = e.find(key, case_sensitive)?;
    Some(e.entries[i].1.clone())
}

/// The position of `key`, from 1, or 0.
fn position(m: Option<&StzHashMap>, key: &[u8], case_sensitive: bool) -> i64 {
    let Some(m) = m else {
        return 0;
    };
    match m.lock().find(key, case_sensitive) {
        Some(i) => i64::try_from(i).expect("a position fits an i64") + 1,
        None => 0,
    }
}

// ---- lifecycle ---------------------------------------------------------------------------------------------------------------

pub fn new() -> StzHashMap {
    StzHashMap::empty()
}

/// The handle released, and the map with it.
pub fn free(m: Option<StzHashMap>) {
    drop(m);
}

pub fn len(m: Option<&StzHashMap>) -> usize {
    m.map_or(0, |m| m.lock().entries.len())
}

// ---- put (an upsert) ---------------------------------------------------------------------------------------------------------

/// Puts a copy of `v`, as hashmap.zig puts its clone. The copy is taken before the map is locked: `v` may be a value
/// of this very map.
pub fn put(m: Option<&StzHashMap>, key: &[u8], v: Option<&Node>) -> i32 {
    let (Some(m), Some(v)) = (m, v) else {
        return -1;
    };
    let copy = v.deep_clone();
    m.lock().put(key, copy);
    0
}

pub fn put_int(m: Option<&StzHashMap>, key: &[u8], n: i64) -> i32 {
    let Some(m) = m else {
        return -1;
    };
    m.lock().put(key, core::new_int(n));
    0
}

pub fn put_float(m: Option<&StzHashMap>, key: &[u8], f: f64) -> i32 {
    let Some(m) = m else {
        return -1;
    };
    m.lock().put(key, core::new_float(f));
    0
}

pub fn put_string(m: Option<&StzHashMap>, key: &[u8], s: &[u8]) -> i32 {
    let Some(m) = m else {
        return -1;
    };
    m.lock().put(key, core::new_string(s));
    0
}

// ---- get -------------------------------------------------------------------------------------------------------------------

pub fn get(m: Option<&StzHashMap>, key: &[u8]) -> Option<Node> {
    node_at(m, key, true)
}

pub fn get_cs(m: Option<&StzHashMap>, key: &[u8], case_sensitive: i32) -> Option<Node> {
    node_at(m, key, case_sensitive != 0)
}

pub fn get_int(m: Option<&StzHashMap>, key: &[u8]) -> Result<i64, String> {
    match node_at(m, key, true) {
        Some(n) => core::get_int(Some(&n)),
        None => Ok(0),
    }
}

pub fn get_float(m: Option<&StzHashMap>, key: &[u8]) -> f64 {
    match node_at(m, key, true) {
        Some(n) => core::get_float(Some(&n)),
        None => 0.0,
    }
}

/// A text value, whole; nothing for a missing key or a value of another type.
pub fn get_string(m: Option<&StzHashMap>, key: &[u8]) -> Vec<u8> {
    match node_at(m, key, true) {
        Some(n) => core::get_string(Some(&n)),
        None => Vec::new(),
    }
}

// ---- has, find, remove ----------------------------------------------------------------------------------------------------

pub fn has_key(m: Option<&StzHashMap>, key: &[u8]) -> i32 {
    i32::from(position(m, key, true) > 0)
}

pub fn has_key_cs(m: Option<&StzHashMap>, key: &[u8], case_sensitive: i32) -> i32 {
    i32::from(position(m, key, case_sensitive != 0) > 0)
}

pub fn find_key(m: Option<&StzHashMap>, key: &[u8]) -> i64 {
    position(m, key, true)
}

pub fn find_key_cs(m: Option<&StzHashMap>, key: &[u8], case_sensitive: i32) -> i64 {
    position(m, key, case_sensitive != 0)
}

/// Removes the entry of the exact key; the entries after it move up one position, and the index follows them.
pub fn remove(m: Option<&StzHashMap>, key: &[u8]) -> i32 {
    let Some(m) = m else {
        return -1;
    };
    let mut e = m.lock();
    let Some(idx) = e.find(key, true) else {
        return -1;
    };
    let (k, _) = e.entries.remove(idx);
    e.index.remove(&k);
    for v in e.index.values_mut() {
        if *v > idx {
            *v -= 1;
        }
    }
    0
}

// ---- positions -------------------------------------------------------------------------------------------------------------

pub fn key_at(m: Option<&StzHashMap>, index: usize) -> Vec<u8> {
    let Some(m) = m else {
        return Vec::new();
    };
    m.lock().entries.get(from_one(index)).map_or_else(Vec::new, |(k, _)| k.clone())
}

pub fn value_at(m: Option<&StzHashMap>, index: usize) -> Option<Node> {
    m?.lock().entries.get(from_one(index)).map(|(_, v)| v.clone())
}

// ---- clear, clone, keys, merge ----------------------------------------------------------------------------------------------

pub fn clear(m: Option<&StzHashMap>) -> i32 {
    let Some(m) = m else {
        return -1;
    };
    let mut e = m.lock();
    e.entries.clear();
    e.index.clear();
    0
}

/// The entries, each value shared, with the map's lock released.
fn entries_of(m: &StzHashMap) -> Vec<(Vec<u8>, Node)> {
    m.lock().entries.clone()
}

/// A new map: the same keys in the same order, each value copied.
pub fn clone(m: Option<&StzHashMap>) -> Option<StzHashMap> {
    let src = entries_of(m?);
    let out = StzHashMap::empty();
    {
        let mut e = out.lock();
        for (k, v) in src {
            e.put(&k, v.deep_clone());
        }
    }
    Some(out)
}

/// The keys in order, separated by a zero byte, whole.
pub fn keys(m: Option<&StzHashMap>) -> Vec<u8> {
    let Some(m) = m else {
        return Vec::new();
    };
    let e = m.lock();
    let mut out = Vec::new();
    for (i, (k, _)) in e.entries.iter().enumerate() {
        out.extend_from_slice(k);
        if i + 1 < e.entries.len() {
            out.push(0);
        }
    }
    out
}

/// Puts every entry of `src` into `dest`, in `src`'s order. The entries are read before `dest` is locked, so a map
/// merged into itself is merged with what it held.
pub fn merge(dest: Option<&StzHashMap>, src: Option<&StzHashMap>) -> i32 {
    let (Some(d), Some(s)) = (dest, src) else {
        return -1;
    };
    let copies: Vec<(Vec<u8>, Node)> = entries_of(s).into_iter().map(|(k, v)| (k, v.deep_clone())).collect();
    let mut e = d.lock();
    for (k, v) in copies {
        e.put(&k, v);
    }
    0
}

// ---- the test blocks of hashmap.zig, the same values -----------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_upsert_remove_case() {
        let m = new();
        put_int(Some(&m), b"age", 42);
        put_string(Some(&m), b"name", b"Mansour");
        put_float(Some(&m), b"score", 9.5);
        assert_eq!(3, len(Some(&m)));
        assert_eq!(Ok(42), get_int(Some(&m), b"age"));
        assert_eq!(9.5, get_float(Some(&m), b"score"));
        assert_eq!(b"Mansour".to_vec(), get_string(Some(&m), b"name"));
        put_int(Some(&m), b"age", 20);
        assert_eq!(Ok(20), get_int(Some(&m), b"age"));
        assert_eq!(3, len(Some(&m)));
        assert_eq!(0, remove(Some(&m), b"age"));
        assert_eq!(0, has_key(Some(&m), b"age"));
        assert_eq!(1, find_key(Some(&m), b"name"));
        assert_eq!(2, find_key(Some(&m), b"score"));
        put_int(Some(&m), b"Name", 1);
        assert!(get(Some(&m), b"NAME").is_none());
        assert_eq!(1, find_key_cs(Some(&m), b"NAME", 0));
        assert_eq!(b"name\0score\0Name".to_vec(), keys(Some(&m)));
    }

    #[test]
    fn clone_merge_values() {
        let a = new();
        let b = new();
        put_int(Some(&a), b"x", 1);
        put_int(Some(&b), b"y", 2);
        put_int(Some(&b), b"x", 99);
        assert_eq!(0, merge(Some(&a), Some(&b)));
        assert_eq!(2, len(Some(&a)));
        assert_eq!(Ok(99), get_int(Some(&a), b"x"));
        assert_eq!(0, merge(Some(&a), Some(&a)));
        assert_eq!(2, len(Some(&a)));
        let c = clone(Some(&a)).expect("a clone");
        assert_eq!(0, clear(Some(&a)));
        assert_eq!(2, len(Some(&c)));
        assert_eq!(0, put(Some(&c), b"v", Some(&core::new_int(5))));
        let v = get(Some(&c), b"v").expect("the value");
        assert_eq!(0, put(Some(&c), b"v", Some(&v)));
        assert_eq!(Ok(5), get_int(Some(&c), b"v"));
        assert_eq!(-1, put(None, b"x", Some(&v)));
        assert_eq!(0, len(None));
    }

    #[test]
    fn case_insensitive_across_scripts() {
        let m = new();
        put_int(Some(&m), "όνομα".as_bytes(), 1);
        put_int(Some(&m), "straße".as_bytes(), 2);
        put_int(Some(&m), b"kelvin", 3);
        assert_eq!(1, find_key_cs(Some(&m), "ΌΝΟΜΑ".as_bytes(), 0));
        assert_eq!(0, find_key_cs(Some(&m), "ΌΝΟΜΑ".as_bytes(), 1));
        assert_eq!(2, find_key_cs(Some(&m), b"STRASSE", 0));
        assert_eq!(1, has_key_cs(Some(&m), "\u{212A}ELVIN".as_bytes(), 0));
        assert!(get_cs(Some(&m), b"STRASSE", 1).is_none());
    }
}
