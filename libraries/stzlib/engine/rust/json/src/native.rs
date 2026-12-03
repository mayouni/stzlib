//! The one native of the group written by hand: `stzenginejsonparsetolist` answers a LIST, and stz_seam answers
//! numbers, texts and handles only. Its argument is read through `stz_seam::call` like a generated native's -- the
//! count is checked, a refusal names the native -- and the list is built after, through the host's own list callbacks,
//! the only way Haro lets an engine make one (haro vm/src/native.zig, HostApi: a list from list_new holds one
//! reference; list_push_list hands it to the parent, after which the inner list is not touched; the list placed in
//! `out` hands its reference to the VM).
//!
//! THE SHAPE, as ring_bridge_json.zig's JsonParseToList: the document's top level is the answer -- an object as its
//! list of [key, value] pairs, an array as its items, a lone scalar as a list of one -- and below it an object is a
//! list of pairs, an array a list, a string a text, true and false 1 and 0, null the empty text. Invalid JSON, and the
//! empty text, answer the empty list.
//!
//! HOW A NUMBER CROSSES (the one difference from the Zig bridge, which hands every number over as a double): an
//! integer within +/-(2^53 - 1), the range Haro holds an integer in exactly, as that number; an integer past it, and a
//! number neither an i64 nor a finite f64 holds, as its decimal digits, a text (the Zig rounds the first to the
//! nearest double); a number written with a point or an exponent as the double it parses to, which Haro keeps as an
//! integer when it is whole and below 2^53.
//!
//! The tree is walked with a stack of its own, children in order, so a deep document builds no deep recursion here.
//!
//! When the seam gains list answers, this native becomes a declaration in seam.decl and this file goes.

use crate::json::{self, Doc, Node};
use std::ffi::c_int;
use stz_seam::{Answer, HostApi, RppList, RppVal, TAG_LIST, call, host};

/// 2^53 - 1: every integer of magnitude up to it is a double exactly, and Haro holds it as an integer.
const EXACT: i64 = 9_007_199_254_740_991;

/// A list being filled: a container's own list with the next member to add, or a [key, value] pair waiting for its
/// value (a container still being built) before it goes into its object's list.
enum Build {
    Container { list: RppList, node: usize, next: usize },
    Pair(RppList),
}

/// # Safety
/// `list` is a list this call made with the host's list_new and has not handed on.
unsafe fn push_text(h: &HostApi, list: RppList, s: &[u8]) {
    // a text inside a document Haro handed over is shorter than the document, which is at most u32::MAX bytes
    let Ok(n) = u32::try_from(s.len()) else { return };
    // SAFETY: list_push_str is Haro's; it copies n bytes at s.
    unsafe { (h.list_push_str)(list, s.as_ptr(), n) };
}

/// # Safety
/// As `push_text`.
unsafe fn push_number(h: &HostApi, list: RppList, x: f64) {
    // SAFETY: list_push_num is Haro's.
    unsafe { (h.list_push_num)(list, x) };
}

/// Adds a scalar node to `list`; answers false, adding nothing, for a container.
///
/// # Safety
/// As `push_text`.
unsafe fn push_scalar(h: &HostApi, list: RppList, n: &Node) -> bool {
    // SAFETY: as this function's contract says, for every push below.
    unsafe {
        match n {
            Node::Null => push_text(h, list, b""),
            Node::Bool(b) => push_number(h, list, if *b { 1.0 } else { 0.0 }),
            Node::Integer(i) => {
                if (-EXACT..=EXACT).contains(i) {
                    // exact: an integer of magnitude below 2^53 is a double exactly (checked just above)
                    push_number(h, list, *i as f64);
                } else {
                    push_text(h, list, i.to_string().as_bytes());
                }
            }
            Node::Float(f) => push_number(h, list, *f),
            Node::NumberString(s) | Node::Str(s) => push_text(h, list, s),
            Node::Array(_) | Node::Object(_) => return false,
        }
    }
    true
}

/// The next member of a container: an array item (no key) or an object member (its key), as a node index.
fn member(d: &Doc, node: usize, next: usize) -> Option<(Option<&[u8]>, usize)> {
    match d.node(node) {
        Node::Array(items) => items.get(next).map(|&c| (None, c)),
        Node::Object(o) => o.entries().get(next).map(|(k, c)| (Some(k.as_slice()), *c)),
        _ => None,
    }
}

/// Fills `out`, the answer's list, with the document's top level.
///
/// # Safety
/// `out` is a list this call made with the host's list_new and has not handed on.
unsafe fn fill(h: &HostApi, out: RppList, d: &Doc) {
    let root = d.root_index();
    let mut stack: Vec<Build> = Vec::new();
    // SAFETY: out is as this function's contract says; every list below is made here by list_new and handed on once.
    unsafe {
        match d.root() {
            Node::Array(_) | Node::Object(_) => stack.push(Build::Container { list: out, node: root, next: 0 }),
            n => {
                push_scalar(h, out, n);
                return;
            }
        }
        while let Some(top) = stack.last_mut() {
            let Build::Container { list, node, next } = top else {
                // a pair is never on top: it is finished together with the container above it
                stack.pop();
                continue;
            };
            let (list, node) = (*list, *node);
            let m = member(d, node, *next);
            *next += 1;
            match m {
                Some((key, child)) => {
                    // an object member becomes a [key, value] pair in the object's list
                    let target = match key {
                        Some(k) => {
                            let pair = (h.list_new)();
                            if pair.is_null() {
                                continue;
                            }
                            push_text(h, pair, k);
                            Some(pair)
                        }
                        None => None,
                    };
                    let into = target.unwrap_or(list);
                    if push_scalar(h, into, d.node(child)) {
                        if let Some(pair) = target {
                            (h.list_push_list)(list, pair);
                        }
                        continue;
                    }
                    let sub = (h.list_new)();
                    if sub.is_null() {
                        if let Some(pair) = target {
                            (h.list_push_list)(list, pair);
                        }
                        continue;
                    }
                    if let Some(pair) = target {
                        stack.push(Build::Pair(pair));
                    }
                    stack.push(Build::Container { list: sub, node: child, next: 0 });
                }
                None => {
                    // this container is complete: it goes into its pair, or its parent's list
                    stack.pop();
                    match stack.last() {
                        None => {} // the top level: `out` itself
                        Some(Build::Pair(pair)) => {
                            let pair = *pair;
                            (h.list_push_list)(pair, list);
                            stack.pop();
                            if let Some(Build::Container { list: parent, .. }) = stack.last() {
                                (h.list_push_list)(*parent, pair);
                            }
                        }
                        Some(Build::Container { list: parent, .. }) => (h.list_push_list)(*parent, list),
                    }
                }
            }
        }
    }
}

/// Writes the answer's list into `out`, which holds a finished answer; leaves it as it is when the host cannot make a
/// list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, doc: Option<&Doc>) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    if let Some(d) = doc {
        // SAFETY: list was made just above and is not handed on before `out` takes it.
        unsafe { fill(h, list, d) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// parsetolist(text): the document as Haro lists, in one crossing.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn parse_to_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut doc: Option<Doc> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginejsonparsetolist", args, argc, out, |a| {
            a.expect(1)?;
            let text = a.bytes(1)?;
            if !text.is_empty() {
                doc = json::parse_doc(text).ok();
            }
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, doc.as_ref()) };
    }
    rc
}
