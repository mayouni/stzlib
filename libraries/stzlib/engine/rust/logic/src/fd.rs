//! Tier 3 -- constraints over finite domains (stzlib-logic R5).
//!
//! A problem is variables, each with a finite set of whole numbers (its domain), and constraints over them:
//!   linear          a1*x1 + a2*x2 + ... OP c, with OP one of = != <= >= < >
//!   all different   no two of the listed variables take the same value
//! Solving answers a solution (a value for every variable), that there is none, or that the budget stopped it.
//!
//! Two methods, one answer:
//!   search  propagation removes the values no solution can take -- bounds reasoning on linear constraints, value
//!           removal and a pigeonhole count on all-different -- then a depth-first search tries the variable with the
//!           fewest values left, value by value, propagating after each choice
//!   SAT     the problem is encoded as clauses (one Boolean for each variable and value: the direct encoding) and
//!           solved by the vendored Kissat; all-different and linear constraints over one or two variables are
//!           encoded, and a wider linear constraint is refused for this method by name
//! `auto` takes SAT when every constraint can be encoded and the domains hold more than AUTO_SAT_VALUES values in all,
//! and search otherwise. EVERY solution, from either method, is checked against every constraint before it is
//! returned (LOGIC-FD-SOLUTION-WRONG otherwise).
//!
//! Ported from `engine/src/fd.zig` (stzlib 9f08c4dec): the same domains as bits, the same propagation in the same
//! order, the same choice of variable and value, the same encoding clause for clause, the same texts and figures.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * an all-different over NO variable holds, and propagation passes it by; the Zig's pigeonhole count computes
//!   `minInt(i64) - maxInt(i64)` for it, an overflow that stops the host;
//! * the Zig's out-of-memory paths (LOGIC-NO-MEMORY from an allocation) have no counterpart: Rust stops on an
//!   allocation that fails; the code and its name are kept for the SAT solver that cannot start and the encoding
//!   Kissat refuses.

use crate::sat;
use std::time::Instant;

pub const MAX_WIDTH: i64 = 65_536;
pub const MAX_VARS: usize = 1_000_000;
pub const AUTO_SAT_VALUES: u64 = 2_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    None = 0,
    Domain = 1,
    Variable = 2,
    Constraint = 3,
    NotEncodable = 4,
    SolvedOnce = 5,
    SolutionWrong = 6,
    NoMemory = 7,
}

impl Code {
    pub const COUNT: usize = 8;

    pub fn name(self) -> &'static str {
        match self {
            Code::None => "",
            Code::Domain => "LOGIC-FD-DOMAIN",
            Code::Variable => "LOGIC-FD-VARIABLE",
            Code::Constraint => "LOGIC-FD-CONSTRAINT",
            Code::NotEncodable => "LOGIC-FD-NOT-ENCODABLE",
            Code::SolvedOnce => "LOGIC-FD-SOLVED-ONCE",
            Code::SolutionWrong => "LOGIC-FD-SOLUTION-WRONG",
            Code::NoMemory => "LOGIC-NO-MEMORY",
        }
    }

    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(n: usize) -> Option<Code> {
        [
            Code::None,
            Code::Domain,
            Code::Variable,
            Code::Constraint,
            Code::NotEncodable,
            Code::SolvedOnce,
            Code::SolutionWrong,
            Code::NoMemory,
        ]
        .get(n)
        .copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Eq,
    Ne,
    Le,
    Ge,
    Lt,
    Gt,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Auto = 0,
    Search = 1,
    Sat = 2,
}

impl Method {
    pub fn number(self) -> i64 {
        self as i64
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Unsolved = -1,
    Stopped = 0,
    Solved = 10,
    None = 20,
}

impl Status {
    pub fn number(self) -> i64 {
        self as i64
    }
}

struct Linear {
    coefs: Vec<i64>,
    vars: Vec<u32>,
    op: Op,
    c: i64,
}

enum Constraint {
    Linear(Linear),
    AllDiff(Vec<u32>),
}

/// a domain: the values base .. base + width - 1 that are still possible, one bit each
#[derive(Clone, Copy)]
struct Dom {
    base: i64,
    width: u32,
    /// offset of the first word of this variable's bits in the store
    first: u32,
}

/// The search stopped: by its budget, by the count, or by a refused solution.
struct Stop;

fn ix(x: u32) -> usize {
    usize::try_from(x).unwrap_or(usize::MAX)
}

fn words_of(width: u32) -> u32 {
    width.div_ceil(64)
}

fn ns_of(t: &Instant) -> u64 {
    u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// A domain offset known to be inside 0 .. width - 1, as a u32.
fn off(o: i64) -> u32 {
    u32::try_from(o).unwrap_or(u32::MAX)
}

fn bit_is(words: &[u64], d: Dom, o: i64) -> bool {
    if o < 0 || o >= i64::from(d.width) {
        return false;
    }
    let u = off(o);
    words[ix(d.first + u / 64)] & (1u64 << (u % 64)) != 0
}

fn clear_bit(words: &mut [u64], d: Dom, o: i64) -> bool {
    if o < 0 || o >= i64::from(d.width) {
        return false;
    }
    let u = off(o);
    let mask = 1u64 << (u % 64);
    let w = ix(d.first + u / 64);
    if words[w] & mask == 0 {
        return false;
    }
    words[w] &= !mask;
    true
}

fn lowest(words: &[u64], d: Dom) -> Option<i64> {
    let nw = words_of(d.width);
    let mut i: u32 = 0;
    while i < nw {
        let w = words[ix(d.first + i)];
        if w != 0 {
            return Some(d.base + i64::from(i) * 64 + i64::from(w.trailing_zeros()));
        }
        i += 1;
    }
    None
}

fn highest(words: &[u64], d: Dom) -> Option<i64> {
    let mut i: u32 = words_of(d.width);
    while i > 0 {
        i -= 1;
        let w = words[ix(d.first + i)];
        if w != 0 {
            return Some(d.base + i64::from(i) * 64 + 63 - i64::from(w.leading_zeros()));
        }
    }
    None
}

fn size(words: &[u64], d: Dom) -> u64 {
    let a = ix(d.first);
    let b = ix(d.first + words_of(d.width));
    words[a..b].iter().map(|w| u64::from(w.count_ones())).sum()
}

/// removes the values below lo; false when the domain empties
fn keep_at_least(words: &mut [u64], d: Dom, lo: i64, changed: &mut bool) -> bool {
    let Some(mut v) = lowest(words, d) else { return false };
    while v < lo {
        clear_bit(words, d, v - d.base);
        *changed = true;
        match lowest(words, d) {
            Some(x) => v = x,
            None => return false,
        }
    }
    true
}

fn keep_at_most(words: &mut [u64], d: Dom, hi: i64, changed: &mut bool) -> bool {
    let Some(mut v) = highest(words, d) else { return false };
    while v > hi {
        clear_bit(words, d, v - d.base);
        *changed = true;
        match highest(words, d) {
            Some(x) => v = x,
            None => return false,
        }
    }
    true
}

/// Zig's @divFloor.
fn floor_div(a: i128, b: i128) -> i128 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) { q - 1 } else { q }
}

fn ceil_div(a: i128, b: i128) -> i128 {
    -floor_div(-a, b)
}

/// A bound known to be inside i64 (it lies between a domain's values), as an i64.
fn narrow(x: i128) -> i64 {
    i64::try_from(x).unwrap_or(if x < 0 { i64::MIN } else { i64::MAX })
}

/// sum of coefs*x <= c: tighten each variable's bounds; false on an empty domain
fn propagate_le(words: &mut [u64], doms: &[Dom], coefs: &[i64], vars: &[u32], c: i128, changed: &mut bool) -> bool {
    let mut smin: i128 = 0;
    for (&k, &v) in coefs.iter().zip(vars) {
        let d = doms[ix(v)];
        let Some(lo) = lowest(words, d) else { return false };
        let Some(hi) = highest(words, d) else { return false };
        smin += if k >= 0 { i128::from(k) * i128::from(lo) } else { i128::from(k) * i128::from(hi) };
    }
    if smin > c {
        return false;
    }
    for (&k, &v) in coefs.iter().zip(vars) {
        if k == 0 {
            continue;
        }
        let d = doms[ix(v)];
        let (Some(lo), Some(hi)) = (lowest(words, d), highest(words, d)) else { return false };
        let mine: i128 = if k >= 0 { i128::from(k) * i128::from(lo) } else { i128::from(k) * i128::from(hi) };
        let room = c - (smin - mine); // k*x <= room
        if k > 0 {
            let bound = floor_div(room, i128::from(k));
            if bound < i128::from(hi)
                && !keep_at_most(words, d, narrow(bound.max(i128::from(d.base) - 1)), changed)
            {
                return false;
            }
        } else {
            let bound = ceil_div(room, i128::from(k)); // x >= room / k (k < 0)
            if bound > i128::from(lo)
                && !keep_at_least(words, d, narrow(bound.min(i128::from(d.base) + i128::from(d.width))), changed)
            {
                return false;
            }
        }
    }
    true
}

fn op_holds(op: Op, s: i128, c: i64) -> bool {
    let cc = i128::from(c);
    match op {
        Op::Eq => s == cc,
        Op::Ne => s != cc,
        Op::Le => s <= cc,
        Op::Ge => s >= cc,
        Op::Lt => s < cc,
        Op::Gt => s > cc,
    }
}

/// The operator a text names, or None.
pub fn op_of(text: &[u8]) -> Option<Op> {
    let pairs: [(&[u8], Op); 6] =
        [(b"=", Op::Eq), (b"!=", Op::Ne), (b"<=", Op::Le), (b">=", Op::Ge), (b"<", Op::Lt), (b">", Op::Gt)];
    pairs.iter().find(|(t, _)| *t == text).map(|(_, o)| *o)
}

struct Search {
    /// the domains as the search narrows them
    cur: Vec<u64>,
    first_found: bool,
    values: Vec<i64>,
}

pub struct Problem {
    doms: Vec<Dom>,
    /// every domain's bits, as given
    words: Vec<u64>,
    cons: Vec<Constraint>,
    pub status: Status,
    pub solution: Vec<i64>,
    pub checked: bool,
    pub method_used: Method,
    pub code: Code,
    msg: Vec<u8>,
    // figures of the last solve
    pub nodes: u64,
    pub propagations: u64,
    pub solutions_counted: u64,
    pub sat_vars: u64,
    pub sat_clauses: u64,
    pub solve_ns: u64,
    // the search
    node_budget: u64,
    deadline_ns: u64,
    timer: Instant,
    count_limit: u64,
}

impl Default for Problem {
    fn default() -> Self {
        Self::new()
    }
}

impl Problem {
    pub fn new() -> Problem {
        Problem {
            doms: Vec::new(),
            words: Vec::new(),
            cons: Vec::new(),
            status: Status::Unsolved,
            solution: Vec::new(),
            checked: false,
            method_used: Method::Auto,
            code: Code::None,
            msg: Vec::new(),
            nodes: 0,
            propagations: 0,
            solutions_counted: 0,
            sat_vars: 0,
            sat_clauses: 0,
            solve_ns: 0,
            node_budget: 0,
            deadline_ns: 0,
            timer: Instant::now(),
            count_limit: 1,
        }
    }

    pub fn fail(&mut self, c: Code, why: &str) -> Code {
        self.code = c;
        self.msg.clear();
        self.msg.extend_from_slice(c.name().as_bytes());
        self.msg.extend_from_slice(b": ");
        self.msg.extend_from_slice(why.as_bytes());
        c
    }

    pub fn error_text(&self) -> &[u8] {
        &self.msg
    }

    pub fn variables(&self) -> usize {
        self.doms.len()
    }

    pub fn constraints(&self) -> usize {
        self.cons.len()
    }

    /// a variable with the values lo .. hi; answers its number (from 1), or 0 with the reason
    pub fn add_range(&mut self, lo: i64, hi: i64) -> u32 {
        if self.status != Status::Unsolved {
            self.fail(Code::SolvedOnce, "the problem was solved; make a new one");
            return 0;
        }
        if lo > hi {
            self.fail(Code::Domain, &format!("the domain {lo} .. {hi} is empty"));
            return 0;
        }
        let span = i128::from(hi) - i128::from(lo) + 1;
        if span > i128::from(MAX_WIDTH) {
            self.fail(
                Code::Domain,
                &format!("the domain {lo} .. {hi} holds {span} values; a domain spans at most {MAX_WIDTH}"),
            );
            return 0;
        }
        if self.doms.len() >= MAX_VARS {
            self.fail(Code::Domain, &format!("a problem holds at most {MAX_VARS} variables"));
            return 0;
        }
        let width = u32::try_from(span).unwrap_or(0);
        let first = u32::try_from(self.words.len()).unwrap_or(u32::MAX);
        let nw = words_of(width);
        self.words.extend(std::iter::repeat_n(!0u64, ix(nw)));
        let rem = width % 64;
        if rem != 0 {
            self.words[ix(first + nw - 1)] = (1u64 << rem) - 1;
        }
        self.doms.push(Dom { base: lo, width, first });
        self.code = Code::None;
        u32::try_from(self.doms.len()).unwrap_or(0)
    }

    /// a variable with exactly the listed values
    pub fn add_values(&mut self, values: &[i64]) -> u32 {
        let Some(&v0) = values.first() else {
            self.fail(Code::Domain, "a variable with no value has an empty domain");
            return 0;
        };
        let mut lo = v0;
        let mut hi = v0;
        for &v in values {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let id = self.add_range(lo, hi);
        if id == 0 {
            return 0;
        }
        let d = self.doms[ix(id - 1)];
        let a = ix(d.first);
        let b = ix(d.first + words_of(d.width));
        self.words[a..b].fill(0);
        for &v in values {
            let o = off(v - lo);
            self.words[ix(d.first + o / 64)] |= 1u64 << (o % 64);
        }
        id
    }

    fn check_vars(&mut self, vars: &[u32]) -> Code {
        let n = self.doms.len();
        for (i, &v) in vars.iter().enumerate() {
            if v == 0 || ix(v) > n {
                return self.fail(
                    Code::Variable,
                    &format!("variable {} of the constraint, {v}, does not exist (there are {n})", i + 1),
                );
            }
        }
        Code::None
    }

    pub fn add_linear(&mut self, coefs: &[i64], vars: &[u32], op: Op, c: i64) -> Code {
        self.code = Code::None;
        if self.status != Status::Unsolved {
            return self.fail(Code::SolvedOnce, "the problem was solved; make a new one");
        }
        if coefs.len() != vars.len() || vars.is_empty() {
            return self.fail(
                Code::Constraint,
                &format!("{} coefficients and {} variables do not pair up", coefs.len(), vars.len()),
            );
        }
        for &k in coefs {
            if !(-1_000_000_000..=1_000_000_000).contains(&k) {
                return self.fail(Code::Constraint, &format!("a coefficient, {k}, is past 10^9"));
            }
        }
        if self.check_vars(vars) != Code::None {
            return self.code;
        }
        let vs: Vec<u32> = vars.iter().map(|&v| v - 1).collect();
        self.cons.push(Constraint::Linear(Linear { coefs: coefs.to_vec(), vars: vs, op, c }));
        Code::None
    }

    pub fn add_all_different(&mut self, vars: &[u32]) -> Code {
        self.code = Code::None;
        if self.status != Status::Unsolved {
            return self.fail(Code::SolvedOnce, "the problem was solved; make a new one");
        }
        if self.check_vars(vars) != Code::None {
            return self.code;
        }
        self.cons.push(Constraint::AllDiff(vars.iter().map(|&v| v - 1).collect()));
        Code::None
    }

    // ---------------------------------------------------------------- checking a solution

    fn holds(&self, values: &[i64]) -> Option<usize> {
        for (ci, c) in self.cons.iter().enumerate() {
            match c {
                Constraint::Linear(l) => {
                    let mut s: i128 = 0;
                    for (&k, &v) in l.coefs.iter().zip(&l.vars) {
                        s += i128::from(k) * i128::from(values[ix(v)]);
                    }
                    if !op_holds(l.op, s, l.c) {
                        return Some(ci);
                    }
                }
                Constraint::AllDiff(vs) => {
                    for (i, &x) in vs.iter().enumerate() {
                        for &y in &vs[i + 1..] {
                            if values[ix(x)] == values[ix(y)] {
                                return Some(ci);
                            }
                        }
                    }
                }
            }
        }
        // every value inside its domain as given
        for (vi, d) in self.doms.iter().enumerate() {
            let o = values[vi] - d.base;
            if o < 0 || o >= i64::from(d.width) {
                return Some(self.cons.len());
            }
            let u = off(o);
            if self.words[ix(d.first + u / 64)] & (1u64 << (u % 64)) == 0 {
                return Some(self.cons.len());
            }
        }
        None
    }

    fn accept(&mut self, values: &[i64]) -> Code {
        if let Some(ci) = self.holds(values) {
            self.checked = false;
            if ci == self.cons.len() {
                return self.fail(Code::SolutionWrong, "the solution puts a variable outside its domain");
            }
            return self.fail(Code::SolutionWrong, &format!("the solution breaks constraint {}", ci + 1));
        }
        self.solution.clear();
        self.solution.extend_from_slice(values);
        self.checked = true;
        Code::None
    }

    // ---------------------------------------------------------------- solving

    pub fn encodable(&self) -> bool {
        self.cons.iter().all(|c| match c {
            Constraint::Linear(l) => l.vars.len() <= 2,
            Constraint::AllDiff(_) => true,
        })
    }

    fn total_values(&self) -> u64 {
        self.doms.iter().map(|d| u64::from(d.width)).sum()
    }

    /// Solves once. `count_limit` > 1 counts solutions with search (up to that many); the first one is kept.
    pub fn solve(&mut self, method: Method, node_budget: u64, ms: u32, count_limit: u64) -> Code {
        self.code = Code::None;
        if self.status != Status::Unsolved {
            return self.fail(Code::SolvedOnce, "the problem was solved; make a new one");
        }
        self.timer = Instant::now();
        let c = self.solve_timed(method, node_budget, ms, count_limit);
        self.solve_ns = ns_of(&self.timer);
        c
    }

    fn solve_timed(&mut self, method: Method, node_budget: u64, ms: u32, count_limit: u64) -> Code {
        self.node_budget = node_budget;
        self.deadline_ns = u64::from(ms) * 1_000_000;
        self.count_limit = count_limit.max(1);
        let mut m = method;
        if m == Method::Auto {
            m = if self.encodable() && self.total_values() > AUTO_SAT_VALUES && count_limit <= 1 {
                Method::Sat
            } else {
                Method::Search
            };
        }
        if m == Method::Sat && !self.encodable() {
            return self.fail(
                Code::NotEncodable,
                "a linear constraint over more than two variables has no clauses in the direct encoding; solve it with search",
            );
        }
        if m == Method::Sat && count_limit > 1 {
            return self.fail(Code::NotEncodable, "counting solutions is done by search");
        }
        self.method_used = m;
        if m == Method::Sat { self.solve_sat() } else { self.solve_search() }
    }

    // ---- search

    fn budget_left(&self) -> bool {
        if self.node_budget > 0 && self.nodes >= self.node_budget {
            return false;
        }
        if self.deadline_ns > 0 && self.nodes % 256 == 0 && ns_of(&self.timer) >= self.deadline_ns {
            return false;
        }
        true
    }

    fn propagate(&mut self, s: &mut Search) -> bool {
        let mut changed = true;
        while changed {
            changed = false;
            self.propagations += 1;
            let doms = &self.doms;
            for c in &self.cons {
                match c {
                    Constraint::Linear(l) => {
                        let cc = i128::from(l.c);
                        if matches!(l.op, Op::Le | Op::Lt | Op::Eq) {
                            let lim = if l.op == Op::Lt { cc - 1 } else { cc };
                            if !propagate_le(&mut s.cur, doms, &l.coefs, &l.vars, lim, &mut changed) {
                                return false;
                            }
                        }
                        if matches!(l.op, Op::Ge | Op::Gt | Op::Eq) {
                            // sum >= c  <=>  sum of -coefs <= -c
                            let lim = if l.op == Op::Gt { -(cc + 1) } else { -cc };
                            let negs: Vec<i64> = l.coefs.iter().map(|&k| -k).collect();
                            if !propagate_le(&mut s.cur, doms, &negs, &l.vars, lim, &mut changed) {
                                return false;
                            }
                        }
                        if l.op == Op::Ne {
                            // when every variable but one is fixed, the last loses the one value that makes the sum c
                            let mut open: Option<usize> = None;
                            let mut sum: i128 = 0;
                            let mut many = false;
                            for (i, (&k, &v)) in l.coefs.iter().zip(&l.vars).enumerate() {
                                let d = doms[ix(v)];
                                let Some(lo) = lowest(&s.cur, d) else { return false };
                                if Some(lo) == highest(&s.cur, d) {
                                    sum += i128::from(k) * i128::from(lo);
                                } else if open.is_none() {
                                    open = Some(i);
                                } else {
                                    many = true;
                                }
                            }
                            if !many {
                                if let Some(i) = open {
                                    let k = i128::from(l.coefs[i]);
                                    let rest = cc - sum;
                                    if k != 0 && rest % k == 0 {
                                        let v = rest / k;
                                        let d = doms[ix(l.vars[i])];
                                        if v >= i128::from(d.base) && v < i128::from(d.base) + i128::from(d.width) {
                                            if clear_bit(&mut s.cur, d, narrow(v - i128::from(d.base))) {
                                                changed = true;
                                            }
                                            if lowest(&s.cur, d).is_none() {
                                                return false;
                                            }
                                        }
                                    }
                                } else if sum == cc {
                                    return false;
                                }
                            }
                        }
                    }
                    Constraint::AllDiff(vs) => {
                        // a fixed variable's value leaves the others; two fixed on one value, or fewer values than
                        // variables in all, is a contradiction
                        for &x in vs {
                            let dx = doms[ix(x)];
                            let Some(lo) = lowest(&s.cur, dx) else { return false };
                            if Some(lo) != highest(&s.cur, dx) {
                                continue;
                            }
                            for &y in vs {
                                if y != x {
                                    let dy = doms[ix(y)];
                                    if clear_bit(&mut s.cur, dy, lo - dy.base) {
                                        changed = true;
                                        if lowest(&s.cur, dy).is_none() {
                                            return false;
                                        }
                                    }
                                }
                            }
                        }
                        if vs.is_empty() {
                            continue;
                        }
                        let mut lo_all: i64 = i64::MAX;
                        let mut hi_all: i64 = i64::MIN;
                        for &x in vs {
                            let d = doms[ix(x)];
                            let (Some(lo), Some(hi)) = (lowest(&s.cur, d), highest(&s.cur, d)) else { return false };
                            lo_all = lo_all.min(lo);
                            hi_all = hi_all.max(hi);
                        }
                        let n = i128::try_from(vs.len()).unwrap_or(i128::MAX);
                        if i128::from(hi_all) - i128::from(lo_all) + 1 < n {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    fn dfs(&mut self, s: &mut Search) -> Result<(), Stop> {
        if !self.budget_left() {
            return Err(Stop);
        }
        self.nodes += 1;
        if !self.propagate(s) {
            return Ok(());
        }
        // the open variable with the fewest values left
        let mut best: Option<usize> = None;
        let mut best_size: u64 = u64::MAX;
        for (vi, &d) in self.doms.iter().enumerate() {
            let n = size(&s.cur, d);
            if n > 1 && n < best_size {
                best = Some(vi);
                best_size = n;
            }
        }
        let Some(vi) = best else {
            for (k, &d) in self.doms.iter().enumerate() {
                s.values[k] = lowest(&s.cur, d).unwrap_or(d.base);
            }
            self.solutions_counted += 1;
            if !s.first_found {
                s.first_found = true;
                let values = s.values.clone();
                if self.accept(&values) != Code::None {
                    return Err(Stop);
                }
            }
            if self.solutions_counted >= self.count_limit {
                return Err(Stop);
            }
            return Ok(());
        };
        let d = self.doms[vi];
        let saved = s.cur.clone();
        let mut v = lowest(&saved, d);
        let a = ix(d.first);
        let b = ix(d.first + words_of(d.width));
        while let Some(val) = v {
            s.cur.copy_from_slice(&saved);
            // the variable takes val
            s.cur[a..b].fill(0);
            let o = off(val - d.base);
            s.cur[ix(d.first + o / 64)] = 1u64 << (o % 64);
            self.dfs(s)?;
            // the next value of the saved domain
            let mut next: Option<i64> = None;
            let mut w = val + 1;
            while w < d.base + i64::from(d.width) {
                if bit_is(&saved, d, w - d.base) {
                    next = Some(w);
                    break;
                }
                w += 1;
            }
            v = next;
        }
        s.cur.copy_from_slice(&saved);
        Ok(())
    }

    fn solve_search(&mut self) -> Code {
        let mut s = Search { cur: self.words.clone(), first_found: false, values: vec![0; self.doms.len()] };
        let mut stopped_by_budget = false;
        if self.dfs(&mut s).is_err() {
            if self.code != Code::None {
                return self.code; // the check refused a solution
            }
            stopped_by_budget = !(s.first_found && self.solutions_counted >= self.count_limit);
        }
        if s.first_found {
            self.status = Status::Solved;
        } else {
            self.status = if stopped_by_budget { Status::Stopped } else { Status::None };
        }
        // counting, stopped by its budget after the first solution: the count is a floor, and status says solved
        Code::None
    }

    // ---- SAT, the direct encoding

    fn add_sat(&mut self, s: &mut sat::Sat, clause: &[i64]) -> Code {
        if s.add_clause(clause) != sat::Code::None {
            let why = format!("the encoding was refused: {}", String::from_utf8_lossy(s.error_text()));
            return self.fail(Code::NoMemory, &why);
        }
        Code::None
    }

    fn solve_sat(&mut self) -> Code {
        let Some(mut s) = sat::Sat::create() else {
            return self.fail(Code::NoMemory, "the SAT solver could not start");
        };
        // variable vi takes value base + o  <=>  Boolean first_lit[vi] + o (only the values in its domain)
        let doms = self.doms.clone();
        let mut first_lit: Vec<i64> = Vec::with_capacity(doms.len());
        let mut next: i64 = 1;
        for d in &doms {
            first_lit.push(next);
            next += i64::from(d.width);
        }
        self.sat_vars = u64::try_from(next - 1).unwrap_or(0);
        let lit = |vi: u32, value: i64| first_lit[ix(vi)] + (value - doms[ix(vi)].base);
        let mut cl: Vec<i64> = Vec::new();
        // each variable takes exactly one of its values
        for (vi, &d) in doms.iter().enumerate() {
            cl.clear();
            let mut o: u32 = 0;
            while o < d.width {
                if bit_is(&self.words, d, i64::from(o)) {
                    cl.push(first_lit[vi] + i64::from(o));
                } else if self.add_sat(&mut s, &[-(first_lit[vi] + i64::from(o))]) != Code::None {
                    return self.code;
                }
                o += 1;
            }
            if self.add_sat(&mut s, &cl) != Code::None {
                return self.code;
            }
            for i in 0..cl.len() {
                for j in i + 1..cl.len() {
                    if self.add_sat(&mut s, &[-cl[i], -cl[j]]) != Code::None {
                        return self.code;
                    }
                }
            }
        }
        let ncons = self.cons.len();
        for ci in 0..ncons {
            let clauses = self.encode(ci, &doms, &lit);
            for c in clauses {
                if self.add_sat(&mut s, &c) != Code::None {
                    return self.code;
                }
            }
        }
        self.sat_clauses = s.nclauses;
        let conflicts: u32 = if self.node_budget > 0 { u32::try_from(self.node_budget).unwrap_or(u32::MAX) } else { 0 };
        let left_ms: u32 = if self.deadline_ns > 0 {
            let left = self.deadline_ns.saturating_sub(ns_of(&self.timer)) / 1_000_000;
            u32::try_from(left.max(1)).unwrap_or(u32::MAX)
        } else {
            0
        };
        if s.solve(conflicts, left_ms) != sat::Code::None {
            let why = String::from_utf8_lossy(s.error_text()).into_owned();
            return self.fail(Code::SolutionWrong, &why);
        }
        match s.status {
            sat::Status::Sat => {
                let mut values: Vec<i64> = vec![0; doms.len()];
                for (vi, &d) in doms.iter().enumerate() {
                    values[vi] = d.base;
                    let mut o: u32 = 0;
                    while o < d.width {
                        if s.value(first_lit[vi] + i64::from(o)) > 0 {
                            values[vi] = d.base + i64::from(o);
                            break;
                        }
                        o += 1;
                    }
                }
                self.solutions_counted = 1;
                if self.accept(&values) != Code::None {
                    return self.code;
                }
                self.status = Status::Solved;
            }
            sat::Status::Unsat => self.status = Status::None,
            _ => self.status = Status::Stopped,
        }
        Code::None
    }

    /// The clauses of constraint `ci`, in the Zig's order: every value (pair) that breaks it is forbidden.
    fn encode(&self, ci: usize, doms: &[Dom], lit: &dyn Fn(u32, i64) -> i64) -> Vec<Vec<i64>> {
        let mut out: Vec<Vec<i64>> = Vec::new();
        match &self.cons[ci] {
            Constraint::AllDiff(vs) => {
                // each value is taken by at most one of the variables
                for (i, &x) in vs.iter().enumerate() {
                    for &y in &vs[i + 1..] {
                        let dx = doms[ix(x)];
                        let dy = doms[ix(y)];
                        let mut o: u32 = 0;
                        while o < dx.width {
                            let val = dx.base + i64::from(o);
                            if bit_is(&self.words, dx, i64::from(o)) && bit_is(&self.words, dy, val - dy.base) {
                                out.push(vec![-lit(x, val), -lit(y, val)]);
                            }
                            o += 1;
                        }
                    }
                }
            }
            Constraint::Linear(l) => {
                if l.vars.len() == 1 {
                    let d = doms[ix(l.vars[0])];
                    let mut o: u32 = 0;
                    while o < d.width {
                        if bit_is(&self.words, d, i64::from(o)) {
                            let val = d.base + i64::from(o);
                            if !op_holds(l.op, i128::from(l.coefs[0]) * i128::from(val), l.c) {
                                out.push(vec![-lit(l.vars[0], val)]);
                            }
                        }
                        o += 1;
                    }
                } else {
                    let x = l.vars[0];
                    let y = l.vars[1];
                    let dx = doms[ix(x)];
                    let dy = doms[ix(y)];
                    let mut ox: u32 = 0;
                    while ox < dx.width {
                        if bit_is(&self.words, dx, i64::from(ox)) {
                            let mut oy: u32 = 0;
                            while oy < dy.width {
                                if bit_is(&self.words, dy, i64::from(oy)) {
                                    let vx = dx.base + i64::from(ox);
                                    let vy = dy.base + i64::from(oy);
                                    let sum = i128::from(l.coefs[0]) * i128::from(vx)
                                        + i128::from(l.coefs[1]) * i128::from(vy);
                                    if x == y {
                                        if vx == vy
                                            && !op_holds(l.op, i128::from(l.coefs[0] + l.coefs[1]) * i128::from(vx), l.c)
                                        {
                                            out.push(vec![-lit(x, vx)]);
                                        }
                                    } else if !op_holds(l.op, sum, l.c) {
                                        out.push(vec![-lit(x, vx), -lit(y, vy)]);
                                    }
                                }
                                oy += 1;
                            }
                        }
                        ox += 1;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queens(p: &mut Problem, n: u32) {
        let q: Vec<u32> = (0..n).map(|_| p.add_range(1, i64::from(n))).collect();
        assert_eq!(p.add_all_different(&q), Code::None);
        for i in 0..q.len() {
            for j in i + 1..q.len() {
                let dist = i64::try_from(j - i).unwrap();
                // |qi - qj| != j - i
                assert_eq!(p.add_linear(&[1, -1], &[q[i], q[j]], Op::Ne, dist), Code::None);
                assert_eq!(p.add_linear(&[1, -1], &[q[i], q[j]], Op::Ne, -dist), Code::None);
            }
        }
    }

    #[test]
    fn eight_queens_search_counts_92_sat_finds_one_3_queens_has_none() {
        let mut p = Problem::new();
        queens(&mut p, 8);
        assert_eq!(p.solve(Method::Search, 0, 0, 1000), Code::None);
        assert_eq!(p.solutions_counted, 92);
        assert!(p.checked);

        let mut p = Problem::new();
        queens(&mut p, 8);
        assert_eq!(p.solve(Method::Sat, 0, 0, 1), Code::None);
        assert_eq!(p.status, Status::Solved);
        assert!(p.checked);

        for m in [Method::Search, Method::Sat] {
            let mut p = Problem::new();
            queens(&mut p, 3);
            assert_eq!(p.solve(m, 0, 0, 1), Code::None);
            assert_eq!(p.status, Status::None);
        }
    }

    #[test]
    fn send_more_money_by_search_sat_refuses_its_wide_sum_by_name() {
        let mut p = Problem::new();
        let v: Vec<u32> = (0..8).map(|_| p.add_range(0, 9)).collect();
        assert_eq!(p.add_all_different(&v), Code::None);
        assert_eq!(p.add_linear(&[1000, 91, -90, 1, -9000, -900, 10, -1], &v, Op::Eq, 0), Code::None);
        assert_eq!(p.add_linear(&[1], &[v[0]], Op::Ne, 0), Code::None);
        assert_eq!(p.add_linear(&[1], &[v[4]], Op::Ne, 0), Code::None);
        assert_eq!(p.solve(Method::Sat, 0, 0, 1), Code::NotEncodable);
        assert_eq!(p.solve(Method::Auto, 0, 0, 1), Code::None);
        assert_eq!(p.method_used, Method::Search);
        assert_eq!(p.status, Status::Solved);
        assert_eq!(p.solution, vec![9, 5, 6, 7, 1, 0, 8, 2]);
    }

    #[test]
    fn refusals() {
        let mut p = Problem::new();
        assert_eq!(p.add_range(5, 4), 0);
        assert_eq!(p.code, Code::Domain);
        assert_eq!(p.add_range(0, 100_000), 0);
        let x = p.add_range(0, 3);
        assert_eq!(p.add_all_different(&[x, 7]), Code::Variable);
        assert_eq!(p.add_linear(&[1, 2], &[x], Op::Eq, 0), Code::Constraint);
        assert_eq!(p.solve(Method::Search, 0, 0, 1), Code::None);
        assert_eq!(p.add_all_different(&[x]), Code::SolvedOnce);
    }

    #[test]
    fn a_node_budget_stops_a_search() {
        let mut p = Problem::new();
        queens(&mut p, 8);
        assert_eq!(p.solve(Method::Search, 5, 0, 1000), Code::None);
        assert_eq!(p.status, Status::Stopped);
    }

    #[test]
    fn an_empty_all_different_holds() {
        let mut p = Problem::new();
        let x = p.add_range(1, 2);
        assert_eq!(p.add_all_different(&[]), Code::None);
        assert_eq!(p.solve(Method::Search, 0, 0, 1), Code::None);
        assert_eq!(p.status, Status::Solved);
        assert_eq!(p.solution, vec![1]);
        assert_eq!(x, 1);
    }
}
