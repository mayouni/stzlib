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

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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
    /// The numbers of a dense list, read once and kept until the items or the mode change (see `dense_numbers`).
    numbers: Mutex<Option<Arc<Vec<f64>>>>,
}

impl List {
    pub fn new() -> List {
        List::from_nodes(Vec::new())
    }

    pub fn from_nodes(nodes: Vec<Node>) -> List {
        List { items: Mutex::new(nodes), mode: Mutex::new(Mode::Boxed), numbers: Mutex::new(None) }
    }

    fn numbers_slot(&self) -> MutexGuard<'_, Option<Arc<Vec<f64>>>> {
        self.numbers.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// A dense list of numbers made in one pass: its nodes, its storage (Ints or Floats), and the numbers
    /// `dense_numbers` would read from those nodes, kept from the start. The caller gives the numbers each node holds
    /// (an int as the nearest double), so the kept numbers are what a first `dense_numbers` would have computed.
    pub fn dense(nodes: Vec<Node>, mode: Mode, numbers: Vec<f64>) -> List {
        debug_assert!(mode == Mode::Ints || mode == Mode::Floats);
        debug_assert_eq!(nodes.len(), numbers.len());
        List { items: Mutex::new(nodes), mode: Mutex::new(mode), numbers: Mutex::new(Some(Arc::new(numbers))) }
    }

    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_mode(&self, m: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = m;
        *self.numbers_slot() = None;
    }

    fn items_locked(&self) -> MutexGuard<'_, Vec<Node>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The items, locked. A poisoned lock is taken back: no operation leaves the vector half-changed when it panics.
    /// Whoever takes the items may change them, so the kept numbers are dropped, under the same lock.
    pub fn lock(&self) -> MutexGuard<'_, Vec<Node>> {
        let items = self.items_locked();
        *self.numbers_slot() = None;
        items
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
    /// per item. The list's lock is held while each item's is taken, in that order only: no operation takes a list's
    /// lock while it holds an item's (`Node::snap` releases each node before it reads the next).
    ///
    /// The numbers are kept and answered again until the list changes. That holds because a list is dense only as
    /// `with_mode` made it, of new nodes, and every way to reach one item -- a getter, a replace in place -- boxes the
    /// list first (`boxed`, as Zig's getL does), which drops them; every other change goes through `lock`, which drops
    /// them too. Zig keeps a dense list as one array of numbers, which is what a second pass reads here.
    pub fn dense_numbers(&self) -> Arc<Vec<f64>> {
        let items = self.items_locked();
        let mut slot = self.numbers_slot();
        if let Some(kept) = slot.as_ref() {
            return Arc::clone(kept);
        }
        let numbers: Arc<Vec<f64>> = Arc::new(
            items
                .iter()
                .map(|n| match &*n.lock() {
                    Value::Int(i) => stz_valuecore::int_to_float(*i),
                    Value::Float(f) => *f,
                    _ => 0.0,
                })
                .collect(),
        );
        *slot = Some(Arc::clone(&numbers));
        numbers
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(v: &[i64]) -> List {
        let p: Vec<Plain> = v.iter().map(|&n| Plain::Int(n)).collect();
        List::with_mode(&p, Mode::Ints)
    }

    #[test]
    fn kept_numbers_follow_every_change() {
        let l = ints(&[1, 2, 3]);
        assert_eq!(*l.dense_numbers(), vec![1.0, 2.0, 3.0]);
        // read twice, the same vector is answered
        assert!(Arc::ptr_eq(&l.dense_numbers(), &l.dense_numbers()));
        // a change through the items
        l.lock().push(Node::new(Value::Int(4)));
        assert_eq!(*l.dense_numbers(), vec![1.0, 2.0, 3.0, 4.0]);
        // an item reached alone boxes the list first, and is then changed in place
        let item = boxed(Some(&l)).and_then(|x| x.get(0)).expect("an item");
        *item.lock() = Value::Int(10);
        l.set_mode(Mode::Ints);
        assert_eq!(*l.dense_numbers(), vec![10.0, 2.0, 3.0, 4.0]);
    }
}
