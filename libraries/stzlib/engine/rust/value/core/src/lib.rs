//! stz_valuecore -- the engine's tagged value (null, bool, int, float, text, list), shared by stz_value and
//! stz_hashmap.
//!
//! Ported from `engine/src/value.zig` at stzlib 9f08c4dec, function for function (its C ABI, which both Zig libraries
//! compile). A Zig map takes the values stz_value makes and answers values stz_value reads, so the two Rust libraries
//! take `Node` from this one crate: a handle either one stores carries the same type mark, as stz_histcore does for
//! stz_histogram and stz_perf (RUSTPORT-SHAREDOBJECT-01).
//!
//! A value is a `Node`: shared, behind a lock. The Zig bridges hand out handles that point INTO a list or a map (an
//! item `list_get` answers, a value `stz_hashmap_get` answers): a change made through such a handle is a change of
//! the item, and the Rust handle keeps that, since it shares the item's node. Where the Zig handle is a pointer into
//! memory its owner frees -- after the owner is freed, cleared or overwritten, or when the handle itself is freed --
//! the Rust handle keeps its node alive and freeing it drops one share. No operation holds two locks at once (a value
//! is copied one node at a time, see `Node::snap`), so passing a value together with one of its own items, or the same
//! value twice, cannot block.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// One value, as value.zig's StzValue holds it. A list holds its items as nodes, so a handle can name one.
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    List(Vec<Node>),
}

/// A value, shared: what a value handle holds, and what a list or a map holds for each item.
#[derive(Clone)]
pub struct Node(Arc<Mutex<Value>>);

/// A value copied whole, with no lock: what comparisons, texts and copies work on.
pub enum Plain {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    List(Vec<Plain>),
}

impl Node {
    pub fn new(v: Value) -> Node {
        Node(Arc::new(Mutex::new(v)))
    }

    /// The value, locked. A poisoned lock is taken back: a value is whole after any panic, since no operation panics
    /// half-way through a change.
    pub fn lock(&self) -> MutexGuard<'_, Value> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The value copied whole. Each node is locked alone, its items' nodes taken, and released before they are read.
    pub fn snap(&self) -> Plain {
        let items: Vec<Node> = {
            let g = self.lock();
            match &*g {
                Value::Null => return Plain::Null,
                Value::Bool(b) => return Plain::Bool(*b),
                Value::Int(n) => return Plain::Int(*n),
                Value::Float(f) => return Plain::Float(*f),
                Value::Str(s) => return Plain::Str(s.clone()),
                Value::List(items) => items.clone(),
            }
        };
        Plain::List(items.iter().map(Node::snap).collect())
    }

    /// A new value with the same content and new nodes throughout.
    pub fn from_plain(p: &Plain) -> Node {
        Node::new(match p {
            Plain::Null => Value::Null,
            Plain::Bool(b) => Value::Bool(*b),
            Plain::Int(n) => Value::Int(*n),
            Plain::Float(f) => Value::Float(*f),
            Plain::Str(s) => Value::Str(s.clone()),
            Plain::List(items) => Value::List(items.iter().map(Node::from_plain).collect()),
        })
    }

    /// value.zig's `clone`: a deep copy.
    pub fn deep_clone(&self) -> Node {
        Node::from_plain(&self.snap())
    }
}

/// Zig's `@floatFromInt` of an i64: the nearest double. The high half is below 2^31 in size and the low half below
/// 2^32, so each is a double exactly, as is the high half times 2^32; the one rounding of their sum gives the nearest
/// double to n.
pub fn int_to_float(n: i64) -> f64 {
    let hi = i32::try_from(n >> 32).expect("the high half of an i64 fits an i32");
    let lo = u32::try_from(n & 0xFFFF_FFFF).expect("the low half of an i64 fits a u32");
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A double as Zig's `{d}` writes it: the shortest digits that read back as the same double, in decimal notation;
/// `nan`, `inf`, a sign when the sign bit is set.
pub fn float_text(f: f64) -> String {
    if f.is_nan() {
        return String::from(if f.is_sign_negative() { "-nan" } else { "nan" });
    }
    if f.is_infinite() {
        return String::from(if f < 0.0 { "-inf" } else { "inf" });
    }
    format!("{f}")
}

impl Plain {
    /// value.zig's ValueType: null 0, bool 1, int 2, float 3, string 4, list 5.
    pub fn tag(&self) -> i32 {
        match self {
            Plain::Null => 0,
            Plain::Bool(_) => 1,
            Plain::Int(_) => 2,
            Plain::Float(_) => 3,
            Plain::Str(_) => 4,
            Plain::List(_) => 5,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Plain::Int(n) => Some(int_to_float(*n)),
            Plain::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// value.zig's `eql`: the same type and the same content (an int is never a float; NaN is not itself).
    pub fn eql(&self, other: &Plain) -> bool {
        match (self, other) {
            (Plain::Null, Plain::Null) => true,
            (Plain::Bool(a), Plain::Bool(b)) => a == b,
            (Plain::Int(a), Plain::Int(b)) => a == b,
            (Plain::Float(a), Plain::Float(b)) => a == b,
            (Plain::Str(a), Plain::Str(b)) => a == b,
            (Plain::List(a), Plain::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eql(y)),
            _ => false,
        }
    }

    /// value.zig's `compare`: an int and a float by their numbers; other types by their type codes; texts byte by
    /// byte, then the shorter first; lists item by item, then the shorter first.
    pub fn compare(&self, other: &Plain) -> i32 {
        let (ta, tb) = (self.tag(), other.tag());
        if ta != tb {
            if let (Some(x), Some(y)) = (self.number(), other.number()) {
                return order_f64(x, y);
            }
            return ta - tb;
        }
        match (self, other) {
            (Plain::Bool(a), Plain::Bool(b)) => i32::from(*a) - i32::from(*b),
            (Plain::Int(a), Plain::Int(b)) => match a.cmp(b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            },
            (Plain::Float(a), Plain::Float(b)) => order_f64(*a, *b),
            (Plain::Str(a), Plain::Str(b)) => match a.cmp(b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            },
            (Plain::List(a), Plain::List(b)) => {
                for (x, y) in a.iter().zip(b) {
                    let c = x.compare(y);
                    if c != 0 {
                        return c;
                    }
                }
                match a.len().cmp(&b.len()) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                }
            }
            // two nulls, and no other pair: the type codes are equal here
            _ => 0,
        }
    }

    /// value.zig's `writeToStream`: NULL, TRUE, FALSE, the number, the text as it is; a list in brackets, its items
    /// joined by ", ", a text item in double quotes.
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            Plain::Null => out.extend_from_slice(b"NULL"),
            Plain::Bool(b) => out.extend_from_slice(if *b { b"TRUE" } else { b"FALSE" }),
            Plain::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Plain::Float(f) => out.extend_from_slice(float_text(*f).as_bytes()),
            Plain::Str(s) => out.extend_from_slice(s),
            Plain::List(items) => {
                out.push(b'[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.extend_from_slice(b", ");
                    }
                    if let Plain::Str(_) = item {
                        out.push(b'"');
                        item.write(out);
                        out.push(b'"');
                    } else {
                        item.write(out);
                    }
                }
                out.push(b']');
            }
        }
    }
}

fn order_f64(x: f64, y: f64) -> i32 {
    if x < y {
        return -1;
    }
    if x > y {
        return 1;
    }
    0
}

/// A stable merge sort by `compare`: an item moves before another only when it compares below it, so equal items keep
/// their order, as Zig's std.mem.sort (a stable block sort) keeps it. For a consistent order the two give the one
/// stable result; the sort never stops on an inconsistent one (NaN), where the standard library's sort may.
fn sort_stable(mut items: Vec<(Plain, Node)>) -> Vec<(Plain, Node)> {
    if items.len() <= 1 {
        return items;
    }
    let right = items.split_off(items.len() / 2);
    let mut l = sort_stable(items).into_iter().peekable();
    let mut r = sort_stable(right).into_iter().peekable();
    let mut out = Vec::new();
    loop {
        let take_right = match (l.peek(), r.peek()) {
            (Some(a), Some(b)) => b.0.compare(&a.0) < 0,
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

// ---- value.zig's C ABI: constructors ---------------------------------------------------------------------------------------

pub fn new_null() -> Node {
    Node::new(Value::Null)
}

pub fn new_bool(b: i32) -> Node {
    Node::new(Value::Bool(b != 0))
}

pub fn new_int(n: i64) -> Node {
    Node::new(Value::Int(n))
}

pub fn new_float(f: f64) -> Node {
    Node::new(Value::Float(f))
}

pub fn new_string(s: &[u8]) -> Node {
    Node::new(Value::Str(s.to_vec()))
}

pub fn new_list() -> Node {
    Node::new(Value::List(Vec::new()))
}

// ---- type queries and getters (None is the null handle) ---------------------------------------------------------------------

pub fn type_code(v: Option<&Node>) -> i32 {
    match v {
        None => -1,
        Some(n) => match &*n.lock() {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Int(_) => 2,
            Value::Float(_) => 3,
            Value::Str(_) => 4,
            Value::List(_) => 5,
        },
    }
}

pub fn is_null(v: Option<&Node>) -> i32 {
    match v {
        None => 1,
        Some(n) => i32::from(matches!(&*n.lock(), Value::Null)),
    }
}

pub fn get_bool(v: Option<&Node>) -> i32 {
    match v {
        Some(n) => match &*n.lock() {
            Value::Bool(b) => i32::from(*b),
            _ => 0,
        },
        None => 0,
    }
}

/// An int as it is; a float's integer part (Zig's @intFromFloat, which stops the host when the part does not fit an
/// i64 -- refused here); a bool as 1 or 0; anything else 0.
pub fn get_int(v: Option<&Node>) -> Result<i64, String> {
    let Some(n) = v else {
        return Ok(0);
    };
    match &*n.lock() {
        Value::Int(i) => Ok(*i),
        Value::Float(f) => stz_seam::exact_i64(f.trunc())
            .ok_or_else(|| format!("the value is the float {}, whose integer part no 64-bit integer holds", float_text(*f))),
        Value::Bool(b) => Ok(i64::from(*b)),
        _ => Ok(0),
    }
}

pub fn get_float(v: Option<&Node>) -> f64 {
    match v {
        Some(n) => match &*n.lock() {
            Value::Float(f) => *f,
            Value::Int(i) => int_to_float(*i),
            _ => 0.0,
        },
        None => 0.0,
    }
}

/// A text value's bytes, whole; nothing for any other value.
pub fn get_string(v: Option<&Node>) -> Vec<u8> {
    match v {
        Some(n) => match &*n.lock() {
            Value::Str(s) => s.clone(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    }
}

pub fn type_name(v: Option<&Node>) -> &'static str {
    match type_code(v) {
        0 => "null",
        1 => "bool",
        2 => "int",
        3 => "float",
        4 => "string",
        5 => "list",
        _ => "unknown",
    }
}

// ---- lists (indexes from 0, as the C ABI counts) ------------------------------------------------------------------------

pub fn list_len(v: Option<&Node>) -> usize {
    match v {
        Some(n) => match &*n.lock() {
            Value::List(items) => items.len(),
            _ => 0,
        },
        None => 0,
    }
}

/// The item itself, shared: a change made through it is a change of the list's item.
pub fn list_get(v: Option<&Node>, index: usize) -> Option<Node> {
    match &*v?.lock() {
        Value::List(items) => items.get(index).cloned(),
        _ => None,
    }
}

/// Appends a copy of `item`, as value.zig appends its clone.
pub fn list_append(v: Option<&Node>, item: Option<&Node>) -> i32 {
    let (Some(v), Some(item)) = (v, item) else {
        return -1;
    };
    let copy = item.deep_clone();
    match &mut *v.lock() {
        Value::List(items) => {
            items.push(copy);
            0
        }
        _ => -1,
    }
}

pub fn list_set(v: Option<&Node>, index: usize, item: Option<&Node>) -> i32 {
    let (Some(v), Some(item)) = (v, item) else {
        return -1;
    };
    let copy = item.deep_clone();
    match &mut *v.lock() {
        Value::List(items) if index < items.len() => {
            items[index] = copy;
            0
        }
        _ => -1,
    }
}

pub fn list_remove(v: Option<&Node>, index: usize) -> i32 {
    let Some(v) = v else {
        return -1;
    };
    match &mut *v.lock() {
        Value::List(items) if index < items.len() => {
            items.remove(index);
            0
        }
        _ => -1,
    }
}

pub fn list_insert(v: Option<&Node>, index: usize, item: Option<&Node>) -> i32 {
    let (Some(v), Some(item)) = (v, item) else {
        return -1;
    };
    let copy = item.deep_clone();
    match &mut *v.lock() {
        Value::List(items) if index <= items.len() => {
            items.insert(index, copy);
            0
        }
        _ => -1,
    }
}

// ---- comparison, copy, text ----------------------------------------------------------------------------------------------

pub fn equals(a: Option<&Node>, b: Option<&Node>) -> i32 {
    match (a, b) {
        (None, None) => 1,
        (None, Some(_)) | (Some(_), None) => 0,
        (Some(x), Some(y)) => i32::from(x.snap().eql(&y.snap())),
    }
}

pub fn compare(a: Option<&Node>, b: Option<&Node>) -> i32 {
    match (a, b) {
        (None, None) => 0,
        (None, Some(_)) => -1,
        (Some(_), None) => 1,
        (Some(x), Some(y)) => x.snap().compare(&y.snap()),
    }
}

pub fn clone(v: Option<&Node>) -> Option<Node> {
    v.map(Node::deep_clone)
}

/// value.zig's `toString`, whole (its bridge writes into 8,192 bytes and answers nothing when the text is longer).
pub fn to_string(v: Option<&Node>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(n) = v {
        n.snap().write(&mut out);
    }
    out
}

// ---- list search and bulk operations --------------------------------------------------------------------------------------

/// The index of the first item equal to `item`, or -1.
pub fn list_find(v: Option<&Node>, item: Option<&Node>) -> i64 {
    let (Some(v), Some(item)) = (v, item) else {
        return -1;
    };
    let items: Vec<Node> = match &*v.lock() {
        Value::List(items) => items.clone(),
        _ => return -1,
    };
    let needle = item.snap();
    for (i, it) in items.iter().enumerate() {
        if it.snap().eql(&needle) {
            return i64::try_from(i).expect("a list index fits an i64");
        }
    }
    -1
}

pub fn list_contains(v: Option<&Node>, item: Option<&Node>) -> i32 {
    i32::from(list_find(v, item) >= 0)
}

pub fn list_reverse(v: Option<&Node>) -> i32 {
    let Some(v) = v else {
        return -1;
    };
    match &mut *v.lock() {
        Value::List(items) => {
            items.reverse();
            0
        }
        _ => -1,
    }
}

/// Sorts the items by `compare`, stably; the items keep their nodes, so a handle to one still names it.
pub fn list_sort(v: Option<&Node>) -> i32 {
    let Some(v) = v else {
        return -1;
    };
    let items: Vec<Node> = match &*v.lock() {
        Value::List(items) if items.len() <= 1 => return 0,
        Value::List(items) => items.clone(),
        _ => return -1,
    };
    let sorted = sort_stable(items.into_iter().map(|n| (n.snap(), n)).collect());
    if let Value::List(items) = &mut *v.lock() {
        *items = sorted.into_iter().map(|(_, n)| n).collect();
    }
    0
}

pub fn list_clear(v: Option<&Node>) -> i32 {
    let Some(v) = v else {
        return -1;
    };
    match &mut *v.lock() {
        Value::List(items) => {
            items.clear();
            0
        }
        _ => -1,
    }
}

// ---- the test blocks of value.zig, the same values ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        let n = new_null();
        assert_eq!(0, type_code(Some(&n)));
        assert_eq!(1, is_null(Some(&n)));
        assert_eq!(1, get_bool(Some(&new_bool(1))));
        assert_eq!(0, equals(Some(&new_bool(1)), Some(&new_bool(0))));
        assert_eq!(Ok(42), get_int(Some(&new_int(42))));
        assert_eq!(7.0, get_float(Some(&new_int(7))));
        assert_eq!(Ok(9), get_int(Some(&new_float(9.0))));
        assert_eq!(Ok(-2), get_int(Some(&new_float(-2.7))));
        assert!(get_int(Some(&new_float(1e300))).is_err());
        assert_eq!(0, equals(Some(&new_int(5)), Some(&new_float(5.0))));
        assert!(compare(Some(&new_int(3)), Some(&new_int(7))) < 0);
        assert!(compare(Some(&new_string(b"apple")), Some(&new_string(b"banana"))) < 0);
        assert_eq!(b"42".to_vec(), to_string(Some(&new_int(42))));
        assert_eq!(b"NULL".to_vec(), to_string(Some(&n)));
        assert_eq!("int", type_name(Some(&new_int(0))));
        assert_eq!(-1, type_code(None));
        assert_eq!(1, is_null(None));
    }

    #[test]
    fn lists() {
        let l = new_list();
        for n in [5, 3, 8, 1, 4] {
            assert_eq!(0, list_append(Some(&l), Some(&new_int(n))));
        }
        assert_eq!(0, list_sort(Some(&l)));
        assert_eq!(b"[1, 3, 4, 5, 8]".to_vec(), to_string(Some(&l)));
        assert_eq!(0, list_reverse(Some(&l)));
        assert_eq!(b"[8, 5, 4, 3, 1]".to_vec(), to_string(Some(&l)));
        assert_eq!(2, list_find(Some(&l), Some(&new_int(4))));
        // a list appended to itself gets a copy of itself
        assert_eq!(0, list_append(Some(&l), Some(&l)));
        assert_eq!(b"[8, 5, 4, 3, 1, [8, 5, 4, 3, 1]]".to_vec(), to_string(Some(&l)));
        // an item handle shares the item
        let inner = list_get(Some(&l), 5).expect("the sixth item");
        assert_eq!(0, list_append(Some(&inner), Some(&new_string(b"x"))));
        assert_eq!(6, list_len(Some(&inner)));
        assert_eq!(b"[8, 5, 4, 3, 1, [8, 5, 4, 3, 1, \"x\"]]".to_vec(), to_string(Some(&l)));
        assert_eq!(1, equals(Some(&l), Some(&l)));
        assert_eq!(0, list_clear(Some(&l)));
        assert_eq!(6, list_len(Some(&inner)));
    }

    #[test]
    fn floats_as_zig_writes_them() {
        assert_eq!("3.14", float_text(3.14));
        assert_eq!("5", float_text(5.0));
        assert_eq!("0.0000001", float_text(1e-7));
        assert_eq!("nan", float_text(f64::NAN));
        assert_eq!("-inf", float_text(f64::NEG_INFINITY));
        assert_eq!(9_007_199_254_740_992.0, int_to_float(9_007_199_254_740_993));
        assert_eq!(-9_223_372_036_854_775_808.0, int_to_float(i64::MIN));
    }
}
