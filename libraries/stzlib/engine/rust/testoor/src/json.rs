//! The JSON reader testoor's requests are read with, ported from `engine/src/testoor_json.zig` at stzlib 9f08c4dec: a
//! reader that tolerates what the Ring writer produces. It accepts any byte inside a string, decodes the standard
//! escapes (\uXXXX and surrogate pairs; a lone surrogate kept as its three bytes; an unknown escape as the byte after
//! the backslash), keeps object members in the order they were written, and reads a number as an f64. It reads; it
//! does not validate.
//!
//! The one difference from the Zig column: the Zig reader recurses once per nesting level, so a deeply nested request
//! runs out of the host's stack. This one keeps its own stack, and holds the document in one vector of values, so a
//! deep document is also freed without recursion.

/// One value of the document; a container holds its members' indexes.
pub enum Node {
    Null,
    Bool(bool),
    Num(f64),
    Str(Vec<u8>),
    Arr(Vec<usize>),
    Obj(Vec<(Vec<u8>, usize)>),
}

/// The document is not JSON (the Zig's error.BadJson).
#[derive(Debug)]
pub struct BadJson;

pub struct Doc {
    nodes: Vec<Node>,
    root: usize,
}

impl Doc {
    pub fn root(&self) -> Value<'_> {
        Value { doc: self, i: self.root }
    }
}

/// A value of a document, with the accessors testoor_json.zig's Value offers.
#[derive(Clone, Copy)]
pub struct Value<'a> {
    doc: &'a Doc,
    i: usize,
}

impl<'a> Value<'a> {
    fn node(&self) -> &'a Node {
        &self.doc.nodes[self.i]
    }

    /// the first member named `key` of an object; None for a key it lacks, and for any other value
    pub fn get(&self, key: &[u8]) -> Option<Value<'a>> {
        match self.node() {
            Node::Obj(pairs) => {
                pairs.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| Value { doc: self.doc, i: *v })
            }
            _ => None,
        }
    }

    /// a string's bytes; "" for any other value
    pub fn str_(&self) -> &'a [u8] {
        match self.node() {
            Node::Str(s) => s,
            _ => b"",
        }
    }

    /// a number truncated toward zero when it is finite and below 9e18 in magnitude, a boolean as 1 or 0, else 0
    pub fn int_(&self) -> i64 {
        match self.node() {
            Node::Num(n) if n.is_finite() && n.abs() < 9.0e18 => stz_seam::exact_i64(n.trunc()).unwrap_or(0),
            Node::Bool(b) => i64::from(*b),
            _ => 0,
        }
    }

    pub fn num_(&self) -> f64 {
        match self.node() {
            Node::Num(n) => *n,
            Node::Bool(true) => 1.0,
            _ => 0.0,
        }
    }

    pub fn truthy(&self) -> bool {
        match self.node() {
            Node::Num(n) => *n != 0.0,
            Node::Bool(b) => *b,
            _ => false,
        }
    }

    /// an array's items; none for any other value
    pub fn items(&self) -> Vec<Value<'a>> {
        self.arr().unwrap_or_default()
    }

    /// an array's items, or None for any other value
    pub fn arr(&self) -> Option<Vec<Value<'a>>> {
        match self.node() {
            Node::Arr(x) => Some(x.iter().map(|&i| Value { doc: self.doc, i }).collect()),
            _ => None,
        }
    }

    /// an object's members in the order written, or None for any other value
    pub fn pairs(&self) -> Option<Vec<(&'a [u8], Value<'a>)>> {
        match self.node() {
            Node::Obj(p) => Some(p.iter().map(|(k, i)| (k.as_slice(), Value { doc: self.doc, i: *i })).collect()),
            _ => None,
        }
    }

    /// a number, or None for any other value
    pub fn num(&self) -> Option<f64> {
        match self.node() {
            Node::Num(n) => Some(*n),
            _ => None,
        }
    }

    /// a string's bytes, or None for any other value
    pub fn str_opt(&self) -> Option<&'a [u8]> {
        match self.node() {
            Node::Str(s) => Some(s),
            _ => None,
        }
    }

    /// a boolean, or None for any other value
    pub fn bool_opt(&self) -> Option<bool> {
        match self.node() {
            Node::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self.node(), Node::Null)
    }
}

struct P<'s> {
    s: &'s [u8],
    i: usize,
    nodes: Vec<Node>,
}

/// UTF-8 of a code point up to U+FFFF or of a surrogate pair's value; a lone surrogate as its three bytes, as the Zig's
/// tolerant fallback writes them.
fn push_cp(out: &mut Vec<u8>, cp: u32) {
    if let Some(ch) = char::from_u32(cp) {
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        return;
    }
    // a surrogate half (the only code point the reader can produce that is no scalar value)
    let b = |x: u32| u8::try_from(x).unwrap_or(0);
    out.push(b(0xE0 | (cp >> 12)));
    out.push(b(0x80 | ((cp >> 6) & 0x3F)));
    out.push(b(0x80 | (cp & 0x3F)));
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn add(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    fn word(&mut self, w: &[u8]) -> Result<(), BadJson> {
        if self.i + w.len() > self.s.len() || &self.s[self.i..self.i + w.len()] != w {
            return Err(BadJson);
        }
        self.i += w.len();
        Ok(())
    }

    fn number(&mut self) -> Result<f64, BadJson> {
        let start = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
            self.i += 1;
        }
        if self.i == start {
            return Err(BadJson);
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).map_err(|_| BadJson)?;
        t.parse::<f64>().map_err(|_| BadJson)
    }

    fn hex4(&mut self) -> Result<u32, BadJson> {
        if self.i + 4 > self.s.len() {
            return Err(BadJson);
        }
        let n = crate::text::zig_parse_uint(&self.s[self.i..self.i + 4], 16, 0x1F_FFFF).ok_or(BadJson)?;
        self.i += 4;
        u32::try_from(n).map_err(|_| BadJson)
    }

    fn string(&mut self) -> Result<Vec<u8>, BadJson> {
        self.i += 1; // the opening quote
        let mut out = Vec::new();
        loop {
            let ch = *self.s.get(self.i).ok_or(BadJson)?;
            self.i += 1;
            if ch == b'"' {
                break;
            }
            if ch != b'\\' {
                out.push(ch);
                continue;
            }
            let e = *self.s.get(self.i).ok_or(BadJson)?;
            self.i += 1;
            match e {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'u' => {
                    let mut cp = self.hex4()?;
                    if (0xD800..=0xDBFF).contains(&cp)
                        && self.i + 1 < self.s.len()
                        && self.s[self.i] == b'\\'
                        && self.s[self.i + 1] == b'u'
                    {
                        self.i += 2;
                        let lo = self.hex4()?;
                        if (0xDC00..=0xDFFF).contains(&lo) {
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        }
                    }
                    push_cp(&mut out, cp);
                }
                // / \ " and any other byte: the byte itself
                _ => out.push(e),
            }
        }
        Ok(out)
    }

    /// A key after `{` or `,`: whitespace, a string, whitespace, a colon.
    fn key(&mut self) -> Result<Vec<u8>, BadJson> {
        self.ws();
        if self.s.get(self.i) != Some(&b'"') {
            return Err(BadJson);
        }
        let k = self.string()?;
        self.ws();
        if self.s.get(self.i) != Some(&b':') {
            return Err(BadJson);
        }
        self.i += 1;
        Ok(k)
    }
}

/// A container being read: its node, and for an object the key of the value being read.
struct Open {
    node: usize,
    key: Option<Vec<u8>>,
}

/// Reads a whole document: one value, then whitespace to the end.
pub fn parse(text: &[u8]) -> Result<Doc, BadJson> {
    let mut p = P { s: text, i: 0, nodes: Vec::new() };
    let mut stack: Vec<Open> = Vec::new();
    let root = 'doc: loop {
        // one value
        p.ws();
        let c = *p.s.get(p.i).ok_or(BadJson)?;
        let mut value = match c {
            b'{' => {
                p.i += 1;
                let o = p.add(Node::Obj(Vec::new()));
                p.ws();
                if p.s.get(p.i) == Some(&b'}') {
                    p.i += 1;
                    o
                } else {
                    let k = p.key()?;
                    stack.push(Open { node: o, key: Some(k) });
                    continue;
                }
            }
            b'[' => {
                p.i += 1;
                let a = p.add(Node::Arr(Vec::new()));
                p.ws();
                if p.s.get(p.i) == Some(&b']') {
                    p.i += 1;
                    a
                } else {
                    stack.push(Open { node: a, key: None });
                    continue;
                }
            }
            b'"' => {
                let s = p.string()?;
                p.add(Node::Str(s))
            }
            b't' => {
                p.word(b"true")?;
                p.add(Node::Bool(true))
            }
            b'f' => {
                p.word(b"false")?;
                p.add(Node::Bool(false))
            }
            b'n' => {
                p.word(b"null")?;
                p.add(Node::Null)
            }
            _ => {
                let n = p.number()?;
                p.add(Node::Num(n))
            }
        };
        // the value goes into its container; a closed container goes into its own
        loop {
            let Some(top) = stack.last_mut() else { break 'doc value };
            match top.key.take() {
                Some(k) => {
                    if let Node::Obj(pairs) = &mut p.nodes[top.node] {
                        pairs.push((k, value));
                    }
                }
                None => {
                    if let Node::Arr(items) = &mut p.nodes[top.node] {
                        items.push(value);
                    }
                }
            }
            let is_obj = matches!(p.nodes[top.node], Node::Obj(_));
            p.ws();
            let ch = *p.s.get(p.i).ok_or(BadJson)?;
            p.i += 1;
            if ch == b',' {
                if is_obj {
                    let k = p.key()?;
                    if let Some(top) = stack.last_mut() {
                        top.key = Some(k);
                    }
                }
                continue 'doc;
            }
            if (is_obj && ch == b'}') || (!is_obj && ch == b']') {
                let done = stack.pop().map(|o| o.node).unwrap_or(value);
                value = done;
                continue;
            }
            return Err(BadJson);
        }
    };
    p.ws();
    if p.i != text.len() {
        return Err(BadJson);
    }
    Ok(Doc { nodes: p.nodes, root })
}
