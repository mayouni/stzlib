//! The operations driven by an expression (expr.rs): map, filter, reduce, the ...W searches, the sort by a key, the
//! character functions of a text, and the calculated columns of a table -- list.zig from `stz_list_map_expr` to
//! `stz_list_sort_by_expr` and `stz_string_find_chars_w` to `stz_string_count_chars_w`, at stzlib 9f08c4dec.
//!
//! An expression that does not compile answers as list.zig answers it: the null handle, -1 (0 from the bridge), an
//! empty text or an empty list. Each item is read into the language as list.zig's stzValueToVal reads it (a list as
//! its length), and a result back as valToStzValue writes it (a list result as null).

use crate::expr::{self, EvalCtx, Program, Val};
use crate::list::{List, Node, Plain, boxed, dup, merge_sort, to_i64};

/// stzValueToVal.
pub fn to_val(p: &Plain) -> Val {
    match p {
        Plain::Null => Val::Null,
        Plain::Bool(b) => Val::Bool(*b),
        Plain::Int(n) => Val::Int(*n),
        Plain::Float(f) => Val::Float(*f),
        Plain::Str(s) => Val::Str(s.clone()),
        Plain::List(items) => Val::List(items.len()),
    }
}

/// valToStzValue: a list result becomes null.
pub fn from_val(v: Val) -> Plain {
    match v {
        Val::Null | Val::List(_) => Plain::Null,
        Val::Bool(b) => Plain::Bool(b),
        Val::Int(n) => Plain::Int(n),
        Val::Float(f) => Plain::Float(f),
        Val::Str(s) => Plain::Str(s),
    }
}

/// Evaluates `prog` for item `i` of `items`, with This[...] reading the list itself.
fn eval_item(prog: &Program, items: &[Plain], i: usize, accum: Val) -> Val {
    let get = |k: usize| items.get(k).map_or(Val::Null, to_val);
    let mut ctx = EvalCtx::new();
    ctx.item = to_val(&items[i]);
    ctx.list_len = items.len();
    ctx.list_get = Some(&get);
    ctx.index = to_i64(i) + 1;
    ctx.count = to_i64(items.len());
    ctx.accum = accum;
    expr::eval(prog, &mut ctx)
}

/// The expression's value for every item, as a new list.
pub fn map_expr(l: Option<&List>, src: &[u8]) -> Option<List> {
    let l = boxed(l)?;
    let prog = expr::compile(src)?;
    let s = l.snaps();
    let out: Vec<Plain> = (0..s.len()).map(|i| from_val(eval_item(&prog, &s, i, Val::Null))).collect();
    Some(List::from_plains(&out))
}

/// Copies of the items for which the expression is true.
pub fn filter_expr(l: Option<&List>, src: &[u8]) -> Option<List> {
    let l = boxed(l)?;
    let prog = expr::compile(src)?;
    let s = l.snaps();
    let out: Vec<Plain> = (0..s.len()).filter(|&i| eval_item(&prog, &s, i, Val::Null).is_truthy()).map(|i| dup(&s[i])).collect();
    Some(List::from_plains(&out))
}

/// What reduce answers to Haro: the bridge's retReduceValue writes an int, a float or a text, and 0 for anything
/// else (null, a bool, a list) or when there is no result.
pub enum Reduced {
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
}

fn reduced(v: Option<Plain>) -> Reduced {
    match v {
        Some(Plain::Int(n)) => Reduced::Int(n),
        Some(Plain::Float(f)) => Reduced::Float(f),
        Some(Plain::Str(s)) => Reduced::Text(s),
        _ => Reduced::Int(0),
    }
}

/// The accumulator folded over the items: from `init` (an int) over every item, or from the first item over the rest.
pub fn reduce_expr(l: Option<&List>, src: &[u8], init: Option<i64>) -> Reduced {
    let Some(l) = boxed(l) else { return Reduced::Int(0) };
    let Some(prog) = expr::compile(src) else { return Reduced::Int(0) };
    let s = l.snaps();
    if s.is_empty() {
        return reduced(init.map(Plain::Int));
    }
    let (mut accum, start) = match init {
        Some(n) => (Val::Int(n), 0),
        None => (to_val(&s[0]), 1),
    };
    for i in start..s.len() {
        accum = eval_item(&prog, &s, i, accum);
    }
    reduced(Some(from_val(accum)))
}

/// The 0-based indexes of the items for which the expression is true; none when it does not compile.
pub fn find_all_w(l: Option<&List>, src: &[u8]) -> Vec<i64> {
    let Some(l) = boxed(l) else { return Vec::new() };
    let Some(prog) = expr::compile(src) else { return Vec::new() };
    let s = l.snaps();
    (0..s.len()).filter(|&i| eval_item(&prog, &s, i, Val::Null).is_truthy()).map(to_i64).collect()
}

/// The first item for which the expression is true: its position from 1, or 0.
pub fn find_w(l: Option<&List>, src: &[u8]) -> i64 {
    let Some(l) = boxed(l) else { return 0 };
    let Some(prog) = expr::compile(src) else { return 0 };
    let s = l.snaps();
    match (0..s.len()).find(|&i| eval_item(&prog, &s, i, Val::Null).is_truthy()) {
        Some(i) => to_i64(i) + 1,
        None => 0,
    }
}

pub fn count_w(l: Option<&List>, src: &[u8]) -> usize {
    let Some(l) = boxed(l) else { return 0 };
    let Some(prog) = expr::compile(src) else { return 0 };
    let s = l.snaps();
    (0..s.len()).filter(|&i| eval_item(&prog, &s, i, Val::Null).is_truthy()).count()
}

/// list.zig's keyCmp: two numbers as doubles, two texts byte by byte then the shorter first, two bools false first;
/// any other pair is equal.
fn key_cmp(a: &Val, b: &Val) -> i32 {
    let num = |v: &Val| matches!(v, Val::Int(_) | Val::Float(_));
    if num(a) && num(b) {
        let (x, y) = (a.as_float(), b.as_float());
        return if x < y {
            -1
        } else if x > y {
            1
        } else {
            0
        };
    }
    match (a, b) {
        (Val::Str(x), Val::Str(y)) => match x.cmp(y) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        },
        (Val::Bool(x), Val::Bool(y)) => i32::from(*x) - i32::from(*y),
        _ => 0,
    }
}

/// Sorts the items by the expression's value for each, ascending or not; the items keep their nodes. list.zig sorts
/// with std.sort.pdq, which is stable below 25 items (an insertion sort); here the sort is stable at every length.
pub fn sort_by_expr(l: Option<&List>, src: &[u8], ascending: i32) -> i32 {
    let Some(l) = boxed(l) else { return -1 };
    let Some(prog) = expr::compile(src) else { return -1 };
    let nodes = l.nodes();
    if nodes.len() <= 1 {
        return 0;
    }
    let s: Vec<Plain> = nodes.iter().map(Node::snap).collect();
    let keyed: Vec<(Val, Node)> =
        nodes.into_iter().enumerate().map(|(i, n)| (eval_item(&prog, &s, i, Val::Null), n)).collect();
    let asc = ascending != 0;
    let less = |x: &(Val, Node), y: &(Val, Node)| {
        let c = key_cmp(&x.0, &y.0);
        if asc { c < 0 } else { c > 0 }
    };
    let sorted = merge_sort(keyed, &less);
    *l.lock() = sorted.into_iter().map(|(_, n)| n).collect();
    0
}

// ---- the characters of a text ------------------------------------------------------------------------------------------

/// list.zig's utf8CharLen: the length a lead byte announces (1 for a byte that announces none).
fn char_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b & 0xE0 == 0xC0 {
        2
    } else if b & 0xF0 == 0xE0 {
        3
    } else if b & 0xF8 == 0xF0 {
        4
    } else {
        1
    }
}

/// The value of the expression for each character (a sequence its lead byte announces; a cut one at the end stops
/// the walk), with @char the character, @i its position from 1 and @numberofitems the count of lead bytes.
fn each_char(s: &[u8], prog: &Program) -> Vec<(i64, Val)> {
    let mut total: i64 = 0;
    let mut k = 0;
    while k < s.len() {
        k += char_len(s[k]);
        total += 1;
    }
    let mut out = Vec::new();
    let mut off = 0;
    let mut idx: i64 = 0;
    while off < s.len() {
        let n = char_len(s[off]);
        if off + n > s.len() {
            break;
        }
        idx += 1;
        let mut ctx = EvalCtx::new();
        ctx.index = idx;
        ctx.count = total;
        ctx.char_val = Val::Str(s[off..off + n].to_vec());
        out.push((idx, expr::eval(prog, &mut ctx)));
        off += n;
    }
    out
}

/// The positions (from 1) of the characters for which the expression is true, joined by commas, whole (list.zig
/// writes into 65,536 bytes and stops at the first that does not fit).
pub fn string_find_chars_w(s: &[u8], src: &[u8]) -> Vec<u8> {
    let Some(prog) = expr::compile(src) else { return Vec::new() };
    let mut out = Vec::new();
    for (idx, v) in each_char(s, &prog) {
        if v.is_truthy() {
            if !out.is_empty() {
                out.push(b',');
            }
            out.extend_from_slice(idx.to_string().as_bytes());
        }
    }
    out
}

/// The expression's value for each character, as a list.
pub fn string_map_chars(s: &[u8], src: &[u8]) -> Option<List> {
    let prog = expr::compile(src)?;
    let out: Vec<Plain> = each_char(s, &prog).into_iter().map(|(_, v)| from_val(v)).collect();
    Some(List::from_plains(&out))
}

pub fn string_count_chars_w(s: &[u8], src: &[u8]) -> usize {
    let Some(prog) = expr::compile(src) else { return 0 };
    each_char(s, &prog).iter().filter(|(_, v)| v.is_truthy()).count()
}

// ---- calculated columns ------------------------------------------------------------------------------------------------

/// The formula for each of `nrows` rows, This[k] reading column k (from 1) at the row: a column that is no list, or a
/// row past a column's end, reads null. None when the formula does not compile.
pub fn eval_columns(cols: &[Plain], nrows: usize, src: &[u8]) -> Option<Vec<Plain>> {
    let prog = expr::compile(src)?;
    let mut out = Vec::new();
    for r in 0..nrows {
        let get = |k: usize| match cols.get(k) {
            Some(Plain::List(col)) => col.get(r).map_or(Val::Null, to_val),
            _ => Val::Null,
        };
        let mut ctx = EvalCtx::new();
        ctx.list_len = cols.len();
        ctx.list_get = Some(&get);
        ctx.index = to_i64(r) + 1;
        ctx.count = to_i64(nrows);
        out.push(from_val(expr::eval(&prog, &mut ctx)));
    }
    Some(out)
}

/// The formula for each of `nrows` rows over a column-major matrix of doubles (column k at vals[k * nrows ..]), as a
/// double (asFloat). None when the formula does not compile.
pub fn eval_dense(vals: &[f64], ncols: usize, nrows: usize, src: &[u8]) -> Option<Vec<f64>> {
    let prog = expr::compile(src)?;
    let mut out = Vec::with_capacity(nrows);
    for r in 0..nrows {
        let get = |k: usize| if k >= ncols { Val::Null } else { Val::Float(vals[k * nrows + r]) };
        let mut ctx = EvalCtx::new();
        ctx.list_len = ncols;
        ctx.list_get = Some(&get);
        ctx.index = to_i64(r) + 1;
        ctx.count = to_i64(nrows);
        out.push(expr::eval(&prog, &mut ctx).as_float());
    }
    Some(out)
}
