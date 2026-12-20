//! Duplicates and the operations on two lists as sets: list.zig from `stz_list_find_duplicates_cs` to
//! `stz_list_is_subset_cs`, at stzlib 9f08c4dec.
//!
//! list.zig runs union, intersection, difference and the common items over dense int (or, with case, dense text)
//! arrays when both lists are stored dense, and over its value hash set otherwise, boxing both lists first; the answer
//! is stored as the path that made it. The two paths answer the same items in the same order -- the left list's,
//! then for a union the right's -- except the union, whose dense path keeps each item of the left list once where the
//! boxed path keeps it whole. Both are ported, by the lists' storage (stz_listcore's `Mode`).

use crate::list::{List, Mode, Plain, ValueSet, boxed, dup, eql_cs, to_i64};

/// The 0-based positions of the items equal to an item before them.
pub fn find_duplicates_cs(l: Option<&List>, cs: i32) -> Option<Vec<i64>> {
    let l = boxed(l);
    let l = l?;
    let cs = cs != 0;
    let s = l.snaps();
    let mut out = Vec::new();
    if s.len() <= 1 {
        return Some(out);
    }
    let mut seen = ValueSet::by_value(cs);
    for (i, x) in s.iter().enumerate() {
        if !seen.insert(x) {
            out.push(to_i64(i));
        }
    }
    Some(out)
}

/// The 0-based positions of the items equal to no other item.
pub fn find_non_duplicated_cs(l: Option<&List>, cs: i32) -> Option<Vec<i64>> {
    let l = boxed(l);
    let l = l?;
    let cs = cs != 0;
    let s = l.snaps();
    let mut counts = crate::list::ValueIndex::by_value(cs);
    let mut n: Vec<usize> = Vec::new();
    let mut group: Vec<usize> = Vec::with_capacity(s.len());
    for x in &s {
        let (g, found) = counts.get_or_insert(x, n.len());
        if found {
            n[g] += 1;
        } else {
            n.push(1);
        }
        group.push(g);
    }
    Some(group.iter().enumerate().filter(|(_, g)| n[**g] == 1).map(|(i, _)| to_i64(i)).collect())
}

pub fn all_unique_cs(l: Option<&List>, cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 1 };
    let s = l.snaps();
    if s.len() <= 1 {
        return 1;
    }
    let mut seen = ValueSet::new(cs != 0);
    i32::from(s.iter().all(|x| seen.insert(x)))
}

/// The storage of a set operation's answer, as list.zig chooses its path: two dense int lists answer a dense int list,
/// two dense text lists with case a dense text list; otherwise both lists are boxed and the answer is boxed.
fn result_mode(a: &List, b: &List, cs: bool) -> Mode {
    match (a.mode(), b.mode()) {
        (Mode::Ints, Mode::Ints) => Mode::Ints,
        (Mode::Strs, Mode::Strs) if cs => Mode::Strs,
        _ => {
            a.set_mode(Mode::Boxed);
            b.set_mode(Mode::Boxed);
            Mode::Boxed
        }
    }
}

/// The items as integers, when every one is an integer.
fn all_ints(items: &[Plain]) -> Option<Vec<i64>> {
    items.iter().map(|v| if let Plain::Int(n) = v { Some(*n) } else { None }).collect()
}

/// An integer's hash: one multiply, the high half folded down.
#[derive(Default)]
struct IntMix(u64);

impl std::hash::Hasher for IntMix {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(*b)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_i64(&mut self, n: i64) {
        let m = n.cast_unsigned().wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = m ^ (m >> 32);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type IntSet = std::collections::HashSet<i64, std::hash::BuildHasherDefault<IntMix>>;

fn int_set(capacity: usize) -> IntSet {
    IntSet::with_capacity_and_hasher(capacity, std::hash::BuildHasherDefault::default())
}

/// list.zig's dense int path for two lists of integers: integers are equal only when they are the same number, so a
/// set of numbers answers what the value set answers, without copying a value.
fn int_lists(mode: Mode, x: &[Plain], y: &[Plain]) -> Option<(Vec<i64>, Vec<i64>)> {
    if mode != Mode::Ints {
        return None;
    }
    Some((all_ints(x)?, all_ints(y)?))
}

fn plains(v: impl Iterator<Item = i64>) -> Vec<Plain> {
    v.map(Plain::Int).collect()
}

fn set_of(items: &[Plain], cs: bool) -> ValueSet {
    let mut set = ValueSet::new(cs);
    for x in items {
        set.insert(x);
    }
    set
}

/// The distinct items of `a` that are in `b`, in `a`'s order; an empty list when either is the null handle.
pub fn intersection_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> Option<List> {
    let (Some(a), Some(b)) = (a, b) else { return Some(List::new()) };
    let cs = cs != 0;
    let mode = result_mode(a, b, cs);
    let (x, y) = (a.snaps(), b.snaps());
    if let Some((xi, yi)) = int_lists(mode, &x, &y) {
        let mut bset = int_set(yi.len());
        bset.extend(yi.iter().copied());
        let mut seen = int_set(xi.len().min(yi.len()));
        let out = plains(xi.into_iter().filter(|n| bset.contains(n) && seen.insert(*n)));
        return Some(List::with_mode(&out, mode));
    }
    let bset = set_of(&y, cs);
    let mut seen = ValueSet::new(cs);
    let out: Vec<Plain> = x.into_iter().filter(|v| bset.contains(v) && seen.insert(v)).collect();
    Some(List::with_mode(&out, mode))
}

/// The items of `a` that are in `b`, in `a`'s order, duplicates kept.
pub fn common_items_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> Option<List> {
    let (Some(a), Some(b)) = (a, b) else { return Some(List::new()) };
    let cs = cs != 0;
    let mode = result_mode(a, b, cs);
    let (x, y) = (a.snaps(), b.snaps());
    let bset = set_of(&y, cs);
    let out: Vec<Plain> = x.into_iter().filter(|v| bset.contains(v)).collect();
    Some(List::with_mode(&out, mode))
}

/// `a` (as it is when boxed, each item once when both lists are dense), then the distinct items of `b` not in it. With
/// a null handle, a copy of the other list.
pub fn union_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> Option<List> {
    let cs = cs != 0;
    match (a, b) {
        (None, None) => Some(List::new()),
        (None, Some(b)) => Some(List::from_plains(&b.snaps())),
        (Some(a), None) => Some(List::from_plains(&a.snaps())),
        (Some(a), Some(b)) => {
            let mode = result_mode(a, b, cs);
            let (x, y) = (a.snaps(), b.snaps());
            if let Some((xi, yi)) = int_lists(mode, &x, &y) {
                let mut seen = int_set(xi.len() + yi.len());
                let firsts: Vec<i64> = xi.into_iter().filter(|n| seen.insert(*n)).collect();
                let out = plains(firsts.into_iter().chain(yi.into_iter().filter(|n| seen.insert(*n))));
                return Some(List::with_mode(&out, mode));
            }
            // list.zig's dense paths (two int lists, or two text lists with case) keep each item of `a` once; its boxed
            // path keeps `a` whole, duplicates included
            let (mut seen, mut out) = if mode == Mode::Boxed {
                (set_of(&x, cs), x.iter().map(dup).collect::<Vec<Plain>>())
            } else {
                let mut seen = ValueSet::new(cs);
                let firsts: Vec<Plain> = x.iter().filter(|v| seen.insert(v)).map(dup).collect();
                (seen, firsts)
            };
            out.extend(y.into_iter().filter(|v| seen.insert(v)));
            Some(List::with_mode(&out, mode))
        }
    }
}

/// The items of `a` that are not in `b`, in order, duplicates kept.
pub fn difference_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> Option<List> {
    let cs = cs != 0;
    match (a, b) {
        (None, _) => Some(List::new()),
        (Some(a), None) => Some(List::from_plains(&a.snaps())),
        (Some(a), Some(b)) => {
            let mode = result_mode(a, b, cs);
            let (x, y) = (a.snaps(), b.snaps());
            let bset = set_of(&y, cs);
            let out: Vec<Plain> = x.into_iter().filter(|v| !bset.contains(v)).collect();
            Some(List::with_mode(&out, mode))
        }
    }
}

/// `needle` inside `hay` (an empty needle always is): with case, byte for byte; with case ignored, in the folded texts.
fn str_contains_cs(hay: &[u8], needle: &[u8], cs: bool) -> bool {
    if needle.is_empty() {
        return true;
    }
    let (h, n) = if cs { (hay.to_vec(), needle.to_vec()) } else { (crate::casefold::fold(hay), crate::casefold::fold(needle)) };
    if n.len() > h.len() {
        return false;
    }
    if n.is_empty() {
        return true;
    }
    h.windows(n.len()).any(|w| w == n.as_slice())
}

fn items_are_modified(x: &Plain, y: &Plain, cs: bool) -> bool {
    match (x, y) {
        (Plain::Str(sx), Plain::Str(sy)) => str_contains_cs(sx, sy, cs) || str_contains_cs(sy, sx, cs),
        (Plain::List(a), Plain::List(b)) => a.iter().any(|p| b.iter().any(|q| eql_cs(p, q, cs))),
        _ => false,
    }
}

/// [[old, new], ...]: each distinct item of `a` paired with each distinct item of `b` absent from `a` that it is
/// "modified" into (two texts one inside the other, two lists sharing an item), in `a`'s order then `b`'s.
pub fn modified_items_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> Option<List> {
    let a = boxed(a);
    let b = boxed(b);
    let (Some(a), Some(b)) = (a, b) else { return Some(List::new()) };
    let cs = cs != 0;
    let (x, y) = (a.snaps(), b.snaps());
    let mut this_u: Vec<&Plain> = Vec::new();
    for item in &x {
        if !this_u.iter().any(|u| eql_cs(item, u, cs)) {
            this_u.push(item);
        }
    }
    let mut other_u: Vec<&Plain> = Vec::new();
    for item in &y {
        if x.iter().any(|ai| eql_cs(item, ai, cs)) {
            continue;
        }
        if !other_u.iter().any(|u| eql_cs(item, u, cs)) {
            other_u.push(item);
        }
    }
    let mut out = Vec::new();
    for t in &this_u {
        for o in &other_u {
            if items_are_modified(t, o, cs) {
                out.push(Plain::List(vec![dup(t), dup(o)]));
            }
        }
    }
    Some(List::from_plains(&out))
}

/// Every item of `a` is in `b` (the null handle is the empty set).
pub fn is_subset_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> i32 {
    let a = boxed(a);
    let b = boxed(b);
    let Some(a) = a else { return 1 };
    let Some(b) = b else { return i32::from(a.len() == 0) };
    let cs = cs != 0;
    let y = b.snaps();
    i32::from(a.snaps().iter().all(|v| y.iter().any(|w| eql_cs(v, w, cs))))
}

#[cfg(test)]
mod timing {
    // The steps of a union of two lists of a million integers, timed. Run by hand:
    //   cargo test --release -p stz_list union_steps -- --ignored --nocapture
    use std::time::Instant;
    use crate::list::{List, Mode, Plain, ValueSet};
    use crate::sets::{intersection_cs, union_cs};

    #[test]
    #[ignore = "a timing, run by hand"]
    fn union_steps() {
        let n: i64 = 1_000_000;
        let t = Instant::now();
        let pa: Vec<Plain> = (1..=n).map(Plain::Int).collect();
        let pb: Vec<Plain> = (n / 2 + 1..=n / 2 * 3).map(Plain::Int).collect();
        println!("plains: {} ms", t.elapsed().as_millis());
        let t = Instant::now();
        let a = List::with_mode(&pa, Mode::Ints);
        let b = List::with_mode(&pb, Mode::Ints);
        println!("two lists of nodes: {} ms", t.elapsed().as_millis());
        let t = Instant::now();
        let (x, y) = (a.snaps(), b.snaps());
        println!("snaps of both: {} ms", t.elapsed().as_millis());
        let t = Instant::now();
        let mut set = ValueSet::new(true);
        for v in &x {
            set.insert(v);
        }
        println!("set of a: {} ms", t.elapsed().as_millis());
        let t = Instant::now();
        let k = y.iter().filter(|v| set.contains(v)).count();
        println!("b looked up: {} ms ({k})", t.elapsed().as_millis());
        let t = Instant::now();
        let u = union_cs(Some(&a), Some(&b), 1);
        println!("union_cs: {} ms ({})", t.elapsed().as_millis(), u.map_or(0, |l| l.len()));
        let t = Instant::now();
        let i = intersection_cs(Some(&a), Some(&b), 1);
        println!("intersection_cs: {} ms ({})", t.elapsed().as_millis(), i.map_or(0, |l| l.len()));
    }
}
