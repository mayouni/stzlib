//! Part D1 of GPU-SPLIT-01: the W-string -> WGSL transpiler, and the parts of `gpu_wgsl.zig` the later parts share.
//!
//! Ported from `engine/src/gpu_wgsl.zig` at stzlib 9f08c4dec, lines 1-2625 (the transpiler and the roofs), with the
//! interpreter's function table (`Op`, `FUNCS`) the rewriter reads. A SPEC is line-based (`in a`, `scalar k`, `out c`,
//! `guard { ... }`, `shared t 256`, `stage { ... }`, `reduce t sum`, `accumulate { ... }`, `tiles t { ... }`,
//! `width w`, `depth d`, `body { @c = ... }`); the transpiler parses it into a [`Decl`], rewrites every expression
//! through ONE typed recursive descent (the [`Rewriter`]), and emits a complete compute kernel on the ops binding
//! contract. Every refusal is a sentence in the error slot ([`last_error`]), the one stzenginegpuwgslerror answers.
//!
//! Parts D2 (the interpreter, the fragment stage, the spec readers), G (the checker) and H (the fuzzer) read the same
//! descriptions, so the parser, the rewriter, the types, the condition shapes, the loops and the error slot are public
//! here, and the interpreter's own items (its program, its evaluator) are D2's.
//!
//! The Zig builds in fixed stack buffers (the same file compiles into stz.wasm, which has no allocator). Each
//! capacity that REFUSES BY NAME is kept, with its sentence: an expression of 4,096 bytes, a guard of 1,024, a schedule
//! of 12,288, a `when` value of 4,096, and the others below. Two Zig buffers that would cut or empty an answer are not
//! kept: the kernel is answered whole (the Zig bridge writes it into 8,192 bytes and refuses a longer one with
//! "kernel too large for the output buffer"), and a refusal sentence is kept whole (the Zig file prints it into 256
//! bytes, and a longer one -- a name or a line the sentence quotes -- leaves the error EMPTY).
//!
//! One Zig behaviour is kept although it reads as a slip: `distance(1, vec2(...))`, a number first and a vector
//! after it, is refused with NO sentence (planCall's `vecSame` finds the first argument equal to itself and sets
//! none), so the error slot stays empty.

use std::sync::{Mutex, MutexGuard, PoisonError};

// ---- the error slot ---------------------------------------------------------------------------------------------------

static ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn error_slot() -> MutexGuard<'static, Vec<u8>> {
    ERROR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A refusal: its sentence is in the error slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failed;

pub type Res<T> = Result<T, Failed>;

/// Refuse with `sentence`, which the error slot keeps whole.
pub fn fail<T>(sentence: Vec<u8>) -> Res<T> {
    *error_slot() = sentence;
    Err(Failed)
}

/// The sentence of the last refusal; empty when the last transpile was admitted.
pub fn last_error() -> Vec<u8> {
    error_slot().clone()
}

/// Empty the error slot, as every transpile does first.
pub fn clear_error() {
    error_slot().clear();
}

/// One piece of a sentence: a constant text, the caller's bytes, or a number written in decimal.
pub trait Piece {
    fn put_into(&self, v: &mut Vec<u8>);
}

impl Piece for &str {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.extend_from_slice(self.as_bytes());
    }
}

impl Piece for &[u8] {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.extend_from_slice(self);
    }
}

impl Piece for Vec<u8> {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.extend_from_slice(self);
    }
}

impl Piece for usize {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.extend_from_slice(self.to_string().as_bytes());
    }
}

impl Piece for u8 {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.extend_from_slice(self.to_string().as_bytes());
    }
}

/// A byte written as itself (Zig's `{c}`).
pub struct Ch(pub u8);

impl Piece for Ch {
    fn put_into(&self, v: &mut Vec<u8>) {
        v.push(self.0);
    }
}

/// A sentence made of pieces.
macro_rules! msg {
    ($($p:expr),* $(,)?) => {{
        let mut v: Vec<u8> = Vec::new();
        $( $crate::wgsl::Piece::put_into(&$p, &mut v); )*
        v
    }};
}
// for part D2's interpreter, which refuses with the same sentences into the same slot
#[allow(unused_imports)]
pub(crate) use msg;

/// A capacity: a write that would pass it sets `overflow` and writes nothing, as the Zig Cursor does; the refusal
/// that names the capacity is the caller's.
#[derive(Debug, Clone)]
pub struct Cursor {
    pub buf: Vec<u8>,
    cap: usize,
    pub overflow: bool,
}

impl Cursor {
    pub fn new(cap: usize) -> Cursor {
        Cursor { buf: Vec::new(), cap, overflow: false }
    }

    /// A cursor with no capacity: the kernel, answered whole.
    pub fn unbounded() -> Cursor {
        Cursor::new(usize::MAX)
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn put(&mut self, s: &[u8]) {
        if self.overflow || self.buf.len().saturating_add(s.len()) > self.cap {
            self.overflow = true;
            return;
        }
        self.buf.extend_from_slice(s);
    }

    pub fn putc(&mut self, ch: u8) {
        self.put(&[ch]);
    }

    pub fn items(&self) -> &[u8] {
        &self.buf
    }
}

fn insert_at(c: &mut Cursor, pos: usize, ch: u8) {
    if c.overflow || c.buf.len().saturating_add(1) > c.cap {
        c.overflow = true;
        return;
    }
    c.buf.insert(pos, ch);
}

// ---- small readers ----------------------------------------------------------------------------------------------------

/// std.mem.trim with the given bytes.
pub fn trim<'a>(s: &'a [u8], chars: &[u8]) -> &'a [u8] {
    let start = s.iter().position(|c| !chars.contains(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !chars.contains(c)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

pub(crate) fn trim_st(s: &[u8]) -> &[u8] {
    trim(s, b" \t")
}

pub(crate) fn index_of(s: &[u8], ch: u8) -> Option<usize> {
    s.iter().position(|&c| c == ch)
}

pub(crate) fn index_of_any(s: &[u8], set: &[u8]) -> Option<usize> {
    s.iter().position(|c| set.contains(c))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn starts_with_ignore_case(s: &[u8], p: &[u8]) -> bool {
    s.len() >= p.len() && s[..p.len()].eq_ignore_ascii_case(p)
}

fn dec(v: usize) -> Vec<u8> {
    v.to_string().into_bytes()
}

// ---- names --------------------------------------------------------------------------------------------------------------

pub const MAX_VECS: usize = 6; // inputs + the output must fit the 8-buffer dispatch
pub const MAX_SCALARS: usize = 14; // 64-byte params uniform: 8 B (n + pad) + 14 x 4 B
pub const MAX_NAME: usize = 32;

/// The whitelist in WGSL's spelling: a call is written as the entry its name matches in any case (inverseSqrt).
pub const FUNC_WHITELIST: [&str; 30] = [
    "abs", "min", "max", "sqrt", "exp", "log", "sin", "cos", "tan", "floor", "ceil", "pow", "clamp", "sign", "fract",
    "round", "tanh", "mix", "smoothstep", "step", "dot", "cross", "normalize", "length", "distance", "reflect", "atan2",
    "asin", "acos", "inverseSqrt",
];

/// A name of the language: lower-cased, at most 32 bytes. None when the source is longer.
pub fn lower_into(src: &[u8]) -> Option<Vec<u8>> {
    if src.len() > MAX_NAME {
        return None;
    }
    Some(src.to_ascii_lowercase())
}

/// [a-z_][a-z0-9_]*, 1 to 32 bytes.
pub fn valid_ident(s: &[u8]) -> bool {
    if s.is_empty() || s.len() > MAX_NAME {
        return false;
    }
    s.iter().enumerate().all(|(i, &ch)| ch.is_ascii_lowercase() || ch == b'_' || (i > 0 && ch.is_ascii_digit()))
}

pub fn name_in(list: &[Vec<u8>], s: &[u8]) -> Option<usize> {
    list.iter().position(|n| n.as_slice() == s)
}

/// KP0: the names the grammar keeps for itself, with the reason a declaration may not take one.
pub fn reserved_name(s: &[u8]) -> Option<&'static str> {
    match s {
        b"i" => Some("'i' is the element index (@i); it cannot be declared"),
        b"n" => Some("'n' is the element count; it cannot be declared"),
        b"l" => Some("'l' is the thread's index in its group (@l); it cannot be declared"),
        b"g" => Some("'g' is the group's index (@g); it cannot be declared"),
        b"lx" | b"ly" | b"row" | b"col" => {
            Some("'lx', 'ly', 'row' and 'col' are the tile's names (@row, @col); they cannot be declared")
        }
        b"slice" => Some("'slice' is the slice of a 3-D grid (@slice); it cannot be declared"),
        b"acc" => Some("'acc' is the accumulator (@acc); it cannot be declared"),
        _ => None,
    }
}

/// A whole number of 1 to 6 digits.
pub fn parse_size(s: &[u8]) -> Option<usize> {
    if s.is_empty() || s.len() > 6 || !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(s.iter().fold(0usize, |v, &ch| v * 10 + usize::from(ch - b'0')))
}

pub fn is_pow2(v: usize) -> bool {
    v != 0 && (v & (v - 1)) == 0
}

// ---- the declarations ---------------------------------------------------------------------------------------------------

pub const MAX_SHARED: usize = 4;
pub const MAX_SHARED_SIZE: usize = 1024;
pub const MAX_ITEMS: usize = 12;
pub const GROUP: usize = 256; // gpu_host.zig's GROUP
pub const TILE: usize = 16; // a `width` kernel's group is a TILE x TILE square of the output
pub const MAX_ATOM: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Stage,
    Reduce,
    Accumulate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReduceOp {
    Sum,
    Max,
    Min,
}

/// One item of the schedule: a stage, a reduce or an accumulate.
#[derive(Debug, Clone)]
pub struct Item {
    pub kind: ItemKind,
    pub shared: usize,
    pub index: Vec<u8>,
    pub value: Vec<u8>,
    pub op: ReduceOp,
    /// GZ0: the description's line, 1-based
    pub line: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomOp {
    Add,
    Max,
    Min,
}

const MSG_ATOMFORM_A: &str = "an atomic output is written '@";
const MSG_ATOMFORM_B: &str = "[index] += value' (or max=, min=)";
pub(crate) const MSG_ATOMF: &str = "an atomic output holds ints; the value is a float: write int(...)";

/// The declarations a spec makes and its body's right-hand side: what the transpiler EMITS and (part D2) what the
/// interpreter EVALUATES, read by one parser.
#[derive(Debug, Clone, Default)]
pub struct Decl {
    pub ins: Vec<Vec<u8>>,
    pub in_int: Vec<bool>,
    /// floats per element: 1, or a vector's 2 to 4
    pub in_w: Vec<u8>,
    pub scalars: Vec<Vec<u8>>,
    pub sc_int: Vec<bool>,
    pub out_name: Vec<u8>,
    pub out_int: bool,
    pub out_w: u8,
    pub out_atomic: bool,
    pub out_size: usize,
    pub atom_op: Option<AtomOp>,
    pub atom_index: Vec<u8>,
    pub rhs: Vec<u8>,
    /// None: the default guard (i < n); Some("none"): no guard; anything else: the learner's condition
    pub guard: Option<Vec<u8>>,
    pub shared: Vec<Vec<u8>>,
    pub shared_size: Vec<usize>,
    pub items: Vec<Item>,
    /// the first item inside the `tiles` loop
    pub loop_from: Option<usize>,
    pub tiles: Vec<u8>,
    pub tilevar: Vec<u8>,
    pub width: Vec<u8>,
    pub depth: Vec<u8>,
    pub has_acc: bool,
    pub body_line: u16,
    pub guard_line: u16,
}

impl Decl {
    pub fn shared_index(&self, s: &[u8]) -> Option<usize> {
        name_in(&self.shared, s)
    }

    pub(crate) fn out_w(&self) -> u8 {
        self.out_w.max(1)
    }
}

/// GL0: a declaration's name and its type word ('k', 'k float', 'k int', 'k vec2' to 'k vec4'): the name, its int-ness
/// and its width; a refusal for any other word.
fn decl_type(rest: &[u8]) -> Res<(&[u8], bool, u8)> {
    let Some(sp) = index_of_any(rest, b" \t") else {
        return Ok((rest, false, 1));
    };
    let ty = trim_st(&rest[sp..]);
    if ty.eq_ignore_ascii_case(b"int") {
        return Ok((&rest[..sp], true, 1));
    }
    if ty.eq_ignore_ascii_case(b"vec2") || ty.eq_ignore_ascii_case(b"vec3") || ty.eq_ignore_ascii_case(b"vec4") {
        return Ok((&rest[..sp], false, ty[3] - b'0'));
    }
    if !ty.eq_ignore_ascii_case(b"float") {
        return fail(msg!(
            "'",
            ty,
            "' is not a type: a declaration ends with int, float, vec2, vec3 or vec4, or with its name"
        ));
    }
    Ok((&rest[..sp], false, 1))
}

/// `{ ... }` -> the inside, trimmed; the braces are optional.
pub fn unbrace(s: &[u8]) -> &[u8] {
    let b = trim_st(s);
    if b.len() >= 2 && b[0] == b'{' && b[b.len() - 1] == b'}' {
        return trim_st(&b[1..b.len() - 1]);
    }
    b
}

/// Parse the directive lines and the single assignment, or refuse with the sentence the transpiler has always given.
pub fn parse_decl(text: &[u8]) -> Res<Decl> {
    let mut d = Decl { out_w: 1, ..Decl::default() };
    let mut have_out = false;
    let mut body: &[u8] = b"";
    let mut line_no: u16 = 0;
    for raw in text.split(|&c| c == b'\n') {
        line_no = line_no.saturating_add(1);
        let line = trim(raw, b" \t\r");
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b"in ") {
            let (nm, int, w) = decl_type(trim_st(&line[3..]))?;
            let lowered = lower_into(nm).filter(|l| valid_ident(l));
            let Some(lowered) = lowered else {
                return fail(msg!("bad input name: '", nm, "'"));
            };
            if let Some(why) = reserved_name(&lowered) {
                return fail(msg!(why));
            }
            if d.ins.len() == MAX_VECS - 1 {
                return fail(msg!("too many inputs (max ", MAX_VECS - 1, ")"));
            }
            d.ins.push(lowered);
            d.in_int.push(int);
            d.in_w.push(w);
        } else if line.starts_with(b"scalar ") {
            let (nm, int, w) = decl_type(trim_st(&line[7..]))?;
            if w != 1 {
                return fail(msg!("a scalar is one number: '", nm, "' cannot be a vector"));
            }
            let lowered = lower_into(nm).filter(|l| valid_ident(l));
            let Some(lowered) = lowered else {
                return fail(msg!("bad scalar name: '", nm, "'"));
            };
            if let Some(why) = reserved_name(&lowered) {
                return fail(msg!(why));
            }
            if d.scalars.len() == MAX_SCALARS {
                return fail(msg!("too many scalars (max ", MAX_SCALARS, ")"));
            }
            d.scalars.push(lowered);
            d.sc_int.push(int);
        } else if line.starts_with(b"out ") {
            let rest = trim_st(&line[4..]);
            let mut toks = rest.split(|c| *c == b' ' || *c == b'\t').filter(|t| !t.is_empty());
            let t0 = toks.next().unwrap_or(b"");
            let t1 = toks.next().unwrap_or(b"");
            let nm: &[u8];
            if t1.eq_ignore_ascii_case(b"atomic") {
                // GL0 (atomics): out NAME atomic SIZE
                let sz = parse_size(toks.next().unwrap_or(b"")).unwrap_or(0);
                if sz == 0 || sz > MAX_ATOM || toks.next().is_some() {
                    return fail(msg!(
                        "an atomic output is 'out ",
                        t0,
                        " atomic SIZE', SIZE a whole number from 1 to ",
                        MAX_ATOM
                    ));
                }
                d.out_atomic = true;
                d.out_size = sz;
                nm = t0;
            } else {
                let (n, int, w) = decl_type(rest)?;
                d.out_int = int;
                d.out_w = w;
                nm = n;
            }
            if have_out {
                return fail(msg!("only one output (ForEachElement writes one vector)"));
            }
            let lowered = lower_into(nm).filter(|l| valid_ident(l));
            let Some(lowered) = lowered else {
                return fail(msg!("bad output name: '", nm, "'"));
            };
            d.out_name = lowered;
            if let Some(why) = reserved_name(&d.out_name) {
                return fail(msg!(why));
            }
            have_out = true;
        } else if line.starts_with(b"body ") {
            body = trim_st(&line[5..]);
            d.body_line = line_no;
        } else if line.starts_with(b"guard ") {
            d.guard_line = line_no;
            let mut g = trim_st(&line[6..]);
            if g.len() >= 2 && g[0] == b'{' && g[g.len() - 1] == b'}' {
                g = trim_st(&g[1..g.len() - 1]);
            }
            if g.is_empty() {
                return fail(msg!("empty guard (write 'guard none' to omit it)"));
            }
            if d.guard.is_some() {
                return fail(msg!("only one guard line"));
            }
            d.guard = Some(g.to_vec());
        } else if line.starts_with(b"shared ") {
            // KP3: `shared NAME SIZE`
            let rest = trim_st(&line[7..]);
            let Some(sp) = index_of_any(rest, b" \t") else {
                return fail(msg!("shared needs a name and a size: 'shared t 256'"));
            };
            let lowered = lower_into(&rest[..sp]).filter(|l| valid_ident(l));
            let Some(lowered) = lowered else {
                return fail(msg!("bad shared name: '", &rest[..sp], "'"));
            };
            if let Some(why) = reserved_name(&lowered) {
                return fail(msg!(why));
            }
            if name_in(&d.ins, &lowered).is_some() || name_in(&d.scalars, &lowered).is_some() || d.shared_index(&lowered).is_some() {
                return fail(msg!("shared '", lowered, "' is already a name here"));
            }
            let Some(size) = parse_size(trim_st(&rest[sp..])) else {
                return fail(msg!("shared '", lowered.clone(), "' needs a whole number of floats: 'shared ", lowered, " 256'"));
            };
            if size == 0 || size > MAX_SHARED_SIZE {
                return fail(msg!("shared '", lowered, "': ", size, " floats; a group's array holds 1 to ", MAX_SHARED_SIZE));
            }
            if d.shared.len() == MAX_SHARED {
                return fail(msg!("too many shared arrays (max ", MAX_SHARED, ")"));
            }
            let total: usize = size + d.shared_size.iter().sum::<usize>();
            if total > MAX_SHARED_SIZE * MAX_SHARED {
                return fail(msg!("shared memory over ", MAX_SHARED_SIZE * MAX_SHARED, " floats in all (a group has 16 KB)"));
            }
            d.shared.push(lowered);
            d.shared_size.push(size);
        } else if line.starts_with(b"stage ") {
            // KP3: `stage { @t[index] = value }` -- one write per thread, then a barrier
            let b = unbrace(&line[6..]);
            if b.is_empty() || b[0] != b'@' {
                return fail(msg!("a stage is '@shared[index] = expression'"));
            }
            let Some(eq) = index_of(b, b'=') else {
                return fail(msg!("stage has no '='"));
            };
            let lhs = trim_st(&b[1..eq]);
            let Some(br) = index_of(lhs, b'[') else {
                return fail(msg!("a stage writes one slot of a shared array: '@t[@l] = ...'"));
            };
            let Some(lowered) = lower_into(trim_st(&lhs[..br])) else {
                return fail(msg!("bad shared name in the stage"));
            };
            let Some(si) = d.shared_index(&lowered) else {
                return fail(msg!(
                    "stage writes '@",
                    lowered.clone(),
                    "', which is not a shared array (declare it: 'shared ",
                    lowered,
                    " 256')"
                ));
            };
            if lhs[lhs.len() - 1] != b']' {
                return fail(msg!("stage's slot is missing ']'"));
            }
            let index = trim_st(&lhs[br + 1..lhs.len() - 1]);
            if index.is_empty() {
                return fail(msg!("stage's slot is empty: '@", lowered, "[@l]'"));
            }
            let value = trim_st(&b[eq + 1..]);
            if value.is_empty() {
                return fail(msg!("stage has no value after '='"));
            }
            if d.items.len() == MAX_ITEMS {
                return fail(msg!("too many stages (max ", MAX_ITEMS, ")"));
            }
            d.items.push(Item {
                kind: ItemKind::Stage,
                shared: si,
                index: index.to_vec(),
                value: value.to_vec(),
                op: ReduceOp::Sum,
                line: line_no,
            });
        } else if line.starts_with(b"reduce ") {
            // KP3: `reduce NAME sum|max|min`
            let rest = trim_st(&line[7..]);
            let Some(sp) = index_of_any(rest, b" \t") else {
                return fail(msg!("reduce needs an array and an operation: 'reduce t sum'"));
            };
            let Some(lowered) = lower_into(&rest[..sp]) else {
                return fail(msg!("bad shared name in reduce"));
            };
            let Some(si) = d.shared_index(&lowered) else {
                return fail(msg!("reduce over '", lowered, "', which is not a shared array"));
            };
            if !is_pow2(d.shared_size[si]) || d.shared_size[si] > GROUP {
                return fail(msg!(
                    "reduce over '",
                    lowered,
                    "' needs a size that is a power of two up to ",
                    GROUP,
                    ", not ",
                    d.shared_size[si]
                ));
            }
            let Some(opn) = lower_into(trim_st(&rest[sp..])) else {
                return fail(msg!("bad reduce operation"));
            };
            let op = match opn.as_slice() {
                b"sum" => ReduceOp::Sum,
                b"max" => ReduceOp::Max,
                b"min" => ReduceOp::Min,
                _ => return fail(msg!("reduce knows sum, max and min, not '", opn, "'")),
            };
            if d.items.len() == MAX_ITEMS {
                return fail(msg!("too many stages (max ", MAX_ITEMS, ")"));
            }
            d.items.push(Item { kind: ItemKind::Reduce, shared: si, index: Vec::new(), value: Vec::new(), op, line: line_no });
        } else if line.starts_with(b"accumulate ") {
            // KP3: `accumulate { @acc = expression }` -- inside the tiles loop only
            if d.tiles.is_empty() {
                return fail(msg!("accumulate belongs inside a tiles loop: write the 'tiles' line first"));
            }
            if d.has_acc {
                return fail(msg!("only one accumulate line"));
            }
            let b = unbrace(&line[11..]);
            let Some(eq) = index_of(b, b'=') else {
                return fail(msg!("accumulate is '@acc = expression'"));
            };
            let lhs = trim_st(&b[..eq]);
            let is_acc = lhs.len() >= 2 && lhs[0] == b'@' && lower_into(&lhs[1..]).is_some_and(|l| l == b"acc");
            if !is_acc {
                return fail(msg!("accumulate assigns '@acc', not '", lhs, "'"));
            }
            let value = trim_st(&b[eq + 1..]);
            if value.is_empty() {
                return fail(msg!("accumulate has no value after '='"));
            }
            if d.items.len() == MAX_ITEMS {
                return fail(msg!("too many stages (max ", MAX_ITEMS, ")"));
            }
            d.items.push(Item {
                kind: ItemKind::Accumulate,
                shared: 0,
                index: Vec::new(),
                value: value.to_vec(),
                op: ReduceOp::Sum,
                line: line_no,
            });
            d.has_acc = true;
        } else if line.starts_with(b"width ") {
            // KP3: `width w` -- a scalar name or a literal; the output is 2-D, the group a 16 x 16 tile
            if !d.width.is_empty() {
                return fail(msg!("only one width line"));
            }
            d.width = trim_st(&line[6..]).to_vec();
            if d.width.is_empty() {
                return fail(msg!("width needs a scalar or a number: 'width w'"));
            }
        } else if line.starts_with(b"depth ") {
            // GL0 (3-D grids): `depth d` -- d slices, each a `width` grid of 16 x 16 tiles
            if !d.depth.is_empty() {
                return fail(msg!("only one depth line"));
            }
            d.depth = trim_st(&line[6..]).to_vec();
            if d.depth.is_empty() {
                return fail(msg!("depth needs a scalar or a number: 'depth d'"));
            }
        } else if line.starts_with(b"tiles ") {
            // KP3: `tiles t { count }` -- the items after this line repeat count times
            if !d.tiles.is_empty() {
                return fail(msg!("only one tiles line"));
            }
            let rest = trim_st(&line[6..]);
            let Some(sp) = index_of_any(rest, b" \t{") else {
                return fail(msg!("tiles needs a variable and a count: 'tiles t { k / 16 }'"));
            };
            let tv = lower_into(&rest[..sp]).filter(|l| valid_ident(l));
            let Some(tv) = tv else {
                return fail(msg!("tiles' variable must be a name, got '", &rest[..sp], "'"));
            };
            if reserved_name(&tv).is_some()
                || name_in(&d.ins, &tv).is_some()
                || name_in(&d.scalars, &tv).is_some()
                || d.shared_index(&tv).is_some()
            {
                return fail(msg!("tiles' variable '", tv, "' is already a name here"));
            }
            d.tilevar = tv;
            let cnt = unbrace(&rest[sp..]);
            if cnt.is_empty() {
                return fail(msg!("tiles needs a count: 'tiles t { k / 16 }'"));
            }
            d.tiles = cnt.to_vec();
            d.loop_from = Some(d.items.len());
        } else {
            return fail(msg!("unknown spec line: '", line, "'"));
        }
    }
    if !have_out {
        return fail(msg!("no output declared (ReturnsVector missing)"));
    }
    if d.ins.is_empty() {
        return fail(msg!("no inputs declared (TakesVector missing)"));
    }
    if body.is_empty() {
        return fail(msg!("no body (ForEachElement missing)"));
    }
    if name_in(&d.ins, &d.out_name).is_some() {
        return fail(msg!("'", d.out_name.clone(), "' is both input and output"));
    }
    if !d.tiles.is_empty() && d.loop_from == Some(d.items.len()) {
        return fail(msg!("the tiles loop is empty: a stage or an accumulate must follow the tiles line"));
    }
    if !d.width.is_empty() {
        if let Some(v) = parse_size(&d.width) {
            if v == 0 || v % TILE != 0 {
                return fail(msg!("width ", v, " is not a multiple of ", TILE));
            }
        } else if !lower_into(&d.width).is_some_and(|l| name_in(&d.scalars, &l).is_some()) {
            return fail(msg!("width must be a declared scalar or a number, not '", d.width.clone(), "'"));
        }
    }
    if !d.depth.is_empty() {
        if d.width.is_empty() {
            return fail(msg!(MSG_DEPTHWIDTH));
        }
        if let Some(v) = parse_size(&d.depth) {
            if v == 0 {
                return fail(msg!("depth 0 holds no slice"));
            }
        } else if !lower_into(&d.depth).is_some_and(|l| name_in(&d.scalars, &l).is_some()) {
            return fail(msg!("depth must be a declared scalar or a number, not '", d.depth.clone(), "'"));
        }
    }

    // tolerate the W-string's outer braces: '{ @c = ... }'
    let mut b = body;
    if b.len() >= 2 && b[0] == b'{' && b[b.len() - 1] == b'}' {
        b = trim_st(&b[1..b.len() - 1]);
    }
    let out_name = d.out_name.clone();

    // ---- GL0 (atomics): @h[index] += value, max= or min=
    if d.out_atomic {
        let atomform = || msg!(MSG_ATOMFORM_A, out_name.clone(), MSG_ATOMFORM_B);
        if b.is_empty() || b[0] != b'@' {
            return fail(atomform());
        }
        let Some(br) = index_of(b, b'[') else {
            return fail(atomform());
        };
        let hn = trim_st(&b[1..br]);
        if !lower_into(hn).is_some_and(|l| l == out_name) {
            return fail(msg!("body writes '@", hn, "' but the output is '@", out_name, "'"));
        }
        let Some(close) = matching(b, br) else {
            return fail(msg!("missing ']' after '@", out_name, "['"));
        };
        d.atom_index = trim_st(&b[br + 1..close]).to_vec();
        if d.atom_index.is_empty() {
            return fail(msg!("the index of '@", out_name, "[]' is empty"));
        }
        let tail = trim_st(&b[close + 1..]);
        let vstart;
        if tail.starts_with(b"+=") {
            d.atom_op = Some(AtomOp::Add);
            vstart = 2;
        } else if starts_with_ignore_case(tail, b"max=") {
            d.atom_op = Some(AtomOp::Max);
            vstart = 4;
        } else if starts_with_ignore_case(tail, b"min=") {
            d.atom_op = Some(AtomOp::Min);
            vstart = 4;
        } else {
            return fail(atomform());
        }
        d.rhs = trim_st(&tail[vstart..]).to_vec();
        if d.rhs.is_empty() {
            return fail(msg!("empty expression"));
        }
        return Ok(d);
    }
    // ---- the single assignment: @out = rhs
    if b.is_empty() || b[0] != b'@' {
        return fail(msg!("body must be '@", out_name, " = expression'"));
    }
    if let (Some(br), Some(eq0)) = (index_of(b, b'['), index_of(b, b'=')) {
        if br < eq0 {
            return fail(msg!(
                "'@",
                out_name.clone(),
                "[...]' writes an atomic output: declare it 'out ",
                out_name,
                " atomic SIZE'"
            ));
        }
    }
    let Some(eq) = index_of(b, b'=') else {
        return fail(msg!("body has no '='"));
    };
    let lhs = trim_st(&b[1..eq]);
    if !lower_into(lhs).is_some_and(|l| l == out_name) {
        return fail(msg!("body assigns '@", lhs, "' but the output is '@", out_name, "'"));
    }
    d.rhs = trim_st(&b[eq + 1..]).to_vec();
    if d.rhs.is_empty() {
        return fail(msg!("empty expression"));
    }
    Ok(d)
}

// ---- the kernel's text ----------------------------------------------------------------------------------------------------

const DIGITS: &[u8; 4] = b"0123";
const XYZW: &[u8; 4] = b"xyzw";

/// GL0 (typed buffers): the output's store; one float per element is the store every kernel always had.
fn put_store(w: &mut Cursor, d: &Decl, expr: &[u8], atom_idx: &[u8]) {
    let o = d.out_name.as_slice();
    if d.out_atomic {
        // GL0 (atomics): an index outside the counters is dropped, as a stage's is
        w.put(b"{ let k_ = i32(");
        w.put(atom_idx);
        w.put(b"); if (k_ >= 0 && k_ < ");
        w.put(&dec(d.out_size));
        w.put(b") { ");
        w.put(match d.atom_op {
            Some(AtomOp::Max) => b"atomicMax".as_slice(),
            Some(AtomOp::Min) => b"atomicMin",
            _ => b"atomicAdd",
        });
        w.put(b"(&v_");
        w.put(o);
        w.put(b"[u32(k_)], ");
        w.put(expr);
        w.put(b"); } }");
        return;
    }
    let ow = d.out_w();
    if ow == 1 {
        w.put(b"v_");
        w.put(o);
        w.put(b"[i] = ");
        w.put(expr);
        w.putc(b';');
        return;
    }
    w.put(b"let o_ = ");
    w.put(expr);
    w.putc(b';');
    let ns = dec(usize::from(ow));
    for j in 0..usize::from(ow) {
        w.put(b" v_");
        w.put(o);
        w.putc(b'[');
        w.put(&ns);
        w.put(b"u * i");
        if j > 0 {
            w.put(b" + ");
            w.putc(DIGITS[j]);
            w.putc(b'u');
        }
        w.put(b"] = o_.");
        w.putc(XYZW[j]);
        w.putc(b';');
    }
}

/// A neighbour read of input `name`: 0 (or a zero vector) outside its range.
fn put_rd(w: &mut Cursor, name: &[u8], width: u8) {
    if width == 1 {
        w.put(b"fn rd_");
        w.put(name);
        w.put(b"(k : i32) -> f32 {\n  if (k < 0 || u32(k) >= arrayLength(&v_");
        w.put(name);
        w.put(b")) { return 0.0; }\n  return v_");
        w.put(name);
        w.put(b"[u32(k)];\n}\n");
        return;
    }
    let ty: &[u8] = match width {
        2 => b"vec2<f32>",
        3 => b"vec3<f32>",
        _ => b"vec4<f32>",
    };
    let ns = dec(usize::from(width));
    w.put(b"fn rd_");
    w.put(name);
    w.put(b"(k : i32) -> ");
    w.put(ty);
    w.put(b" {\n  if (k < 0 || u32(k) >= arrayLength(&v_");
    w.put(name);
    w.put(b") / ");
    w.put(&ns);
    w.put(b"u) { return ");
    w.put(ty);
    w.put(b"(0.0); }\n  let b = ");
    w.put(&ns);
    w.put(b"u * u32(k);\n  return ");
    w.put(ty);
    w.put(b"(");
    for j in 0..usize::from(width) {
        if j > 0 {
            w.put(b", ");
        }
        w.put(b"v_");
        w.put(name);
        w.put(if j == 0 { b"[b".as_slice() } else { b"[b + " });
        if j > 0 {
            w.putc(DIGITS[j]);
            w.putc(b'u');
        }
        w.put(b"]");
    }
    w.put(b");\n}\n");
}

fn uses(texts: &[&[u8]], needle: &[u8]) -> bool {
    texts.iter().any(|t| contains(t, needle))
}

fn width_text(d: &Decl) -> Option<Vec<u8>> {
    if let Some(v) = parse_size(&d.width) {
        return Some(msg!(v, "u"));
    }
    lower_into(&d.width).map(|l| msg!("u32(p.s_", l, ")"))
}

fn depth_text(d: &Decl) -> Option<Vec<u8>> {
    if let Some(v) = parse_size(&d.depth) {
        return Some(msg!(v, "u"));
    }
    lower_into(&d.depth).map(|l| msg!("u32(p.s_", l, ")"))
}

/// What the expressions of one spec became: the texts the kernel is assembled from.
struct Texts {
    expr: Vec<u8>,
    prelude: Vec<u8>,
    guard: Vec<u8>,
    gpre: Vec<u8>,
    items: Vec<u8>,
    atom_idx: Vec<u8>,
    guard_kind: GuardKind,
    used_rd: [bool; MAX_VECS],
    used_in: [bool; MAX_VECS],
    used_sh: [bool; MAX_SHARED],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Default,
    None,
    Custom,
}

/// The binding lines every kernel begins with.
fn put_bindings(w: &mut Cursor, d: &Decl) {
    w.put(b"struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n");
    w.put(b"@group(0) @binding(0) var<uniform> tile : StzTile;\n");
    w.put(b"struct P { n : u32, pad : u32");
    for s in &d.scalars {
        w.put(b", s_");
        w.put(s);
        w.put(b" : f32");
    }
    w.put(b" }\n@group(0) @binding(1) var<uniform> p : P;\n");
    let mut bind: usize = 2;
    for s in &d.ins {
        w.put(b"@group(0) @binding(");
        w.put(&dec(bind));
        w.put(b") var<storage, read> v_");
        w.put(s);
        w.put(b" : array<f32>;\n");
        bind += 1;
    }
    w.put(b"@group(0) @binding(");
    w.put(&dec(bind));
    w.put(b") var<storage, read_write> v_");
    w.put(&d.out_name);
    w.put(if d.out_atomic { b" : array<atomic<i32>>;\n".as_slice() } else { b" : array<f32>;\n" });
}

/// KP3: the kernel of a spec that uses the group -- shared arrays, a schedule, a width, or the group's own names.
/// Every thread of a group reaches every barrier: the schedule runs for all of them, the guard wraps the body only.
fn emit_group_kernel(w: &mut Cursor, d: &Decl, t: &Texts) -> Res<()> {
    put_bindings(w, d);
    for (s, nm) in d.shared.iter().enumerate() {
        w.put(b"var<workgroup> w_");
        w.put(nm);
        w.put(b" : array<f32, ");
        w.put(&dec(d.shared_size[s]));
        w.put(b">;\n");
    }
    let all: [&[u8]; 6] = [&t.expr, &t.prelude, &t.guard, &t.gpre, &t.items, &t.atom_idx];
    if uses(&all, b"stz_rem(") {
        w.put(REM_WGSL.as_bytes());
    }
    if uses(&all, b"stz_div(") {
        w.put(DIV_WGSL.as_bytes());
    }
    for (s, nm) in d.ins.iter().enumerate() {
        if t.used_rd[s] {
            put_rd(w, nm, d.in_w[s]);
        }
    }
    for (s, nm) in d.shared.iter().enumerate() {
        if !t.used_sh[s] {
            continue;
        }
        w.put(b"fn sh_");
        w.put(nm);
        w.put(b"(k : i32) -> f32 {\n  if (k < 0 || k >= ");
        w.put(&dec(d.shared_size[s]));
        w.put(b") { return 0.0; }\n  return w_");
        w.put(nm);
        w.put(b"[u32(k)];\n}\n");
    }
    w.put(b"@compute @workgroup_size(256)\n");
    w.put(b"fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_index) l : u32) {\n");
    w.put(b"  let g = wid.x + tile.xoff;\n");
    if d.width.is_empty() {
        w.put(b"  let i = g * 256u + l;\n");
    } else {
        let Some(wt) = width_text(d) else {
            return fail(msg!("bad width '", d.width.clone(), "'"));
        };
        w.put(b"  let tpr = ");
        w.put(&wt);
        if d.depth.is_empty() {
            w.put(b" / 16u;\n  let row = (g / tpr) * 16u + l / 16u;\n  let col = (g % tpr) * 16u + l % 16u;\n  let i = row * ");
            w.put(&wt);
            w.put(b" + col;\n");
        } else {
            // GL0 (3-D grids): the groups run slice by slice; row and col are the slice's own
            let Some(dt) = depth_text(d) else {
                return fail(msg!("bad depth '", d.depth.clone(), "'"));
            };
            w.put(b" / 16u;\n  let per = p.n / ");
            w.put(&dt);
            w.put(b";\n  let tps = per / 256u;\n  let slc = g / tps;\n  let gs = g % tps;\n");
            w.put(b"  let row = (gs / tpr) * 16u + l / 16u;\n  let col = (gs % tpr) * 16u + l % 16u;\n  let i = slc * per + row * ");
            w.put(&wt);
            w.put(b" + col;\n");
        }
    }
    w.put(b"  _ = p.n;\n");
    for (s, nm) in d.ins.iter().enumerate() {
        if t.used_in[s] {
            continue;
        }
        w.put(b"  _ = arrayLength(&v_");
        w.put(nm);
        w.put(b");\n");
    }
    if d.has_acc {
        w.put(b"  var acc : f32 = 0.0;\n");
    }
    // the kernel zeroes its workgroup memory itself (wgpu-native 29 did not, measured 2026-10-27)
    if !d.shared.is_empty() {
        for (s, nm) in d.shared.iter().enumerate() {
            w.put(b"  for (var z_ : u32 = l; z_ < ");
            w.put(&dec(d.shared_size[s]));
            w.put(b"u; z_ = z_ + 256u) { w_");
            w.put(nm);
            w.put(b"[z_] = 0.0; }\n");
        }
        w.put(b"  workgroupBarrier();\n");
    }
    w.put(&t.items);
    if t.guard_kind != GuardKind::None {
        if t.guard_kind == GuardKind::Custom {
            w.put(&t.gpre);
            w.put(b"  if (");
            w.put(&t.guard);
            w.put(b") {\n");
        } else {
            w.put(b"  if (i < p.n) {\n");
        }
    }
    w.put(&t.prelude);
    w.put(b"    ");
    put_store(w, d, &t.expr, &t.atom_idx);
    w.put(b"\n");
    if t.guard_kind != GuardKind::None {
        w.put(b"  }\n");
    }
    w.put(b"}\n");
    Ok(())
}

/// The one-dimensional kernel every spec without the group gets.
fn emit_flat_kernel(w: &mut Cursor, d: &Decl, t: &Texts) {
    put_bindings(w, d);
    // KP0: a neighbour read is a helper per input it is used on; out of the input's range it answers 0.0
    let all: [&[u8]; 5] = [&t.expr, &t.prelude, &t.guard, &t.gpre, &t.atom_idx];
    if uses(&all, b"stz_rem(") {
        w.put(REM_WGSL.as_bytes());
    }
    if uses(&all, b"stz_div(") {
        w.put(DIV_WGSL.as_bytes());
    }
    for (s, nm) in d.ins.iter().enumerate() {
        if t.used_rd[s] {
            put_rd(w, nm, d.in_w[s]);
        }
    }
    w.put(b"@compute @workgroup_size(256)\n");
    w.put(b"fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n");
    w.put(b"  let i = gid.x + tile.xoff * 256u;\n");
    // KP1: a phony use keeps every declared input bound
    for (s, nm) in d.ins.iter().enumerate() {
        if t.used_in[s] {
            continue;
        }
        w.put(b"  _ = arrayLength(&v_");
        w.put(nm);
        w.put(b");\n");
    }
    if t.guard_kind == GuardKind::Default && t.prelude.is_empty() {
        // the form every kernel had before KP0, byte for byte
        w.put(b"  if (i < p.n) { ");
        put_store(w, d, &t.expr, &t.atom_idx);
        w.put(b" }\n}\n");
        return;
    }
    // a guard line is the learner's: the phony assignment keeps p bound whatever the guard says
    if t.guard_kind != GuardKind::Default {
        w.put(b"  _ = p.n;\n");
    }
    match t.guard_kind {
        GuardKind::Default => w.put(b"  if (i < p.n) {\n"),
        GuardKind::Custom => {
            w.put(&t.gpre);
            w.put(b"  if (");
            w.put(&t.guard);
            w.put(b") {\n");
        }
        GuardKind::None => {}
    }
    w.put(&t.prelude);
    w.put(b"    ");
    put_store(w, d, &t.expr, &t.atom_idx);
    w.put(b"\n");
    if t.guard_kind != GuardKind::None {
        w.put(b"  }\n");
    }
    w.put(b"}\n");
}

/// Transpile a spec into a complete WGSL kernel, or refuse with the reason in the error slot. Pure text work: needs
/// no device.
pub fn transpile(text: &[u8]) -> Res<Vec<u8>> {
    clear_error();
    let d = parse_decl(text)?;

    // ---- the rhs (and the guard) through the rewriter
    let mut rw = Rewriter::new(&d);
    let expr = rw.new_cursor(4096);
    let prelude = rw.new_cursor(4096);
    rw.prelude = prelude;
    let aidx = rw.new_cursor(1024);
    if d.out_atomic {
        // GL0 (atomics): the value an int, the index any number, both read in the body's place
        rw.top(&d.rhs, expr, Sink::AtomValue)?;
        rw.top(&d.atom_index, aidx, Sink::AtomIndex)?;
        if rw.cur[aidx].overflow {
            return fail(msg!("the index is too long"));
        }
    } else {
        if d.out_int {
            rw.cur[expr].put(b"f32(");
        }
        rw.top(&d.rhs, expr, Sink::Body)?;
        if d.out_int {
            rw.cur[expr].put(b")");
        }
    }
    if rw.cur[expr].overflow || rw.cur[prelude].overflow {
        return fail(msg!("expression too long"));
    }
    let guard = rw.new_cursor(1024);
    let gpre = rw.new_cursor(2048);
    let mut guard_kind = GuardKind::Default;
    if let Some(g) = &d.guard {
        if g.as_slice() == b"none" {
            guard_kind = GuardKind::None;
        } else {
            guard_kind = GuardKind::Custom;
            if !cond_shape(g) {
                return fail(msg!(MSG_COND));
            }
            // GL0: a sum in the guard writes its loop into a prelude of its own, placed BEFORE the guard's if
            rw.where_ = Where::Guard;
            rw.prelude = gpre;
            rw.top(g, guard, Sink::Guard)?;
            rw.prelude = prelude;
            rw.where_ = Where::Body;
            if rw.cur[gpre].overflow || rw.cur[guard].overflow {
                return fail(msg!("guard too long"));
            }
        }
    }
    // ---- KP3: the schedule, rewritten item by item into one block of text
    let count = rw.new_cursor(512);
    if !d.tiles.is_empty() {
        rw.where_ = Where::Count;
        rw.top(&d.tiles, count, Sink::Count)?;
        if rw.cur[count].overflow {
            return fail(msg!("tiles count too long"));
        }
    }
    let mut items = Cursor::new(12288);
    if !d.items.is_empty() {
        let body_prelude = rw.prelude;
        for (k, it) in d.items.iter().enumerate() {
            let inside = d.loop_from.is_some_and(|lf| k >= lf);
            let ind: &[u8] = if inside { b"    " } else { b"  " };
            if d.loop_from == Some(k) {
                let tv = d.tilevar.as_slice();
                items.put(b"  for (var t_");
                items.put(tv);
                items.put(b" : i32 = 0; t_");
                items.put(tv);
                items.put(b" < i32(");
                items.put(rw.cur[count].items());
                items.put(b"); t_");
                items.put(tv);
                items.put(b" = t_");
                items.put(tv);
                items.put(b" + 1) {\n");
            }
            let idx = rw.new_cursor(1024);
            let val = rw.new_cursor(2048);
            let pre = rw.new_cursor(2048);
            rw.prelude = pre;
            rw.in_loop = inside;
            match it.kind {
                ItemKind::Stage => {
                    rw.where_ = Where::Stage;
                    rw.stage_target = Some(it.shared);
                    rw.top(&it.index, idx, Sink::StageIndex)?;
                    rw.top(&it.value, val, Sink::StageValue)?;
                    rw.stage_target = None;
                    items.put(ind);
                    items.put(b"{\n");
                    items.put(rw.cur[pre].items());
                    items.put(ind);
                    items.put(b"  let ix = i32(");
                    items.put(rw.cur[idx].items());
                    items.put(b");\n");
                    items.put(ind);
                    items.put(b"  if (ix >= 0 && ix < ");
                    items.put(&dec(d.shared_size[it.shared]));
                    items.put(b") { w_");
                    items.put(&d.shared[it.shared]);
                    items.put(b"[ix] = ");
                    items.put(rw.cur[val].items());
                    items.put(b"; }\n");
                    items.put(ind);
                    items.put(b"}\n");
                    items.put(ind);
                    items.put(b"workgroupBarrier();\n");
                }
                ItemKind::Reduce => {
                    let nm = d.shared[it.shared].as_slice();
                    items.put(ind);
                    items.put(b"for (var s_ : u32 = ");
                    items.put(&msg!(d.shared_size[it.shared] / 2, "u"));
                    items.put(b"; s_ > 0u; s_ = s_ / 2u) {\n");
                    items.put(ind);
                    items.put(b"  if (l < s_) { w_");
                    items.put(nm);
                    items.put(b"[l] = ");
                    match it.op {
                        ReduceOp::Sum => {
                            items.put(b"w_");
                            items.put(nm);
                            items.put(b"[l] + w_");
                            items.put(nm);
                            items.put(b"[l + s_]");
                        }
                        ReduceOp::Max | ReduceOp::Min => {
                            items.put(if it.op == ReduceOp::Max { b"max(w_".as_slice() } else { b"min(w_" });
                            items.put(nm);
                            items.put(b"[l], w_");
                            items.put(nm);
                            items.put(b"[l + s_])");
                        }
                    }
                    items.put(b"; }\n");
                    items.put(ind);
                    items.put(b"  workgroupBarrier();\n");
                    items.put(ind);
                    items.put(b"}\n");
                }
                ItemKind::Accumulate => {
                    rw.where_ = Where::Accumulate;
                    rw.top(&it.value, val, Sink::AccValue)?;
                    items.put(ind);
                    items.put(b"{\n");
                    items.put(rw.cur[pre].items());
                    items.put(ind);
                    items.put(b"  acc = ");
                    items.put(rw.cur[val].items());
                    items.put(b";\n");
                    items.put(ind);
                    items.put(b"}\n");
                    items.put(ind);
                    items.put(b"workgroupBarrier();\n");
                }
            }
            if rw.cur[idx].overflow || rw.cur[val].overflow || rw.cur[pre].overflow {
                return fail(msg!("a stage is too long"));
            }
        }
        if d.loop_from.is_some() {
            items.put(b"  }\n");
        }
        rw.prelude = body_prelude;
        rw.in_loop = false;
        rw.where_ = Where::Body;
        if items.overflow {
            return fail(msg!("the schedule is too long"));
        }
    }
    let kp3 = !d.shared.is_empty() || !d.items.is_empty() || !d.width.is_empty() || rw.used_group;
    let t = Texts {
        expr: rw.cur[expr].buf.clone(),
        prelude: rw.cur[prelude].buf.clone(),
        guard: rw.cur[guard].buf.clone(),
        gpre: rw.cur[gpre].buf.clone(),
        items: items.buf,
        atom_idx: rw.cur[aidx].buf.clone(),
        guard_kind,
        used_rd: rw.used_rd,
        used_in: rw.used_in,
        used_sh: rw.used_sh,
    };

    // ---- the kernel, answered whole
    let mut w = Cursor::unbounded();
    if kp3 {
        emit_group_kernel(&mut w, &d, &t)?;
    } else {
        emit_flat_kernel(&mut w, &d, &t);
    }
    Ok(w.buf)
}

// ---- the rewriter (KP0, typed by GL0) ---------------------------------------------------------------------------------

/// KP3: where an expression stands decides what it may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Body,
    Guard,
    Stage,
    Accumulate,
    Count,
}

pub const MSG_COUNT: &str = "the tiles count must be the same for every thread: scalars, n and numbers only";
pub const MSG_SUMCOUNT: &str = "a sum is not admitted in the tiles count";
pub const MSG_SLICE: &str = "'@slice' needs a depth line (a 3-D output: depth slices, each a width grid)";
pub const MSG_DEPTHWIDTH: &str = "a depth line needs a width line: the slices are width grids";
pub const MSG_ACC: &str = "'@acc' is read in the accumulate line and the body, once an accumulate line exists";
pub const MSG_MIX: &str = "'and' and 'or' side by side need parentheses, as WGSL requires: write (A and B) or C";
pub const MSG_WHEN: &str = "when takes 3 arguments: when(condition, value if true, value if false)";
pub const MSG_COND: &str =
    "a condition compares values, as in '@a > 0': a bare value is not a condition, and a comparison is not a value";

pub(crate) fn msg_rowcol(s: &[u8]) -> Vec<u8> {
    msg!("'@", s, "' needs a width line (a 2-D output in 16 x 16 tiles)")
}
pub(crate) fn msg_shnoidx(s: &[u8]) -> Vec<u8> {
    msg!("'@", s, "' is a shared array: read one slot, as in '@", s, "[@l]'")
}
pub(crate) fn msg_race(s: &[u8]) -> Vec<u8> {
    msg!("a stage cannot read the array it writes ('@", s, "'): the threads would race; stage into a second array")
}
pub(crate) fn msg_cmp(c: u8) -> Vec<u8> {
    msg!("'", Ch(c), "' is a comparison; comparisons belong to a guard line or to the condition of a when")
}

/// GL0 (types): an f32, an i32, a truth value, an UNTYPED number (a whole literal, a counting name), or a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Ty {
    F = 0,
    I = 1,
    B = 2,
    U = 3,
    V2 = 4,
    V3 = 5,
    V4 = 6,
}

/// What a rewritten expression is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sink {
    Body,
    Guard,
    StageIndex,
    StageValue,
    AccValue,
    Count,
    AtomValue,
    AtomIndex,
}

pub(crate) fn msg_mixty(s: &[u8]) -> Vec<u8> {
    msg!("an int and a float meet at '", s, "': convert one, with float(...) or int(...)")
}
pub(crate) fn msg_floatfn(s: &[u8]) -> Vec<u8> {
    msg!("'", s, "' works on floats: write ", s, "(float(...))")
}
pub(crate) fn msg_bigint(s: &[u8]) -> Vec<u8> {
    msg!("'", s, "' is too large for an int (the largest is 2147483647)")
}
pub(crate) const MSG_SHI: &str = "a shared array holds floats; the value is an int: write float(...)";
pub(crate) const MSG_ACCI: &str = "'@acc' holds a float; the value is an int: write float(...)";

// The rewriter writes an untyped number with a placeholder where its type goes -- one byte after a literal's digits,
// three in front of a counting name's parenthesis -- and settles them when the type is known.
const PH_LIT: u8 = 1;
const PH_TY: u8 = 2;
const PH_TY3: &[u8] = b"\x02\x02\x02";
// An i32 remainder or division is written between markers and settled into stz_rem(a, b) / stz_div(a, b), a float
// one into WGSL's own '%' and '/'.
const PH_RA: u8 = 4; // where the left operand starts
const PH_RO: u8 = 3; // the remainder's operator
const PH_RZ: u8 = 5; // where the right operand ends
const PH_DA: u8 = 6; // where a division's left operand starts
const PH_DO: u8 = 7; // the division's operator
pub const DIV_WGSL: &str =
    "fn stz_div(a : i32, b : i32) -> i32 {\n  if (b == 0i || (a == -2147483647i - 1i && b == -1i)) { return a; }\n  return a / b;\n}\n";
pub const REM_WGSL: &str = "fn stz_rem(a : i32, b : i32) -> i32 {\n  if (b == 0) { return 0; }\n  return a - (a / b) * b;\n}\n";

/// Settle every placeholder written in `c` since `from` to `to` (F or I). A whole-number literal past i32 is
/// refused there, as the interpreter refuses it.
fn settle_text(c: &mut Cursor, from: usize, to: Ty) -> Res<()> {
    let int = to == Ty::I;
    if c.buf[from..].iter().any(|b| [PH_RA, PH_RO, PH_RZ, PH_DA, PH_DO].contains(b)) {
        // a remainder's markers change the length: rebuild the tail (through 16,384 bytes, as the Zig)
        let tail = c.buf.len() - from;
        if tail > 16384 {
            c.overflow = true;
            return Ok(());
        }
        let tmp = c.buf[from..].to_vec();
        c.buf.truncate(from);
        for ch in tmp {
            match ch {
                PH_RA => {
                    if int {
                        c.put(b"stz_rem(");
                    }
                }
                PH_DA => {
                    if int {
                        c.put(b"stz_div(");
                    }
                }
                PH_DO | PH_RO => {
                    if int {
                        while c.buf.len() > from && c.buf.last() == Some(&b' ') {
                            c.buf.pop();
                        }
                        c.putc(b',');
                    } else {
                        c.putc(if ch == PH_DO { b'/' } else { b'%' });
                    }
                }
                PH_RZ => {
                    if int {
                        c.putc(b')');
                    }
                }
                _ => c.putc(ch),
            }
        }
    }
    let mut k = from;
    while k < c.buf.len() {
        if c.buf[k] == PH_LIT {
            if int {
                let mut j = k;
                while j > 0 && c.buf[j - 1].is_ascii_digit() {
                    j -= 1;
                }
                let digits = &c.buf[j..k];
                let v = std::str::from_utf8(digits).ok().and_then(|s| s.parse::<i64>().ok()).unwrap_or(i64::MAX);
                if v > i64::from(i32::MAX) {
                    return fail(msg_bigint(digits));
                }
            }
            c.buf[k] = if int { b'i' } else { b'f' };
        } else if c.buf[k] == PH_TY && k + 3 <= c.buf.len() {
            c.buf[k..k + 3].copy_from_slice(if int { b"i32" } else { b"f32" });
            k += 2;
        }
        k += 1;
    }
    Ok(())
}

pub fn is_vec(t: Ty) -> bool {
    matches!(t, Ty::V2 | Ty::V3 | Ty::V4)
}

pub fn vec_width(t: Ty) -> u8 {
    match t {
        Ty::V2 => 2,
        Ty::V3 => 3,
        Ty::V4 => 4,
        _ => 1,
    }
}

pub fn vec_of(n: u8) -> Ty {
    match n {
        2 => Ty::V2,
        3 => Ty::V3,
        _ => Ty::V4,
    }
}

pub fn ctor_width(word: &[u8]) -> u8 {
    match word {
        b"vec2" => 2,
        b"vec3" => 3,
        b"vec4" => 4,
        _ => 0,
    }
}

pub const MSG_VECNUM: &str = "a vector stands where a number is needed: reduce it, with .x, dot(...) or length(...)";
pub const MSG_VECCMP: &str = "a vector is not compared whole: compare a component (.x) or a length";
pub const MSG_VECINT: &str = "a vector holds floats: write float(...)";
pub const MSG_CROSS: &str = "cross takes two vec3s";

pub(crate) fn msg_outv(o: &[u8], w: u8) -> Vec<u8> {
    msg!("the output '@", o, "' holds vec", w, "s: its value must be a vec", w)
}
fn msg_vecw(s: &[u8]) -> Vec<u8> {
    msg!("vectors of two widths meet at '", s, "'")
}
fn msg_vecone(s: &[u8], w: u8) -> Vec<u8> {
    msg!("'", s, "' takes values of one type: write vec", w, "(x) to spread a number across a vector")
}
fn msg_vecfn(s: &[u8]) -> Vec<u8> {
    msg!("'", s, "' works on vectors: build one, as in vec3(@x, @y, @z)")
}
fn msg_ctor(n: u8) -> Vec<u8> {
    msg!("vec", n, " takes ", n, " numbers, vectors whose widths add to ", n, ", or one number to spread")
}
fn msg_convvec(s: &[u8]) -> Vec<u8> {
    msg!("'", s, "' converts a number, not a vector")
}

/// A number and a vector, or two vectors, meeting in arithmetic.
pub fn vec_meet(a: Ty, b: Ty, at: &[u8]) -> Res<()> {
    if a == Ty::B || b == Ty::B {
        return fail(msg!(MSG_COND));
    }
    if is_vec(a) && is_vec(b) {
        return if a == b { Ok(()) } else { fail(msg_vecw(at)) };
    }
    let sc = if is_vec(a) { b } else { a };
    if sc == Ty::I {
        return fail(msg!(MSG_VECINT));
    }
    Ok(())
}

/// when's two values, a function's arguments: one type, no spreading.
pub fn vec_same(a: Ty, b: Ty, at: &[u8]) -> Res<()> {
    if a == b {
        return Ok(());
    }
    if is_vec(a) && is_vec(b) {
        return fail(msg_vecw(at));
    }
    fail(msg_vecone(at, if is_vec(a) { vec_width(a) } else { vec_width(b) }))
}

/// A swizzle: the value it gives, and the interpreter's encoding of it (the source width - 2, the count - 1, then
/// two bits per component).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swz {
    pub out: Ty,
    pub arg: u16,
}

pub fn swizzle_of(t: Ty, letters: &[u8]) -> Res<Swz> {
    if !is_vec(t) {
        return fail(msg!("'.", letters, "' reads a vector's components, and this value is a number"));
    }
    let n = vec_width(t);
    let names = &XYZW[..usize::from(n)];
    let bad = || msg!("'.", letters, "' is not a component of this vector: a vec", n, "'s letters are ", names);
    if letters.len() > 4 || letters.is_empty() {
        return fail(bad());
    }
    let count = u16::try_from(letters.len() - 1).unwrap_or(0);
    let mut arg: u16 = u16::from(n - 2) | (count << 2);
    for (k, ch) in letters.iter().enumerate() {
        let Some(ix) = index_of(names, ch.to_ascii_lowercase()) else {
            return fail(bad());
        };
        let ix = u16::try_from(ix).unwrap_or(0);
        arg |= ix << (4 + 2 * k);
    }
    let out = if letters.len() == 1 { Ty::F } else { vec_of(u8::try_from(letters.len()).unwrap_or(4)) };
    Ok(Swz { out, arg })
}

/// GL0 (vectors): what a call means once its arguments' types are known -- decided once, here, for both readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMode {
    Conv,
    Scalar,
    Vmap,
    Vdot,
    Vlen,
    Vdist,
    Vnorm,
    Vcross,
    Vrefl,
    Ctor,
    Splat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallPlan {
    pub mode: CallMode,
    pub result: Ty,
    pub settle: Option<Ty>,
    pub n: u8,
    pub mask: u8,
}

fn plan(mode: CallMode, result: Ty, settle: Option<Ty>, n: u8, mask: u8) -> CallPlan {
    CallPlan { mode, result, settle, n, mask }
}

/// The plan of a call, or a refusal. One refusal carries no sentence, as in Zig (the module's header says which).
pub fn plan_call(name: &[u8], fun: Option<&Func>, conv: Option<Ty>, ctor: u8, args: &[Ty]) -> Res<CallPlan> {
    if args.contains(&Ty::B) {
        return fail(msg!(MSG_COND));
    }
    if ctor != 0 {
        let mut total: usize = 0;
        for &a in args {
            if a == Ty::I {
                return fail(msg!(MSG_VECINT));
            }
            total += usize::from(vec_width(a));
        }
        if args.len() == 1 && !is_vec(args[0]) {
            return Ok(plan(CallMode::Splat, vec_of(ctor), Some(Ty::F), ctor, 0));
        }
        if total != usize::from(ctor) {
            return fail(msg_ctor(ctor));
        }
        return Ok(plan(CallMode::Ctor, vec_of(ctor), Some(Ty::F), ctor, 0));
    }
    if let Some(cv) = conv {
        let a0 = args.first().copied().unwrap_or(Ty::U);
        if is_vec(a0) {
            return fail(msg_convvec(name));
        }
        return Ok(plan(CallMode::Conv, cv, if a0 == Ty::U { Some(cv) } else { None }, 1, 0));
    }
    let Some(f) = fun else {
        return Err(Failed);
    };
    let any_vec = args.iter().any(|&a| is_vec(a));
    let vonly = matches!(f.op, Op::FDot | Op::FCross | Op::FNormalize | Op::FReflect);
    if vonly || (matches!(f.op, Op::FLength | Op::FDistance) && any_vec) {
        let a0 = args.first().copied().unwrap_or(Ty::U);
        for &a in args {
            if !is_vec(a) {
                if vonly {
                    return fail(msg_vecfn(name));
                }
                // as the Zig: vecSame(args[0], a) -- which sets no sentence when the two are the same
                vec_same(a0, a, name)?;
                return Err(Failed);
            }
            if a != a0 {
                return fail(msg_vecw(name));
            }
        }
        let n = vec_width(a0);
        if f.op == Op::FCross && n != 3 {
            return fail(msg!(MSG_CROSS));
        }
        return Ok(match f.op {
            Op::FDot => plan(CallMode::Vdot, Ty::F, None, n, 0),
            Op::FLength => plan(CallMode::Vlen, Ty::F, None, n, 0),
            Op::FDistance => plan(CallMode::Vdist, Ty::F, None, n, 0),
            Op::FNormalize => plan(CallMode::Vnorm, a0, None, n, 0),
            Op::FCross => plan(CallMode::Vcross, Ty::V3, None, 3, 0),
            _ => plan(CallMode::Vrefl, a0, None, n, 0),
        });
    }
    if !any_vec {
        if is_generic(f.op) {
            let mut t = Ty::U;
            for &a in args {
                if t == Ty::U {
                    t = a;
                } else if a != Ty::U && a != t {
                    return fail(msg_mixty(name));
                }
            }
            return Ok(plan(CallMode::Scalar, t, if t == Ty::U { None } else { Some(t) }, 1, 0));
        }
        if args.contains(&Ty::I) {
            return fail(msg_floatfn(name));
        }
        return Ok(plan(CallMode::Scalar, Ty::F, Some(Ty::F), 1, 0));
    }
    // a function applied component by component
    let v = args.iter().copied().find(|&a| is_vec(a)).unwrap_or(Ty::U);
    let mut mask: u8 = 0;
    for (k, &a) in args.iter().enumerate() {
        if is_vec(a) {
            if a != v {
                return fail(msg_vecw(name));
            }
        } else if f.op == Op::FMix && k == 2 && (a == Ty::F || a == Ty::U) {
            mask |= 4; // mix(v, w, t): one weight for every component, as WGSL allows
        } else if a == Ty::I {
            return fail(msg!(MSG_VECINT));
        } else {
            return fail(msg_vecone(name, vec_width(v)));
        }
    }
    Ok(plan(CallMode::Vmap, v, Some(Ty::F), vec_width(v), mask))
}

/// vmap's argument for the interpreter: the f32 op, the width - 1, the operand count - 1, and which operands are
/// numbers spread across the width.
pub fn vmap_arg(op: Op, n: u8, arity: u8, mask: u8) -> u16 {
    u16::from(op as u8) | (u16::from(n.saturating_sub(1)) << 7) | (u16::from(arity.saturating_sub(1)) << 9) | (u16::from(mask) << 11)
}

/// The functions WGSL gives both types; every other one takes floats.
pub fn is_generic(op: Op) -> bool {
    matches!(op, Op::FAbs | Op::FMin | Op::FMax | Op::FClamp | Op::FSign)
}

/// The i32 form of an f32 op (the op itself when it has none).
pub fn int_form(op: Op) -> Op {
    match op {
        Op::Add => Op::IAdd,
        Op::Sub => Op::ISub,
        Op::Mul => Op::IMul,
        Op::Div => Op::IDiv,
        Op::Mod => Op::IMod,
        Op::Neg => Op::INeg,
        Op::FMin => Op::IMin,
        Op::FMax => Op::IMax,
        Op::FAbs => Op::IAbs,
        Op::FClamp => Op::IClamp,
        Op::FSign => Op::ISign,
        Op::CLt => Op::IcLt,
        Op::CLe => Op::IcLe,
        Op::CGt => Op::IcGt,
        Op::CGe => Op::IcGe,
        Op::CEq => Op::IcEq,
        Op::CNe => Op::IcNe,
        other => other,
    }
}

// ---- the shape of a condition (GL0), read from its source by both readers --------------------------------------------

fn ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'@'
}

/// The length of a comparison operator at s[i], 0 if none; a lone '=' or '!' counts.
fn rel_at(s: &[u8], i: usize) -> usize {
    let c = s[i];
    let two = i + 1 < s.len() && s[i + 1] == b'=';
    if matches!(c, b'<' | b'>' | b'=' | b'!') {
        return if two { 2 } else { 1 };
    }
    0
}

fn word_end(s: &[u8], i: usize) -> usize {
    let mut j = i;
    while j < s.len() && ident_char(s[j]) {
        j += 1;
    }
    j
}

/// 'and' or 'or' at s[from] (after spacing), the word itself.
pub(crate) fn logic_word_at(s: &[u8], from: usize) -> Option<&[u8]> {
    let mut i = from;
    while i < s.len() && (s[i] == b' ' || s[i] == b'\t') {
        i += 1;
    }
    if i >= s.len() || !s[i].is_ascii_alphabetic() {
        return None;
    }
    let mut j = i;
    while j < s.len() && (s[j].is_ascii_alphanumeric() || s[j] == b'_') {
        j += 1;
    }
    if is_logic_word(&s[i..j]) { Some(&s[i..j]) } else { None }
}

pub(crate) fn msg_logic(w: &[u8]) -> Vec<u8> {
    msg!("'", w, "' belongs to the guard line, not to a body")
}

/// A character the language can write at all.
pub(crate) fn expr_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"@_.()[],+-*/%<>=! \t".contains(&c)
}

fn is_logic_word(w: &[u8]) -> bool {
    w.eq_ignore_ascii_case(b"and") || w.eq_ignore_ascii_case(b"or")
}

/// Split s[open+1 .. close] at the commas outside any bracket, keeping at most `max` parts; answers the number of
/// parts (more than `max` means too many).
pub fn split_top(s: &[u8], open: usize, close: usize, max: usize) -> (usize, Vec<&[u8]>) {
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut np: usize = 0;
    let mut start = open + 1;
    let mut depth: usize = 0;
    let mut q = open + 1;
    while q <= close {
        let c = s[q];
        if q < close && (c == b'(' || c == b'[') {
            depth += 1;
        }
        if q < close && (c == b')' || c == b']') && depth > 0 {
            depth -= 1;
        }
        if q == close || (c == b',' && depth == 0) {
            if np < max {
                parts.push(trim_st(&s[start..q]));
            }
            np += 1;
            start = q + 1;
        }
        q += 1;
    }
    (np, parts)
}

/// The closing bracket of the one at `open_at` ('(' and '[' alike).
pub fn matching(text: &[u8], open_at: usize) -> Option<usize> {
    let mut depth: usize = 0;
    for (j, &ch) in text.iter().enumerate().skip(open_at) {
        if ch == b'(' || ch == b'[' {
            depth += 1;
        }
        if ch == b')' || ch == b']' {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}

// ---- GL0 (loops) ----------------------------------------------------------------------------------------------------------

pub const LOOP_CAP: usize = 4096;
pub const MSG_ITER: &str =
    "iterate takes 6 or 7 arguments: iterate(k, from, to, s, init, step) and, to stop early, a condition";
pub const MSG_LOOPNEST: &str = "a loop inside a loop is not admitted: one level";
pub const MSG_LOOPCOUNT: &str = "a loop is not admitted in the tiles count";
pub const MAX_DEPTH: usize = 32;
pub const MAX_SUMS: usize = 4;

pub fn ty_name(t: Ty) -> &'static str {
    match t {
        Ty::F => "float",
        Ty::I => "int",
        Ty::B => "truth value",
        Ty::U => "number",
        Ty::V2 => "vec2",
        Ty::V3 => "vec3",
        Ty::V4 => "vec4",
    }
}

/// What both readers check on iterate's text before either reads it: the number of arguments, the two names, a
/// literal span past the cap, and the stop's shape.
pub fn iter_check(d: &Decl, parts: &[&[u8]], np: usize) -> Res<()> {
    if np != 6 && np != 7 {
        return fail(msg!(MSG_ITER));
    }
    let mut names: Vec<Vec<u8>> = Vec::new();
    for (ix, what) in [(0usize, "variable"), (3, "state")] {
        let t = parts[ix];
        let Some(nm) = lower_into(t).filter(|l| valid_ident(l)) else {
            return fail(msg!("iterate's ", what, " must be a name, got '", &t[..t.len().min(8)], "'"));
        };
        if reserved_name(&nm).is_some()
            || name_in(&d.ins, &nm).is_some()
            || name_in(&d.scalars, &nm).is_some()
            || d.shared_index(&nm).is_some()
            || nm == d.out_name
        {
            return fail(msg!("iterate's ", what, " '", nm, "' is already a name here"));
        }
        names.push(nm);
    }
    if names[0] == names[1] {
        return fail(msg!("iterate's variable and its state need two names, and '", names[0].clone(), "' is both"));
    }
    if let (Some(a), Some(b)) = (parse_size(parts[1]), parse_size(parts[2])) {
        if b > a && b - a > LOOP_CAP {
            return fail(msg!("a loop runs at most ", LOOP_CAP, " times; from ", a, " to ", b, " asks for ", b - a));
        }
    }
    if np == 7 && !cond_shape(parts[6]) {
        return fail(msg!(MSG_COND));
    }
    Ok(())
}

/// The step's value must be the state's type; an untyped number adopts it.
pub fn iter_step_check(state: Ty, step: Ty) -> Res<()> {
    if step == state || (step == Ty::U && (state == Ty::F || state == Ty::I)) {
        return Ok(());
    }
    fail(msg!("the loop's state is a ", ty_name(state), ", and its step gives a ", ty_name(step), ": convert one"))
}

/// A condition: comparisons joined by 'and' and 'or', grouped by parentheses.
pub fn cond_shape(src: &[u8]) -> bool {
    is_cond(trim_st(src), 0)
}

fn is_cond(s0: &[u8], level: usize) -> bool {
    let s = trim_st(s0);
    if s.is_empty() || level > MAX_DEPTH {
        return false;
    }
    // joined by 'and' / 'or' at the top: every part is a condition
    let mut depth: usize = 0;
    let mut start: usize = 0;
    let mut joined = false;
    let mut i: usize = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'(' || c == b'[' {
            depth += 1;
        } else if (c == b')' || c == b']') && depth > 0 {
            depth -= 1;
        } else if depth == 0 && (c.is_ascii_alphabetic() || c == b'_') && (i == 0 || !ident_char(s[i - 1])) {
            let j = word_end(s, i);
            if is_logic_word(&s[i..j]) {
                if !is_cond(&s[start..i], level + 1) {
                    return false;
                }
                start = j;
                joined = true;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    if joined {
        return is_cond(&s[start..], level + 1);
    }
    // a condition in parentheses
    if s[0] == b'(' && matching(s, 0) == Some(s.len() - 1) {
        return is_cond(&s[1..s.len() - 1], level + 1);
    }
    // one comparison between two values
    depth = 0;
    let mut at: Option<usize> = None;
    let mut width: usize = 0;
    i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'(' || c == b'[' {
            depth += 1;
        } else if (c == b')' || c == b']') && depth > 0 {
            depth -= 1;
        } else if depth == 0 {
            let r = rel_at(s, i);
            if r > 0 {
                if at.is_some() {
                    return false; // 'a < b < c'
                }
                at = Some(i);
                width = r;
                i += r - 1;
            }
        }
        i += 1;
    }
    let Some(k) = at else {
        return false;
    };
    is_value(&s[..k], level + 1) && is_value(&s[k + width..], level + 1)
}

fn is_value(s0: &[u8], level: usize) -> bool {
    let s = trim_st(s0);
    if s.is_empty() || level > MAX_DEPTH {
        return false;
    }
    let mut i: usize = 0;
    let mut last_word: &[u8] = b"";
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_alphabetic() || c == b'_' || c == b'@' {
            let j = word_end(s, i);
            last_word = &s[i..j];
            if is_logic_word(last_word) {
                return false;
            }
            i = j;
            continue;
        }
        if c == b'(' || c == b'[' {
            let Some(m) = matching(s, i) else {
                return true; // the reader names the missing bracket
            };
            let (np, parts) = split_top(s, i, m, 8);
            if c == b'(' && last_word.eq_ignore_ascii_case(b"when") {
                // a when's own condition; a wrong count is the reader's to name
                if np == 3 && (!is_cond(parts[0], level + 1) || !is_value(parts[1], level + 1) || !is_value(parts[2], level + 1)) {
                    return false;
                }
            } else {
                for part in &parts {
                    if !part.is_empty() && !is_value(part, level + 1) {
                        return false;
                    }
                }
            }
            last_word = b"";
            i = m + 1;
            continue;
        }
        if rel_at(s, i) > 0 {
            return false;
        }
        if c != b' ' && c != b'\t' {
            last_word = b"";
        }
        i += 1;
    }
    true
}

/// The WGSL each group name reads as, f32 like every value of the grammar.
pub(crate) fn group_name(s: &[u8]) -> Option<&'static [u8]> {
    match s {
        b"l" => Some(b"f32(l)"),
        b"g" => Some(b"f32(g)"),
        b"lx" => Some(b"f32(l % 16u)"),
        b"ly" => Some(b"f32(l / 16u)"),
        b"row" => Some(b"f32(row)"),
        b"col" => Some(b"f32(col)"),
        b"slice" => Some(b"f32(slc)"),
        _ => None,
    }
}

/// The typed recursive descent that writes WGSL as it reads, keeping the source's own spacing and parentheses.
/// It writes into cursors it holds (`cur`), chosen by index: the caller's, and the ones a `when`, a `sum` or an
/// `iterate` opens for its parts.
pub struct Rewriter<'d> {
    pub d: &'d Decl,
    pub cur: Vec<Cursor>,
    pub prelude: usize,
    pub nsum: usize,
    pub loopvar: Option<Vec<u8>>,
    pub itk: Option<Vec<u8>>,
    pub its: Option<Vec<u8>>,
    pub it_n: usize,
    pub its_ty: Ty,
    pub compare: bool,
    pub used_rd: [bool; MAX_VECS],
    /// KP1: an input the body never reads must still be BOUND
    pub used_in: [bool; MAX_VECS],
    pub where_: Where,
    pub in_loop: bool,
    pub stage_target: Option<usize>,
    pub used_group: bool,
    pub used_sh: [bool; MAX_SHARED],
    s: Vec<u8>,
    i: usize,
    out: usize,
    depth: usize,
    nands: i32,
    top_sums: usize,
}

impl<'d> Rewriter<'d> {
    pub fn new(d: &'d Decl) -> Rewriter<'d> {
        Rewriter {
            d,
            cur: Vec::new(),
            prelude: 0,
            nsum: 0,
            loopvar: None,
            itk: None,
            its: None,
            it_n: 0,
            its_ty: Ty::F,
            compare: false,
            used_rd: [false; MAX_VECS],
            used_in: [false; MAX_VECS],
            where_: Where::Body,
            in_loop: false,
            stage_target: None,
            used_group: false,
            used_sh: [false; MAX_SHARED],
            s: Vec::new(),
            i: 0,
            out: 0,
            depth: 0,
            nands: 0,
            top_sums: 0,
        }
    }

    /// A new cursor of `cap` bytes; its index.
    pub fn new_cursor(&mut self, cap: usize) -> usize {
        self.cur.push(Cursor::new(cap));
        self.cur.len() - 1
    }

    fn o(&mut self) -> &mut Cursor {
        &mut self.cur[self.out]
    }

    fn olen(&self) -> usize {
        self.cur[self.out].len()
    }

    fn at(&self, k: usize) -> u8 {
        self.s.get(k).copied().unwrap_or(0)
    }

    /// Rewrite one expression into cursor `cur`, read as `sink` asks: its type settled, its trailing text refused.
    pub fn top(&mut self, text: &[u8], cur: usize, sink: Sink) -> Res<()> {
        self.s = text.to_vec();
        self.i = 0;
        self.out = cur;
        self.depth = 0;
        self.top_sums = 0;
        let start = self.olen();
        if sink == Sink::Guard {
            self.compare = true;
            let r = self.or_w();
            self.compare = false;
            r?;
            let c = self.peek_w();
            if c != 0 {
                return fail(msg!("unexpected '", Ch(c), "' after the guard"));
            }
            return Ok(());
        }
        let t = self.expr_w()?;
        let c = self.peek_w();
        if c != 0 {
            if matches!(c, b'<' | b'>' | b'=' | b'!') {
                return fail(msg_cmp(c));
            }
            if let Some(w) = logic_word_at(&self.s, self.i) {
                return fail(msg_logic(w));
            }
            if !expr_char(c) {
                return fail(msg!("character '", Ch(c), "' is not part of the elementwise language"));
            }
            return fail(msg!("unexpected '", Ch(c), "' after the expression"));
        }
        self.sink_w(t, start, sink)
    }

    fn sink_w(&mut self, t: Ty, start: usize, sink: Sink) -> Res<()> {
        let d = self.d;
        if sink == Sink::Body && d.out_w() > 1 {
            if t != vec_of(d.out_w()) {
                return fail(msg_outv(&d.out_name, d.out_w()));
            }
            return Ok(());
        }
        if is_vec(t) {
            return fail(msg!(MSG_VECNUM));
        }
        let out = self.out;
        match sink {
            Sink::AtomValue => {
                if t == Ty::F {
                    return fail(msg!(MSG_ATOMF));
                }
                if t == Ty::U { settle_text(&mut self.cur[out], start, Ty::I) } else { Ok(()) }
            }
            Sink::Body => {
                let want = if d.out_int { Ty::I } else { Ty::F };
                if t == Ty::U {
                    return settle_text(&mut self.cur[out], start, want);
                }
                if t != want {
                    return if want == Ty::I {
                        fail(msg!("the output '@", d.out_name.clone(), "' holds ints; its value is a float: write int(...)"))
                    } else {
                        fail(msg!("the output '@", d.out_name.clone(), "' holds floats; its value is an int: write float(...)"))
                    };
                }
                Ok(())
            }
            Sink::StageValue => {
                if t == Ty::I {
                    return fail(msg!(MSG_SHI));
                }
                if t == Ty::U { settle_text(&mut self.cur[out], start, Ty::F) } else { Ok(()) }
            }
            Sink::AccValue => {
                if t == Ty::I {
                    return fail(msg!(MSG_ACCI));
                }
                if t == Ty::U { settle_text(&mut self.cur[out], start, Ty::F) } else { Ok(()) }
            }
            Sink::StageIndex | Sink::Count => {
                if t == Ty::U { settle_text(&mut self.cur[out], start, Ty::F) } else { Ok(()) }
            }
            // GL0 (atomics): counters are indexed by ints -- an untyped index is one
            Sink::AtomIndex => {
                if t == Ty::U { settle_text(&mut self.cur[out], start, Ty::I) } else { Ok(()) }
            }
            Sink::Guard => Ok(()),
        }
    }

    /// Arithmetic: numbers unify; a vector meets one of its width, or a number spread across it.
    fn arith_w(&mut self, a: Ty, b: Ty, from_a: usize, from_b: usize, at: &[u8]) -> Res<Ty> {
        if !is_vec(a) && !is_vec(b) {
            return self.unify_w(a, b, from_a, from_b, at);
        }
        vec_meet(a, b, at)?;
        let out = self.out;
        if a == Ty::U {
            settle_text(&mut self.cur[out], from_a, Ty::F)?;
        }
        if b == Ty::U {
            settle_text(&mut self.cur[out], from_b, Ty::F)?;
        }
        Ok(if is_vec(a) { a } else { b })
    }

    fn unify_w(&mut self, a: Ty, b: Ty, from_a: usize, from_b: usize, at: &[u8]) -> Res<Ty> {
        if a == b {
            return Ok(a);
        }
        if a == Ty::B || b == Ty::B {
            return fail(msg!(MSG_COND));
        }
        let out = self.out;
        if a == Ty::U {
            settle_text(&mut self.cur[out], from_a, b)?;
            return Ok(b);
        }
        if b == Ty::U {
            settle_text(&mut self.cur[out], from_b, a)?;
            return Ok(a);
        }
        fail(msg_mixty(at))
    }

    // ---- reading, copying the spacing as it goes
    fn skip_w(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b'\t') {
            let ch = self.s[self.i];
            self.o().putc(ch);
            self.i += 1;
        }
    }

    fn peek_w(&mut self) -> u8 {
        self.skip_w();
        self.at(self.i)
    }

    /// The next character after the spacing, the spacing dropped.
    fn peek_drop(&mut self) -> u8 {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b'\t') {
            self.i += 1;
        }
        self.at(self.i)
    }

    fn word_w(&mut self, w: &[u8]) -> bool {
        self.skip_w();
        if self.i + w.len() > self.s.len() {
            return false;
        }
        if !self.s[self.i..self.i + w.len()].eq_ignore_ascii_case(w) {
            return false;
        }
        let after = self.i + w.len();
        if after < self.s.len() && (self.s[after].is_ascii_alphanumeric() || self.s[after] == b'_') {
            return false;
        }
        self.i = after;
        true
    }

    fn no_cmp_w(&mut self) -> Res<()> {
        let c = self.peek_w();
        if !self.compare && matches!(c, b'<' | b'>' | b'=' | b'!') {
            return fail(msg_cmp(c));
        }
        if !self.compare {
            if let Some(w) = logic_word_at(&self.s, self.i) {
                return fail(msg_logic(w));
            }
        }
        Ok(())
    }

    // guard := andexpr ('or' andexpr)*
    fn or_w(&mut self) -> Res<Ty> {
        let first = self.and_w()?;
        let mut ands = self.nands > 0;
        let mut ors = false;
        while self.word_w(b"or") {
            ors = true;
            self.o().put(b" || ");
            self.and_w()?;
            if self.nands > 0 {
                ands = true;
            }
            if ands {
                return fail(msg!(MSG_MIX));
            }
        }
        if ors && ands {
            return fail(msg!(MSG_MIX));
        }
        Ok(if ors { Ty::B } else { first })
    }

    fn and_w(&mut self) -> Res<Ty> {
        let first = self.cmp_w()?;
        let mut n: i32 = 0;
        while self.word_w(b"and") {
            self.o().put(b" && ");
            self.cmp_w()?;
            n += 1;
        }
        self.nands = n;
        Ok(if n > 0 { Ty::B } else { first })
    }

    fn cmp_w(&mut self) -> Res<Ty> {
        let start = self.olen();
        let a = self.expr_w()?;
        let c = self.peek_w();
        if matches!(c, b'<' | b'>' | b'=' | b'!') {
            let two = self.i + 1 < self.s.len() && self.s[self.i + 1] == b'=';
            if c == b'=' && !two {
                return fail(msg!("use '==' to compare in a guard"));
            }
            if c == b'!' && !two {
                return fail(msg!("'!' alone is not admitted; use '!='"));
            }
            let op = self.s[self.i..self.i + if two { 2 } else { 1 }].to_vec();
            self.o().put(&op);
            self.i += op.len();
            let mid = self.olen();
            let b = self.expr_w()?;
            if is_vec(a) || is_vec(b) {
                return fail(msg!(MSG_VECCMP));
            }
            let t = self.unify_w(a, b, start, mid, &op)?;
            if t == Ty::U {
                let out = self.out;
                settle_text(&mut self.cur[out], start, Ty::F)?;
            }
            return Ok(Ty::B);
        }
        Ok(a)
    }

    // expr := term (('+' | '-') term)*
    fn expr_w(&mut self) -> Res<Ty> {
        if self.depth >= MAX_DEPTH {
            return fail(msg!("expression nested too deep"));
        }
        self.depth += 1;
        let r = self.expr_inner();
        self.depth -= 1;
        r
    }

    fn expr_inner(&mut self) -> Res<Ty> {
        let start = self.olen();
        let mut t = self.term_w()?;
        loop {
            let c = self.peek_w();
            if c != b'+' && c != b'-' {
                break;
            }
            self.o().putc(c);
            self.i += 1;
            let mid = self.olen();
            let r = self.term_w()?;
            t = self.arith_w(t, r, start, mid, if c == b'+' { b"+" } else { b"-" })?;
        }
        Ok(t)
    }

    // term := unary (('*' | '/' | '%') unary)*
    fn term_w(&mut self) -> Res<Ty> {
        let start = self.olen();
        let mut t = self.unary_w()?;
        loop {
            let c = self.peek_w();
            if c != b'*' && c != b'/' && c != b'%' {
                break;
            }
            let marked = c == b'%' || c == b'/';
            if marked {
                // the marker goes after the spacing the term began with
                let out = self.out;
                let mut at = start;
                while at < self.cur[out].len() && (self.cur[out].buf[at] == b' ' || self.cur[out].buf[at] == b'\t') {
                    at += 1;
                }
                insert_at(&mut self.cur[out], at, if c == b'%' { PH_RA } else { PH_DA });
            }
            let written = match c {
                b'%' => PH_RO,
                b'/' => PH_DO,
                other => other,
            };
            self.o().putc(written);
            self.i += 1;
            let mid = self.olen();
            let r = self.unary_w()?;
            if marked {
                self.o().putc(PH_RZ);
            }
            let at: &[u8] = match c {
                b'*' => b"*",
                b'/' => b"/",
                _ => b"%",
            };
            t = self.arith_w(t, r, start + usize::from(marked), mid, at)?;
            if marked && t != Ty::U {
                let out = self.out;
                settle_text(&mut self.cur[out], start, t)?;
            }
        }
        Ok(t)
    }

    /// Signs, then a primary: the Zig recursion, written as a loop (the same text, any number of signs).
    fn unary_w(&mut self) -> Res<Ty> {
        loop {
            let c = self.peek_w();
            if c == b'-' || c == b'+' {
                self.o().putc(c);
                self.i += 1;
                continue;
            }
            return self.primary_w();
        }
    }

    /// An index inside '[' ']': its own expression, settled to f32 when it is untyped.
    fn index_w(&mut self, nm: &[u8]) -> Res<()> {
        self.i += 1;
        let saved = self.compare;
        self.compare = false;
        let start = self.olen();
        let r = self.expr_w();
        let r2 = match r {
            Ok(_) => self.no_cmp_w(),
            Err(e) => Err(e),
        };
        self.compare = saved;
        r2?;
        let t = r?;
        if is_vec(t) {
            return fail(msg!(MSG_VECNUM));
        }
        if t == Ty::U {
            let out = self.out;
            settle_text(&mut self.cur[out], start, Ty::F)?;
        }
        if self.peek_w() != b']' {
            return fail(msg!("missing ']' after '@", nm, "['"));
        }
        self.i += 1;
        Ok(())
    }

    // primary := atom ('.' components)*  -- GL0: a swizzle, written as itself
    fn primary_w(&mut self) -> Res<Ty> {
        let mut t = self.atom_w()?;
        while self.i + 1 < self.s.len() && self.s[self.i] == b'.' && self.s[self.i + 1].is_ascii_alphabetic() {
            let mut j = self.i + 1;
            while j < self.s.len() && self.s[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let letters = self.s[self.i + 1..j].to_vec();
            let sw = swizzle_of(t, &letters)?;
            self.o().putc(b'.');
            for ch in &letters {
                self.o().putc(ch.to_ascii_lowercase());
            }
            self.i = j;
            t = sw.out;
        }
        Ok(t)
    }

    fn atom_w(&mut self) -> Res<Ty> {
        let c = self.peek_w();
        if c == 0 {
            return fail(msg!("expression ends where a value was expected"));
        }
        if c == b'(' {
            self.o().putc(b'(');
            self.i += 1;
            let r = if self.compare { self.or_w()? } else { self.expr_w()? };
            self.no_cmp_w()?;
            if self.peek_w() != b')' {
                return fail(msg!("missing ')'"));
            }
            self.o().putc(b')');
            self.i += 1;
            return Ok(r);
        }
        if c.is_ascii_digit() || c == b'.' {
            let mut j = self.i;
            while j < self.s.len() && (self.s[j].is_ascii_digit() || self.s[j] == b'.') {
                j += 1;
            }
            let lit = self.s[self.i..j].to_vec();
            if !float_literal_ok(&lit) {
                return fail(msg!("bad number '", lit, "'"));
            }
            self.o().put(&lit);
            self.i = j;
            // GT0: every literal is written typed; GL0: a whole number takes the type of the value it meets
            if lit.contains(&b'.') {
                self.o().putc(b'f');
                return Ok(Ty::F);
            }
            self.o().putc(PH_LIT);
            return Ok(Ty::U);
        }
        if c == b'@' {
            return self.at_name_w();
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            return self.word_atom_w();
        }
        fail(msg!("character '", Ch(c), "' is not part of the elementwise language"))
    }

    /// An @name: the index, a group name, the accumulator, a shared array or an input.
    fn at_name_w(&mut self) -> Res<Ty> {
        let d = self.d;
        let mut j = self.i + 1;
        while j < self.s.len() && (self.s[j].is_ascii_alphanumeric() || self.s[j] == b'_') {
            j += 1;
        }
        let nm = if j == self.i + 1 { None } else { lower_into(&self.s[self.i + 1..j]) };
        let Some(nm) = nm else {
            let end = (self.i + 8).min(self.s.len());
            return fail(msg!("bad @name at '", &self.s[self.i..end], "'"));
        };
        if self.where_ == Where::Count {
            return fail(msg!(MSG_COUNT));
        }
        if nm == b"i" {
            self.i = j;
            self.o().put(PH_TY3);
            self.o().put(b"(i)");
            return Ok(Ty::U);
        }
        if let Some(wg) = group_name(&nm) {
            if (nm == b"row" || nm == b"col") && d.width.is_empty() {
                return fail(msg_rowcol(&nm));
            }
            if nm == b"slice" && d.depth.is_empty() {
                return fail(msg!(MSG_SLICE));
            }
            self.used_group = true;
            self.i = j;
            self.o().put(PH_TY3);
            self.o().put(&wg[3..]);
            return Ok(Ty::U);
        }
        if nm == b"acc" {
            if !d.has_acc || !(self.where_ == Where::Accumulate || self.where_ == Where::Body) {
                return fail(msg!(MSG_ACC));
            }
            self.i = j;
            self.o().put(b"acc");
            return Ok(Ty::F);
        }
        if let Some(si) = d.shared_index(&nm) {
            self.i = j;
            if self.peek_drop() != b'[' {
                return fail(msg_shnoidx(&nm));
            }
            if self.stage_target == Some(si) {
                return fail(msg_race(&nm));
            }
            self.o().put(b"sh_");
            self.o().put(&nm);
            self.o().put(b"(i32(");
            self.index_w(&nm)?;
            self.o().put(b"))");
            self.used_sh[si] = true;
            self.used_group = true;
            return Ok(Ty::F);
        }
        let Some(idx) = name_in(&d.ins, &nm) else {
            if nm == d.out_name {
                return fail(msg!("the output '@", nm, "' cannot be read"));
            }
            return fail(msg!("undeclared vector '@", nm, "'"));
        };
        self.used_in[idx] = true;
        self.i = j;
        let int = d.in_int[idx];
        let wd = d.in_w[idx];
        if int {
            self.o().put(b"i32(");
        }
        let here = self.i;
        let next = self.peek_drop();
        if next != b'[' {
            self.i = here; // the spacing after a plain read is the source's
        }
        if next != b'[' && (self.where_ == Where::Stage || self.where_ == Where::Accumulate) {
            // KP3: a schedule item runs for EVERY thread of the group, so its own element is a bounded read
            self.used_rd[idx] = true;
            self.o().put(b"rd_");
            self.o().put(&nm);
            self.o().put(b"(i32(i))");
        } else if next == b'[' {
            self.used_rd[idx] = true;
            self.o().put(b"rd_");
            self.o().put(&nm);
            self.o().put(b"(i32(");
            self.index_w(&nm)?;
            self.o().put(b"))");
        } else if wd > 1 {
            // GL0 (typed buffers): element i of a vecN input, its N floats
            self.o().put(match wd {
                2 => b"vec2<f32>(".as_slice(),
                3 => b"vec3<f32>(",
                _ => b"vec4<f32>(",
            });
            for jj in 0..usize::from(wd) {
                if jj > 0 {
                    self.o().put(b", ");
                }
                self.o().put(b"v_");
                self.o().put(&nm);
                self.o().putc(b'[');
                self.o().putc(b'0' + wd);
                self.o().put(b"u * i");
                if jj > 0 {
                    self.o().put(b" + ");
                    self.o().putc(DIGITS[jj]);
                    self.o().putc(b'u');
                }
                self.o().putc(b']');
            }
            self.o().putc(b')');
        } else {
            self.o().put(b"v_");
            self.o().put(&nm);
            self.o().put(b"[i]");
        }
        if int {
            self.o().put(b")");
        }
        if wd > 1 {
            return Ok(vec_of(wd));
        }
        Ok(if int { Ty::I } else { Ty::F })
    }

    /// A bare word: n, a loop's variable, the tiles variable, a scalar, iterate's names, or a call.
    fn word_atom_w(&mut self) -> Res<Ty> {
        let d = self.d;
        let mut j = self.i;
        while j < self.s.len() && (self.s[j].is_ascii_alphanumeric() || self.s[j] == b'_') {
            j += 1;
        }
        let Some(word) = lower_into(&self.s[self.i..j]) else {
            let end = (self.i + 8).min(self.s.len());
            return fail(msg!("name too long at '", &self.s[self.i..end], "'"));
        };
        self.i = j;
        if word == b"n" {
            self.o().put(PH_TY3);
            self.o().put(b"(p.n)");
            return Ok(Ty::U);
        }
        if self.loopvar.as_deref() == Some(word.as_slice()) {
            self.o().put(PH_TY3);
            self.o().put(b"(k_");
            self.o().put(&word);
            self.o().put(b")");
            return Ok(Ty::U);
        }
        if self.in_loop && !d.tiles.is_empty() && word == d.tilevar {
            self.o().put(PH_TY3);
            self.o().put(b"(t_");
            self.o().put(&word);
            self.o().put(b")");
            return Ok(Ty::U);
        }
        if word == b"and" || word == b"or" {
            return fail(msg_logic(&word));
        }
        if let Some(si) = name_in(&d.scalars, &word) {
            let int = d.sc_int[si];
            if int {
                self.o().put(b"i32(");
            }
            self.o().put(b"p.s_");
            self.o().put(&word);
            if int {
                self.o().put(b")");
            }
            return Ok(if int { Ty::I } else { Ty::F });
        }
        if self.itk.as_deref() == Some(word.as_slice()) {
            self.o().put(PH_TY3);
            self.o().put(b"(k_");
            self.o().put(&word);
            self.o().put(b")");
            return Ok(Ty::U);
        }
        if self.its.as_deref() == Some(word.as_slice()) {
            let name = msg!("it", self.it_n);
            self.o().put(&name);
            return Ok(self.its_ty);
        }
        match word.as_slice() {
            b"iterate" => self.iter_w(),
            b"when" => self.when_w(),
            b"sum" => self.sum_w(),
            _ => self.call_w(&word),
        }
    }

    // GL0: a conditional value. WGSL's select takes the value if FALSE first -- select(f, t, c).
    fn when_w(&mut self) -> Res<Ty> {
        if self.peek_drop() != b'(' {
            return fail(msg!(MSG_WHEN));
        }
        let Some(close) = matching(&self.s, self.i) else {
            return fail(msg!("when is missing ')'"));
        };
        let (np, parts) = split_top(&self.s, self.i, close, 3);
        if np != 3 {
            return fail(msg!(MSG_WHEN));
        }
        if !cond_shape(parts[0]) {
            return fail(msg!(MSG_COND));
        }
        self.i += 1;
        let outer = self.out;
        let saved = self.compare;
        let r = self.when_parts(outer);
        self.out = outer;
        self.compare = saved;
        r
    }

    fn when_parts(&mut self, outer: usize) -> Res<Ty> {
        let cnd = self.new_cursor(4096);
        let tv = self.new_cursor(4096);
        let fvc = self.new_cursor(4096);
        self.out = cnd;
        self.compare = true;
        self.or_w()?;
        self.compare = false;
        if self.peek_w() != b',' {
            return fail(msg!(MSG_WHEN));
        }
        self.i += 1;
        self.out = tv;
        let tt = self.expr_w()?;
        self.no_cmp_w()?;
        if self.peek_w() != b',' {
            return fail(msg!(MSG_WHEN));
        }
        self.i += 1;
        self.out = fvc;
        let tf = self.expr_w()?;
        self.no_cmp_w()?;
        if self.peek_w() != b')' {
            return fail(msg!("when is missing ')'"));
        }
        self.i += 1;
        self.out = outer;
        if is_vec(tt) || is_vec(tf) {
            vec_same(tt, tf, b"when")?;
        }
        if self.cur[cnd].overflow || self.cur[tv].overflow || self.cur[fvc].overflow {
            return fail(msg!("when is too long"));
        }
        let start = self.olen();
        let text = msg!(
            "select((",
            trim_st(self.cur[fvc].items()),
            "), (",
            trim_st(self.cur[tv].items()),
            "), (",
            trim_st(self.cur[cnd].items()),
            "))"
        );
        self.cur[outer].put(&text);
        self.unify_w(tt, tf, start, start, b"when")
    }

    // KP0: a bounded loop. A prelude accumulates the body over k in [from, to) and the expression reads the
    // accumulator; GL0: the accumulator has the body's type, an untyped body counting as f32.
    fn sum_w(&mut self) -> Res<Ty> {
        if self.where_ == Where::Count {
            return fail(msg!(MSG_SUMCOUNT));
        }
        if self.loopvar.is_some() {
            return fail(msg!("a sum inside a sum is not admitted (one level; shared memory is KP3's)"));
        }
        if self.itk.is_some() {
            return fail(msg!(MSG_LOOPNEST));
        }
        if self.top_sums >= MAX_SUMS {
            return fail(msg!("too many sums (max ", MAX_SUMS, ")"));
        }
        if self.peek_drop() != b'(' {
            return fail(msg!("sum needs '(var, from, to, expression)'"));
        }
        let Some(close) = matching(&self.s, self.i) else {
            return fail(msg!("sum is missing ')'"));
        };
        let (np, _) = split_top(&self.s, self.i, close, 4);
        if np != 4 {
            return fail(msg!("sum takes 4 arguments (var, from, to, expression), got ", np));
        }
        self.i += 1;
        self.peek_drop();
        let mut k = self.i;
        while k < self.s.len() && (self.s[k].is_ascii_alphanumeric() || self.s[k] == b'_') {
            k += 1;
        }
        let lv = if k == self.i { None } else { lower_into(&self.s[self.i..k]).filter(|l| valid_ident(l)) };
        let Some(lv) = lv else {
            let end = k.min(self.i + 8);
            return fail(msg!("sum's variable must be a name, got '", &self.s[self.i..end], "'"));
        };
        let d = self.d;
        if reserved_name(&lv).is_some() || name_in(&d.ins, &lv).is_some() || name_in(&d.scalars, &lv).is_some() {
            return fail(msg!("sum's variable '", lv, "' is already a name here"));
        }
        self.i = k;
        if self.peek_drop() != b',' {
            return fail(msg!("sum takes 4 arguments (var, from, to, expression)"));
        }
        self.i += 1;
        let outer = self.out;
        let saved = self.compare;
        let r = self.sum_parts(outer, lv);
        self.out = outer;
        self.compare = saved;
        self.loopvar = None;
        r
    }

    fn sum_parts(&mut self, outer: usize, lv: Vec<u8>) -> Res<Ty> {
        let from = self.new_cursor(512);
        let to = self.new_cursor(512);
        let body = self.new_cursor(2048);
        self.compare = false;
        for (cursor, last) in [(from, false), (to, false)] {
            self.out = cursor;
            let t = self.expr_w()?;
            self.no_cmp_w()?;
            if is_vec(t) {
                return fail(msg!(MSG_VECNUM));
            }
            if t == Ty::U {
                settle_text(&mut self.cur[cursor], 0, Ty::F)?;
            }
            let _ = last;
            if self.peek_drop() != b',' {
                return fail(msg!("sum takes 4 arguments (var, from, to, expression)"));
            }
            self.i += 1;
        }
        self.top_sums += 1;
        self.loopvar = Some(lv.clone());
        self.out = body;
        let tb = self.expr_w()?;
        self.no_cmp_w()?;
        if is_vec(tb) {
            return fail(msg!(MSG_VECNUM));
        }
        self.loopvar = None;
        if self.peek_drop() != b')' {
            return fail(msg!("sum is missing ')'"));
        }
        self.i += 1;
        let bt = if tb == Ty::U { Ty::F } else { tb };
        if tb == Ty::U {
            settle_text(&mut self.cur[body], 0, Ty::F)?;
        }
        if self.cur[from].overflow || self.cur[to].overflow || self.cur[body].overflow {
            return fail(msg!("sum is too long"));
        }
        let acc = msg!("acc", self.nsum);
        self.nsum += 1;
        let text = msg!(
            "    var ",
            acc.clone(),
            if bt == Ty::I { " : i32 = 0i;\n    for (var k_" } else { " : f32 = 0.0;\n    for (var k_" },
            lv.clone(),
            " : i32 = i32(",
            trim_st(self.cur[from].items()),
            "); k_",
            lv.clone(),
            " < i32(",
            trim_st(self.cur[to].items()),
            "); k_",
            lv.clone(),
            " = k_",
            lv,
            " + 1) { ",
            acc.clone(),
            " = ",
            acc.clone(),
            " + (",
            trim_st(self.cur[body].items()),
            "); }\n"
        );
        let p = self.prelude;
        self.cur[p].put(&text);
        self.cur[outer].put(&acc);
        Ok(bt)
    }

    fn skip_name_w(&mut self) -> bool {
        self.peek_drop();
        let mut k = self.i;
        while k < self.s.len() && (self.s[k].is_ascii_alphanumeric() || self.s[k] == b'_') {
            k += 1;
        }
        self.i = k;
        self.peek_drop() == b','
    }

    // GL0 (loops): iterate(k, from, to, s, init, step[, stop]) -- a prelude declares the state, then runs the pass at
    // most LOOP_CAP times.
    fn iter_w(&mut self) -> Res<Ty> {
        if self.where_ == Where::Count {
            return fail(msg!(MSG_LOOPCOUNT));
        }
        if self.loopvar.is_some() || self.itk.is_some() {
            return fail(msg!(MSG_LOOPNEST));
        }
        if self.top_sums >= MAX_SUMS {
            return fail(msg!("too many loops (max ", MAX_SUMS, ")"));
        }
        if self.peek_drop() != b'(' {
            return fail(msg!(MSG_ITER));
        }
        let Some(close) = matching(&self.s, self.i) else {
            return fail(msg!("iterate is missing ')'"));
        };
        let (kn, sn) = {
            let (np, parts) = split_top(&self.s, self.i, close, 8);
            iter_check(self.d, &parts, np)?;
            (parts[0].to_ascii_lowercase(), parts[3].to_ascii_lowercase())
        };
        self.i += 1;
        if !self.skip_name_w() {
            return fail(msg!(MSG_ITER));
        }
        self.i += 1;
        let outer = self.out;
        let saved = self.compare;
        let r = self.iter_parts(outer, kn, sn);
        self.out = outer;
        self.compare = saved;
        self.itk = None;
        self.its = None;
        r
    }

    fn iter_parts(&mut self, outer: usize, kn: Vec<u8>, sn: Vec<u8>) -> Res<Ty> {
        let from = self.new_cursor(512);
        let to = self.new_cursor(512);
        let initc = self.new_cursor(1024);
        let stepc = self.new_cursor(2048);
        let stopc = self.new_cursor(1024);
        self.compare = false;
        // the bounds: an untyped one is an int, as WGSL's own loop counts
        for cursor in [from, to] {
            self.out = cursor;
            let t = self.expr_w()?;
            self.no_cmp_w()?;
            if is_vec(t) {
                return fail(msg!(MSG_VECNUM));
            }
            if t == Ty::U {
                settle_text(&mut self.cur[cursor], 0, Ty::I)?;
            }
            if self.peek_drop() != b',' {
                return fail(msg!(MSG_ITER));
            }
            self.i += 1;
        }
        if !self.skip_name_w() {
            return fail(msg!(MSG_ITER));
        }
        self.i += 1;
        self.out = initc;
        let tinit = self.expr_w()?;
        self.no_cmp_w()?;
        let mut sty = tinit;
        if sty == Ty::U {
            sty = Ty::F; // an init that meets no type is a float
            settle_text(&mut self.cur[initc], 0, Ty::F)?;
        }
        if self.peek_drop() != b',' {
            return fail(msg!(MSG_ITER));
        }
        self.i += 1;
        self.top_sums += 1;
        let n_id = self.nsum;
        self.nsum += 1;
        self.itk = Some(kn.clone());
        self.its = Some(sn);
        self.it_n = n_id;
        self.its_ty = sty;
        self.out = stepc;
        let tstep = self.expr_w()?;
        self.no_cmp_w()?;
        iter_step_check(sty, tstep)?;
        if tstep == Ty::U {
            settle_text(&mut self.cur[stepc], 0, if sty == Ty::I { Ty::I } else { Ty::F })?;
        }
        let mut has_stop = false;
        if self.peek_drop() == b',' {
            self.i += 1;
            has_stop = true;
            self.out = stopc;
            self.compare = true;
            let r = self.or_w();
            self.compare = false;
            r?;
        }
        self.itk = None;
        self.its = None;
        if self.peek_drop() != b')' {
            return fail(msg!("iterate is missing ')'"));
        }
        self.i += 1;
        if [from, to, initc, stepc, stopc].iter().any(|&c| self.cur[c].overflow) {
            return fail(msg!("iterate is too long"));
        }
        let st = msg!("it", n_id);
        let ty_txt: &str = match sty {
            Ty::I => "i32",
            Ty::V2 => "vec2<f32>",
            Ty::V3 => "vec3<f32>",
            Ty::V4 => "vec4<f32>",
            _ => "f32",
        };
        let mut text = msg!(
            "    var ",
            st.clone(),
            " : ",
            ty_txt,
            " = ",
            trim_st(self.cur[initc].items()),
            ";\n    {\n      let f_ = i32(",
            trim_st(self.cur[from].items()),
            ");\n      let c_ = clamp(i32(",
            trim_st(self.cur[to].items()),
            ") - f_, 0i, ",
            LOOP_CAP,
            "i);\n      for (var j_ : i32 = 0i; j_ < c_; j_ = j_ + 1i) {\n        let k_",
            kn,
            " = f_ + j_;\n        ",
            st.clone(),
            " = ",
            trim_st(self.cur[stepc].items()),
            ";\n"
        );
        if has_stop {
            text.extend_from_slice(&msg!("        if (", trim_st(self.cur[stopc].items()), ") { break; }\n"));
        }
        text.extend_from_slice(b"      }\n    }\n");
        let p = self.prelude;
        self.cur[p].put(&text);
        self.cur[outer].put(&st);
        Ok(sty)
    }

    /// A function, or GL0's two conversions. abs min max clamp sign take either type and keep it; every other function
    /// takes floats.
    fn call_w(&mut self, word: &[u8]) -> Res<Ty> {
        let conv = match word {
            b"int" => Some(Ty::I),
            b"float" => Some(Ty::F),
            _ => None,
        };
        let ctor = ctor_width(word);
        let mut fun: Option<&Func> = None;
        if conv.is_none() && ctor == 0 {
            fun = FUNCS.iter().rfind(|f| f.name.as_bytes() == word);
            if fun.is_none() {
                return fail(msg!("unknown name '", word, "' (not a declared scalar, not a whitelisted function)"));
            }
        }
        let name: &[u8] = fun.map_or(word, |f| f.name.as_bytes());
        if self.peek_drop() != b'(' {
            return fail(msg!("function '", name, "' needs '('"));
        }
        // the WGSL spelling: the whitelist's (inverseSqrt), a conversion's, a constructor's
        let spelled: &[u8] = if ctor != 0 {
            match ctor {
                2 => b"vec2<f32>",
                3 => b"vec3<f32>",
                _ => b"vec4<f32>",
            }
        } else if let Some(cv) = conv {
            if cv == Ty::I { b"i32" } else { b"f32" }
        } else {
            FUNC_WHITELIST.iter().rev().find(|f| f.as_bytes().eq_ignore_ascii_case(name)).map_or(name, |f| f.as_bytes())
        };
        let start = self.olen();
        self.o().put(spelled);
        self.o().putc(b'(');
        self.i += 1;
        let mut args: Vec<Ty> = Vec::new();
        if self.peek_w() != b')' {
            loop {
                let r = self.expr_w()?;
                self.no_cmp_w()?;
                if args.len() == 4 {
                    return fail(msg!("function '", name, "' takes at most 4 arguments"));
                }
                args.push(r);
                if self.peek_w() == b',' {
                    self.o().putc(b',');
                    self.i += 1;
                    continue;
                }
                break;
            }
        }
        if self.peek_w() != b')' {
            return fail(msg!("function '", name, "' is missing ')'"));
        }
        self.o().putc(b')');
        self.i += 1;
        if ctor == 0 {
            let arity = fun.map_or(1, |f| f.arity);
            if args.len() != usize::from(arity) {
                return fail(msg!("function '", name, "' takes ", arity, " argument(s), got ", args.len()));
            }
        }
        let p = plan_call(name, fun, conv, ctor, &args)?;
        if let Some(st) = p.settle {
            let out = self.out;
            settle_text(&mut self.cur[out], start, st)?;
        }
        Ok(p.result)
    }
}

/// Zig's parseFloat on a run of digits and points: at least one digit, at most one point.
pub(crate) fn float_literal_ok(lit: &[u8]) -> bool {
    let points = lit.iter().filter(|&&c| c == b'.').count();
    points <= 1 && lit.len() > points
}

// ---- the interpreter's function table, which the rewriter reads (the interpreter itself is part D2's) -------------------

/// The interpreter's operations, in the Zig enum's order (part D2 encodes them in its programs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    KConst,
    KIn,
    KScalar,
    Neg,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    KIndex,
    KN,
    KVar,
    Rd,
    SumBegin,
    SumEnd,
    CLt,
    CLe,
    CGt,
    CGe,
    CEq,
    CNe,
    LAnd,
    LOr,
    KLocal,
    KGroup,
    KLx,
    KLy,
    KRow,
    KCol,
    KSlice,
    KAcc,
    KTile,
    ShRd,
    FAbs,
    FMin,
    FMax,
    FSqrt,
    FExp,
    FLog,
    FSin,
    FCos,
    FTan,
    FFloor,
    FCeil,
    FPow,
    FClamp,
    FSign,
    FFract,
    FRound,
    FMix,
    FSmoothstep,
    FStep,
    FAtan2,
    FAsin,
    FAcos,
    FInversesqrt,
    FLength,
    FDistance,
    FTanh,
    WIf,
    WElse,
    IAdd,
    ISub,
    IMul,
    IDiv,
    IMod,
    INeg,
    IMin,
    IMax,
    IAbs,
    IClamp,
    ISign,
    IcLt,
    IcLe,
    IcGt,
    IcGe,
    IcEq,
    IcNe,
    CvFi,
    CvIf,
    FDot,
    FCross,
    FNormalize,
    FReflect,
    Splat,
    Swz,
    Vmap,
    VDot,
    VLen,
    VDist,
    VNorm,
    VCross,
    VRefl,
    KInv,
    Rdv,
    ItBegin,
    ItUpd,
    ItEnd,
    ItK,
    ItS,
}

/// One whitelisted function: its name in the language, its operation, its arity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Func {
    pub name: &'static str,
    pub op: Op,
    pub arity: u8,
}

const fn func(name: &'static str, op: Op, arity: u8) -> Func {
    Func { name, op, arity }
}

pub const FUNCS: [Func; 30] = [
    func("abs", Op::FAbs, 1),
    func("min", Op::FMin, 2),
    func("max", Op::FMax, 2),
    func("sqrt", Op::FSqrt, 1),
    func("exp", Op::FExp, 1),
    func("log", Op::FLog, 1),
    func("sin", Op::FSin, 1),
    func("cos", Op::FCos, 1),
    func("tan", Op::FTan, 1),
    func("floor", Op::FFloor, 1),
    func("ceil", Op::FCeil, 1),
    func("pow", Op::FPow, 2),
    func("clamp", Op::FClamp, 3),
    func("sign", Op::FSign, 1),
    func("fract", Op::FFract, 1),
    func("round", Op::FRound, 1),
    func("mix", Op::FMix, 3),
    func("smoothstep", Op::FSmoothstep, 3),
    func("step", Op::FStep, 2),
    func("atan2", Op::FAtan2, 2),
    func("asin", Op::FAsin, 1),
    func("acos", Op::FAcos, 1),
    func("inversesqrt", Op::FInversesqrt, 1),
    func("length", Op::FLength, 1),
    func("distance", Op::FDistance, 2),
    func("tanh", Op::FTanh, 1),
    func("dot", Op::FDot, 2),
    func("cross", Op::FCross, 2),
    func("normalize", Op::FNormalize, 1),
    func("reflect", Op::FReflect, 2),
];

// ---- the roofs (GK3's numbers): the copy kernel whose time is the bandwidth floor, the fma kernel whose time is the
// compute peak -- one text for the native checker and for a browser measuring its own adapter ------------------------

pub const COPY_N: usize = 4 * 1024 * 1024; // 16 MB in + 16 MB out per copy

pub const COPY_WGSL: &str = "struct StzTile { xoff: u32, p0: u32, p1: u32, p2: u32 };\n\
@group(0) @binding(0) var<uniform> tile : StzTile;\n\
@group(0) @binding(1) var<storage, read> a : array<f32>;\n\
@group(0) @binding(2) var<storage, read_write> o : array<f32>;\n\
@compute @workgroup_size(256)\n\
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n\
\x20 let i = gid.x + tile.xoff * 256u;\n\
\x20 if (i < 4194304u) { o[i] = a[i]; }\n\
}";

/// A register-only fma kernel: `chains` independent accumulators per thread through p.iters rounds of fma(x, m, b),
/// the body unrolled `unroll` times.
pub fn fma_source(chains: usize, unroll: usize) -> String {
    let mut s = String::from(
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n\
@group(0) @binding(0) var<uniform> tile : StzTile;\n\
struct P { iters : u32, n : u32, m : f32, b : f32 }\n\
@group(0) @binding(1) var<uniform> p : P;\n\
@group(0) @binding(2) var<storage, read> a : array<f32>;\n\
@group(0) @binding(3) var<storage, read_write> o : array<f32>;\n\
@compute @workgroup_size(256)\n\
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n\
\x20 let i = gid.x + tile.xoff * 256u;\n\
\x20 if (i >= p.n) { return; }\n\
\x20 let s = a[i];\n",
    );
    for k in 0..chains {
        s.push_str(&format!("  var x{k} = s + {k}.0 * 0.125;\n"));
    }
    s.push_str("  for (var k = 0u; k < p.iters; k = k + 1u) {\n");
    for _ in 0..unroll {
        for k in 0..chains {
            s.push_str(&format!("    x{k} = fma(x{k}, p.m, p.b);\n"));
        }
    }
    s.push_str("  }\n  o[i] = x0");
    for k in 1..chains {
        s.push_str(&format!(" + x{k}"));
    }
    s.push_str(";\n}\n");
    s
}

/// The densest variant the probe measured (16 chains, body x16: 256 fma per round).
pub const PEAK_CHAINS: usize = 16;
pub const PEAK_UNROLL: usize = 16;
pub const PEAK_THREADS: usize = 4096 * 256; // 1,048,576
pub const PEAK_ROUNDS: u32 = 1024;

/// PEAK_THREADS x PEAK_CHAINS x 2 x PEAK_ROUNDS, exactly (2^35, which an f64 holds).
pub fn peak_flops() -> f64 {
    let v: u64 = 4096 * 256 * 16 * 2 * 1024;
    let hi = u32::try_from(v >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(v & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// The roof kernels' texts: 0 the copy kernel, 1 the peak kernel; None for any other.
pub fn roof_wgsl(which: i32) -> Option<String> {
    match which {
        0 => Some(String::from(COPY_WGSL)),
        1 => Some(fma_source(PEAK_CHAINS, PEAK_UNROLL)),
        _ => None,
    }
}

/// The roof kernels' numbers: 0 the copy's element count, 1 the peak's thread count, 2 its loop iterations (rounds /
/// unroll), 3 its FLOPs per dispatch; 0 for any other.
pub fn roof_number(which: i32) -> f64 {
    match which {
        0 => f64::from(u32::try_from(COPY_N).unwrap_or(0)),
        1 => f64::from(u32::try_from(PEAK_THREADS).unwrap_or(0)),
        2 => f64::from(PEAK_ROUNDS / 16),
        3 => peak_flops(),
        _ => 0.0,
    }
}

// ---- the registered names (ring_bridge_gpu.zig: ring_WgslElementwise, ring_WgslError) ---------------------------------

/// stzenginegpuwgslelementwise(cSpec) -> the generated WGSL, or "" with the reason in stzenginegpuwgslerror().
pub fn wgsl_elementwise(spec: &[u8]) -> Vec<u8> {
    transpile(spec).unwrap_or_default()
}

/// stzenginegpuwgslerror() -> the sentence of the last refusal, whole; "" after an admitted transpile.
pub fn wgsl_error() -> Vec<u8> {
    last_error()
}

// The Zig test blocks of gpu_wgsl.zig at 9f08c4dec that read the transpiler, each expectation as the Zig writes it.
// The error slot is the process's: the tests that read it take turns.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    static TURN: Mutex<()> = Mutex::new(());

    pub(crate) fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn text(spec: &str) -> String {
        match transpile(spec.as_bytes()) {
            Ok(w) => String::from_utf8(w).expect("WGSL is ASCII"),
            Err(_) => panic!("refused: {spec}\n  -> {}", String::from_utf8_lossy(&last_error())),
        }
    }

    fn has(spec: &str, needle: &str) {
        let w = text(spec);
        assert!(w.contains(needle), "{spec}\n  wanted: {needle}\n  got: {w}");
    }

    fn refused(spec: &str, words: &str) {
        assert!(transpile(spec.as_bytes()).is_err(), "admitted: {spec}");
        let e = String::from_utf8_lossy(&last_error()).into_owned();
        assert!(e.contains(words), "{spec}\n  wanted words: {words}\n  got: {e}");
    }

    #[test]
    fn gk6_the_edge_proofs_text_byte_for_byte() {
        let _t = turn();
        let spec = "in x\nscalar k\nscalar b\nout y\nbody { @y = clamp(sqrt(abs(@x)) * k - b, 0.0, 10.5) % 3 + round(@x / 2) }";
        let expected = "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n\
@group(0) @binding(0) var<uniform> tile : StzTile;\n\
struct P { n : u32, pad : u32, s_k : f32, s_b : f32 }\n\
@group(0) @binding(1) var<uniform> p : P;\n\
@group(0) @binding(2) var<storage, read> v_x : array<f32>;\n\
@group(0) @binding(3) var<storage, read_write> v_y : array<f32>;\n\
@compute @workgroup_size(256)\n\
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n\
\x20 let i = gid.x + tile.xoff * 256u;\n\
\x20 if (i < p.n) { v_y[i] = clamp(sqrt(abs(v_x[i])) * p.s_k - p.s_b, 0.0f, 10.5f) % 3f + round(v_x[i] / 2f); }\n\
}\n";
        assert_eq!(text(spec), expected);
        assert!(last_error().is_empty());
    }

    #[test]
    fn kp0_kp1_the_admissions() {
        let _t = turn();
        has("in a\nout c\nbody { @c = @a + @i }", "v_a[i] + f32(i)");
        has("in a\nout c\nguard { @i < n - 2 }\nbody { @c = @a * 2 }", "_ = p.n;");
        has("in a\nout c\nguard { @i < n - 2 }\nbody { @c = @a * 2 }", "if (f32(i) < f32(p.n) - 2f) {");
        let none = text("in a\nout c\nguard none\nbody { @c = @a }");
        assert!(none.contains("_ = p.n;") && !none.contains("if ("));
        let s3 = "in a\nout c\nbody { @c = @a[@i - 1] + @a + @a[@i + 1] }";
        has(s3, "fn rd_a(k : i32) -> f32 {");
        has(s3, "rd_a(i32(f32(i) - 1f)) + v_a[i] + rd_a(i32(f32(i) + 1f))");
        let s4 = "in a\nout c\nbody { @c = sum(k, 0, 4, @a[@i * 4 + k]) }";
        has(s4, "var acc0 : f32 = 0.0;");
        has(s4, "for (var k_k : i32 = i32(0f); k_k < i32(4f); k_k = k_k + 1) { acc0 = acc0 + (rd_a(i32(f32(i) * 4f + f32(k_k)))); }");
        has(s4, "v_c[i] = acc0;");
        let s0 = text("in a\nout c\nbody { @c = @a * 2 }");
        assert!(s0.contains("  if (i < p.n) { v_c[i] = v_a[i] * 2f; }\n}\n") && !s0.contains("_ = p.n;"));
        has("in a\nout c\nbody { @c = @i * 2 }", "  _ = arrayLength(&v_a);\n");
        assert!(!text("in a\nout c\nbody { @c = @a * 2 }").contains("arrayLength"));
        has("in a\nin b\nscalar alpha\nout c\nbody { @c = alpha * @a + @b }", "v_c[i] = p.s_alpha * v_a[i] + v_b[i];");
        refused("in a\nout c\nbody { @c = @zz + 1 }", "undeclared vector '@zz'");
        refused("in a\nout c\nbody { @c = sum(k, 0, 4, sum(j, 0, 2, @a[k + j])) }", "sum inside a sum");
        refused("in a\nout c\nbody { @c = clamp(@a, 1.0) }", "clamp");
        refused("in a\nin b\nout c\nbody { @c = dot(@a, @b) }", "'dot' works on vectors");
        let admitted = "in a\nout c\nguard { @i > 0 and @i < n - 1 }\nbody { @c = (@a[@i - 1] + @a + @a[@i + 1]) / 3 }";
        assert!(transpile(admitted.as_bytes()).is_ok());
    }

    #[test]
    fn gt0_and_gl0_conditions() {
        let _t = turn();
        let w = text("in a\nout c\nbody { @c = inversesqrt(abs(@a) + 0.5) + InverseSqrt(2) }");
        assert!(w.contains("inverseSqrt(abs(v_a[i]) + 0.5f) + inverseSqrt(2f") && !w.contains("inversesqrt"));
        assert!(transpile(b"in a\nout c\nguard { @i < n and (@a > 1 or @i < 2) }\nbody { @c = @a * 2 }").is_ok());
        for m in [
            "in a\nout c\nguard { @i < n and @a > 0 or @a < -1 }\nbody { @c = @a }",
            "in a\nout c\nguard { @a < -1 or @i < n and @a > 0 }\nbody { @c = @a }",
            "in a\nout c\nguard { @i < n and (@a > 0 or @a < -1 and @a > -5) }\nbody { @c = @a }",
        ] {
            refused(m, "need parentheses");
        }
        for o in [
            "in a\nout c\nguard { (@i < n and @a > 0) or (@i < n and @a < -1) }\nbody { @c = @a }",
            "in a\nout c\nguard { @i < n and @a > 0 and @a < 5 }\nbody { @c = @a }",
            "in a\nout c\nguard { @i < 2 or @i > 5 or @a > 1 }\nbody { @c = @a }",
            "in a\nout c\nguard { @i < n and (@a > 0 or @a < -1) }\nbody { @c = max(@a, 1) }",
            "in a\nout c\nguard { (@i < n) }\nbody { @c = 1 }",
            "in a\nout c\nguard { ((@i < n)) and (@a > 0 or @a < -1) }\nbody { @c = 1 }",
            "in a\nout c\nguard { (@a + 1) * 2 > 0 and @i < n }\nbody { @c = 1 }",
            "in a\nout c\nguard { @a[@i + 1] >= max(@a, 0) }\nbody { @c = 1 }",
            "in a\nout c\nbody { @c = when((@a > 0), 1, 0) + when(@a <= 0, 2, 3) }",
            "in a\nout c\nshared t 256\nstage { @t[@l] = when(@a > 0, @a, 0) }\nreduce t max\nbody { @c = @t[0] }",
            "in a\nscalar s\nout c\nbody { @c = when(@a < s or (@i > 2 and @a > 2), when(@a < -1, -1, @a[@i + 1]), sum(k, 0, 3, @a[k])) }",
            "in a\nout c\nguard { @i < n and when(@a > 0, @a, -@a) > 1 }\nbody { @c = 1 }",
        ] {
            text(o);
        }
        let relu = text("in a\nout c\nbody { @c = when(@a > 0, @a, 0) }");
        assert!(relu.contains("select((0f), (v_a[i]), (v_a[i]>0f))") || relu.contains("select((0f), (v_a[i]), (v_a[i] > 0f))"));
        for (spec, words) in [
            ("in a\nout c\nbody { @c = when(@a, 1, 0) }", "a bare value is not a condition"),
            ("in a\nout c\nbody { @c = when(@a > 0, 1) }", "when takes 3 arguments"),
            ("in a\nout c\nbody { @c = when(@a > 0, 1, 0, 2) }", "when takes 3 arguments"),
            ("in a\nout c\nbody { @c = when }", "when takes 3 arguments"),
            ("in a\nout c\nbody { @c = when(@a > 0, @a > 1, 0) }", "is a comparison"),
            ("in a\nout c\nbody { @c = when((@a > 0) + 1 > 0, 1, 0) }", "a comparison is not a value"),
            ("in a\nout c\nbody { @c = when(0 < @a < 2, 1, 0) }", "a condition compares"),
            ("in a\nout c\nbody { @c = when(@a > 0 and @a < 1 or @a > 5, 1, 0) }", "need parentheses"),
            ("in a\nout c\nbody { @c = when(when(@a > 0, 1, 0), 1, 0) }", "a bare value is not a condition"),
            ("in a\nout c\nbody { @c = (@a > 0) + 1 }", "'>' is a comparison"),
            ("in a\nout c\nbody { @c = @a[@i > 0] }", "'>' is a comparison"),
            ("in a\nout c\nbody { @c = max(@a > 0, 1) }", "'>' is a comparison"),
            ("in a\nout c\nbody { @c = sum(k, 0, 3 > 1, @a[k]) }", "'>' is a comparison"),
            ("in a\nout c\nguard { @a }\nbody { @c = 1 }", "a bare value is not a condition"),
            ("in a\nout c\nguard { @i < n and @a }\nbody { @c = 1 }", "a bare value is not a condition"),
            ("in a\nout c\nguard { max(@a < 0, 1) > 0 }\nbody { @c = 1 }", "a comparison is not a value"),
            ("in a\nout c\nguard { (@i < n) * 2 > 0 }\nbody { @c = 1 }", "a comparison is not a value"),
        ] {
            refused(spec, words);
        }
    }

    #[test]
    fn gl0_types() {
        let _t = turn();
        let ar = "in a int\nscalar k int\nout c int\nbody { @c = (@a * 3 + k) / 2 - @a % 4 }";
        has(ar, "v_c[i] = f32(stz_div((i32(v_a[i]) * 3i + i32(p.s_k)), 2i) - stz_rem(i32(v_a[i]), 4i));");
        has(ar, "fn stz_div(a : i32, b : i32) -> i32 {");
        has(ar, "fn stz_rem(a : i32, b : i32) -> i32 {");
        has("in a\nout c int\nbody { @c = int(@a) }", "v_c[i] = f32(i32(v_a[i]));");
        has("in a int\nout c\nbody { @c = float(@a) / 2 }", "v_c[i] = f32(i32(v_a[i])) / 2f;");
        has("in a\nout c\nbody { @c = 3 / 4 + @a * 0 }", "3f / 4f");
        has("in a int\nout c int\nbody { @c = @i * @a + n }", "v_c[i] = f32(i32(i) * i32(v_a[i]) + i32(p.n));");
        has(
            "in a int\nout c int\nbody { @c = sum(k, 0, 3, @a[@i + k]) + when(@a > 2, min(@a, 4), abs(@a)) + clamp(@a, -1, 1) * sign(@a) }",
            "var acc0 : i32 = 0i;",
        );
        let gd = "in a int\nout c\nguard { @i < n and @a % 2 == 1 }\nbody { @c = 1 }";
        has(gd, "f32(i) < f32(p.n)");
        has(gd, "stz_rem(i32(v_a[i]), 2i) == 1i");
        has("in a\nin q int\nout c\nbody { @c = @a[@q] }", "rd_a(i32(i32(v_q[i])))");
        for (spec, words) in [
            ("in a int\nout c\nbody { @c = float(@a) + @a }", "an int and a float meet at '+'"),
            ("in a int\nout c int\nbody { @c = @a + 0.5 }", "meet at '+'"),
            ("in a int\nout c int\nbody { @c = sqrt(@a) }", "'sqrt' works on floats: write sqrt(float(...))"),
            ("in a\nout c int\nbody { @c = @a }", "holds ints; its value is a float"),
            ("in a int\nout c\nbody { @c = @a }", "holds floats; its value is an int"),
            ("in a int\nout c int\nbody { @c = @a + 2147483648 }", "'2147483648' is too large for an int"),
            ("in a int\nout c\nguard { @a > 0.5 }\nbody { @c = 1 }", "meet at '>'"),
            ("in a int\nout c int\nbody { @c = when(@a > 0, @a, 0.5) }", "meet at 'when'"),
            ("in a int\nout c int\nbody { @c = min(@a, 0.5) }", "meet at 'min'"),
            ("in a word\nout c\nbody { @c = 1 }", "'word' is not a type"),
            ("in a int\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[0] }", "a shared array holds floats"),
            ("in a int\nout c\nbody { @c = int(@a, 1) }", "function 'int' takes 1 argument(s), got 2"),
        ] {
            refused(spec, words);
        }
    }

    #[test]
    fn gl0_vectors_buffers_atomics_loops() {
        let _t = turn();
        has("in x\nin y\nin z\nout d\nbody { @d = length(vec3(@x, @y, @z)) }", "v_d[i] = length(vec3<f32>(v_x[i], v_y[i], v_z[i]));");
        has(
            "in a\nout c\nbody { @c = (vec3(@a, 1, 2) * 2 + 1).zyx.x + dot(vec2(@a, 1), vec2(3, 4)) }",
            "(vec3<f32>(v_a[i], 1f, 2f) * 2f + 1f).zyx.x + dot(vec2<f32>(v_a[i], 1f), vec2<f32>(3f, 4f))",
        );
        has(
            "in a\nout c\nbody { @c = cross(vec3(1, 0, 0), vec3(0, @a, 0)).z + normalize(vec2(@a, 0)).x + reflect(vec2(1, -1), vec2(0, 1)).y + mix(vec2(0, 2), vec2(4, 6), 0.5).y + when(@a > 1, vec2(10, 20), vec2(30, 40)).y + floor(vec2(@a * 1.5, 0)).x }",
            "select((vec2<f32>(30f, 40f)), (vec2<f32>(10f, 20f)), (v_a[i] > 1f)).y",
        );
        text("in a\nout c\nbody { @c = vec4(vec2(@a, 1), 2, 3).w + vec3(@a).y - (-vec2(@a, 5)).y }");
        for (spec, words) in [
            ("in a\nout c\nbody { @c = vec3(@a, 1, 2) }", "a vector stands where a number is needed"),
            ("in a\nout c\nbody { @c = when(vec2(@a, 1) > 0, 1, 0) }", "a vector is not compared whole"),
            ("in a\nout c\nbody { @c = (vec2(1, 2) + vec3(1, 2, 3)).x }", "vectors of two widths meet at '+'"),
            ("in a\nout c\nbody { @c = min(vec2(@a, 1), 0).x }", "'min' takes values of one type: write vec2(x)"),
            ("in a\nout c\nbody { @c = vec3(1, 2).x }", "vec3 takes 3 numbers"),
            ("in a\nout c\nbody { @c = dot(@a, 2) }", "'dot' works on vectors"),
            ("in a\nout c\nbody { @c = cross(vec2(1, 2), vec2(3, 4)).x }", "cross takes two vec3s"),
            ("in a\nout c\nbody { @c = @a.x }", "'.x' reads a vector's components, and this value is a number"),
            ("in a\nout c\nbody { @c = vec2(@a, 1).z }", "'.z' is not a component of this vector: a vec2's letters are xy"),
            ("in k int\nout c\nbody { @c = vec2(@k, 1).x }", "a vector holds floats"),
            ("in a\nout c\nbody { @c = int(vec2(1, 2)) }", "'int' converts a number, not a vector"),
            ("in a\nout c\nbody { @c = @a[vec2(1, 2)] }", "a vector stands where a number is needed"),
            ("in a\nout c\nbody { @c = sum(k, 0, 2, vec2(k, 1)).x }", "a vector stands where a number is needed"),
            ("in a\nout c\nbody { @c = when(@a > 0, vec2(1, 2), 3).x }", "'when' takes values of one type"),
            ("in p vec2\nout q vec2\nbody { @q = 1 }", "the output '@q' holds vec2s: its value must be a vec2"),
            ("in p vec2\nout q vec3\nbody { @q = @p }", "the output '@q' holds vec3s: its value must be a vec3"),
            ("in p vec2\nout c\nbody { @c = @p }", "a vector stands where a number is needed"),
            ("in p vec2\nscalar s vec2\nout c\nbody { @c = 1 }", "a scalar is one number"),
            ("in p vec5\nout c\nbody { @c = 1 }", "'vec5' is not a type"),
            ("in a\nout h atomic 4\nbody { @h[@a] += 0.5 }", "an atomic output holds ints"),
            ("in a\nout h atomic 4\nbody { @h = 1 }", "an atomic output is written '@h[index] += value'"),
            ("in a\nout h atomic 4\nbody { @h[@a] = 1 }", "an atomic output is written"),
            ("in a\nout c\nbody { @c[@i] += 1 }", "writes an atomic output: declare it 'out c atomic SIZE'"),
            ("in a\nout h atomic 0\nbody { @h[0] += 1 }", "SIZE a whole number from 1 to 65536"),
            ("in a\nout h atomic 4\nbody { @h[vec2(1, 2)] += 1 }", "a vector stands where a number is needed"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 5, s, 0) }", "iterate takes 6 or 7 arguments"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 5, k, 0, k) }", "need two names, and 'k' is both"),
            ("in a\nout c\nbody { @c = iterate(a, 0, 5, s, 0, s) }", "iterate's variable 'a' is already a name here"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 5, i, 0, i) }", "iterate's state 'i' is already a name here"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 5000, s, 0, s + 1) }", "a loop runs at most 4096 times; from 0 to 5000 asks for 5000"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, s + sum(j, 0, 2, j)) }", "a loop inside a loop is not admitted"),
            ("in a\nout c\nbody { @c = sum(j, 0, 3, iterate(k, 0, 2, s, 0, s + 1)) }", "a loop inside a loop is not admitted"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, vec2(1, 2)) }", "the loop's state is a float, and its step gives a vec2"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, int(0), float(s)) }", "the loop's state is a int, and its step gives a float"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, s + 1, s) }", "a bare value is not a condition"),
            ("in a\nout c\nbody { @c = iterate(k, vec2(0, 1), 3, s, 0, s + 1) }", "a vector stands where a number is needed"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, s > 1) }", "is a comparison"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, s + 1) + k }", "unknown name 'k'"),
            ("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 0, s + 1) + s }", "unknown name 's'"),
        ] {
            refused(spec, words);
        }
        has("in p vec3\nout c\nbody { @c = length(@p) }", "v_c[i] = length(vec3<f32>(v_p[3u * i], v_p[3u * i + 1u], v_p[3u * i + 2u]));");
        has(
            "in p vec2\nout q vec2\nbody { @q = vec2(-@p.y, @p.x) }",
            "let o_ = vec2<f32>(-vec2<f32>(v_p[2u * i], v_p[2u * i + 1u]).y, vec2<f32>(v_p[2u * i], v_p[2u * i + 1u]).x); v_q[2u * i] = o_.x; v_q[2u * i + 1u] = o_.y; }",
        );
        has(
            "in p vec2\nout c\nbody { @c = @p[@i + 1].x + @p[@i - 1].y }",
            "fn rd_p(k : i32) -> vec2<f32> {\n  if (k < 0 || u32(k) >= arrayLength(&v_p) / 2u) { return vec2<f32>(0.0); }\n  let b = 2u * u32(k);\n  return vec2<f32>(v_p[b], v_p[b + 1u]);\n}\n",
        );
        text("in p vec2\nout q vec2\nguard { @i < n and @p.x > 2 }\nbody { @q = @p * 2 }");
        text("in p vec2\nout c\nshared t 256\nstage { @t[@l] = @p.x + @p.y }\nbody { @c = @t[255 - @l] }");
        let hist = "in a\nout h atomic 4\nbody { @h[@a] += 1 }";
        has(hist, "var<storage, read_write> v_h : array<atomic<i32>>;");
        has(hist, "{ let k_ = i32(v_a[i]); if (k_ >= 0 && k_ < 4) { atomicAdd(&v_h[u32(k_)], 1i); } }");
        has("in a int\nout m atomic 3\nbody { @m[@i % 2] max= @a }", "atomicMax(&v_m[u32(k_)], i32(v_a[i]))");
        text("in a int\nout m atomic 2\nbody { @m[0] min= @a * 2 }");
        text("in a\nout h atomic 2\nguard { @i < n and @a > 0 }\nbody { @h[@a % 2] += when(@a > 2, 10, 1) }");
        let col = "in a\nout c\nbody { @c = iterate(k, 0, 200, s, vec2(@a, 0), vec2(when(s.x % 2 == 0, s.x / 2, 3 * s.x + 1), s.y + 1), s.x == 1).y }";
        has(col, "var it0 : vec2<f32> = vec2<f32>(v_a[i], 0f);");
        has(col, "let c_ = clamp(i32(200i) - f_, 0i, 4096i);");
        has(col, "for (var j_ : i32 = 0i; j_ < c_; j_ = j_ + 1i) {");
        has(col, "if (it0.x == 1f) { break; }");
        has("in a\nout c int\nbody { @c = iterate(k, 1, 6, s, int(1), s * k) + int(@a) * 0 }", "var it0 : i32 = i32(1i);");
        for ok in [
            "in a\nout c\nbody { @c = iterate(k, 0, 5, s, 0, s + k * 2) + @a * 0 }",
            "in a\nout c\nbody { @c = sum(k, 0, 5, k * 2) + @a * 0 }",
            "in a\nout c\nbody { @c = iterate(k, 5, 5, s, 7, s + 1) + iterate(k, 5, 2, t, 100, t + 1) + @a * 0 }",
            "in a\nout c\nbody { @c = iterate(k, 0, 4, s, 0, s + k / 2) + @a * 0 }",
            "in a\nout c\nbody { @c = float(iterate(k, 0, 4, s, int(0), s + k / 2)) + @a * 0 }",
            "in a int\nout c\nbody { @c = iterate(k, 0, @a, s, 0, s + 1) }",
            "in a\nout c\nbody { @c = iterate(k, 0, 3, s, vec2(1, 0), s * 2 + vec2(0, k)).y + @a * 0 }",
            "in a\nout c\nguard { iterate(k, 0, 3, s, 0, s + @a) > 5 }\nbody { @c = @a }",
        ] {
            text(ok);
        }
    }

    #[test]
    fn kp3_the_group() {
        let _t = turn();
        let st = "in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[255 - @l] }";
        has(st, "var<workgroup> w_t : array<f32, 256>;");
        has(st, "if (ix >= 0 && ix < 256) { w_t[ix] = rd_a(i32(i)); }");
        has(st, "workgroupBarrier();");
        has(st, "for (var z_ : u32 = l; z_ < 256u; z_ = z_ + 256u) { w_t[z_] = 0.0; }");
        has(st, "v_c[i] = sh_t(i32(255f - f32(l)));");
        has(st, "_ = p.n;");
        let lit = "in a\nout c\nwidth 16\ndepth 3\nbody { @c = @slice * 1000 + @row * 16 + @col + @a * 0 }";
        has(lit, "let per = p.n / 3u;");
        has(lit, "let slc = g / tps;");
        has(lit, "let i = slc * per + row * 16u + col;");
        has(lit, "f32(slc)");
        let sc = "in a\nscalar w\nscalar d\nout c\nwidth w\ndepth d\nbody { @c = @slice * 10000 + @row * 100 + @col + @a * 0 }";
        has(sc, "let per = p.n / u32(p.s_d);");
        has(sc, "let tpr = u32(p.s_w) / 16u;");
        has("in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nreduce t sum\nbody { @c = @t[0] }", "for (var s_ : u32 = 128u; s_ > 0u; s_ = s_ / 2u) {");
        let mm = "in a\nin b\nscalar k\nscalar w\nout c\nwidth w\nshared ta 256\nshared tb 256\ntiles t { k / 16 }\nstage { @ta[@ly * 16 + @lx] = @a[@row * k + t * 16 + @lx] }\nstage { @tb[@ly * 16 + @lx] = @b[(t * 16 + @ly) * w + @col] }\naccumulate { @acc = @acc + sum(j, 0, 16, @ta[@ly * 16 + j] * @tb[j * 16 + @lx]) }\nbody { @c = @acc }";
        has(mm, "for (var t_t : i32 = 0; t_t < i32(p.s_k / 16f); t_t = t_t + 1) {");
        has(mm, "let i = row * u32(p.s_w) + col;");
        has(mm, "acc = acc + acc0;");
        for (spec, words) in [
            ("in a\nout c\nshared t 256\nstage { @t[@l] = @t[@l + 1] }\nbody { @c = @t[0] }", "cannot read the array it writes"),
            ("in a\nscalar k\nout c\nshared t 256\ntiles q { @i }\nstage { @t[@l] = @a }\nbody { @c = @t[0] }", "same for every thread"),
            ("in a\nscalar k\nout c\nshared t 256\ntiles q { sum(j, 0, 2, k) }\nstage { @t[@l] = @a }\nbody { @c = @t[0] }", "sum is not admitted in the tiles count"),
            ("in a\nout c\nbody { @c = @a + @row }", "needs a width line"),
            ("in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t }", "read one slot"),
            ("in a\nout c\nshared t 300\nstage { @t[@l] = @a }\nreduce t sum\nbody { @c = @t[0] }", "power of two"),
            ("in a\nout c\nshared t 256\naccumulate { @acc = @a }\nbody { @c = @acc }", "inside a tiles loop"),
            ("in a\nout c\nshared t 2000\nbody { @c = @a }", "holds 1 to 1024"),
            ("in a\nout c\nstage { @t[@l] = @a }\nbody { @c = @a }", "not a shared array"),
            ("in a\nout c\nshared t 256\nreduce t mean\nbody { @c = @a }", "sum, max and min"),
            ("in a\nout c\nbody { @c = @acc }", "'@acc' is read"),
            ("in a\nscalar k\nout c\nshared t 16\ntiles q { k }\nstage { @t[@l] = @a }\nbody { @c = @a + q }", "unknown name 'q'"),
            ("in a\nout c\nwidth 24\nbody { @c = @a }", "not a multiple of 16"),
            ("in a\nout c\nwidth w\nbody { @c = @a }", "declared scalar or a number"),
            ("in a\nout c\nwidth 16\nbody { @c = @a + @slice }", "needs a depth line"),
            ("in a\nout c\ndepth 2\nbody { @c = @a }", "needs a width line"),
        ] {
            refused(spec, words);
        }
    }

    // ---- the kernels of gpu_guard_d1.haro, built as the guard builds them (traced by hand from the Zig)
    fn l(s: &str) -> String {
        format!("{s}\n")
    }

    fn head(scalars: &str, ins: &[&str], out: &str) -> String {
        let mut k = l("struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }") + &l("@group(0) @binding(0) var<uniform> tile : StzTile;");
        k += &l(&format!("struct P {{ n : u32, pad : u32{scalars} }}"));
        k += &l("@group(0) @binding(1) var<uniform> p : P;");
        for (n, i) in ins.iter().enumerate() {
            k += &l(&format!("@group(0) @binding({}) var<storage, read> v_{i} : array<f32>;", n + 2));
        }
        k + &l(&format!("@group(0) @binding({}) var<storage, read_write> v_{out}", ins.len() + 2))
    }

    fn flat_main() -> String {
        l("@compute @workgroup_size(256)") + &l("fn main(@builtin(global_invocation_id) gid : vec3<u32>) {") + &l("  let i = gid.x + tile.xoff * 256u;")
    }

    fn group_main() -> String {
        l("@compute @workgroup_size(256)")
            + &l("fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_index) l : u32) {")
            + &l("  let g = wid.x + tile.xoff;")
    }

    fn rd(n: &str) -> String {
        l(&format!("fn rd_{n}(k : i32) -> f32 {{"))
            + &l(&format!("  if (k < 0 || u32(k) >= arrayLength(&v_{n})) {{ return 0.0; }}"))
            + &l(&format!("  return v_{n}[u32(k)];"))
            + &l("}")
    }

    fn chain(first: &str, sep: &str, more: usize) -> String {
        let mut s = String::from(first);
        for _ in 0..more {
            s += sep;
            s += first;
        }
        s
    }

    fn kp3_spec(values: &[String], reduce: bool) -> String {
        let mut v = vec![String::from("in a"), String::from("out c"), String::from("shared t 256")];
        for x in values {
            v.push(format!("stage {{ @t[@l] = {x} }}"));
        }
        if reduce {
            v.push(String::from("reduce t sum"));
        }
        v.push(String::from("body { @c = @t[0] }"));
        v.join("\n")
    }

    fn kp3_kernel(wgsl: &[String], reduce: bool) -> String {
        let mut k = head("", &["a"], "c : array<f32>;") + &l("var<workgroup> w_t : array<f32, 256>;") + &rd("a");
        k += &(l("fn sh_t(k : i32) -> f32 {") + &l("  if (k < 0 || k >= 256) { return 0.0; }") + &l("  return w_t[u32(k)];") + &l("}"));
        k += &(group_main() + &l("  let i = g * 256u + l;") + &l("  _ = p.n;"));
        k += &(l("  for (var z_ : u32 = l; z_ < 256u; z_ = z_ + 256u) { w_t[z_] = 0.0; }") + &l("  workgroupBarrier();"));
        for w in wgsl {
            k += &(l("  {") + &l("    let ix = i32(f32(l));") + &l(&format!("    if (ix >= 0 && ix < 256) {{ w_t[ix] = {w}; }}")) + &l("  }") + &l("  workgroupBarrier();"));
        }
        if reduce {
            k += &(l("  for (var s_ : u32 = 128u; s_ > 0u; s_ = s_ / 2u) {")
                + &l("    if (l < s_) { w_t[l] = w_t[l] + w_t[l + s_]; }")
                + &l("    workgroupBarrier();")
                + &l("  }"));
        }
        k + &l("  if (i < p.n) {") + &l("    v_c[i] = sh_t(i32(0f));") + &l("  }") + &l("}")
    }

    #[test]
    fn the_guards_kernels_as_traced_by_hand() {
        let _t = turn();
        let ac = head("", &["a"], "c : array<f32>;");
        assert_eq!(text("in a\nout c\nbody { @c = @a * 2 }"), ac.clone() + &flat_main() + &l("  if (i < p.n) { v_c[i] = v_a[i] * 2f; }") + &l("}"));
        assert_eq!(
            text("in a\nout c\nguard { @i < n - 2 }\nbody { @c = sum(k, 0, 4, @a[@i * 4 + k]) }"),
            ac.clone()
                + &rd("a")
                + &flat_main()
                + &l("  _ = p.n;")
                + &l("  if (f32(i) < f32(p.n) - 2f) {")
                + &l("    var acc0 : f32 = 0.0;")
                + &l("    for (var k_k : i32 = i32(0f); k_k < i32(4f); k_k = k_k + 1) { acc0 = acc0 + (rd_a(i32(f32(i) * 4f + f32(k_k)))); }")
                + &l("    v_c[i] = acc0;")
                + &l("  }")
                + &l("}")
        );
        assert_eq!(
            text("in a\nout h atomic 4\nbody { @h[@a] += 1 }"),
            head("", &["a"], "h : array<atomic<i32>>;")
                + &flat_main()
                + &l("  if (i < p.n) { { let k_ = i32(v_a[i]); if (k_ >= 0 && k_ < 4) { atomicAdd(&v_h[u32(k_)], 1i); } } }")
                + &l("}")
        );
        assert_eq!(text(&kp3_spec(&[String::from("@a")], true)), kp3_kernel(&[String::from("rd_a(i32(i))")], true));
        let rem = l("fn stz_rem(a : i32, b : i32) -> i32 {") + &l("  if (b == 0) { return 0; }") + &l("  return a - (a / b) * b;") + &l("}");
        let div = l("fn stz_div(a : i32, b : i32) -> i32 {") + &l("  if (b == 0i || (a == -2147483647i - 1i && b == -1i)) { return a; }") + &l("  return a / b;") + &l("}");
        assert_eq!(
            text("in a int\nscalar k int\nout c int\nbody { @c = (@a * 3 + k) / 2 - @a % 4 }"),
            head(", s_k : f32", &["a"], "c : array<f32>;")
                + &rem
                + &div
                + &flat_main()
                + &l("  if (i < p.n) { v_c[i] = f32(stz_div((i32(v_a[i]) * 3i + i32(p.s_k)), 2i) - stz_rem(i32(v_a[i]), 4i)); }")
                + &l("}")
        );
        assert_eq!(
            text("in p vec2\nout q vec2\nbody { @q = vec2(-@p.y, @p.x) }"),
            head("", &["p"], "q : array<f32>;")
                + &flat_main()
                + &l("  if (i < p.n) { let o_ = vec2<f32>(-vec2<f32>(v_p[2u * i], v_p[2u * i + 1u]).y, vec2<f32>(v_p[2u * i], v_p[2u * i + 1u]).x); v_q[2u * i] = o_.x; v_q[2u * i + 1u] = o_.y; }")
                + &l("}")
        );
        assert_eq!(
            text("in a\nout c\nbody { @c = iterate(k, 0, 3, s, 1, s * 2, s > 4) + @a }"),
            ac.clone()
                + &flat_main()
                + &l("  if (i < p.n) {")
                + &l("    var it0 : f32 = 1f;")
                + &l("    {")
                + &l("      let f_ = i32(0i);")
                + &l("      let c_ = clamp(i32(3i) - f_, 0i, 4096i);")
                + &l("      for (var j_ : i32 = 0i; j_ < c_; j_ = j_ + 1i) {")
                + &l("        let k_k = f_ + j_;")
                + &l("        it0 = it0 * 2f;")
                + &l("        if (it0 > 4f) { break; }")
                + &l("      }")
                + &l("    }")
                + &l("    v_c[i] = it0 + v_a[i];")
                + &l("  }")
                + &l("}")
        );
        assert_eq!(
            text("in a\nscalar w\nout c\nwidth w\nbody { @c = @row * 100 + @col + @a }"),
            head(", s_w : f32", &["a"], "c : array<f32>;")
                + &group_main()
                + &l("  let tpr = u32(p.s_w) / 16u;")
                + &l("  let row = (g / tpr) * 16u + l / 16u;")
                + &l("  let col = (g % tpr) * 16u + l % 16u;")
                + &l("  let i = row * u32(p.s_w) + col;")
                + &l("  _ = p.n;")
                + &l("  if (i < p.n) {")
                + &l("    v_c[i] = f32(row) * 100f + f32(col) + v_a[i];")
                + &l("  }")
                + &l("}")
        );
        assert_eq!(
            text("in a\nout c\nbody { @c = when(@a > 0, @a[@i + 1], 0) }"),
            ac.clone() + &rd("a") + &flat_main() + &l("  if (i < p.n) { v_c[i] = select((0f), (rd_a(i32(f32(i) + 1f))), (v_a[i] > 0f)); }") + &l("}")
        );
        assert_eq!(
            text("in a\nout c\nguard { @i > 0 and @i < n - 1 }\nbody { @c = (@a[@i - 1] + @a + @a[@i + 1]) / 3 }"),
            ac.clone()
                + &rd("a")
                + &flat_main()
                + &l("  _ = p.n;")
                + &l("  if (f32(i) > 0f  &&  f32(i) < f32(p.n) - 1f) {")
                + &l("    v_c[i] = (rd_a(i32(f32(i) - 1f)) + v_a[i] + rd_a(i32(f32(i) + 1f))) / 3f;")
                + &l("  }")
                + &l("}")
        );
        // the capacities, and the answers past the Zig's buffers
        let body = |n: usize| format!("in a\nout c\nbody {{ @c = {} }}", chain("@a", " + ", n));
        assert_eq!(text(&body(454)), ac.clone() + &flat_main() + &l(&format!("  if (i < p.n) {{ v_c[i] = {}; }}", chain("v_a[i]", " + ", 454))) + &l("}"));
        refused(&body(455), "expression too long");
        assert_eq!(last_error(), b"expression too long");
        refused(&kp3_spec(&[chain("@a", " + ", 136)], false), "a stage is too long");
        refused(&kp3_spec(&vec![chain("@a", " + ", 61); 12], false), "the schedule is too long");
        let whole = text(&kp3_spec(&vec![chain("@a", " + ", 39); 12], false));
        assert_eq!(whole, kp3_kernel(&vec![chain("rd_a(i32(i))", " + ", 39); 12], false));
        assert!(whole.len() > 8192);
        let line = "x".repeat(300);
        refused(&format!("in a\nout c\n{line}\nbody {{ @c = @a }}"), "unknown spec line");
        assert_eq!(last_error(), format!("unknown spec line: '{line}'").into_bytes());
        assert_eq!(last_error().len(), 321);
    }

    #[test]
    fn the_roofs() {
        assert!(COPY_WGSL.ends_with("  if (i < 4194304u) { o[i] = a[i]; }\n}"));
        let peak = fma_source(PEAK_CHAINS, PEAK_UNROLL);
        assert!(peak.contains("  var x15 = s + 15.0 * 0.125;\n"));
        assert_eq!(peak.matches("fma(").count(), 256);
        assert!(peak.ends_with(" + x15;\n}\n"));
        assert_eq!(roof_number(3), 34_359_738_368.0);
        assert_eq!(roof_number(2), 64.0);
        assert!(roof_wgsl(2).is_none());
    }
}
