//! The list's life, its items one at a time, search, sort, copies and the type checks: list.zig from
//! `stz_list_new` to `stz_list_frequencies_cs`, with the bridge's reading of each (ring_bridge_list.zig at stzlib
//! 9f08c4dec): an index counts from 1 and 0 is read as 1, a position answered counts from 1 and 0 is "none".
//!
//! A function takes `Option<&List>` and `Option<&Node>`: None is the null handle 0, for which each answers what
//! list.zig answers for a null pointer. A value handle (`Node`) is the one stz_value makes or `get` answers.

use crate::list::{
    List, Mode, Node, Plain, ValueIndex, ValueSet, boxed, compare_cs, dup, eql_cs, from_one, merge_order, merge_sort, set_content,
    to_i32, to_i64,
};
use stz_valuecore as core;

// ---- life ------------------------------------------------------------------------------------------------------------

pub fn new() -> List {
    List::new()
}

pub fn free(_list: Option<List>) {}

pub fn len(l: Option<&List>) -> usize {
    let l = boxed(l);
    l.map_or(0, List::len)
}

// ---- adding ----------------------------------------------------------------------------------------------------------

pub fn append_int(l: Option<&List>, n: i64) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    l.lock().push(core::new_int(n));
    0
}

pub fn append_float(l: Option<&List>, f: f64) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    l.lock().push(core::new_float(f));
    0
}

pub fn append_string(l: Option<&List>, s: &[u8]) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    l.lock().push(core::new_string(s));
    0
}

/// Appends a copy of the value (list.zig's appendClone).
pub fn append_value(l: Option<&List>, v: Option<&Node>) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return -1 };
    let copy = v.deep_clone();
    l.lock().push(copy);
    0
}

pub fn insert(l: Option<&List>, index: usize, v: Option<&Node>) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return -1 };
    let index = from_one(index);
    let copy = v.deep_clone();
    let mut items = l.lock();
    if index > items.len() {
        return -1;
    }
    items.insert(index, copy);
    0
}

// ---- removing and replacing ------------------------------------------------------------------------------------------

pub fn remove(l: Option<&List>, index: usize) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    let index = from_one(index);
    let mut items = l.lock();
    if index >= items.len() {
        return -1;
    }
    items.remove(index);
    0
}

/// Removes every item equal to `needle`; the count removed.
fn remove_equal(l: &List, needle: &Plain, cs: bool) -> i32 {
    let snaps = l.snaps();
    let keep: Vec<bool> = snaps.iter().map(|s| !eql_cs(s, needle, cs)).collect();
    let mut removed: usize = 0;
    let mut items = l.lock();
    let mut k = 0;
    items.retain(|_| {
        let keep_it = keep.get(k).copied().unwrap_or(true);
        k += 1;
        if !keep_it {
            removed += 1;
        }
        keep_it
    });
    to_i32(removed)
}

pub fn remove_all_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return -1 };
    let needle = v.snap();
    remove_equal(l, &needle, cs != 0)
}

pub fn remove_all_string_cs(l: Option<&List>, s: &[u8], cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    remove_equal(l, &Plain::Str(s.to_vec()), cs != 0)
}

/// Replaces, in place, every item equal to `needle` by a copy of `with`; the count replaced. An item keeps its node.
fn replace_equal(l: &List, needle: &Plain, with: &Plain, cs: bool) -> i32 {
    let mut replaced: usize = 0;
    for item in l.nodes() {
        if eql_cs(&item.snap(), needle, cs) {
            set_content(&item, with);
            replaced += 1;
        }
    }
    to_i32(replaced)
}

pub fn replace_all_cs(l: Option<&List>, old: Option<&Node>, new: Option<&Node>, cs: i32) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(old), Some(new)) = (l, old, new) else { return -1 };
    let (needle, with) = (old.snap(), new.snap());
    replace_equal(l, &needle, &with, cs != 0)
}

pub fn replace_all_string_cs(l: Option<&List>, old: &[u8], new: &[u8], cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    replace_equal(l, &Plain::Str(old.to_vec()), &Plain::Str(new.to_vec()), cs != 0)
}

/// Sets the item at `index` to the text, in place (the item keeps its node).
pub fn set_string(l: Option<&List>, index: usize, s: &[u8]) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    match l.get(from_one(index)) {
        Some(item) => {
            set_content(&item, &Plain::Str(s.to_vec()));
            0
        }
        None => -1,
    }
}

/// For each item, the first pair whose old value equals it replaces it, in place; the count replaced, or -1 when
/// the two lists differ in length.
pub fn replace_many_cs(l: Option<&List>, olds: Option<&List>, news: Option<&List>, cs: i32) -> i32 {
    let l = boxed(l);
    let olds = boxed(olds);
    let news = boxed(news);
    let (Some(l), Some(olds), Some(news)) = (l, olds, news) else { return -1 };
    let (olds, news) = (olds.snaps(), news.snaps());
    if olds.len() != news.len() {
        return -1;
    }
    if olds.is_empty() {
        return 0;
    }
    let cs = cs != 0;
    let mut replaced: usize = 0;
    for item in l.nodes() {
        let s = item.snap();
        if let Some(k) = olds.iter().position(|o| eql_cs(&s, o, cs)) {
            set_content(&item, &news[k]);
            replaced += 1;
        }
    }
    to_i32(replaced)
}

/// Sets the item at `index` to a copy of the value: a new node, as list.zig puts a new pointer in the slot.
pub fn set(l: Option<&List>, index: usize, v: Option<&Node>) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return -1 };
    let index = from_one(index);
    let copy = v.deep_clone();
    let mut items = l.lock();
    match items.get_mut(index) {
        Some(slot) => {
            *slot = copy;
            0
        }
        None => -1,
    }
}

pub fn clear(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    l.lock().clear();
    0
}

// ---- empty texts -----------------------------------------------------------------------------------------------------

pub fn count_empty_strings(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    to_i32(l.snaps().iter().filter(|s| matches!(s, Plain::Str(t) if t.is_empty())).count())
}

/// The positions of the empty texts, from 1, as a list of ints (the bridge adds 1 to list.zig's 0-based positions).
pub fn find_empty_strings(l: Option<&List>) -> Option<List> {
    let l = boxed(l);
    let l = l?;
    let found: Vec<Plain> = l
        .snaps()
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, Plain::Str(t) if t.is_empty()))
        .map(|(i, _)| Plain::Int(to_i64(i) + 1))
        .collect();
    Some(List::from_plains(&found))
}

// ---- reading one item ------------------------------------------------------------------------------------------------

/// The item itself, shared, or the null handle.
pub fn get(l: Option<&List>, index: usize) -> Option<Node> {
    let l = boxed(l);
    l?.get(from_one(index))
}

/// An int as it is; a float's integer part, refused when no i64 holds it (Zig's @intFromFloat stops the host); a
/// bool as 1 or 0; anything else 0.
pub fn get_int(l: Option<&List>, index: usize) -> Result<i64, String> {
    let l = boxed(l);
    let item = l.and_then(|l| l.get(from_one(index)));
    core::get_int(item.as_ref())
}

pub fn get_float(l: Option<&List>, index: usize) -> f64 {
    let l = boxed(l);
    let item = l.and_then(|l| l.get(from_one(index)));
    core::get_float(item.as_ref())
}

/// A text item whole (the Zig bridge copies at most 8,192 bytes); anything else answers an empty text.
pub fn get_string(l: Option<&List>, index: usize) -> Vec<u8> {
    let l = boxed(l);
    match l.and_then(|l| l.get_snap(from_one(index))) {
        Some(Plain::Str(s)) => s,
        _ => Vec::new(),
    }
}

pub fn item_type(l: Option<&List>, index: usize) -> i32 {
    let l = boxed(l);
    match l.and_then(|l| l.get_snap(from_one(index))) {
        Some(s) => s.tag(),
        None => -1,
    }
}

// ---- search ----------------------------------------------------------------------------------------------------------

/// The 0-based index of the first item equal to `needle`, or -1 (list.zig's find_first_cs).
pub fn first_index(l: &List, needle: &Plain, cs: bool) -> i64 {
    match l.snaps().iter().position(|s| eql_cs(s, needle, cs)) {
        Some(i) => to_i64(i),
        None => -1,
    }
}

/// The bridge's answer for a 0-based index: the position from 1, or 0 for none.
pub fn one_based(i: i64) -> i64 {
    if i >= 0 { i + 1 } else { 0 }
}

pub fn find_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i64 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return 0 };
    one_based(first_index(l, &v.snap(), cs != 0))
}

/// The first text item equal to `s`: with case, byte for byte; with case ignored, by the fold.
pub fn find_string_cs(l: Option<&List>, s: &[u8], cs: i32) -> i64 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let cs = cs != 0;
    for (i, item) in l.snaps().iter().enumerate() {
        let Plain::Str(t) = item else { continue };
        let hit = if cs { t.as_slice() == s } else { crate::casefold::compare(t, s) == 0 };
        if hit {
            return to_i64(i) + 1;
        }
    }
    0
}

pub fn contains_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i32 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return 0 };
    i32::from(first_index(l, &v.snap(), cs != 0) >= 0)
}

/// The 0-based indexes of every item equal to `needle`.
pub fn all_indexes(l: &List, needle: &Plain, cs: bool) -> Vec<i64> {
    l.snaps().iter().enumerate().filter(|(_, s)| eql_cs(s, needle, cs)).map(|(i, _)| to_i64(i)).collect()
}

/// The positions (from 1) of the items equal to the text, as a new list of ints; the null handle for the null handle.
pub fn find_all_string_cs(l: Option<&List>, s: &[u8], cs: i32) -> Option<List> {
    let l = boxed(l);
    let l = l?;
    let found: Vec<Plain> =
        all_indexes(l, &Plain::Str(s.to_vec()), cs != 0).into_iter().map(|i| Plain::Int(i + 1)).collect();
    Some(List::from_plains(&found))
}

pub fn count_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> usize {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return 0 };
    let needle = v.snap();
    l.snaps().iter().filter(|s| eql_cs(s, &needle, cs != 0)).count()
}

/// The count of text items equal to `s` (the bridge makes the text a value and counts it).
pub fn count_string_cs(l: Option<&List>, s: &[u8], cs: i32) -> usize {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let needle = Plain::Str(s.to_vec());
    l.snaps().iter().filter(|x| eql_cs(x, &needle, cs != 0)).count()
}

pub fn contains_string_cs(l: Option<&List>, s: &[u8], cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    i32::from(first_index(l, &Plain::Str(s.to_vec()), cs != 0) >= 0)
}

/// The nth (from 1; 0 read as 1) item equal to the value: its position from 1, or 0.
pub fn find_nth_cs(l: Option<&List>, v: Option<&Node>, nth: usize, cs: i32) -> i64 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return 0 };
    let all = all_indexes(l, &v.snap(), cs != 0);
    match all.get(from_one(nth)) {
        Some(i) => i + 1,
        None => 0,
    }
}

pub fn find_last_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i64 {
    let l = boxed(l);
    let (Some(l), Some(v)) = (l, v) else { return 0 };
    match all_indexes(l, &v.snap(), cs != 0).last() {
        Some(i) => i + 1,
        None => 0,
    }
}

// ---- order -----------------------------------------------------------------------------------------------------------

/// Sorts the items, stably, the items keeping their nodes: ascending by `compare_cs`, or descending. A dense int or
/// float list stays dense (Zig sorts its array); a dense text list is boxed first, as list.zig sorts texts boxed.
fn sort_items(l: &List, cs: bool, descending: bool) {
    if l.mode() == Mode::Strs {
        l.set_mode(Mode::Boxed);
    }
    let nodes = l.nodes();
    if nodes.len() <= 1 {
        return;
    }
    let keys: Vec<Plain> = nodes.iter().map(Node::snap).collect();
    let order = if let Some(ints) = keys.iter().map(|k| if let Plain::Int(n) = k { Some(*n) } else { None }).collect::<Option<Vec<i64>>>() {
        // integers only: their order is total, so the standard library's stable sort gives the one stable order the
        // merge sort gives, equal items in their first order, at a fraction of its time
        let mut order: Vec<usize> = (0..ints.len()).collect();
        if descending {
            order.sort_by(|a, b| ints[*b].cmp(&ints[*a]));
        } else {
            order.sort_by_key(|i| ints[*i]);
        }
        order
    } else if descending {
        merge_order(&keys, &|a: &Plain, b: &Plain| compare_cs(a, b, cs) > 0)
    } else {
        merge_order(&keys, &|a: &Plain, b: &Plain| compare_cs(a, b, cs) < 0)
    };
    *l.lock() = order.iter().filter_map(|i| nodes.get(*i).cloned()).collect();
}

pub fn sort_cs(l: Option<&List>, cs: i32) -> i32 {
    let Some(l) = l else { return -1 };
    sort_items(l, cs != 0, false);
    0
}

pub fn sort(l: Option<&List>) -> i32 {
    sort_cs(l, 1)
}

pub fn sort_descending_cs(l: Option<&List>, cs: i32) -> i32 {
    let Some(l) = l else { return -1 };
    sort_items(l, cs != 0, true);
    0
}

pub fn sort_descending(l: Option<&List>) -> i32 {
    sort_descending_cs(l, 1)
}

pub fn reverse(l: Option<&List>) -> i32 {
    let Some(l) = l else { return -1 };
    l.lock().reverse();
    0
}

// ---- duplicates, copies ----------------------------------------------------------------------------------------------

/// The items in order, each kept at its first occurrence, as copies. As list.zig: a dense int list answers a dense
/// int list, a dense text list with case a dense text list; any other list is boxed first and answers a boxed list.
pub fn unique_cs(l: Option<&List>, cs: i32) -> Option<List> {
    let l = l?;
    let mode = match l.mode() {
        Mode::Ints => Mode::Ints,
        Mode::Strs if cs != 0 => Mode::Strs,
        _ => {
            l.set_mode(Mode::Boxed);
            Mode::Boxed
        }
    };
    let mut seen = ValueSet::new(cs != 0);
    let kept: Vec<Plain> = l.snaps().into_iter().filter(|s| seen.insert(s)).collect();
    Some(List::with_mode(&kept, mode))
}

/// Removes every item equal to one before it; the survivors keep their nodes.
pub fn remove_duplicates_cs(l: Option<&List>, cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return -1 };
    let snaps = l.snaps();
    if snaps.len() <= 1 {
        return 0;
    }
    let cs = cs != 0;
    let mut kept: Vec<usize> = Vec::new();
    for i in 0..snaps.len() {
        if !kept.iter().any(|&k| eql_cs(&snaps[k], &snaps[i], cs)) {
            kept.push(i);
        }
    }
    let nodes = l.nodes();
    *l.lock() = kept.iter().map(|&k| nodes[k].clone()).collect();
    0
}

pub fn clone(l: Option<&List>) -> Option<List> {
    let l = boxed(l);
    Some(List::from_plains(&l?.snaps()))
}

/// Items `start` (from 1; 0 read as 1) to `end` (from 1, inclusive), as copies; an empty list when there are none.
pub fn slice(l: Option<&List>, start: usize, end: usize) -> Option<List> {
    let l = boxed(l);
    let l = l?;
    let snaps = l.snaps();
    let start = from_one(start);
    let actual_end = end.min(snaps.len());
    if start >= actual_end {
        return Some(List::new());
    }
    Some(List::from_plains(&snaps[start..actual_end]))
}

// ---- texts with zero bytes between them ------------------------------------------------------------------------------

/// A list of texts from the pieces between zero bytes; a last piece with no zero after it is kept, an empty one after
/// a final zero is not.
pub fn from_null_delimited(s: &[u8]) -> List {
    let mut pieces: Vec<Plain> = Vec::new();
    let mut start = 0;
    for (i, &b) in s.iter().enumerate() {
        if b == 0 {
            pieces.push(Plain::Str(s[start..i].to_vec()));
            start = i + 1;
        }
    }
    if start < s.len() {
        pieces.push(Plain::Str(s[start..].to_vec()));
    }
    List::from_plains(&pieces)
}

/// The text items joined by zero bytes, whole (the Zig bridge stops at 65,536 bytes). A zero follows a text when any
/// item, of any type, comes after it, as list.zig writes it.
pub fn to_null_delimited(l: Option<&List>) -> Vec<u8> {
    let l = boxed(l);
    let Some(l) = l else { return Vec::new() };
    let snaps = l.snaps();
    let mut out = Vec::new();
    for (idx, item) in snaps.iter().enumerate() {
        let Plain::Str(s) = item else { continue };
        out.extend_from_slice(s);
        if idx + 1 < snaps.len() {
            out.push(0);
        }
    }
    out
}

// ---- flatten, types --------------------------------------------------------------------------------------------------

fn flatten_into(dest: &mut Vec<Plain>, v: &Plain) {
    match v {
        Plain::List(items) => {
            for item in items {
                flatten_into(dest, item);
            }
        }
        other => dest.push(dup(other)),
    }
}

/// Every non-list value, at any depth, in order.
pub fn flatten(l: Option<&List>) -> Option<List> {
    let l = boxed(l);
    let l = l?;
    let mut out = Vec::new();
    for s in l.snaps() {
        flatten_into(&mut out, &s);
    }
    Some(List::from_plains(&out))
}

pub fn is_all_strings(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    i32::from(l.snaps().iter().all(|s| matches!(s, Plain::Str(_))))
}

fn is_number(s: &Plain) -> bool {
    matches!(s, Plain::Int(_) | Plain::Float(_))
}

pub fn is_all_numbers(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    i32::from(l.snaps().iter().all(is_number))
}

pub fn is_all_lists(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    i32::from(!s.is_empty() && s.iter().all(|x| matches!(x, Plain::List(_))))
}

pub fn is_all_pairs(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    i32::from(!s.is_empty() && s.iter().all(|x| matches!(x, Plain::List(v) if v.len() == 2)))
}

pub fn is_all_sections(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    i32::from(
        !s.is_empty() && s.iter().all(|x| matches!(x, Plain::List(v) if v.len() == 2 && is_number(&v[0]) && is_number(&v[1]))),
    )
}

pub fn is_hybrid(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    if s.len() <= 1 {
        return 0;
    }
    let first = s[0].tag();
    i32::from(s[1..].iter().any(|x| x.tag() != first))
}

pub fn all_items_equal_cs(l: Option<&List>, cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 1 };
    let s = l.snaps();
    if s.len() <= 1 {
        return 1;
    }
    i32::from(s[1..].iter().all(|x| eql_cs(&s[0], x, cs != 0)))
}

pub fn is_palindrome_cs(l: Option<&List>, cs: i32) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 1 };
    let s = l.snaps();
    let n = s.len();
    if n <= 1 {
        return 1;
    }
    i32::from((0..n / 2).all(|i| eql_cs(&s[i], &s[n - 1 - i], cs != 0)))
}

/// A number as a double, as list.zig reads an int or a float (@floatFromInt).
fn number_of(s: &Plain) -> f64 {
    match s {
        Plain::Int(n) => core::int_to_float(*n),
        Plain::Float(f) => *f,
        _ => 0.0,
    }
}

/// Numbers that, sorted, step by exactly 1.
pub fn is_continuous(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    if s.len() <= 1 {
        return 1;
    }
    if !s.iter().all(is_number) {
        return 0;
    }
    let sorted = merge_sort(s, &|a: &Plain, b: &Plain| a.compare(b) < 0);
    i32::from(sorted.windows(2).all(|w| number_of(&w[1]) - number_of(&w[0]) == 1.0))
}

pub fn is_all_lists_same_size(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    let s = l.snaps();
    let Some(Plain::List(first)) = s.first() else { return 0 };
    let size = first.len();
    i32::from(s[1..].iter().all(|x| matches!(x, Plain::List(v) if v.len() == size)))
}

pub fn is_strictly_increasing(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    i32::from(l.snaps().windows(2).all(|w| w[0].compare(&w[1]) < 0))
}

pub fn is_strictly_decreasing(l: Option<&List>) -> i32 {
    let l = boxed(l);
    let Some(l) = l else { return 0 };
    i32::from(l.snaps().windows(2).all(|w| w[0].compare(&w[1]) > 0))
}

pub fn equals_cs(a: Option<&List>, b: Option<&List>, cs: i32) -> i32 {
    let a = boxed(a);
    let b = boxed(b);
    match (a, b) {
        (None, None) => 1,
        (None, Some(_)) | (Some(_), None) => 0,
        (Some(a), Some(b)) => {
            let (x, y) = (a.snaps(), b.snaps());
            i32::from(x.len() == y.len() && x.iter().zip(&y).all(|(p, q)| eql_cs(p, q, cs != 0)))
        }
    }
}

// ---- classify, frequencies -------------------------------------------------------------------------------------------

/// list.zig's valueToString, whole (list.zig writes it into 256 bytes): null, true, false, the number, the text as it
/// is, a list as "[ a, b ]" (texts unquoted) or "[ ]".
pub fn value_text(v: &Plain, out: &mut Vec<u8>) {
    match v {
        Plain::Null => out.extend_from_slice(b"null"),
        Plain::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Plain::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Plain::Float(f) => out.extend_from_slice(core::float_text(*f).as_bytes()),
        Plain::Str(s) => out.extend_from_slice(s),
        Plain::List(items) => {
            if items.is_empty() {
                out.extend_from_slice(b"[ ]");
                return;
            }
            out.extend_from_slice(b"[ ");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b", ");
                }
                value_text(item, out);
            }
            out.extend_from_slice(b" ]");
        }
    }
}

fn text_of(v: &Plain) -> Vec<u8> {
    let mut out = Vec::new();
    value_text(v, &mut out);
    out
}

/// [[key, [positions from 1]], ...]: the items grouped by value (case ignored or not), in the order of their first
/// occurrence, each group's key the text of its first item.
pub fn classify_cs(l: Option<&List>, cs: i32) -> Option<List> {
    let l = l?;
    let cs = cs != 0;
    let snaps = l.snaps();
    let mut index = ValueIndex::new(cs);
    let mut reps: Vec<usize> = Vec::new();
    let mut groups: Vec<Vec<Plain>> = Vec::new();
    for (i, s) in snaps.iter().enumerate() {
        let pos = Plain::Int(to_i64(i) + 1);
        let (g, found) = index.get_or_insert(s, groups.len());
        if found {
            groups[g].push(pos);
        } else {
            reps.push(i);
            groups.push(vec![pos]);
        }
    }
    let out: Vec<Plain> = reps
        .iter()
        .zip(groups)
        .map(|(&r, g)| Plain::List(vec![Plain::Str(text_of(&snaps[r])), Plain::List(g)]))
        .collect();
    Some(List::from_plains(&out))
}

/// [key, count, key, count, ...]: the items grouped by their TEXT (an int and the text of its digits are one group),
/// folded when case is ignored, in the order of their first occurrence; each key the text of its first item.
pub fn frequencies_cs(l: Option<&List>, cs: i32) -> Option<List> {
    let l = boxed(l);
    let l = l?;
    let cs = cs != 0;
    let snaps = l.snaps();
    let mut keys: std::collections::HashMap<Vec<u8>, usize> = std::collections::HashMap::new();
    let mut firsts: Vec<usize> = Vec::new();
    let mut counts: Vec<i64> = Vec::new();
    for (i, s) in snaps.iter().enumerate() {
        let t = text_of(s);
        let key = if cs { t } else { crate::casefold::fold(&t) };
        match keys.get(&key) {
            Some(&g) => counts[g] += 1,
            None => {
                keys.insert(key, counts.len());
                firsts.push(i);
                counts.push(1);
            }
        }
    }
    let mut out = Vec::new();
    for (f, c) in firsts.iter().zip(counts) {
        out.push(Plain::Str(text_of(&snaps[*f])));
        out.push(Plain::Int(c));
    }
    Some(List::from_plains(&out))
}
