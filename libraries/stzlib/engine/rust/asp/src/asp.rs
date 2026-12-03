//! The asp group: answer set programming through clingo 5.8.3, vendored (stzlib-logic R6). Ported from
//! engine/src/asp.zig (stzlib 9f08c4dec) function for function, with the bridge's answers of ring_bridge_asp.zig.
//!
//! A program in clingo's language is added to the base part, grounded once and solved; each answer set is returned as
//! the list of its shown atoms as text, sorted. Budgets: the most answer sets to return (0: all), and a number of
//! milliseconds -- a watchdog thread calls clingo_control_interrupt at the deadline (clingo is built without threads, so
//! its asynchronous solving is not used). Refusals, named: LOGIC-ASP-SYNTAX, LOGIC-ASP-GROUND, LOGIC-ASP-SOLVE,
//! LOGIC-NO-MEMORY.
//!
//! One difference, recorded in the group's report: a program text holding a zero byte is refused as LOGIC-ASP-SYNTAX.
//! asp.zig hands clingo a copy ending in a zero byte, and clingo reads the text up to the first zero byte and drops the
//! rest without a word.
//!
//! Every clingo call is here, each with its SAFETY comment; the declarations are ffi.rs.

use crate::ffi;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const VERSION: &str = "5.8.3";

/// The refusals, numbered as asp.zig numbers them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    None = 0,
    Syntax = 1,
    Ground = 2,
    Solve = 3,
    NoMemory = 4,
}

impl Code {
    pub fn name(self) -> &'static str {
        match self {
            Code::None => "",
            Code::Syntax => "LOGIC-ASP-SYNTAX",
            Code::Ground => "LOGIC-ASP-GROUND",
            Code::Solve => "LOGIC-ASP-SOLVE",
            Code::NoMemory => "LOGIC-NO-MEMORY",
        }
    }

    fn from_number(n: i64) -> Option<Code> {
        match n {
            0 => Some(Code::None),
            1 => Some(Code::Syntax),
            2 => Some(Code::Ground),
            3 => Some(Code::Solve),
            4 => Some(Code::NoMemory),
            _ => None,
        }
    }
}

/// asp.zig's Status: -1 unsolved, 0 stopped by the budget, 10 answer sets found, 20 none exists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Unsolved = -1,
    Stopped = 0,
    Satisfiable = 10,
    Unsatisfiable = 20,
}

struct State {
    ctl: *mut ffi::Control,
    grounded: bool,
    status: Status,
    /// every answer set was returned
    exhausted: bool,
    models: Vec<Vec<Vec<u8>>>,
    /// the last refusal's text; kept until the next refusal, as asp.zig keeps it
    msg: Vec<u8>,
    solve_ns: u64,
}

/// One clingo control and what its last solve found.
pub struct Asp {
    state: Mutex<State>,
    /// What clingo's logger said since the last call. clingo writes it through the pointer handed to
    /// clingo_control_new, so it lives in a box of its own, at one address for the control's life.
    log: Box<Mutex<Vec<u8>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// clingo's logger: every message since the last call, joined by spaces (asp.zig's `logger`).
unsafe extern "C" fn logger(_code: c_int, message: *const c_char, data: *mut c_void) {
    if data.is_null() || message.is_null() {
        return;
    }
    // SAFETY: data is the log box handed to clingo_control_new for this control, alive until after the control is
    // freed (Asp's drop frees the control first); message is a zero-terminated text clingo lends for the call.
    let (log, text) = unsafe { (&*data.cast::<Mutex<Vec<u8>>>(), CStr::from_ptr(message)) };
    let mut l = lock(log);
    if !l.is_empty() {
        l.push(b' ');
    }
    l.extend_from_slice(text.to_bytes());
}

impl Drop for Asp {
    fn drop(&mut self) {
        let st = lock(&self.state);
        // SAFETY: ctl is the control clingo_control_new made for this Asp, freed once, here.
        unsafe { ffi::clingo_control_free(st.ctl) };
    }
}

/// A new control, or None when clingo could not start one.
pub fn new() -> Option<Asp> {
    let log: Box<Mutex<Vec<u8>>> = Box::new(Mutex::new(Vec::new()));
    // "0": every answer set unless a limit is asked; the solve below stops at the limit itself
    let args: [*const c_char; 1] = [c"0".as_ptr()];
    let mut ctl: *mut ffi::Control = std::ptr::null_mut();
    let data = std::ptr::from_ref::<Mutex<Vec<u8>>>(&log).cast_mut().cast::<c_void>();
    // SAFETY: args holds one zero-terminated text, alive for the call; the logger and its data stay valid while the
    // control lives (the box is the Asp's own and outlives the control); ctl is written by the call.
    let ok = unsafe { ffi::clingo_control_new(args.as_ptr(), args.len(), Some(logger), data, 20, &mut ctl) };
    if !ok || ctl.is_null() {
        return None;
    }
    let state = State {
        ctl,
        grounded: false,
        status: Status::Unsolved,
        exhausted: false,
        models: Vec::new(),
        msg: Vec::new(),
        solve_ns: 0,
    };
    Some(Asp { state: Mutex::new(state), log })
}

impl Asp {
    /// asp.zig's `fail`: the refusal's text is its name, what failed, then what clingo said.
    fn fail(&self, st: &mut State, c: Code, what: &str) -> Code {
        st.msg.clear();
        st.msg.extend_from_slice(c.name().as_bytes());
        st.msg.extend_from_slice(b": ");
        st.msg.extend_from_slice(what.as_bytes());
        let log = lock(&self.log);
        if !log.is_empty() {
            st.msg.extend_from_slice(b" -- ");
            st.msg.extend_from_slice(&log);
        } else {
            // SAFETY: clingo_error_message answers clingo's last error text, zero-terminated, or null.
            let m = unsafe { ffi::clingo_error_message() };
            if !m.is_null() {
                st.msg.extend_from_slice(b" -- ");
                // SAFETY: m is non-null and zero-terminated, owned by clingo until its next call.
                st.msg.extend_from_slice(unsafe { CStr::from_ptr(m) }.to_bytes());
            }
        }
        c
    }

    fn clear_log(&self) {
        lock(&self.log).clear();
    }
}

/// Adds program text to the base part: 0, or the refusal's number. A text that does not parse is refused.
pub fn add(s: Option<&Asp>, text: &[u8]) -> i32 {
    let Some(s) = s else { return -1 };
    let mut st = lock(&s.state);
    s.clear_log();
    let Ok(z) = CString::new(text) else {
        return s.fail(&mut st, Code::Syntax, "the program holds a zero byte") as i32;
    };
    // SAFETY: ctl is this Asp's live control; the part name and the program are zero-terminated texts alive for the
    // call; no parameters.
    let ok = unsafe { ffi::clingo_control_add(st.ctl, c"base".as_ptr(), std::ptr::null(), 0, z.as_ptr()) };
    if !ok {
        return s.fail(&mut st, Code::Syntax, "the program does not parse") as i32;
    }
    st.grounded = false;
    Code::None as i32
}

/// The watchdog of a time budget: at the deadline it interrupts the control; dropped, it is told to stop and joined.
struct Watchdog {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    fn start(ctl: *mut ffi::Control, ms: u32) -> Option<Watchdog> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let theirs = Arc::clone(&stop);
        let addr = ctl.expose_provenance();
        let thread = std::thread::Builder::new()
            .name(String::from("stz-asp-watchdog"))
            .spawn(move || {
                let deadline = Instant::now() + Duration::from_millis(u64::from(ms));
                let (flag, cv) = &*theirs;
                let mut done = lock(flag);
                while !*done {
                    let now = Instant::now();
                    if now >= deadline {
                        let ctl = std::ptr::with_exposed_provenance_mut::<ffi::Control>(addr);
                        // SAFETY: the control lives until the solve that started this watchdog has joined it;
                        // clingo_control_interrupt is clingo's way to stop a solve from another thread.
                        unsafe { ffi::clingo_control_interrupt(ctl) };
                        return;
                    }
                    done = cv.wait_timeout(done, deadline - now).map_or_else(|p| p.into_inner().0, |(g, _)| g);
                }
            })
            .ok()?;
        Some(Watchdog { stop, thread: Some(thread) })
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let (flag, cv) = &*self.stop;
        *lock(flag) = true;
        cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Grounds what was added (once) and solves: at most `max_models` answer sets (0: all) within `ms` (0: no limit).
fn solve_state(s: &Asp, st: &mut State, max_models: u64, ms: u32) -> Code {
    s.clear_log();
    st.models.clear();
    st.exhausted = false;
    if !st.grounded {
        let parts = [ffi::Part { name: c"base".as_ptr(), params: std::ptr::null(), size: 0 }];
        // SAFETY: ctl is live; one part, its name zero-terminated and alive for the call; no ground callback.
        let ok = unsafe { ffi::clingo_control_ground(st.ctl, parts.as_ptr(), parts.len(), std::ptr::null(), std::ptr::null_mut()) };
        if !ok {
            return s.fail(st, Code::Ground, "grounding refused the program");
        }
        st.grounded = true;
    }
    let _dog = if ms > 0 {
        match Watchdog::start(st.ctl, ms) {
            Some(d) => Some(d),
            None => return s.fail(st, Code::NoMemory, "the time budget's thread could not start"),
        }
    } else {
        None
    };
    let mut h: *mut ffi::SolveHandle = std::ptr::null_mut();
    // SAFETY: ctl is live; no assumptions, no event callback; h is written by the call.
    let ok = unsafe {
        ffi::clingo_control_solve(st.ctl, ffi::MODE_YIELD, std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut(), &mut h)
    };
    if !ok || h.is_null() {
        return s.fail(st, Code::Solve, "the solve did not start");
    }
    let close = |h: *mut ffi::SolveHandle| {
        // SAFETY: h is the live solve handle of this call, closed once.
        let _ = unsafe { ffi::clingo_solve_handle_close(h) };
    };
    let mut syms: Vec<ffi::Symbol> = Vec::new();
    let mut text: Vec<u8> = Vec::new();
    loop {
        if max_models > 0 && u64::try_from(st.models.len()).unwrap_or(u64::MAX) >= max_models {
            break;
        }
        // SAFETY: h is the live solve handle.
        if !unsafe { ffi::clingo_solve_handle_resume(h) } {
            close(h);
            return s.fail(st, Code::Solve, "the solve failed");
        }
        let mut m: *const ffi::Model = std::ptr::null();
        // SAFETY: h is live; m is written by the call (null when no model is left).
        if !unsafe { ffi::clingo_solve_handle_model(h, &mut m) } {
            close(h);
            return s.fail(st, Code::Solve, "the solve failed");
        }
        if m.is_null() {
            break;
        }
        let mut n: usize = 0;
        // SAFETY: m is the model clingo just yielded, valid until the next resume; n is written by the call.
        if !unsafe { ffi::clingo_model_symbols_size(m, ffi::SHOW_SHOWN, &mut n) } {
            close(h);
            return s.fail(st, Code::Solve, "a model could not be read");
        }
        syms.clear();
        syms.resize(n, 0);
        // SAFETY: syms holds n symbols, as clingo_model_symbols_size counted for the same model and selection.
        if !unsafe { ffi::clingo_model_symbols(m, ffi::SHOW_SHOWN, syms.as_mut_ptr(), n) } {
            close(h);
            return s.fail(st, Code::Solve, "a model could not be read");
        }
        let mut atoms: Vec<Vec<u8>> = Vec::with_capacity(n);
        for &sym in &syms {
            let mut len: usize = 0;
            // SAFETY: sym is a symbol of the live model; len is written by the call.
            let _ = unsafe { ffi::clingo_symbol_to_string_size(sym, &mut len) };
            text.clear();
            text.resize(len, 0);
            // SAFETY: text holds len bytes, the size clingo gave for this symbol, the final zero counted.
            let _ = unsafe { ffi::clingo_symbol_to_string(sym, text.as_mut_ptr().cast::<c_char>(), len) };
            // the size counts the final zero
            atoms.push(text[..len.saturating_sub(1)].to_vec());
        }
        atoms.sort();
        st.models.push(atoms);
    }
    let mut res: std::ffi::c_uint = 0;
    // SAFETY: h is live; res is written by the call.
    let _ = unsafe { ffi::clingo_solve_handle_get(h, &mut res) };
    close(h);
    st.exhausted = res & ffi::RESULT_EXHAUSTED != 0;
    st.status = if !st.models.is_empty() {
        Status::Satisfiable
    } else if res & ffi::RESULT_UNSAT != 0 {
        Status::Unsatisfiable
    } else {
        Status::Stopped
    };
    if res & ffi::RESULT_INTERRUPTED != 0 && st.models.is_empty() {
        st.status = Status::Stopped;
    }
    Code::None
}

/// The bridge's solve: 10, 20 or 0 (the status), -1 when refused or for no program. A limit below 1 is all; a number
/// of milliseconds outside 1 to 4,000,000,000 is no limit, as ring_bridge_asp.zig reads them.
pub fn solve(s: Option<&Asp>, max_models: i64, ms: i64) -> i32 {
    let Some(s) = s else { return -1 };
    let max = if max_models >= 1 { u64::try_from(max_models.min(1_000_000_000_000_000)).unwrap_or(0) } else { 0 };
    let ms = if (1..=4_000_000_000).contains(&ms) { u32::try_from(ms).unwrap_or(0) } else { 0 };
    let mut st = lock(&s.state);
    let t0 = Instant::now();
    let c = solve_state(s, &mut st, max, ms);
    st.solve_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
    if c != Code::None {
        return -1;
    }
    st.status as i32
}

/// The answer sets of the last solve, each the sorted list of its atoms as text; none for no program.
pub fn answer_sets(s: Option<&Asp>) -> Vec<Vec<Vec<u8>>> {
    s.map(|s| lock(&s.state).models.clone()).unwrap_or_default()
}

/// count, exhausted, status or ns, the name in either case; -1 for another name or no program.
pub fn stat(s: Option<&Asp>, name: &[u8]) -> i64 {
    let Some(s) = s else { return -1 };
    let st = lock(&s.state);
    if name.eq_ignore_ascii_case(b"count") {
        i64::try_from(st.models.len()).unwrap_or(i64::MAX)
    } else if name.eq_ignore_ascii_case(b"exhausted") {
        i64::from(st.exhausted)
    } else if name.eq_ignore_ascii_case(b"status") {
        i64::from(st.status as i32)
    } else if name.eq_ignore_ascii_case(b"ns") {
        i64::try_from(st.solve_ns).unwrap_or(i64::MAX)
    } else {
        -1
    }
}

/// The last refusal's text; empty for no program, or none yet.
pub fn error(s: Option<&Asp>) -> Vec<u8> {
    s.map(|s| lock(&s.state).msg.clone()).unwrap_or_default()
}

/// The name of code `n` (0 to 4); empty for any other number.
pub fn code_name(n: i64) -> Vec<u8> {
    Code::from_number(n).map(|c| c.name().as_bytes().to_vec()).unwrap_or_default()
}

pub fn version() -> Vec<u8> {
    VERSION.as_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_answer_sets_then_a_fixed_point() {
        let s = new().expect("clingo starts");
        assert_eq!(add(Some(&s), b"a :- not b. b :- not a."), 0);
        assert_eq!(solve(Some(&s), 0, 0), 10);
        // clingo's order of the answer sets is its own (this build finds {b} first); the guard compares them sorted
        let mut sets = answer_sets(Some(&s));
        sets.sort();
        assert_eq!(sets, vec![vec![b"a".to_vec()], vec![b"b".to_vec()]]);
        assert_eq!(stat(Some(&s), b"exhausted"), 1);
    }

    #[test]
    fn a_syntax_error_is_refused_by_name() {
        let s = new().expect("clingo starts");
        assert_eq!(add(Some(&s), b"p(a :- q."), 1);
        assert!(error(Some(&s)).starts_with(b"LOGIC-ASP-SYNTAX: the program does not parse"));
        assert_eq!(add(Some(&s), b"a.\0b."), 1);
    }
}
