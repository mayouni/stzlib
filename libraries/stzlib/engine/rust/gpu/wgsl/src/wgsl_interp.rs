//! Part D2 of GPU-SPLIT-01: the spec interpreter, its sanitizer, and the spec readers the bridge answers from.
//!
//! Ported from `engine/src/gpu_wgsl.zig` at stzlib 9f08c4dec, lines 2703-4567 (the interpreter GK6 / KP0 / KP3 / GL0
//! and the sanitizer GZ0), with the bridge's own spec state (`g_sanitize_next`, ring_bridge_gpu.zig). The spec the
//! transpiler (wgsl.rs, part D1) turns into WGSL is compiled here into a postfix program and run element by element
//! in f32 -- the checker's REFERENCE for a kernel. It reads the description with D1's parser (`parse_decl`) and
//! refuses with D1's sentences into D1's error slot, so the two readers refuse the same texts with the same words.
//!
//! The state is the Zig module's globals, behind one `Mutex`: the program compiled last (`stz_gpu_spec_compile`),
//! the schedule, the shared arrays, the atomic counters, the sanitizer's findings.
//!
//! Differences from the Zig column:
//! * the evaluation stack has no capacity: the Zig's 64 slots answer a deep vector expression (a vec4 pending at
//!   each of 31 nested levels needs 124) with an empty list, and this evaluates it;
//! * a whole-number literal past i32 is quoted whole in its refusal (the Zig keeps 255 bytes of its text);
//! * a `sum` whose f32 counter can no longer grow (from 2^24 up, `k + 1 == k`) ends instead of looping forever;
//! * the readers whose Zig bridge cuts a number with @intFromFloat take a whole number, and a value the Zig cut would
//!   stop the host on (a lens of NaN, an index past i32) is refused or answered, never a stop.
//! The transcendental functions (sin, cos, tan, exp, log, pow, atan2, asin, acos, tanh) are Rust's f32 functions;
//! the Zig's are its own std.math and compiler-rt, and the two may differ in the last place.

use crate::wgsl::{
    self, AtomOp, CallMode, Decl, Failed, Func, ItemKind, Op, ReduceOp, Res, Sink, Ty, Where, FUNCS, GROUP, LOOP_CAP,
    MAX_DEPTH, MAX_ITEMS, MAX_SHARED, MAX_SHARED_SIZE, MAX_SUMS, MAX_VECS, TILE, cond_shape, ctor_width, fail,
    int_form, is_vec, iter_check, iter_step_check, lower_into, matching, msg, name_in, parse_size, plan_call,
    reserved_name, split_top, swizzle_of, valid_ident, vec_meet, vec_of, vec_same, vec_width, vmap_arg,
};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use stz_gpunum::{cut_i32, cut_usize, f32_of, f64_of_usize};
use stz_zmath::ZigMath32;

pub const MAX_OPS: usize = 512;
pub const MAX_CONSTS: usize = 128;

// ---- the program ---------------------------------------------------------------------------------------------------------

/// A compiled expression: ops and their arguments, the constants' bits (an f32's or an i32's), the jumps of its
/// loops and conditionals, and its static operation count.
#[derive(Debug, Clone)]
pub struct Program {
    pub ops: Vec<Op>,
    pub args: Vec<u16>,
    pub consts: Vec<u32>,
    pub n_ins: usize,
    pub n_scalars: usize,
    /// operations per element, loops counted once (static)
    pub flops: f64,
    pub ready: bool,
    pub jump: Vec<u16>,
    pub nsum: usize,
}

impl Program {
    pub fn new() -> Program {
        Program {
            ops: Vec::new(),
            args: Vec::new(),
            consts: Vec::new(),
            n_ins: 0,
            n_scalars: 0,
            flops: 0.0,
            ready: false,
            jump: vec![0; MAX_OPS + 1],
            nsum: 0,
        }
    }

    fn n(&self) -> usize {
        self.ops.len()
    }

    fn emit(&mut self, op: Op, arg: u16) -> bool {
        if self.ops.len() >= MAX_OPS {
            return false;
        }
        self.ops.push(op);
        self.args.push(arg);
        true
    }
}

impl Default for Program {
    fn default() -> Self {
        Program::new()
    }
}

const INT_VAL: u16 = 0x8000; // the value the op pushes (or a sum accumulates) is an i32
const INT_IDX: u16 = 0x4000; // the index a read takes is an i32
const ARG_MASK: u16 = 0x3FFF;

fn u16_of(v: usize) -> u16 {
    u16::try_from(v).unwrap_or(u16::MAX)
}

fn fv(x: u32) -> f32 {
    f32::from_bits(x)
}
fn fb(x: f32) -> u32 {
    x.to_bits()
}
fn iv(x: u32) -> i32 {
    i32::from_ne_bytes(x.to_ne_bytes())
}
fn ib(x: i32) -> u32 {
    u32::from_ne_bytes(x.to_ne_bytes())
}
fn f32_of_usize(v: usize) -> f32 {
    f32_of(f64_of_usize(v))
}
fn f32_of_i32(v: i32) -> f32 {
    f32_of(f64::from(v))
}

// ---- the compiler: a recursive descent over an expression, WGSL's precedence, as the rewriter reads it -------------

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    d: &'a Decl,
    p: &'a mut Program,
    depth: usize,
    compare: bool,
    loopvar: Option<Vec<u8>>,
    itk: Option<Vec<u8>>,
    its: Option<Vec<u8>>,
    it_slot: usize,
    its_ty: Ty,
    where_: Where,
    in_loop: bool,
    stage_target: Option<usize>,
    used_group: bool,
    /// GL0 (types): the operations an untyped number wrote, in order; meeting a typed value settles them
    poly: Vec<u16>,
    /// a whole-number literal's place and length in s, by its constant's index
    lit: Vec<(usize, usize)>,
    nands: i32,
}

impl<'a> Parser<'a> {
    fn new(s: &'a [u8], d: &'a Decl, p: &'a mut Program, where_: Where) -> Parser<'a> {
        Parser {
            s,
            i: 0,
            d,
            p,
            depth: 0,
            compare: false,
            loopvar: None,
            itk: None,
            its: None,
            it_slot: 0,
            its_ty: Ty::F,
            where_,
            in_loop: false,
            stage_target: None,
            used_group: false,
            poly: Vec::new(),
            lit: Vec::new(),
            nands: 0,
        }
    }

    fn at(&self, k: usize) -> u8 {
        self.s.get(k).copied().unwrap_or(0)
    }

    fn mark(&self) -> usize {
        self.poly.len()
    }

    fn poly_op(&mut self) -> Res<()> {
        if self.poly.len() >= MAX_OPS {
            return fail(msg!("expression too long (over ", MAX_OPS, " operations)"));
        }
        self.poly.push(u16_of(self.p.n() - 1));
        Ok(())
    }

    fn settle(&mut self, from: usize, to: Ty) -> Res<()> {
        if to != Ty::F {
            for k in from..self.poly.len() {
                let at = usize::from(self.poly[k]);
                let op = self.p.ops[at];
                match op {
                    Op::KConst => {
                        let c = usize::from(self.p.args[at]);
                        let (start, len) = self.lit.get(c).copied().unwrap_or((0, 0));
                        let txt = &self.s[start..start + len];
                        let v = std::str::from_utf8(txt).ok().and_then(|t| t.parse::<i64>().ok()).unwrap_or(i64::MAX);
                        if v > i64::from(i32::MAX) {
                            return fail(wgsl::msg_bigint(txt));
                        }
                        self.p.consts[c] = ib(i32::try_from(v).unwrap_or(i32::MAX));
                    }
                    Op::KIndex
                    | Op::KN
                    | Op::KLocal
                    | Op::KGroup
                    | Op::KLx
                    | Op::KLy
                    | Op::KRow
                    | Op::KCol
                    | Op::KSlice
                    | Op::KVar
                    | Op::KTile
                    | Op::ItK => self.p.args[at] |= INT_VAL,
                    _ => self.p.ops[at] = int_form(op),
                }
            }
        }
        self.poly.truncate(from);
        Ok(())
    }

    /// Arithmetic, as the rewriter's arithW: emits the op and answers its type.
    fn arith(&mut self, op: Op, a: Ty, b: Ty, ma: usize, mb: usize, at: &[u8]) -> Res<Ty> {
        if !is_vec(a) && !is_vec(b) {
            let t = self.unify(a, b, ma, mb, at)?;
            self.emit_t(op, t)?;
            self.p.flops += 1.0;
            return Ok(t);
        }
        vec_meet(a, b, at)?;
        if a == Ty::U {
            self.settle(ma, Ty::F)?;
        }
        if b == Ty::U {
            self.settle(mb, Ty::F)?;
        }
        let v = if is_vec(a) { a } else { b };
        let mask: u8 = (if is_vec(a) { 0 } else { 1 }) | (if is_vec(b) { 0 } else { 2 });
        self.emit(Op::Vmap, vmap_arg(op, vec_width(v), 2, mask))?;
        self.p.flops += f64::from(vec_width(v));
        Ok(v)
    }

    fn unify(&mut self, a: Ty, b: Ty, ma: usize, mb: usize, at: &[u8]) -> Res<Ty> {
        if a == b {
            return Ok(a);
        }
        if a == Ty::B || b == Ty::B {
            return fail(msg!(wgsl::MSG_COND));
        }
        if a == Ty::U {
            self.settle(ma, b)?;
            return Ok(b);
        }
        if b == Ty::U {
            self.settle(mb, a)?;
            return Ok(a);
        }
        fail(wgsl::msg_mixty(at))
    }

    /// Emit the f32 form of `op` at type t: the i32 form when t is I, remembered as untyped when t is U.
    fn emit_t(&mut self, op: Op, t: Ty) -> Res<()> {
        self.emit(if t == Ty::I { int_form(op) } else { op }, 0)?;
        if t == Ty::U {
            return self.poly_op();
        }
        Ok(())
    }

    fn emit(&mut self, op: Op, arg: u16) -> Res<()> {
        if !self.p.emit(op, arg) {
            return fail(msg!("expression too long (over ", MAX_OPS, " operations)"));
        }
        Ok(())
    }

    // guard := andexpr ('or' andexpr)*
    fn orexpr(&mut self) -> Res<Ty> {
        let first = self.andexpr()?;
        let mut ands = self.nands > 0;
        let mut ors = false;
        while self.word(b"or") {
            ors = true;
            self.andexpr()?;
            if self.nands > 0 {
                ands = true;
            }
            if ands {
                return fail(msg!(wgsl::MSG_MIX));
            }
            self.emit(Op::LOr, 0)?;
            self.p.flops += 1.0;
        }
        if ors && ands {
            return fail(msg!(wgsl::MSG_MIX));
        }
        Ok(if ors { Ty::B } else { first })
    }

    fn andexpr(&mut self) -> Res<Ty> {
        let first = self.cmp()?;
        let mut n: i32 = 0;
        while self.word(b"and") {
            self.cmp()?;
            self.emit(Op::LAnd, 0)?;
            self.p.flops += 1.0;
            n += 1;
        }
        self.nands = n;
        Ok(if n > 0 { Ty::B } else { first })
    }

    fn cmp(&mut self) -> Res<Ty> {
        let ma = self.mark();
        let a = self.expr()?;
        let c = self.peek();
        if matches!(c, b'<' | b'>' | b'=' | b'!') {
            let two = self.i + 1 < self.s.len() && self.s[self.i + 1] == b'=';
            if c == b'=' && !two {
                return fail(msg!("use '==' to compare in a guard"));
            }
            if c == b'!' && !two {
                return fail(msg!("'!' alone is not admitted; use '!='"));
            }
            let op = match (c, two) {
                (b'<', true) => Op::CLe,
                (b'<', false) => Op::CLt,
                (b'>', true) => Op::CGe,
                (b'>', false) => Op::CGt,
                (b'=', _) => Op::CEq,
                _ => Op::CNe,
            };
            let len = if two { 2 } else { 1 };
            let txt = self.s[self.i..self.i + len].to_vec();
            self.i += len;
            let mb = self.mark();
            let b = self.expr()?;
            if is_vec(a) || is_vec(b) {
                return fail(msg!(wgsl::MSG_VECCMP));
            }
            let t = self.unify(a, b, ma, mb, &txt)?;
            if t == Ty::U {
                self.settle(ma, Ty::F)?;
            }
            self.emit(if t == Ty::I { int_form(op) } else { op }, 0)?;
            self.p.flops += 1.0;
            return Ok(Ty::B);
        }
        Ok(a)
    }

    fn word(&mut self, w: &[u8]) -> bool {
        self.skip();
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

    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b'\t') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> u8 {
        self.skip();
        self.at(self.i)
    }

    fn no_cmp(&mut self) -> Res<()> {
        let c = self.peek();
        if !self.compare && matches!(c, b'<' | b'>' | b'=' | b'!') {
            return fail(wgsl::msg_cmp(c));
        }
        if !self.compare {
            if let Some(w) = wgsl::logic_word_at(self.s, self.i) {
                return fail(wgsl::msg_logic(w));
            }
        }
        Ok(())
    }

    // expr := term (('+' | '-') term)*
    fn expr(&mut self) -> Res<Ty> {
        if self.depth >= MAX_DEPTH {
            return fail(msg!("expression nested too deep"));
        }
        self.depth += 1;
        let r = self.expr_inner();
        self.depth -= 1;
        r
    }

    fn expr_inner(&mut self) -> Res<Ty> {
        let ma = self.mark();
        let mut t = self.term()?;
        loop {
            let c = self.peek();
            if c != b'+' && c != b'-' {
                break;
            }
            self.i += 1;
            let mb = self.mark();
            let r = self.term()?;
            let (op, at): (Op, &[u8]) = if c == b'+' { (Op::Add, b"+") } else { (Op::Sub, b"-") };
            t = self.arith(op, t, r, ma, mb, at)?;
        }
        Ok(t)
    }

    // term := unary (('*' | '/' | '%') unary)*
    fn term(&mut self) -> Res<Ty> {
        let ma = self.mark();
        let mut t = self.unary()?;
        loop {
            let c = self.peek();
            if c != b'*' && c != b'/' && c != b'%' {
                break;
            }
            self.i += 1;
            let mb = self.mark();
            let r = self.unary()?;
            let (op, at): (Op, &[u8]) = match c {
                b'*' => (Op::Mul, b"*"),
                b'/' => (Op::Div, b"/"),
                _ => (Op::Mod, b"%"),
            };
            t = self.arith(op, t, r, ma, mb, at)?;
        }
        Ok(t)
    }

    /// unary := '-' unary | '+' unary | primary -- the Zig recursion as a loop: the signs are read first, the negations
    /// emitted after the primary, one per '-', as the recursion emits them on its way back.
    fn unary(&mut self) -> Res<Ty> {
        let mut negs: usize = 0;
        loop {
            match self.peek() {
                b'-' => {
                    self.i += 1;
                    negs += 1;
                }
                b'+' => self.i += 1,
                _ => break,
            }
        }
        let t = self.primary()?;
        for _ in 0..negs {
            if is_vec(t) {
                self.emit(Op::Vmap, vmap_arg(Op::Neg, vec_width(t), 1, 0))?;
                self.p.flops += f64::from(vec_width(t));
            } else {
                self.emit_t(Op::Neg, t)?;
                self.p.flops += 1.0;
            }
        }
        Ok(t)
    }

    /// An index inside '[' ']': settled to f32 when untyped; an i32 index marks its read (INT_IDX).
    fn index(&mut self, nm: &[u8]) -> Res<u16> {
        self.i += 1;
        let saved = self.compare;
        self.compare = false;
        let m = self.mark();
        let r = self.expr();
        let r2 = match r {
            Ok(_) => self.no_cmp(),
            Err(e) => Err(e),
        };
        self.compare = saved;
        r2?;
        let t = r?;
        if is_vec(t) {
            return fail(msg!(wgsl::MSG_VECNUM));
        }
        if t == Ty::U {
            self.settle(m, Ty::F)?;
        }
        if self.peek() != b']' {
            return fail(msg!("missing ']' after '@", nm, "['"));
        }
        self.i += 1;
        self.p.flops += 1.0;
        Ok(if t == Ty::I { INT_IDX } else { 0 })
    }

    // primary := atom ('.' components)*
    fn primary(&mut self) -> Res<Ty> {
        let mut t = self.atom()?;
        while self.i + 1 < self.s.len() && self.s[self.i] == b'.' && self.s[self.i + 1].is_ascii_alphabetic() {
            let mut j = self.i + 1;
            while j < self.s.len() && self.s[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let sw = swizzle_of(t, &self.s[self.i + 1..j])?;
            self.emit(Op::Swz, sw.arg)?;
            self.i = j;
            t = sw.out;
        }
        Ok(t)
    }

    fn atom(&mut self) -> Res<Ty> {
        let c = self.peek();
        if c == 0 {
            return fail(msg!("expression ends where a value was expected"));
        }
        if c == b'(' {
            self.i += 1;
            let r = if self.compare { self.orexpr()? } else { self.expr()? };
            self.no_cmp()?;
            if self.peek() != b')' {
                return fail(msg!("missing ')'"));
            }
            self.i += 1;
            return Ok(r);
        }
        if c.is_ascii_digit() || c == b'.' {
            let mut j = self.i;
            while j < self.s.len() && (self.s[j].is_ascii_digit() || self.s[j] == b'.') {
                j += 1;
            }
            let lit = &self.s[self.i..j];
            let parsed = if wgsl::float_literal_ok(lit) {
                std::str::from_utf8(lit).ok().and_then(|t| t.parse::<f32>().ok())
            } else {
                None
            };
            let Some(v) = parsed else {
                return fail(msg!("bad number '", lit, "'"));
            };
            if self.p.consts.len() >= MAX_CONSTS {
                return fail(msg!("too many numbers in the expression"));
            }
            let ci = self.p.consts.len();
            self.p.consts.push(fb(v));
            self.lit.push((self.i, j - self.i));
            let whole = !lit.contains(&b'.');
            self.i = j;
            self.emit(Op::KConst, u16_of(ci))?;
            if !whole {
                return Ok(Ty::F);
            }
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if c == b'@' {
            return self.at_name();
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            return self.word_atom();
        }
        fail(msg!("character '", wgsl::Ch(c), "' is not part of the elementwise language"))
    }

    fn at_name(&mut self) -> Res<Ty> {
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
            return fail(msg!(wgsl::MSG_COUNT));
        }
        if nm == b"i" {
            self.i = j;
            self.emit(Op::KIndex, 0)?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if wgsl::group_name(&nm).is_some() {
            if (nm == b"row" || nm == b"col") && d.width.is_empty() {
                return fail(wgsl::msg_rowcol(&nm));
            }
            if nm == b"slice" && d.depth.is_empty() {
                return fail(msg!(wgsl::MSG_SLICE));
            }
            self.used_group = true;
            self.i = j;
            let op = match nm.as_slice() {
                b"l" => Op::KLocal,
                b"g" => Op::KGroup,
                b"lx" => Op::KLx,
                b"ly" => Op::KLy,
                b"row" => Op::KRow,
                b"slice" => Op::KSlice,
                _ => Op::KCol,
            };
            self.emit(op, 0)?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if nm == b"acc" {
            if !d.has_acc || !(self.where_ == Where::Accumulate || self.where_ == Where::Body) {
                return fail(msg!(wgsl::MSG_ACC));
            }
            self.i = j;
            self.emit(Op::KAcc, 0)?;
            return Ok(Ty::F);
        }
        if let Some(si) = d.shared_index(&nm) {
            self.i = j;
            if self.peek() != b'[' {
                return fail(wgsl::msg_shnoidx(&nm));
            }
            if self.stage_target == Some(si) {
                return fail(wgsl::msg_race(&nm));
            }
            let flag = self.index(&nm)?;
            self.used_group = true;
            self.emit(Op::ShRd, u16_of(si) | flag)?;
            return Ok(Ty::F);
        }
        let Some(idx) = name_in(&d.ins, &nm) else {
            if nm == d.out_name {
                return fail(msg!("the output '@", nm, "' cannot be read"));
            }
            return fail(msg!("undeclared vector '@", nm, "'"));
        };
        self.i = j;
        let int = d.in_int[idx];
        let wd = d.in_w[idx];
        let vflag: u16 = if int { INT_VAL } else { 0 };
        let t = if wd > 1 {
            vec_of(wd)
        } else if int {
            Ty::I
        } else {
            Ty::F
        };
        if wd > 1 {
            // GL0 (typed buffers): the width rides in the op's argument
            let wa: u16 = u16_of(idx) | (u16::from(wd) << 8);
            if self.peek() == b'[' {
                let flag = self.index(&nm)?;
                self.emit(Op::Rdv, wa | flag)?;
            } else if self.where_ == Where::Stage || self.where_ == Where::Accumulate {
                self.emit(Op::KIndex, 0)?;
                self.p.flops += 1.0;
                self.emit(Op::Rdv, wa)?;
            } else {
                self.emit(Op::KInv, wa)?;
            }
            return Ok(t);
        }
        if self.peek() != b'[' && (self.where_ == Where::Stage || self.where_ == Where::Accumulate) {
            // a schedule item's own element is a bounded read, as the kernel's rd_ is
            self.emit(Op::KIndex, 0)?;
            self.p.flops += 1.0;
            self.emit(Op::Rd, u16_of(idx) | vflag)?;
            return Ok(t);
        }
        if self.peek() == b'[' {
            let flag = self.index(&nm)?;
            self.emit(Op::Rd, u16_of(idx) | vflag | flag)?;
            return Ok(t);
        }
        self.emit(Op::KIn, u16_of(idx) | vflag)?;
        Ok(t)
    }

    fn word_atom(&mut self) -> Res<Ty> {
        let d = self.d;
        let mut j = self.i;
        while j < self.s.len() && (self.s[j].is_ascii_alphanumeric() || self.s[j] == b'_') {
            j += 1;
        }
        let Some(nm) = lower_into(&self.s[self.i..j]) else {
            let end = (self.i + 8).min(self.s.len());
            return fail(msg!("name too long at '", &self.s[self.i..end], "'"));
        };
        self.i = j;
        if nm == b"n" {
            self.emit(Op::KN, 0)?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if self.loopvar.as_deref() == Some(nm.as_slice()) {
            self.emit(Op::KVar, u16_of(self.p.nsum - 1))?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if self.in_loop && !d.tiles.is_empty() && nm == d.tilevar {
            self.emit(Op::KTile, 0)?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if nm == b"and" || nm == b"or" {
            return fail(wgsl::msg_logic(&nm));
        }
        if let Some(si) = name_in(&d.scalars, &nm) {
            let int = d.sc_int[si];
            self.emit(Op::KScalar, u16_of(si) | if int { INT_VAL } else { 0 })?;
            return Ok(if int { Ty::I } else { Ty::F });
        }
        if self.itk.as_deref() == Some(nm.as_slice()) {
            self.emit(Op::ItK, u16_of(self.it_slot))?;
            self.poly_op()?;
            return Ok(Ty::U);
        }
        if self.its.as_deref() == Some(nm.as_slice()) {
            self.emit(Op::ItS, u16_of(self.it_slot) | (u16::from(vec_width(self.its_ty)) << 4))?;
            return Ok(self.its_ty);
        }
        match nm.as_slice() {
            b"iterate" => self.iter(),
            b"when" => self.when(),
            b"sum" => self.sum(),
            _ => self.call(&nm),
        }
    }

    fn when(&mut self) -> Res<Ty> {
        if self.peek() != b'(' {
            return fail(msg!(wgsl::MSG_WHEN));
        }
        let Some(close) = matching(self.s, self.i) else {
            return fail(msg!("when is missing ')'"));
        };
        let (np, parts) = split_top(self.s, self.i, close, 3);
        if np != 3 {
            return fail(msg!(wgsl::MSG_WHEN));
        }
        if !cond_shape(parts[0]) {
            return fail(msg!(wgsl::MSG_COND));
        }
        self.i += 1;
        let saved = self.compare;
        let r = self.when_parts();
        self.compare = saved;
        r
    }

    fn when_parts(&mut self) -> Res<Ty> {
        self.compare = true;
        self.orexpr()?;
        self.compare = false;
        if self.peek() != b',' {
            return fail(msg!(wgsl::MSG_WHEN));
        }
        self.i += 1;
        let at_if = self.p.n();
        self.emit(Op::WIf, 0)?;
        let mt = self.mark();
        let tt = self.expr()?;
        self.no_cmp()?;
        if self.peek() != b',' {
            return fail(msg!(wgsl::MSG_WHEN));
        }
        self.i += 1;
        let at_else = self.p.n();
        self.emit(Op::WElse, 0)?;
        self.p.jump[at_if] = u16_of(self.p.n());
        let mf = self.mark();
        let tf = self.expr()?;
        self.no_cmp()?;
        if self.peek() != b')' {
            return fail(msg!("when is missing ')'"));
        }
        self.i += 1;
        self.p.jump[at_else] = u16_of(self.p.n());
        self.p.flops += 1.0;
        if is_vec(tt) || is_vec(tf) {
            vec_same(tt, tf, b"when")?;
            return Ok(tt);
        }
        self.unify(tt, tf, mt, mf, b"when")
    }

    fn sum(&mut self) -> Res<Ty> {
        if self.where_ == Where::Count {
            return fail(msg!(wgsl::MSG_SUMCOUNT));
        }
        if self.loopvar.is_some() {
            return fail(msg!("a sum inside a sum is not admitted (one level; shared memory is KP3's)"));
        }
        if self.itk.is_some() {
            return fail(msg!(wgsl::MSG_LOOPNEST));
        }
        if self.p.nsum >= MAX_SUMS {
            return fail(msg!("too many sums (max ", MAX_SUMS, ")"));
        }
        if self.peek() != b'(' {
            return fail(msg!("sum needs '(var, from, to, expression)'"));
        }
        let Some(close) = matching(self.s, self.i) else {
            return fail(msg!("sum is missing ')'"));
        };
        let (np, _) = split_top(self.s, self.i, close, 4);
        if np != 4 {
            return fail(msg!("sum takes 4 arguments (var, from, to, expression), got ", np));
        }
        self.i += 1;
        self.skip();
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
        if self.peek() != b',' {
            return fail(msg!("sum takes 4 arguments (var, from, to, expression)"));
        }
        self.i += 1;
        let saved = self.compare;
        let r = self.sum_parts(lv);
        self.compare = saved;
        r
    }

    fn sum_parts(&mut self, lv: Vec<u8>) -> Res<Ty> {
        self.compare = false;
        // the bounds: f32 when untyped, an i32 bound read as f32 by sum_begin
        for _ in 0..2 {
            let m = self.mark();
            let tb = self.expr()?;
            self.no_cmp()?;
            if is_vec(tb) {
                return fail(msg!(wgsl::MSG_VECNUM));
            }
            if tb == Ty::U {
                self.settle(m, Ty::F)?;
            }
            if tb == Ty::I {
                self.emit(Op::CvIf, 0)?;
            }
            if self.peek() != b',' {
                return fail(msg!("sum takes 4 arguments (var, from, to, expression)"));
            }
            self.i += 1;
        }
        let slot = self.p.nsum;
        self.p.nsum += 1;
        let begin = self.p.n();
        self.emit(Op::SumBegin, u16_of(slot))?;
        self.loopvar = Some(lv);
        let m = self.mark();
        let r = self.expr();
        let r2 = match r {
            Ok(_) => self.no_cmp(),
            Err(e) => Err(e),
        };
        self.loopvar = None;
        r2?;
        let t = r?;
        if is_vec(t) {
            return fail(msg!(wgsl::MSG_VECNUM));
        }
        if self.peek() != b')' {
            return fail(msg!("sum is missing ')'"));
        }
        self.i += 1;
        let bt = if t == Ty::U { Ty::F } else { t };
        if t == Ty::U {
            self.settle(m, Ty::F)?;
        }
        let end = self.p.n();
        self.p.jump[begin] = u16_of(end);
        self.p.jump[end] = u16_of(begin);
        self.p.flops += 1.0;
        self.emit(Op::SumEnd, u16_of(slot) | if bt == Ty::I { INT_VAL } else { 0 })?;
        Ok(bt)
    }

    fn skip_name(&mut self) -> bool {
        self.skip();
        let mut k = self.i;
        while k < self.s.len() && (self.s[k].is_ascii_alphanumeric() || self.s[k] == b'_') {
            k += 1;
        }
        self.i = k;
        self.peek() == b','
    }

    // GL0 (loops): iterate(k, from, to, s, init, step[, stop]), as the rewriter reads it
    fn iter(&mut self) -> Res<Ty> {
        if self.where_ == Where::Count {
            return fail(msg!(wgsl::MSG_LOOPCOUNT));
        }
        if self.loopvar.is_some() || self.itk.is_some() {
            return fail(msg!(wgsl::MSG_LOOPNEST));
        }
        if self.p.nsum >= MAX_SUMS {
            return fail(msg!("too many loops (max ", MAX_SUMS, ")"));
        }
        if self.peek() != b'(' {
            return fail(msg!(wgsl::MSG_ITER));
        }
        let Some(close) = matching(self.s, self.i) else {
            return fail(msg!("iterate is missing ')'"));
        };
        let (kn, sn) = {
            let (np, parts) = split_top(self.s, self.i, close, 8);
            iter_check(self.d, &parts, np)?;
            (parts[0].to_ascii_lowercase(), parts[3].to_ascii_lowercase())
        };
        self.i += 1;
        if !self.skip_name() {
            return fail(msg!(wgsl::MSG_ITER));
        }
        self.i += 1;
        let saved = self.compare;
        let r = self.iter_parts(kn, sn);
        self.compare = saved;
        self.itk = None;
        self.its = None;
        r
    }

    fn iter_parts(&mut self, kn: Vec<u8>, sn: Vec<u8>) -> Res<Ty> {
        self.compare = false;
        // the bounds: an untyped one is an int; a float one is cut toward zero, as i32() does
        for _ in 0..2 {
            let m = self.mark();
            let tb = self.expr()?;
            self.no_cmp()?;
            if is_vec(tb) {
                return fail(msg!(wgsl::MSG_VECNUM));
            }
            if tb == Ty::U {
                self.settle(m, Ty::I)?;
            }
            if tb == Ty::F {
                self.emit(Op::CvFi, 0)?;
            }
            if self.peek() != b',' {
                return fail(msg!(wgsl::MSG_ITER));
            }
            self.i += 1;
        }
        if !self.skip_name() {
            return fail(msg!(wgsl::MSG_ITER));
        }
        self.i += 1;
        let mi = self.mark();
        let tinit = self.expr()?;
        self.no_cmp()?;
        let mut sty = tinit;
        if sty == Ty::U {
            sty = Ty::F;
            self.settle(mi, Ty::F)?;
        }
        if self.peek() != b',' {
            return fail(msg!(wgsl::MSG_ITER));
        }
        self.i += 1;
        let slot = self.p.nsum;
        self.p.nsum += 1;
        let nw = u16::from(vec_width(sty));
        let begin = self.p.n();
        self.emit(Op::ItBegin, u16_of(slot) | (nw << 4))?;
        self.itk = Some(kn);
        self.its = Some(sn);
        self.it_slot = slot;
        self.its_ty = sty;
        let ms = self.mark();
        let tstep = self.expr()?;
        self.no_cmp()?;
        iter_step_check(sty, tstep)?;
        if tstep == Ty::U {
            self.settle(ms, if sty == Ty::I { Ty::I } else { Ty::F })?;
        }
        self.emit(Op::ItUpd, u16_of(slot) | (nw << 4))?;
        let mut has_stop = false;
        if self.peek() == b',' {
            self.i += 1;
            has_stop = true;
            self.compare = true;
            let r = self.orexpr();
            self.compare = false;
            r?;
        }
        self.itk = None;
        self.its = None;
        if self.peek() != b')' {
            return fail(msg!("iterate is missing ')'"));
        }
        self.i += 1;
        self.p.flops += 1.0;
        let end = self.p.n();
        self.p.jump[begin] = u16_of(end);
        self.p.jump[end] = u16_of(begin);
        self.emit(Op::ItEnd, u16_of(slot) | (nw << 4) | if has_stop { 1u16 << 8 } else { 0 })?;
        Ok(sty)
    }

    fn call(&mut self, fname: &[u8]) -> Res<Ty> {
        let conv = match fname {
            b"int" => Some(Ty::I),
            b"float" => Some(Ty::F),
            _ => None,
        };
        let ctor = ctor_width(fname);
        let mut fun: Option<&Func> = None;
        if conv.is_none() && ctor == 0 {
            fun = FUNCS.iter().rfind(|f| f.name.as_bytes() == fname);
            if fun.is_none() {
                return fail(msg!("unknown name '", fname, "' (not a declared scalar, not a whitelisted function)"));
            }
        }
        let name: &[u8] = fun.map_or(fname, |f| f.name.as_bytes());
        if self.peek() != b'(' {
            return fail(msg!("function '", name, "' needs '('"));
        }
        self.i += 1;
        let start = self.mark();
        let mut args: Vec<Ty> = Vec::new();
        if self.peek() != b')' {
            loop {
                let r = self.expr()?;
                self.no_cmp()?;
                if args.len() == 4 {
                    return fail(msg!("function '", name, "' takes at most 4 arguments"));
                }
                args.push(r);
                if self.peek() == b',' {
                    self.i += 1;
                    continue;
                }
                break;
            }
        }
        if self.peek() != b')' {
            return fail(msg!("function '", name, "' is missing ')'"));
        }
        self.i += 1;
        if ctor == 0 {
            let arity = fun.map_or(1, |f| f.arity);
            if args.len() != usize::from(arity) {
                return fail(msg!("function '", name, "' takes ", arity, " argument(s), got ", args.len()));
            }
        }
        let plan = plan_call(name, fun, conv, ctor, &args)?;
        if let Some(st) = plan.settle {
            self.settle(start, st)?;
        }
        let n = f64::from(plan.n);
        let argc = u8::try_from(args.len()).unwrap_or(4);
        match plan.mode {
            CallMode::Conv => {
                let a0 = args.first().copied().unwrap_or(Ty::U);
                if conv == Some(Ty::I) && a0 == Ty::F {
                    self.emit(Op::CvFi, 0)?;
                }
                if conv == Some(Ty::F) && a0 == Ty::I {
                    self.emit(Op::CvIf, 0)?;
                }
            }
            CallMode::Scalar => {
                self.p.flops += 1.0;
                if let Some(f) = fun {
                    self.emit_t(f.op, plan.result)?;
                }
            }
            CallMode::Vmap => {
                self.p.flops += n;
                if let Some(f) = fun {
                    self.emit(Op::Vmap, vmap_arg(f.op, plan.n, argc, plan.mask))?;
                }
            }
            CallMode::Ctor => {}
            CallMode::Splat => self.emit(Op::Splat, u16::from(plan.n))?,
            other => {
                let op = match other {
                    CallMode::Vdot => Op::VDot,
                    CallMode::Vlen => Op::VLen,
                    CallMode::Vdist => Op::VDist,
                    CallMode::Vnorm => Op::VNorm,
                    CallMode::Vcross => Op::VCross,
                    _ => Op::VRefl,
                };
                self.p.flops += 2.0 * n;
                self.emit(op, u16::from(plan.n))?;
            }
        }
        Ok(plan.result)
    }
}

/// Compile one expression into `p`, read as `sink` asks. Answers (whether it used the group's names, whether an
/// atomic index is an int).
fn compile_into(
    p: &mut Program,
    text: &[u8],
    d: &Decl,
    where_: Where,
    in_loop: bool,
    stage_target: Option<usize>,
    sink: Sink,
) -> Res<(bool, bool)> {
    *p = Program::new();
    let mut ps = Parser::new(text, d, p, where_);
    ps.in_loop = in_loop;
    ps.stage_target = stage_target;
    let t = ps.expr()?;
    let c = ps.peek();
    if c != 0 {
        if matches!(c, b'<' | b'>' | b'=' | b'!') {
            return fail(wgsl::msg_cmp(c));
        }
        if let Some(w) = wgsl::logic_word_at(ps.s, ps.i) {
            return fail(wgsl::msg_logic(w));
        }
        if !wgsl::expr_char(c) {
            return fail(msg!("character '", wgsl::Ch(c), "' is not part of the elementwise language"));
        }
        return fail(msg!("unexpected '", wgsl::Ch(c), "' after the expression"));
    }
    let mut atom_idx_int = false;
    if sink == Sink::Body && d.out_w() > 1 {
        if t != vec_of(d.out_w()) {
            return fail(wgsl::msg_outv(&d.out_name, d.out_w()));
        }
    } else {
        if is_vec(t) {
            return fail(msg!(wgsl::MSG_VECNUM));
        }
        match sink {
            Sink::Body => {
                let want = if d.out_int { Ty::I } else { Ty::F };
                if t == Ty::U {
                    ps.settle(0, want)?;
                } else if t != want {
                    return if want == Ty::I {
                        fail(msg!("the output '@", d.out_name.clone(), "' holds ints; its value is a float: write int(...)"))
                    } else {
                        fail(msg!("the output '@", d.out_name.clone(), "' holds floats; its value is an int: write float(...)"))
                    };
                }
                // the kernel writes f32(value) into the f32 buffer
                if want == Ty::I {
                    ps.emit(Op::CvIf, 0)?;
                }
            }
            Sink::StageValue | Sink::AccValue => {
                if t == Ty::I {
                    return fail(msg!(if sink == Sink::StageValue { wgsl::MSG_SHI } else { wgsl::MSG_ACCI }));
                }
                if t == Ty::U {
                    ps.settle(0, Ty::F)?;
                }
            }
            Sink::StageIndex | Sink::Count => {
                if t == Ty::U {
                    ps.settle(0, Ty::F)?;
                }
                if t == Ty::I {
                    ps.emit(Op::CvIf, 0)?;
                }
            }
            Sink::AtomValue => {
                if t == Ty::F {
                    return fail(msg!(wgsl::MSG_ATOMF));
                }
                if t == Ty::U {
                    ps.settle(0, Ty::I)?;
                }
            }
            Sink::AtomIndex => {
                // an untyped index is an int; an int one keeps its own bits
                if t == Ty::U {
                    ps.settle(0, Ty::I)?;
                }
                atom_idx_int = t != Ty::F;
            }
            Sink::Guard => {}
        }
    }
    let used_group = ps.used_group;
    p.n_ins = d.ins.len();
    p.n_scalars = d.scalars.len();
    p.ready = true;
    Ok((used_group, atom_idx_int))
}

// ---- the state -----------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Default,
    None,
    Custom,
}

/// KP3: the group's description, compiled.
#[derive(Debug, Clone)]
struct Kp3 {
    on: bool,
    n_shared: usize,
    sizes: [usize; MAX_SHARED],
    kinds: Vec<ItemKind>,
    shared_of: Vec<usize>,
    ops: Vec<ReduceOp>,
    n_items: usize,
    loop_from: usize,
    has_tiles: bool,
    has_acc: bool,
    width_lit: usize,
    width_scalar: Option<usize>,
    depth_lit: usize,
    depth_scalar: Option<usize>,
    lines: Vec<u16>,
    body_line: u16,
    guard_line: u16,
    names: Vec<Vec<u8>>,
}

impl Kp3 {
    fn new() -> Kp3 {
        Kp3 {
            on: false,
            n_shared: 0,
            sizes: [0; MAX_SHARED],
            kinds: Vec::new(),
            shared_of: Vec::new(),
            ops: Vec::new(),
            n_items: 0,
            loop_from: 0,
            has_tiles: false,
            has_acc: false,
            width_lit: 0,
            width_scalar: None,
            depth_lit: 0,
            depth_scalar: None,
            lines: Vec::new(),
            body_line: 0,
            guard_line: 0,
            names: Vec::new(),
        }
    }
}

pub const SAN_RACE: usize = 0;
pub const SAN_DROPPED: usize = 1;
pub const SAN_PAST: usize = 2;
pub const SAN_UNWRITTEN: usize = 3;
pub const SAN_KINDS: usize = 4;
const NOBODY: u16 = 0xFFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SanWhere {
    Stage,
    Reduce,
    Accumulate,
    Body,
    Guard,
}

#[derive(Debug, Clone, Copy)]
struct SanFinding {
    count: f64,
    line: u16,
    where_: SanWhere,
    group: usize,
    a: usize,
    b: usize,
    slot: i64,
    arr: usize,
    same: bool,
}

impl SanFinding {
    const fn new() -> SanFinding {
        SanFinding { count: 0.0, line: 0, where_: SanWhere::Body, group: 0, a: 0, b: 0, slot: 0, arr: 0, same: true }
    }
}

/// One thread, as a program sees it.
#[derive(Debug, Clone, Copy)]
struct Thread {
    i: usize,
    n: usize,
    l: usize,
    g: usize,
    row: usize,
    col: usize,
    slice: usize,
    acc: f32,
    tile: f32,
}

impl Thread {
    fn at(i: usize, n: usize) -> Thread {
        Thread { i, n, l: 0, g: 0, row: 0, col: 0, slice: 0, acc: 0.0, tile: 0.0 }
    }
}

/// The programs of the description compiled last.
struct Programs {
    prog: Program,
    guard: Program,
    item_idx: Vec<Program>,
    item_val: Vec<Program>,
    count: Program,
    atom_idx: Program,
}

/// What a run reads and writes besides the programs.
struct Runtime {
    guard_kind: GuardKind,
    eval_flops: f64,
    kp3: Kp3,
    sh: Vec<Vec<f32>>,
    acc: Vec<f32>,
    tmp_ix: Vec<f32>,
    tmp_v: Vec<f32>,
    san: bool,
    san_f: [SanFinding; SAN_KINDS],
    san_written: Vec<Vec<bool>>,
    san_writer: Vec<u16>,
    san_line: u16,
    san_where: SanWhere,
    out_w: usize,
    in_w: [usize; MAX_VECS],
    atomic: bool,
    atom_size: usize,
    atom_op: AtomOp,
    atom: Vec<i32>,
    atom_idx_int: bool,
    last_bits: u32,
    depth: usize,
    /// the bridge's: the next stzenginegpuspeceval runs under the sanitizer
    sanitize_next: bool,
}

struct Interp {
    progs: Programs,
    rt: Runtime,
}

static INTERP: LazyLock<Mutex<Interp>> = LazyLock::new(|| {
    Mutex::new(Interp {
        progs: Programs {
            prog: Program::new(),
            guard: Program::new(),
            item_idx: vec![Program::new(); MAX_ITEMS],
            item_val: vec![Program::new(); MAX_ITEMS],
            count: Program::new(),
            atom_idx: Program::new(),
        },
        rt: Runtime {
            guard_kind: GuardKind::Default,
            eval_flops: 0.0,
            kp3: Kp3::new(),
            sh: vec![vec![0.0; MAX_SHARED_SIZE]; MAX_SHARED],
            acc: vec![0.0; GROUP],
            tmp_ix: vec![0.0; GROUP],
            tmp_v: vec![0.0; GROUP],
            san: false,
            san_f: [SanFinding::new(); SAN_KINDS],
            san_written: vec![vec![false; MAX_SHARED_SIZE]; MAX_SHARED],
            san_writer: vec![NOBODY; MAX_SHARED_SIZE],
            san_line: 0,
            san_where: SanWhere::Body,
            out_w: 1,
            in_w: [1; MAX_VECS],
            atomic: false,
            atom_size: 0,
            atom_op: AtomOp::Add,
            atom: vec![0; wgsl::MAX_ATOM],
            atom_idx_int: false,
            last_bits: 0,
            depth: 0,
            sanitize_next: false,
        },
    })
});

fn interp() -> MutexGuard<'static, Interp> {
    INTERP.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- compiling a spec ----------------------------------------------------------------------------------------------------

/// Compile a spec into the interpreter's program (one slot, this module), or refuse with the reason in the error slot.
pub fn spec_compile(text: &[u8]) -> Res<()> {
    let mut st = interp();
    compile_locked(&mut st, text)
}

fn compile_locked(st: &mut Interp, text: &[u8]) -> Res<()> {
    wgsl::clear_error();
    st.progs.prog = Program::new();
    st.rt.kp3 = Kp3::new();
    let d = wgsl::parse_decl(text)?;
    let mut used_group = false;
    let body_sink = if d.out_atomic { Sink::AtomValue } else { Sink::Body };
    let (g, _) = compile_into(&mut st.progs.prog, &d.rhs, &d, Where::Body, false, None, body_sink)?;
    used_group |= g;
    if d.out_atomic {
        let (g2, int) = compile_into(&mut st.progs.atom_idx, &d.atom_index, &d, Where::Body, false, None, Sink::AtomIndex)?;
        used_group |= g2;
        st.rt.atom_idx_int = int;
    }
    st.rt.atomic = d.out_atomic;
    st.rt.atom_size = d.out_size;
    st.rt.atom_op = d.atom_op.unwrap_or(AtomOp::Add);
    st.progs.prog.ready = false; // set again only when everything compiled
    // KP0: the guard
    st.progs.guard = Program::new();
    st.rt.guard_kind = GuardKind::Default;
    if let Some(g) = &d.guard {
        if g.as_slice() == b"none" {
            st.rt.guard_kind = GuardKind::None;
        } else {
            st.rt.guard_kind = GuardKind::Custom;
            if !cond_shape(g) {
                return fail(msg!(wgsl::MSG_COND));
            }
            let mut pg = Parser::new(g, &d, &mut st.progs.guard, Where::Guard);
            pg.compare = true;
            pg.orexpr()?;
            let c = pg.peek();
            if c != 0 {
                return fail(msg!("unexpected '", wgsl::Ch(c), "' after the guard"));
            }
            used_group |= pg.used_group;
            st.progs.guard.ready = true;
        }
    }
    // KP3: the schedule, the tiles count, the width
    if !d.tiles.is_empty() {
        compile_into(&mut st.progs.count, &d.tiles, &d, Where::Count, false, None, Sink::Count)?;
    }
    for (k, it) in d.items.iter().enumerate() {
        let inside = d.loop_from.is_some_and(|lf| k >= lf);
        st.rt.kp3.kinds.push(it.kind);
        st.rt.kp3.shared_of.push(it.shared);
        st.rt.kp3.ops.push(it.op);
        st.rt.kp3.lines.push(it.line);
        match it.kind {
            ItemKind::Stage => {
                compile_into(&mut st.progs.item_idx[k], &it.index, &d, Where::Stage, inside, Some(it.shared), Sink::StageIndex)?;
                compile_into(&mut st.progs.item_val[k], &it.value, &d, Where::Stage, inside, Some(it.shared), Sink::StageValue)?;
                st.progs.prog.flops += st.progs.item_idx[k].flops + st.progs.item_val[k].flops;
            }
            ItemKind::Accumulate => {
                compile_into(&mut st.progs.item_val[k], &it.value, &d, Where::Accumulate, inside, None, Sink::AccValue)?;
                st.progs.prog.flops += st.progs.item_val[k].flops;
            }
            ItemKind::Reduce => st.progs.prog.flops += 1.0,
        }
    }
    let kp3 = &mut st.rt.kp3;
    kp3.n_items = d.items.len();
    kp3.loop_from = d.loop_from.unwrap_or(d.items.len());
    kp3.has_tiles = !d.tiles.is_empty();
    kp3.has_acc = d.has_acc;
    kp3.n_shared = d.shared.len();
    for (s, size) in d.shared_size.iter().enumerate() {
        kp3.sizes[s] = *size;
    }
    kp3.names = d.shared.clone();
    kp3.body_line = d.body_line;
    kp3.guard_line = d.guard_line;
    if !d.width.is_empty() {
        if let Some(v) = parse_size(&d.width) {
            kp3.width_lit = v;
        } else {
            let lowered = lower_into(&d.width).unwrap_or_default();
            kp3.width_scalar = name_in(&d.scalars, &lowered);
        }
    }
    if !d.depth.is_empty() {
        if let Some(v) = parse_size(&d.depth) {
            kp3.depth_lit = v;
        } else {
            let lowered = lower_into(&d.depth).unwrap_or_default();
            kp3.depth_scalar = name_in(&d.scalars, &lowered);
        }
    }
    kp3.on = !d.shared.is_empty() || !d.items.is_empty() || !d.width.is_empty() || used_group;
    st.rt.out_w = usize::from(d.out_w());
    st.rt.in_w = [1; MAX_VECS];
    for (k, w) in d.in_w.iter().enumerate() {
        st.rt.in_w[k] = usize::from(*w);
    }
    st.progs.prog.ready = true;
    Ok(())
}

// ---- running a program -----------------------------------------------------------------------------------------------------

fn round_even(x: f32) -> f32 {
    let t = x.trunc();
    let frac = x - t;
    if frac == 0.5 || frac == -0.5 {
        // a tie: to the even neighbour
        return if t % 2.0 == 0.0 { t } else { t + if x > 0.0 { 1.0 } else { -1.0 } };
    }
    x.round()
}

fn wgsl_mod(x: f32, y: f32) -> f32 {
    x - y * (x / y).trunc()
}

/// WGSL's i32(x) for an index: toward zero; out of i32's range, or below 0, is no index.
fn to_index(x: f32) -> Option<usize> {
    if !(x > -2_147_483_648.0 && x < 2_147_483_648.0) {
        return None;
    }
    let k = cut_i32(f64::from(x.trunc()), "index").ok()?;
    usize::try_from(k).ok()
}

/// WGSL's i32(f32): toward zero, saturating at the largest f32 below 2^31; NaN is the most negative int.
fn to_i32(x: f32) -> i32 {
    if x.is_nan() {
        return i32::MIN;
    }
    if x >= 2_147_483_520.0 {
        return 2_147_483_520;
    }
    if x <= -2_147_483_648.0 {
        return i32::MIN;
    }
    cut_i32(f64::from(x.trunc()), "int").unwrap_or(0)
}

fn i_div(a: i32, b: i32) -> i32 {
    if b == 0 || (a == i32::MIN && b == -1) {
        return a;
    }
    a / b
}

fn i_rem(a: i32, b: i32) -> i32 {
    if b == 0 || (a == i32::MIN && b == -1) {
        return 0;
    }
    a % b
}

fn i_index(x: i32) -> Option<usize> {
    usize::try_from(x).ok()
}

/// The f32 meaning of an op on up to three operands, for a number and for every component of a vector.
fn apply_f(op: Op, x: f32, y: f32, z: f32) -> f32 {
    match op {
        Op::Add => x + y,
        Op::Sub => x - y,
        Op::Mul => x * y,
        Op::Div => x / y,
        Op::Mod => wgsl_mod(x, y),
        Op::Neg => -x,
        Op::FMin => x.min(y),
        Op::FMax => x.max(y),
        Op::FPow => x.zpow(y),
        Op::FStep => {
            if y < x {
                0.0
            } else {
                1.0
            }
        }
        Op::FAtan2 => x.zatan2(y),
        Op::FDistance => (x - y).abs(),
        Op::FClamp => x.max(y).min(z),
        Op::FMix => x * (1.0 - z) + y * z,
        Op::FSmoothstep => {
            let t = ((z - x) / (y - x)).max(0.0).min(1.0);
            t * t * (3.0 - 2.0 * t)
        }
        Op::FAbs | Op::FLength => x.abs(),
        Op::FSqrt => x.sqrt(),
        Op::FExp => x.zexp(),
        Op::FLog => x.zln(),
        Op::FSin => x.zsin(),
        Op::FCos => x.zcos(),
        Op::FTan => x.ztan(),
        Op::FFloor => x.floor(),
        Op::FCeil => x.ceil(),
        Op::FSign => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                x
            }
        }
        Op::FFract => x - x.floor(),
        Op::FRound => round_even(x),
        Op::FAsin => x.zasin(),
        Op::FAcos => x.zacos(),
        Op::FInversesqrt => 1.0 / x.sqrt(),
        Op::FTanh => x.ztanh(),
        _ => f32::NAN,
    }
}

/// The ops in their numbering, for vmap's argument.
const OPS: [Op; 100] = [
    Op::KConst, Op::KIn, Op::KScalar, Op::Neg, Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Mod, Op::KIndex, Op::KN, Op::KVar,
    Op::Rd, Op::SumBegin, Op::SumEnd, Op::CLt, Op::CLe, Op::CGt, Op::CGe, Op::CEq, Op::CNe, Op::LAnd, Op::LOr,
    Op::KLocal, Op::KGroup, Op::KLx, Op::KLy, Op::KRow, Op::KCol, Op::KSlice, Op::KAcc, Op::KTile, Op::ShRd, Op::FAbs,
    Op::FMin, Op::FMax, Op::FSqrt, Op::FExp, Op::FLog, Op::FSin, Op::FCos, Op::FTan, Op::FFloor, Op::FCeil, Op::FPow,
    Op::FClamp, Op::FSign, Op::FFract, Op::FRound, Op::FMix, Op::FSmoothstep, Op::FStep, Op::FAtan2, Op::FAsin,
    Op::FAcos, Op::FInversesqrt, Op::FLength, Op::FDistance, Op::FTanh, Op::WIf, Op::WElse, Op::IAdd, Op::ISub,
    Op::IMul, Op::IDiv, Op::IMod, Op::INeg, Op::IMin, Op::IMax, Op::IAbs, Op::IClamp, Op::ISign, Op::IcLt, Op::IcLe,
    Op::IcGt, Op::IcGe, Op::IcEq, Op::IcNe, Op::CvFi, Op::CvIf, Op::FDot, Op::FCross, Op::FNormalize, Op::FReflect,
    Op::Splat, Op::Swz, Op::Vmap, Op::VDot, Op::VLen, Op::VDist, Op::VNorm, Op::VCross, Op::VRefl, Op::KInv, Op::Rdv,
    Op::ItBegin, Op::ItUpd, Op::ItEnd, Op::ItK, Op::ItS,
];

#[derive(Debug, Clone, Copy, Default)]
struct Frame {
    v: f32,
    to: f32,
    acc: u32,
    ki: i32,
    left: i32,
    st: [u32; 4],
}

/// An input's floats, by index, as the host handed them; a length past the slice reads 0.
fn input_at(ins: &[&[f32]], which: usize, ix: usize) -> f32 {
    ins.get(which).and_then(|s| s.get(ix)).copied().unwrap_or(0.0)
}

fn len_of(lens: &[f64], which: usize) -> usize {
    lens.get(which).and_then(|&l| cut_usize(l, "length").ok()).unwrap_or(0)
}

impl Runtime {
    fn san_note(&mut self, kind: usize, f: SanFinding) {
        let cur = &mut self.san_f[kind];
        if cur.count == 0.0 {
            *cur = f;
            cur.count = 1.0;
        } else {
            cur.count += 1.0;
            if kind == SAN_RACE && !f.same {
                cur.same = false;
            }
        }
    }

    fn slot_of(raw: f32) -> i64 {
        if !raw.is_nan() && raw.abs() < 1e15 {
            i64::try_from(cut_i32(f64::from(raw.trunc()), "slot").map(i64::from).unwrap_or_else(|_| {
                // past i32 but below 1e15: the f64 cut toward zero
                stz_gpunum::cut_i64(f64::from(raw.trunc()), "slot").unwrap_or(-1)
            }))
            .unwrap_or(-1)
        } else {
            -1
        }
    }

    fn san_slot(&mut self, th: &Thread, which: usize, raw: f32) {
        let ix = to_index(raw);
        let size = self.kp3.sizes[which];
        match ix {
            Some(x) if x < size => {
                if !self.san_written[which][x] {
                    let f = SanFinding {
                        line: self.san_line,
                        where_: self.san_where,
                        group: th.g,
                        a: th.l,
                        slot: i64::try_from(x).unwrap_or(-1),
                        arr: which,
                        ..SanFinding::new()
                    };
                    self.san_note(SAN_UNWRITTEN, f);
                }
            }
            _ => {
                let f = SanFinding {
                    line: self.san_line,
                    where_: self.san_where,
                    group: th.g,
                    a: th.l,
                    slot: Self::slot_of(raw),
                    arr: which,
                    ..SanFinding::new()
                };
                self.san_note(SAN_PAST, f);
            }
        }
    }

    /// Run one program over thread `th`. The value, or None on a stack fault; the operations it ran are added to the
    /// eval count. `res` takes a vector body's components.
    fn run(&mut self, p: &Program, th: &Thread, ins: &[&[f32]], lens: &[f64], scalars: &[f32], res: Option<&mut [f32]>) -> Option<f32> {
        let i = th.i;
        let n = th.n;
        let mut st: Vec<u32> = Vec::with_capacity(16);
        let mut frames = [Frame::default(); MAX_SUMS];
        let mut ops: f64 = 0.0;
        let mut k: usize = 0;
        while k < p.n() {
            let mut next = k + 1;
            let arg = p.args[k];
            let int = arg & INT_VAL != 0;
            let a = usize::from(arg & ARG_MASK);
            match p.ops[k] {
                Op::KConst => st.push(p.consts.get(usize::from(arg)).copied().unwrap_or(0)),
                Op::KIn => {
                    // bounded: a host that hands an input shorter than n reads 0, never past it
                    let x = if i < len_of(lens, a) { input_at(ins, a, i) } else { 0.0 };
                    st.push(if int { ib(to_i32(x)) } else { fb(x) });
                }
                Op::KScalar => {
                    let x = scalars.get(a).copied().unwrap_or(0.0);
                    st.push(if int { ib(to_i32(x)) } else { fb(x) });
                }
                Op::KVar | Op::KTile => {
                    let x = if p.ops[k] == Op::KVar { frames.get(a).map_or(0.0, |f| f.v) } else { th.tile };
                    st.push(if int { ib(to_i32(x)) } else { fb(x) });
                }
                Op::KIndex | Op::KN | Op::KLocal | Op::KGroup | Op::KLx | Op::KLy | Op::KRow | Op::KCol | Op::KSlice => {
                    let w: usize = match p.ops[k] {
                        Op::KIndex => i,
                        Op::KN => n,
                        Op::KLocal => th.l,
                        Op::KGroup => th.g,
                        Op::KLx => th.l % TILE,
                        Op::KLy => th.l / TILE,
                        Op::KRow => th.row,
                        Op::KCol => th.col,
                        _ => th.slice,
                    };
                    let low = u32::try_from(w & 0xFFFF_FFFF).unwrap_or(0);
                    st.push(if int { low } else { fb(f32_of_usize(w)) });
                }
                Op::KAcc => st.push(fb(th.acc)),
                Op::ShRd => {
                    let top = *st.last()?;
                    let which = a;
                    let ixo = if arg & INT_IDX != 0 { i_index(iv(top)) } else { to_index(fv(top)) };
                    if self.san {
                        let raw = if arg & INT_IDX != 0 { f32_of_i32(iv(top)) } else { fv(top) };
                        self.san_slot(th, which, raw);
                    }
                    let v = match ixo {
                        Some(ix) if ix < self.kp3.sizes[which] => self.sh[which][ix],
                        _ => 0.0,
                    };
                    *st.last_mut()? = fb(v);
                    ops += 1.0;
                }
                Op::Rd => {
                    let top = *st.last()?;
                    let len = len_of(lens, a);
                    let ixo = if arg & INT_IDX != 0 { i_index(iv(top)) } else { to_index(fv(top)) };
                    let x = match ixo {
                        Some(ix) if ix < len => input_at(ins, a, ix),
                        _ => 0.0,
                    };
                    *st.last_mut()? = if int { ib(to_i32(x)) } else { fb(x) };
                    ops += 1.0;
                }
                Op::SumBegin => {
                    if st.len() < 2 {
                        return None;
                    }
                    let to = fv(st.pop()?).trunc();
                    let from = fv(st.pop()?).trunc();
                    let f = frames.get_mut(a)?;
                    *f = Frame { v: from, to, ..Frame::default() };
                    if !(f.v < f.to) {
                        // an empty range: the sum is 0, skip to after sum_end
                        st.push(0);
                        next = usize::from(p.jump[k]) + 1;
                    }
                }
                Op::SumEnd => {
                    let x = st.pop()?;
                    let f = frames.get_mut(a)?;
                    f.acc = if int { ib(iv(f.acc).wrapping_add(iv(x))) } else { fb(fv(f.acc) + fv(x)) };
                    let before = f.v;
                    f.v += 1.0;
                    ops += 1.0;
                    // a counter that can no longer grow (from 2^24 up) ends the sum, where the Zig loops forever
                    if f.v < f.to && f.v != before {
                        next = usize::from(p.jump[k]) + 1;
                    } else {
                        st.push(f.acc);
                    }
                }
                Op::ItBegin => {
                    let slot = usize::from(arg & 0xF);
                    let nw = usize::from((arg >> 4) & 7);
                    if st.len() < nw + 2 {
                        return None;
                    }
                    let base = st.len() - nw;
                    let f = frames.get_mut(slot)?;
                    for q in 0..nw {
                        f.st[q] = st[base + q];
                    }
                    st.truncate(base);
                    let to_i = iv(st.pop()?);
                    let from_i = iv(st.pop()?);
                    let trips = to_i.wrapping_sub(from_i).clamp(0, i32::try_from(LOOP_CAP).unwrap_or(4096));
                    f.ki = from_i;
                    f.left = trips;
                    if trips == 0 {
                        st.extend_from_slice(&f.st[..nw]);
                        next = usize::from(p.jump[k]) + 1;
                    }
                }
                Op::ItUpd => {
                    let slot = usize::from(arg & 0xF);
                    let nw = usize::from((arg >> 4) & 7);
                    if st.len() < nw {
                        return None;
                    }
                    let base = st.len() - nw;
                    let f = frames.get_mut(slot)?;
                    for q in 0..nw {
                        f.st[q] = st[base + q];
                    }
                    st.truncate(base);
                    ops += 1.0;
                }
                Op::ItEnd => {
                    let slot = usize::from(arg & 0xF);
                    let nw = usize::from((arg >> 4) & 7);
                    let mut stop_now = false;
                    if (arg >> 8) & 1 != 0 {
                        stop_now = fv(st.pop()?) != 0.0;
                    }
                    let f = frames.get_mut(slot)?;
                    f.left -= 1;
                    ops += 1.0;
                    if stop_now || f.left <= 0 {
                        st.extend_from_slice(&f.st[..nw]);
                    } else {
                        f.ki = f.ki.wrapping_add(1);
                        next = usize::from(p.jump[k]) + 1;
                    }
                }
                Op::ItK => {
                    let kv = frames.get(usize::from(arg & 0xF)).map_or(0, |f| f.ki);
                    st.push(if int { ib(kv) } else { fb(f32_of_i32(kv)) });
                }
                Op::ItS => {
                    let slot = usize::from(arg & 0xF);
                    let nw = usize::from((arg >> 4) & 7);
                    let f = frames.get(slot)?;
                    st.extend_from_slice(&f.st[..nw]);
                }
                Op::WIf => {
                    if fv(st.pop()?) == 0.0 {
                        next = usize::from(p.jump[k]);
                    }
                    ops += 1.0;
                }
                Op::WElse => next = usize::from(p.jump[k]),
                Op::KInv | Op::Rdv => {
                    let which = usize::from(arg & 0x0F);
                    let wd = usize::from((arg >> 8) & 7).max(1);
                    let mut e: Option<usize> = Some(i);
                    if p.ops[k] == Op::KInv && i >= len_of(lens, which) / wd {
                        e = None; // bounded, as k_in
                    }
                    if p.ops[k] == Op::Rdv {
                        let top = st.pop()?;
                        e = if arg & INT_IDX != 0 { i_index(iv(top)) } else { to_index(fv(top)) };
                        let len = len_of(lens, which) / wd;
                        if e.is_some_and(|ex| ex >= len) {
                            e = None;
                        }
                        ops += 1.0;
                    }
                    for j2 in 0..wd {
                        st.push(match e {
                            Some(ex) => fb(input_at(ins, which, ex * wd + j2)),
                            None => 0,
                        });
                    }
                }
                Op::Neg => {
                    let x = st.last_mut()?;
                    *x = fb(-fv(*x));
                    ops += 1.0;
                }
                Op::INeg | Op::IAbs | Op::ISign | Op::CvFi | Op::CvIf => {
                    let op = p.ops[k];
                    let x = st.last_mut()?;
                    *x = match op {
                        Op::INeg => ib(0i32.wrapping_sub(iv(*x))),
                        Op::IAbs => ib(if iv(*x) < 0 { 0i32.wrapping_sub(iv(*x)) } else { iv(*x) }),
                        Op::ISign => ib(iv(*x).signum()),
                        Op::CvFi => ib(to_i32(fv(*x))),
                        _ => fb(f32_of_i32(iv(*x))),
                    };
                    ops += 1.0;
                }
                Op::IAdd
                | Op::ISub
                | Op::IMul
                | Op::IDiv
                | Op::IMod
                | Op::IMin
                | Op::IMax
                | Op::IcLt
                | Op::IcLe
                | Op::IcGt
                | Op::IcGe
                | Op::IcEq
                | Op::IcNe => {
                    let b2 = iv(st.pop()?);
                    let a2 = iv(*st.last()?);
                    let t = |c: bool| fb(if c { 1.0 } else { 0.0 });
                    *st.last_mut()? = match p.ops[k] {
                        Op::IAdd => ib(a2.wrapping_add(b2)),
                        Op::ISub => ib(a2.wrapping_sub(b2)),
                        Op::IMul => ib(a2.wrapping_mul(b2)),
                        Op::IDiv => ib(i_div(a2, b2)),
                        Op::IMod => ib(i_rem(a2, b2)),
                        Op::IMin => ib(a2.min(b2)),
                        Op::IMax => ib(a2.max(b2)),
                        Op::IcLt => t(a2 < b2),
                        Op::IcLe => t(a2 <= b2),
                        Op::IcGt => t(a2 > b2),
                        Op::IcGe => t(a2 >= b2),
                        Op::IcEq => t(a2 == b2),
                        _ => t(a2 != b2),
                    };
                    ops += 1.0;
                }
                Op::IClamp => {
                    if st.len() < 3 {
                        return None;
                    }
                    let c = iv(st.pop()?);
                    let b = iv(st.pop()?);
                    let x = st.last_mut()?;
                    *x = ib(iv(*x).max(b).min(c));
                    ops += 1.0;
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Mod
                | Op::FMin
                | Op::FMax
                | Op::FPow
                | Op::FStep
                | Op::FAtan2
                | Op::FDistance
                | Op::CLt
                | Op::CLe
                | Op::CGt
                | Op::CGe
                | Op::CEq
                | Op::CNe
                | Op::LAnd
                | Op::LOr => {
                    let b2 = fv(st.pop()?);
                    let a2 = fv(*st.last()?);
                    let t = |c: bool| if c { 1.0 } else { 0.0 };
                    let r = match p.ops[k] {
                        Op::CLt => t(a2 < b2),
                        Op::CLe => t(a2 <= b2),
                        Op::CGt => t(a2 > b2),
                        Op::CGe => t(a2 >= b2),
                        Op::CEq => t(a2 == b2),
                        Op::CNe => t(a2 != b2),
                        Op::LAnd => t(a2 != 0.0 && b2 != 0.0),
                        Op::LOr => t(a2 != 0.0 || b2 != 0.0),
                        op => apply_f(op, a2, b2, 0.0),
                    };
                    *st.last_mut()? = fb(r);
                    ops += 1.0;
                }
                Op::FClamp | Op::FMix | Op::FSmoothstep => {
                    if st.len() < 3 {
                        return None;
                    }
                    let z = fv(st.pop()?);
                    let y = fv(st.pop()?);
                    let x = st.last_mut()?;
                    *x = fb(apply_f(p.ops[k], fv(*x), y, z));
                    ops += 1.0;
                }
                // GL0 (vectors): a vecN is N slots in a row
                Op::Splat => {
                    let nv = usize::from(arg);
                    let x = *st.last()?;
                    for _ in 1..nv {
                        st.push(x);
                    }
                }
                Op::Swz => {
                    let nv = usize::from(arg & 3) + 2;
                    let m = usize::from((arg >> 2) & 3) + 1;
                    if st.len() < nv {
                        return None;
                    }
                    let base = st.len() - nv;
                    let tmp: Vec<u32> = st[base..].to_vec();
                    st.truncate(base);
                    for q in 0..m {
                        st.push(tmp[usize::from((arg >> (4 + 2 * q)) & 3)]);
                    }
                }
                Op::Vmap => {
                    let opf = OPS.get(usize::from(arg & 0x7F)).copied().unwrap_or(Op::KConst);
                    let nv = usize::from((arg >> 7) & 3) + 1;
                    let ar = usize::from((arg >> 9) & 3) + 1;
                    let mask = (arg >> 11) & 7;
                    let spread = |q: usize| mask & (1u16 << q) != 0;
                    let need: usize = (0..ar).map(|q| if spread(q) { 1 } else { nv }).sum();
                    if st.len() < need {
                        return None;
                    }
                    let mut base = st.len() - need;
                    let mut from = [0usize; 3];
                    for (q, f) in from.iter_mut().enumerate().take(ar) {
                        *f = base;
                        base += if spread(q) { 1 } else { nv };
                    }
                    let mut vres = [0f32; 4];
                    for (j2, v) in vres.iter_mut().enumerate().take(nv) {
                        let mut xs = [0f32; 3];
                        for q in 0..ar {
                            xs[q] = fv(st[from[q] + if spread(q) { 0 } else { j2 }]);
                        }
                        *v = apply_f(opf, xs[0], xs[1], xs[2]);
                    }
                    let keep = st.len() - need;
                    st.truncate(keep);
                    st.extend(vres[..nv].iter().map(|v| fb(*v)));
                    ops += f64_of_usize(nv);
                }
                Op::VDot | Op::VDist | Op::VRefl => {
                    let nv = usize::from(arg);
                    if st.len() < 2 * nv {
                        return None;
                    }
                    let a0 = st.len() - 2 * nv;
                    let b0 = st.len() - nv;
                    let mut acc: f32 = 0.0;
                    for j2 in 0..nv {
                        let x = fv(st[a0 + j2]);
                        let y = fv(st[b0 + j2]);
                        acc += if p.ops[k] == Op::VDist { (x - y) * (x - y) } else { x * y };
                    }
                    if p.ops[k] == Op::VRefl {
                        // reflect(e1, e2) = e1 - 2 * dot(e2, e1) * e2
                        for j2 in 0..nv {
                            st[a0 + j2] = fb(fv(st[a0 + j2]) - 2.0 * acc * fv(st[b0 + j2]));
                        }
                        st.truncate(b0);
                    } else {
                        st[a0] = fb(if p.ops[k] == Op::VDist { acc.sqrt() } else { acc });
                        st.truncate(a0 + 1);
                    }
                    ops += f64_of_usize(2 * nv);
                }
                Op::VLen | Op::VNorm => {
                    let nv = usize::from(arg);
                    if st.len() < nv {
                        return None;
                    }
                    let a0 = st.len() - nv;
                    let mut acc: f32 = 0.0;
                    for j2 in 0..nv {
                        acc += fv(st[a0 + j2]) * fv(st[a0 + j2]);
                    }
                    let len = acc.sqrt();
                    if p.ops[k] == Op::VNorm {
                        for j2 in 0..nv {
                            st[a0 + j2] = fb(fv(st[a0 + j2]) / len);
                        }
                    } else {
                        st[a0] = fb(len);
                        st.truncate(a0 + 1);
                    }
                    ops += f64_of_usize(2 * nv);
                }
                Op::VCross => {
                    if st.len() < 6 {
                        return None;
                    }
                    let a0 = st.len() - 6;
                    let v: Vec<f32> = st[a0..].iter().map(|x| fv(*x)).collect();
                    let (ax, ay, az, bx, by, bz) = (v[0], v[1], v[2], v[3], v[4], v[5]);
                    st[a0] = fb(ay * bz - az * by);
                    st[a0 + 1] = fb(az * bx - ax * bz);
                    st[a0 + 2] = fb(ax * by - ay * bx);
                    st.truncate(a0 + 3);
                    ops += 6.0;
                }
                op => {
                    let x = st.last_mut()?;
                    *x = fb(apply_f(op, fv(*x), 0.0, 0.0));
                    ops += 1.0;
                }
            }
            k = next;
        }
        if let Some(&last) = st.last() {
            self.last_bits = last; // GL0 (atomics): an int result's own bits
        }
        if let Some(r) = res {
            // GL0 (typed buffers): a vecN body leaves its N components
            if st.len() != r.len() {
                return None;
            }
            for (x, s) in r.iter_mut().zip(&st) {
                *x = fv(*s);
            }
            self.eval_flops += ops;
            return r.first().copied();
        }
        if st.len() != 1 {
            return None;
        }
        self.eval_flops += ops;
        Some(fv(st[0]))
    }

    fn unwritten(&self, out: &mut [f32], i: usize) {
        if self.atomic {
            return; // a refused thread adds nothing
        }
        for j in 0..self.out_w {
            if let Some(x) = out.get_mut(self.out_w * i + j) {
                *x = f32::NAN;
            }
        }
    }
}

fn atom_identity(op: AtomOp) -> i32 {
    match op {
        AtomOp::Add => 0,
        AtomOp::Max => i32::MIN,
        AtomOp::Min => i32::MAX,
    }
}

/// Element i's value written at out[W*i ..], W the output's floats per element.
fn run_body(progs: &Programs, rt: &mut Runtime, t: &Thread, ins: &[&[f32]], lens: &[f64], scalars: &[f32], out: &mut [f32]) -> bool {
    if rt.atomic {
        // the index as WGSL's i32() reads it, the value's own bits; add, max and min on ints are the same in any order
        let Some(fk) = rt.run(&progs.atom_idx, t, ins, lens, scalars, None) else {
            return false;
        };
        let k = if rt.atom_idx_int { iv(rt.last_bits) } else { to_i32(fk) };
        if rt.run(&progs.prog, t, ins, lens, scalars, None).is_none() {
            return false;
        }
        let v = iv(rt.last_bits);
        if let Ok(ku) = usize::try_from(k) {
            if ku < rt.atom_size {
                let op = rt.atom_op;
                let c = &mut rt.atom[ku];
                *c = match op {
                    AtomOp::Add => c.wrapping_add(v),
                    AtomOp::Max => (*c).max(v),
                    AtomOp::Min => (*c).min(v),
                };
            }
        }
        return true;
    }
    let w = rt.out_w;
    let i = t.i;
    if w == 1 {
        let Some(v) = rt.run(&progs.prog, t, ins, lens, scalars, None) else {
            return false;
        };
        if let Some(x) = out.get_mut(i) {
            *x = v;
        }
        return true;
    }
    let mut tmp = vec![0f32; w];
    if rt.run(&progs.prog, t, ins, lens, scalars, Some(&mut tmp)).is_none() {
        return false;
    }
    for (j, v) in tmp.iter().enumerate() {
        if let Some(x) = out.get_mut(w * i + j) {
            *x = *v;
        }
    }
    true
}

/// The thread at local index l of group g: its element, and in a width kernel its row and column.
fn thread_at(rt: &Runtime, g: usize, l: usize, n: usize, width: usize) -> Thread {
    let mut t = Thread::at(g * GROUP + l, n);
    t.l = l;
    t.g = g;
    if width == 0 {
        return t;
    }
    let tpr = width / TILE;
    if rt.depth > 1 {
        let per = n / rt.depth;
        let tps = (per / GROUP).max(1);
        let slice = g / tps;
        let gs = g % tps;
        let row = (gs / tpr) * TILE + l / TILE;
        let col = (gs % tpr) * TILE + l % TILE;
        t.i = slice * per + row * width + col;
        t.row = row;
        t.col = col;
        t.slice = slice;
        return t;
    }
    let row = (g / tpr) * TILE + l / TILE;
    let col = (g % tpr) * TILE + l % TILE;
    t.i = row * width + col;
    t.row = row;
    t.col = col;
    t
}

#[allow(clippy::too_many_arguments)]
fn run_item(progs: &Programs, rt: &mut Runtime, k: usize, g: usize, n: usize, width: usize, tile: f32, ins: &[&[f32]], lens: &[f64], scalars: &[f32]) -> bool {
    match rt.kp3.kinds[k] {
        ItemKind::Stage => {
            // every thread computes its slot and value from the state BEFORE the stage, then all write
            rt.san_line = rt.kp3.lines[k];
            rt.san_where = SanWhere::Stage;
            for l in 0..GROUP {
                let mut t = thread_at(rt, g, l, n, width);
                t.acc = rt.acc[l];
                t.tile = tile;
                let Some(ix) = rt.run(&progs.item_idx[k], &t, ins, lens, scalars, None) else {
                    return false;
                };
                rt.tmp_ix[l] = ix;
                let Some(v) = rt.run(&progs.item_val[k], &t, ins, lens, scalars, None) else {
                    return false;
                };
                rt.tmp_v[l] = v;
            }
            let s = rt.kp3.shared_of[k];
            let size = rt.kp3.sizes[s];
            if rt.san {
                for w in rt.san_writer.iter_mut().take(size) {
                    *w = NOBODY;
                }
            }
            for l in 0..GROUP {
                if let Some(ix) = to_index(rt.tmp_ix[l]) {
                    if ix < size {
                        rt.sh[s][ix] = rt.tmp_v[l];
                        if rt.san {
                            let prev = rt.san_writer[ix];
                            if prev != NOBODY {
                                let same = rt.tmp_v[usize::from(prev)] == rt.tmp_v[l];
                                let f = SanFinding {
                                    line: rt.kp3.lines[k],
                                    where_: SanWhere::Stage,
                                    group: g,
                                    a: usize::from(prev),
                                    b: l,
                                    slot: i64::try_from(ix).unwrap_or(-1),
                                    arr: s,
                                    same,
                                    ..SanFinding::new()
                                };
                                rt.san_note(SAN_RACE, f);
                            }
                            rt.san_writer[ix] = u16_of(l);
                            rt.san_written[s][ix] = true;
                        }
                        continue;
                    }
                }
                if rt.san {
                    let f = SanFinding {
                        line: rt.kp3.lines[k],
                        where_: SanWhere::Stage,
                        group: g,
                        a: l,
                        slot: Runtime::slot_of(rt.tmp_ix[l]),
                        arr: s,
                        ..SanFinding::new()
                    };
                    rt.san_note(SAN_DROPPED, f);
                }
            }
        }
        ItemKind::Reduce => {
            let s = rt.kp3.shared_of[k];
            let size = rt.kp3.sizes[s];
            if rt.san && rt.kp3.ops[k] != ReduceOp::Sum {
                // a max or a min over a slot no stage wrote counts its zero
                for ix in 0..size {
                    if !rt.san_written[s][ix] {
                        let f = SanFinding {
                            line: rt.kp3.lines[k],
                            where_: SanWhere::Reduce,
                            group: g,
                            a: if ix < GROUP { ix } else { 0 },
                            slot: i64::try_from(ix).unwrap_or(-1),
                            arr: s,
                            ..SanFinding::new()
                        };
                        rt.san_note(SAN_UNWRITTEN, f);
                    }
                }
            }
            let mut half = size / 2;
            while half > 0 {
                for l in 0..half {
                    let a = rt.sh[s][l];
                    let b = rt.sh[s][l + half];
                    rt.sh[s][l] = match rt.kp3.ops[k] {
                        ReduceOp::Sum => a + b,
                        ReduceOp::Max => a.max(b),
                        ReduceOp::Min => a.min(b),
                    };
                    rt.eval_flops += 1.0;
                }
                half /= 2;
            }
        }
        ItemKind::Accumulate => {
            rt.san_line = rt.kp3.lines[k];
            rt.san_where = SanWhere::Accumulate;
            for l in 0..GROUP {
                let mut t = thread_at(rt, g, l, n, width);
                t.acc = rt.acc[l];
                t.tile = tile;
                let Some(v) = rt.run(&progs.item_val[k], &t, ins, lens, scalars, None) else {
                    return false;
                };
                rt.tmp_v[l] = v;
            }
            for l in 0..GROUP {
                rt.acc[l] = rt.tmp_v[l];
            }
        }
    }
    true
}

/// KP3: evaluate a spec that uses the group, one group at a time.
fn eval_groups(progs: &Programs, rt: &mut Runtime, ins: &[&[f32]], lens: &[f64], scalars: &[f32], n: usize, out: &mut [f32], mut mask: Option<&mut [u8]>) -> Res<()> {
    let mut width = rt.kp3.width_lit;
    if let Some(si) = rt.kp3.width_scalar {
        let v = scalars.get(si).copied().unwrap_or(0.0);
        if !(v > 0.0 && v < 1_048_576.0) || v.trunc() != v {
            return fail(msg!("the width scalar must be a whole number above 0"));
        }
        width = cut_usize(f64::from(v), "width").unwrap_or(0);
    }
    if width != 0 {
        if width % TILE != 0 {
            return fail(msg!("width ", width, " is not a multiple of ", TILE));
        }
        if n % (TILE * width) != 0 {
            return fail(msg!(n, " elements are not whole 16-row tiles of width ", width));
        }
    }
    rt.depth = rt.kp3.depth_lit;
    if let Some(si) = rt.kp3.depth_scalar {
        let v = scalars.get(si).copied().unwrap_or(0.0);
        if !(v > 0.0 && v < 1_048_576.0) || v.trunc() != v {
            return fail(msg!("the depth scalar must be a whole number above 0"));
        }
        rt.depth = cut_usize(f64::from(v), "depth").unwrap_or(0);
    }
    if rt.depth > 1 && n % (TILE * width * rt.depth) != 0 {
        return fail(msg!(n, " elements are not ", rt.depth, " whole slices of 16-row tiles of width ", width));
    }
    let groups = n.div_ceil(GROUP);
    for g in 0..groups {
        for s in 0..rt.kp3.n_shared {
            let size = rt.kp3.sizes[s];
            rt.sh[s][..size].fill(0.0); // WGSL zero-initialises workgroup memory
            if rt.san {
                rt.san_written[s][..size].fill(false);
            }
        }
        rt.acc.fill(0.0);
        for k in 0..rt.kp3.loop_from {
            if !run_item(progs, rt, k, g, n, width, 0.0, ins, lens, scalars) {
                return Err(Failed);
            }
        }
        if rt.kp3.has_tiles {
            let t0 = Thread::at(0, n);
            let Some(cf) = rt.run(&progs.count, &t0, ins, lens, scalars, None) else {
                return Err(Failed);
            };
            let cnt = to_index(cf).unwrap_or(0);
            for tv in 0..cnt {
                for k in rt.kp3.loop_from..rt.kp3.n_items {
                    if !run_item(progs, rt, k, g, n, width, f32_of_usize(tv), ins, lens, scalars) {
                        return Err(Failed);
                    }
                }
            }
        }
        for l in 0..GROUP {
            let mut t = thread_at(rt, g, l, n, width);
            if t.i >= n {
                continue;
            }
            t.acc = rt.acc[l];
            if rt.guard_kind == GuardKind::Custom {
                rt.san_line = rt.kp3.guard_line;
                rt.san_where = SanWhere::Guard;
                let Some(gv) = rt.run(&progs.guard, &t, ins, lens, scalars, None) else {
                    return Err(Failed);
                };
                if gv == 0.0 {
                    rt.unwritten(out, t.i);
                    if let Some(m) = mask.as_deref_mut() {
                        if let Some(x) = m.get_mut(t.i) {
                            *x = 0;
                        }
                    }
                    continue;
                }
            }
            rt.san_line = rt.kp3.body_line;
            rt.san_where = SanWhere::Body;
            if !run_body(progs, rt, &t, ins, lens, scalars, out) {
                return Err(Failed);
            }
            if let Some(m) = mask.as_deref_mut() {
                if let Some(x) = m.get_mut(t.i) {
                    *x = 1;
                }
            }
        }
    }
    Ok(())
}

/// Evaluate the compiled spec over `n` elements: `ins` the inputs, `lens` their lengths in floats (a neighbour read
/// is bounded by its input's own length), `scalars` the declared scalars in order; `out` receives the values (W per
/// element, or the counters of an atomic output). An element the guard refuses is left NaN, its mask byte 0.
pub fn spec_eval_masked(ins: &[&[f32]], lens: &[f64], scalars: &[f32], n: usize, out: &mut [f32], mask: Option<&mut [u8]>) -> Res<()> {
    let mut st = interp();
    let Interp { progs, rt } = &mut *st;
    eval_locked(progs, rt, ins, lens, scalars, n, out, mask)
}

#[allow(clippy::too_many_arguments)]
fn eval_locked(progs: &Programs, rt: &mut Runtime, ins: &[&[f32]], lens: &[f64], scalars: &[f32], n: usize, out: &mut [f32], mut mask: Option<&mut [u8]>) -> Res<()> {
    if !progs.prog.ready {
        return Err(Failed);
    }
    if ins.len() != progs.prog.n_ins || lens.len() != progs.prog.n_ins {
        return Err(Failed);
    }
    if scalars.len() < progs.prog.n_scalars {
        return Err(Failed);
    }
    rt.eval_flops = 0.0;
    if rt.atomic {
        let id = atom_identity(rt.atom_op);
        let size = rt.atom_size;
        rt.atom[..size].fill(id);
    }
    let r = if rt.kp3.on {
        eval_groups(progs, rt, ins, lens, scalars, n, out, mask)
    } else {
        let mut r = Ok(());
        for i in 0..n {
            let t = Thread::at(i, n);
            if rt.guard_kind == GuardKind::Custom {
                let Some(g) = rt.run(&progs.guard, &t, ins, lens, scalars, None) else {
                    r = Err(Failed);
                    break;
                };
                if g == 0.0 {
                    rt.unwritten(out, i);
                    if let Some(m) = mask.as_deref_mut() {
                        if let Some(x) = m.get_mut(i) {
                            *x = 0;
                        }
                    }
                    continue;
                }
            }
            if !run_body(progs, rt, &t, ins, lens, scalars, out) {
                r = Err(Failed);
                break;
            }
            if let Some(m) = mask.as_deref_mut() {
                if let Some(x) = m.get_mut(i) {
                    *x = 1;
                }
            }
        }
        r
    };
    if rt.atomic {
        for k in 0..rt.atom_size {
            if let Some(x) = out.get_mut(k) {
                *x = f32_of_i32(rt.atom[k]);
            }
        }
    }
    r
}

/// The same, with the sanitizer watching: the number of defect kinds found (0: clean).
pub fn spec_sanitize(ins: &[&[f32]], lens: &[f64], scalars: &[f32], n: usize, out: &mut [f32], mask: Option<&mut [u8]>) -> Res<i32> {
    let mut st = interp();
    let Interp { progs, rt } = &mut *st;
    sanitize_locked(progs, rt, ins, lens, scalars, n, out, mask)
}

#[allow(clippy::too_many_arguments)]
fn sanitize_locked(progs: &Programs, rt: &mut Runtime, ins: &[&[f32]], lens: &[f64], scalars: &[f32], n: usize, out: &mut [f32], mask: Option<&mut [u8]>) -> Res<i32> {
    rt.san_f = [SanFinding::new(); SAN_KINDS];
    rt.san = true;
    let r = eval_locked(progs, rt, ins, lens, scalars, n, out, mask);
    rt.san = false;
    r?;
    Ok(rt.san_f.iter().map(|f| i32::from(f.count > 0.0)).sum())
}

/// The sanitizer's findings cleared, as stz_gpu_spec_sanitize clears them before it evaluates anything: for a caller
/// that refuses a call before it reaches `spec_sanitize` -- stz.wasm's C entry, whose input and scalar counts are
/// signed, refuses a negative one, and the Zig has cleared the findings by then (RUSTPORT-WASM-01).
pub fn sanitize_clear() {
    interp().rt.san_f = [SanFinding::new(); SAN_KINDS];
}

// ---- the readers of the description compiled last ----------------------------------------------------------------------

/// The operations the last evaluation executed, loops included.
pub fn eval_flops() -> f64 {
    interp().rt.eval_flops
}

/// Operations per element of the compiled spec (0 when none is compiled).
pub fn flops() -> f64 {
    let st = interp();
    if st.progs.prog.ready { st.progs.prog.flops } else { 0.0 }
}

/// The floats per element of the output.
pub fn out_width() -> f64 {
    f64_of_usize(interp().rt.out_w)
}

/// The floats per element of input k (from 0); 1 outside the inputs.
pub fn in_width(k: i64) -> f64 {
    let st = interp();
    match usize::try_from(k) {
        Ok(ku) if ku < MAX_VECS => f64_of_usize(st.rt.in_w[ku]),
        _ => 1.0,
    }
}

/// The inputs and scalars the compiled program reads, -1 when none is compiled.
pub fn inputs() -> i64 {
    let st = interp();
    if st.progs.prog.ready { i64::try_from(st.progs.prog.n_ins).unwrap_or(-1) } else { -1 }
}
pub fn scalars() -> i64 {
    let st = interp();
    if st.progs.prog.ready { i64::try_from(st.progs.prog.n_scalars).unwrap_or(-1) } else { -1 }
}

/// Whether the output is atomic counters, how many, and their starting value.
pub fn out_atomic() -> bool {
    interp().rt.atomic
}
pub fn out_size() -> usize {
    interp().rt.atom_size
}
pub fn out_identity() -> i32 {
    atom_identity(interp().rt.atom_op)
}

/// The floats the output's region holds for n elements: its counters when atomic, else n times its width.
pub fn out_len(n: f64) -> f64 {
    let st = interp();
    if st.rt.atomic {
        return f64_of_usize(st.rt.atom_size);
    }
    n * f64_of_usize(st.rt.out_w)
}

/// How often the last sanitized run met a defect of `kind`, and the line of its first.
pub fn san_count(kind: i64) -> f64 {
    let st = interp();
    usize::try_from(kind).ok().and_then(|k| st.rt.san_f.get(k)).map_or(0.0, |f| f.count)
}
pub fn san_line(kind: i64) -> f64 {
    let st = interp();
    usize::try_from(kind).ok().and_then(|k| st.rt.san_f.get(k)).map_or(0.0, |f| f64::from(f.line))
}

/// The last sanitized run, one sentence per defect kind, each naming the line, the threads, the slot and what the
/// device does instead.
pub fn san_report() -> Vec<u8> {
    let st = interp();
    let mut out: Vec<u8> = Vec::new();
    let wname = ["a stage", "a reduce", "the accumulate line", "the body", "the guard"];
    for (k, f) in st.rt.san_f.iter().enumerate() {
        if f.count == 0.0 {
            continue;
        }
        let arr = st.rt.kp3.names.get(f.arr).cloned().unwrap_or_default();
        let size = st.rt.kp3.sizes[f.arr];
        let where_ = wname[match f.where_ {
            SanWhere::Stage => 0,
            SanWhere::Reduce => 1,
            SanWhere::Accumulate => 2,
            SanWhere::Body => 3,
            SanWhere::Guard => 4,
        }];
        let count = count_text(f.count);
        let line = match k {
            SAN_RACE => msg!(
                "race: line ",
                usize::from(f.line),
                ", ",
                where_,
                ": threads ",
                f.a,
                " and ",
                f.b,
                " of group ",
                f.group,
                " both write slot ",
                f.slot.to_string().as_str(),
                " of @",
                arr,
                "; the device keeps any one of the writes (",
                count.as_str(),
                " writes collided",
                if f.same { ", each with the same value, so the answer does not depend on it" } else { "" },
                ")\n"
            ),
            SAN_DROPPED => msg!(
                "dropped: line ",
                usize::from(f.line),
                ", ",
                where_,
                ": thread ",
                f.a,
                " of group ",
                f.group,
                " writes slot ",
                f.slot.to_string().as_str(),
                " of @",
                arr,
                ", which holds ",
                size,
                "; the write is dropped (",
                count.as_str(),
                " writes dropped)\n"
            ),
            SAN_PAST => msg!(
                "past: line ",
                usize::from(f.line),
                ", ",
                where_,
                ": thread ",
                f.a,
                " of group ",
                f.group,
                " reads slot ",
                f.slot.to_string().as_str(),
                " of @",
                arr,
                ", which holds ",
                size,
                "; it reads 0 (",
                count.as_str(),
                " reads)\n"
            ),
            _ => msg!(
                "unwritten: line ",
                usize::from(f.line),
                ", ",
                where_,
                ": thread ",
                f.a,
                " of group ",
                f.group,
                " reads slot ",
                f.slot.to_string().as_str(),
                " of @",
                arr,
                ", which no stage wrote; it reads the 0 the kernel filled (",
                count.as_str(),
                " reads)\n"
            ),
        };
        out.extend_from_slice(&line);
    }
    out
}

/// A count, whole, as the Zig prints @intFromFloat of it.
fn count_text(c: f64) -> String {
    stz_gpunum::cut_u64(c, "count").map_or_else(|_| String::from("0"), |v| v.to_string())
}

// ---- the registered names (ring_bridge_gpu.zig: ring_Spec*, ring_Sanitize*) -----------------------------------------------

/// stzenginegpuspecinlen(cSpec, k, n) -> the floats input k (from 1) must hold for n elements; 0 when refused
pub fn spec_in_len(spec: &[u8], k: i64, n: f64) -> f64 {
    if spec_compile(spec).is_err() {
        return 0.0;
    }
    n * in_width(k.saturating_sub(1))
}

/// stzenginegpuspecoutlen(cSpec, n) -> the floats the output's region holds for n elements; 0 when refused
pub fn spec_out_len(spec: &[u8], n: f64) -> f64 {
    if spec_compile(spec).is_err() {
        return 0.0;
    }
    out_len(n)
}

/// stzenginegpuspecoutatomic(cSpec) -> 1 when the output is counters; 0 when refused
pub fn spec_out_atomic(spec: &[u8]) -> i32 {
    if spec_compile(spec).is_err() {
        return 0;
    }
    i32::from(out_atomic())
}

/// stzenginegpuspecoutsize(cSpec) -> the counters' count; 0 when refused
pub fn spec_out_size(spec: &[u8]) -> f64 {
    if spec_compile(spec).is_err() {
        return 0.0;
    }
    f64_of_usize(out_size())
}

/// stzenginegpuspecoutidentity(cSpec) -> the counters' starting value; 0 when refused
pub fn spec_out_identity(spec: &[u8]) -> i32 {
    if spec_compile(spec).is_err() {
        return 0;
    }
    out_identity()
}

/// stzenginegpuspecsanitizenext() -> 1: the next stzenginegpuspeceval runs under the sanitizer
pub fn spec_sanitize_next() -> i32 {
    interp().rt.sanitize_next = true;
    1
}

/// stzenginegpusanitizereport() -> the last sanitized run's sentences
pub fn sanitize_report() -> Vec<u8> {
    san_report()
}

/// stzenginegpusanitizecount(kind) -> how often (0 race, 1 dropped write, 2 read past, 3 unwritten read)
pub fn sanitize_count(kind: i64) -> f64 {
    san_count(kind)
}

/// stzenginegpusanitizeline(kind) -> the line of the first defect of that kind, 0 when none
pub fn sanitize_line(kind: i64) -> f64 {
    san_line(kind)
}

/// stzenginegpuspeceval(cSpec, aFlatInputs, aLens, n, aScalars) -> the values ([] when refused, the reason in
/// stzenginegpuwgslerror). The inputs are laid end to end, each aLens[k] numbers long.
pub fn spec_eval(spec: &[u8], flat: &[f64], lens: &[f64], n: usize, scalars: &[f64]) -> Vec<f64> {
    let mut st = interp();
    if compile_locked(&mut st, spec).is_err() {
        return Vec::new();
    }
    if lens.is_empty() || n == 0 || lens.len() > 8 {
        return Vec::new();
    }
    let mut cut: Vec<usize> = Vec::new();
    for &l in lens {
        // a length is a whole count of 1 or more (the Zig stops the host on a NaN one)
        if l.is_nan() || l < 1.0 {
            return Vec::new();
        }
        match cut_usize(l, "length") {
            Ok(v) => cut.push(v),
            Err(_) => return Vec::new(),
        }
    }
    let total: usize = cut.iter().sum();
    if flat.len() < total {
        return Vec::new();
    }
    let host: Vec<f32> = flat[..total].iter().map(|&x| f32_of(x)).collect();
    let mut ins: Vec<&[f32]> = Vec::new();
    let mut off = 0;
    for &c in &cut {
        ins.push(&host[off..off + c]);
        off += c;
    }
    let sc: Vec<f32> = scalars.iter().take(14).map(|&x| f32_of(x)).collect();
    let ow = st.rt.out_w;
    let nres = if st.rt.atomic { st.rt.atom_size } else { n * ow };
    let mut res = vec![0f32; nres.max(n * ow)];
    let sanitize = st.rt.sanitize_next;
    st.rt.sanitize_next = false;
    let Interp { progs, rt } = &mut *st;
    let ok = if sanitize {
        let mut mk = vec![0u8; n];
        sanitize_locked(progs, rt, &ins, lens, &sc, n, &mut res, Some(&mut mk)).is_ok()
    } else {
        eval_locked(progs, rt, &ins, lens, &sc, n, &mut res, None).is_ok()
    };
    if !ok {
        return Vec::new();
    }
    res[..nres].iter().map(|&x| f64::from(x)).collect()
}

/// stzenginegpuspecflops(cSpec) -> operations per element, loops counted once (0 when refused)
pub fn spec_flops(spec: &[u8]) -> f64 {
    if spec_compile(spec).is_err() {
        return 0.0;
    }
    flops()
}

/// stzenginegpuspecevalflops() -> the operations the last stzenginegpuspeceval executed, loops included
pub fn spec_eval_flops() -> f64 {
    eval_flops()
}

/// stzenginegpuspecoutwidth(cSpec) -> the output's floats per element; 1 when refused
pub fn spec_out_width(spec: &[u8]) -> f64 {
    if spec_compile(spec).is_err() {
        return 1.0;
    }
    out_width()
}

/// stzenginegpuspecinwidth(cSpec, k) -> input k's floats per element (k from 1); 1 when refused
pub fn spec_in_width(spec: &[u8], k: i64) -> f64 {
    if spec_compile(spec).is_err() {
        return 1.0;
    }
    in_width(k.saturating_sub(1))
}

// The Zig test blocks of gpu_wgsl.zig at 9f08c4dec that read the interpreter, the sanitizer and the fragment stage, each
// expectation as the Zig writes it. The state is the process's: the tests take turns.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::{last_error, transpile};

    // the error slot is D1's too: these tests take turns with D1's
    fn turn() -> MutexGuard<'static, ()> {
        crate::wgsl::tests::turn()
    }

    fn compiled(spec: &str) {
        if spec_compile(spec.as_bytes()).is_err() {
            panic!("refused: {spec}\n  -> {}", String::from_utf8_lossy(&last_error()));
        }
    }

    /// Compile and evaluate over n elements, the columns as the inputs, the scalars given.
    fn eval(spec: &str, cols: &[&[f32]], sc: &[f32], n: usize, width: usize) -> (Vec<f32>, Vec<u8>) {
        compiled(spec);
        let lens: Vec<f64> = cols.iter().map(|c| f64_of_usize(c.len())).collect();
        let mut out = vec![0f32; (n * width).max(out_size())];
        let mut mask = vec![9u8; n];
        if spec_eval_masked(cols, &lens, sc, n, &mut out, Some(&mut mask)).is_err() {
            panic!("eval failed: {spec}\n  -> {}", String::from_utf8_lossy(&last_error()));
        }
        (out, mask)
    }

    fn ev(spec: &str, a: &[f32], sc: &[f32], n: usize) -> Vec<f32> {
        eval(spec, &[a], sc, n, 1).0
    }

    #[test]
    fn the_op_table_is_the_enum_in_order() {
        for (k, op) in OPS.iter().enumerate() {
            assert_eq!(usize::from(*op as u8), k);
        }
        assert_eq!(Ok(1.0f32), "1.".parse::<f32>());
        assert_eq!(Ok(0.5f32), ".5".parse::<f32>());
    }

    #[test]
    fn gk6_kp0_the_interpreter_means_what_wgsl_means() {
        let _t = turn();
        let s = "in a\nin b\nscalar k\nout c\nbody { @c = @a % 3 + round(@b) * k - -1 }";
        compiled(s);
        assert_eq!(6.0, flops());
        let (o, _) = eval(s, &[&[7.0, -7.0, 2.5, 0.0], &[2.5, 3.5, -2.5, 0.49]], &[10.0], 4, 1);
        assert_eq!(vec![22.0, 40.0, -16.5, 1.0], o);
        let mut out = [0f32; 4];
        assert!(spec_eval_masked(&[&[1.0]], &[1.0], &[10.0], 4, &mut out, None).is_err());
        let a: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let o = ev("in a\nout c\nbody { @c = @a + @i }", &a, &[], 8);
        assert_eq!((1.0, 15.0), (o[0], o[7]));
        let o = ev("in a\nout c\nguard { @i < n - 2 }\nbody { @c = @a * 2 }", &a, &[], 8);
        assert!(o[5] == 12.0 && o[6].is_nan() && o[7].is_nan());
        let o = ev("in a\nout c\nbody { @c = @a[@i - 1] + @a + @a[@i + 1] }", &a, &[], 8);
        assert_eq!((3.0, 9.0, 15.0), (o[0], o[2], o[7]));
        let o = ev("in a\nout c\nbody { @c = sum(k, 0, 4, @a[@i * 4 + k]) }", &a, &[], 2);
        assert_eq!((10.0, 26.0), (o[0], o[1]));
        assert!(eval_flops() > 8.0);
        let o = ev("in c\nscalar m\nout d\nbody { @d = sum(k, 0, m, @c[k]) }", &[10.0, 26.0], &[2.0], 1);
        assert_eq!(36.0, o[0]);
        assert!(spec_compile(b"in a\nout c\nbody { @c = sum(k, 0, 4, sum(j, 0, 2, @a[k + j])) }").is_err());
        assert!(String::from_utf8_lossy(&last_error()).contains("sum inside a sum"));
        let o = ev("in a\nout c\nguard { @i < n and (@a > 1 or @i < 2) }\nbody { @c = @a * 2 }", &[0.0, 0.0, 0.0, 3.0, 0.5], &[], 5);
        assert!(o[0] == 0.0 && o[1] == 0.0 && o[2].is_nan() && o[3] == 6.0 && o[4].is_nan());
        assert!(spec_compile(b"in a\nout c\nbody { @c = (@a > 1) }").is_err());
    }

    #[test]
    fn gl0_when_types_vectors() {
        let _t = turn();
        let a = [-2.0, -0.5, 0.0, 0.5, 3.0];
        assert_eq!(vec![0.0, 0.0, 0.0, 0.5, 3.0], ev("in a\nout c\nbody { @c = when(@a > 0, @a, 0) }", &a, &[], 5));
        let deep = "in a\nscalar s\nout c\nbody { @c = when(@a < s or (@i > 2 and @a > 2), when(@a < -1, -1, @a[@i + 1]), sum(k, 0, 3, @a[k])) }";
        assert_eq!(vec![-1.0, 0.0, -2.5, -2.5, 0.0], ev(deep, &a, &[0.0], 5));
        assert!(flops() >= 7.0);
        let o = ev("in a\nout c\nguard { @i < n and when(@a > 0, @a, -@a) > 1 }\nbody { @c = 1 }", &a, &[], 5);
        assert!(o[0] == 1.0 && o[1].is_nan() && o[4] == 1.0);
        // the two readers refuse with the same words
        for s in [
            "in a\nout c\nbody { @c = when(@a, 1, 0) }",
            "in a\nout c\nbody { @c = when(@a > 0, @a > 1, 0) }",
            "in a\nout c\nbody { @c = when((@a > 0) + 1 > 0, 1, 0) }",
            "in a\nout c\nbody { @c = (@a > 0) + 1 }",
            "in a\nout c\nguard { max(@a < 0, 1) > 0 }\nbody { @c = 1 }",
            "in a int\nout c int\nbody { @c = @a + 2147483648 }",
            "in a int\nout c\nbody { @c = float(@a) + @a }",
            "in a\nout c\nbody { @c = vec2(@a, 1).z }",
            "in a\nout c\nbody { @c = iterate(k, 0, 3, s, int(0), float(s)) }",
            "in a\nout c\nshared t 256\nstage { @t[@l] = @t[@l + 1] }\nbody { @c = @t[0] }",
            "in a\nscalar k\nout c\nshared t 256\ntiles q { @i }\nstage { @t[@l] = @a }\nbody { @c = @t[0] }",
        ] {
            assert!(transpile(s.as_bytes()).is_err(), "{s}");
            let e1 = last_error();
            assert!(spec_compile(s.as_bytes()).is_err(), "{s}");
            assert_eq!(String::from_utf8_lossy(&e1), String::from_utf8_lossy(&last_error()), "{s}");
        }
        let ar = "in a int\nscalar k int\nout c int\nbody { @c = (@a * 3 + k) / 2 - @a % 4 }";
        assert_eq!(vec![-7.0, 0.0, 0.0, 7.0, 13.0], ev(ar, &[-7.0, -1.0, 0.0, 5.0, 9.9], &[1.0], 5));
        assert_eq!(vec![5.0, -3.0, 0.0], ev("in a int\nout c int\nbody { @c = @a / (@a - @a) + @a % 0 }", &[5.0, -3.0, 0.0], &[], 3));
        assert_eq!(vec![-2.0, 645.0], ev("in a int\nout c int\nbody { @c = (@a * 2147483647) % 1000 }", &[2.0, 3.0], &[], 2));
        assert_eq!(
            vec![2.0, -2.0, 2_147_483_520.0, -2_147_483_648.0, -2_147_483_648.0],
            ev("in a\nout c int\nbody { @c = int(@a) }", &[2.7, -2.7, 3e9, -3e9, f32::NAN], &[], 5)
        );
        assert_eq!(vec![1.5, -1.5, 0.0, 0.5, 1.0], ev("in a int\nout c\nbody { @c = float(@a) / 2 }", &[3.0, -3.0, 0.0, 1.0, 2.0], &[], 5));
        assert_eq!(vec![5.0, 6.0, 7.0, 8.0, 13.0], ev("in a int\nout c int\nbody { @c = @i * @a + n }", &[1.0, 1.0, 1.0, 1.0, 2.0], &[], 5));
        let sm = "in a int\nout c int\nbody { @c = sum(k, 0, 3, @a[@i + k]) + when(@a > 2, min(@a, 4), abs(@a)) + clamp(@a, -1, 1) * sign(@a) }";
        assert_eq!(vec![9.0, 13.0, 20.0, 12.0, 14.0], ev(sm, &[-2.0, 3.0, 5.0, 1.0, 9.0], &[], 5));
        let (o, _) = eval("in x\nin y\nin z\nout d\nbody { @d = length(vec3(@x, @y, @z)) }", &[&[3.0, 0.0, 1.0], &[4.0, 0.0, 2.0], &[0.0, 0.0, 2.0]], &[], 3, 1);
        assert_eq!(vec![5.0, 0.0, 3.0], o);
        let sw = "in a\nout c\nbody { @c = (vec3(@a, 1, 2) * 2 + 1).zyx.x + dot(vec2(@a, 1), vec2(3, 4)) }";
        assert_eq!(vec![9.0, 12.0, 15.0], ev(sw, &[0.0, 1.0, 2.0], &[], 3));
        let fx = "in a\nout c\nbody { @c = cross(vec3(1, 0, 0), vec3(0, @a, 0)).z + normalize(vec2(@a, 0)).x + reflect(vec2(1, -1), vec2(0, 1)).y + mix(vec2(0, 2), vec2(4, 6), 0.5).y + when(@a > 1, vec2(10, 20), vec2(30, 40)).y + floor(vec2(@a * 1.5, 0)).x }";
        assert_eq!(vec![48.0, 31.0, 33.0], ev(fx, &[1.0, 2.0, 3.0], &[], 3));
        let ct = "in a\nout c\nbody { @c = vec4(vec2(@a, 1), 2, 3).w + vec3(@a).y - (-vec2(@a, 5)).y }";
        assert_eq!(vec![8.0, 9.0, 10.0], ev(ct, &[0.0, 1.0, 2.0], &[], 3));
    }

    #[test]
    fn gl0_buffers_atomics_loops() {
        let _t = turn();
        assert_eq!(vec![5.0, 0.0, 3.0], ev("in p vec3\nout c\nbody { @c = length(@p) }", &[3.0, 4.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0], &[], 3));
        assert_eq!((3.0, 1.0), (in_width(0), out_width()));
        let (o, _) = eval("in p vec2\nout q vec2\nbody { @q = vec2(-@p.y, @p.x) }", &[&[1.0, 2.0, 3.0, 4.0]], &[], 2, 2);
        assert_eq!(vec![-2.0, 1.0, -4.0, 3.0], o);
        assert_eq!(2.0, out_width());
        assert_eq!(vec![3.0, 7.0, 4.0], ev("in p vec2\nout c\nbody { @c = @p[@i + 1].x + @p[@i - 1].y }", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[], 3));
        let (o, m) = eval("in p vec2\nout q vec2\nguard { @i < n and @p.x > 2 }\nbody { @q = @p * 2 }", &[&[1.0, 2.0, 3.0, 4.0]], &[], 2, 2);
        assert!(o[0].is_nan() && o[1].is_nan() && o[2] == 6.0 && o[3] == 8.0 && m == vec![0, 1]);
        let big: Vec<f32> = (0..512u16).map(f32::from).collect();
        let o = ev("in p vec2\nout c\nshared t 256\nstage { @t[@l] = @p.x + @p.y }\nbody { @c = @t[255 - @l] }", &big, &[], 256);
        assert_eq!((1021.0, 1.0), (o[0], o[255]));
        assert_eq!(vec![1.0, 2.0, 0.0, 1.0], ev("in a\nout h atomic 4\nbody { @h[@a] += 1 }", &[0.0, 1.0, 1.0, 3.0, 5.0, -1.0], &[], 6)[..4].to_vec());
        assert_eq!((true, 4, 0), (out_atomic(), out_size(), out_identity()));
        assert_eq!(vec![9.0, 2.0, -2_147_483_648.0], ev("in a int\nout m atomic 3\nbody { @m[@i % 2] max= @a }", &[3.0, -7.0, 9.0, 2.0], &[], 4)[..3].to_vec());
        assert_eq!(vec![-14.0, 2_147_483_648.0], ev("in a int\nout m atomic 2\nbody { @m[0] min= @a * 2 }", &[3.0, -7.0, 9.0], &[], 3)[..2].to_vec());
        let gd = "in a\nout h atomic 2\nguard { @i < n and @a > 0 }\nbody { @h[@a % 2] += when(@a > 2, 10, 1) }";
        assert_eq!(vec![11.0, 11.0], ev(gd, &[1.0, 2.0, 3.0, -1.0, 4.0], &[], 5)[..2].to_vec());
        assert_eq!(-2.0, ev("in a int\nout h atomic 1\nbody { @h[0] += 2147483647 }", &[0.0, 0.0], &[], 2)[0]);
        let col = "in a\nout c\nbody { @c = iterate(k, 0, 200, s, vec2(@a, 0), vec2(when(s.x % 2 == 0, s.x / 2, 3 * s.x + 1), s.y + 1), s.x == 1).y }";
        assert_eq!(vec![8.0, 3.0, 111.0], ev(col, &[6.0, 1.0, 27.0], &[], 3));
        let e1 = ev("in a\nout c\nbody { @c = iterate(k, 0, 5, s, 0, s + k * 2) + @a * 0 }", &[1.0, 2.0, 3.0], &[], 3);
        let e2 = ev("in a\nout c\nbody { @c = sum(k, 0, 5, k * 2) + @a * 0 }", &[1.0, 2.0, 3.0], &[], 3);
        assert_eq!((e1.clone(), 20.0), (e2, e1[0]));
        assert_eq!(107.0, ev("in a\nout c\nbody { @c = iterate(k, 5, 5, s, 7, s + 1) + iterate(k, 5, 2, t, 100, t + 1) + @a * 0 }", &[1.0, 2.0, 3.0], &[], 3)[0]);
        assert_eq!(120.0, ev("in a\nout c int\nbody { @c = iterate(k, 1, 6, s, int(1), s * k) + int(@a) * 0 }", &[0.0; 3], &[], 3)[0]);
        assert_eq!(3.0, ev("in a\nout c\nbody { @c = iterate(k, 0, 4, s, 0, s + k / 2) + @a * 0 }", &[0.0; 3], &[], 3)[0]);
        assert_eq!(2.0, ev("in a\nout c\nbody { @c = float(iterate(k, 0, 4, s, int(0), s + k / 2)) + @a * 0 }", &[0.0; 3], &[], 3)[0]);
        assert_eq!(vec![5.0, 4096.0, 0.0], ev("in a int\nout c\nbody { @c = iterate(k, 0, @a, s, 0, s + 1) }", &[5.0, 5000.0, -3.0], &[], 3));
        assert_eq!(4.0, ev("in a\nout c\nbody { @c = iterate(k, 0, 3, s, vec2(1, 0), s * 2 + vec2(0, k)).y + @a * 0 }", &[0.0; 3], &[], 3)[0]);
        let o = ev("in a\nout c\nguard { iterate(k, 0, 3, s, 0, s + @a) > 5 }\nbody { @c = @a }", &[1.0, 2.0, 3.0], &[], 3);
        assert!(o[0].is_nan() && o[1] == 2.0 && o[2] == 3.0);
    }

    fn sanitize_for(spec: &str, n: usize, a: &[f32]) -> i32 {
        compiled(spec);
        let mut out = vec![0f32; 1024];
        let mut mask = vec![0u8; 1024];
        spec_sanitize(&[a], &[f64_of_usize(a.len())], &[], n, &mut out, Some(&mut mask)).expect("sanitized")
    }

    fn report() -> String {
        String::from_utf8(san_report()).expect("ASCII")
    }

    #[test]
    fn gz0_the_sanitizer() {
        let _t = turn();
        let a: Vec<f32> = (0..512u16).map(f32::from).collect();
        assert_eq!(1, sanitize_for("in a\nout c\nshared t 256\nstage { @t[@l % 4] = @a }\nbody { @c = @t[0] }", 512, &a));
        assert_eq!((504.0, 4.0), (san_count(0), san_line(0)));
        assert!(report().contains("race: line 4, a stage: threads 0 and 4 of group 0 both write slot 0 of @t") && !report().contains("same value"));
        assert_eq!(1, sanitize_for("in a\nout c\nshared t 256\nstage { @t[@l % 4] = 1 }\nbody { @c = @t[0] }", 256, &a[..256]));
        assert!(report().contains("the same value, so the answer does not depend on it"));
        assert_eq!(1, sanitize_for("in a\nout c\nshared t 128\nstage { @t[@l] = @a }\nbody { @c = @t[@l % 128] }", 256, &a[..256]));
        assert_eq!(128.0, san_count(1));
        assert!(report().contains("dropped: line 4, a stage: thread 128 of group 0 writes slot 128 of @t, which holds 128"));
        assert_eq!(1, sanitize_for("in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[@l + 1] }", 256, &a[..256]));
        assert_eq!(1.0, san_count(2));
        assert!(report().contains("past: line 5, the body: thread 255 of group 0 reads slot 256 of @t, which holds 256; it reads 0"));
        assert_eq!(1, sanitize_for("in a\nout c\nshared t 256\nbody { @c = @t[255 - @l] }", 256, &a[..256]));
        assert_eq!(256.0, san_count(3));
        assert!(report().contains("unwritten: line 4, the body: thread 0 of group 0 reads slot 255 of @t, which no stage wrote"));
        let neg: Vec<f32> = (0..256u16).map(|i| -1.0 - f32::from(i)).collect();
        sanitize_for("in a\nout c\nshared t 256\nstage { @t[@l % 128] = @a }\nreduce t max\nbody { @c = @t[0] }", 256, &neg);
        assert_eq!((128.0, 5.0), (san_count(3), san_line(3)));
        assert!(report().contains("unwritten: line 5, a reduce:") && san_count(0) > 0.0);
        sanitize_for("in a\nout c\nshared t 256\nstage { @t[@l * 2] = @a }\nreduce t sum\nbody { @c = @t[0] }", 256, &neg);
        assert_eq!((0.0, 128.0), (san_count(3), san_count(1)));
        let m13: Vec<f32> = (0..3072u16).map(|i| f32::from(i % 13) - 6.0).collect();
        for r in [
            "in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[255 - @l] }",
            "in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nreduce t sum\nbody { @c = @t[0] }",
            "in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nreduce t max\nbody { @c = @t[0] }",
        ] {
            assert_eq!(0, sanitize_for(r, 1024, &m13[..1024]));
            let mut o1 = vec![0f32; 1024];
            let mut o2 = vec![0f32; 1024];
            spec_eval_masked(&[&m13[..1024]], &[1024.0], &[], 1024, &mut o1, None).expect("eval");
            spec_sanitize(&[&m13[..1024]], &[1024.0], &[], 1024, &mut o2, None).expect("sanitize");
            assert_eq!(o1, o2);
        }
        compiled("in a\nin b\nscalar k\nscalar w\nout c\nwidth w\nshared ta 256\nshared tb 256\ntiles t { k / 16 }\nstage { @ta[@ly * 16 + @lx] = @a[@row * k + t * 16 + @lx] }\nstage { @tb[@ly * 16 + @lx] = @b[(t * 16 + @ly) * w + @col] }\naccumulate { @acc = @acc + sum(j, 0, 16, @ta[@ly * 16 + j] * @tb[j * 16 + @lx]) }\nbody { @c = @acc }");
        let mut o = vec![0f32; 32 * 48];
        assert_eq!(Ok(0), spec_sanitize(&[&m13, &m13], &[2048.0, 3072.0], &[64.0, 48.0], 32 * 48, &mut o, None));
    }

    #[test]
    fn kp3_the_group_evaluated() {
        let _t = turn();
        let a: Vec<f32> = (0..2048u16).map(f32::from).collect();
        let o = ev("in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[255 - @l] }", &a[..512], &[], 512);
        assert_eq!((255.0, 0.0, 511.0), (o[0], o[255], o[256]));
        let o = ev("in a\nout c\nwidth 16\ndepth 3\nbody { @c = @slice * 1000 + @row * 16 + @col + @a * 0 }", &a, &[], 768);
        for (i, v) in o.iter().enumerate().take(768) {
            assert_eq!(f32_of_usize((i / 256) * 1000 + i % 256), *v);
        }
        let sc = "in a\nscalar w\nscalar d\nout c\nwidth w\ndepth d\nbody { @c = @slice * 10000 + @row * 100 + @col + @a * 0 }";
        let o = ev(sc, &a, &[32.0, 2.0], 2048);
        for (i, v) in o.iter().enumerate() {
            assert_eq!(f32_of_usize((i / 1024) * 10000 + ((i % 1024) / 32) * 100 + i % 32), *v);
        }
        let mut out = vec![0f32; 2048];
        assert!(spec_eval_masked(&[&a], &[2048.0], &[32.0, 2.0], 1536, &mut out, None).is_err());
        assert!(String::from_utf8_lossy(&last_error()).contains("whole slices"));
        assert!(spec_eval_masked(&[&a], &[2048.0], &[32.0, 0.0], 1024, &mut out, None).is_err());
        assert!(String::from_utf8_lossy(&last_error()).contains("depth scalar"));
        let ones = vec![1f32; 300];
        let o = ev("in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nreduce t sum\nbody { @c = @t[0] }", &ones, &[], 300);
        assert_eq!((256.0, 44.0), (o[0], o[299]));
        let (m, k, nn) = (32usize, 48usize, 32usize);
        let am: Vec<f32> = (0..m * k).map(|q| f32_of_usize((q * 7) % 13)).collect();
        let bm: Vec<f32> = (0..k * nn).map(|q| f32_of_usize((q * 5) % 11)).collect();
        let mm = "in a\nin b\nscalar k\nscalar w\nout c\nwidth w\nshared ta 256\nshared tb 256\ntiles t { k / 16 }\nstage { @ta[@ly * 16 + @lx] = @a[@row * k + t * 16 + @lx] }\nstage { @tb[@ly * 16 + @lx] = @b[(t * 16 + @ly) * w + @col] }\naccumulate { @acc = @acc + sum(j, 0, 16, @ta[@ly * 16 + j] * @tb[j * 16 + @lx]) }\nbody { @c = @acc }";
        let (o, _) = eval(mm, &[&am, &bm], &[48.0, 32.0], m * nn, 1);
        for r in 0..m {
            for c in 0..nn {
                let s: f32 = (0..k).map(|q| am[r * k + q] * bm[q * nn + c]).sum();
                assert_eq!(s, o[r * nn + c]);
            }
        }
        assert!(spec_eval_masked(&[&am, &bm], &[1536.0, 1536.0], &[48.0, 24.0], m * nn, &mut out, None).is_err());
        assert!(String::from_utf8_lossy(&last_error()).contains("not a multiple of 16"));
        let gelu = "in x\nout y\nbody { @y = 0.5 * @x * (1 + tanh(0.7978845608 * @x * (1 + 0.044715 * @x * @x))) }";
        let x = [-3.0f32, -0.5, 0.0, 0.5, 3.0];
        let o = ev(gelu, &x, &[], 5);
        for (xi, yi) in x.iter().zip(&o) {
            let want = 0.5 * xi * (1.0 + (0.797_884_6 * xi * (1.0 + 0.044_715 * xi * xi)).tanh());
            assert!((want - yi).abs() <= 1e-6);
        }
    }

    #[test]
    fn the_bridge_readers() {
        let _t = turn();
        let v = spec_eval(b"in a\nout c\nbody { @c = @a * 2 }", &[1.0, 2.0, 3.0], &[3.0], 3, &[]);
        assert_eq!(vec![2.0, 4.0, 6.0], v);
        assert_eq!(3.0, spec_eval_flops());
        assert!(spec_eval(b"in a\nout c\nbody { @c = @a * 2 }", &[1.0], &[3.0], 3, &[]).is_empty());
        assert!(spec_eval(b"in a\nout c\nbody { @c = @a * 2 }", &[1.0, 2.0, 3.0], &[f64::NAN], 3, &[]).is_empty());
        assert_eq!(6.0, spec_in_len(b"in a\nin p vec2\nout c\nbody { @c = @a }", 2, 3.0));
        assert_eq!(0.0, spec_in_len(b"in a\nout c", 1, 3.0));
        assert_eq!(1.0, spec_in_width(b"nonsense", 1));
        assert_eq!(1, spec_sanitize_next());
        let v = spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l % 4] = @a }\nbody { @c = @t[0] }", &[1.0; 256], &[256.0], 256, &[]);
        assert_eq!(256, v.len());
        assert_eq!(252.0, sanitize_count(0));
        assert!(String::from_utf8_lossy(&sanitize_report()).starts_with("race: line 4"));
    }

    // ---- the values of gpu_guard_d2.haro worked out by hand, replayed against the port
    fn text(v: &[f64]) -> String {
        v.iter()
            // as Haro prints them: a whole number as an integer, so -0.0 is "0"
            .map(|x| if x.is_nan() { String::from("NaN") } else if *x == 0.0 { String::from("0") } else { format!("{x}") })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn one(spec: &str, a: &[f64], n: usize) -> String {
        text(&spec_eval(spec.as_bytes(), a, &[f64_of_usize(a.len())], n, &[]))
    }

    fn l(s: &str) -> String {
        format!("{s}\n")
    }

    fn shader(fields: &str, textures: &[&str], colors: &[&str], keep: &str, lets: &str, out: &str) -> String {
        let mut k = l("struct Frame { viewProj : mat4x4<f32>, lightDir : vec4<f32>, lightColor : vec4<f32>, ambient : vec4<f32> }");
        k += &l("struct Instance { model : mat4x4<f32>, normalMat : mat4x4<f32>, color : vec4<f32> }");
        k += &l(&format!("struct M {{{fields} }}"));
        k += &l("@group(0) @binding(0) var<storage, read> frame : Frame;");
        k += &l("@group(0) @binding(1) var<storage, read> instances : array<Instance>;");
        k += &l("@group(0) @binding(2) var<storage, read> m : M;");
        for (t, nm) in textures.iter().enumerate() {
            k += &l(&format!("@group(0) @binding({}) var t_{nm} : texture_2d<f32>;", 3 + 2 * t));
            k += &l(&format!("@group(0) @binding({}) var sm_{nm} : sampler;", 4 + 2 * t));
        }
        for s in [
            "fn stzToLinear3(c : vec3<f32>) -> vec3<f32> {",
            "  let hi = pow((c + vec3<f32>(0.055)) / vec3<f32>(1.055), vec3<f32>(2.4));",
            "  let lo = c / vec3<f32>(12.92);",
            "  return select(hi, lo, c <= vec3<f32>(0.04045));",
            "}",
            "fn stzToLinear4(c : vec4<f32>) -> vec4<f32> {",
            "  return vec4<f32>(stzToLinear3(c.rgb), c.a);",
            "}",
            "fn stzToSrgb3(c : vec3<f32>) -> vec3<f32> {",
            "  let v = max(c, vec3<f32>(0.0));",
            "  let hi = vec3<f32>(1.055) * pow(v, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);",
            "  let lo = v * vec3<f32>(12.92);",
            "  return select(hi, lo, v <= vec3<f32>(0.0031308));",
            "}",
            "struct VSOut { @builtin(position) pos : vec4<f32>, @location(0) nrm : vec3<f32>, @location(1) col : vec4<f32>, @location(2) uv : vec2<f32>, @location(3) wpos : vec3<f32> }",
            "@vertex",
            "fn vmain(@location(0) position : vec3<f32>, @location(1) normal : vec3<f32>, @location(2) uv : vec2<f32>, @builtin(instance_index) ii : u32) -> VSOut {",
            "  let inst = instances[ii];",
            "  let world = inst.model * vec4<f32>(position, 1.0);",
            "  var o : VSOut;",
            "  o.pos = frame.viewProj * world;",
            "  o.nrm = normalize((inst.normalMat * vec4<f32>(normal, 0.0)).xyz);",
            "  o.col = inst.color;",
            "  o.uv = uv;",
            "  o.wpos = world.xyz;",
            "  return o;",
            "}",
            "@fragment",
            "fn fmain(in : VSOut) -> @location(0) vec4<f32> {",
            "  let f_normal = normalize(in.nrm);",
            "  let f_position = in.wpos;",
            "  let f_uv = in.uv;",
            "  let f_color = stzToLinear4(in.col);",
            "  let f_lambert = max(dot(f_normal, -normalize(frame.lightDir.xyz)), 0.0);",
        ] {
            k += &l(s);
        }
        for c in colors {
            k += &l(&format!("  let lc_{c} = stzToLinear4(m.c_{c});"));
        }
        k += &l(&format!("  if ({keep} < -1.0e30) {{ discard; }}"));
        for nm in textures {
            k += &l(&format!("  if (textureSample(t_{nm}, sm_{nm}, vec2<f32>(0.5, 0.5)).a < -1.0e30) {{ discard; }}"));
        }
        k + lets + &l(&format!("  let stz_out = {out};")) + &l("  return vec4<f32>(stzToSrgb3(stz_out.rgb), stz_out.a);") + &l("}")
    }

    #[test]
    fn the_guards_values_as_worked_by_hand() {
        let _t = turn();
        let frag = |s: &str| String::from_utf8(crate::wgsl_fragment::wgsl_fragment(s.as_bytes())).expect("ASCII");
        let ferr = |s: &str| {
            let w = frag(s);
            format!("{w}|{}", String::from_utf8_lossy(&last_error()))
        };
        // D2.0 and D2.1
        let s = "in a\nout c\nbody { @c = @a * 2 }";
        assert_eq!(1, spec_sanitize_next());
        assert_eq!("2,4,6", text(&spec_eval(s.as_bytes(), &[1.0, 2.0, 3.0], &[3.0], 3, &[])));
        assert_eq!((b"".to_vec(), 0.0, 3.0, 1.0), (sanitize_report(), sanitize_count(0), spec_eval_flops(), spec_flops(s.as_bytes())));
        let vecs = b"in a\nin p vec2\nout c\nbody { @c = @a }";
        assert_eq!((10.0, 5.0, 5.0), (spec_in_len(vecs, 2, 5.0), spec_in_len(vecs, 1, 5.0), spec_in_len(vecs, 3, 5.0)));
        assert_eq!(12.0, spec_out_len(b"in p vec3\nout q vec3\nbody { @q = @p }", 4.0));
        assert_eq!(7.0, spec_out_len(b"in a\nout h atomic 7\nbody { @h[@a] += 1 }", 100.0));
        assert_eq!(-2_147_483_648, spec_out_identity(b"in a int\nout m atomic 3\nbody { @m[0] max= @a }"));
        assert_eq!(2_147_483_647, spec_out_identity(b"in a int\nout m atomic 3\nbody { @m[0] min= @a }"));
        assert_eq!(4.0, spec_flops(b"in a\nout c\nbody { @c = sum(k, 0, 4, @a[@i * 4 + k]) }"));
        // D2.2
        let gk6 = "in a\nin b\nscalar k\nout c\nbody { @c = @a % 3 + round(@b) * k - -1 }";
        let flat = [7.0, -7.0, 2.5, 0.0, 2.5, 3.5, -2.5, f64::from(0.49f32)];
        assert_eq!("22,40,-16.5,1", text(&spec_eval(gk6.as_bytes(), &flat, &[4.0, 4.0], 4, &[10.0])));
        assert_eq!(24.0, spec_eval_flops());
        let a8 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert_eq!("2,4,6,8,10,12,NaN,NaN", one("in a\nout c\nguard { @i < n - 2 }\nbody { @c = @a * 2 }", &a8, 8));
        assert_eq!("3,6,9,12,15,18,21,15", one("in a\nout c\nbody { @c = @a[@i - 1] + @a + @a[@i + 1] }", &a8, 8));
        assert_eq!("10,26", one("in a\nout c\nbody { @c = sum(k, 0, 4, @a[@i * 4 + k]) }", &a8, 2));
        assert_eq!(32.0, spec_eval_flops());
        assert_eq!("2,-2,2147483520,-2147483648", one("in a\nout c int\nbody { @c = int(@a) }", &[2.7, -2.7, 3e9, -3e9], 4));
        assert_eq!("NaN,NaN,6,8", one("in p vec2\nout q vec2\nguard { @i < n and @p.x > 2 }\nbody { @q = @p * 2 }", &[1.0, 2.0, 3.0, 4.0], 2));
        assert_eq!("-14,2147483648", one("in a int\nout m atomic 2\nbody { @m[0] min= @a * 2 }", &[3.0, -7.0, 9.0], 3));
        assert_eq!("0.25,0.75,0", one("in a\nout c\nbody { @c = fract(@a) }", &[1.25, -1.25, 3.0], 3));
        assert_eq!("0,1,1", one("in a\nout c\nbody { @c = step(1, @a) }", &[0.5, 1.0, 2.0], 3));
        assert_eq!("0,0.5,1", one("in a\nout c\nbody { @c = clamp(@a, 0, 1) }", &[-1.0, 0.5, 2.0], 3));
        assert_eq!("0,2.5,10", one("in a\nout c\nbody { @c = mix(0, 10, @a) }", &[0.0, 0.25, 1.0], 3));
        assert_eq!("0.15625,0.5,0.84375", one("in a\nout c\nbody { @c = smoothstep(0, 4, @a) }", &[1.0, 2.0, 3.0], 3));
        assert_eq!("0,2,2,0,-2,3", one("in a\nout c\nbody { @c = round(@a) }", &[0.5, 1.5, 2.5, -0.5, -1.5, f64::from(2.6f32)], 6));
        let a512: Vec<f64> = (0..512u16).map(f64::from).collect();
        let rev = spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l] = @a }\nbody { @c = @t[255 - @l] }", &a512, &[512.0], 512, &[]);
        assert_eq!((255.0, 0.0, 511.0, 256.0), (rev[0], rev[255], rev[256], rev[511]));
        // D2.3: within the guard's bounds
        let near = |spec: &str, a: &[f64], want: &[f64], tol: f64| {
            let got = spec_eval(spec.as_bytes(), a, &[f64_of_usize(a.len())], a.len(), &[]);
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() <= tol, "{spec}: {g} vs {w}");
            }
        };
        let a4 = [0.5, 1.0, 2.0, 3.0];
        near("in a\nout c\nbody { @c = sin(@a) }", &a4, &[0.479425539, 0.841470985, 0.909297427, 0.141120008], 1e-5);
        near("in a\nout c\nbody { @c = exp(@a) }", &a4, &[1.648721271, 2.718281828, 7.389056099, 20.085536923], 1e-5);
        near("in a\nout c\nbody { @c = pow(@a, 1.5) }", &a4, &[0.353553391, 1.0, 2.828427125, 5.196152423], 1e-5);
        near("in a\nout c\nbody { @c = acos(@a / 4) }", &a4, &[1.445468496, 1.318116072, 1.047197551, 0.722734248], 1e-5);
        near(
            "in x\nout y\nbody { @y = 0.5 * @x * (1 + tanh(0.7978845608 * @x * (1 + 0.044715 * @x * @x))) }",
            &[-3.0, -0.5, 0.0, 0.5, 3.0],
            &[-0.003_637_433_052_062_988_3, -0.154_285_997_152_328_5, 0.0, 0.345_714_002_847_671_5, 2.996_362_686_157_226_6],
            1e-6,
        );
        near("in a\nout c\nbody { @c = inversesqrt(@a) }", &[0.25, 2.0, 16.0], &[2.0, 0.707_106_769_084_930_4, 0.25], 0.0);
        // D2.4
        assert_eq!(1, spec_sanitize_next());
        assert!(spec_eval(b"in a\nout c", &[1.0], &[1.0], 1, &[]).is_empty());
        let race = spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l % 4] = @a }\nbody { @c = @t[0] }", &a512, &[512.0], 512, &[]);
        assert_eq!((252.0, 508.0, 504.0, 4.0), (race[0], race[511], sanitize_count(0), sanitize_line(0)));
        assert_eq!(
            l("race: line 4, a stage: threads 0 and 4 of group 0 both write slot 0 of @t; the device keeps any one of the writes (504 writes collided)").into_bytes(),
            sanitize_report()
        );
        spec_sanitize_next();
        spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l % 4] = 1 }\nbody { @c = @t[0] }", &a512[..256], &[256.0], 256, &[]);
        assert_eq!(
            l("race: line 4, a stage: threads 0 and 4 of group 0 both write slot 0 of @t; the device keeps any one of the writes (252 writes collided, each with the same value, so the answer does not depend on it)").into_bytes(),
            sanitize_report()
        );
        let neg: Vec<f64> = (0..256u16).map(|k| -1.0 - f64::from(k)).collect();
        spec_sanitize_next();
        let mx = spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l % 128] = @a }\nreduce t max\nbody { @c = @t[0] }", &neg, &[256.0], 256, &[]);
        assert_eq!(0.0, mx[0]);
        assert_eq!(
            (l("race: line 4, a stage: threads 0 and 128 of group 0 both write slot 0 of @t; the device keeps any one of the writes (128 writes collided)")
                + &l("unwritten: line 5, a reduce: thread 128 of group 0 reads slot 128 of @t, which no stage wrote; it reads the 0 the kernel filled (128 reads)"))
            .into_bytes(),
            sanitize_report()
        );
        spec_sanitize_next();
        spec_eval(b"in a\nout c\nshared t 256\nstage { @t[@l * 2] = @a }\nreduce t sum\nbody { @c = @t[0] }", &neg, &[256.0], 256, &[]);
        assert_eq!(
            l("dropped: line 4, a stage: thread 128 of group 0 writes slot 256 of @t, which holds 256; the write is dropped (128 writes dropped)").into_bytes(),
            sanitize_report()
        );
        // D2.5
        let w = b"in a\nscalar w\nout c\nwidth w\nbody { @c = @a }";
        assert!(spec_eval(w, &a512[..256], &[256.0], 100, &[16.0]).is_empty());
        assert_eq!(b"100 elements are not whole 16-row tiles of width 16".to_vec(), last_error());
        let dp = b"in a\nscalar w\nscalar d\nout c\nwidth w\ndepth d\nbody { @c = @slice + @a * 0 }";
        let a2048: Vec<f64> = (0..2048u16).map(f64::from).collect();
        assert!(spec_eval(dp, &a2048, &[2048.0], 1536, &[32.0, 2.0]).is_empty());
        assert_eq!(b"1536 elements are not 2 whole slices of 16-row tiles of width 32".to_vec(), last_error());
        assert!(spec_eval(b"in a\nout c\nbody { @c = @a }", &[1.0, 2.0], &[1.0, 1.0], 1, &[]).is_empty());
        assert!(last_error().is_empty());
        // D2.6
        assert_eq!(
            frag("color base\nscalar glow\nbody { @out = base * (1.0 + glow * @normal.y) }"),
            shader(" c_base : vec4<f32>, s_glow : f32", &[], &["base"], "m.c_base.a", "", "lc_base * (1.0 + m.s_glow * f_normal.y)")
        );
        assert_eq!(
            frag("color tint\ntexture mask\nbody { let k = sample(mask, @uv); @out = tint * k.r }"),
            shader(" c_tint : vec4<f32>", &["mask"], &["tint"], "m.c_tint.a", &l("  let v_k = textureSample(t_mask, sm_mask, f_uv);"), "lc_tint * v_k.r")
        );
        assert_eq!(frag("body { @out = @color }"), shader(" unused : f32", &[], &[], "m.unused", "", "f_color"));
        for (spec, said) in [
            ("color base\nbody { @out = base.q }", "'q' is not a swizzle (use x y z w or r g b a)"),
            ("color base\nbody { @out = base $ 2.0 }", "character '$' is not part of the material language"),
            ("color base\n", "no body (ForEachFragment missing)"),
            ("scalar s\nbody { @out = s.x }", "'s' is a scalar -- it has no components to swizzle"),
            ("texture t\nbody { @out = t }", "'t' is a texture -- read it with sample(t, @uv)"),
            ("body { @out = @color; let k = 1.0 }", "'@out' must be the LAST statement"),
            ("body { let k = 1.0 }", "no '@out = ...' -- a material must produce a colour"),
            ("color a\ncolor b\ncolor c\ncolor d\ncolor e\ncolor f\ncolor g\nbody { @out = a }", "too many colours (max 6)"),
            ("texture t\nbody { @out = sample(u, @uv) }", "'u' is not a declared texture (say 'texture u')"),
            ("body { @out = sqrt 2.0 }", "function 'sqrt' needs '('"),
        ] {
            assert_eq!(format!("|{said}"), ferr(spec), "{spec}");
        }
        // D2.7
        let v = "vec4(1, 2, 3, 4)";
        let mut e = String::from(v);
        for _ in 0..16 {
            e = format!("{v} + ({e})");
        }
        assert_eq!("17,17", one(&format!("in a\nout c\nbody {{ @c = ({e}).x + @a * 0 }}"), &[0.0, 0.0], 2));
        let lt = (0..158).fold(String::from("1.0"), |s, _| s + " + 1.0");
        let body: String = (1..=8).map(|k| format!("let x{k} = {lt}; ")).collect();
        let lets: String = (1..=8).map(|k| l(&format!("  let v_x{k} = {lt};"))).collect();
        let big = frag(&format!("color base\nbody {{ {body}@out = base * x8 }}"));
        assert_eq!(big, shader(" c_base : vec4<f32>", &[], &["base"], "m.c_base.a", &lets, "lc_base * v_x8"));
        assert!(big.len() > 8192);
    }

    #[test]
    fn the_fragment_stage() {
        let _t = turn();
        let w = String::from_utf8(crate::wgsl_fragment::wgsl_fragment(b"color base\nscalar glow\nbody { @out = base * (1.0 + glow * @normal.y) }")).expect("ASCII");
        assert!(w.contains("let stz_out = lc_base * (1.0 + m.s_glow * f_normal.y);") && w.contains("stzToSrgb3(stz_out.rgb)"));
        assert!(w.contains("@vertex") && w.contains("@fragment") && w.contains("f_lambert"));
        for c in [
            "color base\nbody { @out = @gloss }",
            "color base\nbody { @out = base.q }",
            "color base\nbody { @out = missing * 2.0 }",
            "color base\nbody { @c = base }",
            "color base\nbody { @out = @out }",
            "color base\nbody { @out = base $ 2.0 }",
            "color base\n",
        ] {
            assert!(crate::wgsl_fragment::fragment(c.as_bytes()).is_err(), "{c}");
        }
        let w = crate::wgsl_fragment::wgsl_fragment(b"color base\nbody { @out = base * inversesqrt(2.0) }");
        assert!(String::from_utf8_lossy(&w).contains("inverseSqrt(2.0)"));
    }
}
