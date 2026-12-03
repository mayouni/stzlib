//! The GBNF stack machine: the half that makes a violating token UNEMITTABLE (NEURAL-SPLIT-01, part B).
//!
//! Ported from `engine/src/gbnf_machine.zig` at stzlib 9f08c4dec, function for function: a parser for a GBNF grammar,
//! and a pushdown machine that walks it one BYTE at a time and answers the one question a sampler needs answered per
//! candidate -- "if this piece were emitted, could the grammar still be satisfied?". A piece is accepted only when
//! EVERY one of its bytes is consumed (a token whose first bytes fit and whose last does not is refused whole). The
//! element encoding and the advance/match algorithm follow llama.cpp's grammar sampler, as the Zig does.
//!
//! The machine is the process's one machine (the Zig file's globals), behind a `Mutex`: the grammar names of the
//! library use it, and the generator of part D will judge its candidates against the same one, as neural_gen.zig does.
//!
//! Every capacity refuses by name rather than truncating, as in Zig, and the bounds are the Zig ones: 8,192 elements,
//! 128 rules, 64-byte names, 1,024 elements in one rule, groups 12 deep, 192 live stacks of depth 48, an advance 96
//! deep. One difference, recorded in the part's report: the refusal sentence is kept whole (the Zig file writes it into
//! 512 bytes, and its bridge reads it through 512).

use std::sync::{Mutex, MutexGuard, PoisonError};

const MAX_ELEMS: usize = 8192;
const MAX_RULES: usize = 128;
const MAX_NAME: usize = 64;
/// elements in ONE rule under construction
const MAX_RULE_BUF: usize = 1024;
const MAX_GROUP_DEPTH: u32 = 12;
const MAX_STACKS: usize = 192;
const MAX_STACK_DEPTH: usize = 48;
const MAX_ADVANCE_DEPTH: u32 = 96;

pub const RC_OK: i32 = 0;
pub const RC_SYNTAX: i32 = -1;
pub const RC_FULL: i32 = -2;
pub const RC_UNDEFINED: i32 = -3;
pub const RC_NO_ROOT: i32 = -4;
pub const RC_NONASCII_CLASS: i32 = -5;
pub const RC_LEFT_RECURSION: i32 = -6;
pub const RC_DUPLICATE: i32 = -7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ElemT {
    /// end of a rule alternative
    End,
    /// separates alternatives
    Alt,
    /// v = rule id
    RuleRef,
    /// v = byte, start of a positive set
    Char,
    /// v = byte, start of a negated set
    CharNot,
    /// v = upper bound of the range opened by the previous element
    CharRngUpper,
    /// v = byte, another member of the set opened before it
    CharAlt,
}

#[derive(Clone, Copy, Debug)]
struct Elem {
    t: ElemT,
    v: u32,
}

/// A live position: element indexes, bottom first. An empty stack is the accepting state.
type Stack = Vec<u32>;

/// One rule under construction, bounded as the Zig RuleBuf is.
struct RuleBuf {
    e: Vec<Elem>,
}

impl RuleBuf {
    fn new() -> RuleBuf {
        RuleBuf { e: Vec::new() }
    }

    fn push(&mut self, t: ElemT, v: u32) -> bool {
        if self.e.len() >= MAX_RULE_BUF {
            return false;
        }
        self.e.push(Elem { t, v });
        true
    }
}

/// The grammar text being read.
struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn eof(&self) -> bool {
        self.i >= self.s.len()
    }

    fn peek(&self) -> u8 {
        if self.i < self.s.len() { self.s[self.i] } else { 0 }
    }
}

fn is_name_byte(ch: u8) -> bool {
    ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_'
}

fn skip_space(p: &mut P, newlines: bool) {
    while !p.eof() {
        let ch = p.s[p.i];
        if ch == b' ' || ch == b'\t' || (newlines && (ch == b'\n' || ch == b'\r')) {
            p.i += 1;
        } else if ch == b'#' {
            while !p.eof() && p.s[p.i] != b'\n' {
                p.i += 1;
            }
        } else {
            break;
        }
    }
}

fn hex_val(ch: u8) -> Option<u32> {
    match ch {
        b'0'..=b'9' => Some(u32::from(ch - b'0')),
        b'a'..=b'f' => Some(u32::from(ch - b'a') + 10),
        b'A'..=b'F' => Some(u32::from(ch - b'A') + 10),
        _ => None,
    }
}

/// std.unicode.utf8ByteSequenceLength: the length a lead byte announces; None for a byte that cannot lead.
fn utf8_seq_len(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7F => Some(1),
        0xC0..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF7 => Some(4),
        _ => None,
    }
}

/// One character of a literal or a class, escapes resolved, as UTF-8 bytes into `out`: the byte count, or 0 on a
/// malformed escape. A character above ASCII is read whole (its lead byte's length), so the caller can tell it from one
/// byte.
fn read_char(p: &mut P, out: &mut [u8; 4]) -> usize {
    if p.eof() {
        return 0;
    }
    let ch = p.s[p.i];
    if ch != b'\\' {
        let n = utf8_seq_len(ch).unwrap_or(1);
        if n > 1 && p.i + n <= p.s.len() {
            out[..n].copy_from_slice(&p.s[p.i..p.i + n]);
            p.i += n;
            return n;
        }
        out[0] = ch;
        p.i += 1;
        return 1;
    }
    p.i += 1;
    if p.eof() {
        return 0;
    }
    let e = p.s[p.i];
    p.i += 1;
    match e {
        b'n' => out[0] = b'\n',
        b'r' => out[0] = b'\r',
        b't' => out[0] = b'\t',
        b'\\' => out[0] = b'\\',
        b'"' => out[0] = b'"',
        b'\'' => out[0] = b'\'',
        b'[' => out[0] = b'[',
        b']' => out[0] = b']',
        b'-' => out[0] = b'-',
        b'x' => {
            if p.i + 1 >= p.s.len() {
                return 0;
            }
            let Some(hi) = hex_val(p.s[p.i]) else { return 0 };
            let Some(lo) = hex_val(p.s[p.i + 1]) else { return 0 };
            p.i += 2;
            out[0] = u8::try_from(hi * 16 + lo).expect("two hex digits make a byte");
        }
        b'u' => {
            if p.i + 3 >= p.s.len() {
                return 0;
            }
            let mut cp: u32 = 0;
            for k in 0..4 {
                let Some(d) = hex_val(p.s[p.i + k]) else { return 0 };
                cp = cp * 16 + d;
            }
            p.i += 4;
            // std.unicode.utf8Encode refuses a surrogate half, as char::from_u32 does
            let Some(c) = char::from_u32(cp) else { return 0 };
            return c.encode_utf8(out).len();
        }
        _ => out[0] = e,
    }
    1
}

/// The machine: the parsed grammar and the set of live stacks.
pub struct Machine {
    elems: Vec<Elem>,
    rule_start: Vec<u32>,
    rule_defined: Vec<bool>,
    rule_name: Vec<Vec<u8>>,
    diag: Vec<u8>,
    ready: bool,
    overflow: bool,
    anon: usize,
    cur: Vec<Stack>,
}

static MACHINE: Mutex<Machine> = Mutex::new(Machine::new());

/// The process's one machine, locked; a poisoned lock is taken back (nothing panics half-way through a change of it).
pub fn machine() -> MutexGuard<'static, Machine> {
    MACHINE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn idx(v: u32) -> usize {
    usize::try_from(v).expect("an element index fits a usize")
}

fn pos_of(n: usize) -> u32 {
    u32::try_from(n).expect("an element index is below 8,192")
}

impl Machine {
    pub const fn new() -> Machine {
        Machine {
            elems: Vec::new(),
            rule_start: Vec::new(),
            rule_defined: Vec::new(),
            rule_name: Vec::new(),
            diag: Vec::new(),
            ready: false,
            overflow: false,
            anon: 0,
            cur: Vec::new(),
        }
    }

    fn set_diag(&mut self, text: String) {
        self.diag = text.into_bytes();
    }

    fn t(&self, pos: u32) -> ElemT {
        self.elems[idx(pos)].t
    }

    fn v(&self, pos: u32) -> u32 {
        self.elems[idx(pos)].v
    }

    // ---- the grammar text -> elements ------------------------------------------------------------------------------------

    /// A rule id for this name, created on first mention so forward references work.
    fn symbol_id(&mut self, name: &[u8]) -> Option<u32> {
        if let Some(i) = self.rule_name.iter().position(|n| n.as_slice() == name) {
            return Some(pos_of(i));
        }
        if self.rule_name.len() >= MAX_RULES || name.len() > MAX_NAME {
            return None;
        }
        self.rule_name.push(name.to_vec());
        self.rule_defined.push(false);
        self.rule_start.push(0);
        Some(pos_of(self.rule_name.len() - 1))
    }

    /// An anonymous rule, for a ( group ) or a postfix repeat, named so a refusal can still cite it.
    fn anon_id(&mut self) -> Option<u32> {
        let name = format!("-anon{}", self.anon);
        self.anon += 1;
        self.symbol_id(name.as_bytes())
    }

    fn commit_rule(&mut self, id: u32, buf: &RuleBuf) -> bool {
        if self.elems.len() + buf.e.len() > MAX_ELEMS {
            return false;
        }
        self.rule_start[idx(id)] = pos_of(self.elems.len());
        self.elems.extend_from_slice(&buf.e);
        self.rule_defined[idx(id)] = true;
        true
    }

    fn buf_full(&mut self) -> i32 {
        self.set_diag(format!("GBNF-M3: one rule grew past {MAX_RULE_BUF} elements."));
        RC_FULL
    }

    fn elems_full(&mut self) -> i32 {
        self.set_diag(format!("GBNF-M3: the grammar grew past {MAX_ELEMS} elements in total."));
        RC_FULL
    }

    fn rules_full(&mut self) -> i32 {
        self.set_diag(format!("GBNF-M2: the grammar declares more than {MAX_RULES} rules."));
        RC_FULL
    }

    /// S' ::= S S' |  ('*')    S' ::= S S' | S  ('+')    S' ::= S |  ('?')
    fn make_repeat(&mut self, out: &mut RuleBuf, start: usize, op: u8) -> i32 {
        let Some(id) = self.anon_id() else {
            return self.rules_full();
        };
        let mut sub = RuleBuf::new();
        let body: Vec<Elem> = out.e[start..].to_vec();
        for el in &body {
            if !sub.push(el.t, el.v) {
                return self.buf_full();
            }
        }
        match op {
            b'*' => {
                if !sub.push(ElemT::RuleRef, id) || !sub.push(ElemT::Alt, 0) {
                    return self.buf_full();
                }
            }
            b'+' => {
                if !sub.push(ElemT::RuleRef, id) || !sub.push(ElemT::Alt, 0) {
                    return self.buf_full();
                }
                for el in &body {
                    if !sub.push(el.t, el.v) {
                        return self.buf_full();
                    }
                }
            }
            _ => {
                // '?'
                if !sub.push(ElemT::Alt, 0) {
                    return self.buf_full();
                }
            }
        }
        if !sub.push(ElemT::End, 0) {
            return self.buf_full();
        }
        if !self.commit_rule(id, &sub) {
            return self.elems_full();
        }
        out.e.truncate(start);
        if !out.push(ElemT::RuleRef, id) {
            return self.buf_full();
        }
        RC_OK
    }

    fn parse_sequence(&mut self, p: &mut P, out: &mut RuleBuf, depth: u32) -> i32 {
        let mut last_start = out.e.len();
        loop {
            skip_space(p, false);
            if p.eof() {
                break;
            }
            let ch = p.peek();
            if ch == b'"' {
                last_start = out.e.len();
                p.i += 1;
                while !p.eof() && p.peek() != b'"' {
                    let mut b = [0u8; 4];
                    let n = read_char(p, &mut b);
                    if n == 0 {
                        self.set_diag(format!("GBNF-M1: a malformed escape inside a quoted literal at byte {}.", p.i));
                        return RC_SYNTAX;
                    }
                    for one in &b[..n] {
                        if !out.push(ElemT::Char, u32::from(*one)) {
                            return self.buf_full();
                        }
                    }
                }
                if p.eof() {
                    self.set_diag(String::from("GBNF-M1: a quoted literal was never closed."));
                    return RC_SYNTAX;
                }
                p.i += 1; // the closing quote
            } else if ch == b'[' {
                last_start = out.e.len();
                p.i += 1;
                let mut negated = false;
                if !p.eof() && p.peek() == b'^' {
                    negated = true;
                    p.i += 1;
                }
                let mut first = true;
                while !p.eof() && p.peek() != b']' {
                    let mut b = [0u8; 4];
                    let n = read_char(p, &mut b);
                    if n == 0 {
                        self.set_diag(format!("GBNF-M1: a malformed escape inside a character class at byte {}.", p.i));
                        return RC_SYNTAX;
                    }
                    if n > 1 {
                        self.set_diag(String::from(
                            "GBNF-M5: a character above ASCII appears inside a character class. This machine matches BYTES \
                             (masking is over token bytes), so a multi-byte character has no single byte to match -- write \
                             it in a \"quoted literal\" instead, where it compiles to its UTF-8 bytes.",
                        ));
                        return RC_NONASCII_CLASS;
                    }
                    let t = if first {
                        if negated { ElemT::CharNot } else { ElemT::Char }
                    } else {
                        ElemT::CharAlt
                    };
                    if !out.push(t, u32::from(b[0])) {
                        return self.buf_full();
                    }
                    first = false;
                    // a range: c '-' c   (a trailing '-' before ']' is a literal '-')
                    if !p.eof() && p.peek() == b'-' && p.i + 1 < p.s.len() && p.s[p.i + 1] != b']' {
                        p.i += 1;
                        let mut ub = [0u8; 4];
                        let un = read_char(p, &mut ub);
                        if un == 0 {
                            self.set_diag(String::from("GBNF-M1: a malformed escape after '-' in a character class."));
                            return RC_SYNTAX;
                        }
                        if un > 1 {
                            self.set_diag(String::from(
                                "GBNF-M5: a character above ASCII appears as a range bound inside a character class. This \
                                 machine matches BYTES; write the character in a \"quoted literal\" instead.",
                            ));
                            return RC_NONASCII_CLASS;
                        }
                        if !out.push(ElemT::CharRngUpper, u32::from(ub[0])) {
                            return self.buf_full();
                        }
                    }
                }
                if p.eof() {
                    self.set_diag(String::from("GBNF-M1: a character class was never closed with ']'."));
                    return RC_SYNTAX;
                }
                p.i += 1; // ']'
            } else if ch == b'(' {
                if depth >= MAX_GROUP_DEPTH {
                    self.set_diag(format!("GBNF-M6: groups nested more than {MAX_GROUP_DEPTH} deep."));
                    return RC_FULL;
                }
                last_start = out.e.len();
                p.i += 1;
                let Some(id) = self.anon_id() else {
                    return self.rules_full();
                };
                let mut sub = RuleBuf::new();
                let rc = self.parse_alternates(p, &mut sub, depth + 1);
                if rc != RC_OK {
                    return rc;
                }
                if !self.commit_rule(id, &sub) {
                    return self.elems_full();
                }
                skip_space(p, true);
                if p.eof() || p.peek() != b')' {
                    self.set_diag(String::from("GBNF-M1: a group was never closed with ')'."));
                    return RC_SYNTAX;
                }
                p.i += 1;
                if !out.push(ElemT::RuleRef, id) {
                    return self.buf_full();
                }
            } else if is_name_byte(ch) && !ch.is_ascii_digit() {
                last_start = out.e.len();
                let st = p.i;
                while !p.eof() && is_name_byte(p.peek()) {
                    p.i += 1;
                }
                let name = &p.s[st..p.i];
                // `a ::= b` on the next line must not be swallowed as an element of this rule: a name followed by ::=
                // belongs to the NEXT rule
                let mut look = P { s: p.s, i: p.i };
                skip_space(&mut look, false);
                if look.i + 3 <= look.s.len() && &look.s[look.i..look.i + 3] == b"::=" {
                    p.i = st;
                    break;
                }
                let Some(id) = self.symbol_id(name) else {
                    return self.rules_full();
                };
                if !out.push(ElemT::RuleRef, id) {
                    return self.buf_full();
                }
            } else if ch == b'*' || ch == b'+' || ch == b'?' {
                if out.e.len() == last_start {
                    let mut d = b"GBNF-M1: '".to_vec();
                    d.push(ch);
                    d.extend_from_slice(b"' has nothing before it to repeat.");
                    self.diag = d;
                    return RC_SYNTAX;
                }
                p.i += 1;
                let rc = self.make_repeat(out, last_start, ch);
                if rc != RC_OK {
                    return rc;
                }
            } else {
                break;
            }
        }
        RC_OK
    }

    fn parse_alternates(&mut self, p: &mut P, out: &mut RuleBuf, depth: u32) -> i32 {
        let rc = self.parse_sequence(p, out, depth);
        if rc != RC_OK {
            return rc;
        }
        loop {
            skip_space(p, false);
            if p.eof() || p.peek() != b'|' {
                break;
            }
            p.i += 1;
            skip_space(p, true);
            if !out.push(ElemT::Alt, 0) {
                return self.buf_full();
            }
            let rc = self.parse_sequence(p, out, depth);
            if rc != RC_OK {
                return rc;
            }
        }
        if !out.push(ElemT::End, 0) {
            return self.buf_full();
        }
        RC_OK
    }

    fn reset_grammar(&mut self) {
        self.elems.clear();
        self.rule_start.clear();
        self.rule_defined.clear();
        self.rule_name.clear();
        self.anon = 0;
        self.diag.clear();
        self.ready = false;
        self.overflow = false;
        self.cur.clear();
    }

    // ---- left recursion, refused by name rather than hung on ---------------------------------------------------------------

    /// True when the rule can match the empty string; `seen` is shared across the walk, as in Zig.
    fn rule_is_nullable(&self, id: u32, seen: &mut [bool; MAX_RULES]) -> bool {
        if seen[idx(id)] {
            return false;
        }
        seen[idx(id)] = true;
        let mut pos = self.rule_start[idx(id)];
        loop {
            if self.t(pos) == ElemT::End {
                return true;
            }
            if self.t(pos) == ElemT::Alt {
                pos += 1;
                continue;
            }
            // walk this alternative: nullable only if EVERY element is
            let mut all_null = true;
            let mut q = pos;
            while self.t(q) != ElemT::End && self.t(q) != ElemT::Alt {
                if self.t(q) == ElemT::RuleRef {
                    if !self.rule_is_nullable(self.v(q), seen) {
                        all_null = false;
                    }
                } else {
                    all_null = false;
                }
                q += 1;
            }
            if all_null {
                return true;
            }
            if self.t(q) == ElemT::Alt {
                pos = q + 1;
                continue;
            }
            return false;
        }
    }

    /// Marks in `out` every rule `id` can reach in first position (through nullable prefixes), `id` included.
    fn first_refs(&self, id: u32, out: &mut [bool; MAX_RULES]) {
        if out[idx(id)] {
            return;
        }
        out[idx(id)] = true;
        let mut pos = self.rule_start[idx(id)];
        loop {
            let mut q = pos;
            while self.t(q) != ElemT::End && self.t(q) != ElemT::Alt {
                if self.t(q) == ElemT::RuleRef {
                    self.first_refs(self.v(q), out);
                    let mut seen = [false; MAX_RULES];
                    if !self.rule_is_nullable(self.v(q), &mut seen) {
                        break;
                    }
                    q += 1;
                } else {
                    break; // a char element consumes: nothing after it is "first"
                }
            }
            while self.t(q) != ElemT::End && self.t(q) != ElemT::Alt {
                q += 1;
            }
            if self.t(q) == ElemT::Alt {
                pos = q + 1;
                continue;
            }
            break;
        }
    }

    fn check_left_recursion(&mut self) -> i32 {
        for i in 0..self.rule_name.len() {
            if !self.rule_defined[i] {
                continue;
            }
            let mut reach = [false; MAX_RULES];
            let mut pos = self.rule_start[i];
            // the rule's own first-position refs, not counting itself as a seed
            loop {
                let mut q = pos;
                while self.t(q) != ElemT::End && self.t(q) != ElemT::Alt {
                    if self.t(q) == ElemT::RuleRef {
                        self.first_refs(self.v(q), &mut reach);
                        let mut seen = [false; MAX_RULES];
                        if !self.rule_is_nullable(self.v(q), &mut seen) {
                            break;
                        }
                        q += 1;
                    } else {
                        break;
                    }
                }
                while self.t(q) != ElemT::End && self.t(q) != ElemT::Alt {
                    q += 1;
                }
                if self.t(q) == ElemT::Alt {
                    pos = q + 1;
                    continue;
                }
                break;
            }
            if reach[i] {
                let name = String::from_utf8_lossy(&self.rule_name[i]).into_owned();
                self.set_diag(format!(
                    "GBNF-M7: rule '{name}' can begin with itself (left recursion). A stack machine cannot expand that \
                     without looping, so it is refused here rather than hung on. Rewrite the repetition with '*' or '+'."
                ));
                return RC_LEFT_RECURSION;
            }
        }
        RC_OK
    }

    // ---- the machine ----------------------------------------------------------------------------------------------------

    fn is_end_of_seq(&self, pos: u32) -> bool {
        let t = self.t(pos);
        t == ElemT::End || t == ElemT::Alt
    }

    fn push_stack(&mut self, set: &mut Vec<Stack>, st: &Stack) {
        if set.iter().any(|s| s == st) {
            return; // already live: an alternation that reconverges
        }
        if set.len() >= MAX_STACKS {
            self.overflow = true;
            return;
        }
        set.push(st.clone());
    }

    fn advance_stack(&mut self, st: &Stack, out: &mut Vec<Stack>, depth: u32) {
        if depth > MAX_ADVANCE_DEPTH {
            self.overflow = true;
            return;
        }
        let Some(&pos) = st.last() else {
            self.push_stack(out, st); // an empty stack IS the accepting state
            return;
        };
        match self.t(pos) {
            ElemT::RuleRef => {
                let mut sub = self.rule_start[idx(self.v(pos))];
                loop {
                    let mut ns: Stack = st[..st.len() - 1].to_vec();
                    if !self.is_end_of_seq(pos + 1) {
                        if ns.len() >= MAX_STACK_DEPTH {
                            self.overflow = true;
                            return;
                        }
                        ns.push(pos + 1);
                    }
                    if !self.is_end_of_seq(sub) {
                        if ns.len() >= MAX_STACK_DEPTH {
                            self.overflow = true;
                            return;
                        }
                        ns.push(sub);
                    }
                    self.advance_stack(&ns, out, depth + 1);
                    while !self.is_end_of_seq(sub) {
                        sub += 1;
                    }
                    if self.t(sub) == ElemT::Alt {
                        sub += 1;
                    } else {
                        break;
                    }
                }
            }
            ElemT::Char | ElemT::CharNot => self.push_stack(out, st),
            _ => {} // end/alt never sit on top of a live stack
        }
    }

    /// Whether `chr` is in the set that starts at `pos0`, and the element after the set.
    fn match_char(&self, pos0: u32, chr: u8) -> (bool, u32) {
        let mut pos = pos0;
        let mut found = false;
        let positive = self.t(pos0) == ElemT::Char;
        let c = u32::from(chr);
        loop {
            if self.t(pos + 1) == ElemT::CharRngUpper {
                if self.v(pos) <= c && c <= self.v(pos + 1) {
                    found = true;
                }
                pos += 2;
            } else {
                if self.v(pos) == c {
                    found = true;
                }
                pos += 1;
            }
            if self.t(pos) != ElemT::CharAlt {
                break;
            }
        }
        (found == positive, pos)
    }

    fn accept_byte_into(&mut self, src: &[Stack], chr: u8) -> Vec<Stack> {
        let mut dst = Vec::new();
        for st in src {
            let Some(&top) = st.last() else {
                continue; // already complete: nothing more may follow
            };
            let (found, next) = self.match_char(top, chr);
            if !found {
                continue;
            }
            let mut ns: Stack = st[..st.len() - 1].to_vec();
            if !self.is_end_of_seq(next) {
                if ns.len() >= MAX_STACK_DEPTH {
                    self.overflow = true;
                    continue;
                }
                ns.push(next);
            }
            self.advance_stack(&ns, &mut dst, 0);
        }
        dst
    }

    /// The live stacks at the start of the grammar: every alternative of root, advanced.
    fn start_stacks(&mut self, root: u32) -> Vec<Stack> {
        let mut cur = Vec::new();
        let mut pos = self.rule_start[idx(root)];
        loop {
            let mut st: Stack = Vec::new();
            if !self.is_end_of_seq(pos) {
                st.push(pos);
            }
            self.advance_stack(&st, &mut cur, 0);
            while !self.is_end_of_seq(pos) {
                pos += 1;
            }
            if self.t(pos) == ElemT::Alt {
                pos += 1;
            } else {
                break;
            }
        }
        cur
    }

    fn find_rule(&self, name: &[u8]) -> Option<u32> {
        self.rule_name.iter().position(|n| n.as_slice() == name).map(pos_of)
    }

    // ---- the surface (gbnf_machine.zig's exports) --------------------------------------------------------------------------

    /// stz_grammar_set: parse a grammar and put the machine at its start. RC_OK or a refusal code; `last_refusal`
    /// carries the sentence.
    pub fn set(&mut self, text: &[u8]) -> i32 {
        self.reset_grammar();
        if text.is_empty() {
            self.set_diag(String::from("GBNF-M1: the grammar text is empty."));
            return RC_SYNTAX;
        }
        let mut p = P { s: text, i: 0 };
        loop {
            skip_space(&mut p, true);
            if p.eof() {
                break;
            }
            let st = p.i;
            while !p.eof() && is_name_byte(p.peek()) {
                p.i += 1;
            }
            if p.i == st {
                let mut d = format!("GBNF-M1: expected a rule name at byte {st}, found '").into_bytes();
                d.push(p.peek());
                d.extend_from_slice(b"'.");
                self.diag = d;
                return RC_SYNTAX;
            }
            let name = &text[st..p.i];
            skip_space(&mut p, false);
            if p.i + 3 > p.s.len() || &p.s[p.i..p.i + 3] != b"::=" {
                let mut d = b"GBNF-M1: rule '".to_vec();
                d.extend_from_slice(name);
                d.extend_from_slice(b"' is not followed by '::='.");
                self.diag = d;
                return RC_SYNTAX;
            }
            p.i += 3;
            let Some(id) = self.symbol_id(name) else {
                return self.rules_full();
            };
            if self.rule_defined[idx(id)] {
                let mut d = b"GBNF-M8: rule '".to_vec();
                d.extend_from_slice(name);
                d.extend_from_slice(b"' is defined twice. Which one is meant is not a question this machine will guess at.");
                self.diag = d;
                return RC_DUPLICATE;
            }
            let mut buf = RuleBuf::new();
            let rc = self.parse_alternates(&mut p, &mut buf, 0);
            if rc != RC_OK {
                return rc;
            }
            if !self.commit_rule(id, &buf) {
                return self.elems_full();
            }
        }

        if let Some(i) = self.rule_defined.iter().position(|d| !d) {
            let mut d = b"GBNF-M4: rule '".to_vec();
            d.extend_from_slice(&self.rule_name[i]);
            d.extend_from_slice(b"' is referenced but never defined.");
            self.diag = d;
            return RC_UNDEFINED;
        }
        let Some(root) = self.find_rule(b"root") else {
            self.set_diag(String::from(
                "GBNF-M9: the grammar has no rule named 'root'. A machine needs to know where to start.",
            ));
            return RC_NO_ROOT;
        };
        let lr = self.check_left_recursion();
        if lr != RC_OK {
            return lr;
        }

        // put the machine at the start
        self.overflow = false;
        self.cur = self.start_stacks(root);
        if self.overflow {
            self.set_diag(format!(
                "GBNF-M10: the grammar could not be expanded inside this machine's bounds ({MAX_STACKS} live positions, \
                 {MAX_STACK_DEPTH} deep)."
            ));
            return RC_FULL;
        }
        if self.cur.is_empty() {
            self.set_diag(String::from(
                "GBNF-M11: the grammar admits nothing at all -- no first byte is legal and it cannot end either.",
            ));
            return RC_SYNTAX;
        }
        self.ready = true;
        RC_OK
    }

    /// stz_grammar_clear: back to no grammar.
    pub fn clear(&mut self) {
        self.reset_grammar();
    }

    /// stz_grammar_active: 1 when a grammar is in place.
    pub fn active(&self) -> i32 {
        i32::from(self.ready)
    }

    /// stz_grammar_rules: the rules the grammar declared, the anonymous ones included.
    pub fn rules(&self) -> i32 {
        i32::try_from(self.rule_name.len()).expect("at most 128 rules")
    }

    /// stz_grammar_last_refusal: the sentence of the last refusal, whole; empty when there was none.
    pub fn last_refusal(&self) -> Vec<u8> {
        self.diag.clone()
    }

    /// stz_grammar_reset: back to the start, keeping the parsed grammar. 0 when no grammar is in place.
    pub fn reset(&mut self) -> i32 {
        if !self.ready {
            return 0;
        }
        let Some(root) = self.find_rule(b"root") else {
            return 0;
        };
        self.overflow = false;
        self.cur = self.start_stacks(root);
        1
    }

    /// stz_grammar_live: how many live positions the machine holds; 0 means it is dead.
    pub fn live(&self) -> i32 {
        i32::try_from(self.cur.len()).expect("at most 192 live positions")
    }

    /// stz_grammar_can_end: 1 when the grammar is SATISFIED here -- the answer may end.
    pub fn can_end(&self) -> i32 {
        if !self.ready {
            return 0;
        }
        i32::from(self.cur.iter().any(Vec::is_empty))
    }

    /// The live stacks after `piece`, fed byte by byte from where the machine stands; None when a byte kills them all.
    fn walk(&mut self, piece: &[u8]) -> Option<Vec<Stack>> {
        if !self.ready || piece.is_empty() {
            return None;
        }
        let mut src = self.cur.clone();
        for &ch in piece {
            let dst = self.accept_byte_into(&src, ch);
            if dst.is_empty() {
                return None;
            }
            src = dst;
        }
        Some(src)
    }

    /// Could these bytes be emitted from where the machine stands, WHOLE? The machine does not move.
    pub fn can_accept_bytes(&mut self, piece: &[u8]) -> bool {
        self.walk(piece).is_some()
    }

    /// Commit: the machine really moves. False when the bytes were not legal, and then the machine did not move.
    pub fn accept_bytes(&mut self, piece: &[u8]) -> bool {
        match self.walk(piece) {
            Some(s) => {
                self.cur = s;
                true
            }
            None => false,
        }
    }

    /// The set of bytes any live position could take next, as 32 bytes of bitmask: the sampler's prefilter.
    pub fn first_byte_mask(&self) -> [u8; 32] {
        let mut mask = [0u8; 32];
        if !self.ready {
            return mask;
        }
        for st in &self.cur {
            let Some(&pos) = st.last() else {
                continue;
            };
            for b in 0..=255u8 {
                if self.match_char(pos, b).0 {
                    mask[usize::from(b >> 3)] |= 1u8 << (b & 7);
                }
            }
        }
        mask
    }
}

impl Default for Machine {
    fn default() -> Self {
        Machine::new()
    }
}

// ---- the registered names (ring_bridge_neural.zig: ring_Grammar*) -----------------------------------------------------------

/// stzenginegrammarset(text) -> RC_OK (0) or a refusal code
pub fn grammar_set(text: &[u8]) -> i32 {
    machine().set(text)
}

/// stzenginegrammarreset() -> 1, or 0 when no grammar is in place
pub fn grammar_reset() -> i32 {
    machine().reset()
}

/// stzenginegrammaraccept(piece) -> 1 when the machine moved, 0 when the bytes were not legal (it did not move)
pub fn grammar_accept(piece: &[u8]) -> i32 {
    i32::from(machine().accept_bytes(piece))
}

/// stzenginegrammarcanaccept(piece) -> 1 when the piece could be emitted whole from here
pub fn grammar_can_accept(piece: &[u8]) -> i32 {
    i32::from(machine().can_accept_bytes(piece))
}

/// stzenginegrammarcanend() -> 1 when the grammar is satisfied here
pub fn grammar_can_end() -> i32 {
    machine().can_end()
}

/// stzenginegrammarlive() -> the live positions
pub fn grammar_live() -> i32 {
    machine().live()
}

/// stzenginegrammarrefusal() -> the last refusal's sentence, whole
pub fn grammar_refusal() -> Vec<u8> {
    machine().last_refusal()
}

// ---- gbnf_machine.zig's test blocks, the same cases ------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(m: &Machine) -> String {
        String::from_utf8_lossy(&m.diag).into_owned()
    }

    #[test]
    fn a_literal_and_a_prefix_that_dies() {
        let mut m = Machine::new();
        assert_eq!(RC_OK, m.set(b"root ::= \"yes\"\n"));
        assert!(m.can_accept_bytes(b"y"));
        assert!(m.can_accept_bytes(b"yes"));
        assert!(!m.can_accept_bytes(b"n"));
        assert!(!m.can_accept_bytes(b"yex"));
        assert_eq!(0, m.can_end());
        assert!(m.accept_bytes(b"yes"));
        assert_eq!(1, m.can_end());
        assert_eq!(RC_OK, m.set(b"root ::= \"yes\" \"\\n\"\n"));
        assert!(!m.can_accept_bytes(b"yesterday"));
        assert!(!m.can_accept_bytes(b"yes!"));
        assert!(m.accept_bytes(b"yes"));
        assert!(m.can_accept_bytes(b"\n"));
    }

    #[test]
    fn alternation_classes_repeats_and_references() {
        let mut m = Machine::new();
        m.set(b"root ::= \"cat\" | \"car\"\n");
        assert!(!m.can_accept_bytes(b"cab"));
        m.accept_bytes(b"ca");
        assert_eq!(2, m.live());
        m.accept_bytes(b"t");
        assert_eq!(1, m.live());
        assert_eq!(1, m.can_end());
        m.set(b"root ::= [0-9] [^\\n]\n");
        assert!(m.can_accept_bytes(b"4"));
        assert!(!m.can_accept_bytes(b"a"));
        m.accept_bytes(b"4");
        assert!(!m.can_accept_bytes(b"\n"));
        m.set(b"root ::= \"a\"* \"b\"\n");
        assert!(m.can_accept_bytes(b"aaab"));
        assert!(!m.can_accept_bytes(b"aaac"));
        m.set(b"root ::= \"n: \" number \"\\n\"\nnumber ::= \"-\"? [0-9]+ (\".\" [0-9]+)?");
        assert!(m.can_accept_bytes(b"n: -3.5\n"));
        assert!(!m.can_accept_bytes(b"n: 4.\n"));
    }

    #[test]
    fn the_mask_agrees_with_the_whole_piece_test() {
        let mut m = Machine::new();
        m.set(b"root ::= [0-9] \"x\"\n");
        let mask = m.first_byte_mask();
        for b in 0..=255u8 {
            let in_mask = mask[usize::from(b >> 3)] & (1 << (b & 7)) != 0;
            assert_eq!(m.can_accept_bytes(&[b]), in_mask);
        }
    }

    #[test]
    fn the_refusals() {
        let mut m = Machine::new();
        assert_eq!(RC_LEFT_RECURSION, m.set(b"root ::= tail\ntail ::= tail \"x\" | \"x\"\n"));
        assert!(refusal(&m).contains("GBNF-M7") && refusal(&m).contains("tail"));
        assert_eq!(RC_UNDEFINED, m.set(b"root ::= greeting\n"));
        assert_eq!(RC_NO_ROOT, m.set(b"start ::= \"a\"\n"));
        assert_eq!(RC_DUPLICATE, m.set(b"root ::= \"a\"\nroot ::= \"b\"\n"));
        assert_eq!(RC_NONASCII_CLASS, m.set("root ::= [\u{e9}]\n".as_bytes()));
        assert_eq!(RC_OK, m.set("root ::= \"\u{e9}\"\n".as_bytes()));
        assert!(m.can_accept_bytes("\u{e9}".as_bytes()));
        for bad in [&b"root ::= \"abc\n"[..], b"root ::= [a-z\n", b"root ::= (\"a\" \n", b"root ::= *\n", b"root \"a\"\n", b""] {
            assert_eq!(RC_SYNTAX, m.set(bad));
        }
        m.set(b"root ::= \"a\"\n");
        m.clear();
        assert_eq!(0, m.active());
        m.set(b"root ::= \"ab\"\n");
        m.accept_bytes(b"a");
        assert!(!m.can_accept_bytes(b"a"));
        m.reset();
        assert!(m.can_accept_bytes(b"a"));
        assert_eq!(RC_OK, m.set(b"# the shape of an answer\nroot ::= \"a\" body\n\nbody ::= \"b\"   # trailing note"));
        assert!(m.can_accept_bytes(b"ab"));
    }

    // the bounds and byte positions neural_guard_b.haro asserts (scenes 3 and 4), each worked out from the Zig source
    #[test]
    fn the_bounds_at_their_edges() {
        let mut m = Machine::new();
        assert_eq!(RC_SYNTAX, m.set(b"root ::= \"a\\x1\""));
        assert_eq!(refusal(&m), "GBNF-M1: a malformed escape inside a quoted literal at byte 13.");
        assert_eq!(RC_SYNTAX, m.set(b"root ::= [\\x4]"));
        assert_eq!(refusal(&m), "GBNF-M1: a malformed escape inside a character class at byte 12.");
        assert_eq!(RC_SYNTAX, m.set(b"root ::= [a-\\x4]"));
        assert_eq!(refusal(&m), "GBNF-M1: a malformed escape after '-' in a character class.");
        assert_eq!(RC_SYNTAX, m.set(b":= x"));
        assert_eq!(refusal(&m), "GBNF-M1: expected a rule name at byte 0, found ':'.");
        assert_eq!((0, 0, 0), (m.reset(), m.live(), m.can_end()));
        assert_eq!(RC_LEFT_RECURSION, m.set(b"root ::= b root \"x\" | \"y\"\nb ::= \"\""));
        assert!(refusal(&m).starts_with("GBNF-M7: rule 'root' can begin"));
        let nest = |n: usize| [b"root ::= ".to_vec(), vec![b'('; n], b"\"a\"".to_vec(), vec![b')'; n]].concat();
        assert_eq!(RC_FULL, m.set(&nest(13)));
        assert_eq!(refusal(&m), "GBNF-M6: groups nested more than 12 deep.");
        assert_eq!(RC_OK, m.set(&nest(12)));
        assert!(m.accept_bytes(b"a"));
        assert_eq!(1, m.can_end());
        let alts = |n: usize| [b"root ::= \"a\"".to_vec(), b" | \"a\"".repeat(n - 1)].concat();
        assert_eq!(RC_FULL, m.set(&alts(193)));
        assert!(refusal(&m).starts_with("GBNF-M10:"));
        assert_eq!(RC_OK, m.set(&alts(192)));
        assert_eq!(192, m.live());
        let refs = |n: usize| (1..=n).map(|k| format!(" x{k}")).collect::<String>();
        assert_eq!(RC_FULL, m.set(format!("root ::={}", refs(128)).as_bytes()));
        assert_eq!(refusal(&m), "GBNF-M2: the grammar declares more than 128 rules.");
        let defs = (1..=127).map(|k| format!("x{k} ::= \"a\"\n")).collect::<String>();
        assert_eq!(RC_OK, m.set(format!("root ::={}\n{defs}", refs(127)).as_bytes()));
        assert!(m.accept_bytes(&[b'a'; 127]));
        assert_eq!(1, m.can_end());
        let lit = |n: usize| format!("\"{}\"", "a".repeat(n));
        assert_eq!(RC_FULL, m.set(format!("root ::= {}", lit(1024)).as_bytes()));
        assert_eq!(refusal(&m), "GBNF-M3: one rule grew past 1024 elements.");
        assert_eq!(RC_OK, m.set(format!("root ::= {}", lit(1023)).as_bytes()));
        let seven = (1..=7).map(|k| format!("r{k} ::= {}\n", lit(1023))).collect::<String>();
        let head = "root ::= r1 r2 r3 r4 r5 r6 r7 r8\n";
        assert_eq!(RC_FULL, m.set(format!("{head}{seven}r8 ::= {}", lit(1023)).as_bytes()));
        assert_eq!(refusal(&m), "GBNF-M3: the grammar grew past 8192 elements in total.");
        assert_eq!(RC_OK, m.set(format!("{head}{seven}r8 ::= {}", lit(1014)).as_bytes()));
        assert!(m.accept_bytes(&[b'a'; 8175]));
        assert_eq!(1, m.can_end());
        let long = [b"root ::= \"a\"\n".to_vec(), vec![b'n'; 600], b" \"b\"".to_vec()].concat();
        assert_eq!(RC_SYNTAX, m.set(&long));
        assert_eq!(642, m.last_refusal().len());
        assert_eq!(RC_OK, m.set(b"root ::= \"\""));
        assert_eq!((1, 1), (m.live(), m.can_end()));
        assert!(!m.can_accept_bytes(b"") && !m.accept_bytes(b"") && !m.can_accept_bytes(b"a"));
        assert_eq!(RC_OK, m.set(b"root ::= [\\]\\-a]"));
        assert_eq!([true, true, true, false], [&b"]"[..], b"-", b"a", b"b"].map(|p| m.can_accept_bytes(p)));
        assert_eq!(RC_OK, m.set(b"root ::= \"\\u00e9\\x41\\t\""));
        assert!(m.accept_bytes(b"\xc3\xa9A\t"));
        assert_eq!(1, m.can_end());
    }
}
