//! PDF objects and their parser, ported from the "Objects" part of pdf.zig at stzlib 9f08c4dec.
//!
//! An object the Zig keeps in its arena is shared here by `Rc`: a name or a string is an `Rc<[u8]>`, an array an
//! `Rc<[Obj]>`, a dictionary an `Rc<Dict>`, a stream an `Rc<Stream>` that holds its bytes as a range of the buffer it
//! was parsed from (the file, or an object stream's decoded data), so nothing is copied twice.
//!
//! Difference from the Zig, in the group's report: an array or a dictionary nested more than MAX_DEPTH deep is
//! refused (PdfError::TooDeep, which ends the parse of the object that holds it); the Zig recurses until its stack
//! runs out.

use std::rc::Rc;

use super::doc::Doc;
use super::model::PdfError;
use super::num;

pub type Bytes = Rc<[u8]>;

/// The deepest nesting of arrays and dictionaries the parser follows.
pub const MAX_DEPTH: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ref {
    pub num: u32,
    pub generation: u32,
}

#[derive(Debug, Default)]
pub struct Dict {
    pub keys: Vec<Bytes>,
    pub vals: Vec<Obj>,
}

impl Dict {
    /// The value of the first key `k`.
    pub fn get(&self, k: &[u8]) -> Option<Obj> {
        self.keys.iter().position(|key| &key[..] == k).map(|i| self.vals[i].clone())
    }
}

/// A stream: its dictionary, and its raw bytes as `src[start .. start + len]`.
#[derive(Debug)]
pub struct Stream {
    pub dict: Rc<Dict>,
    pub src: Bytes,
    pub start: usize,
    pub len: usize,
}

impl Stream {
    pub fn raw(&self) -> &[u8] {
        &self.src[self.start..self.start + self.len]
    }
}

#[derive(Clone, Debug)]
pub enum Obj {
    Nul,
    Boolean(bool),
    Num(f64),
    Name(Bytes),
    Str(Bytes),
    Arr(Rc<[Obj]>),
    Dict(Rc<Dict>),
    Ref(Ref),
    Stream(Rc<Stream>),
    Op(Bytes),
}

impl Obj {
    pub fn is_nul(&self) -> bool {
        matches!(self, Obj::Nul)
    }
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Obj::Num(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Obj::Name(n) => Some(n),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&[u8]> {
        match self {
            Obj::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_op(&self) -> Option<&[u8]> {
        match self {
            Obj::Op(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Obj]> {
        match self {
            Obj::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_dict(&self) -> Option<&Rc<Dict>> {
        match self {
            Obj::Dict(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_stream(&self) -> Option<&Rc<Stream>> {
        match self {
            Obj::Stream(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_ref(&self) -> Option<Ref> {
        match self {
            Obj::Ref(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Obj::Boolean(b) => Some(*b),
            _ => None,
        }
    }
    /// This object is the name `n`.
    pub fn is_name(&self, n: &[u8]) -> bool {
        self.as_name().is_some_and(|x| x == n)
    }
}

pub fn is_ws(c: u8) -> bool {
    c == 0 || c == 9 || c == 10 || c == 12 || c == 13 || c == 32
}

pub fn is_delim(c: u8) -> bool {
    matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// A PDF number: signs (each minus flips it), digits, a point and digits; None for anything else.
pub fn parse_number(t: &[u8]) -> Option<f64> {
    if t.is_empty() {
        return None;
    }
    let mut i: usize = 0;
    let mut neg = false;
    while i < t.len() && (t[i] == b'+' || t[i] == b'-') {
        if t[i] == b'-' {
            neg = !neg;
        }
        i += 1;
    }
    let mut v: f64 = 0.0;
    let mut seen = false;
    while i < t.len() && t[i].is_ascii_digit() {
        v = v * 10.0 + f64::from(t[i] - b'0');
        seen = true;
        i += 1;
    }
    if i < t.len() && t[i] == b'.' {
        i += 1;
        let mut f: f64 = 0.1;
        while i < t.len() && t[i].is_ascii_digit() {
            v += f * f64::from(t[i] - b'0');
            f *= 0.1;
            seen = true;
            i += 1;
        }
    }
    if !seen || i != t.len() {
        return None;
    }
    Some(if neg { -v } else { v })
}

pub fn is_int(t: &[u8]) -> bool {
    !t.is_empty() && t.iter().all(|c| c.is_ascii_digit())
}

pub fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// std.fmt.parseInt(u32, t, 10) of a run of digits (an empty or too large run: None).
fn parse_u32(t: &[u8]) -> Option<u32> {
    std::str::from_utf8(t).ok()?.parse::<u32>().ok()
}

/// The parser of one buffer. `doc`, when given, resolves a stream's /Length that is a reference.
pub struct Parser<'d> {
    pub s: Bytes,
    pub i: usize,
    pub doc: Option<&'d mut Doc>,
    depth: u32,
}

impl<'d> Parser<'d> {
    pub fn new(s: Bytes, i: usize, doc: Option<&'d mut Doc>) -> Parser<'d> {
        Parser { s, i, doc, depth: 0 }
    }

    pub fn skip_ws(&mut self) {
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if is_ws(c) {
                self.i += 1;
            } else if c == b'%' {
                while self.i < self.s.len() && self.s[self.i] != b'\n' && self.s[self.i] != b'\r' {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    /// The bytes up to the next white space or delimiter (the range in `s`).
    pub fn regular_range(&mut self) -> std::ops::Range<usize> {
        let st = self.i;
        while self.i < self.s.len() && !is_ws(self.s[self.i]) && !is_delim(self.s[self.i]) {
            self.i += 1;
        }
        st..self.i
    }

    /// The bytes up to the next white space or delimiter.
    pub fn regular(&mut self) -> Bytes {
        let r = self.regular_range();
        Rc::from(&self.s[r])
    }

    /// One object.
    pub fn parse(&mut self) -> Result<Obj, PdfError> {
        self.skip_ws();
        if self.i >= self.s.len() {
            return Err(PdfError::Eof);
        }
        let c = self.s[self.i];
        match c {
            b'[' => {
                if self.depth >= MAX_DEPTH {
                    return Err(PdfError::TooDeep);
                }
                self.i += 1;
                self.depth += 1;
                let mut list: Vec<Obj> = Vec::new();
                loop {
                    self.skip_ws();
                    if self.i >= self.s.len() {
                        break;
                    }
                    if self.s[self.i] == b']' {
                        self.i += 1;
                        break;
                    }
                    match self.parse() {
                        Ok(o) => list.push(o),
                        Err(PdfError::Eof) => break,
                        Err(PdfError::TooDeep) => {
                            self.depth -= 1;
                            return Err(PdfError::TooDeep);
                        }
                        Err(_) => continue,
                    }
                }
                self.depth -= 1;
                Ok(Obj::Arr(Rc::from(list)))
            }
            b'<' => {
                if self.i + 1 < self.s.len() && self.s[self.i + 1] == b'<' {
                    return self.parse_dict();
                }
                Ok(self.parse_hex())
            }
            b'(' => Ok(self.parse_literal()),
            b'/' => {
                self.i += 1;
                let r = self.regular_range();
                Ok(Obj::Name(decode_name(&self.s[r])))
            }
            b')' | b'>' | b']' | b'{' | b'}' => {
                self.i += 1;
                Err(PdfError::Unexpected)
            }
            _ => {
                let r = self.regular_range();
                if r.is_empty() {
                    self.i += 1;
                    return Err(PdfError::Unexpected);
                }
                let t = &self.s[r.clone()];
                if let Some(v) = parse_number(t) {
                    if is_int(t) {
                        let save = self.i;
                        self.skip_ws();
                        let r2 = self.regular_range();
                        if is_int(&self.s[r2.clone()]) {
                            self.skip_ws();
                            let s = &self.s;
                            if self.i < s.len()
                                && s[self.i] == b'R'
                                && (self.i + 1 >= s.len() || is_ws(s[self.i + 1]) || is_delim(s[self.i + 1]))
                            {
                                self.i += 1;
                                let num = parse_u32(&s[r]).unwrap_or(0);
                                let generation = parse_u32(&s[r2]).unwrap_or(0);
                                return Ok(Obj::Ref(Ref { num, generation }));
                            }
                        }
                        self.i = save;
                    }
                    return Ok(Obj::Num(v));
                }
                match t {
                    b"true" => Ok(Obj::Boolean(true)),
                    b"false" => Ok(Obj::Boolean(false)),
                    b"null" => Ok(Obj::Nul),
                    _ => Ok(Obj::Op(Rc::from(t))),
                }
            }
        }
    }

    fn parse_hex(&mut self) -> Obj {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        let mut hi: Option<u8> = None;
        while self.i < self.s.len() && self.s[self.i] != b'>' {
            if let Some(v) = hex_val(self.s[self.i]) {
                match hi {
                    Some(h) => {
                        out.push(h * 16 + v);
                        hi = None;
                    }
                    None => hi = Some(v),
                }
            }
            self.i += 1;
        }
        if let Some(h) = hi {
            out.push(h * 16);
        }
        if self.i < self.s.len() {
            self.i += 1;
        }
        Obj::Str(Rc::from(out))
    }

    fn parse_literal(&mut self) -> Obj {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        let mut depth: usize = 1;
        let s = self.s.clone();
        while self.i < s.len() {
            let c = s[self.i];
            if c == b'\\' {
                self.i += 1;
                if self.i >= s.len() {
                    break;
                }
                let e = s[self.i];
                match e {
                    b'n' => out.push(10),
                    b'r' => out.push(13),
                    b't' => out.push(9),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'\r' => {
                        if self.i + 1 < s.len() && s[self.i + 1] == b'\n' {
                            self.i += 1;
                        }
                    }
                    b'\n' => {}
                    b'0'..=b'7' => {
                        let mut v: u32 = u32::from(e - b'0');
                        let mut k = 0;
                        while k < 2 && self.i + 1 < s.len() && (b'0'..=b'7').contains(&s[self.i + 1]) {
                            self.i += 1;
                            v = v * 8 + u32::from(s[self.i] - b'0');
                            k += 1;
                        }
                        // @truncate: the low 8 bits
                        out.push(v.to_le_bytes()[0]);
                    }
                    _ => out.push(e),
                }
                self.i += 1;
                continue;
            }
            if c == b'(' {
                depth += 1;
            }
            if c == b')' {
                depth -= 1;
                if depth == 0 {
                    self.i += 1;
                    break;
                }
            }
            out.push(c);
            self.i += 1;
        }
        Obj::Str(Rc::from(out))
    }

    fn parse_dict(&mut self) -> Result<Obj, PdfError> {
        if self.depth >= MAX_DEPTH {
            return Err(PdfError::TooDeep);
        }
        self.depth += 1;
        let r = self.parse_dict_body();
        self.depth -= 1;
        r
    }

    fn parse_dict_body(&mut self) -> Result<Obj, PdfError> {
        self.i += 2;
        let mut keys: Vec<Bytes> = Vec::new();
        let mut vals: Vec<Obj> = Vec::new();
        loop {
            self.skip_ws();
            if self.i >= self.s.len() {
                break;
            }
            if self.s[self.i] == b'>' && self.i + 1 < self.s.len() && self.s[self.i + 1] == b'>' {
                self.i += 2;
                break;
            }
            let k = match self.parse() {
                Ok(k) => k,
                Err(PdfError::Eof) => break,
                Err(PdfError::TooDeep) => return Err(PdfError::TooDeep),
                Err(_) => continue,
            };
            let Obj::Name(kn) = k else { continue };
            let v = match self.parse() {
                Ok(v) => v,
                Err(PdfError::Eof) => break,
                Err(PdfError::TooDeep) => return Err(PdfError::TooDeep),
                Err(_) => continue,
            };
            keys.push(kn);
            vals.push(v);
        }
        let d = Rc::new(Dict { keys, vals });
        // a stream follows its dictionary
        let save = self.i;
        self.skip_ws();
        let s = self.s.clone();
        if self.i + 6 <= s.len() && &s[self.i..self.i + 6] == b"stream" {
            self.i += 6;
            if self.i < s.len() && s[self.i] == b'\r' {
                self.i += 1;
            }
            if self.i < s.len() && s[self.i] == b'\n' {
                self.i += 1;
            }
            let start = self.i;
            let mut len: usize = 0;
            let mut ok = false;
            if let Some(lo) = d.get(b"Length") {
                let mut l = lo;
                if let Obj::Ref(r) = l {
                    l = match self.doc.as_deref_mut() {
                        Some(doc) => doc.load(r.num),
                        None => Obj::Ref(r),
                    };
                }
                if let Obj::Num(n) = l {
                    if n >= 0.0 {
                        // a length past every size is no length (the Zig's conversion stops the host on it)
                        if let Some(nl) = num::try_usize(n) {
                            len = nl;
                            if start.checked_add(len).is_some_and(|e| e <= s.len()) {
                                // the declared length is believed only when "endstream" follows it
                                let tail = &s[start + len..s.len().min(start + len + 32)];
                                if num::index_of(tail, b"endstream").is_some() {
                                    ok = true;
                                }
                            }
                        }
                    }
                }
            }
            if !ok {
                let e = num::index_of_pos(&s, start, b"endstream").unwrap_or(s.len());
                let mut end = e;
                if end > start && s[end - 1] == b'\n' {
                    end -= 1;
                }
                if end > start && s[end - 1] == b'\r' {
                    end -= 1;
                }
                len = end - start;
            }
            self.i = start + len;
            let st = Rc::new(Stream { dict: d, src: s.clone(), start, len });
            if let Some(e) = num::index_of_pos(&s, self.i, b"endstream") {
                if e < self.i + 64 {
                    self.i = e + 9;
                }
            }
            return Ok(Obj::Stream(st));
        }
        self.i = save;
        Ok(Obj::Dict(d))
    }
}

/// A name's #XX escapes decoded (an escape that is not two hex digits is kept as it is).
fn decode_name(raw: &[u8]) -> Bytes {
    if !raw.contains(&b'#') {
        return Rc::from(raw);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    while i < raw.len() {
        if raw[i] == b'#' && i + 2 < raw.len() {
            match (hex_val(raw[i + 1]), hex_val(raw[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 3;
                }
                _ => {
                    out.push(raw[i]);
                    i += 1;
                }
            }
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Rc::from(out)
}
