//! The flat element index of the html group: a document parsed into one list of elements, each with its tag, the
//! bytes of its content, its depth and its attributes, and the questions the bridge asks of it. Ported from
//! `engine/src/html_dom.zig` and `ring_bridge_html.zig` at stzlib 9f08c4dec, function for function.
//!
//! The parser is Zig's, quirks and all, since library code reads its answers: an element ends at the FIRST closing tag
//! of its name; a closing tag lowers the depth whether or not it matches; a void or self-closing element, and a
//! script or style element, keep their parent's depth; a script or style body ends at a case-sensitive `</script` or
//! `</style`, and the parser still reads a `<` inside it as a tag; comments, `<!...>` and `<?...?>` are skipped.
//!
//! As the bridge answers a document that is not there (the null handle 0): count, the counts and the finds 0,
//! children_count -1, the texts empty, the class pairs an empty list.
//!
//! Differences from the Zig column, recorded in batch 4's report: a text, an attribute value and a tag name are
//! answered whole, where the Zig bridge copies them through fixed buffers of 65,536, 4,096 and 256 bytes and answers
//! an empty text past them; a released document's handle is refused (the seam's rule) where Zig also refuses it, and a
//! second free releases nothing, where Zig raises.

use std::collections::HashMap;

/// One attribute: its name, and its value (empty for a bare attribute), as byte ranges of the source.
struct Attr {
    name: (usize, usize),
    val: (usize, usize),
}

/// One element: its tag and its content as byte ranges of the source, its depth, and its attributes (a range of
/// `Doc::attrs`).
struct Element {
    tag: (usize, usize),
    content: (usize, usize),
    depth: u32,
    attrs: (usize, usize),
}

/// A parsed document: its own copy of the source, and the two flat tables that index it.
pub struct Doc {
    source: Vec<u8>,
    elements: Vec<Element>,
    attrs: Vec<Attr>,
}

impl Doc {
    fn bytes(&self, r: (usize, usize)) -> &[u8] {
        &self.source[r.0..r.0 + r.1]
    }

    fn tag(&self, e: &Element) -> &[u8] {
        self.bytes(e.tag)
    }

    fn attrs_of(&self, e: &Element) -> &[Attr] {
        &self.attrs[e.attrs.0..e.attrs.0 + e.attrs.1]
    }

    fn has_class(&self, e: &Element, class: &[u8]) -> bool {
        self.attrs_of(e).iter().any(|a| {
            eq_ignore_case(self.bytes(a.name), b"class")
                && self
                    .bytes(a.val)
                    .split(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
                    .any(|tok| !tok.is_empty() && tok == class)
        })
    }

    /// The element at a 1-based place, and its index; None outside 1..=count.
    fn at(&self, n: i32) -> Option<(usize, &Element)> {
        let idx = usize::try_from(n).ok()?.checked_sub(1)?;
        self.elements.get(idx).map(|e| (idx, e))
    }
}

/// A 1-based place as the bridge answers it.
fn place(idx: usize) -> i32 {
    i32::try_from(idx + 1).unwrap_or(i32::MAX)
}

fn counted(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

// ---- what the bridge asks ---------------------------------------------------------------------------------------------

/// The document `src` holds; None for an empty text, which the seam answers as the null handle 0.
pub fn parse(src: &[u8]) -> Option<Doc> {
    if src.is_empty() {
        return None;
    }
    Some(parse_inner(src))
}

/// The document is released when the object is dropped; the null handle frees nothing.
pub fn free(d: Option<Doc>) {
    drop(d);
}

/// The number of elements.
pub fn count(d: Option<&Doc>) -> i32 {
    d.map_or(0, |d| counted(d.elements.len()))
}

/// The number of elements of a tag, the case of the letters set aside.
pub fn count_by_tag(d: Option<&Doc>, tag: &[u8]) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    if tag.is_empty() {
        return 0;
    }
    counted(d.elements.iter().filter(|e| eq_ignore_case(d.tag(e), tag)).count())
}

/// The n-th element (1-based) of a tag.
fn nth_of_tag<'d>(d: &'d Doc, tag: &[u8], n: i32) -> Option<&'d Element> {
    let k = usize::try_from(n).ok()?.checked_sub(1)?;
    d.elements.iter().filter(|e| eq_ignore_case(d.tag(e), tag)).nth(k)
}

/// The text of the n-th element (1-based) of a tag: its content outside tags, script and style bodies left out.
pub fn text_of_tag(d: Option<&Doc>, tag: &[u8], n: i32) -> Vec<u8> {
    let Some(d) = d else {
        return Vec::new();
    };
    if tag.is_empty() || n < 1 {
        return Vec::new();
    }
    match nth_of_tag(d, tag, n) {
        Some(e) => extract_text(d.bytes(e.content)),
        None => Vec::new(),
    }
}

/// The value of an attribute (its name's case set aside) of the n-th element (1-based) of a tag; empty when the
/// element or the attribute is not there.
pub fn attr_of_tag(d: Option<&Doc>, tag: &[u8], n: i32, attr: &[u8]) -> Vec<u8> {
    let Some(d) = d else {
        return Vec::new();
    };
    if tag.is_empty() || attr.is_empty() || n < 1 {
        return Vec::new();
    }
    let Some(e) = nth_of_tag(d, tag, n) else {
        return Vec::new();
    };
    match d.attrs_of(e).iter().find(|a| eq_ignore_case(d.bytes(a.name), attr)) {
        Some(a) => d.bytes(a.val).to_vec(),
        None => Vec::new(),
    }
}

/// The text of the whole document.
pub fn all_text(d: Option<&Doc>) -> Vec<u8> {
    d.map_or_else(Vec::new, |d| extract_text(&d.source))
}

/// The tag of the n-th element (1-based), as written.
pub fn tag_of(d: Option<&Doc>, n: i32) -> Vec<u8> {
    let Some(d) = d else {
        return Vec::new();
    };
    match d.at(n) {
        Some((_, e)) => d.tag(e).to_vec(),
        None => Vec::new(),
    }
}

/// The place (1-based) of the first element whose `id` (the name's case set aside) equals `id` exactly; 0 for none.
pub fn find_by_id(d: Option<&Doc>, id: &[u8]) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    if id.is_empty() {
        return 0;
    }
    for (idx, e) in d.elements.iter().enumerate() {
        if d.attrs_of(e).iter().any(|a| eq_ignore_case(d.bytes(a.name), b"id") && d.bytes(a.val) == id) {
            return place(idx);
        }
    }
    0
}

/// The number of elements whose class list (split at spaces, tabs and line ends) holds `class` exactly.
pub fn count_by_class(d: Option<&Doc>, class: &[u8]) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    if class.is_empty() {
        return 0;
    }
    counted(d.elements.iter().filter(|e| d.has_class(e, class)).count())
}

/// The place (1-based) of the n-th element of a class; 0 for none.
pub fn find_by_class(d: Option<&Doc>, class: &[u8], n: i32) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    if class.is_empty() || n < 1 {
        return 0;
    }
    let Some(k) = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)) else {
        return 0;
    };
    match d.elements.iter().enumerate().filter(|(_, e)| d.has_class(e, class)).nth(k) {
        Some((idx, _)) => place(idx),
        None => 0,
    }
}

/// Every element of a class, as (its tag as written, its rank among the elements of its tag, the case of the
/// letters set aside, in document order) -- the rank text_of_tag and attr_of_tag count by.
pub fn class_pairs(d: Option<&Doc>, class: &[u8]) -> Vec<(Vec<u8>, i32)> {
    let Some(d) = d else {
        return Vec::new();
    };
    if class.is_empty() {
        return Vec::new();
    }
    let mut counters: Vec<(&[u8], i32)> = Vec::new();
    let mut out = Vec::new();
    for e in &d.elements {
        let tag = d.tag(e);
        let occ = match counters.iter_mut().find(|(t, _)| eq_ignore_case(t, tag)) {
            Some(c) => {
                c.1 += 1;
                c.1
            }
            None => {
                counters.push((tag, 1));
                1
            }
        };
        if d.has_class(e, class) {
            out.push((tag.to_vec(), occ));
        }
    }
    out
}

/// The number of direct children of the n-th element (1-based): the elements inside its content one level deeper;
/// -1 for a place outside the document, and for no document.
pub fn children_count(d: Option<&Doc>, n: i32) -> i32 {
    let Some(d) = d else {
        return -1;
    };
    let Some((idx, p)) = d.at(n) else {
        return -1;
    };
    let content_end = p.content.0 + p.content.1;
    counted(
        d.elements[idx + 1..]
            .iter()
            .take_while(|e| e.tag.0 < content_end)
            .filter(|e| e.depth == p.depth + 1)
            .count(),
    )
}

/// The place (1-based) of the k-th direct child of the n-th element; 0 for none.
pub fn child_at(d: Option<&Doc>, n: i32, k: i32) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    if k < 1 {
        return 0;
    }
    let Some((idx, p)) = d.at(n) else {
        return 0;
    };
    let Some(k) = usize::try_from(k).ok().and_then(|k| k.checked_sub(1)) else {
        return 0;
    };
    let content_end = p.content.0 + p.content.1;
    let first = idx + 1;
    match d.elements[first..]
        .iter()
        .enumerate()
        .take_while(|(_, e)| e.tag.0 < content_end)
        .filter(|(_, e)| e.depth == p.depth + 1)
        .nth(k)
    {
        Some((j, _)) => place(first + j),
        None => 0,
    }
}

/// The place (1-based) of the n-th element's parent: the nearest element before it, one level up, whose content
/// holds it; 0 for an element at depth 0, for none, and for a place outside the document.
pub fn parent_of(d: Option<&Doc>, n: i32) -> i32 {
    let Some(d) = d else {
        return 0;
    };
    let Some((idx, t)) = d.at(n) else {
        return 0;
    };
    if t.depth == 0 {
        return 0;
    }
    for i in (0..idx).rev() {
        let e = &d.elements[i];
        if e.depth == t.depth - 1 {
            let content_end = e.content.0 + e.content.1;
            if t.tag.0 >= e.content.0 && t.tag.0 < content_end {
                return place(i);
            }
        }
    }
    0
}

// ---- the parser -------------------------------------------------------------------------------------------------------

fn parse_inner(input: &[u8]) -> Doc {
    let s = input.to_vec();
    let len = s.len();
    let mut elements: Vec<Element> = Vec::new();
    let mut attrs: Vec<Attr> = Vec::new();
    let mut depth: u32 = 0;
    let closes = Closes::of(&s);
    let mut i = 0usize;
    while i < len {
        if s[i] != b'<' {
            i += 1;
            continue;
        }
        // a comment
        if starts_with(&s, i, b"<!--") {
            i = index_of_pos(&s, i + 4, b"-->").unwrap_or(len) + 3;
            continue;
        }
        // a doctype, or another <!...>
        if i + 1 < len && s[i + 1] == b'!' {
            i = index_of_pos(&s, i + 2, b">").unwrap_or(len) + 1;
            continue;
        }
        // a processing instruction
        if i + 1 < len && s[i + 1] == b'?' {
            i = index_of_pos(&s, i + 2, b"?>").unwrap_or(len) + 2;
            continue;
        }
        // a closing tag: one level up, whatever its name
        if i + 1 < len && s[i + 1] == b'/' {
            depth = depth.saturating_sub(1);
            i = index_of_pos(&s, i + 2, b">").unwrap_or(len) + 1;
            continue;
        }
        // an opening or self-closing tag
        let tag_start = i + 1;
        let mut p = tag_start;
        while p < len && is_tag_name_char(s[p]) {
            p += 1;
        }
        if p == tag_start {
            i += 1;
            continue;
        }
        let tag_end = p;
        let attrs_first = attrs.len();
        let mut self_close = false;
        while p < len {
            while p < len && is_whitespace(s[p]) {
                p += 1;
            }
            if p >= len || s[p] == b'>' {
                break;
            }
            if s[p] == b'/' && p + 1 < len && s[p + 1] == b'>' {
                self_close = true;
                p += 2;
                break;
            }
            let name_start = p;
            while p < len && is_attr_name_char(s[p]) {
                p += 1;
            }
            let name_end = p;
            if name_end == name_start {
                p += 1;
                continue;
            }
            while p < len && is_whitespace(s[p]) {
                p += 1;
            }
            let mut val = (0usize, 0usize);
            if p < len && s[p] == b'=' {
                p += 1;
                while p < len && is_whitespace(s[p]) {
                    p += 1;
                }
                if p < len && (s[p] == b'"' || s[p] == b'\'') {
                    let q = s[p];
                    p += 1;
                    let off = p;
                    while p < len && s[p] != q {
                        p += 1;
                    }
                    val = (off, p - off);
                    if p < len {
                        p += 1;
                    }
                } else {
                    let off = p;
                    while p < len && !is_whitespace(s[p]) && s[p] != b'>' {
                        p += 1;
                    }
                    val = (off, p - off);
                }
            }
            attrs.push(Attr { name: (name_start, name_end - name_start), val });
        }
        if p < len && s[p] == b'>' {
            p += 1;
        }
        let content_off = p;
        let tag_slice = &s[tag_start..tag_end];
        let content_end = if self_close {
            p
        } else if eq_ignore_case(tag_slice, b"script") || eq_ignore_case(tag_slice, b"style") {
            let at = if eq_ignore_case(tag_slice, b"script") { &closes.script } else { &closes.style };
            first_from(at, p).unwrap_or(len)
        } else if is_void_tag(tag_slice) {
            p
        } else {
            depth += 1;
            closes.matching(p, tag_slice).unwrap_or(len)
        };
        elements.push(Element {
            tag: (tag_start, tag_end - tag_start),
            content: (content_off, content_end - p),
            depth,
            attrs: (attrs_first, attrs.len() - attrs_first),
        });
        i = p;
    }
    Doc { source: s, elements, attrs }
}

/// Zig's `std.mem.indexOfPos`: the first `needle` at or after `start`.
fn index_of_pos(h: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    if needle.len() > h.len() || start > h.len() - needle.len() {
        return None;
    }
    h[start..].windows(needle.len()).position(|w| w == needle).map(|k| k + start)
}

/// Every closing tag of a source, listed in one pass. An element ends at the first closing tag of its name, and searching
/// the source again for each element took a time that grew with the square of the page: 200 KB of `<p>` never closed took
/// 2.3 s, and 1 MB of nested tags 46 s (SECURITY-HTMLCOST-01, 2026-12-28).
struct Closes {
    /// the places of each name's closing tags, in order; the name in lower case
    by_name: HashMap<Vec<u8>, Vec<usize>>,
    /// the places of `</script` and of `</style`, as written: what ends a script or a style body
    script: Vec<usize>,
    style: Vec<usize>,
}

impl Closes {
    fn of(src: &[u8]) -> Closes {
        let mut c = Closes { by_name: HashMap::new(), script: Vec::new(), style: Vec::new() };
        let mut i = 0usize;
        while i + 1 < src.len() {
            if src[i] != b'<' || src[i + 1] != b'/' {
                i += 1;
                continue;
            }
            if starts_with(src, i, b"</script") {
                c.script.push(i);
            } else if starts_with(src, i, b"</style") {
                c.style.push(i);
            }
            let first = i + 2;
            let mut p = first;
            while p < src.len() && is_tag_name_char(src[p]) {
                p += 1;
            }
            if p > first {
                c.by_name.entry(src[first..p].to_ascii_lowercase()).or_default().push(i);
            }
            // a name holds no `<`, so the next closing tag begins at p at the earliest
            i = p;
        }
        c
    }

    /// The place of the first closing tag of `tag` at or after `start`, the case of the letters set aside.
    fn matching(&self, start: usize, tag: &[u8]) -> Option<usize> {
        first_from(self.by_name.get(&tag.to_ascii_lowercase())?, start)
    }
}

/// The first of these places, in rising order, at or after `start`.
fn first_from(places: &[usize], start: usize) -> Option<usize> {
    places.get(places.partition_point(|&x| x < start)).copied()
}

/// `extractText`: the bytes outside tags, the bodies of script and style left out.
fn extract_text(slice: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut in_tag = false;
    let mut skip = false;
    for (i, &c) in slice.iter().enumerate() {
        if c == b'<' {
            if starts_with_ignore_case(slice, i, b"<script") || starts_with_ignore_case(slice, i, b"<style") {
                skip = true;
                in_tag = true;
                continue;
            }
            if starts_with_ignore_case(slice, i, b"</script") || starts_with_ignore_case(slice, i, b"</style") {
                skip = false;
            }
            in_tag = true;
            continue;
        }
        if c == b'>' {
            in_tag = false;
            continue;
        }
        if in_tag || skip {
            continue;
        }
        out.push(c);
    }
    out
}

fn starts_with(h: &[u8], off: usize, needle: &[u8]) -> bool {
    off + needle.len() <= h.len() && &h[off..off + needle.len()] == needle
}

fn starts_with_ignore_case(h: &[u8], off: usize, needle: &[u8]) -> bool {
    off + needle.len() <= h.len() && eq_ignore_case(&h[off..off + needle.len()], needle)
}

/// `eqIgnoreCase`, through ascii.zig's `lower`: A to Z set to a to z, every other byte as it is.
fn eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_ascii_lowercase() == y.to_ascii_lowercase())
}

fn is_tag_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn is_attr_name_char(c: u8) -> bool {
    is_tag_name_char(c) || c == b':'
}

fn is_whitespace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_void_tag(name: &[u8]) -> bool {
    const VOIDS: [&[u8]; 14] = [
        b"area", b"base", b"br", b"col", b"embed", b"hr", b"img", b"input", b"link", b"meta", b"param", b"source",
        b"track", b"wbr",
    ];
    VOIDS.iter().any(|v| eq_ignore_case(name, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(s: &str) -> Doc {
        parse(s.as_bytes()).unwrap()
    }

    /// The search the parser made for each element before `Closes`: Zig's `findMatchingClose`.
    fn searched_close(src: &[u8], start: usize, tag: &[u8]) -> Option<usize> {
        let mut i = start;
        while i < src.len() {
            if src[i] == b'<' && i + 1 < src.len() && src[i + 1] == b'/' {
                let name_start = i + 2;
                let mut p = name_start;
                while p < src.len() && is_tag_name_char(src[p]) {
                    p += 1;
                }
                if eq_ignore_case(&src[name_start..p], tag) {
                    return Some(i);
                }
            }
            i += 1;
        }
        None
    }

    #[test]
    fn a_closing_tag_is_found_where_the_search_found_it() {
        const PARTS: [&str; 22] = [
            "<", "</", "</p", "</P>", "</p>", "</div>", "</DIV ", "</script", "</SCRIPT>", "</style", "</scripty>", "p", "x",
            ">", " ", "/", "<p>", "<!--", "-->", "</-", "</a:b>", "\u{e9}",
        ];
        const TAGS: [&[u8]; 7] = [b"p", b"P", b"div", b"script", b"scripty", b"-", b"a"];
        let mut seed = 20_261_228_u64;
        let mut found = 0;
        for _ in 0..20_000 {
            let mut doc = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                doc.push_str(PARTS[usize::try_from((seed >> 33) % 22).unwrap()]);
            }
            let src = doc.as_bytes();
            let closes = Closes::of(src);
            for start in [0, src.len() / 3, src.len() / 2, src.len()] {
                for tag in TAGS {
                    let want = searched_close(src, start, tag);
                    assert_eq!(closes.matching(start, tag), want, "{doc:?} from {start}, {tag:?}");
                    found += usize::from(want.is_some());
                }
                assert_eq!(first_from(&closes.script, start), index_of_pos(src, start, b"</script"), "{doc:?}");
                assert_eq!(first_from(&closes.style, start), index_of_pos(src, start, b"</style"), "{doc:?}");
            }
        }
        assert!(found > 50_000, "the random documents close too few tags to compare: {found}");
    }

    #[test]
    fn the_test_blocks_of_html_dom_zig() {
        let d = doc("<html><body><p>one</p><p>two</p></body></html>");
        assert_eq!(count_by_tag(Some(&d), b"p"), 2);
        assert_eq!(count_by_tag(Some(&d), b"BODY"), 1);
        let d = doc("<a href=\"x\">one</a><a href='y'>two</a>");
        assert_eq!(attr_of_tag(Some(&d), b"a", 2, b"href"), b"y".to_vec());
        let d = doc("<p>top</p><script>var x = 1;</script><p>bottom</p>");
        assert_eq!(all_text(Some(&d)), b"topbottom".to_vec());
        let d = doc("<ul><li>a</li><li>b</li><li>c</li></ul>");
        assert_eq!(children_count(Some(&d), 1), 3);
        assert_eq!((child_at(Some(&d), 1, 1), child_at(Some(&d), 1, 3), child_at(Some(&d), 1, 4)), (2, 4, 0));
        assert_eq!(parent_of(Some(&d), 3), 1);
    }

    #[test]
    fn the_quirks_the_guard_asks() {
        let d = doc("<div><br><p>x</p></div>");
        assert_eq!((children_count(Some(&d), 1), parent_of(Some(&d), 2), parent_of(Some(&d), 3)), (1, 0, 1));
        let d = doc("<script>if (a<b) x</script>");
        assert_eq!(count(Some(&d)), 2);
        assert_eq!(text_of_tag(Some(&d), b"script", 1), b"if (a".to_vec());
        assert_eq!(all_text(Some(&d)), b"".to_vec());
        let d = doc("<P class=\"k\"></P><p class=\"k\"></p>");
        assert_eq!(class_pairs(Some(&d), b"k"), vec![(b"P".to_vec(), 1), (b"p".to_vec(), 2)]);
        let d = doc("<a x=1 y='2' z = \"3\" w>t</a>");
        assert_eq!(attr_of_tag(Some(&d), b"a", 1, b"z"), b"3".to_vec());
        assert_eq!(attr_of_tag(Some(&d), b"a", 1, b"w"), b"".to_vec());
    }
}
