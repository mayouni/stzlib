//! The Yielder: apply a transformation to each item of a list and yield the results into a new one -- map, filter,
//! filter-then-map, map with the index, reductions to a number, and concatenation to a text.
//!
//! Ported from `engine/src/yielder.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_yielder.zig` (the natives are in `native.rs`). An item is a `Value`, the shape of value.zig's
//! StzValue: nothing, a boolean, an integer, a float, a text, or a list of values. The transforms, filters and
//! reductions are numbered as yielder.zig numbers them; their arithmetic is the Zig's, with overflow checks (the abs,
//! negation, double, square, increment or decrement of an integer that passes i64 panics, and the seam refuses the
//! call, where ReleaseSafe stops the host).
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * a number past the 17 transforms, the 17 filters or the 10 reductions is refused; yielder.zig's `@enumFromInt`
//!   of it stops the host;
//! * a float is written in full by to_string and by the concatenation; the Zig writes it into 64 bytes and answers
//!   ? when it does not fit (a float below 1e-60 or so, written plain);
//! * the handle family reads a list stz_list keeps dense (a marshalled Haro list not yet boxed) whole; yielder.zig
//!   reads its boxed items, which are empty then, and answers an empty list, 0 or an empty text.

/// An item of a list: value.zig's StzValue.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    List(Vec<Value>),
}

/// A list the handle family reads and answers: stz_list's own list object (stz_listcore), so a handle stz_list makes is
/// one this library reads, and a list this library answers is one stz_list reads, as list.zig's StzList is one type
/// for both Zig libraries.
pub use stz_listcore::List;
use stz_listcore::Plain;

fn value_of(p: &Plain) -> Value {
    match p {
        Plain::Null => Value::Null,
        Plain::Bool(b) => Value::Bool(*b),
        Plain::Int(n) => Value::Int(*n),
        Plain::Float(f) => Value::Float(*f),
        Plain::Str(s) => Value::Str(s.clone()),
        Plain::List(items) => Value::List(items.iter().map(value_of).collect()),
    }
}

fn plain_of(v: &Value) -> Plain {
    match v {
        Value::Null => Plain::Null,
        Value::Bool(b) => Plain::Bool(*b),
        Value::Int(n) => Plain::Int(*n),
        Value::Float(f) => Plain::Float(*f),
        Value::Str(s) => Plain::Str(s.clone()),
        Value::List(items) => Plain::List(items.iter().map(plain_of).collect()),
    }
}

/// The items of a list stz_list made, whatever storage Zig would hold it in. yielder.zig reads `items.items`, which is
/// EMPTY while list.zig keeps a list dense (a Haro list marshalled into ints, floats or texts, not yet boxed by another
/// call), so the Zig answers an empty list, 0 or an empty text for such a list; here its items are read (a divergence).
pub fn values_of(l: &List) -> Vec<Value> {
    l.snaps().iter().map(value_of).collect()
}

/// A new list of these values, boxed, as yielder.zig builds its answers (StzList.init, then items appended).
pub fn list_of(items: &[Value]) -> List {
    let plains: Vec<Plain> = items.iter().map(plain_of).collect();
    List::from_plains(&plains)
}

/// Zig's `@floatFromInt` of an i64, the nearest double: the high half times 2^32 is exact, and the one addition
/// rounds once.
pub fn int_to_f64(n: i64) -> f64 {
    let hi = i32::try_from(n >> 32).unwrap_or(0);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

fn count_to_f64(n: usize) -> f64 {
    int_to_f64(i64::try_from(n).unwrap_or(i64::MAX))
}

/// A number as the bridge marshals it: an integer when it is whole (and inside i64), a float otherwise.
pub fn number_value(num: f64) -> Value {
    match stz_seam::exact_i64(num) {
        Some(i) => Value::Int(i),
        None => Value::Float(num),
    }
}

/// Zig's `{d}` of a double: the shortest digits that read back as it, written plain; nan, inf and -inf by name.
pub fn float_text(f: f64) -> String {
    if f.is_nan() {
        return String::from("nan");
    }
    format!("{f}")
}

// ---- the operations, numbered as yielder.zig numbers them ------------------------------------------------------------

pub const TRANSFORMS: u8 = 17;
pub const FILTERS: u8 = 17;
pub const REDUCTIONS: u8 = 10;

fn type_name(item: &Value) -> &'static str {
    match item {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "string",
        Value::List(_) => "list",
    }
}

fn is_ascii_whitespace(c: u8) -> bool {
    // std.ascii.whitespace: space, tab, line feed, carriage return, vertical tab, form feed
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

/// `applyTransform`: op is below TRANSFORMS, checked by the caller.
pub fn apply_transform(item: &Value, op: u8) -> Value {
    match op {
        // type_name
        0 => Value::Str(type_name(item).as_bytes().to_vec()),
        // abs
        1 => match item {
            Value::Int(x) => Value::Int(if *x < 0 { -x } else { *x }),
            Value::Float(f) => Value::Float(f.abs()),
            other => other.clone(),
        },
        // negate
        2 => match item {
            Value::Int(x) => Value::Int(-x),
            Value::Float(f) => Value::Float(-f),
            other => other.clone(),
        },
        // double
        3 => match item {
            Value::Int(x) => Value::Int(x * 2),
            Value::Float(f) => Value::Float(f * 2.0),
            other => other.clone(),
        },
        // square
        4 => match item {
            Value::Int(x) => Value::Int(x * x),
            Value::Float(f) => Value::Float(f * f),
            other => other.clone(),
        },
        // to_string
        5 => match item {
            Value::Null => Value::Str(b"null".to_vec()),
            Value::Bool(b) => Value::Str(if *b { b"true".to_vec() } else { b"false".to_vec() }),
            Value::Int(x) => Value::Str(x.to_string().into_bytes()),
            Value::Float(f) => Value::Str(float_text(*f).into_bytes()),
            Value::Str(_) => item.clone(),
            Value::List(_) => Value::Str(b"[list]".to_vec()),
        },
        // to_int
        6 => match item {
            Value::Int(x) => Value::Int(*x),
            Value::Float(f) => match stz_seam::exact_i64(f.trunc()) {
                Some(i) => Value::Int(i),
                None => panic!("to_int of {f}: no 64-bit integer holds it"),
            },
            Value::Bool(b) => Value::Int(i64::from(*b)),
            _ => Value::Int(0),
        },
        // to_float
        7 => match item {
            Value::Float(f) => Value::Float(*f),
            Value::Int(x) => Value::Float(int_to_f64(*x)),
            Value::Bool(b) => Value::Float(if *b { 1.0 } else { 0.0 }),
            _ => Value::Float(0.0),
        },
        // str_len
        8 => match item {
            Value::Str(s) => Value::Int(i64::try_from(s.len()).unwrap_or(i64::MAX)),
            _ => Value::Int(0),
        },
        // str_upper, str_lower, str_trim, str_reverse
        9..=12 => match item {
            Value::Str(s) => Value::Str(match op {
                9 => s.to_ascii_uppercase(),
                10 => s.to_ascii_lowercase(),
                11 => {
                    let start = s.iter().position(|&c| !is_ascii_whitespace(c)).unwrap_or(s.len());
                    let end = s.iter().rposition(|&c| !is_ascii_whitespace(c)).map_or(start, |e| e + 1);
                    s[start..end.max(start)].to_vec()
                }
                _ => s.iter().rev().copied().collect(),
            }),
            other => other.clone(),
        },
        // increment
        13 => match item {
            Value::Int(x) => Value::Int(x + 1),
            Value::Float(f) => Value::Float(f + 1.0),
            other => other.clone(),
        },
        // decrement
        14 => match item {
            Value::Int(x) => Value::Int(x - 1),
            Value::Float(f) => Value::Float(f - 1.0),
            other => other.clone(),
        },
        // is_even
        15 => match item {
            Value::Int(x) => Value::Bool(x % 2 == 0),
            _ => Value::Bool(false),
        },
        // sign
        _ => match item {
            Value::Int(x) => Value::Int(x.signum()),
            Value::Float(f) => Value::Int(if *f > 0.0 {
                1
            } else if *f < 0.0 {
                -1
            } else {
                0
            }),
            _ => Value::Int(0),
        },
    }
}

/// `applyFilter`: op is below FILTERS, checked by the caller.
pub fn apply_filter(item: &Value, op: u8) -> bool {
    match op {
        0 => matches!(item, Value::Str(_)),
        1 => matches!(item, Value::Int(_) | Value::Float(_)),
        2 => matches!(item, Value::Int(_)),
        3 => matches!(item, Value::Float(_)),
        4 => matches!(item, Value::Bool(_)),
        5 => matches!(item, Value::Null),
        6 => matches!(item, Value::List(_)),
        // is_positive
        7 => match item {
            Value::Int(x) => *x > 0,
            Value::Float(f) => *f > 0.0,
            _ => false,
        },
        // is_negative
        8 => match item {
            Value::Int(x) => *x < 0,
            Value::Float(f) => *f < 0.0,
            _ => false,
        },
        // is_zero
        9 => match item {
            Value::Int(x) => *x == 0,
            Value::Float(f) => *f == 0.0,
            _ => false,
        },
        // is_nonzero
        10 => match item {
            Value::Int(x) => *x != 0,
            Value::Float(f) => *f != 0.0,
            Value::Bool(b) => *b,
            _ => true,
        },
        // is_empty
        11 => match item {
            Value::Str(s) => s.is_empty(),
            Value::Null => true,
            Value::List(l) => l.is_empty(),
            _ => false,
        },
        // is_notempty
        12 => match item {
            Value::Str(s) => !s.is_empty(),
            Value::Null => false,
            Value::List(l) => !l.is_empty(),
            _ => true,
        },
        // is_even
        13 => matches!(item, Value::Int(x) if x % 2 == 0),
        // is_odd
        14 => matches!(item, Value::Int(x) if x % 2 != 0),
        // is_true
        15 => match item {
            Value::Bool(b) => *b,
            Value::Int(x) => *x != 0,
            Value::Float(f) => *f != 0.0,
            _ => false,
        },
        // is_false
        _ => match item {
            Value::Bool(b) => !b,
            Value::Int(x) => *x == 0,
            Value::Float(f) => *f == 0.0,
            Value::Null => true,
            _ => false,
        },
    }
}

fn to_float(item: &Value) -> Option<f64> {
    match item {
        Value::Int(x) => Some(int_to_f64(*x)),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

// ---- the operations on a list -----------------------------------------------------------------------------------------

pub fn map(items: &[Value], op: u8) -> Vec<Value> {
    items.iter().map(|item| apply_transform(item, op)).collect()
}

pub fn filter(items: &[Value], op: u8) -> Vec<Value> {
    items.iter().filter(|item| apply_filter(item, op)).cloned().collect()
}

pub fn filter_map(items: &[Value], filter_op: u8, transform_op: u8) -> Vec<Value> {
    items.iter().filter(|item| apply_filter(item, filter_op)).map(|item| apply_transform(item, transform_op)).collect()
}

/// Each item as the pair [index from 1, transformed value].
pub fn map_indexed(items: &[Value], op: u8) -> Vec<Value> {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| Value::List(vec![Value::Int(i64::try_from(i + 1).unwrap_or(i64::MAX)), apply_transform(item, op)]))
        .collect()
}

pub fn count_where(items: &[Value], op: u8) -> u32 {
    let mut n: u32 = 0;
    for item in items {
        if apply_filter(item, op) {
            n += 1;
        }
    }
    n
}

/// `stz_yielder_reduce`: op is below REDUCTIONS, checked by the caller. 0 for an empty list.
pub fn reduce(items: &[Value], op: u8) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    match op {
        0 => {
            let mut acc: f64 = 0.0;
            for v in items.iter().filter_map(to_float) {
                acc += v;
            }
            acc
        }
        1 => {
            let mut acc: f64 = 1.0;
            for v in items.iter().filter_map(to_float) {
                acc *= v;
            }
            acc
        }
        2 => {
            let mut min = f64::INFINITY;
            for v in items.iter().filter_map(to_float) {
                if v < min {
                    min = v;
                }
            }
            if min == f64::INFINITY { 0.0 } else { min }
        }
        3 => {
            let mut max = f64::NEG_INFINITY;
            for v in items.iter().filter_map(to_float) {
                if v > max {
                    max = v;
                }
            }
            if max == f64::NEG_INFINITY { 0.0 } else { max }
        }
        4 => count_to_f64(items.len()),
        5 => count_to_f64(items.iter().filter(|i| matches!(i, Value::Str(_))).count()),
        6 => count_to_f64(items.iter().filter(|i| matches!(i, Value::Int(_) | Value::Float(_))).count()),
        // concat answers its text through its own call
        7 => 0.0,
        8 => {
            if items.iter().any(|i| apply_filter(i, 15)) {
                1.0
            } else {
                0.0
            }
        }
        _ => {
            if items.iter().all(|i| apply_filter(i, 15)) {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// `stz_yielder_reduce_concat`: every item as a text, joined by the separator.
pub fn reduce_concat(items: &[Value], sep: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(sep);
        }
        match item {
            Value::Str(s) => out.extend_from_slice(s),
            Value::Int(x) => out.extend_from_slice(x.to_string().as_bytes()),
            Value::Float(f) => out.extend_from_slice(float_text(*f).as_bytes()),
            Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
            Value::Null => out.extend_from_slice(b"null"),
            Value::List(_) => out.extend_from_slice(b"[list]"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(v: &[i64]) -> Vec<Value> {
        v.iter().map(|&x| Value::Int(x)).collect()
    }

    // The test blocks of yielder.zig.
    #[test]
    fn the_test_blocks_of_yielder_zig() {
        let l = vec![Value::Int(42), Value::Str(b"hello".to_vec())];
        assert_eq!(map(&l, 0), vec![Value::Str(b"int".to_vec()), Value::Str(b"string".to_vec())]);
        assert_eq!(map(&ints(&[5, -3]), 4), ints(&[25, 9]));
        assert_eq!(filter(&ints(&[-2, 0, 3, -1, 5]), 7), ints(&[3, 5]));
        assert_eq!(reduce(&ints(&[1, 2, 3, 4, 5]), 0), 15.0);
        assert_eq!(reduce(&ints(&[2, 3, 4]), 1), 24.0);
        assert_eq!(reduce(&ints(&[7, 2, 9, 1, 5]), 2), 1.0);
        assert_eq!(reduce(&ints(&[7, 2, 9, 1, 5]), 3), 9.0);
        assert_eq!(filter_map(&ints(&[-2, 3, 0, 5]), 7, 3), ints(&[6, 10]));
        let t = vec![Value::Int(3), Value::Float(-2.5), Value::Str(b"Ab c ".to_vec()), Value::Int(0)];
        assert_eq!(map(&t, 11)[2], Value::Str(b"Ab c".to_vec()));
        assert_eq!(map(&t, 12)[2], Value::Str(b" c bA".to_vec()));
        assert_eq!(map(&t, 6)[1], Value::Int(-2));
        assert_eq!(reduce_concat(&[Value::Str(b"a".to_vec()), Value::Int(1), Value::Float(2.5)], b", "), b"a, 1, 2.5");
        assert_eq!(float_text(2f64.powi(-240)).len(), 90);
        assert_eq!(number_value(-0.0), Value::Int(0));
        assert_eq!(number_value(1e100), Value::Float(1e100));
    }
}
