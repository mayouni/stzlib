//! The list taken apart and put together: sub-lists, zip, partitions, rotation, windows, deep paths, sections, trims,
//! splits, the sorted insert and join -- list.zig from `stz_list_get_sublist` to `stz_list_join`, at stzlib 9f08c4dec,
//! with the bridge's reading of each index (from 1; 0 read as 1).
//!
//! Every function here is resolved by Zig's bridge with getL or getLC, so each marks its lists boxed. A new list made
//! from items holds copies of them, as list.zig's append_value clones.

use crate::list::{List, Node, Plain, boxed, compare_cs, dup, eql_cs, from_one, merge_sort, to_i32, to_i64};
use crate::rng;
use stz_valuecore as core;

/// A sub-list of copies of `items[from..to]`.
fn group(items: &[Plain], from: usize, to: usize) -> Plain {
    Plain::List(items[from..to].iter().map(dup).collect())
}

/// The list item at `index` (from 1), as a new list of copies of its items; the null handle when it is no list.
pub fn get_sublist(l: Option<&List>, index: usize) -> Option<List> {
    let l = boxed(l)?;
    match l.get_snap(from_one(index))? {
        Plain::List(items) => Some(List::from_plains(&items)),
        _ => None,
    }
}

/// [[a1, b1], [a2, b2], ...] up to the shorter.
pub fn zip(a: Option<&List>, b: Option<&List>) -> Option<List> {
    let (a, b) = (boxed(a)?, boxed(b)?);
    let (x, y) = (a.snaps(), b.snaps());
    let out: Vec<Plain> = x.iter().zip(&y).map(|(p, q)| Plain::List(vec![dup(p), dup(q)])).collect();
    Some(List::from_plains(&out))
}

/// a1, b1, a2, b2, ... and the rest of the longer.
pub fn interleave(a: Option<&List>, b: Option<&List>) -> Option<List> {
    let (a, b) = (boxed(a)?, boxed(b)?);
    let (x, y) = (a.snaps(), b.snaps());
    let mut out = Vec::new();
    for i in 0..x.len().max(y.len()) {
        if let Some(p) = x.get(i) {
            out.push(dup(p));
        }
        if let Some(q) = y.get(i) {
            out.push(dup(q));
        }
    }
    Some(List::from_plains(&out))
}

/// At most `n` groups of ceil(len / n) items; the null handle for n = 0.
pub fn partition(l: Option<&List>, n: usize) -> Option<List> {
    let l = boxed(l)?;
    if n == 0 {
        return None;
    }
    let s = l.snaps();
    let total = s.len();
    if total == 0 {
        return Some(List::new());
    }
    let size = (total + n - 1) / n;
    let mut out = Vec::new();
    let mut start = 0;
    for _ in 0..n {
        if start >= total {
            break;
        }
        let end = (start + size).min(total);
        out.push(group(&s, start, end));
        start = end;
    }
    Some(List::from_plains(&out))
}

/// Sorts list items by their item `col` (from 1), stably; an item that is no list or has no such item sorts first.
pub fn sort_on(l: Option<&List>, col: usize) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let col = from_one(col);
    let nodes = l.nodes();
    if nodes.len() <= 1 {
        return 0;
    }
    let keyed: Vec<(Option<Plain>, Node)> = nodes
        .into_iter()
        .map(|n| {
            let key = match n.snap() {
                Plain::List(mut items) if col < items.len() => Some(items.swap_remove(col)),
                _ => None,
            };
            (key, n)
        })
        .collect();
    let less = |a: &(Option<Plain>, Node), b: &(Option<Plain>, Node)| match (&a.0, &b.0) {
        (None, None) => false,
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(x), Some(y)) => x.compare(y) < 0,
    };
    let sorted = merge_sort(keyed, &less);
    *l.lock() = sorted.into_iter().map(|(_, n)| n).collect();
    0
}

/// The list rebuilt from copies of its items, the first `shift` moved to the end.
fn rotate_by(l: &List, shift: usize) {
    let s = l.snaps();
    let mut out: Vec<Plain> = s[shift..].iter().map(dup).collect();
    out.extend(s[..shift].iter().map(dup));
    *l.lock() = out.iter().map(Node::from_plain).collect();
}

pub fn rotate_left(l: Option<&List>, n: usize) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let total = l.len();
    if total <= 1 || n == 0 {
        return 0;
    }
    let shift = n % total;
    if shift != 0 {
        rotate_by(l, shift);
    }
    0
}

pub fn rotate_right(l: Option<&List>, n: usize) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let total = l.len();
    if total <= 1 || n == 0 {
        return 0;
    }
    let shift = n % total;
    if shift != 0 {
        rotate_by(l, total - shift);
    }
    0
}

/// Groups of `n` items, the last shorter; the null handle for n = 0.
pub fn chunked(l: Option<&List>, n: usize) -> Option<List> {
    let l = boxed(l)?;
    if n == 0 {
        return None;
    }
    let s = l.snaps();
    let mut out = Vec::new();
    let mut start = 0;
    while start < s.len() {
        let end = (start + n).min(s.len());
        out.push(group(&s, start, end));
        start = end;
    }
    Some(List::from_plains(&out))
}

pub fn paired(l: Option<&List>) -> Option<List> {
    chunked(l, 2)
}

/// Every run of `n` consecutive items; an empty list when n passes the length, the null handle for n = 0.
pub fn sliding_window(l: Option<&List>, n: usize) -> Option<List> {
    let l = boxed(l)?;
    if n == 0 {
        return None;
    }
    let s = l.snaps();
    if s.is_empty() || n > s.len() {
        return Some(List::new());
    }
    let out: Vec<Plain> = (0..=s.len() - n).map(|i| group(&s, i, i + n)).collect();
    Some(List::from_plains(&out))
}

// ---- deep paths --------------------------------------------------------------------------------------------------------

fn path_value(path: &[i64]) -> Plain {
    Plain::List(path.iter().map(|&i| Plain::Int(i)).collect())
}

fn paths_rec(items: &[Plain], path: &mut Vec<i64>, out: &mut Vec<Plain>) {
    for (i, item) in items.iter().enumerate() {
        path.push(to_i64(i) + 1);
        out.push(path_value(path));
        if let Plain::List(sub) = item {
            paths_rec(sub, path, out);
        }
        path.pop();
    }
}

fn all_paths(l: &List) -> Vec<Plain> {
    let mut out = Vec::new();
    paths_rec(&l.snaps(), &mut Vec::new(), &mut out);
    out
}

/// Every path of the nested list, a parent before its children.
pub fn deep_paths(l: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    Some(List::from_plains(&all_paths(l)))
}

fn find_rec(items: &[Plain], needle: &Plain, cs: bool, path: &mut Vec<i64>, out: &mut Vec<Plain>) {
    for (i, item) in items.iter().enumerate() {
        path.push(to_i64(i) + 1);
        if eql_cs(item, needle, cs) {
            out.push(path_value(path));
        } else if let Plain::List(sub) = item {
            find_rec(sub, needle, cs, path, out);
        }
        path.pop();
    }
}

/// The path of every occurrence of the first item of `needle_list`, at any depth (a match is not searched inside).
pub fn deep_find(l: Option<&List>, needle_list: Option<&List>, cs: i32) -> Option<List> {
    let l = boxed(l)?;
    let Some(nl) = boxed(needle_list) else { return Some(List::new()) };
    let Some(needle) = nl.get_snap(0) else { return Some(List::new()) };
    let mut out = Vec::new();
    find_rec(&l.snaps(), &needle, cs != 0, &mut Vec::new(), &mut out);
    Some(List::from_plains(&out))
}

/// value.zig's get_int of a path step: an int; a float's integer part (refused when no i64 holds it); a bool 1 or 0;
/// anything else 0.
fn step_of(p: &Plain) -> Result<i64, String> {
    let n = Node::from_plain(p);
    core::get_int(Some(&n))
}

/// The value at a path of steps from 1, or None when a step leaves the structure.
fn navigate(items: &[Plain], path: &[Plain]) -> Result<Option<Plain>, String> {
    if path.is_empty() {
        return Ok(None);
    }
    let mut cur: &[Plain] = items;
    for (depth, p) in path.iter().enumerate() {
        let idx1 = step_of(p)?;
        if idx1 < 1 {
            return Ok(None);
        }
        let Ok(idx) = usize::try_from(idx1 - 1) else { return Ok(None) };
        let Some(item) = cur.get(idx) else { return Ok(None) };
        if depth + 1 == path.len() {
            return Ok(Some(dup(item)));
        }
        match item {
            Plain::List(sub) => cur = sub,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// A list holding the value at the path, or an empty list when the path leaves the structure.
pub fn item_at_path(l: Option<&List>, path: Option<&List>) -> Result<Option<List>, String> {
    let Some(l) = boxed(l) else { return Ok(None) };
    let Some(pl) = boxed(path) else { return Ok(Some(List::new())) };
    let found = navigate(&l.snaps(), &pl.snaps())?;
    Ok(Some(List::from_plains(found.as_slice())))
}

/// The values at each path that resolves, in order.
pub fn items_at_paths(l: Option<&List>, paths: Option<&List>) -> Result<Option<List>, String> {
    let Some(l) = boxed(l) else { return Ok(None) };
    let Some(pl) = boxed(paths) else { return Ok(Some(List::new())) };
    let items = l.snaps();
    let mut out = Vec::new();
    for p in pl.snaps() {
        if let Plain::List(steps) = p {
            if let Some(v) = navigate(&items, &steps)? {
                out.push(v);
            }
        }
    }
    Ok(Some(List::from_plains(&out)))
}

/// The paths of exactly `depth` steps.
pub fn paths_at_depth(l: Option<&List>, depth: usize) -> Option<List> {
    let l = boxed(l)?;
    let out: Vec<Plain> = all_paths(l).into_iter().filter(|p| matches!(p, Plain::List(v) if v.len() == depth)).collect();
    Some(List::from_plains(&out))
}

/// The paths of the most steps.
pub fn longest_paths(l: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    let all = all_paths(l);
    let max = all.iter().map(|p| if let Plain::List(v) = p { v.len() } else { 0 }).max().unwrap_or(0);
    if max == 0 {
        return Some(List::new());
    }
    let out: Vec<Plain> = all.into_iter().filter(|p| matches!(p, Plain::List(v) if v.len() == max)).collect();
    Some(List::from_plains(&out))
}

/// The path itself (its steps as ints), then every path beneath it.
pub fn expand_path(l: Option<&List>, path: Option<&List>) -> Result<Option<List>, String> {
    let Some(l) = boxed(l) else { return Ok(None) };
    let Some(pl) = boxed(path) else { return Ok(Some(List::new())) };
    let steps = pl.snaps();
    let mut base: Vec<i64> = Vec::with_capacity(steps.len());
    for p in &steps {
        base.push(step_of(p)?);
    }
    let mut out = vec![path_value(&base)];
    if let Some(Plain::List(sub)) = navigate(&l.snaps(), &steps)? {
        paths_rec(&sub, &mut base, &mut out);
    }
    Ok(Some(List::from_plains(&out)))
}

/// The gaps between the given sections ([start, end] pairs of ints, from 0, clamped to the list), as [start, end]
/// pairs from 0. Every pair is read (list.zig reads the first 128).
pub fn anti_sections(l: Option<&List>, sections: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    let secs = boxed(sections)?;
    let total = l.len();
    if total == 0 {
        return Some(List::new());
    }
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for p in secs.snaps() {
        let Plain::List(sub) = p else { continue };
        if sub.len() < 2 {
            continue;
        }
        let (Plain::Int(v1), Plain::Int(v2)) = (&sub[0], &sub[1]) else { continue };
        let mut s = usize::try_from((*v1).max(0)).expect("integer cast truncated bits");
        let mut e = usize::try_from((*v2).max(0)).expect("integer cast truncated bits");
        if s > e {
            std::mem::swap(&mut s, &mut e);
        }
        if s >= total {
            continue;
        }
        if e >= total {
            e = total - 1;
        }
        pairs.push((s, e));
    }
    pairs = merge_sort(pairs, &|a: &(usize, usize), b: &(usize, usize)| a.0 < b.0);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for p in pairs {
        match merged.last_mut() {
            Some(last) if p.0 <= last.1 + 1 => {
                if p.1 > last.1 {
                    last.1 = p.1;
                }
            }
            _ => merged.push(p),
        }
    }
    let mut out = Vec::new();
    let mut prev = 0;
    for (s, e) in merged {
        if s > prev {
            out.push(Plain::List(vec![Plain::Int(to_i64(prev)), Plain::Int(to_i64(s - 1))]));
        }
        prev = e + 1;
    }
    if prev < total {
        out.push(Plain::List(vec![Plain::Int(to_i64(prev)), Plain::Int(to_i64(total - 1))]));
    }
    Some(List::from_plains(&out))
}

fn deep_flatten_into(items: &[Plain], out: &mut Vec<Plain>) {
    for item in items {
        match item {
            Plain::List(sub) => deep_flatten_into(sub, out),
            other => out.push(dup(other)),
        }
    }
}

pub fn deep_flatten(l: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    let mut out = Vec::new();
    deep_flatten_into(&l.snaps(), &mut out);
    Some(List::from_plains(&out))
}

fn flatten_depth(items: &[Plain], depth: usize) -> Vec<Plain> {
    if depth == 0 {
        return items.iter().map(dup).collect();
    }
    let mut out = Vec::new();
    for item in items {
        match item {
            Plain::List(sub) => out.extend(flatten_depth(sub, depth - 1)),
            other => out.push(dup(other)),
        }
    }
    out
}

/// The list with its lists opened `depth` levels down (0: a copy).
pub fn flatten_to_depth(l: Option<&List>, depth: usize) -> Option<List> {
    let l = boxed(l)?;
    Some(List::from_plains(&flatten_depth(&l.snaps(), depth)))
}

// ---- order checks, repeat, randomness ---------------------------------------------------------------------------------

pub fn is_sorted_ascending(l: Option<&List>) -> i32 {
    let Some(l) = boxed(l) else { return 0 };
    i32::from(l.snaps().windows(2).all(|w| w[0].compare(&w[1]) <= 0))
}

pub fn is_sorted_descending(l: Option<&List>) -> i32 {
    let Some(l) = boxed(l) else { return 0 };
    i32::from(l.snaps().windows(2).all(|w| w[0].compare(&w[1]) >= 0))
}

pub fn is_monotonic(l: Option<&List>) -> i32 {
    i32::from(is_sorted_ascending(l) != 0 || is_sorted_descending(l) != 0)
}

/// `count` copies of the list, one after another.
pub fn repeat(l: Option<&List>, count: usize) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    if s.is_empty() || count == 0 {
        return Some(List::new());
    }
    let total = s.len().checked_mul(count).expect("the repeated list would pass the largest size of this machine");
    let mut out = Vec::with_capacity(total.min(1 << 20));
    for _ in 0..count {
        out.extend(s.iter().map(dup));
    }
    Some(List::from_plains(&out))
}

/// Fisher-Yates from the end, with the group's generator: the items keep their nodes.
pub fn shuffle(l: Option<&List>) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let mut nodes = l.nodes();
    let n = nodes.len();
    if n <= 1 {
        return 0;
    }
    rng::with(|g| {
        let mut i = n - 1;
        while i > 0 {
            let j = g.int_range_at_most(0, i);
            nodes.swap(i, j);
            i -= 1;
        }
    });
    *l.lock() = nodes;
    0
}

pub fn random_seed(s: u64) {
    rng::seed(s);
}

/// `count` items drawn without repeating a position (all of them when count passes the length), as copies; the null
/// handle for an empty list or a count of 0.
pub fn random_items(l: Option<&List>, count: usize) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    let n = s.len();
    if n == 0 || count == 0 {
        return None;
    }
    let pick = count.min(n);
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(pick);
    rng::with(|g| {
        for i in 0..pick {
            let j = g.int_range_at_most(i, n - 1);
            idx.swap(i, j);
            out.push(dup(&s[idx[i]]));
        }
    });
    Some(List::from_plains(&out))
}

// ---- trims, sections, swaps ---------------------------------------------------------------------------------------------

fn trim_lead(l: &List, v: &Plain) {
    let mut items = l.lock();
    while let Some(first) = items.first() {
        if first.snap().compare(v) != 0 {
            break;
        }
        items.remove(0);
    }
}

fn trim_trail(l: &List, v: &Plain) {
    let mut items = l.lock();
    while let Some(last) = items.last() {
        if last.snap().compare(v) != 0 {
            break;
        }
        items.pop();
    }
}

/// Removes the leading items that compare equal to the text (value.zig's compare); -1 for the null handle.
pub fn trim_leading_string(l: Option<&List>, s: &[u8]) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    trim_lead(l, &Plain::Str(s.to_vec()));
    0
}

pub fn trim_trailing_string(l: Option<&List>, s: &[u8]) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    trim_trail(l, &Plain::Str(s.to_vec()));
    0
}

pub fn trim_string(l: Option<&List>, s: &[u8]) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let v = Plain::Str(s.to_vec());
    trim_lead(l, &v);
    trim_trail(l, &v);
    0
}

/// Items `from` to `to` (both from 1, inclusive; 0 read as 1), as copies.
pub fn section(l: Option<&List>, from: usize, to: usize) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    let (from, to) = (from_one(from), from_one(to));
    let n = s.len();
    if from >= n {
        return Some(List::new());
    }
    let end = (to + 1).min(n);
    if from >= end {
        return Some(List::new());
    }
    Some(List::from_plains(&s[from..end]))
}

pub fn swap(l: Option<&List>, i: usize, j: usize) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let (i, j) = (from_one(i), from_one(j));
    let mut items = l.lock();
    if i >= items.len() || j >= items.len() {
        return -1;
    }
    items.swap(i, j);
    0
}

// ---- leading and trailing runs ------------------------------------------------------------------------------------------

/// The length of the leading run of items equal to the first, when it is 2 or more; else 0.
pub fn leading_count_cs(l: Option<&List>, cs: i32) -> i64 {
    let Some(l) = boxed(l) else { return 0 };
    let s = l.snaps();
    if s.len() < 2 {
        return 0;
    }
    let run = s.iter().take_while(|x| eql_cs(x, &s[0], cs != 0)).count();
    if run < 2 { 0 } else { to_i64(run) }
}

pub fn trailing_count_cs(l: Option<&List>, cs: i32) -> i64 {
    let Some(l) = boxed(l) else { return 0 };
    let s = l.snaps();
    let n = s.len();
    if n < 2 {
        return 0;
    }
    let run = s.iter().rev().take_while(|x| eql_cs(x, &s[n - 1], cs != 0)).count();
    if run < 2 { 0 } else { to_i64(run) }
}

pub fn starts_with_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i32 {
    let Some(l) = boxed(l) else { return 0 };
    let Some(first) = l.get_snap(0) else { return 0 };
    let Some(v) = v else { return 0 };
    i32::from(eql_cs(&first, &v.snap(), cs != 0))
}

pub fn ends_with_cs(l: Option<&List>, v: Option<&Node>, cs: i32) -> i32 {
    let Some(l) = boxed(l) else { return 0 };
    let n = l.len();
    let Some(last) = n.checked_sub(1).and_then(|i| l.get_snap(i)) else { return 0 };
    let Some(v) = v else { return 0 };
    i32::from(eql_cs(&last, &v.snap(), cs != 0))
}

pub fn starts_with_list_cs(l: Option<&List>, prefix: Option<&List>, cs: i32) -> i32 {
    let (Some(l), Some(p)) = (boxed(l), boxed(prefix)) else { return 0 };
    let (x, y) = (l.snaps(), p.snaps());
    if y.is_empty() {
        return 1;
    }
    if y.len() > x.len() {
        return 0;
    }
    i32::from(x.iter().zip(&y).all(|(a, b)| eql_cs(a, b, cs != 0)))
}

pub fn ends_with_list_cs(l: Option<&List>, suffix: Option<&List>, cs: i32) -> i32 {
    let (Some(l), Some(s)) = (boxed(l), boxed(suffix)) else { return 0 };
    let (x, y) = (l.snaps(), s.snaps());
    if y.is_empty() {
        return 1;
    }
    if y.len() > x.len() {
        return 0;
    }
    let off = x.len() - y.len();
    i32::from(x[off..].iter().zip(&y).all(|(a, b)| eql_cs(a, b, cs != 0)))
}

/// Removes all but one of the leading run of equal items; the count removed.
pub fn remove_leading_cs(l: Option<&List>, cs: i32) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let count = leading_count_cs(Some(l), cs);
    if count < 2 {
        return 0;
    }
    let k = usize::try_from(count - 1).expect("a run length fits a usize");
    l.lock().drain(0..k);
    to_i32(k)
}

pub fn remove_trailing_cs(l: Option<&List>, cs: i32) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let count = trailing_count_cs(Some(l), cs);
    if count < 2 {
        return 0;
    }
    let k = usize::try_from(count - 1).expect("a run length fits a usize");
    let mut items = l.lock();
    let n = items.len();
    items.truncate(n - k);
    to_i32(k)
}

// ---- splits -------------------------------------------------------------------------------------------------------------

/// The list cut before each position (int items from 0 inside the list; others skipped), as groups of copies. Every
/// position is read (list.zig reads the first 256 items of the positions list).
pub fn split_at(l: Option<&List>, positions: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    let pos = boxed(positions)?;
    let s = l.snaps();
    let n = s.len();
    if n == 0 {
        return Some(List::new());
    }
    let mut cuts: Vec<usize> = Vec::new();
    for p in pos.snaps() {
        if let Plain::Int(idx) = p {
            if let Ok(i) = usize::try_from(idx) {
                if i < n {
                    cuts.push(i);
                }
            }
        }
    }
    if cuts.is_empty() {
        return Some(List::from_plains(&[group(&s, 0, n)]));
    }
    cuts.sort_unstable();
    let mut out = Vec::new();
    let mut prev = 0;
    for (ci, &cp) in cuts.iter().enumerate() {
        if cp <= prev && ci > 0 {
            continue;
        }
        if cp > prev {
            out.push(group(&s, prev, cp));
        }
        prev = cp;
    }
    if prev < n {
        out.push(group(&s, prev, n));
    }
    Some(List::from_plains(&out))
}

/// Two groups: the items before position `pos` (from 1) and the rest.
pub fn split_before(l: Option<&List>, pos: usize) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    let n = s.len();
    if n == 0 {
        return Some(List::new());
    }
    let p = from_one(pos).min(n);
    let mut out = Vec::new();
    if p > 0 {
        out.push(group(&s, 0, p));
    }
    if p < n {
        out.push(group(&s, p, n));
    }
    Some(List::from_plains(&out))
}

/// Two groups: the items up to position `pos` (from 1) and the rest.
pub fn split_after(l: Option<&List>, pos: usize) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    let n = s.len();
    if n == 0 {
        return Some(List::new());
    }
    let pos = from_one(pos);
    let p = if pos >= n { n } else { pos + 1 };
    let mut out = Vec::new();
    if p > 0 {
        out.push(group(&s, 0, p));
    }
    if p < n {
        out.push(group(&s, p, n));
    }
    Some(List::from_plains(&out))
}

pub fn split_to_parts_of_n(l: Option<&List>, n: usize) -> Option<List> {
    let l = boxed(l)?;
    if n == 0 {
        return None;
    }
    let s = l.snaps();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let end = (i + n).min(s.len());
        out.push(group(&s, i, end));
        i = end;
    }
    Some(List::from_plains(&out))
}

// ---- sorted insert ----------------------------------------------------------------------------------------------------

/// Inserts the value at its place by binary search (value.zig's compare), before the first item not below it; its
/// position from 0.
fn sorted_insert_plain(l: &List, v: &Plain) -> i32 {
    let snaps = l.snaps();
    let (mut lo, mut hi) = (0, snaps.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if compare_cs(&snaps[mid], v, true) < 0 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    l.lock().insert(lo, Node::from_plain(v));
    to_i32(lo)
}

pub fn sorted_insert(l: Option<&List>, v: Option<&Node>) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let Some(v) = v else { return -1 };
    sorted_insert_plain(l, &v.snap())
}

pub fn sorted_insert_int(l: Option<&List>, n: i64) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    sorted_insert_plain(l, &Plain::Int(n))
}

pub fn sorted_insert_float(l: Option<&List>, f: f64) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    sorted_insert_plain(l, &Plain::Float(f))
}

pub fn sorted_insert_string(l: Option<&List>, s: &[u8]) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    sorted_insert_plain(l, &Plain::Str(s.to_vec()))
}

// ---- join ---------------------------------------------------------------------------------------------------------------

/// Texts, ints and floats joined by `sep`, whole (list.zig writes into 65,536 bytes and stops there); an item of any
/// other type writes nothing, and an empty text nothing, but each still has its separator before it.
pub fn join(l: Option<&List>, sep: &[u8]) -> Vec<u8> {
    let Some(l) = boxed(l) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, item) in l.snaps().iter().enumerate() {
        if i > 0 && !sep.is_empty() {
            out.extend_from_slice(sep);
        }
        match item {
            Plain::Str(s) => out.extend_from_slice(s),
            Plain::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Plain::Float(f) => out.extend_from_slice(core::float_text(*f).as_bytes()),
            _ => {}
        }
    }
    out
}
