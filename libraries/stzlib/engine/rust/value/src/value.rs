//! The value group's bridge, ported from `engine/src/ring_bridge_value.zig` at stzlib 9f08c4dec. The values
//! themselves are stz_valuecore's (value.zig), so a value this library makes is one stz_hashmap reads.
//!
//! What the bridge adds to value.zig's C ABI: list indexes count from 1, and an index of 0 is read as 1 (`if (idx >
//! 0) idx - 1 else 0`), as the Zig bridge reads it; `list_find` answers a position from 1, or 0. The null handle (0, or
//! Haro's empty value) is a null value pointer, and each function answers what value.zig answers for one.

use stz_valuecore as core;

/// The object a value handle holds, in either library.
pub use stz_valuecore::Node;

fn from_one(index: usize) -> usize {
    if index > 0 { index - 1 } else { 0 }
}

pub fn new_null() -> Node {
    core::new_null()
}

pub fn new_bool(b: i32) -> Node {
    core::new_bool(b)
}

pub fn new_int(n: i64) -> Node {
    core::new_int(n)
}

pub fn new_float(f: f64) -> Node {
    core::new_float(f)
}

pub fn new_string(s: &[u8]) -> Node {
    core::new_string(s)
}

pub fn new_list() -> Node {
    core::new_list()
}

/// The handle released; the value is dropped with it, unless a list or a map shares it.
pub fn free(v: Option<Node>) {
    drop(v);
}

pub fn type_code(v: Option<&Node>) -> i32 {
    core::type_code(v)
}

pub fn is_null(v: Option<&Node>) -> i32 {
    core::is_null(v)
}

pub fn type_name(v: Option<&Node>) -> String {
    String::from(core::type_name(v))
}

pub fn get_bool(v: Option<&Node>) -> i32 {
    core::get_bool(v)
}

pub fn get_int(v: Option<&Node>) -> Result<i64, String> {
    core::get_int(v)
}

pub fn get_float(v: Option<&Node>) -> f64 {
    core::get_float(v)
}

pub fn get_string(v: Option<&Node>) -> Vec<u8> {
    core::get_string(v)
}

pub fn list_len(v: Option<&Node>) -> usize {
    core::list_len(v)
}

pub fn list_get(v: Option<&Node>, index: usize) -> Option<Node> {
    core::list_get(v, from_one(index))
}

pub fn list_append(v: Option<&Node>, item: Option<&Node>) -> i32 {
    core::list_append(v, item)
}

pub fn list_set(v: Option<&Node>, index: usize, item: Option<&Node>) -> i32 {
    core::list_set(v, from_one(index), item)
}

pub fn list_remove(v: Option<&Node>, index: usize) -> i32 {
    core::list_remove(v, from_one(index))
}

pub fn list_insert(v: Option<&Node>, index: usize, item: Option<&Node>) -> i32 {
    core::list_insert(v, from_one(index), item)
}

/// The position of the first equal item, from 1, or 0.
pub fn list_find(v: Option<&Node>, item: Option<&Node>) -> i64 {
    let i = core::list_find(v, item);
    if i >= 0 { i + 1 } else { 0 }
}

pub fn list_contains(v: Option<&Node>, item: Option<&Node>) -> i32 {
    core::list_contains(v, item)
}

pub fn list_reverse(v: Option<&Node>) -> i32 {
    core::list_reverse(v)
}

pub fn list_sort(v: Option<&Node>) -> i32 {
    core::list_sort(v)
}

pub fn list_clear(v: Option<&Node>) -> i32 {
    core::list_clear(v)
}

pub fn equals(a: Option<&Node>, b: Option<&Node>) -> i32 {
    core::equals(a, b)
}

pub fn compare(a: Option<&Node>, b: Option<&Node>) -> i32 {
    core::compare(a, b)
}

pub fn clone(v: Option<&Node>) -> Option<Node> {
    core::clone(v)
}

pub fn to_string(v: Option<&Node>) -> Vec<u8> {
    core::to_string(v)
}
