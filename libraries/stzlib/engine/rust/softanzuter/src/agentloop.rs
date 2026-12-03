//! The tick loop: agents registered with a kind, a reversibility class, a trigger (0 timer, 1 event, 2 mailbox,
//! 3 manual), a priority and a coverage statement; `tick` decides who is due, orders them (priority descending, then
//! registration order) and puts the visits in a queue of 256 that the program drains with `next`.
//!
//! Ported from `engine/src/agentloop.zig` at stzlib 9f08c4dec, function for function, with the same arithmetic in the
//! same order, the same refusal codes and the same diagnostic texts. The Zig file-level `var`s are one `State` behind a
//! static `Mutex`; the agents' slots are softanzuter.rs's, read through its helpers (lock order: this state, then
//! softanzuter's). Carried differently, and recorded as divergences:
//!
//! * a coverage statement is kept whole; agentloop.zig keeps its first 256 bytes (MAX_COVERAGE);
//! * a diagnostic is kept whole; agentloop.zig writes it into 512 bytes (MAX_DIAG), which a name of 128 bytes cannot
//!   fill, but a whole name could;
//! * `note_events` keeps nothing when its answer is refused (the count of events pending passes i32): agentloop.zig
//!   stores the new baseline and the pending count, then stops the host on the conversion of its answer;
//! * the texts answer the bytes themselves where the Zig functions copy them into the bridge's buffer.

use crate::softanzuter as zuter;
use std::sync::{Mutex, MutexGuard};

const MAX_SLOTS: usize = zuter::MAX_SLOTS;
const MAX_QUEUE: usize = 256;

pub const RC_OK: i32 = 0;
pub const RC_BAD_SLOT: i32 = -1;
pub const RC_SLOT_INACTIVE: i32 = -2;
pub const RC_ALREADY: i32 = -3;
pub const RC_NO_COVERAGE: i32 = -4;
pub const RC_NO_REVERSIBILITY: i32 = -5;
pub const RC_LLM_EFFECTFUL: i32 = -6;
pub const RC_FULL: i32 = -7;
pub const RC_BAD_INTERVAL: i32 = -8;

#[derive(Clone, Copy, PartialEq)]
enum Trigger {
    Timer,
    Event,
    Mailbox,
    Manual,
}

/// Why a visit was queued: 1 timer, 2 event, 3 mailbox, 4 manual (agentloop.zig's Reason).
#[derive(Clone, Copy)]
enum Reason {
    Timer = 1,
    Event = 2,
    Mailbox = 3,
    Manual = 4,
}

struct Reg {
    used: bool,
    slot: usize,
    rev: u8,
    trigger: Trigger,
    priority: i32,
    /// registration order: the tiebreak that makes the order total
    seq: u32,
    interval_ms: i64,
    next_due_ms: i64,
    /// events already accounted for
    observed: i64,
    /// reported minus accounted, awaiting the next pass
    pending_events: i64,
    generation: i64,
    paused: bool,
    ticks: u64,
    coverage: Vec<u8>,
}

const NO_REG: Reg = Reg {
    used: false,
    slot: 0,
    rev: 0,
    trigger: Trigger::Timer,
    priority: 0,
    seq: 0,
    interval_ms: 0,
    next_due_ms: 0,
    observed: 0,
    pending_events: 0,
    generation: -1,
    paused: false,
    ticks: 0,
    coverage: Vec::new(),
};

#[derive(Clone, Copy)]
struct Visit {
    slot: usize,
    reason: Reason,
}

const NO_VISIT: Visit = Visit { slot: 0, reason: Reason::Timer };

struct State {
    regs: [Reg; MAX_SLOTS],
    reg_count: usize,
    next_seq: u32,
    queue: [Visit; MAX_QUEUE],
    q_head: usize,
    q_len: usize,
    dropped: u64,
    current: Visit,
    have_current: bool,
    diag: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State {
    regs: [NO_REG; MAX_SLOTS],
    reg_count: 0,
    next_seq: 0,
    queue: [NO_VISIT; MAX_QUEUE],
    q_head: 0,
    q_len: 0,
    dropped: 0,
    current: NO_VISIT,
    have_current: false,
    diag: Vec::new(),
});

fn lock() -> MutexGuard<'static, State> {
    // a panic inside tick (an overflow, refused at the seam) leaves what Zig would have left had it gone on: taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn as_i32<T: TryInto<i32>>(x: T) -> i32 {
    x.try_into().unwrap_or_else(|_| panic!("a value past the largest i32"))
}

fn as_i64(x: u64) -> i64 {
    i64::try_from(x).unwrap_or_else(|_| panic!("a count past the largest i64"))
}

/// The slot an argument names, when it is one of 0..63.
fn slot_of(slot_in: i32) -> Option<usize> {
    usize::try_from(slot_in).ok().filter(|s| *s < MAX_SLOTS)
}

fn find_by_slot(st: &State, slot: usize) -> Option<usize> {
    st.regs.iter().position(|r| r.used && r.slot == slot)
}

/// A refusal is a diagnostic: a named code, the agent it is about, what was wrong, what to do instead.
fn refuse(st: &mut State, code: &str, slot: usize, what: &str, fix: &str) {
    let name = zuter::name_of(slot);
    let mut d = format!("{code}: agent '").into_bytes();
    d.extend_from_slice(&name);
    d.extend_from_slice(format!("' (slot {slot}) {what}. Registration refuses it. {fix}").as_bytes());
    st.diag = d;
}

// ---- registration: the gate ----------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn register(
    slot_in: i32,
    kind_in: i32,
    rev_in: i32,
    trigger_in: i32,
    effectful_in: i32,
    priority: i32,
    interval_ms: i64,
    coverage: &[u8],
) -> i32 {
    let mut st = lock();
    st.diag.clear();

    let Some(slot) = slot_of(slot_in) else {
        st.diag = format!("AGENTLOOP-R1: slot {slot_in} is not a slot (0..{}). Registration refuses it.", MAX_SLOTS - 1)
            .into_bytes();
        return RC_BAD_SLOT;
    };

    if !zuter::is_active(slot) {
        st.diag = format!(
            "AGENTLOOP-R1: slot {slot} holds no live agent. Create the agent before registering it with the loop."
        )
        .into_bytes();
        return RC_SLOT_INACTIVE;
    }

    if find_by_slot(&st, slot).is_some() {
        refuse(&mut st, "AGENTLOOP-R3", slot, "is already registered with the loop", "Deregister it first, or change it in place.");
        return RC_ALREADY;
    }

    // the coverage gate (law 18)
    if coverage.is_empty() {
        refuse(
            &mut st,
            "AGENTLOOP-R4",
            slot,
            "declares no coverage statement",
            "Say what this agent covers, in one sentence, before the loop will run it. Law 18: nothing schedules what nobody has stated the reach of.",
        );
        return RC_NO_COVERAGE;
    }

    if rev_in <= 0 || rev_in > 3 {
        refuse(
            &mut st,
            "AGENTLOOP-R5",
            slot,
            "declares no reversibility class",
            "Declare one of: reversible | compensable | irreversible. Law 18: an agent whose reversal nobody stated cannot be scheduled by something that cannot undo it.",
        );
        return RC_NO_REVERSIBILITY;
    }

    let llm = kind_in == 1;
    let effectful = effectful_in != 0;

    // one rule, two layers, same words: the Ring layer's graph rule no-llm-effectful
    if llm && effectful {
        refuse(
            &mut st,
            "AGENTLOOP-R6",
            slot,
            "breaks the rule no-llm-effectful -- llm actor holds 'effectful' -- an LLM proposes, only a pi-gate commits",
            "Drop the effectful capability, or register it as a pi-gated composition rather than an llm actor.",
        );
        return RC_LLM_EFFECTFUL;
    }

    let trigger = match trigger_in {
        1 => Trigger::Event,
        2 => Trigger::Mailbox,
        3 => Trigger::Manual,
        _ => Trigger::Timer,
    };

    if trigger == Trigger::Timer && interval_ms < 1 {
        refuse(
            &mut st,
            "AGENTLOOP-R8",
            slot,
            "is timer-triggered with an interval below 1ms",
            "Give it an interval of at least 1ms, or register it as event / mailbox / manual triggered.",
        );
        return RC_BAD_INTERVAL;
    }

    let Some(i) = st.regs.iter().position(|r| !r.used) else {
        refuse(&mut st, "AGENTLOOP-R7", slot, "cannot be registered: the loop is full", "The loop holds 64 agents, the same bound as the slot substrate.");
        return RC_FULL;
    };

    let seq = st.next_seq;
    let rev = u8::try_from(rev_in).unwrap_or_else(|_| panic!("a reversibility class past 255"));
    st.regs[i] = Reg {
        used: true,
        slot,
        rev,
        trigger,
        priority,
        seq,
        interval_ms,
        next_due_ms: 0,
        observed: 0,
        pending_events: 0,
        generation: -1,
        paused: false,
        ticks: 0,
        coverage: coverage.to_vec(),
    };
    st.next_seq += 1;
    st.reg_count += 1;
    RC_OK
}

pub fn last_refusal() -> Vec<u8> {
    lock().diag.clone()
}

pub fn deregister(slot_in: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let mut st = lock();
    let Some(i) = find_by_slot(&st, slot) else {
        return -1;
    };
    st.regs[i].used = false;
    st.reg_count -= 1;
    0
}

pub fn count() -> i32 {
    as_i32(lock().reg_count)
}

pub fn is_registered(slot_in: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return 0;
    };
    i32::from(find_by_slot(&lock(), slot).is_some())
}

pub fn coverage(slot_in: i32) -> Vec<u8> {
    let Some(slot) = slot_of(slot_in) else {
        return Vec::new();
    };
    let st = lock();
    match find_by_slot(&st, slot) {
        Some(i) => st.regs[i].coverage.clone(),
        None => Vec::new(),
    }
}

pub fn reversibility(slot_in: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let st = lock();
    match find_by_slot(&st, slot) {
        Some(i) => i32::from(st.regs[i].rev),
        None => -1,
    }
}

pub fn priority(slot_in: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return 0;
    };
    let st = lock();
    match find_by_slot(&st, slot) {
        Some(i) => st.regs[i].priority,
        None => 0,
    }
}

pub fn ticks(slot_in: i32) -> i64 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let st = lock();
    match find_by_slot(&st, slot) {
        Some(i) => as_i64(st.regs[i].ticks),
        None => -1,
    }
}

pub fn pause(slot_in: i32, paused: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let mut st = lock();
    let Some(i) = find_by_slot(&st, slot) else {
        return -1;
    };
    st.regs[i].paused = paused != 0;
    0
}

// ---- the observation the loop cannot make for itself ---------------------------------------------------------------

/// The caller reports a channel's event count and generation for an event-triggered agent; answers the events pending.
pub fn note_events(slot_in: i32, count: i64, generation: i64) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let mut st = lock();
    let Some(i) = find_by_slot(&st, slot) else {
        return -1;
    };
    let r = &st.regs[i];
    let (mut gen_now, mut observed) = (r.generation, r.observed);
    // a new generation is a new channel wearing the same name
    if generation != gen_now {
        gen_now = generation;
        observed = 0;
    }
    // a counter that went backwards without a generation change is still a reset
    if count < observed {
        observed = 0;
    }
    let pending = count - observed;
    // the answer is checked before anything is kept, so a refused call changes nothing
    let answer = as_i32(pending);
    let r = &mut st.regs[i];
    r.generation = gen_now;
    r.observed = observed;
    r.pending_events = pending;
    answer
}

// ---- the tick: decide, order, enqueue ------------------------------------------------------------------------------

fn enqueue(st: &mut State, v: Visit) {
    if st.q_len >= MAX_QUEUE {
        st.dropped += 1;
        return;
    }
    let at = (st.q_head + st.q_len) % MAX_QUEUE;
    st.queue[at] = v;
    st.q_len += 1;
}

/// Total order: priority descending, then registration order ascending (seq is unique per registration).
fn before_reg(st: &State, a: usize, b: usize) -> bool {
    if st.regs[a].priority != st.regs[b].priority {
        return st.regs[a].priority > st.regs[b].priority;
    }
    st.regs[a].seq < st.regs[b].seq
}

pub fn tick(now_ms: i64) -> i32 {
    let mut st = lock();
    // collect the due registrations, then order them, then enqueue
    let mut due: Vec<usize> = Vec::with_capacity(MAX_SLOTS);
    for i in 0..MAX_SLOTS {
        if !st.regs[i].used || st.regs[i].paused {
            continue;
        }
        let r = &mut st.regs[i];
        let is_due = match r.trigger {
            Trigger::Timer => {
                if r.next_due_ms == 0 {
                    r.next_due_ms = now_ms;
                }
                now_ms >= r.next_due_ms
            }
            Trigger::Event => r.pending_events > 0,
            Trigger::Mailbox => zuter::inbox_count_of(r.slot) > 0,
            Trigger::Manual => false,
        };
        if is_due {
            due.push(i);
        }
    }

    // insertion sort, as agentloop.zig writes it: n <= 64, stable, and the order is what the loop is judged on
    let mut a = 1;
    while a < due.len() {
        let v = due[a];
        let mut b = a;
        while b > 0 && before_reg(&st, v, due[b - 1]) {
            due[b] = due[b - 1];
            b -= 1;
        }
        due[b] = v;
        a += 1;
    }

    let mut enqueued: i32 = 0;
    for &i in &due {
        let slot = st.regs[i].slot;
        match st.regs[i].trigger {
            Trigger::Timer => {
                enqueue(&mut st, Visit { slot, reason: Reason::Timer });
                let r = &mut st.regs[i];
                r.ticks += 1;
                enqueued += 1;
                // advance by whole intervals from the due time, so a late pass catches up instead of drifting
                r.next_due_ms += r.interval_ms;
                if r.next_due_ms <= now_ms {
                    r.next_due_ms = now_ms + r.interval_ms;
                }
            }
            Trigger::Event => {
                // catch-up: one visit per event that arrived since the last pass
                let mut n = st.regs[i].pending_events;
                while n > 0 {
                    enqueue(&mut st, Visit { slot, reason: Reason::Event });
                    st.regs[i].ticks += 1;
                    enqueued += 1;
                    n -= 1;
                }
                let r = &mut st.regs[i];
                r.observed += r.pending_events;
                r.pending_events = 0;
            }
            Trigger::Mailbox => {
                enqueue(&mut st, Visit { slot, reason: Reason::Mailbox });
                st.regs[i].ticks += 1;
                enqueued += 1;
            }
            Trigger::Manual => {}
        }
    }
    enqueued
}

/// Enqueues one visit by hand at the queue's tail; 0 for a paused agent, -1 for one not registered.
pub fn nudge(slot_in: i32) -> i32 {
    let Some(slot) = slot_of(slot_in) else {
        return -1;
    };
    let mut st = lock();
    let Some(i) = find_by_slot(&st, slot) else {
        return -1;
    };
    if st.regs[i].paused {
        return 0;
    }
    let v = Visit { slot: st.regs[i].slot, reason: Reason::Manual };
    enqueue(&mut st, v);
    st.regs[i].ticks += 1;
    1
}

// ---- draining: the program pops what the loop decided --------------------------------------------------------------

pub fn pending() -> i32 {
    as_i32(lock().q_len)
}

pub fn next() -> i32 {
    let mut st = lock();
    if st.q_len == 0 {
        st.have_current = false;
        return 0;
    }
    st.current = st.queue[st.q_head];
    st.q_head = (st.q_head + 1) % MAX_QUEUE;
    st.q_len -= 1;
    st.have_current = true;
    1
}

pub fn current_slot() -> i32 {
    let st = lock();
    if !st.have_current {
        return -1;
    }
    as_i32(st.current.slot)
}

pub fn current_reason() -> i32 {
    let st = lock();
    if !st.have_current {
        return 0;
    }
    st.current.reason as i32
}

pub fn dropped() -> i64 {
    as_i64(lock().dropped)
}

pub fn clear() {
    let mut st = lock();
    for r in st.regs.iter_mut() {
        r.used = false;
    }
    st.reg_count = 0;
    st.next_seq = 0;
    st.q_head = 0;
    st.q_len = 0;
    st.dropped = 0;
    st.have_current = false;
    st.diag.clear();
}

pub fn coverage_statement() -> Vec<u8> {
    let s = concat!(
        "SCHEDULES: timer agents by elapsed interval against a clock handed in; ",
        "event agents once per new event on a channel whose count is handed in, with catch-up; ",
        "mailbox agents once per pass while their inbox is non-empty; ",
        "and the order of all of them -- priority first, registration order breaking every tie. ",
        "CANNOT SEE: what happens inside a callback once Ring is running it; ",
        "wall-time starvation under load (over-full queues DROP visits, counted never silent); ",
        "the clock, which is a parameter; ",
        "the event bus itself, which lives in another DLL and reports in; ",
        "and whether any coverage statement it enforces is TRUE -- it checks only that one exists."
    );
    s.as_bytes().to_vec()
}
