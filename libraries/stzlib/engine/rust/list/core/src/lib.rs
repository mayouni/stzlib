//! stz_listcore -- the engine's list object itself (list.zig's StzList), shared by stz_list and every library that
//! takes the list handles stz_list makes (stz_yielder's handle family), so a list one library makes the other reads:
//! a handle carries its object's Rust type, and two libraries read one handle only when they know the same type, as
//! stz_valuecore serves stz_value and stz_hashmap and stz_histcore serves stz_histogram and stz_perf
//! (RUSTPORT-SHAREDOBJECT-01).
//!
//! Ported from `engine/src/list.zig` at stzlib 9f08c4dec. An item is a `stz_valuecore::Node`, the value type
//! stz_value and stz_hashmap share, so an item stz_list answers by handle is a value stz_value reads. An item keeps its
//! node: a change made through a handle to it is a change of the item, as in Zig, where the handle points into the
//! list.
//!
//! list.zig keeps a list in one of four storages -- boxed values, or dense i64, f64 or text arrays -- and its bridge
//! turns a dense list into boxed values (`ensureBoxed`) before most operations. Here the items are always value
//! nodes, and `Mode` records the storage Zig would hold, because a reader can see it (the type of a marshalled item,
//! the arithmetic of a sum, what a typed search matches). A library that reads a list's `items` directly in Zig, as
//! yielder.zig does, reads NOTHING from a dense list (its `items` is empty until it is boxed): `mode()` tells it.
//!
//! A list is behind a Mutex, since a handle is lent as a shared reference. No operation of stz_list holds a list's
//! lock while it takes another's; `nodes` and `snaps` copy and release.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use stz_valuecore::{Node, Plain, Value};

/// The storage list.zig would hold the list in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Boxed,
    Ints,
    Floats,
    Strs,
}

/// A list of values: the object a list handle holds.
pub struct List {
    items: Mutex<Vec<Node>>,
    mode: Mutex<Mode>,
}

impl List {
    pub fn new() -> List {
        List::from_nodes(Vec::new())
    }

    pub fn from_nodes(nodes: Vec<Node>) -> List {
        List { items: Mutex::new(nodes), mode: Mutex::new(Mode::Boxed) }
    }

    /// A list of new nodes holding these values.
    pub fn from_plains(values: &[Plain]) -> List {
        List::from_nodes(values.iter().map(Node::from_plain).collect())
    }

    /// A list of new nodes holding these values, stored as `mode`.
    pub fn with_mode(values: &[Plain], mode: Mode) -> List {
        let l = List::from_plains(values);
        l.set_mode(mode);
        l
    }

    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_mode(&self, m: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = m;
    }

    /// The items, locked. A poisoned lock is taken back: no operation leaves the vector half-changed when it panics.
    pub fn lock(&self) -> MutexGuard<'_, Vec<Node>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The item nodes, shared, read under the lock and released.
    pub fn nodes(&self) -> Vec<Node> {
        self.lock().clone()
    }

    /// Every item copied whole.
    pub fn snaps(&self) -> Vec<Plain> {
        self.nodes().iter().map(Node::snap).collect()
    }

    /// Each item's number as list.zig's dense arrays hold it: an int as the nearest double, a float as it is, any
    /// other item 0. Read node by node, with no item copied whole, so a numeric pass over a long list costs one lock
    /// per item and no allocation beyond the answer. The list's lock is held while each item's is taken, in that
    /// order only: no operation takes a list's lock while it holds an item's (`Node::snap` releases each node before
    /// it reads the next).
    pub fn dense_numbers(&self) -> Vec<f64> {
        self.lock()
            .iter()
            .map(|n| match &*n.lock() {
                Value::Int(i) => stz_valuecore::int_to_float(*i),
                Value::Float(f) => *f,
                _ => 0.0,
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// The item at `index` (from 0), shared.
    pub fn get(&self, index: usize) -> Option<Node> {
        self.lock().get(index).cloned()
    }

    /// The item at `index` copied whole.
    pub fn get_snap(&self, index: usize) -> Option<Plain> {
        self.get(index).map(|n| n.snap())
    }
}

impl Default for List {
    fn default() -> List {
        List::new()
    }
}

/// The list as Zig's getL and getLC resolve it: boxed (`ensureBoxed`) before the operation runs.
pub fn boxed(l: Option<&List>) -> Option<&List> {
    if let Some(x) = l {
        x.set_mode(Mode::Boxed);
    }
    l
}
