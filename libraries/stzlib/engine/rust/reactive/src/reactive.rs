//! The reactive group: named channels a program emits events on and subscribes to, counted per channel, each channel
//! with a generation that is never handed out twice in the process.
//!
//! Ported from `engine/src/reactive.zig` at stzlib 9f08c4dec, function for function, with the same answers and the
//! same order of steps. The Zig file-level `var`s (the 64 channels, the 1,024 subscription slots, the two counters)
//! are one `State` behind a static `Mutex`. Two Zig steps are carried differently, both recorded as divergences:
//!
//! * an event's data is kept whole; reactive.zig keeps its first 256 bytes (MAX_EVENT_DATA) and the bridge answers
//!   those, so a longer event read back was cut;
//! * `last_event` answers the bytes themselves; the Zig function copies them into the bridge's 256-byte buffer and
//!   answers their length, and the bridge answers an empty text for any length of 0 or less (-1, -2) -- which is what
//!   this function answers in those cases.

use std::sync::{Mutex, MutexGuard};

const MAX_CHANNELS: usize = 64;
const MAX_SUBS_PER_CHANNEL: usize = 16;
const MAX_NAME: usize = 64;
const MAX_SUBS: usize = MAX_CHANNELS * MAX_SUBS_PER_CHANNEL;

struct Subscription {
    active: bool,
    channel_idx: u8,
    id: u32,
}

const NO_SUBSCRIPTION: Subscription = Subscription { active: false, channel_idx: 0, id: 0 };

struct Channel {
    name: Vec<u8>,
    active: bool,
    sub_count: u16,
    event_count: u64,
    /// The channel's identity across its whole life in this process, from `next_generation`, which nothing resets.
    generation: u64,
    last_event: Vec<u8>,
}

const NO_CHANNEL: Channel =
    Channel { name: Vec::new(), active: false, sub_count: 0, event_count: 0, generation: 0, last_event: Vec::new() };

struct State {
    channels: [Channel; MAX_CHANNELS],
    /// Monotonic for the life of the process: neither destroy nor clear_all rewinds it.
    next_generation: u64,
    next_sub_id: u32,
    subs: [Subscription; MAX_SUBS],
}

static STATE: Mutex<State> = Mutex::new(State {
    channels: [NO_CHANNEL; MAX_CHANNELS],
    next_generation: 1,
    next_sub_id: 1,
    subs: [NO_SUBSCRIPTION; MAX_SUBS],
});

fn lock() -> MutexGuard<'static, State> {
    // a panic inside a call (an overflow, refused at the seam) leaves the state as whole as Zig's: taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn find_channel(s: &State, name: &[u8]) -> Option<usize> {
    s.channels.iter().position(|c| c.active && c.name == name)
}

/// A slot, an id or a count as the i32 the Zig functions answer; past i32 it panics, as Zig's @intCast stops.
fn as_i32<T: TryInto<i32>>(x: T) -> i32 {
    x.try_into().unwrap_or_else(|_| panic!("a value past the largest i32"))
}

fn as_i64(x: u64) -> i64 {
    i64::try_from(x).unwrap_or_else(|_| panic!("a count past the largest i64"))
}

pub fn create_channel(name: &[u8]) -> i32 {
    if name.is_empty() || name.len() > MAX_NAME {
        return -1;
    }
    let mut s = lock();
    if find_channel(&s, name).is_some() {
        return -2;
    }
    let Some(i) = s.channels.iter().position(|c| !c.active) else {
        return -3;
    };
    let generation = s.next_generation;
    let ch = &mut s.channels[i];
    ch.name.clear();
    ch.name.extend_from_slice(name);
    ch.active = true;
    ch.sub_count = 0;
    ch.event_count = 0;
    ch.last_event.clear();
    ch.generation = generation;
    s.next_generation += 1;
    as_i32(i)
}

pub fn subscribe(name: &[u8]) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let mut s = lock();
    let Some(ch_idx) = find_channel(&s, name) else {
        return -2;
    };
    if usize::from(s.channels[ch_idx].sub_count) >= MAX_SUBS_PER_CHANNEL {
        return -3;
    }
    let Some(i) = s.subs.iter().position(|x| !x.active) else {
        return -4;
    };
    let id = s.next_sub_id;
    let channel_idx = u8::try_from(ch_idx).unwrap_or_else(|_| panic!("a channel slot past 255"));
    s.subs[i] = Subscription { active: true, channel_idx, id };
    s.next_sub_id += 1;
    s.channels[ch_idx].sub_count += 1;
    as_i32(id)
}

pub fn unsubscribe(sub_id: i32) -> i32 {
    if sub_id <= 0 {
        return -1;
    }
    let Ok(sid) = u32::try_from(sub_id) else {
        return -1;
    };
    let mut s = lock();
    let Some(i) = s.subs.iter().position(|x| x.active && x.id == sid) else {
        return -2;
    };
    let ch = usize::from(s.subs[i].channel_idx);
    s.subs[i].active = false;
    if s.channels[ch].sub_count > 0 {
        s.channels[ch].sub_count -= 1;
    }
    0
}

/// Counts the event, keeps its data whole as the channel's last event, and answers the number of subscribers.
pub fn emit(name: &[u8], data: &[u8]) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let mut s = lock();
    let Some(ch_idx) = find_channel(&s, name) else {
        return -2;
    };
    let ch = &mut s.channels[ch_idx];
    ch.event_count += 1;
    ch.last_event.clear();
    ch.last_event.extend_from_slice(data);
    i32::from(ch.sub_count)
}

pub fn channel_count() -> i32 {
    as_i32(lock().channels.iter().filter(|c| c.active).count())
}

pub fn event_count(name: &[u8]) -> i64 {
    if name.is_empty() {
        return -1;
    }
    let s = lock();
    match find_channel(&s, name) {
        Some(i) => as_i64(s.channels[i].event_count),
        None => -2,
    }
}

pub fn sub_count(name: &[u8]) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let s = lock();
    match find_channel(&s, name) {
        Some(i) => i32::from(s.channels[i].sub_count),
        None => -2,
    }
}

/// The channel's last event, whole; an empty text for an empty name or a name no channel holds.
pub fn last_event(name: &[u8]) -> Vec<u8> {
    if name.is_empty() {
        return Vec::new();
    }
    let s = lock();
    match find_channel(&s, name) {
        Some(i) => s.channels[i].last_event.clone(),
        None => Vec::new(),
    }
}

pub fn destroy_channel(name: &[u8]) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let mut s = lock();
    let Some(ch_idx) = find_channel(&s, name) else {
        return -2;
    };
    let idx = u8::try_from(ch_idx).unwrap_or_else(|_| panic!("a channel slot past 255"));
    for sub in s.subs.iter_mut() {
        if sub.active && sub.channel_idx == idx {
            sub.active = false;
        }
    }
    let ch = &mut s.channels[ch_idx];
    ch.active = false;
    ch.name.clear();
    ch.sub_count = 0;
    0
}

pub fn clear_all() {
    let mut s = lock();
    for c in s.channels.iter_mut() {
        *c = NO_CHANNEL;
    }
    for x in s.subs.iter_mut() {
        *x = NO_SUBSCRIPTION;
    }
    s.next_sub_id = 1;
    // next_generation is deliberately not reset: a channel remade after a clear is never mistaken for the one cleared
}

/// The generation of the channel holding this name, -2 when none does.
pub fn channel_generation(name: &[u8]) -> i64 {
    if name.is_empty() {
        return -1;
    }
    let s = lock();
    match find_channel(&s, name) {
        Some(i) => as_i64(s.channels[i].generation),
        None => -2,
    }
}
