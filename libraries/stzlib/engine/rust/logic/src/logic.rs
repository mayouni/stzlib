//! Tier 1 of the logic group: rules evaluated bottom-up to a fixed point (Datalog). A program is facts and rules over
//! constants -- `edge(a, b).`, `path(X, Z) :- path(X, Y), edge(Y, Z).` -- evaluated semi-naively (each round joins every
//! rule only against the facts new since the round before), with stratified negation (`not p(X)` only when p is
//! complete in an earlier layer) and comparisons (`<`, `>`, `<=`, `>=`, `=`, `!=`) that filter bound values.
//!
//! The court reads a program and refuses it, with a named reason, before anything runs: LOGIC-SYNTAX (line and
//! column given), LOGIC-UNSAFE-HEAD, LOGIC-UNSAFE-NEGATION, LOGIC-UNSAFE-COMPARISON, LOGIC-NEGATION-CYCLE,
//! LOGIC-ARITY, LOGIC-ARITY-LIMIT, LOGIC-BUDGET-UNREADABLE; and the run refuses past its fact budget, keeping what it
//! had (LOGIC-BUDGET-EXCEEDED). Every derived fact records its first derivation, so a proof can be shown.
//!
//! Ported from `engine/src/logic.zig` (stzlib 9f08c4dec) function for function, with the parts of its bridge
//! `ring_bridge_logic.zig` that read a program (facts, proof, stat, predicates, rules). The facts come out in the
//! order the Zig finds them: the same plan of each rule, the same join order, the same pending list flushed after
//! each rule. The Zig's hash maps are only ever probed, never iterated for an answer (its index maps are keyed by a
//! hash of the bound columns and filtered by `matches`; here too every map is keyed by a 64-bit hash of the columns
//! it holds, and a candidate is compared column by column before it counts), so Rust's maps answer the same.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * `bytes` and `peakbytes` are the bytes this program's containers hold (their capacities), noted after each load,
//!   check, added facts and run and at the end of every round -- the Zig counts what its allocator hands out
//!   (common.rs says why); the figures are of the same order, never equal;
//! * a proof is answered as rows built directly, never as text split at `|` and at line ends: the Zig bridge splits
//!   its proof text, so a fact whose symbol holds `|` or a line end (a quoted text, or a value of added facts) comes
//!   back cut into the wrong fields; here every row is whole;
//! * a clause that begins with an unclosed text near the start of a program (`"ab`) is refused LOGIC-SYNTAX: the Zig
//!   computes the clause's start as `i - text.len` before it checks the token, with the 16 bytes of "an unclosed
//!   text" against an `i` below 16, an overflow that stops the host in a safe build;
//! * a rule with more than 64 premises or more than 256 variables is evaluated: the Zig plans a rule in fixed buffers
//!   of 64 steps and 256 variables, past which it stops the host;
//! * a proof is walked with a stack of its own, never by recursion, so a long chain of derivations cannot exhaust the
//!   host's stack (the lines, their order and the 10,000-line cut are the Zig's).

use crate::common::{Counting, Edge, Graph, NONE, is_ident, parse_num, texts_bytes, vec_bytes, write_sym};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::time::Instant;

pub const MAX_ARITY: u32 = 32;
pub const DEFAULT_BUDGET: u64 = 1_000_000;
pub const MAX_BUDGET: u64 = 1_000_000_000;
const MAX_BUDGET_F: f64 = 1_000_000_000.0;

/// The most proof lines one answer holds (the bridge's figure).
const PROOF_LINES: u32 = 10_000;

// ---------------------------------------------------------------- program form

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    None,
    Syntax,
    UnsafeHead,
    UnsafeNegation,
    UnsafeComparison,
    NegationCycle,
    Arity,
    ArityLimit,
    BudgetUnreadable,
    BudgetExceeded,
    NoMemory,
}

impl Code {
    pub const COUNT: usize = 11;
    const ALL: [Code; 11] = [
        Code::None,
        Code::Syntax,
        Code::UnsafeHead,
        Code::UnsafeNegation,
        Code::UnsafeComparison,
        Code::NegationCycle,
        Code::Arity,
        Code::ArityLimit,
        Code::BudgetUnreadable,
        Code::BudgetExceeded,
        Code::NoMemory,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Code::None => "",
            Code::Syntax => "LOGIC-SYNTAX",
            Code::UnsafeHead => "LOGIC-UNSAFE-HEAD",
            Code::UnsafeNegation => "LOGIC-UNSAFE-NEGATION",
            Code::UnsafeComparison => "LOGIC-UNSAFE-COMPARISON",
            Code::NegationCycle => "LOGIC-NEGATION-CYCLE",
            Code::Arity => "LOGIC-ARITY",
            Code::ArityLimit => "LOGIC-ARITY-LIMIT",
            Code::BudgetUnreadable => "LOGIC-BUDGET-UNREADABLE",
            Code::BudgetExceeded => "LOGIC-BUDGET-EXCEEDED",
            Code::NoMemory => "LOGIC-NO-MEMORY",
        }
    }

    /// The refusal's number, as the bridge answers it (0 = accepted).
    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(n: usize) -> Option<Code> {
        Code::ALL.get(n).copied()
    }
}

// ---------------------------------------------------------------- small conversions

fn uz(x: u32) -> usize {
    // u32 to usize widens on every target this library is built for (64-bit)
    usize::try_from(x).unwrap_or(usize::MAX)
}

fn u32_of(x: usize) -> u32 {
    u32::try_from(x).unwrap_or(NONE)
}

fn u64_of(x: usize) -> u64 {
    u64::try_from(x).unwrap_or(u64::MAX)
}

/// Zig's `@floatFromInt` of a u64: the nearest double. The high half times 2^32 is exact, so the one addition rounds
/// the exact sum once.
fn float_of(x: u64) -> f64 {
    let hi = u32::try_from(x >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(x & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A double that is a whole number from 0 below 2^64, as that u64 (the seam's reading).
fn exact_u64(f: f64) -> Option<u64> {
    crate::common::whole_u64(f)
}

/// Bit i of a mask (0 past bit 31; an arity is at most 32, so i never passes 31).
fn bit(i: usize) -> u32 {
    u32::try_from(i).ok().and_then(|s| 1u32.checked_shl(s)).unwrap_or(0)
}

fn plural(n: u32) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn is_anon(name: &[u8]) -> bool {
    name.first() == Some(&b'_')
}

/// A message built of byte pieces: a symbol is written as its bytes, whatever they are.
struct Msg(Vec<u8>);

impl Msg {
    fn new() -> Msg {
        Msg(Vec::new())
    }
    fn s(mut self, x: &[u8]) -> Msg {
        self.0.extend_from_slice(x);
        self
    }
    fn t(mut self, x: &str) -> Msg {
        self.0.extend_from_slice(x.as_bytes());
        self
    }
    fn d(mut self, x: impl std::fmt::Display) -> Msg {
        self.0.extend_from_slice(x.to_string().as_bytes());
        self
    }
}

#[derive(Clone, Copy)]
struct Term {
    is_var: bool,
    id: u32, // variable number within the rule, or a symbol id
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pos,
    Neg,
    Cmp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

struct Lit {
    kind: Kind,
    pred: u32, // predicate id (pos, neg)
    args: Vec<Term>,
    op: Op,
    line: u32,
}

struct Rule {
    head_pred: u32,
    head: Vec<Term>,
    body: Vec<Lit>,
    nvars: u32,
    var_names: Vec<Vec<u8>>,
    text: Vec<u8>,
    line: u32,
}

// ---------------------------------------------------------------- relations

// ---------------------------------------------------------------- tuple hashes

/// A map whose key is already a hash: the hasher hands the key on unchanged.
#[derive(Default)]
struct KeyIsHash(u64);

impl Hasher for KeyIsHash {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = mix(self.0, u32::from(b));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

type HashKeyed<V> = HashMap<u64, V, BuildHasherDefault<KeyIsHash>>;

const SEED: u64 = 0x51ab_7e11_9e37_79b9;

/// One value into a running hash (multiply, then fold the high bits down, so both ends of the word vary).
fn mix(h: u64, v: u32) -> u64 {
    let x = (h ^ u64::from(v)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^ (x >> 29)
}

/// The hash of the columns of `t` named in `mask`, in column order.
fn hash_cols(t: &[u32], mask: u32) -> u64 {
    let mut h = SEED;
    for (i, &v) in t.iter().enumerate() {
        if mask & bit(i) != 0 {
            h = mix(h, v);
        }
    }
    h
}

/// Every column of a tuple (an arity is at most 32).
const ALL: u32 = u32::MAX;

/// A set of distinct tuples held in a flat list: a hash leads to the newest tuple with that hash, and each tuple to
/// the one before it with the same hash (NONE ends the chain).
#[derive(Default)]
struct TupleSet {
    head: HashKeyed<u32>,
    next: Vec<u32>,
}

impl TupleSet {
    fn clear(&mut self) {
        self.head.clear();
        self.next.clear();
    }

    /// The position of `t` in `data` (tuples of width `a`), if it is held.
    fn find(&self, data: &[u32], a: usize, t: &[u32]) -> Option<u32> {
        let mut i = *self.head.get(&hash_cols(t, ALL))?;
        while i != NONE {
            let s = uz(i) * a;
            if data[s..s + a] == *t {
                return Some(i);
            }
            i = self.next[uz(i)];
        }
        None
    }

    /// Note that the tuple at position `i` (the next one, `i` = the count so far) is `t`, which is not held yet.
    fn add(&mut self, i: u32, t: &[u32]) {
        let before = self.head.insert(hash_cols(t, ALL), i).unwrap_or(NONE);
        self.next.push(before);
    }

    fn bytes(&self) -> usize {
        self.head.capacity().saturating_mul(std::mem::size_of::<(u64, u32)>()).saturating_add(vec_bytes(&self.next))
    }
}

/// The tuples of a relation by a hash of the columns in `mask`, each list ascending; a list may hold a tuple of
/// another key with the same hash, so a reader compares the columns.
struct Index {
    mask: u32,
    upto: u32,
    map: HashKeyed<Vec<u32>>,
}

#[derive(Clone, Copy)]
struct Prov {
    rule: u32,
    prem: u32,
    n: u32,
}

#[derive(Clone, Copy)]
struct PremRef {
    rel: u32,
    idx: u32,
}

struct Relation {
    name: Vec<u8>,
    arity: u32,
    data: Vec<u32>,
    count: u32,
    set: TupleSet,
    base: Vec<u32>,
    base_set: TupleSet,
    nbase: u32,
    indexes: Vec<Index>,
    prov: Vec<Prov>,
    line: u32, // where it was first used (for LOGIC-ARITY)
}

impl Relation {
    fn tuple(&self, i: u32) -> &[u32] {
        let a = uz(self.arity);
        let s = uz(i) * a;
        &self.data[s..s + a]
    }

    /// The position of the fact `t`, if it is held.
    fn find(&self, t: &[u32]) -> Option<u32> {
        self.set.find(&self.data, uz(self.arity), t)
    }

    /// Add the fact `t`, which is not held yet; its position is the count before.
    fn push(&mut self, t: &[u32]) {
        self.data.extend_from_slice(t);
        self.set.add(self.count, t);
        self.count += 1;
    }
}

// ---------------------------------------------------------------- the program

pub struct Program {
    counting: Counting,
    syms: Vec<Vec<u8>>,
    nums: Vec<Option<f64>>,
    symmap: HashMap<Vec<u8>, u32>,
    rels: Vec<Relation>,
    relmap: HashMap<Vec<u8>, u32>,
    rules: Vec<Rule>,
    prems: Vec<PremRef>,

    budget: u64,
    budget_declared: bool,
    provenance: bool,

    code: Code,
    msg: Vec<u8>,

    // the last run
    ran: bool,
    rounds: u64,
    strata: u32,
    firings: u64,
    derived: u64,
    run_ns: u64,
}

impl Default for Program {
    fn default() -> Program {
        Program::new()
    }
}

impl Program {
    pub fn new() -> Program {
        let mut p = Program {
            counting: Counting::default(),
            syms: Vec::new(),
            nums: Vec::new(),
            symmap: HashMap::new(),
            rels: Vec::new(),
            relmap: HashMap::new(),
            rules: Vec::new(),
            prems: Vec::new(),
            budget: DEFAULT_BUDGET,
            budget_declared: false,
            provenance: true,
            code: Code::None,
            msg: Vec::new(),
            ran: false,
            rounds: 0,
            strata: 0,
            firings: 0,
            derived: 0,
            run_ns: 0,
        };
        p.note();
        p
    }

    fn fail(&mut self, code: Code, line: u32, body: Msg) -> Code {
        self.code = code;
        self.msg.clear();
        self.msg.extend_from_slice(code.name().as_bytes());
        if line > 0 {
            self.msg.extend_from_slice(format!(" line {line}").as_bytes());
        }
        self.msg.extend_from_slice(b": ");
        self.msg.extend_from_slice(&body.0);
        code
    }

    pub fn error_text(&self) -> &[u8] {
        &self.msg
    }

    /// The bytes the program's containers hold now.
    fn held_bytes(&self) -> usize {
        use std::mem::size_of;
        let mut n = size_of::<Program>();
        let mut add = |x: usize| n = n.saturating_add(x);
        add(texts_bytes(&self.syms));
        add(vec_bytes(&self.nums));
        // the symbol map holds its own copy of every text
        add(self.symmap.capacity().saturating_mul(size_of::<(Vec<u8>, u32)>()));
        add(self.syms.iter().map(Vec::capacity).sum());
        add(vec_bytes(&self.rels));
        add(self.relmap.capacity().saturating_mul(size_of::<(Vec<u8>, u32)>()));
        for r in &self.rels {
            add(r.name.capacity().saturating_mul(2));
            add(vec_bytes(&r.data));
            add(vec_bytes(&r.base));
            add(vec_bytes(&r.prov));
            add(r.set.bytes());
            add(r.base_set.bytes());
            add(vec_bytes(&r.indexes));
            for ix in &r.indexes {
                add(ix.map.capacity().saturating_mul(size_of::<(u64, Vec<u32>)>()));
                add(uz(ix.upto).saturating_mul(4));
            }
        }
        add(vec_bytes(&self.rules));
        for r in &self.rules {
            add(vec_bytes(&r.head));
            add(vec_bytes(&r.body));
            for l in &r.body {
                add(vec_bytes(&l.args));
            }
            add(texts_bytes(&r.var_names));
            add(r.text.capacity());
        }
        add(vec_bytes(&self.prems));
        add(self.msg.capacity());
        n
    }

    /// The bytes held now go into the figures.
    fn note(&mut self) {
        let b = self.held_bytes();
        self.counting.note(b);
    }

    // ---- symbols

    fn intern(&mut self, s: &[u8]) -> u32 {
        if let Some(&id) = self.symmap.get(s) {
            return id;
        }
        let id = u32_of(self.syms.len());
        self.syms.push(s.to_vec());
        self.nums.push(parse_num(s));
        self.symmap.insert(s.to_vec(), id);
        id
    }

    // ---- relations

    fn rel_find(&self, name: &[u8]) -> Option<u32> {
        self.relmap.get(name).copied()
    }

    fn rel_get_or_add(&mut self, name: &[u8], arity: u32, line: u32) -> u32 {
        if let Some(&id) = self.relmap.get(name) {
            return id;
        }
        let id = u32_of(self.rels.len());
        self.rels.push(Relation {
            name: name.to_vec(),
            arity,
            data: Vec::new(),
            count: 0,
            set: TupleSet::default(),
            base: Vec::new(),
            base_set: TupleSet::default(),
            nbase: 0,
            indexes: Vec::new(),
            prov: Vec::new(),
            line,
        });
        self.relmap.insert(name.to_vec(), id);
        id
    }

    fn total_facts(&self) -> u64 {
        self.rels.iter().map(|r| u64::from(r.count)).sum()
    }

    fn total_base(&self) -> u64 {
        self.rels.iter().map(|r| u64::from(r.nbase)).sum()
    }

    /// a base fact; false when it was already there
    fn add_base(&mut self, rid: u32, t: &[u32]) -> bool {
        let r = &mut self.rels[uz(rid)];
        if r.base_set.find(&r.base, uz(r.arity), t).is_some() {
            return false;
        }
        r.base_set.add(r.nbase, t);
        r.base.extend_from_slice(t);
        r.nbase += 1;
        true
    }

    // ---- loading

    pub fn set_budget(&mut self, n: f64) -> Code {
        if !(n >= 1.0) || n > MAX_BUDGET_F || n.floor() != n {
            let m = Msg::new().t("the fact budget must be a whole number from 1 to ").d(MAX_BUDGET);
            return self.fail(Code::BudgetUnreadable, 0, m);
        }
        self.budget = exact_u64(n).unwrap_or(DEFAULT_BUDGET);
        self.budget_declared = true;
        self.code = Code::None;
        Code::None
    }

    /// Parse a program, judge it with everything already loaded, and keep it only if the court accepts it.
    pub fn load(&mut self, text: &[u8]) -> Code {
        let c = self.load_inner(text, true);
        self.note();
        c
    }

    /// The court alone: parse and judge, keep nothing. Judged against what is already loaded.
    pub fn check(&mut self, text: &[u8]) -> Code {
        let c = self.load_inner(text, false);
        self.note();
        c
    }

    fn load_inner(&mut self, text: &[u8], keep: bool) -> Code {
        self.code = Code::None;
        let mut parsed = Parsed::default();
        let mut ps = Parser::new(self, text, &mut parsed);
        if let Some(c) = ps.parse_program() {
            return c;
        }
        if let Some(c) = self.judge(&parsed) {
            return c;
        }
        if keep {
            self.commit(parsed);
        }
        Code::None
    }

    /// Facts of one predicate in bulk: `vals` holds n * arity symbols, in tuple order.
    pub fn add_facts(&mut self, pred: &[u8], arity: u32, vals: &[Vec<u8>]) -> Code {
        let c = self.add_facts_inner(pred, arity, vals);
        self.note();
        c
    }

    fn add_facts_inner(&mut self, pred: &[u8], arity: u32, vals: &[Vec<u8>]) -> Code {
        self.code = Code::None;
        if arity > MAX_ARITY {
            let m = Msg::new().s(pred).t(" has ").d(arity).t(" arguments; the limit is ").d(MAX_ARITY);
            return self.fail(Code::ArityLimit, 0, m);
        }
        let ar = uz(arity);
        if (ar == 0 && !vals.is_empty()) || (ar > 0 && vals.len() % ar != 0) {
            let m = Msg::new().d(vals.len()).t(" values do not make whole facts of arity ").d(arity);
            return self.fail(Code::Syntax, 0, m);
        }
        if !is_ident(pred) {
            let m = Msg::new()
                .t("'")
                .s(pred)
                .t("' is not a predicate name (a lowercase letter, then letters, digits or _)");
            return self.fail(Code::Syntax, 0, m);
        }
        if let Some(id) = self.rel_find(pred) {
            let (ra, rl) = (self.rels[uz(id)].arity, self.rels[uz(id)].line);
            if ra != arity {
                let m = Msg::new()
                    .s(pred)
                    .t(" is used with ")
                    .d(ra)
                    .t(" argument")
                    .t(plural(ra))
                    .t(" (line ")
                    .d(rl)
                    .t(") and with ")
                    .d(arity)
                    .t(" (added facts)");
                return self.fail(Code::Arity, 0, m);
            }
        }
        let n = if ar == 0 { 1 } else { vals.len() / ar };
        if self.total_base().saturating_add(u64_of(n)) > self.budget {
            let m = Msg::new().t("adding ").d(n).t(" facts would pass the fact budget of ").d(self.budget);
            return self.fail(Code::BudgetExceeded, 0, m);
        }
        let rid = self.rel_get_or_add(pred, arity, 0);
        let mut t: Vec<u32> = Vec::with_capacity(ar);
        for i in 0..n {
            t.clear();
            for j in 0..ar {
                let id = self.intern(&vals[i * ar + j]);
                t.push(id);
            }
            self.add_base(rid, &t);
        }
        self.ran = false;
        Code::None
    }

    // ---- the court

    fn judge(&mut self, parsed: &Parsed) -> Option<Code> {
        // arities: what is loaded, then the new program in order
        let mut ar: HashMap<Vec<u8>, (u32, u32)> = HashMap::new();
        for r in &self.rels {
            ar.insert(r.name.clone(), (r.arity, r.line));
        }
        for u in &parsed.uses {
            if u.arity > MAX_ARITY {
                let m = Msg::new().s(&u.name).t(" has ").d(u.arity).t(" arguments; the limit is ").d(MAX_ARITY);
                return Some(self.fail(Code::ArityLimit, u.line, m));
            }
            match ar.get(&u.name) {
                Some(&(n, line)) => {
                    if n != u.arity {
                        let m = Msg::new()
                            .s(&u.name)
                            .t(" is used with ")
                            .d(n)
                            .t(" argument")
                            .t(plural(n))
                            .t(" at line ")
                            .d(line)
                            .t(", and with ")
                            .d(u.arity)
                            .t(" here");
                        return Some(self.fail(Code::Arity, u.line, m));
                    }
                }
                None => {
                    ar.insert(u.name.clone(), (u.arity, u.line));
                }
            }
        }
        if parsed.budget_line > 0 && parsed.budget_bad {
            let m = Msg::new().t("#budget must be followed by a whole number from 1 to ").d(MAX_BUDGET);
            return Some(self.fail(Code::BudgetUnreadable, parsed.budget_line, m));
        }
        // safety, rule by rule
        for r in &parsed.rules {
            let mut bound = vec![false; uz(r.nvars)];
            for l in &r.body {
                if l.kind == Kind::Pos {
                    for t in &l.args {
                        if t.is_var {
                            bound[uz(t.id)] = true;
                        }
                    }
                }
            }
            for t in &r.head {
                if t.is_var && !bound[uz(t.id)] {
                    let nm = &r.var_names[uz(t.id)];
                    if r.body.is_empty() {
                        let m = Msg::new()
                            .t("the fact '")
                            .s(&r.text)
                            .t("' holds a variable, ")
                            .s(nm)
                            .t("; a fact names constants only");
                        return Some(self.fail(Code::UnsafeHead, r.line, m));
                    }
                    if nm.first() == Some(&b'_') {
                        let m = Msg::new().t("'_' in the head of '").s(&r.text).t("' names no value");
                        return Some(self.fail(Code::UnsafeHead, r.line, m));
                    }
                    let m = Msg::new().s(nm).t(" in the head of '").s(&r.text).t("' is bound by no positive premise");
                    return Some(self.fail(Code::UnsafeHead, r.line, m));
                }
            }
            for l in &r.body {
                match l.kind {
                    Kind::Pos => {}
                    Kind::Neg => {
                        for t in &l.args {
                            if t.is_var && !bound[uz(t.id)] && !is_anon(&r.var_names[uz(t.id)]) {
                                let m = Msg::new()
                                    .s(&r.var_names[uz(t.id)])
                                    .t(" under 'not' in '")
                                    .s(&r.text)
                                    .t("' is bound by no positive premise");
                                return Some(self.fail(Code::UnsafeNegation, l.line, m));
                            }
                        }
                    }
                    Kind::Cmp => {
                        for t in &l.args {
                            if t.is_var && !bound[uz(t.id)] {
                                if is_anon(&r.var_names[uz(t.id)]) {
                                    let m = Msg::new().t("'_' in a comparison in '").s(&r.text).t("' names no value");
                                    return Some(self.fail(Code::UnsafeComparison, l.line, m));
                                }
                                let m = Msg::new()
                                    .s(&r.var_names[uz(t.id)])
                                    .t(" in a comparison in '")
                                    .s(&r.text)
                                    .t("' is bound by no positive premise");
                                return Some(self.fail(Code::UnsafeComparison, l.line, m));
                            }
                        }
                    }
                }
            }
        }
        // layering: no recursion through negation, over every rule loaded and new
        self.judge_strata(parsed)
    }

    /// Strongly connected components of the predicate graph; a negative edge inside one is recursion through negation.
    fn judge_strata(&mut self, parsed: &Parsed) -> Option<Code> {
        let mut names: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut list: Vec<Vec<u8>> = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        // the Zig writes an out-of-memory refusal here and clears it at once: the program's code and text are empty
        self.code = Code::None;
        self.msg.clear();
        for r in &self.rules {
            let head = &self.rels[uz(r.head_pred)].name;
            collect_edges(&mut names, &mut list, &mut edges, head, r, |p| &self.rels[uz(p)].name);
        }
        for r in &parsed.rules {
            let head = &parsed.pnames[uz(r.head_pred)];
            collect_edges(&mut names, &mut list, &mut edges, head, r, |p| &parsed.pnames[uz(p)]);
        }
        let g = Graph::build(list.len(), &edges);
        for e in &edges {
            if e.neg && g.comp[uz(e.from)] == g.comp[uz(e.to)] {
                let to = list[uz(e.to)].clone();
                let from = list[uz(e.from)].clone();
                if e.from == e.to {
                    let m = Msg::new()
                        .s(&to)
                        .t(" depends on 'not ")
                        .s(&from)
                        .t("', itself: recursion through negation has no layering");
                    return Some(self.fail(Code::NegationCycle, e.line, m));
                }
                let m = Msg::new()
                    .s(&to)
                    .t(" depends on 'not ")
                    .s(&from)
                    .t("', and ")
                    .s(&from)
                    .t(" depends on ")
                    .s(&to)
                    .t(" again: recursion through negation has no layering");
                return Some(self.fail(Code::NegationCycle, e.line, m));
            }
        }
        None
    }

    fn commit(&mut self, parsed: Parsed) {
        // relations for every use, in order of first use
        for u in &parsed.uses {
            self.rel_get_or_add(&u.name, u.arity, u.line);
        }
        if parsed.budget_line > 0 {
            self.budget = parsed.budget;
            self.budget_declared = true;
        }
        let Parsed { rules, pnames, .. } = parsed;
        for mut r in rules {
            // the parser kept predicate names; map them to relation ids now
            r.head_pred = self.rel_find(&pnames[uz(r.head_pred)]).unwrap_or(NONE);
            for l in &mut r.body {
                if l.kind != Kind::Cmp {
                    l.pred = self.rel_find(&pnames[uz(l.pred)]).unwrap_or(NONE);
                }
            }
            if r.body.is_empty() {
                let t: Vec<u32> = r.head.iter().map(|x| x.id).collect();
                self.add_base(r.head_pred, &t);
            } else {
                self.rules.push(r);
            }
        }
        self.ran = false;
    }

    // ---- the run

    pub fn run(&mut self) -> Code {
        let t0 = Instant::now();
        let c = self.run_inner();
        self.run_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.note();
        c
    }

    fn run_inner(&mut self) -> Code {
        self.code = Code::None;
        self.msg.clear();
        self.rounds = 0;
        self.firings = 0;
        self.derived = 0;
        self.strata = 0;
        self.ran = true;
        self.prems.clear();
        // start from the base facts
        if self.total_base() > self.budget {
            let m = Msg::new()
                .t("the ")
                .d(self.total_base())
                .t(" given facts pass the fact budget of ")
                .d(self.budget);
            return self.fail(Code::BudgetExceeded, 0, m);
        }
        let provenance = self.provenance;
        for r in &mut self.rels {
            r.data.clear();
            r.set.clear();
            r.prov.clear();
            r.count = 0;
            for ix in &mut r.indexes {
                ix.map.clear();
                ix.upto = 0;
            }
            r.data.extend_from_slice(&r.base);
            let a = uz(r.arity);
            let mut i: u32 = 0;
            while i < r.nbase {
                let s = uz(i) * a;
                r.set.add(i, &r.base[s..s + a]);
                if provenance {
                    r.prov.push(Prov { rule: NONE, prem: 0, n: 0 });
                }
                i += 1;
            }
            r.count = r.nbase;
        }
        // the rules are read, never changed, while the run adds facts: they are held apart for it
        let rules = std::mem::take(&mut self.rules);
        let mut ev = Eval::new(self, &rules);
        let c = ev.run_all(self, &rules);
        self.rules = rules;
        c
    }

    // ---- reading

    pub fn has(&mut self, pred: &[u8], args: &[Vec<u8>]) -> bool {
        self.find_fact(pred, args).is_some()
    }

    fn find_fact(&self, pred: &[u8], args: &[Vec<u8>]) -> Option<PremRef> {
        let rid = self.rel_find(pred)?;
        let r = &self.rels[uz(rid)];
        if uz(r.arity) != args.len() {
            return None;
        }
        let mut t: Vec<u32> = Vec::with_capacity(args.len());
        for s in args {
            t.push(*self.symmap.get(s.as_slice())?);
        }
        let k = r.find(&t)?;
        Some(PremRef { rel: rid, idx: k })
    }

    pub fn count_of(&self, pred: &[u8]) -> u32 {
        match self.rel_find(pred) {
            Some(rid) => self.rels[uz(rid)].count,
            None => 0,
        }
    }

    /// "name(a, b)" for a fact
    fn fact_text(&self, rf: PremRef, w: &mut Vec<u8>) {
        let r = &self.rels[uz(rf.rel)];
        w.extend_from_slice(&r.name);
        if r.arity == 0 {
            return;
        }
        w.push(b'(');
        for (i, &s) in r.tuple(rf.idx).iter().enumerate() {
            if i > 0 {
                w.extend_from_slice(b", ");
            }
            write_sym(&self.syms[uz(s)], w);
        }
        w.push(b')');
    }

    fn prov_of(&self, rf: PremRef) -> Option<Prov> {
        self.rels[uz(rf.rel)].prov.get(uz(rf.idx)).copied()
    }

    /// The facts of `pred`, each a list of its symbols' texts, in the order they were found.
    pub fn facts(&self, pred: &[u8]) -> Vec<Vec<Vec<u8>>> {
        let Some(rid) = self.rel_find(pred) else { return Vec::new() };
        let r = &self.rels[uz(rid)];
        let mut out = Vec::with_capacity(uz(r.count));
        let mut i: u32 = 0;
        while i < r.count {
            out.push(r.tuple(i).iter().map(|&s| self.syms[uz(s)].clone()).collect());
            i += 1;
        }
        out
    }

    /// The proof of one fact as rows [ depth, fact, how ], how = "given", "rule N: text", "shown above" or "no
    /// provenance kept"; [] when the fact is not held.
    pub fn proof(&mut self, pred: &[u8], args: &[Vec<u8>]) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
        match self.find_fact(pred, args) {
            Some(rf) => self.proof_rows(rf, PROOF_LINES),
            None => Vec::new(),
        }
    }

    /// The proof's lines in the Zig's order: each fact, then the proofs of its premises in body order; a derived fact
    /// met again is "shown above"; at most `max_lines` lines.
    fn proof_rows(&self, rf: PremRef, max_lines: u32) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
        let mut rows = Vec::new();
        let mut seen: HashSet<u64> = HashSet::new();
        let mut n: u32 = 0;
        let mut stack: Vec<(PremRef, u32)> = vec![(rf, 0)];
        while let Some((r, depth)) = stack.pop() {
            if n >= max_lines {
                break;
            }
            n += 1;
            let mut fact = Vec::new();
            self.fact_text(r, &mut fact);
            let key = (u64::from(r.rel) << 32) | u64::from(r.idx);
            let Some(pv) = self.prov_of(r) else {
                rows.push((depth, fact, b"no provenance kept".to_vec()));
                continue;
            };
            if pv.rule == NONE {
                rows.push((depth, fact, b"given".to_vec()));
                continue;
            }
            if seen.contains(&key) {
                rows.push((depth, fact, b"shown above".to_vec()));
                continue;
            }
            seen.insert(key);
            let rule = &self.rules[uz(pv.rule)];
            let how = Msg::new().t("rule ").d(u64::from(pv.rule) + 1).t(": ").s(&rule.text).0;
            rows.push((depth, fact, how));
            let mut i = pv.n;
            while i > 0 {
                i -= 1;
                stack.push((self.prems[uz(pv.prem + i)], depth + 1));
            }
        }
        rows
    }

    /// The proof as the Zig writes it: lines "depth|fact|how".
    #[cfg(test)]
    fn proof_lines(&self, rf: PremRef, max_lines: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for (d, f, h) in self.proof_rows(rf, max_lines) {
            out.extend_from_slice(format!("{d}|").as_bytes());
            out.extend_from_slice(&f);
            out.push(b'|');
            out.extend_from_slice(&h);
            out.push(b'\n');
        }
        out
    }

    /// One figure of the program or its last run; -1 for an unknown name.
    pub fn stat(&self, name: &[u8]) -> f64 {
        let eq = |w: &str| name.eq_ignore_ascii_case(w.as_bytes());
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        if eq("rounds") {
            float_of(self.rounds)
        } else if eq("strata") {
            f64::from(self.strata)
        } else if eq("firings") {
            float_of(self.firings)
        } else if eq("derived") {
            float_of(self.derived)
        } else if eq("facts") {
            float_of(self.total_facts())
        } else if eq("given") {
            float_of(self.total_base())
        } else if eq("rules") {
            float_of(u64_of(self.rules.len()))
        } else if eq("budget") {
            float_of(self.budget)
        } else if eq("budgetdeclared") {
            flag(self.budget_declared)
        } else if eq("provenance") {
            flag(self.provenance)
        } else if eq("ran") {
            flag(self.ran)
        } else if eq("runns") {
            float_of(self.run_ns)
        } else if eq("peakbytes") {
            float_of(u64_of(self.counting.peak))
        } else if eq("bytes") {
            float_of(u64_of(self.counting.now))
        } else {
            -1.0
        }
    }

    /// Peak bytes start again from the bytes held now (to measure one run).
    pub fn reset_peak(&mut self) {
        self.counting.reset_peak();
    }

    pub fn set_provenance(&mut self, on: i32) {
        self.provenance = on != 0;
        self.ran = false;
    }

    /// Every predicate in order of first use: its name, arity, facts held, and the rules whose head it is.
    pub fn predicates(&self) -> Vec<(Vec<u8>, u32, u32, u32)> {
        self.rels
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let nr = self.rules.iter().filter(|rl| uz(rl.head_pred) == i).count();
                (r.name.clone(), r.arity, r.count, u32_of(nr))
            })
            .collect()
    }

    /// The rules as written, in order (rule N of a proof is the Nth).
    pub fn rules(&self) -> Vec<Vec<u8>> {
        self.rules.iter().map(|r| r.text.clone()).collect()
    }
}

// ---------------------------------------------------------------- stratification graph

fn name_id(names: &mut HashMap<Vec<u8>, u32>, list: &mut Vec<Vec<u8>>, n: &[u8]) -> u32 {
    if let Some(&id) = names.get(n) {
        return id;
    }
    let id = u32_of(list.len());
    list.push(n.to_vec());
    names.insert(n.to_vec(), id);
    id
}

fn collect_edges<'n>(
    names: &mut HashMap<Vec<u8>, u32>,
    list: &mut Vec<Vec<u8>>,
    edges: &mut Vec<Edge>,
    head: &[u8],
    r: &Rule,
    pred_name: impl Fn(u32) -> &'n Vec<u8>,
) {
    let h = name_id(names, list, head);
    for l in &r.body {
        if l.kind == Kind::Cmp {
            continue;
        }
        let b = name_id(names, list, pred_name(l.pred));
        edges.push(Edge { from: b, to: h, neg: l.kind == Kind::Neg, line: l.line });
    }
}

// ---------------------------------------------------------------- parser

struct Use {
    name: Vec<u8>,
    arity: u32,
    line: u32,
}

#[derive(Default)]
struct Parsed {
    rules: Vec<Rule>,
    pnames: Vec<Vec<u8>>, // predicate names by parse-local id
    uses: Vec<Use>,
    budget: u64,
    budget_line: u32,
    budget_bad: bool,
}

impl Parsed {
    fn pid(&mut self, name: &[u8], arity: u32, line: u32) -> u32 {
        for (i, n) in self.pnames.iter().enumerate() {
            if n.as_slice() == name {
                // record every distinct arity once, so the court sees a mismatch
                if self.uses.iter().any(|u| u.name.as_slice() == name && u.arity == arity) {
                    return u32_of(i);
                }
                self.uses.push(Use { name: n.clone(), arity, line });
                return u32_of(i);
            }
        }
        self.pnames.push(name.to_vec());
        self.uses.push(Use { name: name.to_vec(), arity, line });
        u32_of(self.pnames.len() - 1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tok {
    Ident,
    Variable,
    Number,
    Str,
    LParen,
    RParen,
    Comma,
    Dot,
    Implies,
    Op,
    KwNot,
    Directive,
    Eof,
    Bad,
}

struct Parser<'a> {
    p: &'a mut Program,
    src: &'a [u8],
    out: &'a mut Parsed,
    i: usize,
    line: u32,
    col_start: usize,
    // current token
    tok: Tok,
    tline: u32,
    tcol: usize,
    text: Vec<u8>,
    op: Op,
    // the rule being built
    vnames: Vec<Vec<u8>>,
}

/// What an error quotes for the current token: its text, or "the end of the text" at the end.
fn shown(tok: Tok, text: &[u8]) -> Vec<u8> {
    if tok == Tok::Eof { b"the end of the text".to_vec() } else { text.to_vec() }
}

fn trim(s: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(*c, b' ' | b'\t' | b'\r' | b'\n');
    let a = s.iter().position(|c| !ws(c)).unwrap_or(s.len());
    let b = s.iter().rposition(|c| !ws(c)).map_or(a, |x| x + 1);
    &s[a..b.max(a)]
}

impl<'a> Parser<'a> {
    fn new(p: &'a mut Program, src: &'a [u8], out: &'a mut Parsed) -> Parser<'a> {
        Parser {
            p,
            src,
            out,
            i: 0,
            line: 1,
            col_start: 0,
            tok: Tok::Eof,
            tline: 1,
            tcol: 1,
            text: Vec::new(),
            op: Op::Eq,
            vnames: Vec::new(),
        }
    }

    fn err(&mut self, body: Msg) -> Code {
        self.p.code = Code::Syntax;
        self.p.msg.clear();
        self.p.msg.extend_from_slice(format!("LOGIC-SYNTAX line {} column {}: ", self.tline, self.tcol).as_bytes());
        self.p.msg.extend_from_slice(&body.0);
        Code::Syntax
    }

    fn skip(&mut self) {
        let s = self.src;
        while self.i < s.len() {
            let c = s[self.i];
            if c == b'\n' {
                self.line += 1;
                self.i += 1;
                self.col_start = self.i;
            } else if c == b' ' || c == b'\t' || c == b'\r' {
                self.i += 1;
            } else if c == b'%' || (c == b'/' && self.i + 1 < s.len() && s[self.i + 1] == b'/') {
                while self.i < s.len() && s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    fn next(&mut self) {
        self.skip();
        self.tline = self.line;
        self.tcol = self.i - self.col_start + 1;
        let s = self.src;
        if self.i >= s.len() {
            self.tok = Tok::Eof;
            self.text.clear();
            return;
        }
        let c = s[self.i];
        let st = self.i;
        if c.is_ascii_alphabetic() || c == b'_' {
            while self.i < s.len() && (s[self.i].is_ascii_alphanumeric() || s[self.i] == b'_') {
                self.i += 1;
            }
            self.text = s[st..self.i].to_vec();
            self.tok = if self.text == b"not" {
                Tok::KwNot
            } else if c == b'_' || c.is_ascii_uppercase() {
                Tok::Variable
            } else {
                Tok::Ident
            };
            return;
        }
        if c.is_ascii_digit() || (c == b'-' && self.i + 1 < s.len() && s[self.i + 1].is_ascii_digit()) {
            self.i += 1;
            while self.i < s.len() && s[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i + 1 < s.len() && s[self.i] == b'.' && s[self.i + 1].is_ascii_digit() {
                self.i += 1;
                while self.i < s.len() && s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
            }
            self.text = s[st..self.i].to_vec();
            self.tok = Tok::Number;
            return;
        }
        if c == b'"' {
            let mut sbuf: Vec<u8> = Vec::new();
            self.i += 1;
            while self.i < s.len() && s[self.i] != b'"' {
                if s[self.i] == b'\n' {
                    break;
                }
                if s[self.i] == b'\\' && self.i + 1 < s.len() {
                    self.i += 1;
                }
                sbuf.push(s[self.i]);
                self.i += 1;
            }
            if self.i >= s.len() || s[self.i] != b'"' {
                self.tok = Tok::Bad;
                self.text = b"an unclosed text".to_vec();
                return;
            }
            self.i += 1;
            self.text = sbuf;
            self.tok = Tok::Str;
            return;
        }
        self.i += 1;
        match c {
            b'(' => self.tok = Tok::LParen,
            b')' => self.tok = Tok::RParen,
            b',' => self.tok = Tok::Comma,
            b'.' => self.tok = Tok::Dot,
            b':' => {
                if self.i < s.len() && s[self.i] == b'-' {
                    self.i += 1;
                    self.tok = Tok::Implies;
                } else {
                    self.tok = Tok::Bad;
                }
            }
            b'<' | b'>' | b'=' | b'!' => {
                let two = self.i < s.len() && s[self.i] == b'=';
                if two {
                    self.i += 1;
                }
                self.tok = Tok::Op;
                self.op = match c {
                    b'<' => {
                        if two {
                            Op::Le
                        } else {
                            Op::Lt
                        }
                    }
                    b'>' => {
                        if two {
                            Op::Ge
                        } else {
                            Op::Gt
                        }
                    }
                    b'=' => Op::Eq,
                    _ => {
                        if two {
                            Op::Ne
                        } else {
                            self.tok = Tok::Bad;
                            Op::Eq
                        }
                    }
                };
            }
            b'#' => {
                while self.i < s.len() && s[self.i].is_ascii_alphabetic() {
                    self.i += 1;
                }
                self.tok = Tok::Directive;
            }
            _ => self.tok = Tok::Bad,
        }
        self.text = s[st..self.i].to_vec();
    }

    fn parse_program(&mut self) -> Option<Code> {
        self.next();
        while self.tok != Tok::Eof {
            if self.tok == Tok::Directive {
                if let Some(c) = self.directive() {
                    return Some(c);
                }
                continue;
            }
            if let Some(c) = self.clause() {
                return Some(c);
            }
        }
        None
    }

    fn directive(&mut self) -> Option<Code> {
        if self.text != b"#budget" {
            let m = Msg::new().t("'").s(&self.text).t("' is not a directive here; the one directive is #budget");
            return Some(self.err(m));
        }
        self.out.budget_line = self.tline;
        self.next();
        if self.tok == Tok::Number {
            // Zig's parseInt(u64): a minus sign, a point or a value past u64 reads as 0 here
            let v = std::str::from_utf8(&self.text).ok().and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
            if (1..=MAX_BUDGET).contains(&v) {
                self.out.budget = v;
            } else {
                self.out.budget_bad = true;
            }
            self.next();
        } else {
            self.out.budget_bad = true;
            while self.tok != Tok::Dot && self.tok != Tok::Eof {
                self.next();
            }
        }
        if self.tok != Tok::Dot {
            return Some(self.err(Msg::new().t("#budget ends with '.'")));
        }
        self.next();
        None
    }

    fn var_id(&mut self, name: &[u8]) -> u32 {
        if name != b"_" {
            if let Some(i) = self.vnames.iter().position(|n| n.as_slice() == name) {
                return u32_of(i);
            }
        }
        // every `_` is a variable of its own
        self.vnames.push(name.to_vec());
        u32_of(self.vnames.len() - 1)
    }

    fn term(&mut self) -> Option<Term> {
        match self.tok {
            Tok::Variable => {
                let name = std::mem::take(&mut self.text);
                let t = Term { is_var: true, id: self.var_id(&name) };
                self.text = name;
                self.next();
                Some(t)
            }
            Tok::Ident | Tok::Number | Tok::Str => {
                let name = std::mem::take(&mut self.text);
                let t = Term { is_var: false, id: self.p.intern(&name) };
                self.text = name;
                self.next();
                Some(t)
            }
            _ => None,
        }
    }

    /// [ ( term, ... ) ] after a predicate name
    fn atom_rest(&mut self, args: &mut Vec<Term>) -> Option<Code> {
        if self.tok == Tok::LParen {
            self.next();
            loop {
                let Some(t) = self.term() else {
                    let m = Msg::new().t("expected a constant or a variable, found '").s(&self.text).t("'");
                    return Some(self.err(m));
                };
                args.push(t);
                if self.tok == Tok::Comma {
                    self.next();
                    continue;
                }
                if self.tok == Tok::RParen {
                    self.next();
                    break;
                }
                let m = Msg::new().t("expected ',' or ')' after an argument, found '").s(&self.text).t("'");
                return Some(self.err(m));
            }
        }
        None
    }

    fn clause(&mut self) -> Option<Code> {
        self.vnames.clear();
        if self.tok != Tok::Ident {
            let m = Msg::new()
                .t("a clause begins with a predicate name (a lowercase letter), found '")
                .s(&self.text)
                .t("'");
            return Some(self.err(m));
        }
        // an identifier's text is the source from the clause's start to i, so this never passes below 0
        let start = self.i - self.text.len();
        let line = self.tline;
        let hname = self.text.clone();
        self.next();
        let mut hargs: Vec<Term> = Vec::new();
        if let Some(c) = self.atom_rest(&mut hargs) {
            return Some(c);
        }
        let mut body: Vec<Lit> = Vec::new();
        if self.tok == Tok::Implies {
            self.next();
            loop {
                let lline = self.tline;
                if self.tok == Tok::KwNot {
                    self.next();
                    if self.tok != Tok::Ident {
                        let m = Msg::new().t("'not' is followed by a predicate, found '").s(&self.text).t("'");
                        return Some(self.err(m));
                    }
                    let nm = self.text.clone();
                    self.next();
                    let mut args: Vec<Term> = Vec::new();
                    if let Some(c) = self.atom_rest(&mut args) {
                        return Some(c);
                    }
                    let id = self.out.pid(&nm, u32_of(args.len()), lline);
                    body.push(Lit { kind: Kind::Neg, pred: id, args, op: Op::Eq, line: lline });
                } else if self.tok == Tok::Ident {
                    // an atom, or a constant on the left of a comparison
                    let nm = self.text.clone();
                    let save_i = self.i;
                    let save_line = self.line;
                    let save_cs = self.col_start;
                    self.next();
                    if self.tok == Tok::Op {
                        self.i = save_i;
                        self.line = save_line;
                        self.col_start = save_cs;
                        self.tok = Tok::Ident;
                        self.text = nm;
                        if let Some(c) = self.comparison(&mut body, lline) {
                            return Some(c);
                        }
                    } else {
                        let mut args: Vec<Term> = Vec::new();
                        if let Some(c) = self.atom_rest(&mut args) {
                            return Some(c);
                        }
                        let id = self.out.pid(&nm, u32_of(args.len()), lline);
                        body.push(Lit { kind: Kind::Pos, pred: id, args, op: Op::Eq, line: lline });
                    }
                } else if self.tok == Tok::Variable || self.tok == Tok::Number || self.tok == Tok::Str {
                    if let Some(c) = self.comparison(&mut body, lline) {
                        return Some(c);
                    }
                } else {
                    let m = Msg::new().t("expected a premise, found '").s(&shown(self.tok, &self.text)).t("'");
                    return Some(self.err(m));
                }
                if self.tok == Tok::Comma {
                    self.next();
                    continue;
                }
                break;
            }
        }
        if self.tok != Tok::Dot {
            let m = Msg::new().t("a clause ends with '.', found '").s(&shown(self.tok, &self.text)).t("'");
            return Some(self.err(m));
        }
        let end = self.i;
        self.next();
        let hid = self.out.pid(&hname, u32_of(hargs.len()), line);
        let names = std::mem::take(&mut self.vnames);
        let text = trim(&self.src[start..end]).to_vec();
        self.out.rules.push(Rule {
            head_pred: hid,
            head: hargs,
            body,
            nvars: u32_of(names.len()),
            var_names: names,
            text,
            line,
        });
        None
    }

    fn comparison(&mut self, body: &mut Vec<Lit>, line: u32) -> Option<Code> {
        let Some(l) = self.term() else {
            return Some(self.err(Msg::new().t("expected a term")));
        };
        if self.tok != Tok::Op {
            let m = Msg::new().t("expected a comparison (<, >, <=, >=, =, !=), found '").s(&self.text).t("'");
            return Some(self.err(m));
        }
        let op = self.op;
        self.next();
        let Some(r) = self.term() else {
            let m = Msg::new()
                .t("expected a constant or a variable after the comparison, found '")
                .s(&self.text)
                .t("'");
            return Some(self.err(m));
        };
        body.push(Lit { kind: Kind::Cmp, pred: NONE, args: vec![l, r], op, line });
        None
    }
}

// ---------------------------------------------------------------- evaluation

#[derive(Clone, Copy, PartialEq, Eq)]
enum Range {
    Old,
    Delta,
    Full,
}

/// One way to evaluate a rule: the body in a chosen order, with what is known bound at each step.
#[derive(Clone, Copy)]
struct Step {
    lit: u32, // index into rule.body
    range: Range,
    mask: u32,  // columns bound before this step (pos/neg)
    index: u32, // which index of the relation answers the mask
    anon: u32,  // neg: columns that are `_`
}

struct Pending {
    rel: u32,
    start: u32,
    prov: Prov,
}

// The facts found in one pass wait in a list before they are added; the list holds each one once, so a fact found by
// many derivations in the same pass costs one entry, and the budget counts distinct facts.
struct Eval {
    // per relation: round markers
    dstart: Vec<u32>,
    dend: Vec<u32>,
    // current join
    binding: Vec<u32>,
    chosen: Vec<u32>, // per body literal: the tuple index matched (pos), for provenance
    // facts found this pass, flushed after it
    pend_vals: Vec<u32>,
    pend: Vec<Pending>,
    pend_prems: Vec<PremRef>,
    // the pending facts by a hash of their relation and values: the newest with that hash, then the one before
    pend_head: HashKeyed<u32>,
    pend_next: Vec<u32>,
    // per join depth: the candidate tuples of one step, kept between calls so no step allocates
    cands: Vec<Vec<u32>>,
    stop: Code,
}

fn compare(p: &Program, op: Op, x: u32, y: u32) -> bool {
    match op {
        Op::Eq => return x == y,
        Op::Ne => return x != y,
        _ => {}
    }
    let nx = p.nums[uz(x)];
    let ny = p.nums[uz(y)];
    let ord = match (nx, ny) {
        // parse_num never answers NaN, so two numbers always order
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
        _ => p.syms[uz(x)].as_slice().cmp(p.syms[uz(y)].as_slice()),
    };
    match op {
        Op::Lt => ord.is_lt(),
        Op::Gt => ord.is_gt(),
        Op::Le => !ord.is_gt(),
        Op::Ge => !ord.is_lt(),
        Op::Eq | Op::Ne => false,
    }
}

fn mask_of(lit: &Lit, b: &[bool]) -> u32 {
    let mut m: u32 = 0;
    for (i, t) in lit.args.iter().enumerate() {
        if !t.is_var || b[uz(t.id)] {
            m |= bit(i);
        }
    }
    m
}

fn ready(lit: &Lit, b: &[bool], names: &[Vec<u8>]) -> bool {
    lit.args
        .iter()
        .all(|t| !(t.is_var && !b[uz(t.id)] && !(lit.kind == Kind::Neg && is_anon(&names[uz(t.id)]))))
}

fn index_for(p: &mut Program, rel: u32, mask: u32) -> u32 {
    let r = &mut p.rels[uz(rel)];
    if let Some(i) = r.indexes.iter().position(|ix| ix.mask == mask) {
        return u32_of(i);
    }
    r.indexes.push(Index { mask, upto: 0, map: HashKeyed::default() });
    u32_of(r.indexes.len() - 1)
}

fn ensure_indexed(r: &mut Relation, which: u32) {
    let Relation { data, arity, count, indexes, .. } = r;
    let a = uz(*arity);
    let ix = &mut indexes[uz(which)];
    while ix.upto < *count {
        let s = uz(ix.upto) * a;
        ix.map.entry(hash_cols(&data[s..s + a], ix.mask)).or_default().push(ix.upto);
        ix.upto += 1;
    }
}

impl Eval {
    fn new(p: &Program, rules: &[Rule]) -> Eval {
        let n = p.rels.len();
        let maxv = rules.iter().map(|r| uz(r.nvars)).max().unwrap_or(0);
        let maxb = rules.iter().map(|r| r.body.len()).max().unwrap_or(0);
        Eval {
            dstart: vec![0; n],
            dend: vec![0; n],
            binding: vec![0; maxv],
            chosen: vec![0; maxb],
            pend_vals: Vec::new(),
            pend: Vec::new(),
            pend_prems: Vec::new(),
            pend_head: HashKeyed::default(),
            pend_next: Vec::new(),
            cands: vec![Vec::new(); maxb + 1],
            stop: Code::None,
        }
    }

    fn run_all(&mut self, p: &mut Program, rules: &[Rule]) -> Code {
        // the predicate graph over relation ids
        let mut edges: Vec<Edge> = Vec::new();
        for r in rules {
            for l in &r.body {
                if l.kind != Kind::Cmp {
                    edges.push(Edge { from: l.pred, to: r.head_pred, neg: l.kind == Kind::Neg, line: l.line });
                }
            }
        }
        let g = Graph::build(p.rels.len(), &edges);
        // a component is numbered after every component it reaches: evaluate from the highest number down
        let mut c: u32 = g.ncomp;
        while c > 0 {
            c -= 1;
            if !rules.iter().any(|r| g.comp[uz(r.head_pred)] == c) {
                continue;
            }
            p.strata += 1;
            let code = self.stratum(p, rules, &g, c);
            if code != Code::None {
                return code;
            }
        }
        Code::None
    }

    fn stratum(&mut self, p: &mut Program, rules: &[Rule], g: &Graph, c: u32) -> Code {
        // round 0: every rule of the layer against every fact (all ranges full)
        for (i, r) in p.rels.iter().enumerate() {
            self.dstart[i] = 0;
            self.dend[i] = r.count;
        }
        let mut mark: Vec<u32> = p.rels.iter().map(|r| r.count).collect();
        p.rounds += 1;
        for (ri, r) in rules.iter().enumerate() {
            if g.comp[uz(r.head_pred)] == c {
                let code = self.eval_rule(p, rules, u32_of(ri), NONE, g, c);
                if code != Code::None {
                    return code;
                }
            }
        }
        p.note();
        // then semi-naive rounds over the rules that read this layer
        loop {
            let mut grew = false;
            for (i, r) in p.rels.iter().enumerate() {
                self.dstart[i] = mark[i];
                self.dend[i] = r.count;
                if g.comp[i] == c && r.count > mark[i] {
                    grew = true;
                }
            }
            if !grew {
                break;
            }
            for (i, r) in p.rels.iter().enumerate() {
                mark[i] = r.count;
            }
            p.rounds += 1;
            for (ri, r) in rules.iter().enumerate() {
                if g.comp[uz(r.head_pred)] != c {
                    continue;
                }
                for (li, l) in r.body.iter().enumerate() {
                    if l.kind == Kind::Pos && g.comp[uz(l.pred)] == c {
                        let code = self.eval_rule(p, rules, u32_of(ri), u32_of(li), g, c);
                        if code != Code::None {
                            return code;
                        }
                    }
                }
            }
            p.note();
        }
        Code::None
    }

    /// Evaluate one rule. `dl` is the body literal read from the delta (NONE in round 0, where every range is full).
    fn eval_rule(&mut self, p: &mut Program, rules: &[Rule], ri: u32, dl: u32, g: &Graph, c: u32) -> Code {
        let r = &rules[uz(ri)];
        let steps = plan(p, r, dl, g, c);
        self.join(p, r, ri, &steps, 0);
        if self.stop != Code::None {
            return self.stop;
        }
        self.flush(p)
    }

    fn range_of(&self, rel: u32, range: Range) -> (u32, u32) {
        let i = uz(rel);
        match range {
            Range::Old => (0, self.dstart[i]),
            Range::Delta => (self.dstart[i], self.dend[i]),
            Range::Full => (0, self.dend[i]),
        }
    }

    fn value_of(&self, t: Term) -> u32 {
        if t.is_var { self.binding[uz(t.id)] } else { t.id }
    }

    fn join(&mut self, p: &mut Program, r: &Rule, ri: u32, steps: &[Step], k: usize) {
        if self.stop != Code::None {
            return;
        }
        if k == steps.len() {
            self.emit(p, r, ri);
            return;
        }
        let st = steps[k];
        let l = &r.body[uz(st.lit)];
        match l.kind {
            Kind::Cmp => {
                if compare(p, l.op, self.value_of(l.args[0]), self.value_of(l.args[1])) {
                    self.join(p, r, ri, steps, k + 1);
                }
            }
            Kind::Neg => {
                let mut key = [0u32; MAX_ARITY as usize];
                let n = l.args.len();
                for (i, t) in l.args.iter().enumerate() {
                    key[i] = if st.anon & bit(i) != 0 { 0 } else { self.value_of(*t) };
                }
                let key = &key[..n];
                let rel = &mut p.rels[uz(l.pred)];
                let found = if st.anon == 0 {
                    rel.find(key).is_some()
                } else if st.mask == 0 {
                    rel.count > 0
                } else {
                    ensure_indexed(rel, st.index);
                    let m = st.mask;
                    let same = |t: &[u32]| (0..n).all(|i| m & bit(i) == 0 || t[i] == key[i]);
                    rel.indexes[uz(st.index)]
                        .map
                        .get(&hash_cols(key, m))
                        .is_some_and(|list| list.iter().any(|&ti| same(rel.tuple(ti))))
                };
                if !found {
                    self.join(p, r, ri, steps, k + 1);
                }
            }
            Kind::Pos => {
                let (lo, hi) = self.range_of(l.pred, st.range);
                if lo >= hi {
                    return;
                }
                if st.mask == 0 {
                    let mut ti = lo;
                    while ti < hi {
                        self.try_tuple(p, r, ri, steps, k, l, ti);
                        if self.stop != Code::None {
                            return;
                        }
                        ti += 1;
                    }
                } else {
                    let mut h = SEED;
                    for (i, t) in l.args.iter().enumerate() {
                        if st.mask & bit(i) != 0 {
                            h = mix(h, self.value_of(*t));
                        }
                    }
                    let rel = &mut p.rels[uz(l.pred)];
                    ensure_indexed(rel, st.index);
                    let Some(list) = rel.indexes[uz(st.index)].map.get(&h) else { return };
                    // the list is ascending: start at the range's low end, stop at its high end. A tuple of another
                    // key with the same hash is in it too; try_tuple compares every bound column and drops it.
                    let from = list.partition_point(|&ti| ti < lo);
                    let mut cands = std::mem::take(&mut self.cands[k]);
                    cands.clear();
                    cands.extend(list[from..].iter().copied().take_while(|&ti| ti < hi));
                    for &ti in &cands {
                        self.try_tuple(p, r, ri, steps, k, l, ti);
                        if self.stop != Code::None {
                            break;
                        }
                    }
                    self.cands[k] = cands;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_tuple(&mut self, p: &mut Program, r: &Rule, ri: u32, steps: &[Step], k: usize, l: &Lit, ti: u32) {
        let ok = {
            let t = p.rels[uz(l.pred)].tuple(ti);
            // bind the unbound variables; a variable seen twice in this literal must agree with itself
            let mut ok = true;
            for (i, a) in l.args.iter().enumerate() {
                if !a.is_var {
                    if t[i] != a.id {
                        ok = false;
                        break;
                    }
                    continue;
                }
                if steps[k].mask & bit(i) != 0 {
                    if self.binding[uz(a.id)] != t[i] {
                        ok = false;
                        break;
                    }
                    continue;
                }
                // first occurrence in this literal binds; a later one checks
                let first = !l.args[..i].iter().any(|b| b.is_var && b.id == a.id);
                if first {
                    self.binding[uz(a.id)] = t[i];
                } else if self.binding[uz(a.id)] != t[i] {
                    ok = false;
                    break;
                }
            }
            ok
        };
        if !ok {
            return;
        }
        self.chosen[uz(steps[k].lit)] = ti;
        self.join(p, r, ri, steps, k + 1);
    }

    fn emit(&mut self, p: &mut Program, r: &Rule, ri: u32) {
        p.firings += 1;
        let hp = r.head_pred;
        let mut buf = [0u32; MAX_ARITY as usize];
        let n = r.head.len();
        for (i, h) in r.head.iter().enumerate() {
            buf[i] = self.value_of(*h);
        }
        let key = &buf[..n];
        if p.rels[uz(hp)].find(key).is_some() {
            return;
        }
        // found already in this pass: the first derivation stands
        let ph = mix(hash_cols(key, ALL), hp);
        let mut j = self.pend_head.get(&ph).copied().unwrap_or(NONE);
        while j != NONE {
            let pd = &self.pend[uz(j)];
            let s = uz(pd.start);
            if pd.rel == hp && self.pend_vals[s..s + n] == *key {
                return;
            }
            j = self.pend_next[uz(j)];
        }
        // the budget counts every fact held, and the distinct facts waiting to be added
        if p.total_facts().saturating_add(u64_of(self.pend.len())).saturating_add(1) > p.budget {
            let which = if p.budget_declared { "declared" } else { "the default" };
            let m = Msg::new()
                .t("the run reached its fact budget of ")
                .d(p.budget)
                .t(" (")
                .t(which)
                .t(", round ")
                .d(p.rounds)
                .t("); the facts derived so far are kept");
            self.stop = p.fail(Code::BudgetExceeded, r.line, m);
            return;
        }
        let start = u32_of(self.pend_vals.len());
        self.pend_vals.extend_from_slice(key);
        let mut pv = Prov { rule: ri, prem: 0, n: 0 };
        if p.provenance {
            pv.prem = u32_of(self.pend_prems.len());
            for (li, l) in r.body.iter().enumerate() {
                if l.kind == Kind::Pos {
                    self.pend_prems.push(PremRef { rel: l.pred, idx: self.chosen[li] });
                    pv.n += 1;
                }
            }
        }
        let at = u32_of(self.pend.len());
        self.pend.push(Pending { rel: hp, start, prov: pv });
        let before = self.pend_head.insert(ph, at).unwrap_or(NONE);
        self.pend_next.push(before);
    }

    fn flush(&mut self, p: &mut Program) -> Code {
        let pend = std::mem::take(&mut self.pend);
        for pd in &pend {
            let rel = &mut p.rels[uz(pd.rel)];
            let s = uz(pd.start);
            let key = &self.pend_vals[s..s + uz(rel.arity)];
            if rel.find(key).is_some() {
                continue; // found twice in one pass: the first derivation stands
            }
            rel.push(key);
            p.derived += 1;
            if p.provenance {
                let at = u32_of(p.prems.len());
                let from = uz(pd.prov.prem);
                p.prems.extend_from_slice(&self.pend_prems[from..from + uz(pd.prov.n)]);
                rel.prov.push(Prov { rule: pd.prov.rule, prem: at, n: pd.prov.n });
            }
        }
        self.pend = pend;
        self.pend.clear();
        self.pend_vals.clear();
        self.pend_prems.clear();
        self.pend_head.clear();
        self.pend_next.clear();
        Code::None
    }
}

/// Order the body: the delta literal first, then the positive literal with the most bound columns, each filter
/// (negation, comparison) as soon as its variables are bound.
fn plan(p: &mut Program, r: &Rule, dl: u32, g: &Graph, c: u32) -> Vec<Step> {
    let mut bound = vec![false; uz(r.nvars)];
    let mut used = vec![false; r.body.len()];
    let mut steps: Vec<Step> = Vec::with_capacity(r.body.len());
    let mut remaining: usize = r.body.len();
    while remaining > 0 {
        // filters first, as soon as they can run
        let mut placed = false;
        for (li, l) in r.body.iter().enumerate() {
            if used[li] || l.kind == Kind::Pos {
                continue;
            }
            if ready(l, &bound, &r.var_names) {
                let mut st = Step { lit: u32_of(li), range: Range::Full, mask: 0, index: NONE, anon: 0 };
                if l.kind == Kind::Neg {
                    let mut anon: u32 = 0;
                    for (i, t) in l.args.iter().enumerate() {
                        if t.is_var && !bound[uz(t.id)] {
                            anon |= bit(i);
                        }
                    }
                    st.anon = anon;
                    st.mask = mask_of(l, &bound) & !anon;
                    if anon != 0 {
                        st.index = index_for(p, l.pred, st.mask);
                    }
                }
                steps.push(st);
                used[li] = true;
                remaining -= 1;
                placed = true;
            }
        }
        if placed {
            continue;
        }
        // the next positive literal
        let mut best: u32 = NONE;
        if dl != NONE && !used[uz(dl)] {
            best = dl;
        } else {
            let mut best_score: i64 = -1;
            for (li, l) in r.body.iter().enumerate() {
                if used[li] || l.kind != Kind::Pos {
                    continue;
                }
                let score = i64::from(mask_of(l, &bound).count_ones());
                if score > best_score {
                    best_score = score;
                    best = u32_of(li);
                }
            }
        }
        if best == NONE {
            // the court guarantees every filter is bound by positive literals (the Zig's `unreachable`)
            break;
        }
        let l = &r.body[uz(best)];
        let mut range = Range::Full;
        if dl != NONE && g.comp[uz(l.pred)] == c {
            range = if best == dl {
                Range::Delta
            } else if best < dl {
                Range::Old
            } else {
                Range::Full
            };
        }
        let mask = mask_of(l, &bound);
        let mut st = Step { lit: best, range, mask, index: NONE, anon: 0 };
        if mask != 0 {
            st.index = index_for(p, l.pred, mask);
        }
        steps.push(st);
        used[uz(best)] = true;
        remaining -= 1;
        for t in &l.args {
            if t.is_var {
                bound[uz(t.id)] = true;
            }
        }
    }
    steps
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<Vec<u8>> {
        xs.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    /// sorted text, one fact a line
    fn facts_of(p: &Program, pred: &str) -> String {
        let Some(rid) = p.rel_find(pred.as_bytes()) else { return String::new() };
        let r = &p.rels[uz(rid)];
        let mut lines: Vec<Vec<u8>> = Vec::new();
        let mut i: u32 = 0;
        while i < r.count {
            let mut one = Vec::new();
            p.fact_text(PremRef { rel: rid, idx: i }, &mut one);
            lines.push(one);
            i += 1;
        }
        lines.sort();
        let mut out = Vec::new();
        for l in lines {
            out.extend_from_slice(&l);
            out.push(b' ');
        }
        String::from_utf8(out).unwrap_or_default()
    }

    #[test]
    fn transitive_closure_on_a_chain() {
        let mut p = Program::new();
        assert_eq!(
            p.load(b"edge(a, b). edge(b, c). edge(c, d).\npath(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z)."),
            Code::None
        );
        assert_eq!(p.run(), Code::None);
        assert_eq!(facts_of(&p, "path"), "path(a, b) path(a, c) path(a, d) path(b, c) path(b, d) path(c, d) ");
        assert_eq!(p.derived, 6);
    }

    #[test]
    fn stratified_negation_and_comparisons() {
        let mut p = Program::new();
        let src = "node(a). node(b). node(c). edge(a, b). rank(a, 1). rank(b, 2). rank(c, 10).\n\
                   linked(X) :- edge(X, _).\n\
                   linked(Y) :- edge(_, Y).\n\
                   lonely(X) :- node(X), not linked(X).\n\
                   higher(X, Y) :- rank(X, A), rank(Y, B), A > B.\n\
                   nosucc(X) :- node(X), not edge(X, _).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::None);
        assert_eq!(facts_of(&p, "lonely"), "lonely(c) ");
        assert_eq!(facts_of(&p, "higher"), "higher(b, a) higher(c, a) higher(c, b) ");
        assert_eq!(facts_of(&p, "nosucc"), "nosucc(b) nosucc(c) ");
    }

    #[test]
    fn the_court_refuses() {
        let cases: [(&str, Code); 12] = [
            ("p(X).", Code::UnsafeHead),
            ("p(X) :- q(Y).", Code::UnsafeHead),
            ("p(X) :- q(X), not r(Y).", Code::UnsafeNegation),
            ("p(X) :- q(X), X < Y.", Code::UnsafeComparison),
            ("p(X) :- q(X), not p(X).", Code::NegationCycle),
            ("p(X) :- q(X), not r(X). r(X) :- p(X).", Code::NegationCycle),
            ("p(a). p(a, b).", Code::Arity),
            ("#budget lots.", Code::BudgetUnreadable),
            ("#budget 0.", Code::BudgetUnreadable),
            ("p(a) :- .", Code::Syntax),
            ("p(X) :- q(X), _ < X.", Code::UnsafeComparison),
            ("p(_) :- q(a).", Code::UnsafeHead),
        ];
        for (src, code) in cases {
            let mut p = Program::new();
            let got = p.load(src.as_bytes());
            assert_eq!(got, code, "case '{src}': {}", String::from_utf8_lossy(p.error_text()));
        }
    }

    #[test]
    fn the_budget_counts_distinct_facts() {
        let mut p = Program::new();
        // 20 given facts and one derived fact, found 20 times in one pass: 21 facts, within a budget of 25
        let src = "#budget 25.\n\
                   e(a, 1). e(a, 2). e(a, 3). e(a, 4). e(a, 5). e(a, 6). e(a, 7). e(a, 8). e(a, 9). e(a, 10).\n\
                   e(b, 1). e(b, 2). e(b, 3). e(b, 4). e(b, 5). e(b, 6). e(b, 7). e(b, 8). e(b, 9). e(b, 10).\n\
                   any :- e(X, Y).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::None);
        assert_eq!(p.total_facts(), 21);
    }

    #[test]
    fn budget_refuses_past_it_and_keeps_what_it_had() {
        let mut p = Program::new();
        let src = "#budget 8.\n\
                   edge(a, b). edge(b, c). edge(c, d). edge(d, e).\n\
                   path(X, Y) :- edge(X, Y).\n\
                   path(X, Z) :- path(X, Y), edge(Y, Z).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::BudgetExceeded);
        assert!(p.total_facts() <= 8);
    }

    #[test]
    fn proof_of_a_derived_fact() {
        let mut p = Program::new();
        let src = "edge(a, b). edge(b, c).\npath(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::None);
        let rf = p.find_fact(b"path", &v(&["a", "c"])).expect("path(a, c) is held");
        let out = p.proof_lines(rf, 1000);
        assert_eq!(
            String::from_utf8_lossy(&out),
            "0|path(a, c)|rule 2: path(X, Z) :- path(X, Y), edge(Y, Z).\n\
             1|path(a, b)|rule 1: path(X, Y) :- edge(X, Y).\n\
             2|edge(a, b)|given\n\
             1|edge(b, c)|given\n"
        );
    }

    #[test]
    fn same_generation_no_memory_leak_bulk_facts() {
        let mut p = Program::new();
        assert_eq!(p.add_facts(b"par", 2, &v(&["b", "a", "c", "a", "d", "b", "e", "c"])), Code::None);
        let src = "sg(X, X) :- par(X, _).\nsg(X, X) :- par(_, X).\nsg(X, Y) :- par(X, XP), sg(XP, YP), par(Y, YP).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::None);
        assert!(p.has(b"sg", &v(&["d", "e"])));
        assert!(p.has(b"sg", &v(&["b", "c"])));
        assert!(!p.has(b"sg", &v(&["b", "d"])));
        assert_eq!(p.add_facts(b"par", 3, &v(&["a", "b", "c"])), Code::Arity);
    }

    // ---- beyond the Zig's test blocks: the texts and the bridge's readings

    #[test]
    fn refusal_texts_are_the_zigs() {
        let mut p = Program::new();
        assert_eq!(p.load(b"p(X) :- q(X), not p(X)."), Code::NegationCycle);
        assert_eq!(
            String::from_utf8_lossy(p.error_text()),
            "LOGIC-NEGATION-CYCLE line 1: p depends on 'not p', itself: recursion through negation has no layering"
        );
        assert_eq!(p.load(b"p(a) :- ."), Code::Syntax);
        assert_eq!(
            String::from_utf8_lossy(p.error_text()),
            "LOGIC-SYNTAX line 1 column 9: expected a premise, found '.'"
        );
        assert_eq!(p.load(b"\"ab"), Code::Syntax);
        assert_eq!(
            String::from_utf8_lossy(p.error_text()),
            "LOGIC-SYNTAX line 1 column 1: a clause begins with a predicate name (a lowercase letter), found 'an unclosed text'"
        );
        assert_eq!(p.add_facts(b"par", 2, &v(&["a", "b"])), Code::None);
        assert_eq!(p.add_facts(b"par", 3, &v(&["a", "b", "c"])), Code::Arity);
        assert_eq!(
            String::from_utf8_lossy(p.error_text()),
            "LOGIC-ARITY: par is used with 2 arguments (line 0) and with 3 (added facts)"
        );
        assert_eq!(p.set_budget(0.5), Code::BudgetUnreadable);
        assert_eq!(
            String::from_utf8_lossy(p.error_text()),
            "LOGIC-BUDGET-UNREADABLE: the fact budget must be a whole number from 1 to 1000000000"
        );
        let mut q = Program::new();
        assert_eq!(q.load(b"#budget 8.\nedge(a, b). edge(b, c). edge(c, d). edge(d, e).\npath(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).").number(), 0);
        assert_eq!(q.run(), Code::BudgetExceeded);
        assert_eq!(
            String::from_utf8_lossy(q.error_text()),
            "LOGIC-BUDGET-EXCEEDED line 4: the run reached its fact budget of 8 (declared, round 2); the facts derived so far are kept"
        );
    }

    #[test]
    fn readings_the_bridge_answers() {
        let mut p = Program::new();
        let src = "edge(a, b). edge(b, c).\npath(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).";
        assert_eq!(p.load(src.as_bytes()), Code::None);
        assert_eq!(p.run(), Code::None);
        let rows = p.proof(b"path", &v(&["a", "c"]));
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, 0);
        assert_eq!(rows[0].1, b"path(a, c)".to_vec());
        assert_eq!(rows[3], (1, b"edge(b, c)".to_vec(), b"given".to_vec()));
        assert!(p.proof(b"path", &v(&["c", "a"])).is_empty());
        assert_eq!(p.facts(b"path"), vec![v(&["a", "b"]), v(&["b", "c"]), v(&["a", "c"])]);
        assert_eq!(p.count_of(b"path"), 3);
        assert_eq!(p.stat(b"Facts"), 5.0);
        assert_eq!(p.stat(b"given"), 2.0);
        assert_eq!(p.stat(b"strata"), 1.0);
        assert_eq!(p.stat(b"nothing"), -1.0);
        assert!(p.stat(b"peakbytes") >= p.stat(b"bytes"));
        p.reset_peak();
        assert_eq!(p.stat(b"peakbytes"), p.stat(b"bytes"));
        assert_eq!(
            p.predicates(),
            vec![(b"edge".to_vec(), 2, 2, 0), (b"path".to_vec(), 2, 3, 2)]
        );
        assert_eq!(p.rules()[1], b"path(X, Z) :- path(X, Y), edge(Y, Z).".to_vec());
        assert_eq!(Code::from_number(9), Some(Code::BudgetExceeded));
        assert_eq!(Code::from_number(11), None);
    }
}
