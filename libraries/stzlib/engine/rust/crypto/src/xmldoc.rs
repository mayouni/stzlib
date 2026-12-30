//! A document READ ONCE and held, then asked many times (HARNESS-XMLSIZE-01). The Zig never had these calls.
//!
//! The calls of xml.rs parse the whole text at every question and stop at 4,096 elements, where they answer as they do
//! for a text that is not XML. A held document is parsed once, by the same parser and under the same rules -- a
//! DOCTYPE or an ENTITY is refused -- within larger sizes, and a refused one says why. A closing tag must
//! carry the name it closes, there is one root with nothing but comments outside it, and an attribute is given once.
//!
//! An element is asked for by its NUMBER: 1 is the root, in the order the elements open; 0 is none, and as a place to
//! start from it is the document itself. A path is xml.rs's ("a/b[2]/c", "//c"), with "*" for any name.

use crate::xml::{Doc, Limits, XmlError, children_in, count_in, decoded, pretty_emit, seg_parse};

/// The sizes of a held document, with stzlib-security. They bound what a text from outside can cost to read and to hold.
/// Measured 2026-12-27: 1,000,000 elements with 1,999,998 attributes, 16 MB of text, read in 0.2 s, and the whole program
/// peaked at 510 MB. The largest peak measured is 760 MB, by stzlib-security: 999,900 elements, every prefix different.
/// A harness file of 5,000 wires is near 425,000 elements, at 85 a wire.
const HELD: Limits = Limits {
    nodes: 1_000_000,
    attrs: 2_000_000,
    element_attrs: 256,
    bytes: 64 * 1024 * 1024,
    depth: 128,
    names: 512,
    strict: true,
};

/// The longest indented document `pretty` answers. Indentation can make one a hundred times its text.
const PRETTY_MOST: usize = 128 * 1024 * 1024;

/// The text and what was read of it. `doc` borrows from `text`, which is never changed or moved while it does.
pub struct Held {
    doc: Result<Doc<'static>, XmlError>,
    text: *mut [u8],
}

impl Drop for Held {
    fn drop(&mut self) {
        self.doc = Err(XmlError::Malformed);
        // SAFETY: `text` came from Box::into_raw in `read`, is freed only here, and nothing borrows it any more: `doc`
        // was its one borrower and was dropped on the line above.
        drop(unsafe { Box::from_raw(self.text) });
    }
}

impl Held {
    /// The document, borrowed for no longer than self: the 'static of the field never leaves this file.
    fn doc(&self) -> Option<&Doc<'_>> {
        self.doc.as_ref().ok()
    }

    /// The index of element number `n`.
    fn node(&self, n: usize) -> Option<(&Doc<'_>, usize)> {
        let d = self.doc()?;
        let i = n.checked_sub(1)?;
        (i < d.nodes.len()).then_some((d, i))
    }
}

fn refused(why: XmlError) -> Held {
    Held { doc: Err(why), text: Box::into_raw(Vec::new().into_boxed_slice()) }
}

/// Reads and holds a text, refused or not: `why` says which.
pub fn read(x: &[u8]) -> Held {
    // a text too large is not copied first
    if x.len() > HELD.bytes {
        return refused(XmlError::TooLarge);
    }
    let text: *mut [u8] = Box::into_raw(x.to_vec().into_boxed_slice());
    // SAFETY: `text` is a live allocation that only Drop frees, after the last borrow of it (see there).
    let src: &'static [u8] = unsafe { &*text };
    Held { doc: Doc::parse_within(src, HELD), text }
}

pub fn free(_h: Option<Held>) {}

/// Why the text was refused; "" when it was not.
pub fn why(h: Option<&Held>) -> Vec<u8> {
    let Some(h) = h else { return b"released".to_vec() };
    let said: &[u8] = match &h.doc {
        Ok(_) => b"",
        Err(XmlError::Malformed) => b"malformed",
        Err(XmlError::Unsupported) => b"doctype",
        Err(XmlError::TooDeep) => b"too-deep",
        Err(XmlError::TooMany) => b"too-many-elements",
        Err(XmlError::TooManyAttrs) => b"too-many-attributes",
        Err(XmlError::TooManyNames) => b"too-many-names",
        Err(XmlError::TooLarge) => b"too-large",
    };
    said.to_vec()
}

/// How many elements it holds.
pub fn size(h: Option<&Held>) -> usize {
    h.and_then(Held::doc).map_or(0, |d| d.nodes.len())
}

fn is_named(d: &Doc, i: usize, name: &[u8]) -> bool {
    name == b"*" || d.nodes[i].local == name
}

/// The first child of `i`, and the ones after it, that carry `name`.
fn named_children<'d>(d: &'d Doc<'_>, i: usize, name: &'d [u8]) -> impl Iterator<Item = usize> + 'd {
    std::iter::successors(d.nodes[i].first_child, |c| d.nodes[*c].next_sibling).filter(move |c| is_named(d, *c, name))
}

/// The elements below `from` (all of them when it is None) that carry `name`, in document order. The elements inside
/// one open after it and before it closes, so they are the run that follows it.
fn named_below<'d>(d: &'d Doc<'_>, from: Option<usize>, name: &'d [u8]) -> impl Iterator<Item = usize> + 'd {
    let (start, end) = from.map_or((0, usize::MAX), |f| (f + 1, d.nodes[f].end));
    (start..d.nodes.len()).take_while(move |i| d.nodes[*i].start < end).filter(move |i| is_named(d, *i, name))
}

/// Walks every step of `path` but the last, each to one element, and gives where it stands and the last step. From the
/// document, the first step names the root.
fn walk<'p>(d: &Doc, from: Option<usize>, path: &'p [u8]) -> Option<(Option<usize>, &'p [u8])> {
    let mut steps = path.split(|c| *c == b'/').filter(|t| !t.is_empty()).peekable();
    let mut at = from;
    while let Some(step) = steps.next() {
        if steps.peek().is_none() {
            return Some((at, step));
        }
        let (name, nth) = seg_parse(step);
        at = Some(one_step(d, at, name, nth)?);
    }
    None
}

fn one_step(d: &Doc, at: Option<usize>, name: &[u8], nth: usize) -> Option<usize> {
    match at {
        None => (nth == 1 && is_named(d, 0, name)).then_some(0),
        Some(i) => named_children(d, i, name).nth(nth - 1),
    }
}

/// The start a caller names: Some(None) is the document, Some(Some(i)) an element, None no element at all.
fn start(d: &Doc, from: usize) -> Option<Option<usize>> {
    match from.checked_sub(1) {
        None => Some(None),
        Some(i) => (i < d.nodes.len()).then_some(Some(i)),
    }
}

/// The number of the element at `path`, read from element `from` (0: from the document); 0 when there is none. An empty
/// path is the element it starts from, the root for the document.
pub fn find(h: Option<&Held>, from: usize, path: &[u8]) -> usize {
    let Some(d) = h.and_then(Held::doc) else { return 0 };
    let Some(from) = start(d, from) else { return 0 };
    let found = if let Some(rest) = path.strip_prefix(b"//") {
        let (name, nth) = seg_parse(rest);
        named_below(d, from, name).nth(nth - 1)
    } else {
        match walk(d, from, path) {
            None if path.iter().all(|c| *c == b'/') => Some(from.unwrap_or(0)),
            None => None,
            Some((at, step)) => {
                let (name, nth) = seg_parse(step);
                one_step(d, at, name, nth)
            }
        }
    };
    found.map_or(0, |i| i + 1)
}

/// The numbers of every element the last step of `path` names, under the one parent the steps before it lead to; one
/// element when that step carries an index.
pub fn all(h: Option<&Held>, from: usize, path: &[u8]) -> Vec<i64> {
    let Some(d) = h.and_then(Held::doc) else { return Vec::new() };
    let Some(from) = start(d, from) else { return Vec::new() };
    let number = |i: usize| i64::try_from(i + 1).unwrap_or(i64::MAX);
    let last = path.rsplit(|c| *c == b'/').next().unwrap_or(path);
    if last.contains(&b'[') || path.is_empty() {
        return find(h, from.map_or(0, |i| i + 1), path).checked_sub(1).map(number).into_iter().collect();
    }
    if let Some(name) = path.strip_prefix(b"//") {
        return named_below(d, from, name).map(number).collect();
    }
    match walk(d, from, path) {
        None => Vec::new(),
        Some((None, name)) => one_step(d, None, name, 1).map(number).into_iter().collect(),
        Some((Some(i), name)) => named_children(d, i, name).map(number).collect(),
    }
}

/// The element's name, without its prefix.
pub fn name(h: Option<&Held>, n: usize) -> Vec<u8> {
    h.and_then(|h| h.node(n)).map_or_else(Vec::new, |(d, i)| d.nodes[i].local.to_vec())
}

/// Its text, decoded; "" when it holds elements.
pub fn text(h: Option<&Held>, n: usize) -> Vec<u8> {
    h.and_then(|h| h.node(n)).map_or_else(Vec::new, |(d, i)| decoded(d.text_of(i)))
}

/// One of its attributes, decoded, named without a prefix; "" when it has none of that name.
pub fn attr(h: Option<&Held>, n: usize, name: &[u8]) -> Vec<u8> {
    h.and_then(|h| h.node(n)).and_then(|(d, i)| d.attr_value(i, b"", name)).map_or_else(Vec::new, decoded)
}

/// The namespace it is in.
pub fn namespace(h: Option<&Held>, n: usize) -> Vec<u8> {
    h.and_then(|h| h.node(n)).map_or_else(Vec::new, |(d, i)| d.nodes[i].uri.to_vec())
}

/// xml::count, of the held document; -1 when it was refused.
pub fn count(h: Option<&Held>, path: &[u8]) -> i64 {
    h.and_then(Held::doc).map_or(-1, |d| count_in(d, path))
}

/// xml::children, of the held document.
pub fn children(h: Option<&Held>, path: &[u8]) -> Vec<u8> {
    h.and_then(Held::doc).map_or_else(Vec::new, |d| children_in(d, path))
}

/// xml::pretty, of the held document; refused when it would pass PRETTY_MOST.
pub fn pretty(h: Option<&Held>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if let Some(d) = h.and_then(Held::doc) {
        pretty_emit(d, 0, &mut out, 0, PRETTY_MOST);
    }
    if out.len() > PRETTY_MOST {
        return Err("pretty: the indented document would be larger than 128 MB".to_string());
    }
    Ok(out)
}
