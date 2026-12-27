//! XML: the strict, namespace-aware parser, exclusive canonicalization and small path language of
//! engine/src/xml.zig, ported function by function.
//!
//! What it keeps: a DOCTYPE or an ENTITY declaration is refused at parse time (XXE closed by construction); the
//! canonical form is exclusive c14n without comments, entity references decoded then re-escaped; the limits of 4,096
//! elements, 8,192 attributes and a depth of 64, which refuse a document (Zig's TooMany and TooDeep).
//!
//! Where it is not the Zig: no fixed output buffer -- a text, an attribute, a list of children, a pretty print or a
//! canonical form is answered whole, where Zig answered "" (or a truncated pretty print, or a canonical form missing
//! the attributes past 128 on one element); more than 512 namespace declarations in scope, or more than 64 prefixes
//! on one element, are kept, where Zig's fixed tables stopped the host; a numeric character reference too large for
//! 32 bits is not a reference, where Zig's arithmetic overflowed and stopped the host.

use std::collections::{HashMap, HashSet};

pub const MAX_NODES: usize = 4096;
pub const MAX_ATTRS: usize = 8192;
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, PartialEq)]
pub enum XmlError {
    Malformed,
    Unsupported,
    TooDeep,
    TooMany,
    TooManyAttrs,
    TooManyNames,
    TooLarge,
}

/// The sizes a reader accepts.
#[derive(Clone, Copy)]
pub struct Limits {
    pub nodes: usize,
    pub attrs: usize,
    /// attributes on one element
    pub element_attrs: usize,
    /// bytes of the text
    pub bytes: usize,
    pub depth: usize,
    /// namespace names in scope at once: each element and each prefixed attribute is looked up among them
    pub names: usize,
    /// refuse a closing tag of another name, a second root, text or CDATA outside the root, and an attribute given twice
    pub strict: bool,
}

/// The sizes of every call here and of the signature code. They bound what a text from outside can cost: do not raise
/// them for a large file, which a held document reads (xmldoc.rs). Strict since 2026-12-27: a text
/// that two readers can take in two ways is refused before its signature is looked at.
pub const FIXED: Limits = Limits {
    nodes: MAX_NODES,
    attrs: MAX_ATTRS,
    element_attrs: MAX_ATTRS,
    bytes: usize::MAX,
    depth: MAX_DEPTH,
    names: usize::MAX,
    strict: true,
};

#[derive(Clone, Copy)]
pub struct Attr<'a> {
    /// the full name as written, e.g. "ds:Algorithm" or "xmlns:saml"
    pub qname: &'a [u8],
    pub prefix: &'a [u8],
    pub local: &'a [u8],
    pub value: &'a [u8],
    /// the attribute's resolved namespace (empty = none)
    pub uri: &'a [u8],
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub qname: &'a [u8],
    pub prefix: &'a [u8],
    pub local: &'a [u8],
    pub uri: &'a [u8],
    pub attr_start: usize,
    pub attr_len: usize,
    pub parent: Option<usize>,
    pub first_child: Option<usize>,
    pub next_sibling: Option<usize>,
    /// the byte range of the whole element, "<a ...>...</a>"
    pub start: usize,
    pub end: usize,
    /// just after the opening ">" (content begins here)
    pub content_start: usize,
    /// where the closing "</qname>" begins
    pub content_end: usize,
    /// a leaf's text, exactly
    pub text_start: usize,
    pub text_end: usize,
}

pub struct Doc<'a> {
    pub src: &'a [u8],
    pub nodes: Vec<Node<'a>>,
    pub attrs: Vec<Attr<'a>>,
}

const XML_NS: &[u8] = b"http://www.w3.org/XML/1998/namespace";

pub fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r' || c == b'\n'
}

fn name_end(s: &[u8], i: usize) -> usize {
    let mut j = i;
    while j < s.len() {
        let c = s[j];
        if is_space(c) || c == b'=' || c == b'>' || c == b'/' || c == b'<' {
            break;
        }
        j += 1;
    }
    j
}

fn split_qname(q: &[u8]) -> (&[u8], &[u8]) {
    match q.iter().position(|c| *c == b':') {
        Some(p) => (&q[..p], &q[p + 1..]),
        None => (&q[..0], q),
    }
}

/// The first place `needle` starts in `hay` at or after `from`.
pub fn find_from(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return if from <= hay.len() { Some(from) } else { None };
    }
    if from > hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    find_from(hay, 0, needle).is_some()
}

/// Each distinct name or address, numbered the first time it is met. Two are the same when their numbers are, so a long
/// one is read once and never compared again: comparing them as texts let a file of 1 MB choose a cost of 15 s.
#[derive(Default)]
struct Names<'a>(HashMap<&'a [u8], usize>);

impl<'a> Names<'a> {
    fn number(&mut self, name: &'a [u8]) -> usize {
        let next = self.0.len() + 1;
        *self.0.entry(name).or_insert(next)
    }
}

/// A namespace in scope: the number of its prefix, its address, and the address's number.
#[derive(Clone, Copy)]
struct Binding<'a> {
    prefix: usize,
    uri: &'a [u8],
    number: usize,
}

/// The address a prefix stands for, and its number; an empty address and 0 when it is declared nowhere.
fn resolve_prefix<'a>(bindings: &[Binding<'a>], prefix: &'a [u8], names: &mut Names<'a>) -> (&'a [u8], usize) {
    if prefix == b"xml" {
        return (XML_NS, names.number(XML_NS));
    }
    let wanted = names.number(prefix);
    bindings.iter().rev().find(|b| b.prefix == wanted).map_or((&XML_NS[..0], 0), |b| (b.uri, b.number))
}

/// Whether what stands outside the root is only blanks, or the byte order mark that may open a file.
fn is_outside_text(src: &[u8], from: usize, to: usize) -> bool {
    let t = &src[from..to];
    let t = if from == 0 { t.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(t) } else { t };
    t.iter().all(|c| is_space(*c))
}

impl<'a> Doc<'a> {
    /// Parses a namespace-aware XML document within the FIXED sizes; refuses DOCTYPE and ENTITY outright.
    pub fn parse(src: &'a [u8]) -> Result<Doc<'a>, XmlError> {
        Doc::parse_within(src, FIXED)
    }

    /// The one parser, within the sizes it is given.
    pub fn parse_within(src: &'a [u8], max: Limits) -> Result<Doc<'a>, XmlError> {
        let mut doc = Doc { src, nodes: Vec::new(), attrs: Vec::new() };
        if src.len() > max.bytes {
            return Err(XmlError::TooLarge);
        }
        if contains(src, b"<!DOCTYPE") || contains(src, b"<!ENTITY") {
            return Err(XmlError::Unsupported);
        }
        let mut names = Names::default();
        let mut ns: Vec<Binding<'a>> = Vec::new();
        // the names of one element's attributes, to refuse one given twice
        let mut given: HashSet<(usize, &'a [u8])> = HashSet::new();
        let mut ns_marks = vec![0usize; max.depth];
        let mut open = vec![0usize; max.depth];
        // the last child of each open element so far, so that adding one does not walk its siblings
        let mut last = vec![0usize; max.depth];
        let mut depth: usize = 0;
        let mut i: usize = 0;
        while i < src.len() {
            if src[i] != b'<' {
                let from = i;
                while i < src.len() && src[i] != b'<' {
                    i += 1;
                }
                if max.strict && depth == 0 && !is_outside_text(src, from, i) {
                    return Err(XmlError::Malformed);
                }
                continue;
            }
            if i + 1 >= src.len() {
                return Err(XmlError::Malformed);
            }
            let c1 = src[i + 1];
            if c1 == b'?' {
                let e = find_from(src, i, b"?>").ok_or(XmlError::Malformed)?;
                i = e + 2;
                continue;
            }
            if c1 == b'!' {
                if src[i..].starts_with(b"<!--") {
                    let e = find_from(src, i + 4, b"-->").ok_or(XmlError::Malformed)?;
                    i = e + 3;
                    continue;
                }
                if src[i..].starts_with(b"<![CDATA[") {
                    if max.strict && depth == 0 {
                        return Err(XmlError::Malformed);
                    }
                    let e = find_from(src, i + 9, b"]]>").ok_or(XmlError::Malformed)?;
                    i = e + 3;
                    continue;
                }
                return Err(if max.strict { XmlError::Malformed } else { XmlError::Unsupported });
            }
            if c1 == b'/' {
                let e = find_from(src, i, b">").ok_or(XmlError::Malformed)?;
                if depth == 0 {
                    return Err(XmlError::Malformed);
                }
                let n = &mut doc.nodes[open[depth - 1]];
                if max.strict && src[i + 2..e].trim_ascii_end() != n.qname {
                    return Err(XmlError::Malformed);
                }
                n.end = e + 1;
                n.content_end = i;
                if n.first_child.is_none() {
                    n.text_start = n.content_start;
                    n.text_end = i;
                }
                depth -= 1;
                ns.truncate(ns_marks[depth]);
                i = e + 1;
                continue;
            }

            // an opening tag
            if max.strict && depth == 0 && !doc.nodes.is_empty() {
                return Err(XmlError::Malformed);
            }
            if doc.nodes.len() >= max.nodes {
                return Err(XmlError::TooMany);
            }
            if depth >= max.depth {
                return Err(XmlError::TooDeep);
            }
            let tag_start = i;
            let mut j = i + 1;
            let qe = name_end(src, j);
            let qname = &src[j..qe];
            if qname.is_empty() {
                return Err(XmlError::Malformed);
            }
            j = qe;
            let idx = doc.nodes.len();
            let (prefix, local) = split_qname(qname);
            let mut node = Node {
                qname,
                prefix,
                local,
                uri: &XML_NS[..0],
                attr_start: doc.attrs.len(),
                attr_len: 0,
                parent: None,
                first_child: None,
                next_sibling: None,
                start: tag_start,
                end: 0,
                content_start: 0,
                content_end: 0,
                text_start: 0,
                text_end: 0,
            };
            ns_marks[depth] = ns.len();

            let mut self_close = false;
            while j < src.len() {
                while j < src.len() && is_space(src[j]) {
                    j += 1;
                }
                if j >= src.len() {
                    return Err(XmlError::Malformed);
                }
                if src[j] == b'>' {
                    j += 1;
                    break;
                }
                if src[j] == b'/' {
                    self_close = true;
                    j += 1;
                    if j >= src.len() || src[j] != b'>' {
                        return Err(XmlError::Malformed);
                    }
                    j += 1;
                    break;
                }
                let ae = name_end(src, j);
                if ae == j {
                    return Err(XmlError::Malformed);
                }
                let aq = &src[j..ae];
                j = ae;
                while j < src.len() && is_space(src[j]) {
                    j += 1;
                }
                if j >= src.len() || src[j] != b'=' {
                    return Err(XmlError::Malformed);
                }
                j += 1;
                while j < src.len() && is_space(src[j]) {
                    j += 1;
                }
                if j >= src.len() {
                    return Err(XmlError::Malformed);
                }
                let quote = src[j];
                if quote != b'"' && quote != b'\'' {
                    return Err(XmlError::Malformed);
                }
                j += 1;
                let vs = j;
                while j < src.len() && src[j] != quote {
                    j += 1;
                }
                if j >= src.len() {
                    return Err(XmlError::Malformed);
                }
                let val = &src[vs..j];
                j += 1;

                if doc.attrs.len() >= max.attrs || doc.attrs.len() - node.attr_start >= max.element_attrs {
                    return Err(XmlError::TooManyAttrs);
                }
                let (ap, al) = split_qname(aq);
                doc.attrs.push(Attr { qname: aq, prefix: ap, local: al, value: val, uri: &XML_NS[..0] });
                // namespace declarations enter scope for this element and its children
                if aq == b"xmlns" {
                    ns.push(Binding { prefix: names.number(&XML_NS[..0]), uri: val, number: names.number(val) });
                } else if ap == b"xmlns" {
                    ns.push(Binding { prefix: names.number(al), uri: val, number: names.number(val) });
                }
            }
            if ns.len() > max.names {
                return Err(XmlError::TooManyNames);
            }
            node.attr_len = doc.attrs.len() - node.attr_start;
            node.uri = resolve_prefix(&ns, node.prefix, &mut names).0;
            given.clear();
            for k in 0..node.attr_len {
                let a = &mut doc.attrs[node.attr_start + k];
                let mut number = 0;
                if !a.prefix.is_empty() && a.prefix != b"xmlns" {
                    (a.uri, number) = resolve_prefix(&ns, a.prefix, &mut names);
                }
                // one name: as written, or by two prefixes of one namespace
                let name = if number > 0 { a.local } else { a.qname };
                if max.strict && node.attr_len > 1 && !given.insert((number, name)) {
                    return Err(XmlError::Malformed);
                }
            }

            if depth > 0 {
                let pidx = open[depth - 1];
                node.parent = Some(pidx);
                if doc.nodes[pidx].first_child.is_none() {
                    doc.nodes[pidx].first_child = Some(idx);
                } else {
                    doc.nodes[last[depth - 1]].next_sibling = Some(idx);
                }
                last[depth - 1] = idx;
            }
            doc.nodes.push(node);

            if self_close {
                let n = &mut doc.nodes[idx];
                n.end = j;
                n.content_start = j;
                n.content_end = j;
                ns.truncate(ns_marks[depth]);
            } else {
                doc.nodes[idx].content_start = j;
                open[depth] = idx;
                depth += 1;
            }
            i = j;
        }
        if depth != 0 || doc.nodes.is_empty() {
            return Err(XmlError::Malformed);
        }
        Ok(doc)
    }

    pub fn root(&self) -> Option<usize> {
        if self.nodes.is_empty() { None } else { Some(0) }
    }

    pub fn text_of(&self, n: usize) -> &'a [u8] {
        let nd = &self.nodes[n];
        if nd.text_end <= nd.text_start {
            return &self.src[..0];
        }
        &self.src[nd.text_start..nd.text_end]
    }

    pub fn attr_value(&self, n: usize, uri: &[u8], local: &[u8]) -> Option<&'a [u8]> {
        let nd = &self.nodes[n];
        for i in 0..nd.attr_len {
            let a = &self.attrs[nd.attr_start + i];
            if a.local == local && (uri.is_empty() || a.uri == uri) {
                return Some(a.value);
            }
        }
        None
    }

    /// the first element, in document order, with this namespace (any, when empty) and local name
    pub fn find(&self, uri: &[u8], local: &[u8]) -> Option<usize> {
        self.nodes.iter().position(|n| n.local == local && (uri.is_empty() || n.uri == uri))
    }

    pub fn count_of(&self, uri: &[u8], local: &[u8]) -> usize {
        self.nodes.iter().filter(|n| n.local == local && (uri.is_empty() || n.uri == uri)).count()
    }

    pub(crate) fn children(&self, n: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut c = self.nodes[n].first_child;
        while let Some(ci) = c {
            out.push(ci);
            c = self.nodes[ci].next_sibling;
        }
        out
    }
}

// ---- exclusive canonicalisation (exc-c14n, without comments) ----------------------------------------------------------

/// What an entity reference decodes to: one byte, or the UTF-8 of a numeric reference past ASCII; and its length.
enum Decoded {
    Byte(u8, usize),
    Utf8([u8; 4], usize, usize),
}

/// The five built-in entities and numeric character references (xml.zig's decodeEntity).
fn decode_entity(s: &[u8], i: usize) -> Option<Decoded> {
    let rest = &s[i..];
    for (ent, ch) in [(&b"&amp;"[..], b'&'), (b"&lt;", b'<'), (b"&gt;", b'>'), (b"&quot;", b'"'), (b"&apos;", b'\'')] {
        if rest.starts_with(ent) {
            return Some(Decoded::Byte(ch, ent.len()));
        }
    }
    if rest.starts_with(b"&#") {
        // the ';' stands within 13 bytes or this is no reference: looking further made a text of "&#" cost its square
        let semi = rest.iter().take(13).position(|c| *c == b';')?;
        let mut cp: u32 = 0;
        if rest.len() > 2 && (rest[2] == b'x' || rest[2] == b'X') {
            for &c in &rest[3..semi] {
                let d = u32::from(crate::codec::nibble(c)?);
                cp = cp.checked_mul(16)?.checked_add(d)?;
            }
        } else {
            for &c in &rest[2..semi] {
                if !c.is_ascii_digit() {
                    return None;
                }
                cp = cp.checked_mul(10)?.checked_add(u32::from(c - b'0'))?;
            }
        }
        if cp > 0x10FFFF {
            return None;
        }
        if cp < 128 {
            return Some(Decoded::Byte(u8::try_from(cp).ok()?, semi + 1));
        }
        let ch = char::from_u32(cp)?;
        let mut buf = [0u8; 4];
        let n = ch.encode_utf8(&mut buf).len();
        return Some(Decoded::Utf8(buf, n, semi + 1));
    }
    None
}

/// Character data written canonically: entities decoded, then re-escaped by the canonical rules. `attr` chooses the
/// rules of an attribute value.
fn put_escaped(out: &mut Vec<u8>, s: &[u8], attr: bool) {
    let mut i = 0;
    while i < s.len() {
        let mut ch = s[i];
        let mut adv = 1;
        if ch == b'&' {
            match decode_entity(s, i) {
                Some(Decoded::Utf8(b, n, len)) => {
                    out.extend_from_slice(&b[..n]);
                    i += len;
                    continue;
                }
                Some(Decoded::Byte(c, len)) => {
                    ch = c;
                    adv = len;
                }
                None => {}
            }
        }
        match ch {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' if !attr => out.extend_from_slice(b"&gt;"),
            b'"' if attr => out.extend_from_slice(b"&quot;"),
            b'\r' => out.extend_from_slice(b"&#xD;"),
            b'\n' if attr => out.extend_from_slice(b"&#xA;"),
            b'\t' if attr => out.extend_from_slice(b"&#x9;"),
            c => out.push(c),
        }
        i += adv;
    }
}

fn rendered_has(rendered: &[(&[u8], &[u8])], prefix: &[u8], uri: &[u8]) -> bool {
    for (p, u) in rendered.iter().rev() {
        if *p == prefix {
            return *u == uri;
        }
    }
    uri.is_empty()
}

/// Canonicalises node `n` and its subtree. `skip` is an element left out entirely (the enveloped-signature
/// transform); `inclusive` is the InclusiveNamespaces PrefixList.
pub fn canonicalize(doc: &Doc, n: usize, skip: Option<usize>, inclusive: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    emit(doc, n, &mut out, skip, inclusive, &[]);
    out
}

fn emit<'a>(doc: &Doc<'a>, n: usize, w: &mut Vec<u8>, skip: Option<usize>, inclusive: &[u8], rendered: &[(&'a [u8], &'a [u8])]) {
    if skip == Some(n) {
        return;
    }
    let nd = doc.nodes[n];
    w.push(b'<');
    w.extend_from_slice(nd.qname);

    let mut out_scope: Vec<(&'a [u8], &'a [u8])> = rendered.to_vec();
    let mut items: Vec<(&'a [u8], &'a [u8])> = Vec::new();
    // the element's own prefix
    if !rendered_has(rendered, nd.prefix, nd.uri) {
        items.push((nd.prefix, nd.uri));
    }
    // the prefixes its attributes use (an unprefixed attribute has no namespace)
    for i in 0..nd.attr_len {
        let a = doc.attrs[nd.attr_start + i];
        if a.prefix.is_empty() || a.prefix == b"xmlns" || a.prefix == b"xml" {
            continue;
        }
        if items.iter().any(|x| x.0 == a.prefix) {
            continue;
        }
        if !rendered_has(rendered, a.prefix, a.uri) {
            items.push((a.prefix, a.uri));
        }
    }
    // the prefixes the signature pinned in InclusiveNamespaces PrefixList
    if !inclusive.is_empty() {
        for tok in inclusive.split(|c| *c == b' ').filter(|t| !t.is_empty()) {
            let pfx: &[u8] = if tok == b"#default" { b"" } else { tok };
            for k in 0..nd.attr_len {
                let a = doc.attrs[nd.attr_start + k];
                let declared: &'a [u8] = if a.qname == b"xmlns" {
                    &a.qname[..0]
                } else if a.prefix == b"xmlns" {
                    a.local
                } else {
                    continue;
                };
                if declared != pfx {
                    continue;
                }
                if !items.iter().any(|x| x.0 == pfx) && !rendered_has(rendered, pfx, a.value) {
                    items.push((declared, a.value));
                }
            }
        }
    }
    // the namespace axis sorted by prefix, as xml.zig sorts it
    for si in 0..items.len() {
        for sj in si + 1..items.len() {
            if items[sj].0 < items[si].0 {
                items.swap(si, sj);
            }
        }
    }
    for b in &items {
        if b.0.is_empty() && b.1.is_empty() {
            w.extend_from_slice(b" xmlns=\"\"");
        } else if b.0.is_empty() {
            w.extend_from_slice(b" xmlns=\"");
            put_escaped(w, b.1, true);
            w.push(b'"');
        } else {
            w.extend_from_slice(b" xmlns:");
            w.extend_from_slice(b.0);
            w.extend_from_slice(b"=\"");
            put_escaped(w, b.1, true);
            w.push(b'"');
        }
        out_scope.push(*b);
    }

    // ordinary attributes, sorted by (namespace URI, local name), a stable sort as Zig's
    let mut at: Vec<usize> = (0..nd.attr_len)
        .map(|i| nd.attr_start + i)
        .filter(|k| {
            let a = doc.attrs[*k];
            a.qname != b"xmlns" && a.prefix != b"xmlns"
        })
        .collect();
    at.sort_by(|x, y| {
        let (a, b) = (doc.attrs[*x], doc.attrs[*y]);
        a.uri.cmp(b.uri).then(a.local.cmp(b.local))
    });
    for k in at {
        let a = doc.attrs[k];
        w.push(b' ');
        w.extend_from_slice(a.qname);
        w.extend_from_slice(b"=\"");
        put_escaped(w, a.value, true);
        w.push(b'"');
    }
    w.push(b'>');

    // the children in document order, with the exact text between them
    match nd.first_child {
        None => put_escaped(w, doc.text_of(n), false),
        Some(_) => {
            let mut cursor = nd.content_start;
            for ci in doc.children(n) {
                let child = doc.nodes[ci];
                if cursor < child.start {
                    put_escaped(w, &doc.src[cursor..child.start], false);
                }
                emit(doc, ci, w, skip, inclusive, &out_scope);
                cursor = child.end;
            }
            if cursor < nd.content_end {
                put_escaped(w, &doc.src[cursor..nd.content_end], false);
            }
        }
    }
    w.extend_from_slice(b"</");
    w.extend_from_slice(nd.qname);
    w.push(b'>');
}

// ---- the small path language (what stzXml sits on) ---------------------------------------------------------------------

/// std.fmt.parseInt(usize, s, 10): an optional sign, digits with '_' between them; None for anything else, a negative
/// number other than -0, and a number past usize.
fn parse_usize(s: &[u8]) -> Option<usize> {
    let (neg, digits) = match s.first() {
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || digits[0] == b'_' || digits[digits.len() - 1] == b'_' {
        return None;
    }
    let mut acc: usize = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = usize::from(c - b'0');
        acc = acc.checked_mul(10)?;
        acc = if neg { acc.checked_sub(d)? } else { acc.checked_add(d)? };
    }
    Some(acc)
}

/// "Item[2]" -> ("Item", 2); a bare name means index 1; an index that does not read, or 0, means 1.
pub(crate) fn seg_parse(seg: &[u8]) -> (&[u8], usize) {
    if let Some(b) = seg.iter().position(|c| *c == b'[') {
        if let Some(e) = seg.iter().position(|c| *c == b']') {
            if e > b + 1 {
                let num = parse_usize(&seg[b + 1..e]).unwrap_or(1);
                return (&seg[..b], if num == 0 { 1 } else { num });
            }
        }
    }
    (seg, 1)
}

/// A path to an element's index, or None.
fn resolve(doc: &Doc, path: &[u8]) -> Option<usize> {
    let root = doc.root()?;
    if let Some(rest) = path.strip_prefix(b"//") {
        let (name, index) = seg_parse(rest);
        let mut seen = 0;
        for (i, n) in doc.nodes.iter().enumerate() {
            if n.local == name {
                seen += 1;
                if seen == index {
                    return Some(i);
                }
            }
        }
        return None;
    }
    let mut it = path.split(|c| *c == b'/').filter(|t| !t.is_empty());
    let Some(first) = it.next() else { return Some(root) };
    let (fname, findex) = seg_parse(first);
    if doc.nodes[root].local != fname || findex != 1 {
        return None;
    }
    let mut cur = root;
    for seg in it {
        let (name, index) = seg_parse(seg);
        let mut seen = 0;
        let mut found = None;
        for ci in doc.children(cur) {
            if doc.nodes[ci].local == name {
                seen += 1;
                if seen == index {
                    found = Some(ci);
                    break;
                }
            }
        }
        cur = found?;
    }
    Some(cur)
}

/// A text or attribute value DECODED: "&amp;" becomes "&".
pub(crate) fn decoded(v: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len());
    let mut i = 0;
    while i < v.len() {
        if v[i] == b'&' {
            match decode_entity(v, i) {
                Some(Decoded::Utf8(b, n, len)) => {
                    out.extend_from_slice(&b[..n]);
                    i += len;
                    continue;
                }
                Some(Decoded::Byte(c, len)) => {
                    out.push(c);
                    i += len;
                    continue;
                }
                None => {}
            }
        }
        out.push(v[i]);
        i += 1;
    }
    out
}

/// 1 when the document parses (and carries no DOCTYPE or ENTITY), 0 when it does not.
pub fn valid(x: &[u8]) -> i32 {
    if Doc::parse(x).is_ok() { 1 } else { 0 }
}

/// The root element's local name; "" when the document does not parse.
pub fn root(x: &[u8]) -> Vec<u8> {
    match Doc::parse(x) {
        Ok(d) => d.nodes[0].local.to_vec(),
        Err(_) => Vec::new(),
    }
}

/// The text of the element at `path`, decoded; "" when the document does not parse or the path names nothing.
pub fn text(x: &[u8], path: &[u8]) -> Vec<u8> {
    let Ok(d) = Doc::parse(x) else { return Vec::new() };
    match resolve(&d, path) {
        Some(i) => decoded(d.text_of(i)),
        None => Vec::new(),
    }
}

/// An attribute of the element at `path`, decoded.
pub fn attr(x: &[u8], path: &[u8], name: &[u8]) -> Vec<u8> {
    let Ok(d) = Doc::parse(x) else { return Vec::new() };
    let Some(i) = resolve(&d, path) else { return Vec::new() };
    match d.attr_value(i, b"", name) {
        Some(v) => decoded(v),
        None => Vec::new(),
    }
}

/// The namespace URI of the element at `path`.
pub fn namespace(x: &[u8], path: &[u8]) -> Vec<u8> {
    let Ok(d) = Doc::parse(x) else { return Vec::new() };
    match resolve(&d, path) {
        Some(i) => d.nodes[i].uri.to_vec(),
        None => Vec::new(),
    }
}

/// How many elements match `path`: an explicit index on the last step asks about one element (1 or 0); "//Name" counts in the whole
/// document; otherwise the last step's matching siblings under their parent. -1 when the document does not parse.
pub fn count(x: &[u8], path: &[u8]) -> i64 {
    match Doc::parse(x) {
        Ok(d) => count_in(&d, path),
        Err(_) => -1,
    }
}

/// `count` on a document already parsed.
pub(crate) fn count_in(d: &Doc, path: &[u8]) -> i64 {
    // THE INDEX MUST BE ON THE LAST STEP (xml.zig at stzlib 9b860286e): an index on a PARENT step names which parent
    // to count under, which resolve() already reads, not the one element being counted.
    let last_step = path.iter().rposition(|c| *c == b'/').map_or(path, |ls| &path[ls + 1..]);
    if last_step.contains(&b'[') {
        return if resolve(d, path).is_some() { 1 } else { 0 };
    }
    if let Some(rest) = path.strip_prefix(b"//") {
        let (name, _) = seg_parse(rest);
        return to_i64(d.nodes.iter().filter(|n| n.local == name).count());
    }
    let Some(last) = path.iter().rposition(|c| *c == b'/') else {
        let (name, _) = seg_parse(path);
        return if d.nodes[0].local == name { 1 } else { 0 };
    };
    let (name, _) = seg_parse(&path[last + 1..]);
    let Some(pi) = resolve(d, &path[..last]) else { return 0 };
    to_i64(d.children(pi).into_iter().filter(|c| d.nodes[*c].local == name).count())
}

fn to_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// The child elements' local names at `path`, one per line; an empty path is the root.
pub fn children(x: &[u8], path: &[u8]) -> Vec<u8> {
    match Doc::parse(x) {
        Ok(d) => children_in(&d, path),
        Err(_) => Vec::new(),
    }
}

/// `children` on a document already parsed.
pub(crate) fn children_in(d: &Doc, path: &[u8]) -> Vec<u8> {
    let i = if path.is_empty() {
        0
    } else {
        match resolve(d, path) {
            Some(i) => i,
            None => return Vec::new(),
        }
    };
    let names: Vec<&[u8]> = d.children(i).into_iter().map(|c| d.nodes[c].local).collect();
    names.join(&b'\n')
}

/// The document re-serialised with indentation, attributes and texts as written.
pub fn pretty(x: &[u8]) -> Vec<u8> {
    let Ok(d) = Doc::parse(x) else { return Vec::new() };
    let mut out = Vec::new();
    pretty_emit(&d, 0, &mut out, 0, usize::MAX);
    out
}

/// Writes element `n` indented, and stops once `out` has passed `most` bytes.
pub(crate) fn pretty_emit(d: &Doc, n: usize, out: &mut Vec<u8>, depth: usize, most: usize) {
    if out.len() > most {
        return;
    }
    let nd = d.nodes[n];
    for _ in 0..depth {
        out.extend_from_slice(b"  ");
    }
    out.push(b'<');
    out.extend_from_slice(nd.qname);
    for i in 0..nd.attr_len {
        let a = d.attrs[nd.attr_start + i];
        out.push(b' ');
        out.extend_from_slice(a.qname);
        out.extend_from_slice(b"=\"");
        out.extend_from_slice(a.value);
        out.push(b'"');
    }
    if nd.first_child.is_none() {
        let t = d.text_of(n);
        if t.is_empty() {
            out.extend_from_slice(b"/>\n");
        } else {
            out.push(b'>');
            out.extend_from_slice(t);
            out.extend_from_slice(b"</");
            out.extend_from_slice(nd.qname);
            out.extend_from_slice(b">\n");
        }
        return;
    }
    out.extend_from_slice(b">\n");
    for c in d.children(n) {
        pretty_emit(d, c, out, depth + 1, most);
    }
    for _ in 0..depth {
        out.extend_from_slice(b"  ");
    }
    out.extend_from_slice(b"</");
    out.extend_from_slice(nd.qname);
    out.extend_from_slice(b">\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c14n(src: &str) -> String {
        let d = Doc::parse(src.as_bytes()).unwrap();
        String::from_utf8(canonicalize(&d, 0, None, b"")).unwrap()
    }

    // xml.zig's vectors, produced by lxml (libxml2) exclusive C14N
    #[test]
    fn canonical_form_is_libxml2s() {
        assert_eq!(c14n("<r b=\"2\" a=\"1\">text</r>"), "<r a=\"1\" b=\"2\">text</r>");
        assert_eq!(
            c14n("<r xmlns:un=\"urn:UNUSED\" xmlns:p=\"urn:P\" b=\"2\" a=\"1\"><p:c/></r>"),
            "<r a=\"1\" b=\"2\"><p:c xmlns:p=\"urn:P\"></p:c></r>"
        );
        assert_eq!(
            c14n("<a:Root xmlns:a=\"urn:A\" xmlns:b=\"urn:B\"><a:Kid b:at=\"v\">hi</a:Kid></a:Root>"),
            "<a:Root xmlns:a=\"urn:A\"><a:Kid xmlns:b=\"urn:B\" b:at=\"v\">hi</a:Kid></a:Root>"
        );
        assert_eq!(
            c14n("<r xmlns:z=\"urn:Z\" xmlns:a=\"urn:A\" z:q=\"1\" a:q=\"2\" p=\"3\"/>"),
            "<r xmlns:a=\"urn:A\" xmlns:z=\"urn:Z\" p=\"3\" a:q=\"2\" z:q=\"1\"></r>"
        );
        assert_eq!(
            c14n("<r a=\"q&quot;&amp;&lt;\">t &amp; &lt; &gt; text</r>"),
            "<r a=\"q&quot;&amp;&lt;\">t &amp; &lt; &gt; text</r>"
        );
        assert_eq!(c14n("<r xmlns=\"urn:D\"><a><b><c>z</c></b></a></r>"), "<r xmlns=\"urn:D\"><a><b><c>z</c></b></a></r>");
        let d = Doc::parse(b"<a:Root xmlns:a=\"urn:A\" xmlns:b=\"urn:B\"><b:Kid>v</b:Kid></a:Root>").unwrap();
        let k = d.find(b"urn:B", b"Kid").unwrap();
        assert_eq!(canonicalize(&d, k, None, b""), b"<b:Kid xmlns:b=\"urn:B\">v</b:Kid>");
    }

    #[test]
    fn queries_answer_as_the_zig_tests_say() {
        let s = b"<library xmlns=\"urn:lib\" name=\"City\"><book isbn=\"1\"><title>Dune</title><year>1965</year></book><book isbn=\"2\"><title>Ubik</title><year>1969</year></book></library>";
        assert_eq!(text(s, b"library/book[2]/title"), b"Ubik");
        assert_eq!(count(s, b"library/book[9]"), 0);
        assert_eq!(count(s, b"//book"), 2);
        assert_eq!(children(s, b"library/book"), b"title\nyear");
        assert_eq!(valid(b"<!DOCTYPE x><x/>"), 0);
        assert_eq!(text(b"<r><t>Tom &amp; Jerry &lt;fun&gt;</t></r>", b"r/t"), b"Tom & Jerry <fun>");
    }

    #[test]
    fn count_an_index_on_a_parent_step_counts_that_parents_children() {
        // xml.zig's INDEXED_PARENT test at stzlib 9b860286e, in order
        let s: &[u8] = b"<a><b><c>1</c><c>2</c></b><b><c>3</c><c>4</c><c>5</c></b><d><e><f>6</f><f>7</f></e></d></a>";
        assert_eq!(count(s, b"a/b"), 2);
        assert_eq!(count(s, b"a/b/c"), 2);
        assert_eq!(count(s, b"a/b[1]/c"), 2);
        assert_eq!(count(s, b"a/b[2]/c"), 3);
        assert_eq!(count(s, b"a/d/e/f"), 2);
        assert_eq!(count(s, b"a/b[2]/c[3]"), 1);
        assert_eq!(count(s, b"a/b[2]/c[4]"), 0);
        assert_eq!(count(s, b"a/b[9]/c"), 0);
    }
}
