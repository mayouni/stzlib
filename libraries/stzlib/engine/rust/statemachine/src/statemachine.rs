//! The statemachine group: one table of 16 named state machines for the process, each with up to 32 states and 64
//! transitions. Ported from engine/src/statemachine.zig (stzlib 9f08c4dec) function for function, with the bridge's
//! answers of ring_bridge_statemachine.zig.
//!
//! The Zig file's `var` table becomes one `static` `Mutex`, taken back when poisoned. Two differences, each recorded in
//! the group's report:
//!
//! * a name -- of a machine, a state or an event -- is kept whole. Zig keeps its first 64 bytes, so a state or an
//!   event longer than 64 bytes is added but never found again (its stored length is 64, the asked one longer), and
//!   current_state answers the first 64 bytes of it;
//! * Zig's count of machines (`machine_count`) is written and never read; it is not kept here.

use std::sync::{Mutex, MutexGuard};

const MAX_MACHINES: usize = 16;
const MAX_STATES: usize = 32;
const MAX_TRANSITIONS: usize = 64;

struct Transition {
    from_state: usize,
    to_state: usize,
    event: Vec<u8>,
    active: bool,
}

struct State {
    name: Vec<u8>,
    active: bool,
}

struct Machine {
    name: Vec<u8>,
    states: [State; MAX_STATES],
    state_count: usize,
    transitions: [Transition; MAX_TRANSITIONS],
    transition_count: usize,
    current_state: usize,
    active: bool,
}

const EMPTY_TRANSITION: Transition = Transition { from_state: 0, to_state: 0, event: Vec::new(), active: false };
const EMPTY_STATE: State = State { name: Vec::new(), active: false };
const EMPTY_MACHINE: Machine = Machine {
    name: Vec::new(),
    states: [EMPTY_STATE; MAX_STATES],
    state_count: 0,
    transitions: [EMPTY_TRANSITION; MAX_TRANSITIONS],
    transition_count: 0,
    current_state: 0,
    active: false,
};

/// The one table of the process, as Zig's `machines`.
static MACHINES: Mutex<[Machine; MAX_MACHINES]> = Mutex::new([EMPTY_MACHINE; MAX_MACHINES]);

fn machines() -> MutexGuard<'static, [Machine; MAX_MACHINES]> {
    // No step below panics while the table is held; were one to, the table is as far as it got, and is taken back
    // rather than refused for good.
    MACHINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A slot or a count of a table, as the i32 Zig answers with `@intCast`: none passes 64.
fn small(i: usize) -> i32 {
    i32::try_from(i).expect("a slot or a count of a table is at most 64")
}

/// Zig's `if (mi < 0 or mi >= MAX_MACHINES) ...; const m: usize = @intCast(mi);`: the slot `mi` names, if any.
fn index(mi: i32) -> Option<usize> {
    usize::try_from(mi).ok().filter(|&m| m < MAX_MACHINES)
}

/// The active machine at slot `mi`, if any.
fn active(ms: &mut [Machine; MAX_MACHINES], mi: i32) -> Option<&mut Machine> {
    let m = index(mi)?;
    let machine = &mut ms[m];
    if machine.active { Some(machine) } else { None }
}

fn find_state(m: &Machine, name: &[u8]) -> Option<usize> {
    (0..MAX_STATES).find(|&si| m.states[si].active && m.states[si].name == name)
}

/// Zig's `findMachine`: the slot of the first active machine of that name. Zig defines it and registers no name that
/// calls it; it is kept, as the one reader of a machine's name.
pub fn find_machine(name: &[u8]) -> Option<usize> {
    let ms = machines();
    (0..MAX_MACHINES).find(|&idx| ms[idx].active && ms[idx].name == name)
}

pub fn create(name: &[u8]) -> i32 {
    let mut ms = machines();
    for (idx, m) in ms.iter_mut().enumerate() {
        if !m.active {
            m.name = name.to_vec();
            m.state_count = 0;
            m.transition_count = 0;
            m.current_state = 0;
            for s in m.states.iter_mut() {
                s.active = false;
            }
            for t in m.transitions.iter_mut() {
                t.active = false;
            }
            m.active = true;
            return small(idx);
        }
    }
    -1
}

pub fn add_state(mi: i32, name: &[u8]) -> i32 {
    let mut ms = machines();
    let Some(m) = active(&mut ms, mi) else { return -1 };
    for (si, s) in m.states.iter_mut().enumerate() {
        if !s.active {
            s.name = name.to_vec();
            s.active = true;
            m.state_count += 1;
            return small(si);
        }
    }
    -1
}

pub fn add_transition(mi: i32, from: &[u8], event: &[u8], to: &[u8]) -> i32 {
    let mut ms = machines();
    let Some(m) = active(&mut ms, mi) else { return 0 };
    let Some(from_si) = find_state(m, from) else { return 0 };
    let Some(to_si) = find_state(m, to) else { return 0 };
    for t in m.transitions.iter_mut() {
        if !t.active {
            t.from_state = from_si;
            t.to_state = to_si;
            t.event = event.to_vec();
            t.active = true;
            m.transition_count += 1;
            return 1;
        }
    }
    0
}

pub fn set_state(mi: i32, name: &[u8]) -> i32 {
    let mut ms = machines();
    let Some(m) = active(&mut ms, mi) else { return 0 };
    let Some(si) = find_state(m, name) else { return 0 };
    m.current_state = si;
    1
}

pub fn send(mi: i32, event: &[u8]) -> i32 {
    let mut ms = machines();
    let Some(m) = active(&mut ms, mi) else { return 0 };
    for ti in 0..MAX_TRANSITIONS {
        let t = &m.transitions[ti];
        if t.active && t.from_state == m.current_state && t.event == event {
            m.current_state = t.to_state;
            return 1;
        }
    }
    0
}

/// The name of the machine's current state; empty for no machine, or a current state that holds none. The Zig bridge
/// answers the same through a 64-byte buffer.
pub fn current_state(mi: i32) -> Vec<u8> {
    let mut ms = machines();
    let Some(m) = active(&mut ms, mi) else { return Vec::new() };
    let s = &m.states[m.current_state];
    if !s.active {
        return Vec::new();
    }
    s.name.clone()
}

pub fn state_count(mi: i32) -> i32 {
    let mut ms = machines();
    match active(&mut ms, mi) {
        Some(m) => small(m.state_count),
        None => 0,
    }
}

pub fn transition_count(mi: i32) -> i32 {
    let mut ms = machines();
    match active(&mut ms, mi) {
        Some(m) => small(m.transition_count),
        None => 0,
    }
}

/// Destroys the machine at slot `mi`, when there is one. Answers 1 whatever it is given, as the Zig bridge does.
pub fn destroy(mi: i32) -> i32 {
    let mut ms = machines();
    if let Some(m) = active(&mut ms, mi) {
        m.active = false;
    }
    1
}

pub fn clear() {
    let mut ms = machines();
    for m in ms.iter_mut() {
        m.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The table is the process's, so the Zig test blocks run as one test, in order.
    #[test]
    fn the_zig_test_blocks() {
        clear();
        let m = create(b"traffic");
        assert!(m >= 0);
        add_state(m, b"red");
        add_state(m, b"green");
        add_state(m, b"yellow");
        assert_eq!(state_count(m), 3);
        add_transition(m, b"red", b"go", b"green");
        add_transition(m, b"green", b"slow", b"yellow");
        add_transition(m, b"yellow", b"stop", b"red");
        assert_eq!(transition_count(m), 3);
        clear();

        let m = create(b"door");
        add_state(m, b"closed");
        add_state(m, b"open");
        add_transition(m, b"closed", b"push", b"open");
        add_transition(m, b"open", b"pull", b"closed");
        set_state(m, b"closed");
        assert_eq!(current_state(m), b"closed");
        assert_eq!(send(m, b"push"), 1);
        assert_eq!(current_state(m), b"open");
        assert_eq!(send(m, b"invalid"), 0);
        clear();

        assert_eq!(add_state(-1, b"s"), -1);
        assert_eq!(add_state(999, b"s"), -1);
        assert_eq!(state_count(-1), 0);
        assert_eq!(current_state(-1), b"");

        let m1 = create(b"first");
        destroy(m1);
        assert_eq!(state_count(m1), 0);
        assert_eq!(create(b"second"), m1);
        assert_eq!(find_machine(b"second"), Some(0));
        assert_eq!(find_machine(b"first"), None);
        clear();

        let long = vec![b's'; 70];
        let m = create(b"m");
        assert_eq!(add_state(m, &long), 0);
        assert_eq!(set_state(m, &long), 1);
        assert_eq!(current_state(m).len(), 70);
        clear();
    }
}
