//! The operating system's boundary, rung B1 to B4 of SOFTANZA_OS_BOUNDARY_STUDY.md: a grant describes what a node may
//! reach, start runs a command inside it, wait answers how the run ended. On Windows the boundary is an AppContainer
//! (files and network) and a job object (children, memory, processor time); the calls to Windows are in win.rs.
//!
//! Ported from `engine/src/boundary.zig` at stzlib 9f08c4dec, function for function, with the same answers, the same
//! bounds and the same error texts. A grant is a number from 1 to 16 (the first free slot), as in Zig; it is not an
//! object in Haro's handle table, because the Zig bridge hands out and reads these numbers itself (`id(p)`), and
//! library code stores them and passes 0 for "the last error". The Zig file-level `var`s (the 16 slots, the last error,
//! the count walked) are one `State` behind a static `Mutex`. Carried differently, and recorded as divergences:
//!
//! * the processor seconds and the two flags (network, grant_path's write) are finite numbers: the seam refuses NaN
//!   and the infinities, where Zig takes NaN as a processor time of 0 and a flag that is on, and stops the host on an
//!   infinite processor time when the run starts;
//! * rules_left refuses a relative path when it would walk it, where Zig's openDirAbsolute asserts, which stops the
//!   host;
//! * rules_left goes through a link to a folder and enters each real folder once. Zig follows links too, but ends its
//!   walk without a word at the first that leads back or nowhere, and so answers 0 for a rule left after it;
//! * the error texts are kept whole; Zig formats them into 256 bytes, which every text it writes fits (paths are
//!   clipped to 200 bytes and names to 80 inside the texts, as here).

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

pub const MAX_SLOTS: usize = 16;
pub const MAX_PATHS: usize = 32;
pub const MAX_MSGS: usize = 32;
pub const MAX_CAPS: usize = 4;
pub const MAX_KEEPS: usize = 32;

pub(crate) const NOT_HERE: &[u8] = b"the OS boundary is built on Windows only; the Linux half is HAROBANDA-WORKER-01";

pub(crate) struct Slot {
    pub used: bool,
    pub name: Vec<u8>,
    pub reads: Vec<Vec<u8>>,
    pub writes: Vec<Vec<u8>>,
    pub network: bool,
    pub caps: Vec<Vec<u8>>,
    pub env_on: bool,
    pub keeps: Vec<Vec<u8>>,
    pub children: u32,
    pub memory_mb: usize,
    pub processor_s: f64,
    pub out: Option<Vec<u8>>,
    pub err: Option<Vec<u8>>,
    // the run
    pub started: bool,
    pub ended: bool,
    /// the process, the job and the completion port: Windows handles, 0 for none
    pub process: usize,
    pub job: usize,
    pub port: usize,
    pub pid: u32,
    pub exit_code: u32,
    pub peak_mb: f64,
    pub msgs: Vec<u32>,
    pub t0: Option<Instant>,
    pub wall_ms: f64,
    pub grant_ms: f64,
    pub granted: u32,
    pub error_text: Vec<u8>,
}

pub(crate) const NO_SLOT: Slot = Slot {
    used: false,
    name: Vec::new(),
    reads: Vec::new(),
    writes: Vec::new(),
    network: false,
    caps: Vec::new(),
    env_on: false,
    keeps: Vec::new(),
    children: 0,
    memory_mb: 256,
    processor_s: 0.0,
    out: None,
    err: None,
    started: false,
    ended: false,
    process: 0,
    job: 0,
    port: 0,
    pid: 0,
    exit_code: 0,
    peak_mb: 0.0,
    msgs: Vec::new(),
    t0: None,
    wall_ms: 0.0,
    grant_ms: 0.0,
    granted: 0,
    error_text: Vec::new(),
};

pub(crate) struct State {
    pub slots: [Slot; MAX_SLOTS],
    pub last_error: Vec<u8>,
    pub walked: i64,
}

static STATE: Mutex<State> = Mutex::new(State { slots: [NO_SLOT; MAX_SLOTS], last_error: Vec::new(), walked: 0 });

fn lock() -> MutexGuard<'static, State> {
    // a panic inside a call leaves the state as whole as Zig's would have been: taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The first `n` bytes of a text, as the Zig error texts quote a path or a name.
pub(crate) fn clip(b: &[u8], n: usize) -> &[u8] {
    &b[..b.len().min(n)]
}

/// The parts of an error text, joined.
pub(crate) fn text(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// The slot a grant number names, or None with "no grant <n>" as the last error.
fn slot_of(st: &mut State, id: i64) -> Option<usize> {
    let i = usize::try_from(id).ok().filter(|i| (1..=MAX_SLOTS).contains(i)).map(|i| i - 1);
    match i {
        Some(i) if st.slots[i].used => Some(i),
        _ => {
            st.last_error = format!("no grant {id}").into_bytes();
            None
        }
    }
}

/// A grant's or a capability's name: 1 to 64 letters, digits, '.', '-' and '_'.
pub(crate) fn valid_name(name: &[u8]) -> bool {
    !name.is_empty() && name.len() <= 64 && name.iter().all(|c| c.is_ascii_alphanumeric() || b".-_".contains(c))
}

/// A trustee: a profile's name, or "cap:" and a capability's name.
pub(crate) fn valid_trustee(name: &[u8]) -> bool {
    match name.strip_prefix(b"cap:") {
        Some(rest) => valid_name(rest),
        None => valid_name(name),
    }
}

// ---- the grant -----------------------------------------------------------------------------------------------------

pub fn new(name: &[u8]) -> i64 {
    let mut st = lock();
    if !valid_name(name) {
        st.last_error = text(&[b"a grant's name is 1 to 64 letters, digits, '.', '-' or '_'; got '", clip(name, 80), b"'"]);
        return 0;
    }
    let Some(i) = st.slots.iter().position(|s| !s.used) else {
        st.last_error = format!("all {MAX_SLOTS} grants are in use; free one first").into_bytes();
        return 0;
    };
    let s = &mut st.slots[i];
    *s = NO_SLOT;
    s.used = true;
    s.name = name.to_vec();
    i64::try_from(i + 1).unwrap_or(0)
}

fn add_path(s: &mut Slot, write: bool, path: &[u8]) -> bool {
    if s.started {
        s.error_text = b"the grant is fixed once its run has started".to_vec();
        return false;
    }
    if path.is_empty() || path.len() > 1000 {
        s.error_text = b"a path is 1 to 1000 bytes".to_vec();
        return false;
    }
    let list = if write { &mut s.writes } else { &mut s.reads };
    if list.len() >= MAX_PATHS {
        s.error_text = format!("a grant holds at most {MAX_PATHS} paths of each kind").into_bytes();
        return false;
    }
    list.push(path.to_vec());
    true
}

/// A boolean as the Zig bridge answers it (retBool): 1 or 0.
fn flag(b: bool) -> i32 {
    i32::from(b)
}

pub fn add_read(id: i64, path: &[u8]) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    flag(add_path(&mut st.slots[i], false, path))
}

pub fn add_write(id: i64, path: &[u8]) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    flag(add_path(&mut st.slots[i], true, path))
}

/// Adds a capability to the node's token (rung B4).
pub fn add_capability(id: i64, name: &[u8]) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started {
        return 0;
    }
    if !valid_name(name) {
        s.error_text = b"a capability's name is 1 to 64 letters, digits, '.', '-' or '_'".to_vec();
        return 0;
    }
    if s.caps.len() >= MAX_CAPS {
        s.error_text = format!("a grant carries at most {MAX_CAPS} capabilities").into_bytes();
        return 0;
    }
    s.caps.push(name.to_vec());
    1
}

/// The bridge reads the flag as a number and asks whether it is not 0.
pub fn set_network(id: i64, on: f64) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started {
        return 0;
    }
    s.network = on != 0.0;
    1
}

/// R20: the node's environment becomes SystemRoot, TEMP, TMP, LOCALAPPDATA and the names kept. The first call switches
/// the list on; an empty name switches it on and keeps nothing more.
pub fn keep_env(id: i64, name: &[u8]) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started {
        s.error_text = b"the grant is fixed once its run has started".to_vec();
        return 0;
    }
    s.env_on = true;
    if name.is_empty() {
        return 1;
    }
    if name.len() > 128 {
        s.error_text = b"a variable's name is 1 to 128 bytes".to_vec();
        return 0;
    }
    if !name.iter().all(|c| c.is_ascii_alphanumeric() || b"_.-()".contains(c)) {
        s.error_text = b"a variable's name is letters, digits, '_', '.', '-', '(' or ')'".to_vec();
        return 0;
    }
    if s.keeps.len() >= MAX_KEEPS {
        s.error_text = format!("a grant keeps at most {MAX_KEEPS} variables").into_bytes();
        return 0;
    }
    s.keeps.push(name.to_vec());
    1
}

pub fn set_children(id: i64, n: i64) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started || !(0..=64).contains(&n) {
        return 0;
    }
    s.children = u32::try_from(n).unwrap_or(0);
    1
}

pub fn set_memory(id: i64, mb: i64) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started || !(16..=1 << 20).contains(&mb) {
        return 0;
    }
    s.memory_mb = usize::try_from(mb).unwrap_or(256);
    1
}

pub fn set_processor(id: i64, seconds: f64) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started || seconds < 0.0 {
        return 0;
    }
    s.processor_s = seconds;
    1
}

/// The files the node's standard output and error go to; an empty text is NUL.
pub fn set_output(id: i64, out: &[u8], err: &[u8]) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if s.started {
        return 0;
    }
    s.out = if out.is_empty() { None } else { Some(out.to_vec()) };
    s.err = if err.is_empty() { None } else { Some(err.to_vec()) };
    1
}

pub fn free(id: i64) -> i32 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    os::release(&mut st.slots[i]);
    st.slots[i] = NO_SLOT;
    1
}

// ---- the run -------------------------------------------------------------------------------------------------------

/// Runs the command line inside the grant; answers the process id, or 0 when it did not start (error(id) says why).
pub fn start(id: i64, cmdline: &[u8]) -> i64 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let State { slots, last_error, .. } = &mut *st;
    let s = &mut slots[i];
    if !cfg!(windows) {
        s.error_text = NOT_HERE.to_vec();
        return 0;
    }
    if s.started {
        s.error_text = b"a grant runs once; make a new grant for the next run".to_vec();
        return 0;
    }
    os::start(s, last_error, cmdline)
}

/// 1 the run has ended, 0 it still runs after ms milliseconds (ms below 0 waits for ever).
pub fn wait(id: i64, ms: i64) -> i64 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if !cfg!(windows) || !s.started {
        return 0;
    }
    if s.ended {
        return 1;
    }
    let t = if ms < 0 { 0xFFFF_FFFF } else { u32::try_from(ms.min(0xFFFF_FFFE)).unwrap_or(0xFFFF_FFFE) };
    os::wait(s, t)
}

/// Ends the whole job now; 1 when it was running.
pub fn end(id: i64) -> i64 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return 0;
    };
    let s = &mut st.slots[i];
    if !cfg!(windows) || !s.started || s.ended {
        return 0;
    }
    os::end_job(s);
    os::wait(s, 5000);
    1
}

pub fn pid(id: i64) -> i64 {
    let mut st = lock();
    match slot_of(&mut st, id) {
        Some(i) => i64::from(st.slots[i].pid),
        None => 0,
    }
}

pub fn exit_code(id: i64) -> f64 {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return -1.0;
    };
    let s = &st.slots[i];
    if !s.ended {
        return -1.0;
    }
    f64::from(s.exit_code)
}

pub fn peak_mb(id: i64) -> f64 {
    let mut st = lock();
    match slot_of(&mut st, id) {
        Some(i) => st.slots[i].peak_mb,
        None => 0.0,
    }
}

pub fn wall_ms(id: i64) -> f64 {
    let mut st = lock();
    match slot_of(&mut st, id) {
        Some(i) => st.slots[i].wall_ms,
        None => 0.0,
    }
}

pub fn grant_ms(id: i64) -> f64 {
    let mut st = lock();
    match slot_of(&mut st, id) {
        Some(i) => st.slots[i].grant_ms,
        None => 0.0,
    }
}

/// How many paths start wrote a rule on (a path already carrying the rule is not counted).
pub fn granted(id: i64) -> i64 {
    let mut st = lock();
    match slot_of(&mut st, id) {
        Some(i) => i64::from(st.slots[i].granted),
        None => 0,
    }
}

pub(crate) fn msg_name(m: u32) -> &'static str {
    match m {
        1 => "END_OF_JOB_TIME",
        2 => "END_OF_PROCESS_TIME",
        3 => "ACTIVE_PROCESS_LIMIT",
        4 => "ACTIVE_PROCESS_ZERO",
        6 => "NEW_PROCESS",
        7 => "EXIT_PROCESS",
        8 => "ABNORMAL_EXIT_PROCESS",
        9 => "PROCESS_MEMORY_LIMIT",
        10 => "JOB_MEMORY_LIMIT",
        11 => "NOTIFICATION_LIMIT",
        12 => "JOB_CYCLE_TIME_LIMIT",
        13 => "SILO_TERMINATED",
        _ => "UNKNOWN",
    }
}

/// The job's messages in order, comma-separated: "NEW_PROCESS,EXIT_PROCESS,ACTIVE_PROCESS_ZERO".
pub fn messages(id: i64) -> Vec<u8> {
    let mut st = lock();
    let Some(i) = slot_of(&mut st, id) else {
        return Vec::new();
    };
    let names: Vec<&str> = st.slots[i].msgs.iter().map(|m| msg_name(*m)).collect();
    names.join(",").into_bytes()
}

/// The grant's last error; for 0, or a number that is no grant, the last error outside a grant.
pub fn error_text(id: i64) -> Vec<u8> {
    let mut st = lock();
    if id == 0 {
        return st.last_error.clone();
    }
    match slot_of(&mut st, id) {
        Some(i) => st.slots[i].error_text.clone(),
        None => st.last_error.clone(),
    }
}

// ---- outside a grant: the rules a profile leaves on disk -----------------------------------------------------------

/// 1 when the path's access list names the trustee, 0 when not, -1 on an error.
pub fn has_rule(name: &[u8], path: &[u8]) -> i64 {
    if !valid_trustee(name) {
        return -1;
    }
    let mut st = lock();
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    os::has_rule(name, path, &mut st.last_error)
}

/// Removes every rule naming the trustee from the path and its tree; 0 or the Windows error.
pub fn revoke(name: &[u8], path: &[u8]) -> i64 {
    if !valid_trustee(name) {
        return -1;
    }
    let mut st = lock();
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    os::revoke(name, path, &mut st.last_error)
}

// ---- install and removal (rung B2) ---------------------------------------------------------------------------------

/// Creates the AppContainer profile; 1 created, 0 it existed, -1 refused (error(0) says why).
pub fn ensure_profile(name: &[u8]) -> i64 {
    let mut st = lock();
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    if !valid_name(name) {
        st.last_error = b"a profile's name is 1 to 64 letters, digits, '.', '-' or '_'".to_vec();
        return -1;
    }
    os::ensure_profile(name, &mut st.last_error)
}

/// Grants one path to the trustee without starting anything; 1 written, 0 it already gave that access, -1 refused.
pub fn grant_path(name: &[u8], path: &[u8], write: f64) -> i64 {
    let mut st = lock();
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    if !valid_trustee(name) {
        st.last_error =
            b"a trustee is a profile name, or cap: and a capability name, of 1 to 64 letters, digits, '.', '-' or '_'".to_vec();
        return -1;
    }
    os::grant_path(name, path, write != 0.0, &mut st.last_error)
}

/// Walks the path's tree and counts the entries whose access list still names the trustee, examining at most max
/// entries (0: all); -1 when the path cannot be read. walked_count says how many were examined.
pub fn rules_left(name: &[u8], path: &[u8], max: i64) -> i64 {
    let mut st = lock();
    st.walked = 0;
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    if !valid_trustee(name) {
        return -1;
    }
    let State { last_error, walked, .. } = &mut *st;
    os::rules_left(name, path, max, last_error, walked)
}

pub fn walked_count() -> i64 {
    lock().walked
}

/// Deletes the AppContainer profile; 0 or the HRESULT.
pub fn delete_profile(name: &[u8]) -> i64 {
    let mut st = lock();
    if !cfg!(windows) {
        st.last_error = NOT_HERE.to_vec();
        return -1;
    }
    if !valid_name(name) {
        return -1;
    }
    os::delete_profile(name)
}

#[cfg(windows)]
use crate::win as os;

/// The other systems: every call answers as boundary.zig's non-Windows half does.
#[cfg(not(windows))]
mod os {
    use super::Slot;
    pub fn release(_: &mut Slot) {}
    pub fn start(_: &mut Slot, _: &mut Vec<u8>, _: &[u8]) -> i64 {
        0
    }
    pub fn wait(_: &mut Slot, _: u32) -> i64 {
        0
    }
    pub fn end_job(_: &mut Slot) {}
    pub fn has_rule(_: &[u8], _: &[u8], _: &mut Vec<u8>) -> i64 {
        -1
    }
    pub fn revoke(_: &[u8], _: &[u8], _: &mut Vec<u8>) -> i64 {
        -1
    }
    pub fn ensure_profile(_: &[u8], _: &mut Vec<u8>) -> i64 {
        -1
    }
    pub fn grant_path(_: &[u8], _: &[u8], _: bool, _: &mut Vec<u8>) -> i64 {
        -1
    }
    pub fn rules_left(_: &[u8], _: &[u8], _: i64, _: &mut Vec<u8>, _: &mut i64) -> i64 {
        -1
    }
    pub fn delete_profile(_: &[u8]) -> i64 {
        -1
    }
}
