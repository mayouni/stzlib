//! The json group, ported from `engine/src/json.zig` and `ring_bridge_json.zig` at stzlib 9f08c4dec, together with
//! the parts of Zig 0.15.2's std.json those files call -- the Scanner (`std/json/Scanner.zig`, complete input), the
//! dynamic `Value` parser (`std/json/dynamic.zig`, default options: duplicate keys are an error, numbers parsed) and
//! `Stringify` (minified, and `.indent_4`) -- carried state for state, so the same documents are accepted, the same
//! errors named ("SyntaxError", "UnexpectedEndOfInput", "DuplicateField") and the same text written.
//!
//! HOW A NUMBER IS HELD, as std.json's `Value.parseFromNumberSlice`: a number written like an integer (no `.`, `e`,
//! `E`, and not `-0`) is an i64 when it fits, else its source text; any other number is an f64 when it is finite, else
//! its source text (1e400). It is written back as it was held: the i64 in decimal, the f64 in its shortest round-trip
//! decimal digits without an exponent (Zig's `{}` of an f64, and Rust's `{}`), the source text as it was.
//!
//! Differences from the Zig column, each in the batch report:
//! * get_string, array_at_string and keys answer the text whole; the Zig bridge copies them through 4,096-byte
//!   buffers and answers an EMPTY text past them;
//! * to_string, to_string_pretty and filter_features write a document nested deeper than 256 levels; Zig's
//!   Stringify, in ReleaseSafe, keeps its nesting in a fixed 256-bit stack and stops the host at level 257;
//! * get_int and array_at_int refuse a number that has no i64 value (a float past i64's range, an integer past it,
//!   1e400); the Zig stops the host on the float (`@intFromFloat`) and answers 0 for the others;
//! * an integer answer crosses exactly (the Zig bridge answers a double, which rounds past 2^53);
//! * the document is held in one vector of nodes, so a deep document is freed, walked and written without recursion;
//! * the C exports of `stz_json_entry.zig` are not carried: no engine library and no library file calls them
//!   (engine.zig exports the same names from its own copy of json.zig).

use std::collections::HashMap;

// ---- the document ----------------------------------------------------------------------------------------------------

/// One JSON value. A container holds the indexes of its children in the document's node vector.
pub enum Node {
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    /// a number neither an i64 nor a finite f64 holds, as its source text
    NumberString(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<usize>),
    Object(Obj),
}

/// An object: its members in the order they were read (std.json's ObjectMap is a StringArrayHashMap), and an index
/// by key.
pub struct Obj {
    entries: Vec<(Vec<u8>, usize)>,
    index: HashMap<Vec<u8>, usize>,
}

impl Obj {
    fn new() -> Obj {
        Obj { entries: Vec::new(), index: HashMap::new() }
    }

    /// The members, in the order they were read: each key and its value's node index.
    pub fn entries(&self) -> &[(Vec<u8>, usize)] {
        &self.entries
    }

    /// The value of `key`, as a node index.
    pub fn get(&self, key: &[u8]) -> Option<usize> {
        self.index.get(key).and_then(|&i| self.entries.get(i)).map(|e| e.1)
    }

    fn contains(&self, key: &[u8]) -> bool {
        self.index.contains_key(key)
    }

    fn put(&mut self, key: Vec<u8>, value: usize) {
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
    }
}

/// A parsed document: every node, and the root's index.
pub struct Doc {
    nodes: Vec<Node>,
    root: usize,
}

impl Doc {
    pub fn root(&self) -> &Node {
        &self.nodes[self.root]
    }

    pub fn node(&self, i: usize) -> &Node {
        &self.nodes[i]
    }

    pub fn root_index(&self) -> usize {
        self.root
    }
}

/// Why a text is not a JSON document, named as Zig's `@errorName` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    Syntax,
    UnexpectedEnd,
    DuplicateField,
}

impl ParseError {
    pub fn name(self) -> &'static str {
        match self {
            ParseError::Syntax => "SyntaxError",
            ParseError::UnexpectedEnd => "UnexpectedEndOfInput",
            ParseError::DuplicateField => "DuplicateField",
        }
    }
}

type Res<T> = Result<T, ParseError>;

// ---- the scanner (std/json/Scanner.zig over a complete input) ----------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum State {
    Value,
    PostValue,
    ObjectStart,
    ObjectPostComma,
    ArrayStart,
}

enum Token {
    ObjectBegin,
    ObjectEnd,
    ArrayBegin,
    ArrayEnd,
    True,
    False,
    Null,
    /// the number's span in the input
    Number(usize, usize),
    Str(Vec<u8>),
    End,
}

const OBJECT: bool = true;
const ARRAY: bool = false;

struct Scanner<'a> {
    input: &'a [u8],
    cursor: usize,
    state: State,
    /// the open containers, OBJECT or ARRAY (Zig's BitStack)
    stack: Vec<bool>,
    string_is_object_key: bool,
}

fn hex(c: u8) -> Option<u16> {
    match c {
        b'0'..=b'9' => Some(u16::from(c - b'0')),
        b'A'..=b'F' => Some(u16::from(c - b'A' + 10)),
        b'a'..=b'f' => Some(u16::from(c - b'a' + 10)),
        _ => None,
    }
}

/// The UTF-8 bytes of a Unicode scalar value.
fn push_utf8(out: &mut Vec<u8>, cp: u32) {
    if let Some(ch) = char::from_u32(cp) {
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }
}

impl<'a> Scanner<'a> {
    fn new(input: &'a [u8]) -> Scanner<'a> {
        Scanner { input, cursor: 0, state: State::Value, stack: Vec::new(), string_is_object_key: false }
    }

    fn skip_whitespace(&mut self) {
        while self.cursor < self.input.len() && matches!(self.input[self.cursor], b' ' | b'\t' | b'\r' | b'\n') {
            self.cursor += 1;
        }
    }

    fn expect_byte(&self) -> Res<u8> {
        self.input.get(self.cursor).copied().ok_or(ParseError::UnexpectedEnd)
    }

    fn skip_whitespace_expect_byte(&mut self) -> Res<u8> {
        self.skip_whitespace();
        self.expect_byte()
    }

    /// true at the end of the document; an error when the input ends inside a container, or goes on after the
    /// top-level value
    fn skip_whitespace_check_end(&mut self) -> Res<bool> {
        self.skip_whitespace();
        if self.cursor >= self.input.len() {
            if self.stack.is_empty() {
                return Ok(true);
            }
            return Err(ParseError::UnexpectedEnd);
        }
        if self.stack.is_empty() {
            return Err(ParseError::Syntax);
        }
        Ok(false)
    }

    fn next(&mut self) -> Res<Token> {
        loop {
            match self.state {
                State::Value => match self.skip_whitespace_expect_byte()? {
                    b'{' => {
                        self.stack.push(OBJECT);
                        self.cursor += 1;
                        self.state = State::ObjectStart;
                        return Ok(Token::ObjectBegin);
                    }
                    b'[' => {
                        self.stack.push(ARRAY);
                        self.cursor += 1;
                        self.state = State::ArrayStart;
                        return Ok(Token::ArrayBegin);
                    }
                    b'"' => {
                        self.cursor += 1;
                        return self.string();
                    }
                    b'-' | b'0'..=b'9' => return self.number(),
                    b't' => return self.literal(b"true", Token::True),
                    b'f' => return self.literal(b"false", Token::False),
                    b'n' => return self.literal(b"null", Token::Null),
                    _ => return Err(ParseError::Syntax),
                },
                State::PostValue => {
                    if self.skip_whitespace_check_end()? {
                        return Ok(Token::End);
                    }
                    let c = self.input[self.cursor];
                    if self.string_is_object_key {
                        self.string_is_object_key = false;
                        if c == b':' {
                            self.cursor += 1;
                            self.state = State::Value;
                            continue;
                        }
                        return Err(ParseError::Syntax);
                    }
                    match c {
                        b'}' => {
                            if self.stack.pop() != Some(OBJECT) {
                                return Err(ParseError::Syntax);
                            }
                            self.cursor += 1;
                            return Ok(Token::ObjectEnd);
                        }
                        b']' => {
                            if self.stack.pop() != Some(ARRAY) {
                                return Err(ParseError::Syntax);
                            }
                            self.cursor += 1;
                            return Ok(Token::ArrayEnd);
                        }
                        b',' => {
                            self.state =
                                if self.stack.last() == Some(&OBJECT) { State::ObjectPostComma } else { State::Value };
                            self.cursor += 1;
                            continue;
                        }
                        _ => return Err(ParseError::Syntax),
                    }
                }
                State::ObjectStart => match self.skip_whitespace_expect_byte()? {
                    b'"' => {
                        self.cursor += 1;
                        self.string_is_object_key = true;
                        return self.string();
                    }
                    b'}' => {
                        self.cursor += 1;
                        self.stack.pop();
                        self.state = State::PostValue;
                        return Ok(Token::ObjectEnd);
                    }
                    _ => return Err(ParseError::Syntax),
                },
                State::ObjectPostComma => match self.skip_whitespace_expect_byte()? {
                    b'"' => {
                        self.cursor += 1;
                        self.string_is_object_key = true;
                        return self.string();
                    }
                    _ => return Err(ParseError::Syntax),
                },
                State::ArrayStart => {
                    if self.skip_whitespace_expect_byte()? == b']' {
                        self.cursor += 1;
                        self.stack.pop();
                        self.state = State::PostValue;
                        return Ok(Token::ArrayEnd);
                    }
                    self.state = State::Value;
                }
            }
        }
    }

    /// true, false or null, its first letter at the cursor
    fn literal(&mut self, word: &[u8], token: Token) -> Res<Token> {
        self.cursor += 1;
        for &want in &word[1..] {
            if self.expect_byte()? != want {
                return Err(ParseError::Syntax);
            }
            self.cursor += 1;
        }
        self.state = State::PostValue;
        Ok(token)
    }

    /// The byte at the cursor when there is one: None at the end of the input.
    fn peek(&self) -> Option<u8> {
        self.input.get(self.cursor).copied()
    }

    /// A number, its first byte (- or a digit) at the cursor: the states number_minus to number_exp.
    fn number(&mut self) -> Res<Token> {
        let start = self.cursor;
        let first = self.input[self.cursor];
        self.cursor += 1;
        // number_minus
        let leading = if first == b'-' {
            match self.peek() {
                None => return Err(ParseError::UnexpectedEnd),
                Some(b'0') => {
                    self.cursor += 1;
                    b'0'
                }
                Some(b'1'..=b'9') => {
                    self.cursor += 1;
                    b'1'
                }
                Some(_) => return Err(ParseError::Syntax),
            }
        } else {
            first
        };
        // number_leading_zero or number_int
        if leading == b'0' {
            match self.peek() {
                Some(b'.') => {
                    self.cursor += 1;
                    return self.number_post_dot(start);
                }
                Some(b'e' | b'E') => {
                    self.cursor += 1;
                    return self.number_post_e(start);
                }
                _ => return Ok(self.number_done(start)),
            }
        }
        loop {
            match self.peek() {
                Some(b'0'..=b'9') => self.cursor += 1,
                Some(b'.') => {
                    self.cursor += 1;
                    return self.number_post_dot(start);
                }
                Some(b'e' | b'E') => {
                    self.cursor += 1;
                    return self.number_post_e(start);
                }
                _ => return Ok(self.number_done(start)),
            }
        }
    }

    fn number_post_dot(&mut self, start: usize) -> Res<Token> {
        match self.peek() {
            None => return Err(ParseError::UnexpectedEnd),
            Some(b'0'..=b'9') => self.cursor += 1,
            Some(_) => return Err(ParseError::Syntax),
        }
        // number_frac
        loop {
            match self.peek() {
                Some(b'0'..=b'9') => self.cursor += 1,
                Some(b'e' | b'E') => {
                    self.cursor += 1;
                    return self.number_post_e(start);
                }
                _ => return Ok(self.number_done(start)),
            }
        }
    }

    fn number_post_e(&mut self, start: usize) -> Res<Token> {
        match self.peek() {
            None => return Err(ParseError::UnexpectedEnd),
            Some(b'0'..=b'9') => self.cursor += 1,
            Some(b'+' | b'-') => {
                self.cursor += 1;
                // number_post_e_sign
                match self.peek() {
                    None => return Err(ParseError::UnexpectedEnd),
                    Some(b'0'..=b'9') => self.cursor += 1,
                    Some(_) => return Err(ParseError::Syntax),
                }
            }
            Some(_) => return Err(ParseError::Syntax),
        }
        // number_exp
        while let Some(b'0'..=b'9') = self.peek() {
            self.cursor += 1;
        }
        Ok(self.number_done(start))
    }

    fn number_done(&mut self, start: usize) -> Token {
        self.state = State::PostValue;
        Token::Number(start, self.cursor)
    }

    /// One more byte of a UTF-8 sequence, which must be in `lo..=hi`.
    fn continuation(&mut self, out: &mut Vec<u8>, lo: u8, hi: u8) -> Res<()> {
        let Some(b) = self.peek() else { return Err(ParseError::UnexpectedEnd) };
        if b < lo || b > hi {
            return Err(ParseError::Syntax);
        }
        out.push(b);
        self.cursor += 1;
        Ok(())
    }

    /// Four hexadecimal digits of a \u escape.
    fn hex4(&mut self) -> Res<u16> {
        let mut v: u16 = 0;
        for _ in 0..4 {
            let Some(c) = self.peek() else { return Err(ParseError::UnexpectedEnd) };
            let d = hex(c).ok_or(ParseError::Syntax)?;
            v = (v << 4) | d;
            self.cursor += 1;
        }
        Ok(v)
    }

    /// The low half after a high surrogate: \, u, D or d, then C to F (either case), then two hexadecimal digits.
    fn low_surrogate(&mut self) -> Res<u16> {
        for want in [b'\\', b'u'] {
            match self.peek() {
                None => return Err(ParseError::UnexpectedEnd),
                Some(c) if c == want => self.cursor += 1,
                Some(_) => return Err(ParseError::Syntax),
            }
        }
        match self.peek() {
            None => return Err(ParseError::UnexpectedEnd),
            Some(b'D' | b'd') => self.cursor += 1,
            Some(_) => return Err(ParseError::Syntax),
        }
        let mut v: u16 = 0xD << 12;
        match self.peek() {
            None => return Err(ParseError::UnexpectedEnd),
            Some(c @ (b'C'..=b'F' | b'c'..=b'f')) => {
                v |= hex(c).ok_or(ParseError::Syntax)? << 8;
                self.cursor += 1;
            }
            Some(_) => return Err(ParseError::Syntax),
        }
        for shift in [4u16, 0] {
            let Some(c) = self.peek() else { return Err(ParseError::UnexpectedEnd) };
            v |= hex(c).ok_or(ParseError::Syntax)? << shift;
            self.cursor += 1;
        }
        Ok(v)
    }

    /// A string, the cursor just past its opening quote: its bytes with every escape read, UTF-8 checked.
    fn string(&mut self) -> Res<Token> {
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(b) = self.peek() else { return Err(ParseError::UnexpectedEnd) };
            match b {
                0x00..=0x1F => return Err(ParseError::Syntax), // a bare control code
                b'"' => {
                    self.cursor += 1;
                    self.state = State::PostValue;
                    return Ok(Token::Str(out));
                }
                b'\\' => {
                    self.cursor += 1;
                    let Some(c) = self.peek() else { return Err(ParseError::UnexpectedEnd) };
                    self.cursor += 1;
                    match c {
                        b'"' | b'\\' | b'/' => out.push(c),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let u1 = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&u1) {
                                let u2 = self.low_surrogate()?;
                                let cp = 0x10000 + ((u32::from(u1) - 0xD800) << 10) + (u32::from(u2) - 0xDC00);
                                push_utf8(&mut out, cp);
                            } else if (0xDC00..=0xDFFF).contains(&u1) {
                                return Err(ParseError::Syntax); // a low half with no high half before it
                            } else {
                                push_utf8(&mut out, u32::from(u1));
                            }
                        }
                        _ => return Err(ParseError::Syntax),
                    }
                }
                0x20..=0x7F => {
                    out.push(b);
                    self.cursor += 1;
                }
                0xC2..=0xDF => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xE0 => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0xA0, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xE1..=0xEC | 0xEE..=0xEF => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xED => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x80, 0x9F)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xF0 => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x90, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xF1..=0xF3 => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                0xF4 => {
                    out.push(b);
                    self.cursor += 1;
                    self.continuation(&mut out, 0x80, 0x8F)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                    self.continuation(&mut out, 0x80, 0xBF)?;
                }
                _ => return Err(ParseError::Syntax), // 0x80..0xC1, 0xF5..0xFF: no UTF-8 sequence starts so
            }
        }
    }
}

// ---- the value parser (std/json/dynamic.zig: jsonParse and handleCompleteValue) ---------------------------------

/// std.json's `Value.parseFromNumberSlice`.
fn number_node(s: &[u8]) -> Node {
    let like_integer = s != b"-0" && !s.iter().any(|&c| c == b'.' || c == b'e' || c == b'E');
    // the scanner let through ASCII digits, signs, a point and e only
    let text = std::str::from_utf8(s).unwrap_or("");
    if !like_integer {
        return match text.parse::<f64>() {
            Ok(f) if f.is_finite() => Node::Float(f),
            _ => Node::NumberString(s.to_vec()),
        };
    }
    match text.parse::<i64>() {
        Ok(i) => Node::Integer(i),
        Err(_) => Node::NumberString(s.to_vec()),
    }
}

/// A container being read: an array, or an object with the key whose value comes next.
enum Frame {
    Array(usize),
    Key(usize, Vec<u8>),
}

struct Builder<'a> {
    sc: Scanner<'a>,
    nodes: Vec<Node>,
    stack: Vec<Frame>,
}

impl Builder<'_> {
    fn add(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    /// handleCompleteValue: the value goes into the open container; answers the root when the document is complete.
    fn complete(&mut self, value: usize) -> Res<Option<usize>> {
        let mut value = value;
        loop {
            match self.stack.pop() {
                None => return Ok(Some(value)),
                Some(Frame::Array(arr)) => {
                    if let Node::Array(items) = &mut self.nodes[arr] {
                        items.push(value);
                    }
                    self.stack.push(Frame::Array(arr));
                    return Ok(None);
                }
                Some(Frame::Key(obj, key)) => {
                    if let Node::Object(o) = &mut self.nodes[obj] {
                        if o.contains(&key) {
                            return Err(ParseError::DuplicateField);
                        }
                        o.put(key, value);
                    }
                    match self.sc.next()? {
                        Token::ObjectEnd => {
                            value = obj;
                            continue;
                        }
                        Token::Str(next_key) => {
                            self.stack.push(Frame::Key(obj, next_key));
                            return Ok(None);
                        }
                        _ => return Err(ParseError::Syntax),
                    }
                }
            }
        }
    }
}

/// Parses a whole document, as std.json.parseFromSlice(std.json.Value, ...) with its default options.
pub fn parse_doc(input: &[u8]) -> Result<Doc, ParseError> {
    let mut b = Builder { sc: Scanner::new(input), nodes: Vec::new(), stack: Vec::new() };
    let root = loop {
        let value = match b.sc.next()? {
            Token::Str(s) => b.add(Node::Str(s)),
            Token::Number(x, y) => b.add(number_node(&input[x..y])),
            Token::Null => b.add(Node::Null),
            Token::True => b.add(Node::Bool(true)),
            Token::False => b.add(Node::Bool(false)),
            Token::ObjectBegin => match b.sc.next()? {
                Token::ObjectEnd => b.add(Node::Object(Obj::new())),
                Token::Str(key) => {
                    let o = b.add(Node::Object(Obj::new()));
                    b.stack.push(Frame::Key(o, key));
                    continue;
                }
                _ => return Err(ParseError::Syntax),
            },
            Token::ArrayBegin => {
                let a = b.add(Node::Array(Vec::new()));
                b.stack.push(Frame::Array(a));
                continue;
            }
            Token::ArrayEnd => match b.stack.pop() {
                Some(Frame::Array(a)) => a,
                _ => return Err(ParseError::Syntax),
            },
            Token::ObjectEnd | Token::End => return Err(ParseError::Syntax),
        };
        if let Some(r) = b.complete(value)? {
            break r;
        }
    };
    // after the top-level value only whitespace may follow
    match b.sc.next()? {
        Token::End => Ok(Doc { nodes: b.nodes, root }),
        _ => Err(ParseError::Syntax),
    }
}

// ---- writing a document (std/json/Stringify.zig) -----------------------------------------------------------------

/// A JSON string literal: the quote, the backslash and every byte below 0x20 escaped (\b \f \n \r \t by name, the
/// rest as \u00xx in lower case), every other byte as it is (Stringify's encodeJsonString, escape_unicode off).
fn encode_json_string(s: &[u8], out: &mut Vec<u8>) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(b'"');
    for &c in s {
        match c {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x00..=0x1F => {
                out.extend_from_slice(b"\\u00");
                out.push(HEX[usize::from(c >> 4)]);
                out.push(HEX[usize::from(c & 0xF)]);
            }
            _ => out.push(c),
        }
    }
    out.push(b'"');
}

#[derive(Clone, Copy, PartialEq)]
enum Punct {
    Beginning,
    None,
    Comma,
    Colon,
}

struct Writer {
    out: Vec<u8>,
    pretty: bool,
    level: usize,
    punct: Punct,
}

/// A container being written, and the index of its next member.
enum Open {
    Array(usize, usize),
    Object(usize, usize),
}

impl Writer {
    fn indent(&mut self) {
        if !self.pretty {
            return;
        }
        self.out.push(b'\n');
        self.out.extend(std::iter::repeat_n(b' ', 4 * self.level));
    }

    fn value_start(&mut self) {
        match self.punct {
            Punct::Beginning => {}
            Punct::None => self.indent(),
            Punct::Comma => {
                self.out.push(b',');
                self.indent();
            }
            Punct::Colon => {
                self.out.push(b':');
                if self.pretty {
                    self.out.push(b' ');
                }
            }
        }
    }

    fn scalar(&mut self, text: &[u8]) {
        self.value_start();
        self.out.extend_from_slice(text);
        self.punct = Punct::Comma;
    }

    fn begin(&mut self, open: u8) {
        self.value_start();
        self.out.push(open);
        self.level += 1;
        self.punct = Punct::None;
    }

    fn end(&mut self, close: u8) {
        self.level -= 1;
        if self.punct == Punct::Comma {
            self.indent();
        }
        self.out.push(close);
        self.punct = Punct::Comma;
    }

    fn field(&mut self, key: &[u8]) {
        self.value_start();
        encode_json_string(key, &mut self.out);
        self.punct = Punct::Colon;
    }

    /// Writes node `n`: a scalar whole, a container's opening (its members follow from `stack`).
    fn node(&mut self, doc: &Doc, n: usize, stack: &mut Vec<Open>) {
        match &doc.nodes[n] {
            Node::Null => self.scalar(b"null"),
            Node::Bool(true) => self.scalar(b"true"),
            Node::Bool(false) => self.scalar(b"false"),
            Node::Integer(i) => self.scalar(i.to_string().as_bytes()),
            Node::Float(f) => self.scalar(f.to_string().as_bytes()),
            Node::NumberString(s) => self.scalar(s),
            Node::Str(s) => {
                self.value_start();
                encode_json_string(s, &mut self.out);
                self.punct = Punct::Comma;
            }
            Node::Array(_) => {
                self.begin(b'[');
                stack.push(Open::Array(n, 0));
            }
            Node::Object(_) => {
                self.begin(b'{');
                stack.push(Open::Object(n, 0));
            }
        }
    }
}

/// The document rooted at `root`, written minified or with four spaces of indentation, without recursion.
pub fn stringify(doc: &Doc, root: usize, pretty: bool) -> Vec<u8> {
    let mut w = Writer { out: Vec::new(), pretty, level: 0, punct: Punct::Beginning };
    let mut stack: Vec<Open> = Vec::new();
    w.node(doc, root, &mut stack);
    while let Some(top) = stack.last_mut() {
        match top {
            Open::Array(n, i) => {
                let child = match &doc.nodes[*n] {
                    Node::Array(items) => items.get(*i).copied(),
                    _ => None,
                };
                *i += 1;
                match child {
                    Some(c) => w.node(doc, c, &mut stack),
                    None => {
                        stack.pop();
                        w.end(b']');
                    }
                }
            }
            Open::Object(n, i) => {
                let member = match &doc.nodes[*n] {
                    Node::Object(o) => o.entries.get(*i),
                    _ => None,
                };
                *i += 1;
                match member {
                    Some((k, c)) => {
                        let c = *c;
                        w.field(k);
                        w.node(doc, c, &mut stack);
                    }
                    None => {
                        stack.pop();
                        w.end(b'}');
                    }
                }
            }
        }
    }
    w.out
}

// ---- the handle ------------------------------------------------------------------------------------------------------

/// A parsed text: its document, or the name of the error that stopped the parse.
pub struct Json {
    tree: Option<Doc>,
    error: Vec<u8>,
}

impl Json {
    pub fn tree(&self) -> Option<&Doc> {
        self.tree.as_ref()
    }
}

/// The empty text answers no object (the null handle 0); any other text answers an object, valid or not.
pub fn parse(data: &[u8]) -> Option<Json> {
    if data.is_empty() {
        return None;
    }
    Some(match parse_doc(data) {
        Ok(d) => Json { tree: Some(d), error: Vec::new() },
        Err(e) => Json { tree: None, error: e.name().as_bytes().to_vec() },
    })
}

pub fn free(h: Option<Json>) {
    drop(h);
}

fn root_object(h: Option<&Json>) -> Option<(&Doc, &Obj)> {
    let d = h?.tree.as_ref()?;
    match d.root() {
        Node::Object(o) => Some((d, o)),
        _ => None,
    }
}

fn root_array(h: Option<&Json>) -> Option<(&Doc, &Vec<usize>)> {
    let d = h?.tree.as_ref()?;
    match d.root() {
        Node::Array(a) => Some((d, a)),
        _ => None,
    }
}

/// The member `key` of the root object: None for no handle, an invalid document, a root that is no object, the empty
/// key, or a key it lacks.
fn member<'a>(h: Option<&'a Json>, key: &[u8]) -> Option<&'a Node> {
    let (d, o) = root_object(h)?;
    if key.is_empty() {
        return None;
    }
    o.get(key).map(|i| d.node(i))
}

/// Item `idx`, counted from 1, of the root array.
fn item(h: Option<&Json>, idx: i32) -> Option<&Node> {
    let (d, a) = root_array(h)?;
    if idx < 1 {
        return None;
    }
    let i = usize::try_from(idx - 1).ok()?;
    a.get(i).map(|&n| d.node(n))
}

pub fn is_valid(h: Option<&Json>) -> i32 {
    i32::from(h.is_some_and(|j| j.tree.is_some()))
}

pub fn is_array(h: Option<&Json>) -> i32 {
    i32::from(root_array(h).is_some())
}

pub fn size(h: Option<&Json>) -> usize {
    let Some(d) = h.and_then(|j| j.tree.as_ref()) else { return 0 };
    match d.root() {
        Node::Object(o) => o.entries.len(),
        Node::Array(a) => a.len(),
        _ => 0,
    }
}

pub fn has_key(h: Option<&Json>, key: &[u8]) -> i32 {
    i32::from(member(h, key).is_some())
}

pub fn get_string(h: Option<&Json>, key: &[u8]) -> Vec<u8> {
    match member(h, key) {
        Some(Node::Str(s)) => s.clone(),
        _ => Vec::new(),
    }
}

/// A number as an i64: an integer as it is, a float truncated toward zero (Zig's @intFromFloat); a number with no
/// i64 value is refused; anything else answers 0.
fn int_of(n: Option<&Node>) -> Result<i64, String> {
    match n {
        Some(Node::Integer(i)) => Ok(*i),
        Some(Node::Float(f)) => stz_seam::exact_i64(f.trunc())
            .ok_or_else(|| format!("the number {f} has no 64-bit integer value")),
        Some(Node::NumberString(s)) => {
            Err(format!("the number {} has no 64-bit integer value", String::from_utf8_lossy(s)))
        }
        _ => Ok(0),
    }
}

pub fn get_int(h: Option<&Json>, key: &[u8]) -> Result<i64, String> {
    int_of(member(h, key))
}

pub fn get_bool(h: Option<&Json>, key: &[u8]) -> i32 {
    match member(h, key) {
        Some(Node::Bool(b)) => i32::from(*b),
        _ => -1,
    }
}

pub fn array_at_string(h: Option<&Json>, idx: i32) -> Vec<u8> {
    match item(h, idx) {
        Some(Node::Str(s)) => s.clone(),
        _ => Vec::new(),
    }
}

pub fn array_at_int(h: Option<&Json>, idx: i32) -> Result<i64, String> {
    int_of(item(h, idx))
}

pub fn to_string(h: Option<&Json>) -> Vec<u8> {
    match h.and_then(|j| j.tree.as_ref()) {
        Some(d) => stringify(d, d.root, false),
        None => Vec::new(),
    }
}

pub fn to_string_pretty(h: Option<&Json>) -> Vec<u8> {
    match h.and_then(|j| j.tree.as_ref()) {
        Some(d) => stringify(d, d.root, true),
        None => Vec::new(),
    }
}

/// The root object's keys, in order, one per line.
pub fn keys(h: Option<&Json>) -> Vec<u8> {
    let Some((_, o)) = root_object(h) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, (k, _)) in o.entries.iter().enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(k);
    }
    out
}

/// The name of the error that stopped the parse; empty for a valid document.
pub fn error(h: Option<&Json>) -> Vec<u8> {
    h.map(|j| j.error.clone()).unwrap_or_default()
}

// ---- texts in and out ------------------------------------------------------------------------------------------------

/// std.unicode.utf8ByteSequenceLength
fn sequence_length(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7F => Some(1),
        0xC0..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF7 => Some(4),
        _ => None,
    }
}

/// std.unicode.utf8Decode for 2 to 4 bytes: None for a byte that is no continuation, an overlong form, a surrogate
/// half, or a value past U+10FFFF.
fn decode(s: &[u8]) -> Option<u32> {
    let cont = |b: u8| b & 0xC0 == 0x80;
    match s.len() {
        2 => {
            if !cont(s[1]) {
                return None;
            }
            let v = (u32::from(s[0] & 0x1F) << 6) | u32::from(s[1] & 0x3F);
            (v >= 0x80).then_some(v)
        }
        3 => {
            if !cont(s[1]) || !cont(s[2]) {
                return None;
            }
            let v = (u32::from(s[0] & 0x0F) << 12) | (u32::from(s[1] & 0x3F) << 6) | u32::from(s[2] & 0x3F);
            (v >= 0x800 && !(0xD800..=0xDFFF).contains(&v)).then_some(v)
        }
        4 => {
            if !cont(s[1]) || !cont(s[2]) || !cont(s[3]) {
                return None;
            }
            let v = (u32::from(s[0] & 0x07) << 18)
                | (u32::from(s[1] & 0x3F) << 12)
                | (u32::from(s[2] & 0x3F) << 6)
                | u32::from(s[3] & 0x3F);
            (0x10000..=0x10FFFF).contains(&v).then_some(v)
        }
        _ => None,
    }
}

fn append_escape(out: &mut Vec<u8>, v: u32) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.extend_from_slice(b"\\u");
    for shift in [12u32, 8, 4, 0] {
        let d = (v >> shift) & 0xF;
        out.push(HEX[usize::try_from(d).unwrap_or(0)]);
    }
}

/// Every non-ASCII character as a \uXXXX escape (a surrogate pair past U+FFFF); every other byte, and every byte
/// that starts no valid UTF-8 sequence, as it is.
pub fn escape_nonascii(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let b = src[i];
        if b < 0x80 {
            out.push(b);
            i += 1;
            continue;
        }
        let cp = sequence_length(b).filter(|&n| i + n <= src.len()).and_then(|n| decode(&src[i..i + n]).map(|c| (c, n)));
        let Some((cp, n)) = cp else {
            out.push(b);
            i += 1;
            continue;
        };
        i += n;
        if cp < 0x10000 {
            append_escape(&mut out, cp);
        } else {
            let v = cp - 0x10000;
            append_escape(&mut out, 0xD800 + (v >> 10));
            append_escape(&mut out, 0xDC00 + (v & 0x3FF));
        }
    }
    out
}

/// The text as a JSON string literal, quotes included: the quote, the backslash and every byte below 0x20 escaped
/// (\n \r \t \b \f by name, the rest as \u00XX), U+202A..U+202E as the escapes of their code points, every other byte as it arrived.
pub fn encode_string(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() + 2);
    out.push(b'"');
    let mut i = 0;
    while i < src.len() {
        let b = src[i];
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            0xE2 => {
                // U+202A..U+202E is E2 80 AA .. E2 80 AE
                if i + 2 < src.len() && src[i + 1] == 0x80 && (0xAA..=0xAE).contains(&src[i + 2]) {
                    out.extend_from_slice(b"\\u202");
                    out.push(b"abcde"[usize::from(src[i + 2] - 0xAA)]);
                    i += 2;
                } else {
                    out.push(b);
                }
            }
            _ => {
                if b < 0x20 {
                    append_escape(&mut out, u32::from(b));
                } else {
                    out.push(b);
                }
            }
        }
        i += 1;
    }
    out.push(b'"');
    out
}

/// A FeatureCollection cut down to the features whose property `key` matches `value` -- a string equal to it ignoring
/// ASCII case, or an integer whose decimal digits are it -- with every other member of the collection kept before
/// "features". The empty text when the text is no such collection, or the document or the key is empty.
pub fn filter_features(data: &[u8], key: &[u8], value: &[u8]) -> Vec<u8> {
    if data.is_empty() || key.is_empty() {
        return Vec::new();
    }
    let Ok(mut doc) = parse_doc(data) else { return Vec::new() };
    let Node::Object(root) = doc.root() else { return Vec::new() };
    let Some(feats) = root.get(b"features") else { return Vec::new() };
    let Node::Array(items) = doc.node(feats) else { return Vec::new() };
    let mut kept: Vec<usize> = Vec::new();
    for &f in items {
        let Node::Object(fo) = doc.node(f) else { continue };
        let Some(p) = fo.get(b"properties") else { continue };
        let Node::Object(props) = doc.node(p) else { continue };
        let Some(v) = props.get(key) else { continue };
        let hit = match doc.node(v) {
            Node::Str(s) => s.eq_ignore_ascii_case(value),
            Node::Integer(i) => i.to_string().as_bytes() == value,
            _ => false,
        };
        if hit {
            kept.push(f);
        }
    }
    // the same collection, its members but "features" in order, then "features" with the kept ones
    let mut out_obj = Obj::new();
    for (k, v) in &root.entries {
        if k.as_slice() == b"features" {
            continue;
        }
        out_obj.put(k.clone(), *v);
    }
    let kept_node = doc.nodes.len();
    doc.nodes.push(Node::Array(kept));
    out_obj.put(b"features".to_vec(), kept_node);
    let out_node = doc.nodes.len();
    doc.nodes.push(Node::Object(out_obj));
    stringify(&doc, out_node, false)
}
