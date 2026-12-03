//! Domains, step V2 of the evidence ladder, ported from `engine/src/testoor_domain.zig` at stzlib 9f08c4dec.
//!
//! A domain is the set of inputs a property is checked over, written as a text: dimensions separated by `;`, each
//! `NAME KIND ...` -- `n int 0..100`, `rate dec 0..0.25 step 0.01`, `algo one quick|merge|heap`, `s text 0..12 of
//! mixed`, `xs list 0..10 of int -5..5` (a list of any of these kinds, a list of lists included) and `x either int 0..9
//! or text 0..3 of ascii` (a value of one of several kinds). The core answers three questions about it, the same in
//! every language: the inputs (every value in order when there are no more than the tries, else the origin and seeded
//! draws), the shrink candidates of a failing input (simplest first), and the size (none past 2^53).
//!
//! A `dec` is held as an integer count of its step's smallest unit, so 0.07 is 7 hundredths and never a float.
//!
//! Where this port differs from the Zig column (each one in the unit's report):
//!   - a decimal bound past i64 (`dec 0..9223372036854775808 step 1`), and a dec whose span B - A passes i64, are
//!     refused as a domain that cannot be read: the Zig adds without a check there and stops the host;
//!   - a kind holds at most MAX_NEST levels of kinds inside it (a list's element, an either's alternatives); a deeper
//!     domain is refused as one that cannot be read, where the Zig recurses once per level until the host's stack
//!     runs out;
//!   - the values one input or one shrink builds are counted, and past CELLS the request is refused as out of memory,
//!     the Zig's answer when its allocator fails (the Zig allocates until the machine's memory is spent);
//!   - values are shared between candidates (Rc), as the Zig's slices are, and the candidates of a text or a list are
//!     told apart by a hash before they are compared, which keeps the Zig's list and its order.

use crate::json::Value;
use crate::text::{self, Buf};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Why a domain or an input is refused: the Zig's error.BadDomain, and its error.OutOfMemory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    BadDomain,
    OutOfMemory,
}

type Res<T> = Result<T, Error>;
const BAD: Error = Error::BadDomain;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Int,
    Dec,
    One,
    Text,
    List,
    Either,
}

pub struct Dim {
    pub name: Vec<u8>,
    pub kind: Kind,
    /// int: the bounds; dec: the bounds in the step's smallest unit; text and list: the lengths
    pub lo: i64,
    pub hi: i64,
    /// dec: the step in that unit, and the decimals a value is written with
    pub step: i64,
    pub scale: u32,
    pub options: Vec<Vec<u8>>,
    pub alphabet: Vec<u32>,
    /// text: each letter's position in the alphabet
    letters: HashMap<u32, usize>,
    /// list: the kind of its elements
    pub elem: Option<Box<Dim>>,
    /// either: the kinds a value may be of, in order; no alternative is itself an either
    pub alts: Vec<Dim>,
}

impl Dim {
    fn new(name: &[u8], kind: Kind) -> Dim {
        Dim {
            name: name.to_vec(),
            kind,
            lo: 0,
            hi: 0,
            step: 1,
            scale: 0,
            options: Vec::new(),
            alphabet: Vec::new(),
            letters: HashMap::new(),
            elem: None,
            alts: Vec::new(),
        }
    }

    fn elem(&self) -> Res<&Dim> {
        self.elem.as_deref().ok_or(BAD)
    }
}

pub struct Domain {
    pub dims: Vec<Dim>,
}

/// One value of one dimension: a number for int, a position for dec and one, letters for text, the values of a list,
/// and for an either which alternative and its value.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Val {
    Int(i64),
    Pos(i64),
    Text(Rc<[u32]>),
    List(Rc<[Val]>),
    Alt(usize, Rc<Val>),
}

pub const MAX_EXACT: u64 = 1 << 53;

/// the most joint candidates one shrink offers
pub const MAX_JOINT: usize = 400;

/// the most levels of kinds inside one dimension's kind (this port's bound; the Zig has none but its stack)
pub const MAX_NEST: usize = 1000;

/// the most values and letters one input, or one shrink, builds (this port's bound; the Zig's is the machine's memory)
pub const CELLS: u64 = 1 << 26;

/// What is left of CELLS for the input or the shrink being built.
pub struct Budget {
    left: u64,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget { left: CELLS }
    }
}

impl Budget {
    pub fn new() -> Budget {
        Budget::default()
    }

    fn spend(&mut self, n: usize) -> Res<()> {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        if n > self.left {
            return Err(Error::OutOfMemory);
        }
        self.left -= n;
        Ok(())
    }
}

fn alt_of(w: usize, v: Val, budget: &mut Budget) -> Res<Val> {
    budget.spend(1)?;
    Ok(Val::Alt(w, Rc::new(v)))
}

// ---- alphabets ------------------------------------------------------------------------------------------------------

fn push_range(l: &mut Vec<u32>, from: u32, to: u32, skip: Option<u32>) {
    for c in from..=to {
        if Some(c) != skip {
            l.push(c);
        }
    }
}

fn ascii(l: &mut Vec<u32>) {
    push_range(l, u32::from(b'a'), u32::from(b'z'), None);
    push_range(l, u32::from(b'A'), u32::from(b'Z'), None);
    push_range(l, u32::from(b'0'), u32::from(b'9'), None);
    l.push(32);
    for c in 33u8..=126 {
        if !c.is_ascii_alphanumeric() {
            l.push(u32::from(c));
        }
    }
}

/// the named alphabets, each an ordered list: the first letter is the simplest
pub fn alphabet(name: &[u8]) -> Res<Vec<u32>> {
    let all = name == b"mixed";
    let mut known = all;
    let mut l = Vec::new();
    if all || name == b"ascii" {
        ascii(&mut l);
        known = true;
    }
    if all || name == b"latin" {
        push_range(&mut l, 0xE0, 0xFF, Some(0xF7));
        known = true;
    }
    if all || name == b"greek" {
        push_range(&mut l, 0x3B1, 0x3C9, None);
        known = true;
    }
    if all || name == b"hebrew" {
        push_range(&mut l, 0x5D0, 0x5EA, None);
        known = true;
    }
    if all || name == b"arabic" {
        push_range(&mut l, 0x621, 0x64A, None);
        known = true;
    }
    if all || name == b"cjk" {
        push_range(&mut l, 0x4E00, 0x4E9F, None);
        known = true;
    }
    if all || name == b"emoji" {
        push_range(&mut l, 0x1F600, 0x1F64F, None);
        known = true;
    }
    if !known {
        return Err(BAD);
    }
    Ok(l)
}

// ---- reading a domain -----------------------------------------------------------------------------------------------

fn is_name(s: &[u8]) -> bool {
    !s.is_empty() && !s[0].is_ascii_digit() && s.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

fn parse_int(s: &[u8]) -> Res<i64> {
    text::zig_parse_i64(s).ok_or(BAD)
}

struct Dec {
    units: i64,
    decimals: u32,
}

fn parse_dec(s: &[u8]) -> Res<Dec> {
    if s.is_empty() {
        return Err(BAD);
    }
    let (neg, body) = if s[0] == b'-' { (true, &s[1..]) } else { (false, s) };
    let mut units: i64 = 0;
    let mut decimals: u32 = 0;
    let mut seen_point = false;
    let mut digits = 0usize;
    for &ch in body {
        if ch == b'.' {
            if seen_point {
                return Err(BAD);
            }
            seen_point = true;
            continue;
        }
        if !ch.is_ascii_digit() {
            return Err(BAD);
        }
        units = units.checked_mul(10).ok_or(BAD)?;
        // the Zig adds this digit without a check, and past i64 it stops the host; refused here
        units = units.checked_add(i64::from(ch - b'0')).ok_or(BAD)?;
        digits += 1;
        if seen_point {
            decimals += 1;
            if decimals > 9 {
                return Err(BAD);
            }
        }
    }
    if digits == 0 {
        return Err(BAD);
    }
    // units is at most i64::MAX, so its negation is an i64
    Ok(Dec { units: if neg { -units } else { units }, decimals })
}

fn rescale(d: &Dec, scale: u32) -> Res<i64> {
    d.units.checked_mul(10i64.pow(scale - d.decimals)).ok_or(BAD)
}

fn index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// "A..B" into its two ends
fn bounds(s: &[u8]) -> Res<(&[u8], &[u8])> {
    let at = index_of(s, b"..").ok_or(BAD)?;
    Ok((text::trim_sp(&s[..at]), text::trim_sp(&s[at + 2..])))
}

fn decode_utf8(s: &[u8]) -> Res<Vec<u32>> {
    Ok(std::str::from_utf8(s).map_err(|_| BAD)?.chars().map(u32::from).collect())
}

/// Zig's tokenizeScalar on the byte 32: tokens between runs of spaces, and the rest after the last one read.
struct Tok<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Tok<'a> {
    fn new(s: &'a [u8]) -> Tok<'a> {
        Tok { s, i: 0 }
    }

    fn next(&mut self) -> Option<&'a [u8]> {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
        if self.i == self.s.len() {
            return None;
        }
        let start = self.i;
        while self.i < self.s.len() && self.s[self.i] != b' ' {
            self.i += 1;
        }
        Some(&self.s[start..self.i])
    }

    fn rest(&self) -> &'a [u8] {
        let mut j = self.i;
        while j < self.s.len() && self.s[j] == b' ' {
            j += 1;
        }
        &self.s[j..]
    }
}

/// Zig's splitSequence: every part between the separators, empty ones included.
fn split_seq<'a>(s: &'a [u8], sep: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + sep.len() <= s.len() {
        if &s[i..i + sep.len()] == sep {
            out.push(&s[start..i]);
            i += sep.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&s[start..]);
    out
}

fn parse_dim(seg: &[u8]) -> Res<Dim> {
    let mut it = Tok::new(seg);
    let name = it.next().ok_or(BAD)?;
    if !is_name(name) {
        return Err(BAD);
    }
    let kind_s = it.next().ok_or(BAD)?;
    parse_kind(name, kind_s, text::trim_sp(it.rest()), 0)
}

/// a length range `A..B` of a text or a list: 0 <= A <= B <= 10000
fn lengths(s: &[u8]) -> Res<(i64, i64)> {
    let (a, b) = bounds(s)?;
    let lo = parse_int(a)?;
    let hi = parse_int(b)?;
    if lo < 0 || lo > hi || hi > 10000 {
        return Err(BAD);
    }
    Ok((lo, hi))
}

/// a kind and what follows it: `int 0..9`, `text 0..4 of ascii`, `list 0..3 of int 0..9` (the element read the same
/// way); `depth` is the number of kinds this one is inside
fn parse_kind(name: &[u8], kind_s: &[u8], rest: &[u8], depth: usize) -> Res<Dim> {
    if depth > MAX_NEST {
        return Err(BAD);
    }
    match kind_s {
        b"either" => {
            // alternatives at each " or ": a kind and what follows it, as a list's element is read
            let mut d = Dim::new(name, Kind::Either);
            for part in split_seq(rest, b" or ") {
                let mut kt = Tok::new(text::trim_sp(part));
                let ak = kt.next().ok_or(BAD)?;
                if ak == b"either" {
                    return Err(BAD);
                }
                d.alts.push(parse_kind(b"", ak, text::trim_sp(kt.rest()), depth + 1)?);
            }
            if d.alts.len() < 2 {
                return Err(BAD);
            }
            Ok(d)
        }
        b"list" => {
            let at = index_of(rest, b" of ").ok_or(BAD)?;
            let (lo, hi) = lengths(&rest[..at])?;
            let mut it = Tok::new(text::trim_sp(&rest[at + 4..]));
            let ek = it.next().ok_or(BAD)?;
            let mut d = Dim::new(name, Kind::List);
            d.lo = lo;
            d.hi = hi;
            d.elem = Some(Box::new(parse_kind(b"", ek, text::trim_sp(it.rest()), depth + 1)?));
            Ok(d)
        }
        b"int" => {
            let (a, b) = bounds(rest)?;
            let lo = parse_int(a)?;
            let hi = parse_int(b)?;
            if lo > hi {
                return Err(BAD);
            }
            let mut d = Dim::new(name, Kind::Int);
            d.lo = lo;
            d.hi = hi;
            Ok(d)
        }
        b"dec" => {
            let at = index_of(rest, b" step ").ok_or(BAD)?;
            let (a, b) = bounds(&rest[..at])?;
            let da = parse_dec(a)?;
            let db = parse_dec(b)?;
            let ds = parse_dec(text::trim_sp(&rest[at + 6..]))?;
            let scale = da.decimals.max(db.decimals.max(ds.decimals));
            let lo = rescale(&da, scale)?;
            let hi = rescale(&db, scale)?;
            let step = rescale(&ds, scale)?;
            if lo > hi || step <= 0 {
                return Err(BAD);
            }
            // the Zig subtracts without a check, and a span past i64 stops the host; refused here
            let span = hi.checked_sub(lo).ok_or(BAD)?;
            let mut d = Dim::new(name, Kind::Dec);
            // the grid stops at the last value not above B: span - span % step is at most span, so this stays in i64
            d.lo = lo;
            d.hi = lo + (span - span % step);
            d.step = step;
            d.scale = scale;
            Ok(d)
        }
        b"one" => {
            let mut d = Dim::new(name, Kind::One);
            for o in rest.split(|&c| c == b'|') {
                let t = text::trim_sp(o);
                if t.is_empty() || d.options.iter().any(|seen| seen.as_slice() == t) {
                    return Err(BAD);
                }
                d.options.push(t.to_vec());
            }
            d.hi = i64::try_from(d.options.len()).map_err(|_| BAD)? - 1;
            Ok(d)
        }
        b"text" => {
            let at = index_of(rest, b" of ").ok_or(BAD)?;
            let (lo, hi) = lengths(&rest[..at])?;
            let al_s = text::trim_sp(&rest[at + 4..]);
            let al = if al_s.len() >= 2 && al_s[0] == b'"' && al_s[al_s.len() - 1] == b'"' {
                let al = decode_utf8(&al_s[1..al_s.len() - 1])?;
                let mut seen = HashSet::new();
                if al.is_empty() || !al.iter().all(|c| seen.insert(*c)) {
                    return Err(BAD);
                }
                al
            } else {
                alphabet(al_s)?
            };
            let mut d = Dim::new(name, Kind::Text);
            d.lo = lo;
            d.hi = hi;
            for (i, c) in al.iter().enumerate() {
                d.letters.entry(*c).or_insert(i);
            }
            d.alphabet = al;
            Ok(d)
        }
        _ => Err(BAD),
    }
}

pub fn parse(text: &[u8]) -> Res<Domain> {
    let mut dims: Vec<Dim> = Vec::new();
    for s in text.split(|&c| c == b';') {
        let seg = text::trim_sp(s);
        if seg.is_empty() {
            continue;
        }
        let d = parse_dim(seg)?;
        if dims.iter().any(|e| e.name.eq_ignore_ascii_case(&d.name)) {
            return Err(BAD);
        }
        dims.push(d);
    }
    if dims.is_empty() {
        return Err(BAD);
    }
    Ok(Domain { dims })
}

// ---- sizes ----------------------------------------------------------------------------------------------------------

fn sat_mul(x: u64, y: u64) -> u64 {
    match x.checked_mul(y) {
        Some(r) if r <= MAX_EXACT => r,
        _ => MAX_EXACT + 1,
    }
}

fn count_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// the number of grid values of a dec: hi - lo is in i64 (parse_kind checked it) and a whole number of steps
fn dec_count(d: &Dim) -> u64 {
    (d.hi.abs_diff(d.lo) / d.step.unsigned_abs()).saturating_add(1)
}

/// the number of values of one dimension, above 2^53 meaning unbounded
pub fn dim_size(d: &Dim) -> u64 {
    match d.kind {
        Kind::Int => d.hi.abs_diff(d.lo).saturating_add(1),
        Kind::Dec => dec_count(d),
        Kind::One => count_u64(d.options.len()),
        Kind::Either => {
            let t = d.alts.iter().fold(0u64, |t, x| t.saturating_add(dim_size(x)));
            if t > MAX_EXACT { MAX_EXACT + 1 } else { t }
        }
        Kind::Text | Kind::List => {
            let k = if d.kind == Kind::Text {
                count_u64(d.alphabet.len())
            } else {
                d.elem.as_deref().map_or(1, dim_size)
            };
            let mut total: u64 = 0;
            let mut pw: u64 = 1;
            let mut len: i64 = 0;
            while len <= d.hi {
                if len >= d.lo {
                    total = total.saturating_add(pw);
                }
                if total > MAX_EXACT {
                    return MAX_EXACT + 1;
                }
                pw = sat_mul(pw, k);
                len += 1;
            }
            total
        }
    }
}

/// the domain's size, or None when it passes 2^53
pub fn size(d: &Domain) -> Option<u64> {
    let mut s: u64 = 1;
    for dim in &d.dims {
        s = sat_mul(s, dim_size(dim));
        if s > MAX_EXACT {
            return None;
        }
    }
    Some(s)
}

// ---- origins --------------------------------------------------------------------------------------------------------

fn near_zero(lo: i64, hi: i64) -> i64 {
    if lo >= 0 {
        lo
    } else if hi <= 0 {
        hi
    } else {
        0
    }
}

/// the grid position of a dec nearest 0; a tie goes to the lower
fn dec_origin(d: &Dim) -> i64 {
    if d.lo >= 0 {
        return 0;
    }
    // every quantity here lies between lo and hi, or between 0 and hi - lo, all inside i64 (parse_kind checked)
    let n = (d.hi - d.lo) / d.step;
    if d.hi <= 0 {
        return n;
    }
    let k0 = (-d.lo) / d.step;
    let v0 = d.lo + k0 * d.step;
    let v1 = v0 + d.step;
    if k0 + 1 <= n && v1 < -v0 { k0 + 1 } else { k0 }
}

fn length(n: i64) -> Res<usize> {
    usize::try_from(n).map_err(|_| BAD)
}

/// the simplest value of a dimension
pub fn origin(d: &Dim, budget: &mut Budget) -> Res<Val> {
    Ok(match d.kind {
        Kind::Int => Val::Int(near_zero(d.lo, d.hi)),
        Kind::Dec => Val::Pos(dec_origin(d)),
        Kind::One => Val::Pos(0),
        Kind::Text => {
            let n = length(d.lo)?;
            budget.spend(n)?;
            let c = *d.alphabet.first().ok_or(BAD)?;
            Val::Text(vec![c; n].into())
        }
        Kind::List => {
            let n = length(d.lo)?;
            budget.spend(n)?;
            if n == 0 {
                Val::List(Vec::new().into())
            } else {
                // every element is the element's origin: one value, shared
                let o = origin(d.elem()?, budget)?;
                Val::List(vec![o; n].into())
            }
        }
        Kind::Either => alt_of(0, origin(&d.alts[0], budget)?, budget)?,
    })
}

/// a dimension's origin for each dimension: the first input of a run of draws
pub fn origin_input(d: &Domain, budget: &mut Budget) -> Res<Vec<Val>> {
    budget.spend(d.dims.len())?;
    d.dims.iter().map(|dim| origin(dim, budget)).collect()
}

// ---- every value, in order ------------------------------------------------------------------------------------------

/// the length of the idx-th value of a text or list dimension whose positions hold k values each, and the index of
/// that value among the values of its length
fn length_of(d: &Dim, k: u64, idx: u64) -> Res<(i64, u64)> {
    let mut rest = idx;
    let mut len = d.lo;
    loop {
        if len > d.hi {
            return Err(BAD);
        }
        let mut count: u64 = 1;
        for _ in 0..len {
            count = sat_mul(count, k);
        }
        if rest < count {
            return Ok((len, rest));
        }
        rest -= count;
        len += 1;
    }
}

/// the idx-th value of a dimension in its order (idx below dim_size)
fn nth(d: &Dim, idx: u64, budget: &mut Budget) -> Res<Val> {
    match d.kind {
        Kind::Either => {
            let mut rest = idx;
            for (w, x) in d.alts.iter().enumerate() {
                let n = dim_size(x);
                if rest < n {
                    let v = nth(x, rest, budget)?;
                    return alt_of(w, v, budget);
                }
                rest -= n;
            }
            Err(BAD)
        }
        Kind::List => {
            let e = d.elem()?;
            let k = dim_size(e);
            let (len, mut rest) = length_of(d, k, idx)?;
            let n = length(len)?;
            budget.spend(n)?;
            // the last element changes fastest
            let mut l = Vec::with_capacity(n);
            for _ in 0..n {
                l.push(nth(e, rest % k, budget)?);
                rest /= k;
            }
            l.reverse();
            Ok(Val::List(l.into()))
        }
        Kind::Int => Ok(Val::Int(d.lo.checked_add(i64::try_from(idx).map_err(|_| BAD)?).ok_or(BAD)?)),
        Kind::Dec | Kind::One => Ok(Val::Pos(i64::try_from(idx).map_err(|_| BAD)?)),
        Kind::Text => {
            let k = count_u64(d.alphabet.len());
            let (len, mut rest) = length_of(d, k, idx)?;
            let n = length(len)?;
            budget.spend(n)?;
            let mut l = Vec::with_capacity(n);
            for _ in 0..n {
                l.push(d.alphabet[usize::try_from(rest % k).map_err(|_| BAD)?]);
                rest /= k;
            }
            l.reverse();
            Ok(Val::Text(l.into()))
        }
    }
}

/// the i-th input of a domain, the last dimension changing fastest (enumerate's order)
pub fn input_at(d: &Domain, i: u64, budget: &mut Budget) -> Res<Vec<Val>> {
    budget.spend(d.dims.len())?;
    let mut rest = i;
    let mut vals = Vec::with_capacity(d.dims.len());
    for dim in d.dims.iter().rev() {
        let s = dim_size(dim);
        vals.push(nth(dim, rest % s, budget)?);
        rest /= s;
    }
    vals.reverse();
    Ok(vals)
}

// ---- draws ----------------------------------------------------------------------------------------------------------

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;

/// splitmix64 over the seed's bits and a stream number, then stepped: a draw is a function of the seed, the draw's
/// number and the dimension's, and of nothing else, on any machine
struct Rng {
    x: u64,
}

impl Rng {
    fn new(seed: f64, stream: u64) -> Rng {
        Rng { x: seed.to_bits().wrapping_add(stream.wrapping_add(1).wrapping_mul(GOLDEN)) }
    }

    fn next(&mut self) -> u64 {
        self.x = self.x.wrapping_add(GOLDEN);
        let mut z = self.x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
}

/// a length drawn between lo and hi (0 <= lo <= hi <= 10000)
fn draw_length(d: &Dim, rng: &mut Rng) -> Res<usize> {
    let lo = u64::try_from(d.lo).map_err(|_| BAD)?;
    let span = d.hi.abs_diff(d.lo);
    usize::try_from(lo + rng.below(span + 1)).map_err(|_| BAD)
}

fn draw(d: &Dim, rng: &mut Rng, budget: &mut Budget) -> Res<Val> {
    match d.kind {
        Kind::Either => {
            let w = usize::try_from(rng.below(count_u64(d.alts.len()))).map_err(|_| BAD)?;
            let v = draw(&d.alts[w], rng, budget)?;
            alt_of(w, v, budget)
        }
        Kind::Int => {
            let span = d.hi.abs_diff(d.lo);
            let off = if span == u64::MAX { rng.next() } else { rng.below(span + 1) };
            Ok(Val::Int(i64::try_from(i128::from(d.lo) + i128::from(off)).map_err(|_| BAD)?))
        }
        Kind::Dec | Kind::One => Ok(Val::Pos(i64::try_from(rng.below(dim_size(d))).map_err(|_| BAD)?)),
        Kind::Text => {
            let n = draw_length(d, rng)?;
            budget.spend(n)?;
            let k = count_u64(d.alphabet.len());
            let mut l = Vec::with_capacity(n);
            for _ in 0..n {
                l.push(d.alphabet[usize::try_from(rng.below(k)).map_err(|_| BAD)?]);
            }
            Ok(Val::Text(l.into()))
        }
        Kind::List => {
            let n = draw_length(d, rng)?;
            budget.spend(n)?;
            let e = d.elem()?;
            let mut l = Vec::with_capacity(n);
            for _ in 0..n {
                l.push(draw(e, rng, budget)?);
            }
            Ok(Val::List(l.into()))
        }
    }
}

/// the j-th draw of a run (j from 1; the origin is the 0th): dimension k drawn from stream j * 1024 + k
pub fn draw_input(d: &Domain, seed: f64, j: u64, budget: &mut Budget) -> Res<Vec<Val>> {
    budget.spend(d.dims.len())?;
    let mut vals = Vec::with_capacity(d.dims.len());
    for (k, dim) in d.dims.iter().enumerate() {
        let mut rng = Rng::new(seed, j.wrapping_mul(1024).wrapping_add(count_u64(k)));
        vals.push(draw(dim, &mut rng, budget)?);
    }
    Ok(vals)
}

// ---- shrinking ------------------------------------------------------------------------------------------------------

/// toward `o` from `v`, halving the distance: v - d, v - d/2, v - d/4 ... v - 1 (each once, never v)
fn halving(v: i64, o: i64) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    // o lies between the bounds v was read against, on v's side of zero or at it, so v - o is an i64
    let Some(mut i) = v.checked_sub(o) else { return out };
    while i != 0 {
        let c = v - i;
        if !out.contains(&c) {
            out.push(c);
        }
        i /= 2;
    }
    out
}

/// the candidates of one text or list, each once and never the value itself, in the order offered: the Zig compares
/// each with every earlier one; a hash finds the earlier ones that can be equal, and only those are compared
struct Seen<T> {
    items: Vec<T>,
    index: HashMap<u64, Vec<usize>>,
}

impl<T: Hash + Eq> Seen<T> {
    fn new() -> Seen<T> {
        Seen { items: Vec::new(), index: HashMap::new() }
    }

    fn add(&mut self, c: T, input: &T) {
        if c == *input {
            return;
        }
        let mut h = DefaultHasher::new();
        c.hash(&mut h);
        let slot = self.index.entry(h.finish()).or_default();
        if slot.iter().any(|&i| self.items[i] == c) {
            return;
        }
        slot.push(self.items.len());
        self.items.push(c);
    }
}

fn without<T: Clone>(l: &[T], i: usize) -> Rc<[T]> {
    let mut c = Vec::with_capacity(l.len().saturating_sub(1));
    c.extend_from_slice(&l[..i]);
    c.extend_from_slice(&l[i + 1..]);
    c.into()
}

/// a text or a list shrinks shorter first (its first `lo` elements, its first half, each element left out); the
/// caller then offers each element changed in place
fn shorter<T: Clone + Hash + Eq>(d: &Dim, cur: &Rc<[T]>, seen: &mut Seen<Rc<[T]>>, budget: &mut Budget) -> Res<()> {
    let n = i64::try_from(cur.len()).map_err(|_| BAD)?;
    if d.lo < n {
        let lo = length(d.lo)?;
        budget.spend(lo)?;
        seen.add(cur[..lo].into(), cur);
    }
    let mid = d.lo + (n - d.lo) / 2;
    if mid > d.lo && mid < n {
        let m = length(mid)?;
        budget.spend(m)?;
        seen.add(cur[..m].into(), cur);
    }
    if n - 1 >= d.lo {
        for i in 0..cur.len() {
            budget.spend(cur.len() - 1)?;
            seen.add(without(cur, i), cur);
        }
    }
    Ok(())
}

fn text_candidates(d: &Dim, cur: &Rc<[u32]>, budget: &mut Budget) -> Res<Vec<Rc<[u32]>>> {
    let mut seen = Seen::new();
    shorter(d, cur, &mut seen, budget)?;
    for (i, ch) in cur.iter().enumerate() {
        // a letter outside the alphabet is kept as it is
        let Some(&idx) = d.letters.get(ch) else { continue };
        for ni in halving(i64::try_from(idx).map_err(|_| BAD)?, 0) {
            budget.spend(cur.len())?;
            let mut c = cur.to_vec();
            c[i] = d.alphabet[length(ni)?];
            seen.add(c.into(), cur);
        }
    }
    Ok(seen.items)
}

fn list_candidates(d: &Dim, cur: &Rc<[Val]>, budget: &mut Budget) -> Res<Vec<Rc<[Val]>>> {
    let mut seen = Seen::new();
    shorter(d, cur, &mut seen, budget)?;
    let e = d.elem()?;
    for (i, v) in cur.iter().enumerate() {
        for nv in val_candidates(e, v, budget)? {
            budget.spend(cur.len())?;
            let mut c = cur.to_vec();
            c[i] = nv;
            seen.add(c.into(), cur);
        }
    }
    Ok(seen.items)
}

/// the values simpler than `v` in one dimension, simplest first
fn val_candidates(d: &Dim, v: &Val, budget: &mut Budget) -> Res<Vec<Val>> {
    let out = match (d.kind, v) {
        (Kind::Int, Val::Int(x)) => halving(*x, near_zero(d.lo, d.hi)).into_iter().map(Val::Int).collect(),
        (Kind::Dec, Val::Pos(p)) => halving(*p, dec_origin(d)).into_iter().map(Val::Pos).collect(),
        (Kind::One, Val::Pos(p)) => {
            budget.spend(length(*p)?)?;
            (0..*p).map(Val::Pos).collect()
        }
        (Kind::Text, Val::Text(t)) => text_candidates(d, t, budget)?.into_iter().map(Val::Text).collect(),
        (Kind::List, Val::List(l)) => list_candidates(d, l, budget)?.into_iter().map(Val::List).collect(),
        // an earlier alternative's origin first, simplest first, then the value's own simpler ones in its alternative
        (Kind::Either, Val::Alt(w, inner)) => {
            let mut vals = Vec::new();
            for x in 0..*w {
                let o = origin(&d.alts[x], budget)?;
                vals.push(alt_of(x, o, budget)?);
            }
            for c in val_candidates(&d.alts[*w], inner, budget)? {
                vals.push(alt_of(*w, c, budget)?);
            }
            vals
        }
        _ => return Err(BAD),
    };
    Ok(out)
}

/// the candidates simpler than a failing input, simplest first: each dimension in the order written, the others held;
/// then two list dimensions together
pub fn shrink(d: &Domain, input: &[Val], budget: &mut Budget) -> Res<Vec<Vec<Val>>> {
    let mut out = Vec::new();
    for (k, dim) in d.dims.iter().enumerate() {
        for v in val_candidates(dim, &input[k], budget)? {
            budget.spend(input.len())?;
            let mut c = input.to_vec();
            c[k] = v;
            out.push(c);
        }
    }
    joint_candidates(d, input, &mut out, budget)?;
    Ok(out)
}

/// Two list dimensions shrunk TOGETHER, after every candidate that changes one: an element left out of each, the same
/// position out of both first, then every other pair, MAX_JOINT at most.
fn joint_candidates(d: &Domain, input: &[Val], out: &mut Vec<Vec<Val>>, budget: &mut Budget) -> Res<()> {
    let mut n = 0usize;
    for (k1, d1) in d.dims.iter().enumerate() {
        if d1.kind != Kind::List {
            continue;
        }
        for (k2, d2) in d.dims.iter().enumerate().skip(k1 + 1) {
            if d2.kind != Kind::List {
                continue;
            }
            let (Val::List(l1), Val::List(l2)) = (&input[k1], &input[k2]) else { return Err(BAD) };
            if l1.is_empty() || l2.is_empty() {
                continue;
            }
            let n1 = i64::try_from(l1.len()).map_err(|_| BAD)?;
            let n2 = i64::try_from(l2.len()).map_err(|_| BAD)?;
            if n1 - 1 < d1.lo || n2 - 1 < d2.lo {
                continue;
            }
            for pass in 0..2 {
                for i in 0..l1.len() {
                    for j in 0..l2.len() {
                        if (pass == 0) != (i == j) {
                            continue;
                        }
                        if n >= MAX_JOINT {
                            return Ok(());
                        }
                        budget.spend(l1.len() - 1 + l2.len() - 1 + input.len())?;
                        let mut c = input.to_vec();
                        c[k1] = Val::List(without(l1, i));
                        c[k2] = Val::List(without(l2, j));
                        out.push(c);
                        n += 1;
                    }
                }
            }
        }
    }
    Ok(())
}

// ---- inputs as JSON, both ways --------------------------------------------------------------------------------------

fn write_dec(b: &mut Buf, d: &Dim, pos: i64) {
    // pos is a grid position, so the value lies between lo and hi
    let units = i64::try_from(i128::from(d.lo) + i128::from(pos) * i128::from(d.step)).unwrap_or(d.hi);
    if d.scale == 0 {
        b.int(units);
        return;
    }
    let p = 10u64.pow(d.scale);
    let mag = units.unsigned_abs();
    if units < 0 {
        b.c(b'-');
    }
    b.s((mag / p).to_string().as_bytes());
    b.c(b'.');
    // the decimals, zeros on the left included: 7 hundredths is ".07"
    let width = usize::try_from(d.scale).unwrap_or(9);
    b.s(format!("{:0width$}", mag % p).as_bytes());
}

fn write_text(b: &mut Buf, l: &[u32]) {
    let mut bytes = Vec::with_capacity(l.len());
    let mut tmp = [0u8; 4];
    for &cp in l {
        if let Some(ch) = char::from_u32(cp) {
            bytes.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
        }
    }
    b.js(&bytes);
}

fn write_val(b: &mut Buf, d: &Dim, v: &Val) {
    match (d.kind, v) {
        (Kind::Int, Val::Int(x)) => b.int(*x),
        (Kind::Dec, Val::Pos(p)) => {
            b.c(b'"');
            write_dec(b, d, *p);
            b.c(b'"');
        }
        (Kind::One, Val::Pos(p)) => {
            if let Some(o) = usize::try_from(*p).ok().and_then(|i| d.options.get(i)) {
                b.js(o);
            }
        }
        (Kind::Text, Val::Text(t)) => write_text(b, t),
        (Kind::List, Val::List(l)) => {
            b.c(b'[');
            if let Some(e) = d.elem.as_deref() {
                for (i, x) in l.iter().enumerate() {
                    if i > 0 {
                        b.c(b',');
                    }
                    write_val(b, e, x);
                }
            }
            b.c(b']');
        }
        (Kind::Either, Val::Alt(w, inner)) => write_val(b, &d.alts[*w], inner),
        // a value is always built against its own dimension
        _ => {}
    }
}

/// an input as the JSON object a tour receives: one key per dimension, an int a number, a list an array, every other
/// value text
pub fn write_input(b: &mut Buf, d: &Domain, input: &[Val]) {
    b.c(b'{');
    for (k, dim) in d.dims.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.js(&dim.name);
        b.c(b':');
        write_val(b, dim, &input[k]);
    }
    b.c(b'}');
}

/// a member of an object, its key compared without ASCII case (Ring's hash lists fold it); the first that matches
fn field<'a>(v: Value<'a>, name: &[u8]) -> Option<Value<'a>> {
    v.pairs()?.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, x)| x)
}

/// an input a tour sends back, read against its domain
pub fn read_input(d: &Domain, v: Value, budget: &mut Budget) -> Res<Vec<Val>> {
    budget.spend(d.dims.len())?;
    let mut vals = Vec::with_capacity(d.dims.len());
    for dim in &d.dims {
        let x = field(v, &dim.name).ok_or(BAD)?;
        vals.push(read_val(dim, x, budget)?);
    }
    Ok(vals)
}

/// a length read back: between lo and hi
fn in_lengths(d: &Dim, n: usize) -> bool {
    i64::try_from(n).is_ok_and(|n| n >= d.lo && n <= d.hi)
}

/// one value of one dimension, read from the JSON a tour sent back; anything outside the dimension is refused
fn read_val(d: &Dim, x: Value, budget: &mut Budget) -> Res<Val> {
    match d.kind {
        // the first alternative that takes the value: a number is an int's before it is a dec's
        Kind::Either => {
            for (w, alt) in d.alts.iter().enumerate() {
                match read_val(alt, x, budget) {
                    Ok(v) => return alt_of(w, v, budget),
                    Err(Error::BadDomain) => continue,
                    Err(e) => return Err(e),
                }
            }
            Err(BAD)
        }
        Kind::List => {
            let items = x.arr().ok_or(BAD)?;
            if !in_lengths(d, items.len()) {
                return Err(BAD);
            }
            budget.spend(items.len())?;
            let e = d.elem()?;
            let mut l = Vec::with_capacity(items.len());
            for it in items {
                l.push(read_val(e, it, budget)?);
            }
            Ok(Val::List(l.into()))
        }
        Kind::Int => {
            let n = if let Some(f) = x.num() {
                f
            } else if let Some(s) = x.str_opt() {
                text::parse_number(s).ok_or(BAD)?
            } else {
                return Err(BAD);
            };
            if n != n.floor() || n.abs() > 9.0e18 {
                return Err(BAD);
            }
            let i = stz_seam::exact_i64(n).ok_or(BAD)?;
            if i < d.lo || i > d.hi {
                return Err(BAD);
            }
            Ok(Val::Int(i))
        }
        Kind::Dec => {
            let s: Vec<u8> = if let Some(s) = x.str_opt() {
                s.to_vec()
            } else if let Some(f) = x.num() {
                // the Zig prints the number with {d} into 64 bytes; a longer one is refused there
                let t = text::fmt_f64(f);
                if t.len() > 64 {
                    return Err(BAD);
                }
                t.into_bytes()
            } else {
                return Err(BAD);
            };
            let dv = parse_dec(&s)?;
            if dv.decimals > d.scale {
                return Err(BAD);
            }
            let units = rescale(&dv, d.scale)?;
            if units < d.lo || units > d.hi || (units - d.lo) % d.step != 0 {
                return Err(BAD);
            }
            Ok(Val::Pos((units - d.lo) / d.step))
        }
        Kind::One => {
            let s = x.str_();
            let i = d.options.iter().position(|o| o.as_slice() == s).ok_or(BAD)?;
            Ok(Val::Pos(i64::try_from(i).map_err(|_| BAD)?))
        }
        Kind::Text => {
            // a text is sent back as a JSON string; a number is not a text of this domain
            let sv = x.str_opt().ok_or(BAD)?;
            let l = decode_utf8(sv)?;
            if !in_lengths(d, l.len()) {
                return Err(BAD);
            }
            budget.spend(l.len())?;
            Ok(Val::Text(l.into()))
        }
    }
}
