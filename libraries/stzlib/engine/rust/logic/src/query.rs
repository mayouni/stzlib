//! Tier 2 -- questions with unknowns, answered top-down (stzlib-logic R4).
//!
//! A program is facts and rules whose terms may be compound: `append([], L, L).`,
//! `append([H | T], L, [H | R]) :- append(T, L, R).` A question is a conjunction of goals with unknowns --
//! `append(X, Y, [a, b])` -- and every answer is returned in turn, as the values of its unknowns.
//!
//! The search is top-down: a goal is unified with the head of each clause of its predicate (two-way matching of terms,
//! with the occurs check), and the clause's body is solved left to right, backtracking over every choice. EVERY CALL IS
//! TABLED: the answers of a call are kept under its variant (the call with its unknowns numbered), and a call met again
//! while it is being solved reads the answers found so far; the outermost such call repeats its clauses until a whole
//! pass adds no answer anywhere. So a left-recursive rule such as `path(X, Z) :- path(X, Y), edge(Y, Z).` ends.
//!
//! Bounds, declared and checked: `#steps N.` (default 1,000,000) and `#depth N.` (default 2,000). The court refuses
//! before anything runs, by name: LOGIC-SYNTAX, LOGIC-ARITY, LOGIC-ARITY-LIMIT, LOGIC-NEGATION-CYCLE,
//! LOGIC-STEPS-UNREADABLE, LOGIC-DEPTH-UNREADABLE. The search refuses while it runs: LOGIC-STEP-BUDGET-EXCEEDED,
//! LOGIC-DEPTH-LIMIT, LOGIC-FLOUNDER, LOGIC-UNBOUND-COMPARISON.
//!
//! Ported from `engine/src/query.zig` (stzlib 9f08c4dec): the same parser, court, heap, unification, variants, tables
//! (dfn, low, passes, the waiting list) and continuations, so the answers come in the Zig's order with the Zig's
//! texts. The search runs on a thread of its own with a 64 MB stack, as the Zig's does. A table is an index into a
//! vector rather than a pointer; the hash maps are only looked up, never iterated into an answer.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * a clause or a question that opens with an unclosed text near the start of the program, or a clause followed by
//!   one (`p. "ab`), is refused LOGIC-SYNTAX; the Zig subtracts the 16 bytes of "an unclosed text" from the position
//!   before it reads the token, an overflow that stops the host;
//! * `peakbytes` is this library's own figure (common.rs says why), noted after load, check and every question;
//! * the Zig's out-of-memory paths have no counterpart: Rust stops on an allocation that fails.

use crate::common::{Counting, Edge, Graph, NONE, parse_num, texts_bytes, vec_bytes, write_sym};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub const DEFAULT_STEPS: u64 = 1_000_000;
pub const MAX_STEPS: u64 = 1_000_000_000;
pub const DEFAULT_DEPTH: u32 = 2_000;
pub const MAX_DEPTH: u32 = 10_000;
pub const MAX_ARITY: u32 = 32;
/// the search's own thread: Windows commits a thread's stack when it starts, so this is what one question holds
const STACK_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    None = 0,
    Syntax = 1,
    Arity = 2,
    ArityLimit = 3,
    NegationCycle = 4,
    StepsUnreadable = 5,
    DepthUnreadable = 6,
    StepBudget = 7,
    DepthLimit = 8,
    Flounder = 9,
    UnboundComparison = 10,
    NoMemory = 11,
}

impl Code {
    pub const COUNT: usize = 12;

    pub fn name(self) -> &'static str {
        match self {
            Code::None => "",
            Code::Syntax => "LOGIC-SYNTAX",
            Code::Arity => "LOGIC-ARITY",
            Code::ArityLimit => "LOGIC-ARITY-LIMIT",
            Code::NegationCycle => "LOGIC-NEGATION-CYCLE",
            Code::StepsUnreadable => "LOGIC-STEPS-UNREADABLE",
            Code::DepthUnreadable => "LOGIC-DEPTH-UNREADABLE",
            Code::StepBudget => "LOGIC-STEP-BUDGET-EXCEEDED",
            Code::DepthLimit => "LOGIC-DEPTH-LIMIT",
            Code::Flounder => "LOGIC-FLOUNDER",
            Code::UnboundComparison => "LOGIC-UNBOUND-COMPARISON",
            Code::NoMemory => "LOGIC-NO-MEMORY",
        }
    }

    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(n: usize) -> Option<Code> {
        [
            Code::None,
            Code::Syntax,
            Code::Arity,
            Code::ArityLimit,
            Code::NegationCycle,
            Code::StepsUnreadable,
            Code::DepthUnreadable,
            Code::StepBudget,
            Code::DepthLimit,
            Code::Flounder,
            Code::UnboundComparison,
            Code::NoMemory,
        ]
        .get(n)
        .copied()
    }
}

/// The search stopped; the reason is in the database's code and message.
struct Stop;

fn ix(x: u32) -> usize {
    usize::try_from(x).unwrap_or(usize::MAX)
}

fn u32_of(x: usize) -> u32 {
    u32::try_from(x).unwrap_or(NONE)
}

fn plural(n: u32) -> &'static [u8] {
    if n == 1 { b"" } else { b"s" }
}

// ---------------------------------------------------------------- templates (clauses and kept answers)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TKind {
    V,
    Atom,
    Fun,
}

/// v: a = variable number; atom: a = symbol; fun: a = symbol, b = arity, c = first argument in `args`
#[derive(Clone, Copy, Debug)]
struct TCell {
    kind: TKind,
    a: u32,
    b: u32,
    c: u32,
}

impl TCell {
    fn v(a: u32) -> TCell {
        TCell { kind: TKind::V, a, b: 0, c: 0 }
    }
    fn atom(a: u32) -> TCell {
        TCell { kind: TKind::Atom, a, b: 0, c: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Pos,
    Neg,
    Cmp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Copy, Debug)]
struct Lit {
    kind: Kind,
    op: Op,
    t: u32,
    l: u32,
    r: u32,
    line: u32,
}

struct Clause {
    cells: Vec<TCell>,
    args: Vec<u32>,
    head: u32,
    body: Vec<Lit>,
    nvars: u32,
    var_names: Vec<Vec<u8>>,
    line: u32,
}

impl Clause {
    fn bytes(&self) -> usize {
        vec_bytes(&self.cells) + vec_bytes(&self.args) + vec_bytes(&self.body) + texts_bytes(&self.var_names)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct PredKey {
    sym: u32,
    arity: u32,
}

/// A predicate's clauses, in order, and indexed by their first argument: a call whose first argument is bound tries
/// only the clauses whose first argument has its name (`by_first`) and those whose first argument is an unknown
/// (`open_first`), merged back into their order.
#[derive(Default)]
struct PredClauses {
    all: Vec<u32>,
    by_first: HashMap<u64, Vec<u32>>,
    open_first: Vec<u32>,
}

/// the name of a first argument: an atom's symbol, or a compound term's functor and arity
fn first_key(kind_is_fun: bool, sym: u32, arity: u32) -> u64 {
    if kind_is_fun { (1u64 << 63) | (u64::from(arity) << 32) | u64::from(sym) } else { u64::from(sym) }
}

fn pred_of(cl: &Clause, cell: u32) -> PredKey {
    let c = cl.cells[ix(cell)];
    if c.kind == TKind::Fun { PredKey { sym: c.a, arity: c.b } } else { PredKey { sym: c.a, arity: 0 } }
}

// ---------------------------------------------------------------- the heap (terms while a search runs)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HKind {
    Ref,
    Atom,
    Fun,
}

/// ref: a = the cell it is bound to (itself while unbound); atom: a = symbol; fun: a = symbol, b = arity, c = first
/// argument in `hargs`
#[derive(Clone, Copy, Debug)]
struct HCell {
    kind: HKind,
    a: u32,
    b: u32,
    c: u32,
}

fn deref(heap: &[HCell], x: u32) -> u32 {
    let mut i = x;
    while heap[ix(i)].kind == HKind::Ref && heap[ix(i)].a != i {
        i = heap[ix(i)].a;
    }
    i
}

/// a template term on the heap, its variables mapped through `vars` (NONE: make a fresh one)
fn build(heap: &mut Vec<HCell>, hargs: &mut Vec<u32>, cells: &[TCell], args: &[u32], at: u32, vars: &mut [u32]) -> u32 {
    let c = cells[ix(at)];
    match c.kind {
        TKind::V => {
            if vars[ix(c.a)] == NONE {
                let i = u32_of(heap.len());
                heap.push(HCell { kind: HKind::Ref, a: i, b: 0, c: 0 });
                vars[ix(c.a)] = i;
            }
            vars[ix(c.a)]
        }
        TKind::Atom => {
            let i = u32_of(heap.len());
            heap.push(HCell { kind: HKind::Atom, a: c.a, b: 0, c: 0 });
            i
        }
        TKind::Fun => {
            let mut tmp: Vec<u32> = Vec::with_capacity(ix(c.b));
            for j in 0..c.b {
                tmp.push(build(heap, hargs, cells, args, args[ix(c.c + j)], vars));
            }
            let start = u32_of(hargs.len());
            hargs.extend_from_slice(&tmp);
            let i = u32_of(heap.len());
            heap.push(HCell { kind: HKind::Fun, a: c.a, b: c.b, c: start });
            i
        }
    }
}

// ---------------------------------------------------------------- tables

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TStatus {
    InProgress,
    Incomplete,
    Complete,
}

#[derive(Clone, Copy, Debug)]
struct Answer {
    root: u32,
    nvars: u32,
}

struct Table {
    status: TStatus,
    dfn: u32,
    low: u32,
    pass: u64,
    /// on the waiting list
    listed: bool,
    cells: Vec<TCell>,
    args: Vec<u32>,
    answers: Vec<Answer>,
    seen: HashSet<Vec<u8>>,
}

impl Table {
    fn bytes(&self) -> usize {
        let seen = self.seen.iter().fold(self.seen.capacity().saturating_mul(std::mem::size_of::<Vec<u8>>()), |n, k| {
            n.saturating_add(k.capacity())
        });
        vec_bytes(&self.cells) + vec_bytes(&self.args) + vec_bytes(&self.answers) + seen
    }
}

/// the heap's capture of a kept answer: refused when the term is nested past the depth limit
fn capture(
    heap: &[HCell],
    hargs: &[u32],
    t: &mut Table,
    term: u32,
    vars: &mut HashMap<u32, u32>,
    level: u32,
    depth_limit: u32,
) -> Result<u32, ()> {
    if level > depth_limit {
        return Err(());
    }
    let x = deref(heap, term);
    let c = heap[ix(x)];
    match c.kind {
        HKind::Ref => {
            let n = u32_of(vars.len());
            let v = *vars.entry(x).or_insert(n);
            let i = u32_of(t.cells.len());
            t.cells.push(TCell::v(v));
            Ok(i)
        }
        HKind::Atom => {
            let i = u32_of(t.cells.len());
            t.cells.push(TCell::atom(c.a));
            Ok(i)
        }
        HKind::Fun => {
            let mut tmp: Vec<u32> = Vec::with_capacity(ix(c.b));
            for j in 0..c.b {
                tmp.push(capture(heap, hargs, t, hargs[ix(c.c + j)], vars, level + 1, depth_limit)?);
            }
            let start = u32_of(t.args.len());
            t.args.extend_from_slice(&tmp);
            let i = u32_of(t.cells.len());
            t.cells.push(TCell { kind: TKind::Fun, a: c.a, b: c.b, c: start });
            Ok(i)
        }
    }
}

// ---------------------------------------------------------------- the search's goals and continuations

/// anon: for a goal under not, the heap cells of its `_` unknowns -- they read "any value", as in tier 1
struct Goal {
    kind: Kind,
    op: Op,
    t: u32,
    l: u32,
    r: u32,
    anon: Vec<u32>,
}

fn goals_of(heap: &mut Vec<HCell>, hargs: &mut Vec<u32>, cl: &Clause, vars: &mut [u32]) -> Vec<Goal> {
    let mut out: Vec<Goal> = Vec::with_capacity(cl.body.len());
    for l in &cl.body {
        let g = match l.kind {
            Kind::Pos => {
                let t = build(heap, hargs, &cl.cells, &cl.args, l.t, vars);
                Goal { kind: Kind::Pos, op: Op::Eq, t, l: NONE, r: NONE, anon: Vec::new() }
            }
            Kind::Neg => {
                let t = build(heap, hargs, &cl.cells, &cl.args, l.t, vars);
                let mut anon = Vec::new();
                for (v, n) in cl.var_names.iter().enumerate() {
                    if n.first() == Some(&b'_') && vars[v] != NONE {
                        anon.push(vars[v]);
                    }
                }
                Goal { kind: Kind::Neg, op: Op::Eq, t, l: NONE, r: NONE, anon }
            }
            Kind::Cmp => {
                let gl = build(heap, hargs, &cl.cells, &cl.args, l.l, vars);
                let gr = build(heap, hargs, &cl.cells, &cl.args, l.r, vars);
                Goal { kind: Kind::Cmp, op: l.op, t: NONE, l: gl, r: gr, anon: Vec::new() }
            }
        };
        out.push(g);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContKind {
    /// solve the rest of a body
    Body,
    /// keep the goal's instance as an answer of the table
    Answer,
    /// the question's own answer
    Collect,
}

struct Cont<'a> {
    kind: ContKind,
    goals: &'a [Goal],
    i: usize,
    depth: u32,
    next: Option<&'a Cont<'a>>,
    table: usize,
    head: u32,
}

#[derive(Clone, Copy)]
struct Mark {
    heap: usize,
    hargs: usize,
    trail: usize,
}

// ---------------------------------------------------------------- the database

pub struct Db {
    pub counting: Counting,
    syms: Vec<Vec<u8>>,
    nums: Vec<Option<f64>>,
    symmap: HashMap<Vec<u8>, u32>,
    clauses: Vec<Clause>,
    preds: HashMap<PredKey, PredClauses>,
    /// predicate symbol -> its one arity, and the line it was first met on
    arity_of: HashMap<u32, (u32, u32)>,

    pub steps: u64,
    pub steps_declared: bool,
    pub depth: u32,
    pub depth_declared: bool,

    pub code: Code,
    msg: Vec<u8>,

    // the last question
    q_vars: Vec<Vec<u8>>,
    /// per answer, per unknown: its value as text
    results: Vec<Vec<Vec<u8>>>,
    pub steps_used: u64,
    pub depth_used: u32,
    pub tables_used: u32,
    pub ask_ns: u64,

    // the search
    heap: Vec<HCell>,
    hargs: Vec<u32>,
    trail: Vec<u32>,
    tables: Vec<Table>,
    table_of: HashMap<Vec<u8>, usize>,
    /// tables being solved, outermost first
    stack: Vec<usize>,
    /// incomplete tables: complete when the table they wait on does
    waiting: Vec<usize>,
    next_dfn: u32,
    /// passes of leading tables: an incomplete table is solved again once per pass
    pass: u64,
    answers_total: u64,
    keybuf: Vec<u8>,
    result_seen: HashSet<Vec<u8>>,
}

impl Default for Db {
    fn default() -> Self {
        Self::new()
    }
}

impl Db {
    pub fn new() -> Db {
        let mut d = Db {
            counting: Counting::default(),
            syms: Vec::new(),
            nums: Vec::new(),
            symmap: HashMap::new(),
            clauses: Vec::new(),
            preds: HashMap::new(),
            arity_of: HashMap::new(),
            steps: DEFAULT_STEPS,
            steps_declared: false,
            depth: DEFAULT_DEPTH,
            depth_declared: false,
            code: Code::None,
            msg: Vec::new(),
            q_vars: Vec::new(),
            results: Vec::new(),
            steps_used: 0,
            depth_used: 0,
            tables_used: 0,
            ask_ns: 0,
            heap: Vec::new(),
            hargs: Vec::new(),
            trail: Vec::new(),
            tables: Vec::new(),
            table_of: HashMap::new(),
            stack: Vec::new(),
            waiting: Vec::new(),
            next_dfn: 0,
            pass: 0,
            answers_total: 0,
            keybuf: Vec::new(),
            result_seen: HashSet::new(),
        };
        d.note();
        d
    }

    /// The bytes the database's containers hold now.
    fn held_bytes(&self) -> usize {
        let mut n = std::mem::size_of::<Db>();
        n += texts_bytes(&self.syms) + vec_bytes(&self.nums);
        n += self.symmap.capacity().saturating_mul(std::mem::size_of::<(Vec<u8>, u32)>());
        n += vec_bytes(&self.clauses) + self.clauses.iter().map(Clause::bytes).sum::<usize>();
        n += self.preds.capacity().saturating_mul(std::mem::size_of::<(PredKey, PredClauses)>());
        for pc in self.preds.values() {
            n += vec_bytes(&pc.all) + vec_bytes(&pc.open_first);
            n += pc.by_first.capacity().saturating_mul(std::mem::size_of::<(u64, Vec<u32>)>());
            n += pc.by_first.values().map(vec_bytes).sum::<usize>();
        }
        n += self.arity_of.capacity().saturating_mul(std::mem::size_of::<(u32, (u32, u32))>());
        n += self.msg.capacity() + texts_bytes(&self.q_vars) + vec_bytes(&self.results);
        n += self.results.iter().map(texts_bytes).sum::<usize>();
        n += vec_bytes(&self.heap) + vec_bytes(&self.hargs) + vec_bytes(&self.trail);
        n += vec_bytes(&self.tables) + self.tables.iter().map(Table::bytes).sum::<usize>();
        n += self.table_of.capacity().saturating_mul(std::mem::size_of::<(Vec<u8>, usize)>());
        n += self.table_of.keys().map(Vec::capacity).sum::<usize>();
        n += vec_bytes(&self.stack) + vec_bytes(&self.waiting) + self.keybuf.capacity();
        n += self.result_seen.capacity().saturating_mul(std::mem::size_of::<Vec<u8>>());
        n += self.result_seen.iter().map(Vec::capacity).sum::<usize>();
        n
    }

    fn note(&mut self) {
        let n = self.held_bytes();
        self.counting.note(n);
    }

    fn clear_search(&mut self) {
        self.tables.clear();
        self.table_of.clear();
        self.stack.clear();
        self.waiting.clear();
        self.heap.clear();
        self.hargs.clear();
        self.trail.clear();
        self.next_dfn = 0;
        self.pass = 0;
        self.answers_total = 0;
    }

    fn clear_results(&mut self) {
        self.results.clear();
        self.q_vars.clear();
        self.result_seen.clear();
    }

    fn fail(&mut self, code: Code, line: u32, why: &[u8]) -> Code {
        self.code = code;
        self.msg.clear();
        self.msg.extend_from_slice(code.name().as_bytes());
        if line > 0 {
            self.msg.extend_from_slice(format!(" line {line}").as_bytes());
        }
        self.msg.extend_from_slice(b": ");
        self.msg.extend_from_slice(why);
        code
    }

    pub fn error_text(&self) -> &[u8] {
        &self.msg
    }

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

    // ---- loading: parse, judge, keep

    pub fn load(&mut self, text: &[u8]) -> Code {
        self.code = Code::None;
        let mut out = Parsed::default();
        let parsed = {
            let mut ps = Parser::new(self, text, &mut out);
            ps.program()
        };
        let c = match parsed {
            Some(c) => c,
            None => match self.judge(&out) {
                Some(c) => c,
                None => {
                    self.commit(out);
                    Code::None
                }
            },
        };
        self.note();
        c
    }

    pub fn check(&mut self, text: &[u8]) -> Code {
        self.code = Code::None;
        let mut out = Parsed::default();
        let parsed = {
            let mut ps = Parser::new(self, text, &mut out);
            ps.program()
        };
        let c = match parsed {
            Some(c) => c,
            None => self.judge(&out).unwrap_or(Code::None),
        };
        self.note();
        c
    }

    pub fn set_steps(&mut self, n: f64) -> Code {
        if !(n >= 1.0) || n > 1_000_000_000.0 || n.floor() != n {
            return self.fail(
                Code::StepsUnreadable,
                0,
                format!("the step budget must be a whole number from 1 to {MAX_STEPS}").as_bytes(),
            );
        }
        self.steps = crate::common::whole_u64(n).unwrap_or(DEFAULT_STEPS);
        self.steps_declared = true;
        self.code = Code::None;
        Code::None
    }

    pub fn set_depth(&mut self, n: f64) -> Code {
        if !(n >= 1.0) || n > 10_000.0 || n.floor() != n {
            return self.fail(
                Code::DepthUnreadable,
                0,
                format!("the depth limit must be a whole number from 1 to {MAX_DEPTH}").as_bytes(),
            );
        }
        self.depth = crate::common::whole_u64(n).and_then(|v| u32::try_from(v).ok()).unwrap_or(DEFAULT_DEPTH);
        self.depth_declared = true;
        self.code = Code::None;
        Code::None
    }

    fn judge(&mut self, out: &Parsed) -> Option<Code> {
        if out.steps_line > 0 && out.steps_bad {
            let why = format!("#steps must be followed by a whole number from 1 to {MAX_STEPS}");
            return Some(self.fail(Code::StepsUnreadable, out.steps_line, why.as_bytes()));
        }
        if out.depth_line > 0 && out.depth_bad {
            let why = format!("#depth must be followed by a whole number from 1 to {MAX_DEPTH}");
            return Some(self.fail(Code::DepthUnreadable, out.depth_line, why.as_bytes()));
        }
        // one arity per predicate, against what is loaded and within the new text
        let mut seen: HashMap<u32, (u32, u32)> = self.arity_of.clone();
        for cl in &out.clauses {
            let mut uses: Vec<(PredKey, u32)> = vec![(pred_of(cl, cl.head), cl.line)];
            for l in &cl.body {
                if l.kind != Kind::Cmp {
                    uses.push((pred_of(cl, l.t), l.line));
                }
            }
            for (k, line) in uses {
                if k.arity > MAX_ARITY {
                    let why = [
                        self.syms[ix(k.sym)].as_slice(),
                        format!(" has {} arguments; the limit is {MAX_ARITY}", k.arity).as_bytes(),
                    ]
                    .concat();
                    return Some(self.fail(Code::ArityLimit, line, &why));
                }
                if let Some(&(arity, have_line)) = seen.get(&k.sym) {
                    if arity != k.arity {
                        let why = [
                            self.syms[ix(k.sym)].as_slice(),
                            format!(" is used with {arity} argument").as_bytes(),
                            plural(arity),
                            format!(" at line {have_line}, and with {} here", k.arity).as_bytes(),
                        ]
                        .concat();
                        return Some(self.fail(Code::Arity, line, &why));
                    }
                } else {
                    seen.insert(k.sym, (k.arity, line));
                }
            }
        }
        // layering: no recursion through negation, over every clause loaded and new
        let mut edges: Vec<Edge> = Vec::new();
        for cl in self.clauses.iter().chain(out.clauses.iter()) {
            let h = pred_of(cl, cl.head).sym;
            for l in &cl.body {
                if l.kind != Kind::Cmp {
                    edges.push(Edge { from: pred_of(cl, l.t).sym, to: h, neg: l.kind == Kind::Neg, line: l.line });
                }
            }
        }
        let g = Graph::build(self.syms.len(), &edges);
        for e in &edges {
            if e.neg && g.comp[ix(e.from)] == g.comp[ix(e.to)] {
                let to = self.syms[ix(e.to)].as_slice();
                let from = self.syms[ix(e.from)].as_slice();
                let why = if e.from == e.to {
                    [to, b" depends on 'not ", from, b"', itself: recursion through negation has no layering"].concat()
                } else {
                    [
                        to,
                        b" depends on 'not ",
                        from,
                        b"', and ",
                        from,
                        b" depends on ",
                        to,
                        b" again: recursion through negation has no layering",
                    ]
                    .concat()
                };
                return Some(self.fail(Code::NegationCycle, e.line, &why));
            }
        }
        None
    }

    fn commit(&mut self, out: Parsed) {
        if out.steps_line > 0 {
            self.steps = out.steps;
            self.steps_declared = true;
        }
        if out.depth_line > 0 {
            self.depth = out.depth;
            self.depth_declared = true;
        }
        for cl in out.clauses {
            let idx = u32_of(self.clauses.len());
            let k = pred_of(&cl, cl.head);
            let pc = self.preds.entry(k).or_default();
            pc.all.push(idx);
            let hc = cl.cells[ix(cl.head)];
            if hc.kind == TKind::Fun && hc.b > 0 {
                let fc = cl.cells[ix(cl.args[ix(hc.c)])];
                if fc.kind == TKind::V {
                    pc.open_first.push(idx);
                } else {
                    let fk = first_key(fc.kind == TKind::Fun, fc.a, fc.b);
                    pc.by_first.entry(fk).or_default().push(idx);
                }
            }
            self.arity_of.entry(k.sym).or_insert((k.arity, cl.line));
            for l in &cl.body {
                if l.kind != Kind::Cmp {
                    let bk = pred_of(&cl, l.t);
                    self.arity_of.entry(bk.sym).or_insert((bk.arity, l.line));
                }
            }
            self.clauses.push(cl);
        }
        self.clear_search(); // kept answers belong to the program they came from
    }

    // ---- asking

    /// Answers a question: a conjunction of goals, `path(a, X), not edge(X, _)`. Every answer is kept, in the order
    /// found. The search runs on a thread of its own, so its depth is the declared limit and never the caller's stack.
    pub fn ask(&mut self, text: &[u8]) -> Code {
        self.code = Code::None;
        self.clear_results();
        self.steps_used = 0;
        self.depth_used = 0;
        let timer = Instant::now();
        let c = self.ask_timed(text);
        self.ask_ns = u64::try_from(timer.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.note();
        c
    }

    fn ask_timed(&mut self, text: &[u8]) -> Code {
        // the question becomes a clause: ?q(V1, ..., Vn) :- goals. -- its table's answers are the question's
        let mut out = Parsed::default();
        let (parsed, q_named) = {
            let mut ps = Parser::new(self, text, &mut out);
            let c = ps.question();
            (c, ps.q_named)
        };
        if let Some(c) = parsed {
            return c;
        }
        if let Some(c) = self.judge(&out) {
            return c;
        }
        let Some(qc) = out.clauses.into_iter().next() else { return Code::None };
        self.q_vars = qc.var_names[..q_named.min(qc.var_names.len())].to_vec();
        let ran = std::thread::scope(|sc| {
            let me = &mut *self;
            let q = &qc;
            match std::thread::Builder::new().stack_size(STACK_BYTES).spawn_scoped(sc, move || me.solve_question(q)) {
                Ok(h) => Some(h.join()),
                Err(_) => None,
            }
        });
        let code = match ran {
            None => return self.fail(Code::NoMemory, 0, b"the search's thread could not start"),
            Some(Err(panic)) => std::panic::resume_unwind(panic),
            Some(Ok(code)) => code,
        };
        self.tables_used = u32_of(self.table_of.len());
        // a search that was stopped leaves tables half solved: they are dropped, so no later question reads them
        if code != Code::None {
            self.clear_search();
        }
        code
    }

    fn solve_question(&mut self, q: &Clause) -> Code {
        // a fresh search over the kept tables of this program: the question's own clause is solved directly
        self.heap.clear();
        self.hargs.clear();
        self.trail.clear();
        self.stack.clear();
        let mut vars: Vec<u32> = vec![NONE; ix(q.nvars)];
        let head = build(&mut self.heap, &mut self.hargs, &q.cells, &q.args, q.head, &mut vars);
        let goals = goals_of(&mut self.heap, &mut self.hargs, q, &mut vars);
        let k = Cont { kind: ContKind::Collect, goals: &[], i: 0, depth: 0, next: None, table: 0, head };
        match self.solve_body(&goals, 0, 1, &k) {
            Ok(()) => Code::None,
            Err(Stop) => self.code,
        }
    }

    // ---- terms on the heap

    fn occurs(&self, v: u32, t: u32) -> bool {
        let x = deref(&self.heap, t);
        if x == v {
            return true;
        }
        let c = self.heap[ix(x)];
        if c.kind != HKind::Fun {
            return false;
        }
        (0..c.b).any(|j| self.occurs(v, self.hargs[ix(c.c + j)]))
    }

    fn bind(&mut self, v: u32, t: u32) {
        self.heap[ix(v)].a = t;
        self.trail.push(v);
    }

    fn unify(&mut self, x0: u32, y0: u32) -> bool {
        let x = deref(&self.heap, x0);
        let y = deref(&self.heap, y0);
        if x == y {
            return true;
        }
        let cx = self.heap[ix(x)];
        let cy = self.heap[ix(y)];
        if cx.kind == HKind::Ref {
            if self.occurs(x, y) {
                return false;
            }
            self.bind(x, y);
            return true;
        }
        if cy.kind == HKind::Ref {
            if self.occurs(y, x) {
                return false;
            }
            self.bind(y, x);
            return true;
        }
        if cx.kind != cy.kind || cx.a != cy.a {
            return false;
        }
        if cx.kind == HKind::Atom {
            return true;
        }
        if cx.b != cy.b {
            return false;
        }
        for j in 0..cx.b {
            let a = self.hargs[ix(cx.c + j)];
            let b = self.hargs[ix(cy.c + j)];
            if !self.unify(a, b) {
                return false;
            }
        }
        true
    }

    fn mark(&self) -> Mark {
        Mark { heap: self.heap.len(), hargs: self.hargs.len(), trail: self.trail.len() }
    }

    fn undo(&mut self, m: Mark) {
        while self.trail.len() > m.trail {
            if let Some(v) = self.trail.pop() {
                self.heap[ix(v)].a = v;
            }
        }
        self.heap.truncate(m.heap);
        self.hargs.truncate(m.hargs);
    }

    /// the variant of a term: its text with unbound variables numbered by first appearance
    fn variant(&self, t: u32, out: &mut Vec<u8>) {
        let mut names: HashMap<u32, u32> = HashMap::new();
        self.write_term(t, out, &mut names, true);
    }

    fn write_term(&self, t: u32, out: &mut Vec<u8>, names: &mut HashMap<u32, u32>, canonical: bool) {
        let x = deref(&self.heap, t);
        let c = self.heap[ix(x)];
        match c.kind {
            HKind::Ref => {
                let n = u32_of(names.len());
                let v = *names.entry(x).or_insert(n);
                out.extend_from_slice(format!("_G{v}").as_bytes());
            }
            HKind::Atom => {
                let name = &self.syms[ix(c.a)];
                if name.as_slice() == b"[]" {
                    out.extend_from_slice(b"[]");
                } else {
                    write_sym(name, out);
                }
            }
            HKind::Fun => {
                if !canonical && self.syms[ix(c.a)].as_slice() == b"." && c.b == 2 {
                    self.write_list(x, out, names);
                    return;
                }
                write_sym(&self.syms[ix(c.a)], out);
                out.push(b'(');
                for j in 0..c.b {
                    if j > 0 {
                        out.extend_from_slice(if canonical { b"," } else { b", " });
                    }
                    self.write_term(self.hargs[ix(c.c + j)], out, names, canonical);
                }
                out.push(b')');
            }
        }
    }

    fn write_list(&self, t: u32, out: &mut Vec<u8>, names: &mut HashMap<u32, u32>) {
        out.push(b'[');
        let mut x = deref(&self.heap, t);
        let mut first = true;
        loop {
            let c = self.heap[ix(x)];
            if c.kind == HKind::Fun && c.b == 2 && self.syms[ix(c.a)].as_slice() == b"." {
                if !first {
                    out.extend_from_slice(b", ");
                }
                first = false;
                self.write_term(self.hargs[ix(c.c)], out, names, false);
                x = deref(&self.heap, self.hargs[ix(c.c + 1)]);
                continue;
            }
            if c.kind == HKind::Atom && self.syms[ix(c.a)].as_slice() == b"[]" {
                break;
            }
            out.extend_from_slice(b" | ");
            self.write_term(x, out, names, false);
            break;
        }
        out.push(b']');
    }

    /// keeps the term as an answer of the table; false when it was kept already
    fn keep(&mut self, t: usize, term: u32, depth_limit: u32) -> Result<bool, Stop> {
        let mut key = std::mem::take(&mut self.keybuf);
        key.clear();
        self.variant(term, &mut key);
        if self.tables[t].seen.contains(&key) {
            self.keybuf = key;
            return Ok(false);
        }
        let mut vars: HashMap<u32, u32> = HashMap::new();
        let root = capture(&self.heap, &self.hargs, &mut self.tables[t], term, &mut vars, 0, depth_limit);
        let Ok(root) = root else {
            self.keybuf = key;
            let why = format!("an answer holds a term nested deeper than the depth limit, {depth_limit}");
            self.fail(Code::DepthLimit, 0, why.as_bytes());
            return Err(Stop);
        };
        let table = &mut self.tables[t];
        table.seen.insert(key.clone());
        table.answers.push(Answer { root, nvars: u32_of(vars.len()) });
        self.keybuf = key;
        self.answers_total += 1;
        Ok(true)
    }

    // ---- the search

    /// ground but for the given unbound cells
    fn is_ground_but(&self, t: u32, anon: &[u32]) -> bool {
        let x = deref(&self.heap, t);
        let c = self.heap[ix(x)];
        match c.kind {
            HKind::Ref => anon.contains(&x),
            HKind::Atom => true,
            HKind::Fun => (0..c.b).all(|j| self.is_ground_but(self.hargs[ix(c.c + j)], anon)),
        }
    }

    fn step(&mut self) -> Result<(), Stop> {
        self.steps_used += 1;
        if self.steps_used > self.steps {
            let why = format!(
                "the search reached its step budget of {} ({})",
                self.steps,
                if self.steps_declared { "declared" } else { "the default" }
            );
            self.fail(Code::StepBudget, 0, why.as_bytes());
            return Err(Stop);
        }
        Ok(())
    }

    fn run(&mut self, k: &Cont<'_>) -> Result<(), Stop> {
        match k.kind {
            ContKind::Body => match k.next {
                Some(next) => self.solve_body(k.goals, k.i, k.depth, next),
                None => Ok(()),
            },
            ContKind::Answer => {
                let limit = self.depth;
                self.keep(k.table, k.head, limit).map(|_| ())
            }
            ContKind::Collect => {
                self.collect(k.head);
                Ok(())
            }
        }
    }

    /// the question's own answers: the values of its named unknowns, as text, once each
    fn collect(&mut self, head: u32) {
        let qh = self.heap[ix(deref(&self.heap, head))];
        let mut row: Vec<Vec<u8>> = Vec::new();
        let mut names: HashMap<u32, u32> = HashMap::new();
        let mut key: Vec<u8> = Vec::new();
        for j in 0..self.q_vars.len() {
            let mut s: Vec<u8> = Vec::new();
            if qh.kind == HKind::Fun {
                self.write_term(self.hargs[ix(qh.c) + j], &mut s, &mut names, false);
            }
            key.extend_from_slice(&s);
            key.push(0);
            row.push(s);
        }
        if self.result_seen.contains(&key) {
            return;
        }
        self.result_seen.insert(key);
        self.results.push(row);
    }

    fn solve_body(&mut self, goals: &[Goal], i: usize, depth: u32, k: &Cont<'_>) -> Result<(), Stop> {
        if i == goals.len() {
            return self.run(k);
        }
        let g = &goals[i];
        let next = Cont { kind: ContKind::Body, goals, i: i + 1, depth, next: Some(k), table: 0, head: NONE };
        match g.kind {
            Kind::Pos => self.call(g.t, depth + 1, &next),
            Kind::Neg => {
                if !self.is_ground_but(g.t, &g.anon) {
                    let mut s: Vec<u8> = Vec::new();
                    let mut names: HashMap<u32, u32> = HashMap::new();
                    self.write_term(g.t, &mut s, &mut names, false);
                    let why = [
                        b"'not ".as_slice(),
                        &s,
                        b"' is asked while it holds an unknown; a goal under not is asked with constants, and _ for any value",
                    ]
                    .concat();
                    self.fail(Code::Flounder, 0, &why);
                    return Err(Stop);
                }
                let t = self.table_for(g.t, depth + 1)?;
                if self.tables[t].status != TStatus::Complete {
                    self.fail(Code::NegationCycle, 0, b"a goal under not was asked before its predicate was complete");
                    return Err(Stop);
                }
                if self.tables[t].answers.is_empty() {
                    self.run(&next)?;
                }
                Ok(())
            }
            Kind::Cmp => match g.op {
                Op::Eq => {
                    let m = self.mark();
                    if self.unify(g.l, g.r) {
                        self.run(&next)?;
                    }
                    self.undo(m);
                    Ok(())
                }
                Op::Ne => {
                    let m = self.mark();
                    let u = self.unify(g.l, g.r);
                    self.undo(m);
                    if !u {
                        self.run(&next)?;
                    }
                    Ok(())
                }
                _ => {
                    let x = self.heap[ix(deref(&self.heap, g.l))];
                    let y = self.heap[ix(deref(&self.heap, g.r))];
                    if x.kind != HKind::Atom || y.kind != HKind::Atom {
                        self.fail(Code::UnboundComparison, 0, b"an ordering compares terms that are not both constants");
                        return Err(Stop);
                    }
                    if self.compare(g.op, x.a, y.a) {
                        self.run(&next)?;
                    }
                    Ok(())
                }
            },
        }
    }

    fn compare(&self, op: Op, x: u32, y: u32) -> bool {
        let ord = match (self.nums[ix(x)], self.nums[ix(y)]) {
            (Some(nx), Some(ny)) => nx.partial_cmp(&ny).unwrap_or(std::cmp::Ordering::Equal),
            _ => self.syms[ix(x)].as_slice().cmp(self.syms[ix(y)].as_slice()),
        };
        match op {
            Op::Lt => ord.is_lt(),
            Op::Gt => ord.is_gt(),
            Op::Le => !ord.is_gt(),
            Op::Ge => !ord.is_lt(),
            _ => false,
        }
    }

    /// a goal: its table, solved (or being solved), then each kept answer unified with the goal in turn
    fn call(&mut self, goal: u32, depth: u32, k: &Cont<'_>) -> Result<(), Stop> {
        let t = self.table_for(goal, depth)?;
        let mut i: usize = 0;
        // answers found while this loop runs are read too: they are appended, and read by index
        while i < self.tables[t].answers.len() {
            self.step()?;
            let m = self.mark();
            let ans = self.tables[t].answers[i];
            let mut vars: Vec<u32> = vec![NONE; ix(ans.nvars)];
            let table = &self.tables[t];
            let inst = build(&mut self.heap, &mut self.hargs, &table.cells, &table.args, ans.root, &mut vars);
            if self.unify(goal, inst) {
                self.run(k)?;
            }
            self.undo(m);
            i += 1;
        }
        Ok(())
    }

    fn table_for(&mut self, goal: u32, depth: u32) -> Result<usize, Stop> {
        if depth > self.depth {
            let why = format!(
                "the search nested {depth} goals, past its depth limit of {} ({})",
                self.depth,
                if self.depth_declared { "declared" } else { "the default" }
            );
            self.fail(Code::DepthLimit, 0, why.as_bytes());
            return Err(Stop);
        }
        if depth > self.depth_used {
            self.depth_used = depth;
        }
        let mut key = std::mem::take(&mut self.keybuf);
        key.clear();
        self.variant(goal, &mut key);
        let found = self.table_of.get(&key).copied();
        if let Some(t) = found {
            self.keybuf = key;
            match self.tables[t].status {
                TStatus::Complete => return Ok(t),
                TStatus::InProgress => {
                    // a call met again while it is solved: it reads what is kept; the table it was met from cannot
                    // complete before this one
                    if let Some(&top) = self.stack.last() {
                        let dfn = self.tables[t].dfn;
                        if dfn < self.tables[top].low {
                            self.tables[top].low = dfn;
                        }
                    }
                    return Ok(t);
                }
                TStatus::Incomplete => {
                    if self.tables[t].pass != self.pass {
                        self.evaluate(t, goal, depth)?;
                    }
                    if let Some(&top) = self.stack.last() {
                        let low = self.tables[t].low;
                        if low < self.tables[top].low {
                            self.tables[top].low = low;
                        }
                    }
                    return Ok(t);
                }
            }
        }
        let t = self.tables.len();
        self.tables.push(Table {
            status: TStatus::InProgress,
            dfn: self.next_dfn,
            low: self.next_dfn,
            pass: 0,
            listed: false,
            cells: Vec::new(),
            args: Vec::new(),
            answers: Vec::new(),
            seen: HashSet::new(),
        });
        self.next_dfn += 1;
        self.table_of.insert(key.clone(), t);
        self.keybuf = key;
        self.evaluate(t, goal, depth)?;
        if self.tables[t].status != TStatus::Complete
            && let Some(&top) = self.stack.last()
        {
            let low = self.tables[t].low;
            if low < self.tables[top].low {
                self.tables[top].low = low;
            }
        }
        Ok(t)
    }

    /// The clauses of the goal's predicate, repeated until a whole pass adds no answer anywhere (when this table
    /// leads), or once (when it depends on a table still being solved, which repeats it).
    fn evaluate(&mut self, t: usize, goal: u32, depth: u32) -> Result<(), Stop> {
        let gc = self.heap[ix(deref(&self.heap, goal))];
        let key = PredKey { sym: gc.a, arity: if gc.kind == HKind::Fun { gc.b } else { 0 } };
        // the clauses this goal can match: by its first argument when that is bound
        let mut named: Vec<u32> = Vec::new();
        let mut open: Vec<u32> = Vec::new();
        let mut indexed = false;
        if let Some(c) = self.preds.get(&key) {
            named = c.all.clone();
            if gc.kind == HKind::Fun && gc.b > 0 {
                let fa = self.heap[ix(deref(&self.heap, self.hargs[ix(gc.c)]))];
                if fa.kind != HKind::Ref {
                    indexed = true;
                    named = c
                        .by_first
                        .get(&first_key(fa.kind == HKind::Fun, fa.a, fa.b))
                        .cloned()
                        .unwrap_or_default();
                    open = c.open_first.clone();
                }
            }
        }
        self.stack.push(t);
        let r = self.evaluate_passes(t, goal, depth, &named, &open, indexed);
        self.stack.pop();
        r
    }

    fn evaluate_passes(
        &mut self,
        t: usize,
        goal: u32,
        depth: u32,
        named: &[u32],
        open: &[u32],
        indexed: bool,
    ) -> Result<(), Stop> {
        self.tables[t].status = TStatus::InProgress;
        loop {
            // a table that leads so far starts a pass; a table that depends on one is solved once in its pass
            if self.tables[t].low >= self.tables[t].dfn {
                self.pass += 1;
            }
            self.tables[t].pass = self.pass;
            let before = self.answers_total;
            // the two lists merged in clause order (one list when the goal is not indexed)
            let mut ia: usize = 0;
            let mut ib: usize = 0;
            while ia < named.len() || (indexed && ib < open.len()) {
                let ci;
                if !indexed || ib >= open.len() || (ia < named.len() && named[ia] < open[ib]) {
                    ci = named[ia];
                    ia += 1;
                } else {
                    ci = open[ib];
                    ib += 1;
                }
                self.step()?;
                let m = self.mark();
                let cl = &self.clauses[ix(ci)];
                let mut vars: Vec<u32> = vec![NONE; ix(cl.nvars)];
                let head = build(&mut self.heap, &mut self.hargs, &cl.cells, &cl.args, cl.head, &mut vars);
                if self.unify(goal, head) {
                    let cl = &self.clauses[ix(ci)];
                    let goals = goals_of(&mut self.heap, &mut self.hargs, cl, &mut vars);
                    let k = Cont { kind: ContKind::Answer, goals: &[], i: 0, depth: 0, next: None, table: t, head: goal };
                    self.solve_body(&goals, 0, depth, &k)?;
                }
                self.undo(m);
            }
            if self.answers_total == before {
                break;
            }
            if self.tables[t].low < self.tables[t].dfn {
                break; // not a leader: the table it depends on repeats the pass
            }
        }
        if self.tables[t].low >= self.tables[t].dfn {
            // this table leads: it and every table met under it that waited on it are complete
            let dfn = self.tables[t].dfn;
            let mut j: usize = 0;
            while j < self.waiting.len() {
                let u = self.waiting[j];
                if self.tables[u].dfn >= dfn {
                    self.tables[u].status = TStatus::Complete;
                    self.tables[u].listed = false;
                    self.waiting.swap_remove(j);
                } else {
                    j += 1;
                }
            }
            self.tables[t].status = TStatus::Complete;
        } else {
            if !self.tables[t].listed {
                self.waiting.push(t);
            }
            self.tables[t].listed = true;
            self.tables[t].status = TStatus::Incomplete;
        }
        Ok(())
    }

    // ---- what the bridge reads

    /// The unknowns of the last question, in the order they appear.
    pub fn unknowns(&self) -> Vec<Vec<u8>> {
        self.q_vars.clone()
    }

    /// The answers of the last question, in the order found: each a list of values as texts, one per unknown.
    pub fn answers(&self) -> Vec<Vec<Vec<u8>>> {
        self.results.clone()
    }

    /// One figure: answers steps depth tables ns stepbudget depthlimit stepsdeclared depthdeclared clauses peakbytes;
    /// -1 for any other name (ASCII case ignored).
    pub fn stat(&self, name: &[u8]) -> f64 {
        let is = |n: &str| name.eq_ignore_ascii_case(n.as_bytes());
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        if is("answers") {
            crate::common::f64_of_usize(self.results.len())
        } else if is("steps") {
            crate::common::f64_of_u64(self.steps_used)
        } else if is("depth") {
            f64::from(self.depth_used)
        } else if is("tables") {
            f64::from(self.tables_used)
        } else if is("ns") {
            crate::common::f64_of_u64(self.ask_ns)
        } else if is("stepbudget") {
            crate::common::f64_of_u64(self.steps)
        } else if is("depthlimit") {
            f64::from(self.depth)
        } else if is("stepsdeclared") {
            flag(self.steps_declared)
        } else if is("depthdeclared") {
            flag(self.depth_declared)
        } else if is("clauses") {
            crate::common::f64_of_usize(self.clauses.len())
        } else if is("peakbytes") {
            crate::common::f64_of_usize(self.counting.peak)
        } else {
            -1.0
        }
    }
}

// ---------------------------------------------------------------- parser

#[derive(Default)]
struct Parsed {
    clauses: Vec<Clause>,
    steps: u64,
    steps_line: u32,
    steps_bad: bool,
    depth: u32,
    depth_line: u32,
    depth_bad: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tok {
    Ident,
    Variable,
    Number,
    Str,
    LParen,
    RParen,
    LBrack,
    RBrack,
    Bar,
    Comma,
    Dot,
    Implies,
    Op,
    KwNot,
    Directive,
    Eof,
    Bad,
}

/// A clause refused while it is read; the reason is in the database's message.
struct Syntax;

struct Parser<'a> {
    d: &'a mut Db,
    src: &'a [u8],
    out: &'a mut Parsed,
    i: usize,
    line: u32,
    col_start: usize,
    tok: Tok,
    tline: u32,
    tcol: usize,
    text: Vec<u8>,
    op: Op,
    // the clause being built
    cells: Vec<TCell>,
    args: Vec<u32>,
    vnames: Vec<Vec<u8>>,
    q_named: usize,
}

impl<'a> Parser<'a> {
    fn new(d: &'a mut Db, src: &'a [u8], out: &'a mut Parsed) -> Parser<'a> {
        Parser {
            d,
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
            cells: Vec::new(),
            args: Vec::new(),
            vnames: Vec::new(),
            q_named: 0,
        }
    }

    fn err(&mut self, why: &[u8]) -> Code {
        let d = &mut *self.d;
        d.code = Code::Syntax;
        d.msg.clear();
        d.msg.extend_from_slice(format!("LOGIC-SYNTAX line {} column {}: ", self.tline, self.tcol).as_bytes());
        d.msg.extend_from_slice(why);
        Code::Syntax
    }

    /// err with the text of the token found after `before` and before `after`
    fn err_found(&mut self, before: &[u8], after: &[u8]) -> Code {
        let why = [before, self.found().as_slice(), after].concat();
        self.err(&why)
    }

    fn found(&self) -> Vec<u8> {
        if self.tok == Tok::Eof { b"the end of the text".to_vec() } else { self.text.clone() }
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
            self.tok = if self.text.as_slice() == b"not" {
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
            while self.i < s.len() && s[self.i] != b'"' && s[self.i] != b'\n' {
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
            b'[' => self.tok = Tok::LBrack,
            b']' => self.tok = Tok::RBrack,
            b'|' => self.tok = Tok::Bar,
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

    fn reset_clause(&mut self) {
        self.cells.clear();
        self.args.clear();
        self.vnames.clear();
    }

    fn program(&mut self) -> Option<Code> {
        self.next();
        while self.tok != Tok::Eof {
            if self.tok == Tok::Directive {
                if let Some(c) = self.directive() {
                    return Some(c);
                }
                continue;
            }
            if let Some(c) = self.clause(false) {
                return Some(c);
            }
        }
        None
    }

    /// a question: goals, an optional final '.'; it becomes the clause ?q(named unknowns) :- goals.
    fn question(&mut self) -> Option<Code> {
        self.next();
        self.clause(true)
    }

    fn directive(&mut self) -> Option<Code> {
        let is_steps = self.text.as_slice() == b"#steps";
        let is_depth = self.text.as_slice() == b"#depth";
        if !is_steps && !is_depth {
            let why = [b"'".as_slice(), &self.text, b"' is not a directive here; the directives are #steps and #depth"]
                .concat();
            return Some(self.err(&why));
        }
        let line = self.tline;
        self.next();
        let mut bad = true;
        let mut v: u64 = 0;
        if self.tok == Tok::Number {
            v = std::str::from_utf8(&self.text).ok().and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
            bad = v < 1 || v > (if is_steps { MAX_STEPS } else { u64::from(MAX_DEPTH) });
            self.next();
        } else {
            while self.tok != Tok::Dot && self.tok != Tok::Eof {
                self.next();
            }
        }
        if self.tok != Tok::Dot {
            return Some(self.err(b"a directive ends with '.'"));
        }
        self.next();
        if is_steps {
            self.out.steps_line = line;
            self.out.steps_bad = bad;
            self.out.steps = v;
        } else {
            self.out.depth_line = line;
            self.out.depth_bad = bad;
            self.out.depth = u32::try_from(v.min(u64::from(MAX_DEPTH))).unwrap_or(MAX_DEPTH);
        }
        None
    }

    fn var_id(&mut self, name: &[u8]) -> u32 {
        if name != b"_"
            && let Some(i) = self.vnames.iter().position(|n| n.as_slice() == name)
        {
            return u32_of(i);
        }
        self.vnames.push(name.to_vec());
        u32_of(self.vnames.len() - 1)
    }

    fn cell(&mut self, c: TCell) -> u32 {
        self.cells.push(c);
        u32_of(self.cells.len() - 1)
    }

    fn fun_cell(&mut self, sym: u32, kids: &[u32]) -> u32 {
        let start = u32_of(self.args.len());
        self.args.extend_from_slice(kids);
        self.cell(TCell { kind: TKind::Fun, a: sym, b: u32_of(kids.len()), c: start })
    }

    /// term := Var | const | name '(' term, ... ')' | '[' ']' | '[' term, ... [ '|' term ] ']'
    fn term(&mut self) -> Result<Option<u32>, Syntax> {
        match self.tok {
            Tok::Variable => {
                let name = self.text.clone();
                let id = self.var_id(&name);
                self.next();
                Ok(Some(self.cell(TCell::v(id))))
            }
            Tok::Number | Tok::Str => {
                let name = self.text.clone();
                let sym = self.d.intern(&name);
                self.next();
                Ok(Some(self.cell(TCell::atom(sym))))
            }
            Tok::Ident => {
                let name = self.text.clone();
                let sym = self.d.intern(&name);
                self.next();
                if self.tok != Tok::LParen {
                    return Ok(Some(self.cell(TCell::atom(sym))));
                }
                self.next();
                let mut kids: Vec<u32> = Vec::new();
                loop {
                    let Some(k) = self.term()? else {
                        self.err_found(b"expected a term, found '", b"'");
                        return Err(Syntax);
                    };
                    kids.push(k);
                    if self.tok == Tok::Comma {
                        self.next();
                        continue;
                    }
                    if self.tok == Tok::RParen {
                        self.next();
                        break;
                    }
                    self.err_found(b"expected ',' or ')' after an argument, found '", b"'");
                    return Err(Syntax);
                }
                if kids.len() > ix(MAX_ARITY) {
                    let why = format!("a term has {} arguments; the limit is {MAX_ARITY}", kids.len());
                    let line = self.tline;
                    self.d.fail(Code::ArityLimit, line, why.as_bytes());
                    return Err(Syntax);
                }
                Ok(Some(self.fun_cell(sym, &kids)))
            }
            Tok::LBrack => {
                self.next();
                let nil = self.d.intern(b"[]");
                if self.tok == Tok::RBrack {
                    self.next();
                    return Ok(Some(self.cell(TCell::atom(nil))));
                }
                let mut items: Vec<u32> = Vec::new();
                let mut tail: Option<u32> = None;
                loop {
                    let Some(k) = self.term()? else {
                        self.err_found(b"expected a term in a list, found '", b"'");
                        return Err(Syntax);
                    };
                    items.push(k);
                    if self.tok == Tok::Comma {
                        self.next();
                        continue;
                    }
                    if self.tok == Tok::Bar {
                        self.next();
                        match self.term()? {
                            Some(t) => tail = Some(t),
                            None => {
                                self.err_found(b"expected the tail of a list after '|', found '", b"'");
                                return Err(Syntax);
                            }
                        }
                    }
                    if self.tok != Tok::RBrack {
                        self.err_found(b"a list ends with ']', found '", b"'");
                        return Err(Syntax);
                    }
                    self.next();
                    break;
                }
                let dot = self.d.intern(b".");
                let mut acc = match tail {
                    Some(t) => t,
                    None => self.cell(TCell::atom(nil)),
                };
                let mut j = items.len();
                while j > 0 {
                    j -= 1;
                    acc = self.fun_cell(dot, &[items[j], acc]);
                }
                Ok(Some(acc))
            }
            _ => Ok(None),
        }
    }

    fn clause(&mut self, is_question: bool) -> Option<Code> {
        match self.clause_inner(is_question) {
            Ok(c) => c,
            // a refusal raised while parsing names its own code (a term past the arity limit is LOGIC-ARITY-LIMIT, not
            // LOGIC-SYNTAX); one raised with no code set is syntax (query.zig, 72e83d71b)
            Err(Syntax) => Some(if self.d.code == Code::None { Code::Syntax } else { self.d.code }),
        }
    }

    fn clause_inner(&mut self, is_question: bool) -> Result<Option<Code>, Syntax> {
        self.reset_clause();
        let line = self.tline;
        let mut head: u32 = NONE;
        if !is_question {
            if self.tok != Tok::Ident {
                return Ok(Some(
                    self.err_found(b"a clause begins with a predicate name (a lowercase letter), found '", b"'"),
                ));
            }
            head = self.term()?.unwrap_or(NONE);
            if self.tok != Tok::Implies && self.tok != Tok::Dot {
                return Ok(Some(self.err_found(b"a clause ends with '.', found '", b"'")));
            }
        }
        let mut body: Vec<Lit> = Vec::new();
        let has_body = is_question || self.tok == Tok::Implies;
        if self.tok == Tok::Implies {
            self.next();
        }
        if has_body {
            loop {
                let lline = self.tline;
                if self.tok == Tok::KwNot {
                    self.next();
                    if self.tok != Tok::Ident {
                        return Ok(Some(self.err_found(b"'not' is followed by a goal, found '", b"'")));
                    }
                    let t = self.term()?.unwrap_or(NONE);
                    body.push(Lit { kind: Kind::Neg, op: Op::Eq, t, l: NONE, r: NONE, line: lline });
                } else {
                    let Some(l) = self.term()? else {
                        return Ok(Some(self.err_found(b"expected a goal, found '", b"'")));
                    };
                    if self.tok == Tok::Op {
                        let op = self.op;
                        self.next();
                        let Some(r) = self.term()? else {
                            return Ok(Some(self.err_found(b"expected a term after the comparison, found '", b"'")));
                        };
                        body.push(Lit { kind: Kind::Cmp, op, t: NONE, l, r, line: lline });
                    } else {
                        let c = self.cells[ix(l)];
                        if c.kind == TKind::V {
                            return Ok(Some(self.err(b"a goal is a predicate, not an unknown")));
                        }
                        if self.d.nums[ix(c.a)].is_some() {
                            return Ok(Some(self.err(b"a goal is a predicate, not a number")));
                        }
                        body.push(Lit { kind: Kind::Pos, op: Op::Eq, t: l, l: NONE, r: NONE, line: lline });
                    }
                }
                if self.tok == Tok::Comma {
                    self.next();
                    continue;
                }
                break;
            }
        }
        if is_question {
            if self.tok == Tok::Dot {
                self.next();
            }
            if self.tok != Tok::Eof {
                return Ok(Some(self.err_found(b"a question ends after its goals, found '", b"'")));
            }
            // ?q(the named unknowns, in order of appearance)
            let mut named: Vec<u32> = Vec::new();
            for vi in 0..self.vnames.len() {
                if self.vnames[vi].first() != Some(&b'_') {
                    let c = self.cell(TCell::v(u32_of(vi)));
                    named.push(c);
                }
            }
            self.q_named = self.vnames.iter().filter(|n| n.first() != Some(&b'_')).count();
            let qsym = self.d.intern(b"?q");
            head = self.fun_cell(qsym, &named);
            // the named unknowns go first in var_names, as the answers list them; every cell follows the new order
            let mut order: Vec<usize> = Vec::with_capacity(self.vnames.len());
            order.extend((0..self.vnames.len()).filter(|&vi| self.vnames[vi].first() != Some(&b'_')));
            order.extend((0..self.vnames.len()).filter(|&vi| self.vnames[vi].first() == Some(&b'_')));
            let mut remap: Vec<u32> = vec![0; self.vnames.len()];
            for (oi, &vi) in order.iter().enumerate() {
                remap[vi] = u32_of(oi);
            }
            for c in &mut self.cells {
                if c.kind == TKind::V {
                    c.a = remap[ix(c.a)];
                }
            }
            let reordered: Vec<Vec<u8>> = order.iter().map(|&vi| self.vnames[vi].clone()).collect();
            self.vnames = reordered;
        } else {
            if self.tok != Tok::Dot {
                return Ok(Some(self.err_found(b"a clause ends with '.', found '", b"'")));
            }
            self.next();
        }
        let names = std::mem::take(&mut self.vnames);
        self.out.clauses.push(Clause {
            cells: self.cells.clone(),
            args: self.args.clone(),
            head,
            body,
            nvars: u32_of(names.len()),
            var_names: names,
            line,
        });
        Ok(None)
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn answers_text(d: &Db) -> String {
        let mut lines: Vec<String> = Vec::new();
        for r in &d.results {
            let mut one = String::new();
            for (i, v) in r.iter().enumerate() {
                if i > 0 {
                    one.push(' ');
                }
                one.push_str(&String::from_utf8_lossy(&d.q_vars[i]));
                one.push('=');
                one.push_str(&String::from_utf8_lossy(v));
            }
            lines.push(one);
        }
        lines.sort();
        lines.iter().map(|l| format!("{l}; ")).collect()
    }

    #[test]
    fn left_recursion_ends_and_gives_tier_1s_closure() {
        let mut d = Db::new();
        let src = "edge(a, b). edge(b, c). edge(c, a). edge(c, d).\npath(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).";
        assert_eq!(d.load(src.as_bytes()), Code::None);
        assert_eq!(d.ask(b"path(a, X)"), Code::None);
        assert_eq!(answers_text(&d), "X=a; X=b; X=c; X=d; ");
        assert_eq!(d.ask(b"path(X, d)"), Code::None);
        assert_eq!(answers_text(&d), "X=a; X=b; X=c; ");
    }

    #[test]
    fn compound_terms_append_every_split_of_a_list() {
        let mut d = Db::new();
        assert_eq!(d.load(b"append([], L, L).\nappend([H | T], L, [H | R]) :- append(T, L, R)."), Code::None);
        assert_eq!(d.ask(b"append(X, Y, [a, b])"), Code::None);
        assert_eq!(answers_text(&d), "X=[] Y=[a, b]; X=[a, b] Y=[]; X=[a] Y=[b]; ");
    }

    #[test]
    fn negation_comparisons_and_the_runtime_refusals() {
        let mut d = Db::new();
        let src = "node(a). node(b). node(c). edge(a, b). age(a, 30). age(b, 40).\nlinked(X) :- edge(X, _).\nalone(X) :- node(X), not linked(X).\nolder(X, Y) :- age(X, A), age(Y, B), A > B.\nbad(X) :- not linked(X), node(X).\nsink(X) :- node(X), not edge(X, _).\ncmp(X) :- X < 3, node(X).";
        assert_eq!(d.load(src.as_bytes()), Code::None);
        assert_eq!(d.ask(b"alone(X)"), Code::None);
        assert_eq!(answers_text(&d), "X=b; X=c; ");
        assert_eq!(d.ask(b"older(X, Y)"), Code::None);
        assert_eq!(answers_text(&d), "X=b Y=a; ");
        assert_eq!(d.ask(b"sink(X)"), Code::None);
        assert_eq!(answers_text(&d), "X=b; X=c; ");
        assert_eq!(d.ask(b"bad(X)"), Code::Flounder);
        assert_eq!(d.ask(b"cmp(X)"), Code::UnboundComparison);
    }

    #[test]
    fn the_budgets_stop_an_endless_search_by_name() {
        let mut d = Db::new();
        assert_eq!(d.load(b"#steps 5000. #depth 50.\nnat(z).\nnat(s(X)) :- nat(X)."), Code::None);
        let c = d.ask(b"nat(X)");
        assert!(c == Code::StepBudget || c == Code::DepthLimit);
    }

    #[test]
    fn the_court() {
        let cases: [(&str, Code); 7] = [
            ("p(a). p(a, b).", Code::Arity),
            ("p(X) :- q(X), not p(X).", Code::NegationCycle),
            ("#steps lots.", Code::StepsUnreadable),
            ("#depth 0.", Code::DepthUnreadable),
            ("p(a) :- .", Code::Syntax),
            ("p([a, b).", Code::Syntax),
            ("wide(a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, a16, a17, a18, a19, a20, a21, a22, a23, a24, a25, a26, a27, a28, a29, a30, a31, a32, a33).", Code::ArityLimit),
        ];
        for (src, code) in cases {
            let mut d = Db::new();
            let got = d.load(src.as_bytes());
            assert_eq!(got, code, "case '{src}': {}", String::from_utf8_lossy(d.error_text()));
        }
    }

    #[test]
    fn texts_and_figures_the_bridge_reads() {
        let mut d = Db::new();
        assert_eq!(d.load(b"p(a). p(a, b)."), Code::Arity);
        assert_eq!(d.error_text(), b"LOGIC-ARITY line 1: p is used with 1 argument at line 1, and with 2 here");
        assert_eq!(d.load(b"p(a) :- ."), Code::Syntax);
        assert_eq!(d.error_text(), b"LOGIC-SYNTAX line 1 column 9: expected a goal, found '.'");
        assert_eq!(d.load(b"\"ab"), Code::Syntax);
        assert_eq!(
            d.error_text(),
            b"LOGIC-SYNTAX line 1 column 1: a clause begins with a predicate name (a lowercase letter), found 'an unclosed text'"
        );
        let mut d = Db::new();
        assert_eq!(d.load(b"q(a). q(b). r(X, Y) :- q(X), q(Y), X != Y."), Code::None);
        assert_eq!(d.ask(b"r(X, Y)"), Code::None);
        assert_eq!(d.unknowns(), vec![b"X".to_vec(), b"Y".to_vec()]);
        assert_eq!(d.answers(), vec![vec![b"a".to_vec(), b"b".to_vec()], vec![b"b".to_vec(), b"a".to_vec()]]);
        assert_eq!(d.stat(b"ANSWERS"), 2.0);
        assert_eq!(d.stat(b"clauses"), 3.0);
        assert_eq!(d.stat(b"nothing"), -1.0);
        assert!(d.stat(b"peakbytes") > 0.0);
        assert_eq!(d.set_steps(0.5), Code::StepsUnreadable);
        assert_eq!(d.error_text(), b"LOGIC-STEPS-UNREADABLE: the step budget must be a whole number from 1 to 1000000000");
        assert_eq!(d.set_depth(3.0), Code::None);
        assert_eq!(d.stat(b"depthlimit"), 3.0);
    }
}
