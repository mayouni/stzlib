//! The comparisons every operation of the group reads -- list.zig's valueEqlCS, valueCompareCS and its value hash set --
//! and the small helpers of the bridge (1-based indexes, counts). The list object itself, `List` with its storage
//! `Mode`, is stz_listcore's (list/core), so the libraries that take stz_list's handles read the same type.
//!
//! Ported from `engine/src/list.zig` at stzlib 9f08c4dec. Every operation whose Zig bridge resolves its list with getL
//! or getLC marks it boxed (`boxed`); the typed ones (sort, reverse, unique, classify, the set operations, the
//! aggregates, findallint, contenttoringlist) leave its mode as it is, as Zig does.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::casefold;
pub use stz_listcore::{List, Mode, Node, Plain, Value, boxed};

/// The bridge's 1-based index: `if (idx > 0) idx - 1 else 0`.
pub fn from_one(index: usize) -> usize {
    if index > 0 { index - 1 } else { 0 }
}

/// A count or a position as an i64 (a list index is far below 2^63).
pub fn to_i64(n: usize) -> i64 {
    i64::try_from(n).expect("a list position fits an i64")
}

/// A count as an i32, as list.zig counts with `i32 += 1`: the same overflow, a panic, on the same input.
pub fn to_i32(n: usize) -> i32 {
    i32::try_from(n).expect("integer overflow")
}

/// Replaces the content of `item` with a new copy of `p`, keeping the item's node (list.zig's `item.* = cloned.*`).
pub fn set_content(item: &Node, p: &Plain) {
    let fresh = Node::from_plain(p);
    let v = std::mem::replace(&mut *fresh.lock(), Value::Null);
    *item.lock() = v;
}

// ---- comparisons -----------------------------------------------------------------------------------------------------

/// list.zig's valueEqlCS: with case, value.zig's `eql`; with case ignored, the same type, texts equal by the fold, and
/// lists item by item with case ignored.
pub fn eql_cs(a: &Plain, b: &Plain, cs: bool) -> bool {
    if cs {
        return a.eql(b);
    }
    if a.tag() != b.tag() {
        return false;
    }
    match (a, b) {
        (Plain::Str(x), Plain::Str(y)) => casefold::compare(x, y) == 0,
        (Plain::List(x), Plain::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eql_cs(p, q, false)),
        _ => a.eql(b),
    }
}

/// list.zig's valueCompareCS: with case, value.zig's `compare`; with case ignored, values of two types by their type
/// codes (an int and a float too), texts by the fold, lists item by item then the shorter first.
pub fn compare_cs(a: &Plain, b: &Plain, cs: bool) -> i32 {
    if cs {
        return a.compare(b);
    }
    if a.tag() != b.tag() {
        return a.tag() - b.tag();
    }
    match (a, b) {
        (Plain::Str(x), Plain::Str(y)) => casefold::compare(x, y),
        (Plain::List(x), Plain::List(y)) => {
            for (p, q) in x.iter().zip(y) {
                let c = compare_cs(p, q, false);
                if c != 0 {
                    return c;
                }
            }
            match x.len().cmp(&y.len()) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }
        }
        _ => a.compare(b),
    }
}

/// A stable merge sort by `less`: an item moves before another only when it is less, so equal items keep their order,
/// as Zig's std.mem.sort (a stable block sort) keeps it. For a consistent order the two give the one stable result; the
/// sort never stops on an inconsistent one (NaN), where the standard library's sort may.
pub fn merge_sort<T>(mut items: Vec<T>, less: &dyn Fn(&T, &T) -> bool) -> Vec<T> {
    if items.len() <= 1 {
        return items;
    }
    let right = items.split_off(items.len() / 2);
    let mut l = merge_sort(items, less).into_iter().peekable();
    let mut r = merge_sort(right, less).into_iter().peekable();
    let mut out = Vec::new();
    loop {
        let take_right = match (l.peek(), r.peek()) {
            (Some(a), Some(b)) => less(b, a),
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (None, None) => break,
        };
        let next = if take_right { r.next() } else { l.next() };
        if let Some(x) = next {
            out.push(x);
        }
    }
    out
}

// ---- the value set ----------------------------------------------------------------------------------------------------

/// The hash of a value. With `bits`, a float is hashed by its bits, as list.zig's value set hashes it, so 0.0 and
/// -0.0, equal as values, are two keys of the set (in both); without, -0.0 is hashed as 0.0, so equal values always
/// hash equal, for the operations list.zig runs as a scan with valueEqlCS. NaN equals nothing, itself included.
fn hash_into(h: &mut DefaultHasher, v: &Plain, cs: bool, bits: bool) {
    v.tag().hash(h);
    match v {
        Plain::Null => {}
        Plain::Bool(b) => b.hash(h),
        Plain::Int(n) => n.hash(h),
        Plain::Float(f) => {
            let f = if !bits && *f == 0.0 { 0.0 } else { *f };
            f.to_bits().hash(h);
        }
        Plain::Str(s) => {
            if cs {
                s.hash(h);
            } else {
                casefold::fold(s).hash(h);
            }
        }
        Plain::List(items) => {
            for item in items {
                hash_into(h, item, cs, bits);
            }
        }
    }
}

fn hash_of(v: &Plain, cs: bool, bits: bool) -> u64 {
    let mut h = DefaultHasher::new();
    hash_into(&mut h, v, cs, bits);
    h.finish()
}

/// list.zig's ValueSet: the values met so far, by value, case ignored or not.
pub struct ValueSet {
    cs: bool,
    bits: bool,
    buckets: HashMap<u64, Vec<Plain>>,
}

impl ValueSet {
    /// list.zig's ValueSet: a float is a key by its bits.
    pub fn new(cs: bool) -> ValueSet {
        ValueSet { cs, bits: true, buckets: HashMap::new() }
    }

    /// A set by valueEqlCS alone, for what list.zig answers with a scan.
    pub fn by_value(cs: bool) -> ValueSet {
        ValueSet { cs, bits: false, buckets: HashMap::new() }
    }

    pub fn contains(&self, v: &Plain) -> bool {
        match self.buckets.get(&hash_of(v, self.cs, self.bits)) {
            Some(b) => b.iter().any(|x| eql_cs(x, v, self.cs)),
            None => false,
        }
    }

    /// Adds `v`; true when it was not in the set (Zig's `!gop.found_existing`).
    pub fn insert(&mut self, v: &Plain) -> bool {
        let cs = self.cs;
        let b = self.buckets.entry(hash_of(v, cs, self.bits)).or_default();
        if b.iter().any(|x| eql_cs(x, v, cs)) {
            return false;
        }
        b.push(dup(v));
        true
    }
}

/// A map from a value to a number (a group, a count), by value, case ignored or not: the ValueSet with an answer.
pub struct ValueIndex {
    cs: bool,
    bits: bool,
    buckets: HashMap<u64, Vec<(Plain, usize)>>,
}

impl ValueIndex {
    /// Keyed as list.zig's ValueSet keys: a float by its bits.
    pub fn new(cs: bool) -> ValueIndex {
        ValueIndex { cs, bits: true, buckets: HashMap::new() }
    }

    /// Keyed by valueEqlCS alone, for what list.zig answers with a scan.
    pub fn by_value(cs: bool) -> ValueIndex {
        ValueIndex { cs, bits: false, buckets: HashMap::new() }
    }

    pub fn get(&self, v: &Plain) -> Option<usize> {
        let b = self.buckets.get(&hash_of(v, self.cs, self.bits))?;
        b.iter().find(|(x, _)| eql_cs(x, v, self.cs)).map(|(_, n)| *n)
    }

    /// The number `v` has, or `next` after giving it that number.
    pub fn get_or_insert(&mut self, v: &Plain, next: usize) -> (usize, bool) {
        let cs = self.cs;
        let b = self.buckets.entry(hash_of(v, cs, self.bits)).or_default();
        if let Some((_, n)) = b.iter().find(|(x, _)| eql_cs(x, v, cs)) {
            return (*n, true);
        }
        b.push((dup(v), next));
        (next, false)
    }
}

/// A copy of a value (stz_valuecore's Plain has no Clone).
pub fn dup(p: &Plain) -> Plain {
    match p {
        Plain::Null => Plain::Null,
        Plain::Bool(b) => Plain::Bool(*b),
        Plain::Int(n) => Plain::Int(*n),
        Plain::Float(f) => Plain::Float(*f),
        Plain::Str(s) => Plain::Str(s.clone()),
        Plain::List(items) => Plain::List(items.iter().map(dup).collect()),
    }
}
