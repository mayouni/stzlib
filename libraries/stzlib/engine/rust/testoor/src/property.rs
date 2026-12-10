//! The property record, step V2, ported from `engine/src/testoor_property.zig` at stzlib 9f08c4dec.
//!
//! A tour checks a property over a domain in ONE walk and prints one line:
//!
//!   [testoor property {"id":"SQUARE-UNDER-50","nodes":["stzMath.Square"],"domain":"n int 0..100","seed":7,
//!                      "tried":3,"of":101,"exhaustive":false,"held":false,"counterexample":{"n":8},"shrinks":5}]
//!
//! This unit (T2) carries the three operations a face asks of the core (`op`): the inputs of a domain, the shrink
//! candidates of a failing input, and the canonical line of a record. Reading a tour's line and writing a
//! counterexample under its prose (parseLine, looksLikeLine, writeCounterexample) are the run's, and come with T5.
//!
//! Where this port differs from the Zig column (each one in the unit's report):
//!   - a value is written back without recursion, so a counterexample nested past the host's stack is written whole;
//!   - an answer longer than ANSWER_MAX bytes is refused as out of memory: the bridge hands the Zig's answer back with a
//!     cast to a C int, which stops the host past that length;
//!   - the inputs are written as they are built, one at a time (the Zig builds them all first): the same bytes.

use crate::domain::{self, Budget, Domain};
use crate::json::Value;
use crate::text::Buf;

/// the longest answer: 2^31 - 1 bytes, the most Ring's retstring2 takes
pub const ANSWER_MAX: usize = 2_147_483_647;

/// Why an operation is refused: the Zig's OpError.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpError {
    BadRequest,
    BadDomain,
    OutOfMemory,
}

impl From<domain::Error> for OpError {
    fn from(e: domain::Error) -> OpError {
        match e {
            domain::Error::BadDomain => OpError::BadDomain,
            domain::Error::OutOfMemory => OpError::OutOfMemory,
        }
    }
}

const PREFIX: &[u8] = b"[testoor property ";

pub struct Record<'a> {
    pub id: &'a [u8],
    pub nodes: Option<Vec<&'a [u8]>>,
    pub domain: Option<&'a [u8]>,
    pub seed: Option<f64>,
    pub tried: i64,
    pub of: Option<i64>,
    pub exhaustive: bool,
    pub held: bool,
    pub counterexample: Option<Value<'a>>,
    pub shrinks: Option<i64>,
}

fn has_space(s: &[u8]) -> bool {
    s.iter().any(|&c| c <= 32)
}

/// a number that is whole, finite and below 9e15 in magnitude
fn is_whole(v: Value) -> bool {
    v.num().is_some_and(|n| n.is_finite() && n == n.floor() && n.abs() < 9.0e15)
}

/// a record from a JSON object, or None when it lacks what a record needs
pub fn from_value(v: Value<'_>) -> Option<Record<'_>> {
    v.pairs()?;
    let id = v.get(b"id")?;
    let held = v.get(b"held")?;
    let tried = v.get(b"tried")?;
    let id_s = id.str_opt()?;
    if id_s.is_empty() || has_space(id_s) {
        return None;
    }
    let held_b = held.bool_opt()?;
    if !is_whole(tried) || tried.int_() < 0 {
        return None;
    }
    let mut r = Record {
        id: id_s,
        nodes: None,
        domain: None,
        seed: None,
        tried: tried.int_(),
        of: None,
        exhaustive: false,
        held: held_b,
        counterexample: None,
        shrinks: None,
    };
    if let Some(nv) = v.get(b"nodes") {
        r.nodes = Some(nv.items().into_iter().filter_map(|n| n.str_opt()).collect());
    }
    if let Some(x) = v.get(b"domain") {
        r.domain = x.str_opt();
    }
    if let Some(x) = v.get(b"seed") {
        r.seed = x.num();
    }
    if let Some(x) = v.get(b"of") {
        if is_whole(x) && x.int_() >= 0 {
            r.of = Some(x.int_());
        }
    }
    if let Some(x) = v.get(b"exhaustive") {
        r.exhaustive = x.truthy();
    }
    if !r.held {
        r.counterexample = v.get(b"counterexample");
        if let Some(x) = v.get(b"shrinks") {
            if is_whole(x) && x.int_() >= 0 {
                r.shrinks = Some(x.int_());
            }
        }
    }
    Some(r)
}

/// What is left to write of a value: a value, a key and its colon, or a fixed text.
enum Step<'a> {
    Val(Value<'a>),
    Key(&'a [u8]),
    Text(&'static [u8]),
}

/// a JSON value written back: objects in their order, text with the five escapes, numbers as the core prints them.
/// The Zig recurses once per level; this keeps its own stack.
pub fn write_value(b: &mut Buf, v: Value<'_>) {
    let mut stack = vec![Step::Val(v)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Text(t) => b.s(t),
            Step::Key(k) => {
                b.js(k);
                b.c(b':');
            }
            Step::Val(v) => {
                if let Some(x) = v.bool_opt() {
                    b.s(if x { b"true" } else { b"false" });
                } else if let Some(n) = v.num() {
                    b.num(n);
                } else if let Some(s) = v.str_opt() {
                    b.js(s);
                } else if let Some(xs) = v.arr() {
                    b.c(b'[');
                    stack.push(Step::Text(b"]"));
                    for (i, x) in xs.into_iter().enumerate().rev() {
                        stack.push(Step::Val(x));
                        if i > 0 {
                            stack.push(Step::Text(b","));
                        }
                    }
                } else if let Some(ps) = v.pairs() {
                    b.c(b'{');
                    stack.push(Step::Text(b"}"));
                    for (i, (k, x)) in ps.into_iter().enumerate().rev() {
                        stack.push(Step::Val(x));
                        stack.push(Step::Key(k));
                        if i > 0 {
                            stack.push(Step::Text(b","));
                        }
                    }
                } else {
                    b.s(b"null");
                }
            }
        }
    }
}

/// the record, keys in the order of TESTOOR_PROTOCOL_3.md 4.4, each only when it has something to say
pub fn write_record(b: &mut Buf, r: &Record) {
    b.s(b"{\"id\":");
    b.js(r.id);
    if let Some(ns) = &r.nodes {
        b.s(b",\"nodes\":[");
        for (i, n) in ns.iter().enumerate() {
            if i > 0 {
                b.c(b',');
            }
            b.js(n);
        }
        b.c(b']');
    }
    if let Some(d) = r.domain {
        b.s(b",\"domain\":");
        b.js(d);
    }
    if let Some(s) = r.seed {
        b.s(b",\"seed\":");
        b.num(s);
    }
    b.s(b",\"tried\":");
    b.int(r.tried);
    if let Some(o) = r.of {
        b.s(b",\"of\":");
        b.int(o);
    }
    b.s(b",\"exhaustive\":");
    b.s(if r.exhaustive { b"true" } else { b"false" });
    b.s(b",\"held\":");
    b.s(if r.held { b"true" } else { b"false" });
    if !r.held {
        if let Some(c) = r.counterexample {
            b.s(b",\"counterexample\":");
            write_value(b, c);
        }
        if let Some(s) = r.shrinks {
            b.s(b",\"shrinks\":");
            b.int(s);
        }
    }
    b.c(b'}');
}

/// A property record as a tour carries it (units T4 and T5): what the verdict, the ladder and the prose read of it, the
/// record written back in the core's key order, and the line the prose writes under a property that did not hold. The
/// Zig keeps the record, which points into the JSON it was read from; this keeps what is read of it.
pub struct Line {
    pub id: Vec<u8>,
    pub held: bool,
    pub exhaustive: bool,
    pub nodes: Option<Vec<Vec<u8>>>,
    pub record: Vec<u8>,
    pub counterexample: Vec<u8>,
}

/// what a tour keeps of a record
pub fn summarize(r: &Record) -> Line {
    let mut b = Buf::new();
    write_record(&mut b, r);
    let mut c = Buf::new();
    write_counterexample(&mut c, r);
    Line {
        id: r.id.to_vec(),
        held: r.held,
        exhaustive: r.exhaustive,
        nodes: r.nodes.as_ref().map(|ns| ns.iter().map(|n| n.to_vec()).collect()),
        record: b.done(),
        counterexample: c.done(),
    }
}

/// `[testoor property {...}]`, trimmed; None when it is not one, or is malformed (it then stays ordinary output)
pub fn parse_line(t: &[u8]) -> Option<Line> {
    if !t.starts_with(PREFIX) || t.len() < PREFIX.len() + 2 || t.last() != Some(&b']') {
        return None;
    }
    let body = crate::text::trim_sp(&t[PREFIX.len()..t.len() - 1]);
    if body.first() != Some(&b'{') {
        return None;
    }
    let doc = crate::json::parse(body).ok()?;
    let r = from_value(doc.root())?;
    Some(summarize(&r))
}

/// the line under a tour's prose for a property that did not hold
pub fn write_counterexample(b: &mut Buf, r: &Record) {
    b.s(b"    counterexample  ");
    b.s(r.id);
    b.s(b"  ");
    match r.counterexample {
        Some(c) => write_value(b, c),
        None => b.s(b"(none given)"),
    }
    b.s(b"  (");
    match r.seed {
        Some(s) => {
            b.s(b"seed ");
            b.num(s);
        }
        None => b.s(b"no seed"),
    }
    let n = r.shrinks.unwrap_or(0);
    b.s(b", ");
    b.int(n);
    b.s(if n == 1 { b" shrink)" } else { b" shrinks)" });
}

/// a cheap test a reader can make without parsing: the line has a property's shape
pub fn looks_like_line(t: &[u8]) -> bool {
    t.starts_with(PREFIX)
        && t.get(PREFIX.len()) == Some(&b'{')
        && t.len() > PREFIX.len() + 2
        && t.last() == Some(&b']')
        && t[t.len() - 2] == b'}'
}

fn fits(b: &Buf) -> Result<(), OpError> {
    if b.len() > ANSWER_MAX { Err(OpError::OutOfMemory) } else { Ok(()) }
}

/// {"exhaustive":..,"of":..,"inputs":[..],"texts":[..]}: every input when there are no more than the tries, else the
/// origin and tries - 1 seeded draws. Each input is written as it is built: the same bytes the Zig writes after
/// building them all.
fn inputs(d: &Domain, seed: f64, tries: u64) -> Result<Vec<u8>, OpError> {
    let total = domain::size(d);
    let exhaustive = total.is_some_and(|t| t <= tries);
    let count = if exhaustive { total.unwrap_or(0) } else { tries };
    let mut b = Buf::new();
    b.s(b"{\"exhaustive\":");
    b.s(if exhaustive { b"true" } else { b"false" });
    if let Some(o) = total {
        b.s(b",\"of\":");
        b.int(i64::try_from(o).map_err(|_| OpError::BadDomain)?);
    }
    b.s(b",\"inputs\":[");
    let mut texts = Buf::new();
    for i in 0..count {
        let mut budget = Budget::new();
        let input = if exhaustive {
            domain::input_at(d, i, &mut budget)?
        } else if i == 0 {
            domain::origin_input(d, &mut budget)?
        } else {
            domain::draw_input(d, seed, i, &mut budget)?
        };
        let mut t = Buf::new();
        domain::write_input(&mut t, d, &input);
        if i > 0 {
            b.c(b',');
            texts.c(b',');
        }
        b.s(t.bytes());
        texts.js(t.bytes());
        if b.len().saturating_add(texts.len()) > ANSWER_MAX {
            return Err(OpError::OutOfMemory);
        }
    }
    b.s(b"],\"texts\":[");
    b.s(texts.bytes());
    drop(texts);
    b.s(b"]}");
    fits(&b)?;
    Ok(b.done())
}

/// {"candidates":[..],"texts":[..]}: the candidates simpler than a failing input, simplest first
fn shrink(d: &Domain, input: Value) -> Result<Vec<u8>, OpError> {
    let mut budget = Budget::new();
    let input = domain::read_input(d, input, &mut budget)?;
    let cs = domain::shrink(d, &input, &mut budget)?;
    let mut b = Buf::new();
    b.s(b"{\"candidates\":[");
    for (i, c) in cs.iter().enumerate() {
        if i > 0 {
            b.c(b',');
        }
        domain::write_input(&mut b, d, c);
    }
    b.s(b"],\"texts\":[");
    for (i, c) in cs.iter().enumerate() {
        if i > 0 {
            b.c(b',');
        }
        let mut t = Buf::new();
        domain::write_input(&mut t, d, c);
        b.js(t.bytes());
        fits(&b)?;
    }
    b.s(b"]}");
    fits(&b)?;
    Ok(b.done())
}

/// {"op":"inputs","domain":..,"seed":..,"tries":..} -> {"exhaustive":..,"of":..,"inputs":[..],"texts":[..]}
/// {"op":"shrink","domain":..,"input":{..}}          -> {"candidates":[..],"texts":[..]}
/// {"op":"line","record":{..}}                       -> the line a tour prints
pub fn op(req: Value) -> Result<Vec<u8>, OpError> {
    let name = req.get(b"op").ok_or(OpError::BadRequest)?.str_();
    if name == b"line" {
        let r = from_value(req.get(b"record").ok_or(OpError::BadRequest)?).ok_or(OpError::BadRequest)?;
        let mut b = Buf::new();
        b.s(PREFIX);
        write_record(&mut b, &r);
        b.c(b']');
        fits(&b)?;
        return Ok(b.done());
    }
    // the domain is read before the operation's name is: an unknown operation on an unreadable domain is refused as
    // the domain
    let dv = req.get(b"domain").ok_or(OpError::BadRequest)?;
    let d = domain::parse(dv.str_())?;
    if name == b"inputs" {
        let seed = req.get(b"seed").map_or(0.0, |s| s.num_());
        let tv = req.get(b"tries").ok_or(OpError::BadRequest)?;
        if !is_whole(tv) || tv.int_() < 1 || tv.int_() > 1_000_000 {
            return Err(OpError::BadRequest);
        }
        let tries = u64::try_from(tv.int_()).map_err(|_| OpError::BadRequest)?;
        return inputs(&d, seed, tries);
    }
    if name == b"shrink" {
        return shrink(&d, req.get(b"input").ok_or(OpError::BadRequest)?);
    }
    Err(OpError::BadRequest)
}
