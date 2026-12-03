//! The group's SAT solver: Kissat 4.0.4, vendored (stzlib-logic R3).
//!
//! A problem is clauses over numbered variables: a literal is +v (v true) or -v (v false), and a clause holds when one
//! of its literals does. Solve answers satisfiable with a model, unsatisfiable, or stopped by its budget -- a number of
//! conflicts (a count, the same on every machine) and a number of milliseconds. Every satisfiable answer is checked
//! here, before it is returned, by evaluating every clause under the model: the clauses are kept for that.
//!
//! Ported from `engine/src/sat.zig` (stzlib 9f08c4dec), with the same refusals, texts and figures. The time budget is
//! the Zig's: Kissat 4.0.4 never calls the callback `kissat_set_terminate` stores, and polls the flag
//! `kissat_terminate` sets; so a watchdog thread waits for the deadline and calls `kissat_terminate`, the solve's
//! return wakes it, and it is joined before the answer is read. The Zig's `ResetEvent` is a channel here: the watchdog
//! waits on it with the deadline as its time limit, and the solve's end drops its sender.
//!
//! Refusals, named:
//!   LOGIC-SAT-LITERAL      a literal that is 0 inside a clause, or past the largest variable (2^28 - 1)
//!   LOGIC-SAT-BUDGET       the clauses would hold more than MAX_LITERALS literals
//!   LOGIC-SAT-SOLVED-ONCE  a clause added, or a solve asked, after the solve: Kissat solves a problem once
//!   LOGIC-SAT-MODEL-WRONG  the model Kissat returned leaves a clause false (never expected; it is checked)
//!   LOGIC-NO-MEMORY

use crate::ffi;
use std::ffi::{CStr, c_int};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const MAX_VAR: i64 = (1 << 28) - 1;
pub const MAX_LITERALS: usize = 50_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    None = 0,
    Literal = 1,
    Budget = 2,
    SolvedOnce = 3,
    ModelWrong = 4,
    NoMemory = 5,
}

impl Code {
    pub const COUNT: usize = 6;

    pub fn name(self) -> &'static str {
        match self {
            Code::None => "",
            Code::Literal => "LOGIC-SAT-LITERAL",
            Code::Budget => "LOGIC-SAT-BUDGET",
            Code::SolvedOnce => "LOGIC-SAT-SOLVED-ONCE",
            Code::ModelWrong => "LOGIC-SAT-MODEL-WRONG",
            Code::NoMemory => "LOGIC-NO-MEMORY",
        }
    }

    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(n: usize) -> Option<Code> {
        [Code::None, Code::Literal, Code::Budget, Code::SolvedOnce, Code::ModelWrong, Code::NoMemory].get(n).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Unsolved = -1,
    Stopped = 0,
    Sat = 10,
    Unsat = 20,
}

impl Status {
    pub fn number(self) -> i64 {
        self as i64
    }
}

pub struct Sat {
    k: *mut ffi::Kissat,
    /// every clause, each ended by 0, kept to check a model
    pub lits: Vec<i32>,
    pub nvars: u32,
    pub nclauses: u64,
    pub status: Status,
    /// model[v] = 1 or -1, v from 1
    pub model: Vec<i8>,
    pub checked: bool,
    pub code: Code,
    msg: Vec<u8>,
    pub solve_ns: u64,
    pub timed_out: bool,
}

impl Drop for Sat {
    fn drop(&mut self) {
        // SAFETY: k came from kissat_init in `create`, is non-null, and is released once, here.
        unsafe { ffi::kissat_release(self.k) };
    }
}

fn ns_of(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

fn ix(x: u32) -> usize {
    usize::try_from(x).unwrap_or(usize::MAX)
}

impl Sat {
    /// A new problem; None when Kissat could not start.
    pub fn create() -> Option<Sat> {
        // SAFETY: kissat_init takes nothing and answers a new solver or null.
        let k = unsafe { ffi::kissat_init() };
        if k.is_null() {
            return None;
        }
        Some(Sat {
            k,
            lits: Vec::new(),
            nvars: 0,
            nclauses: 0,
            status: Status::Unsolved,
            model: Vec::new(),
            checked: false,
            code: Code::None,
            msg: Vec::new(),
            solve_ns: 0,
            timed_out: false,
        })
    }

    fn fail(&mut self, c: Code, why: String) -> Code {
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

    /// One clause; an empty clause is allowed and makes the problem unsatisfiable.
    pub fn add_clause(&mut self, clause: &[i64]) -> Code {
        self.code = Code::None;
        if self.status != Status::Unsolved {
            return self.fail(
                Code::SolvedOnce,
                String::from("the problem was solved; Kissat solves a problem once -- make a new one"),
            );
        }
        for (i, &l) in clause.iter().enumerate() {
            if l == 0 {
                return self.fail(
                    Code::Literal,
                    format!("literal {} of the clause is 0; 0 ends a clause and is no literal", i + 1),
                );
            }
            if l > MAX_VAR || l < -MAX_VAR {
                return self.fail(
                    Code::Literal,
                    format!("literal {} of the clause, {l}, is past the largest variable, {MAX_VAR}", i + 1),
                );
            }
        }
        if self.lits.len() + clause.len() + 1 > MAX_LITERALS {
            return self.fail(Code::Budget, format!("the clauses would hold more than {MAX_LITERALS} literals"));
        }
        self.lits.reserve(clause.len() + 1);
        for &l in clause {
            // inside +-(2^28 - 1), checked above, so it is an i32 and its magnitude a u32
            let lit = i32::try_from(l).unwrap_or(0);
            let v = lit.unsigned_abs();
            self.lits.push(lit);
            if v > self.nvars {
                self.nvars = v;
            }
            // SAFETY: k is this problem's live solver; lit is a non-zero literal inside Kissat's range.
            unsafe { ffi::kissat_add(self.k, lit) };
        }
        self.lits.push(0);
        // SAFETY: as above; 0 ends the clause.
        unsafe { ffi::kissat_add(self.k, 0) };
        self.nclauses += 1;
        Code::None
    }

    /// Solves within a budget: at most `conflicts` conflicts and `ms` milliseconds (0: no limit of that kind).
    pub fn solve(&mut self, conflicts: u32, ms: u32) -> Code {
        self.code = Code::None;
        if self.status != Status::Unsolved {
            return self.fail(
                Code::SolvedOnce,
                String::from("the problem was solved; Kissat solves a problem once -- make a new one"),
            );
        }
        if conflicts > 0 {
            // SAFETY: k is this problem's live solver.
            unsafe { ffi::kissat_set_conflict_limit(self.k, conflicts) };
        }
        let timer = Instant::now();
        let mut dog: Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>, Arc<AtomicBool>)> = None;
        if ms > 0 {
            let deadline = Duration::from_millis(u64::from(ms));
            let (tx, rx) = mpsc::channel::<()>();
            let fired = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&fired);
            // the solver's address crosses to the watchdog as a number; it is a pointer again only for the one call
            let addr = self.k.expose_provenance();
            let spawned = std::thread::Builder::new().spawn(move || {
                if let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(deadline) {
                    flag.store(true, Ordering::SeqCst);
                    let k = std::ptr::with_exposed_provenance_mut::<ffi::Kissat>(addr);
                    // SAFETY: k is the solver whose solve is running; the solve's caller joins this thread before the
                    // solver can be released, and kissat_terminate only sets the flag the solve polls.
                    unsafe { ffi::kissat_terminate(k) };
                }
            });
            match spawned {
                Ok(t) => dog = Some((tx, t, fired)),
                Err(_) => return self.fail(Code::NoMemory, String::from("the time budget's thread could not start")),
            }
        }
        // SAFETY: k is this problem's live solver, and no other call on it runs but the watchdog's terminate.
        let r = unsafe { ffi::kissat_solve(self.k) };
        self.solve_ns = ns_of(timer.elapsed());
        if let Some((tx, t, fired)) = dog {
            drop(tx);
            let _ = t.join();
            self.timed_out = fired.load(Ordering::SeqCst);
        }
        match r {
            10 => {
                self.status = Status::Sat;
                self.model.clear();
                self.model.resize(ix(self.nvars) + 1, 0);
                self.model[0] = 0;
                let mut v: u32 = 1;
                while v <= self.nvars {
                    // an unconstrained variable may answer 0: it may take either value; it is read as true
                    let lit = c_int::try_from(v).unwrap_or(0);
                    // SAFETY: k is this problem's live solver, just solved satisfiable; v is one of its variables.
                    let x = unsafe { ffi::kissat_value(self.k, lit) };
                    self.model[ix(v)] = if x < 0 { -1 } else { 1 };
                    v += 1;
                }
                return self.check();
            }
            20 => self.status = Status::Unsat,
            _ => self.status = Status::Stopped,
        }
        Code::None
    }

    /// Every clause holds under the model.
    fn check(&mut self) -> Code {
        let mut i: usize = 0;
        let mut nth: u64 = 0;
        while i < self.lits.len() {
            nth += 1;
            let mut holds = false;
            while self.lits[i] != 0 {
                let l = self.lits[i];
                let v = ix(l.unsigned_abs());
                if (l > 0 && self.model[v] > 0) || (l < 0 && self.model[v] < 0) {
                    holds = true;
                }
                i += 1;
            }
            i += 1;
            if !holds {
                self.checked = false;
                return self.fail(Code::ModelWrong, format!("clause {nth} is false under the model Kissat returned"));
            }
        }
        self.checked = true;
        Code::None
    }

    /// 1 when v is true in the model, -1 when false, 0 when there is no model or v is outside it.
    pub fn value(&self, v: i64) -> i8 {
        if self.status != Status::Sat || v < 1 || v > i64::from(self.nvars) {
            return 0;
        }
        usize::try_from(v).ok().and_then(|i| self.model.get(i)).copied().unwrap_or(0)
    }
}

/// The vendored solver's version.
pub fn version() -> Vec<u8> {
    // SAFETY: kissat_version answers a static, NUL-ended text.
    let p = unsafe { ffi::kissat_version() };
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: as above: p is a NUL-ended text that lives as long as the process.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pigeonhole(s: &mut Sat, holes: i64) {
        // pigeon p in hole h is variable (p - 1) * holes + h; holes + 1 pigeons
        let pigeons = holes + 1;
        for p in 1..=pigeons {
            let c: Vec<i64> = (1..=holes).map(|h| (p - 1) * holes + h).collect();
            assert_eq!(s.add_clause(&c), Code::None);
        }
        for h in 1..=holes {
            for p1 in 1..=pigeons {
                for p2 in p1 + 1..=pigeons {
                    assert_eq!(s.add_clause(&[-((p1 - 1) * holes + h), -((p2 - 1) * holes + h)]), Code::None);
                }
            }
        }
    }

    #[test]
    fn a_satisfiable_problem_the_model_is_checked() {
        let mut s = Sat::create().unwrap();
        assert_eq!(s.add_clause(&[1, 2]), Code::None);
        assert_eq!(s.add_clause(&[-1, 2]), Code::None);
        assert_eq!(s.add_clause(&[1, -2]), Code::None);
        assert_eq!(s.solve(0, 0), Code::None);
        assert_eq!(s.status, Status::Sat);
        assert!(s.checked);
        assert_eq!(s.value(1), 1);
        assert_eq!(s.value(2), 1);
    }

    #[test]
    fn pigeonhole_6_pigeons_5_holes_no_solution() {
        let mut s = Sat::create().unwrap();
        pigeonhole(&mut s, 5);
        assert_eq!(s.solve(0, 0), Code::None);
        assert_eq!(s.status, Status::Unsat);
    }

    #[test]
    fn a_conflict_budget_stops_a_hard_problem() {
        let mut s = Sat::create().unwrap();
        pigeonhole(&mut s, 10);
        assert_eq!(s.solve(100, 0), Code::None);
        assert_eq!(s.status, Status::Stopped);
    }

    #[test]
    fn a_time_budget_stops_a_hard_problem() {
        let mut s = Sat::create().unwrap();
        pigeonhole(&mut s, 11);
        let t = Instant::now();
        assert_eq!(s.solve(0, 50), Code::None);
        assert_eq!(s.status, Status::Stopped);
        assert!(s.timed_out);
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_time_budget_that_is_not_reached_changes_nothing() {
        let mut s = Sat::create().unwrap();
        pigeonhole(&mut s, 4);
        assert_eq!(s.solve(0, 10_000), Code::None);
        assert_eq!(s.status, Status::Unsat);
        assert!(!s.timed_out);
    }

    #[test]
    fn refusals() {
        let mut s = Sat::create().unwrap();
        assert_eq!(s.add_clause(&[1, 0, 2]), Code::Literal);
        assert_eq!(s.add_clause(&[MAX_VAR + 1]), Code::Literal);
        assert_eq!(s.add_clause(&[1]), Code::None);
        assert_eq!(s.solve(0, 0), Code::None);
        assert_eq!(s.add_clause(&[2]), Code::SolvedOnce);
        assert_eq!(s.solve(0, 0), Code::SolvedOnce);
    }

    #[test]
    fn the_empty_clause_unsatisfiable() {
        let mut s = Sat::create().unwrap();
        assert_eq!(s.add_clause(&[]), Code::None);
        assert_eq!(s.solve(0, 0), Code::None);
        assert_eq!(s.status, Status::Unsat);
    }
}
