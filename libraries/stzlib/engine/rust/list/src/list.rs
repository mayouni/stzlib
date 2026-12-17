//! The comparisons every operation of the group reads -- list.zig's valueEqlCS, valueCompareCS and its value hash set --
//! and the small helpers of the bridge (1-based indexes, counts). The list object itself, `List` with its storage
//! `Mode`, is stz_listcore's (list/core), so the libraries that take stz_list's handles read the same type.
//!
//! Ported from `engine/src/list.zig` at stzlib 9f08c4dec. Every operation whose Zig bridge resolves its list with getL
//! or getLC marks it boxed (`boxed`); the typed ones (sort, reverse, unique, classify, the set operations, the
//! aggregates, findallint, contenttoringlist) leave its mode as it is, as Zig does.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};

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
pub fn merge_sort<T>(items: Vec<T>, less: &dyn Fn(&T, &T) -> bool) -> Vec<T> {
    let order = merge_order(&items, less);
    let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
    order.iter().filter_map(|&i| slots.get_mut(i).and_then(Option::take)).collect()
}

/// The positions of `items` in merge-sorted order. It splits where the recursive merge sort always split (the left
/// half holds `len / 2` items) and takes from the right only when its item is less, so it answers the same order as
/// that sort for every `less`, an inconsistent one (NaN) included. One buffer serves every level: no vector is made
/// per merge and no item moves.
pub fn merge_order<T>(items: &[T], less: &dyn Fn(&T, &T) -> bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..items.len()).collect();
    let mut buf = idx.clone();
    sort_range(items, less, &mut idx, &mut buf, 0, items.len());
    idx
}

fn sort_range<T>(items: &[T], less: &dyn Fn(&T, &T) -> bool, idx: &mut [usize], buf: &mut [usize], lo: usize, hi: usize) {
    if hi - lo <= 1 {
        return;
    }
    let mid = lo + (hi - lo) / 2;
    sort_range(items, less, idx, buf, lo, mid);
    sort_range(items, less, idx, buf, mid, hi);
    let (mut l, mut r, mut o) = (lo, mid, lo);
    while l < mid && r < hi {
        if less(&items[idx[r]], &items[idx[l]]) {
            buf[o] = idx[r];
            r += 1;
        } else {
            buf[o] = idx[l];
            l += 1;
        }
        o += 1;
    }
    buf[o..o + (mid - l)].copy_from_slice(&idx[l..mid]);
    let o = o + (mid - l);
    buf[o..o + (hi - r)].copy_from_slice(&idx[r..hi]);
    idx[lo..hi].copy_from_slice(&buf[lo..hi]);
}

// ---- the value set ----------------------------------------------------------------------------------------------------

/// A fast hasher for the value sets: a word at a time, rotate, xor, multiply (the standard library's SipHash took
/// most of a set operation's time). A hash only picks the bucket; every match is still decided by `eql_cs`, so the
/// hasher changes no answer. Two values that differ only in their last word never share a hash, since the last
/// step is a bijection: 0.0 and -0.0 stay two keys where a float is a key by its bits.
#[derive(Default)]
struct FastHasher(u64);

const K: u64 = 0x517c_c1b7_2722_0a95;

impl FastHasher {
    fn word(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(K);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            let mut w = [0u8; 8];
            w.copy_from_slice(c);
            self.word(u64::from_le_bytes(w));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut w = [0u8; 8];
            w[..rest.len()].copy_from_slice(rest);
            self.word(u64::from_le_bytes(w));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.word(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.word(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.word(n);
    }
    fn write_i32(&mut self, n: i32) {
        self.word(u64::from(n.cast_unsigned()));
    }
    fn write_i64(&mut self, n: i64) {
        self.word(n.cast_unsigned());
    }
    fn write_usize(&mut self, n: usize) {
        self.word(u64::try_from(n).unwrap_or(u64::MAX));
    }
    fn finish(&self) -> u64 {
        // the top bits feed the table's index, so fold the high half down
        self.0 ^ (self.0 >> 29)
    }
}

/// A map whose key is already a hash: it is used as it is.
#[derive(Default)]
struct KeyIsHash(u64);

impl Hasher for KeyIsHash {
    fn write(&mut self, _: &[u8]) {}
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type ByHash = HashMap<u64, u32, BuildHasherDefault<KeyIsHash>>;

/// The hash of a value. With `bits`, a float is hashed by its bits, as list.zig's value set hashes it, so 0.0 and
/// -0.0, equal as values, are two keys of the set (in both); without, -0.0 is hashed as 0.0, so equal values always
/// hash equal, for the operations list.zig runs as a scan with valueEqlCS. NaN equals nothing, itself included.
fn hash_into(h: &mut FastHasher, v: &Plain, cs: bool, bits: bool) {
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
    let mut h = FastHasher::default();
    hash_into(&mut h, v, cs, bits);
    h.finish()
}

/// Entries chained by hash: `head` holds the newest entry of a hash plus one, `next` the entry before it plus one.
struct Chains<E> {
    head: ByHash,
    next: Vec<u32>,
    entries: Vec<E>,
}

impl<E> Chains<E> {
    fn new() -> Chains<E> {
        Chains { head: ByHash::default(), next: Vec::new(), entries: Vec::new() }
    }

    fn find(&self, h: u64, is: impl Fn(&E) -> bool) -> Option<&E> {
        let mut at = self.head.get(&h).copied().unwrap_or(0);
        while let Some(i) = at.checked_sub(1).and_then(|i| usize::try_from(i).ok()) {
            let e = self.entries.get(i)?;
            if is(e) {
                return Some(e);
            }
            at = self.next.get(i).copied().unwrap_or(0);
        }
        None
    }

    fn push(&mut self, h: u64, e: E) {
        let slot = self.head.entry(h).or_insert(0);
        self.next.push(*slot);
        self.entries.push(e);
        // a set over more than 4,294,967,294 items is past what a list holds
        *slot = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
    }
}

/// list.zig's ValueSet: the values met so far, by value, case ignored or not.
pub struct ValueSet {
    cs: bool,
    bits: bool,
    chains: Chains<Plain>,
}

impl ValueSet {
    /// list.zig's ValueSet: a float is a key by its bits.
    pub fn new(cs: bool) -> ValueSet {
        ValueSet { cs, bits: true, chains: Chains::new() }
    }

    /// A set by valueEqlCS alone, for what list.zig answers with a scan.
    pub fn by_value(cs: bool) -> ValueSet {
        ValueSet { cs, bits: false, chains: Chains::new() }
    }

    pub fn contains(&self, v: &Plain) -> bool {
        let cs = self.cs;
        self.chains.find(hash_of(v, cs, self.bits), |x| eql_cs(x, v, cs)).is_some()
    }

    /// Adds `v`; true when it was not in the set (Zig's `!gop.found_existing`).
    pub fn insert(&mut self, v: &Plain) -> bool {
        let cs = self.cs;
        let h = hash_of(v, cs, self.bits);
        if self.chains.find(h, |x| eql_cs(x, v, cs)).is_some() {
            return false;
        }
        self.chains.push(h, dup(v));
        true
    }
}

/// A map from a value to a number (a group, a count), by value, case ignored or not: the ValueSet with an answer.
pub struct ValueIndex {
    cs: bool,
    bits: bool,
    chains: Chains<(Plain, usize)>,
}

impl ValueIndex {
    /// Keyed as list.zig's ValueSet keys: a float by its bits.
    pub fn new(cs: bool) -> ValueIndex {
        ValueIndex { cs, bits: true, chains: Chains::new() }
    }

    /// Keyed by valueEqlCS alone, for what list.zig answers with a scan.
    pub fn by_value(cs: bool) -> ValueIndex {
        ValueIndex { cs, bits: false, chains: Chains::new() }
    }

    pub fn get(&self, v: &Plain) -> Option<usize> {
        let cs = self.cs;
        self.chains.find(hash_of(v, cs, self.bits), |(x, _)| eql_cs(x, v, cs)).map(|(_, n)| *n)
    }

    /// The number `v` has, or `next` after giving it that number.
    pub fn get_or_insert(&mut self, v: &Plain, next: usize) -> (usize, bool) {
        let cs = self.cs;
        let h = hash_of(v, cs, self.bits);
        if let Some((_, n)) = self.chains.find(h, |(x, _)| eql_cs(x, v, cs)) {
            return (*n, true);
        }
        self.chains.push(h, (dup(v), next));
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

#[cfg(test)]
mod order_tests {
    use super::{ValueSet, merge_order, merge_sort};
    use stz_listcore::Plain;

    /// The recursive merge sort this file had until 2026-12-17, kept as the reference.
    fn old_sort<T>(mut items: Vec<T>, less: &dyn Fn(&T, &T) -> bool) -> Vec<T> {
        if items.len() <= 1 {
            return items;
        }
        let right = items.split_off(items.len() / 2);
        let mut l = old_sort(items, less).into_iter().peekable();
        let mut r = old_sort(right, less).into_iter().peekable();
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

    #[test]
    fn same_order_as_the_old_sort_nan_included() {
        let mut seed: u64 = 7;
        for n in [0usize, 1, 2, 3, 5, 8, 13, 100, 1001] {
            let v: Vec<(f64, usize)> = (0..n)
                .map(|i| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    let x = match seed >> 60 {
                        0 => f64::NAN,
                        1 => -0.0,
                        2 => 0.0,
                        k => f64::from(u32::try_from(k % 5).unwrap_or(0)),
                    };
                    (x, i)
                })
                .collect();
            let less = |a: &(f64, usize), b: &(f64, usize)| a.0 < b.0;
            let want: Vec<usize> = old_sort(v.clone(), &less).iter().map(|p| p.1).collect();
            let got: Vec<usize> = merge_sort(v.clone(), &less).iter().map(|p| p.1).collect();
            assert_eq!(want, got, "n = {n}");
            let pos: Vec<usize> = merge_order(&v, &less).iter().map(|i| v[*i].1).collect();
            assert_eq!(want, pos, "n = {n}");
        }
    }

    #[test]
    fn the_value_set_keeps_the_float_bits_apart() {
        let mut s = ValueSet::new(true);
        assert!(s.insert(&Plain::Float(0.0)));
        assert!(s.insert(&Plain::Float(-0.0)));
        assert!(!s.insert(&Plain::Float(0.0)));
        let mut b = ValueSet::by_value(true);
        assert!(b.insert(&Plain::Float(0.0)));
        assert!(!b.insert(&Plain::Float(-0.0)));
        let mut t = ValueSet::new(true);
        for i in 0..100_000 {
            assert!(t.insert(&Plain::Int(i)));
        }
        assert!((0..100_000).all(|i| t.contains(&Plain::Int(i))));
        assert!(!t.contains(&Plain::Int(100_000)));
        assert!(!t.contains(&Plain::Str(b"1".to_vec())));
    }
}
