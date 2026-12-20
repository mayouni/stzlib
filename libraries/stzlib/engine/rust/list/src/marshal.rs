//! A Haro list into an engine list and back: ring_bridge_list.zig's marshalRingList and marshalRingListToValue (Haro
//! to engine) and appendValueToRing (engine to Haro), at stzlib 9f08c4dec, read and written through the host's list
//! callbacks (haro vm/src/native.zig, HostApi), the only way Haro lets an engine see or make a list.
//!
//! A number arrives as Haro's double for it (list_num); it becomes an int when a whole number an i64 holds, a float
//! otherwise. marshalRingList starts the engine list in dense int storage and, as list.zig's appends do, turns it to
//! dense floats at the first fraction -- so every number before it in that run becomes a FLOAT -- to dense texts when
//! the first item is a text, and to boxed values at the first item of another kind; that is reproduced here, item
//! types and the resulting storage `Mode` both. An object becomes null, as Zig's object test makes it.

use std::ffi::c_void;
use stz_seam::{HostApi, TAG_INT, TAG_LIST, TAG_NUM, TAG_OBJ, TAG_STR};

use crate::list::{List, Mode, Plain};
use stz_valuecore as core;

/// A borrowed Haro list, read through the host.
pub struct HaroList<'h> {
    h: &'h HostApi,
    list: *mut c_void,
}

impl<'h> HaroList<'h> {
    /// # Safety
    /// `list` is a list Haro lent to the running call (an argument, or an item of one).
    pub unsafe fn new(h: &'h HostApi, list: *mut c_void) -> HaroList<'h> {
        HaroList { h, list }
    }

    pub fn len(&self) -> u32 {
        // SAFETY: list_len is Haro's; the list is lent for the call.
        unsafe { (self.h.list_len)(self.list) }
    }

    /// The tag of item `i` (from 1).
    pub fn tag(&self, i: u32) -> u32 {
        // SAFETY: as in `len`; i is inside the list.
        unsafe { (self.h.list_tag)(self.list, i) }
    }

    pub fn num(&self, i: u32) -> f64 {
        // SAFETY: as in `len`.
        unsafe { (self.h.list_num)(self.list, i) }
    }

    pub fn text(&self, i: u32) -> Vec<u8> {
        let mut n: u32 = 0;
        // SAFETY: as in `len`; list_str writes the length into `n` and answers that many bytes, lent for the call.
        let p = unsafe { (self.h.list_str)(self.list, i, &mut n) };
        if p.is_null() || n == 0 {
            return Vec::new();
        }
        let len = usize::try_from(n).expect("a u32 fits a usize");
        // SAFETY: p points to `len` bytes Haro lends for the call.
        unsafe { std::slice::from_raw_parts(p, len) }.to_vec()
    }

    pub fn sub(&self, i: u32) -> Option<HaroList<'h>> {
        // SAFETY: as in `len`; a list item is a list Haro lends for the call.
        let p = unsafe { (self.h.list_list)(self.list, i) };
        if p.is_null() { None } else { Some(HaroList { h: self.h, list: p }) }
    }
}

/// A number as marshalRingList reads it: an int when it is a whole number an i64 holds, else a float. (Zig's
/// @intFromFloat stops the host on NaN, an infinity or a whole number past the i64 range; here they are floats.)
fn number(num: f64) -> Plain {
    match stz_seam::exact_i64(num) {
        Some(n) if core::int_to_float(n) == num => Plain::Int(n),
        _ => Plain::Float(num),
    }
}

/// marshalRingListToValue: a nested list, each item by its own kind.
fn to_value(l: &HaroList) -> Plain {
    let mut out = Vec::new();
    for i in 1..=l.len() {
        match l.tag(i) {
            TAG_INT | TAG_NUM => out.push(number(l.num(i))),
            TAG_STR => out.push(Plain::Str(l.text(i))),
            TAG_LIST => {
                if let Some(sub) = l.sub(i) {
                    out.push(to_value(&sub));
                }
            }
            TAG_OBJ => out.push(Plain::Null),
            _ => {}
        }
    }
    Plain::List(out)
}

/// marshalRingList: the items, and the storage list.zig ends in.
pub fn from_haro(l: &HaroList) -> (Vec<Plain>, Mode) {
    let n = l.len();
    if n == 0 {
        return (Vec::new(), Mode::Boxed);
    }
    let mut items: Vec<Plain> = Vec::new();
    let mut mode = Mode::Ints;
    for i in 1..=n {
        match l.tag(i) {
            TAG_INT | TAG_NUM => match number(l.num(i)) {
                Plain::Int(v) => {
                    // append_int: a dense float list stores it as a float
                    if mode == Mode::Floats {
                        items.push(Plain::Float(core::int_to_float(v)));
                    } else {
                        if mode == Mode::Strs {
                            mode = Mode::Boxed;
                        }
                        items.push(Plain::Int(v));
                    }
                }
                other => {
                    // append_float: a dense int list becomes dense floats, its ints floats
                    if mode == Mode::Ints {
                        for it in items.iter_mut() {
                            if let Plain::Int(v) = it {
                                *it = Plain::Float(core::int_to_float(*v));
                            }
                        }
                        mode = Mode::Floats;
                    } else if mode == Mode::Strs {
                        mode = Mode::Boxed;
                    }
                    items.push(other);
                }
            },
            TAG_STR => {
                // append_string: the first item a text makes the list dense texts; else boxed
                if mode == Mode::Ints && items.is_empty() {
                    mode = Mode::Strs;
                } else if mode != Mode::Strs {
                    mode = Mode::Boxed;
                }
                items.push(Plain::Str(l.text(i)));
            }
            TAG_LIST => {
                if let Some(sub) = l.sub(i) {
                    mode = Mode::Boxed;
                    items.push(to_value(&sub));
                }
            }
            TAG_OBJ => {
                mode = Mode::Boxed;
                items.push(Plain::Null);
            }
            _ => {}
        }
    }
    (items, mode)
}

/// The engine list a Haro list marshals into.
///
/// A list of numbers only, the common case, is made in one pass: no intermediate copy of the items, the nodes sized
/// once, and the numbers kept for the first numeric pass. It ends as `from_haro` would: dense ints while every number
/// is whole, else dense floats with every item a float. Measured on a million whole numbers, 2026-12-20: 0.11 s
/// through `from_haro` and `with_mode`, against 0.03 s for the Zig (RUST-LISTMARSHAL-SPEED-01).
pub fn list_from_haro(l: &HaroList) -> List {
    let n = l.len();
    if n > 0 && (1..=n).all(|i| matches!(l.tag(i), TAG_INT | TAG_NUM)) {
        let len = usize::try_from(n).expect("a u32 fits a usize");
        let nums: Vec<f64> = (1..=n).map(|i| l.num(i)).collect();
        let ints: Option<Vec<i64>> = nums
            .iter()
            .map(|&x| match number(x) {
                Plain::Int(v) => Some(v),
                _ => None,
            })
            .collect();
        let mut nodes: Vec<core::Node> = Vec::with_capacity(len);
        return match ints {
            Some(ints) => {
                nodes.extend(ints.into_iter().map(|v| core::Node::new(core::Value::Int(v))));
                List::dense(nodes, Mode::Ints, nums)
            }
            None => {
                nodes.extend(nums.iter().map(|&x| core::Node::new(core::Value::Float(x))));
                List::dense(nodes, Mode::Floats, nums)
            }
        };
    }
    let (items, mode) = from_haro(l);
    List::with_mode(&items, mode)
}

/// A new Haro list being built; it holds one reference until it is pushed into a parent or placed in `out`.
pub struct NewList<'h> {
    h: &'h HostApi,
    pub list: *mut c_void,
}

impl<'h> NewList<'h> {
    pub fn new(h: &'h HostApi) -> Option<NewList<'h>> {
        // SAFETY: list_new is Haro's; the list it answers holds one reference on the engine's behalf.
        let list = unsafe { (h.list_new)() };
        if list.is_null() { None } else { Some(NewList { h, list }) }
    }

    pub fn push_num(&self, x: f64) {
        // SAFETY: list_push_num is Haro's, given a list this native made.
        unsafe { (self.h.list_push_num)(self.list, x) };
    }

    pub fn push_text(&self, s: &[u8]) {
        let n = u32::try_from(s.len()).expect("a text Haro holds is shorter than 4 GiB");
        // SAFETY: list_push_str is Haro's; it copies the `n` bytes at s.
        unsafe { (self.h.list_push_str)(self.list, s.as_ptr(), n) };
    }

    /// Pushes `child` into this list: its reference passes to the parent.
    pub fn push_list(&self, child: NewList) {
        // SAFETY: list_push_list is Haro's; it takes the child's one reference, and the child is not touched after.
        unsafe { (self.h.list_push_list)(self.list, child.list) };
    }

    /// appendValueToRing: a number as a double (an int by @floatFromInt, a bool as 1 or 0), a text as it is, null as
    /// an empty text, a list as a nested list.
    pub fn push_value(&self, v: &Plain) {
        match v {
            Plain::Int(n) => self.push_num(core::int_to_float(*n)),
            Plain::Float(f) => self.push_num(*f),
            Plain::Bool(b) => self.push_num(if *b { 1.0 } else { 0.0 }),
            Plain::Str(s) => self.push_text(s),
            Plain::Null => self.push_text(b""),
            Plain::List(items) => {
                if let Some(sub) = NewList::new(self.h) {
                    for item in items {
                        sub.push_value(item);
                    }
                    self.push_list(sub);
                }
            }
        }
    }
}
