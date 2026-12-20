//! The agent slots (SOFTANZUTER-NAME-01: this desk's crate softanzuter until 2026-12-20; "Softanzuter" names the pattern
//! machine): 64 named agent slots, each with a state (0 idle, 1 active, 2 done, 3 error) and a mailbox that
//! is a bounded queue of 8 messages; a send into a full mailbox is refused with -2 and counted.
//!
//! Ported from `engine/src/softanzuter.zig` at stzlib 9f08c4dec, function for function, with the same answers. The Zig
//! file-level `var`s are one `State` behind a static `Mutex`; agentloop.rs reads it through `is_active`,
//! `inbox_count_of` and `name_of`, as agentloop.zig reads softanzuter.zig in the same DLL. Carried differently, and
//! recorded as divergences:
//!
//! * an agent's name is kept whole; softanzuter.zig keeps its first 128 bytes (MAX_NAME) and `find` compares the first
//!   128 bytes of the name asked, so two long names sharing their first 128 bytes were one agent;
//! * a message is kept whole; softanzuter.zig keeps its first 512 bytes (MAX_MSG);
//! * `name` and `recv_msg` answer the bytes themselves, where the Zig functions copy them into the bridge's buffer and
//!   answer a length; the bridge answers an empty text for a length of 0, which is what these answer in those cases.

use std::sync::{Mutex, MutexGuard};

const MAX_AGENTS: usize = 64;
const MAX_INBOX: usize = 8;

/// The bound agentloop.rs shares, as agentloop.zig takes softanzuter.zig's MAX_SLOTS.
pub const MAX_SLOTS: usize = MAX_AGENTS;

struct Agent {
    name: Vec<u8>,
    state: u8,
    inbox: [Vec<u8>; MAX_INBOX],
    inbox_head: usize,
    inbox_count: usize,
    active: bool,
}

const NO_MESSAGE: Vec<u8> = Vec::new();
const NO_AGENT: Agent =
    Agent { name: Vec::new(), state: 0, inbox: [NO_MESSAGE; MAX_INBOX], inbox_head: 0, inbox_count: 0, active: false };

struct State {
    agents: [Agent; MAX_AGENTS],
    agent_count: usize,
    refused_sends: u64,
}

static STATE: Mutex<State> = Mutex::new(State { agents: [NO_AGENT; MAX_AGENTS], agent_count: 0, refused_sends: 0 });

fn lock() -> MutexGuard<'static, State> {
    // no step below panics with the state half changed, so a poisoned lock is taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An index or a count as the i32 the Zig functions answer; past i32 it panics, as Zig's @intCast stops.
fn as_i32(x: usize) -> i32 {
    i32::try_from(x).unwrap_or_else(|_| panic!("a value past the largest i32"))
}

/// The slot an index names, when it is inside the table.
fn slot(idx: i32) -> Option<usize> {
    usize::try_from(idx).ok().filter(|i| *i < MAX_AGENTS)
}

// ---- what agentloop.rs reads (the Zig file's in-process helpers) ---------------------------------------------------

pub fn is_active(idx: usize) -> bool {
    idx < MAX_AGENTS && lock().agents[idx].active
}

pub fn inbox_count_of(idx: usize) -> usize {
    if idx >= MAX_AGENTS {
        return 0;
    }
    lock().agents[idx].inbox_count
}

/// The name a slot holds, active or not, as nameOf reads it.
pub fn name_of(idx: usize) -> Vec<u8> {
    if idx >= MAX_AGENTS {
        return Vec::new();
    }
    lock().agents[idx].name.clone()
}

// ---- the names Haro calls ------------------------------------------------------------------------------------------

/// Takes the first free slot and answers it, or -1 when 64 agents live.
pub fn create(name: &[u8]) -> i32 {
    let mut s = lock();
    if s.agent_count >= MAX_AGENTS {
        return -1;
    }
    let Some(i) = s.agents.iter().position(|a| !a.active) else {
        return -1;
    };
    let a = &mut s.agents[i];
    a.name.clear();
    a.name.extend_from_slice(name);
    a.state = 0;
    a.inbox_head = 0;
    a.inbox_count = 0;
    a.active = true;
    s.agent_count += 1;
    as_i32(i)
}

pub fn set_state(idx: i32, state: i32) -> i32 {
    let Some(i) = slot(idx) else {
        return -1;
    };
    let mut s = lock();
    if !s.agents[i].active {
        return -1;
    }
    let Some(st) = u8::try_from(state).ok().filter(|x| *x <= 3) else {
        return -1;
    };
    s.agents[i].state = st;
    0
}

pub fn get_state(idx: i32) -> i32 {
    let Some(i) = slot(idx) else {
        return -1;
    };
    let s = lock();
    if !s.agents[i].active {
        return -1;
    }
    i32::from(s.agents[i].state)
}

/// 0 queued, -1 no such agent, -2 the mailbox is full (refused and counted). The sender is not read, as in Zig.
pub fn send_msg(_from: i32, to: i32, msg: &[u8]) -> i32 {
    let Some(t) = slot(to) else {
        return -1;
    };
    let mut s = lock();
    if !s.agents[t].active {
        return -1;
    }
    if s.agents[t].inbox_count >= MAX_INBOX {
        s.refused_sends += 1;
        return -2;
    }
    let a = &mut s.agents[t];
    let at = (a.inbox_head + a.inbox_count) % MAX_INBOX;
    a.inbox[at].clear();
    a.inbox[at].extend_from_slice(msg);
    a.inbox_count += 1;
    0
}

/// Pops the oldest message; an empty text when there is none (or no such agent).
pub fn recv_msg(idx: i32) -> Vec<u8> {
    let Some(i) = slot(idx) else {
        return Vec::new();
    };
    let mut s = lock();
    let a = &mut s.agents[i];
    if !a.active || a.inbox_count == 0 {
        return Vec::new();
    }
    let at = a.inbox_head;
    let msg = std::mem::take(&mut a.inbox[at]);
    a.inbox_head = (at + 1) % MAX_INBOX;
    a.inbox_count -= 1;
    msg
}

pub fn inbox_count(idx: i32) -> i32 {
    let Some(i) = slot(idx) else {
        return -1;
    };
    let s = lock();
    if !s.agents[i].active {
        return -1;
    }
    as_i32(s.agents[i].inbox_count)
}

pub fn refused_sends() -> i64 {
    i64::try_from(lock().refused_sends).unwrap_or_else(|_| panic!("a count past the largest i64"))
}

pub fn count() -> i32 {
    as_i32(lock().agent_count)
}

/// The name of a live agent; an empty text for any other slot.
pub fn name(idx: i32) -> Vec<u8> {
    let Some(i) = slot(idx) else {
        return Vec::new();
    };
    let s = lock();
    if !s.agents[i].active {
        return Vec::new();
    }
    s.agents[i].name.clone()
}

/// The first live agent carrying the name, or -1.
pub fn find(name: &[u8]) -> i32 {
    let s = lock();
    match s.agents.iter().position(|a| a.active && a.name == name) {
        Some(i) => as_i32(i),
        None => -1,
    }
}

pub fn clear() {
    let mut s = lock();
    for a in s.agents.iter_mut() {
        a.active = false;
        a.inbox_head = 0;
        a.inbox_count = 0;
    }
    s.agent_count = 0;
    s.refused_sends = 0;
}
