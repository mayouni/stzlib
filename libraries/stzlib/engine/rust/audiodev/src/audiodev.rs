//! The audiodev group, ported from engine/src/audiodev.zig: the PER-OS half of the sound plane -- miniaudio's device
//! backends and nothing else (WASAPI, DirectSound, WinMM here). What devices there are (SN1), the device SINK that
//! drains a pre-rendered ring to the speakers (SN3), and capture, which fills a ring from a microphone (SN4).
//!
//! ABSENCE IS A COUNTED STATE, NOT AN ERROR: a machine with no audio service answers every call with a refusal it
//! COUNTS (`counter(0)`), never a crash.
//!
//! The rings are the ADDRESSES stz_sound hands out (`stzenginesoundstreamringptr`, `stzenginesoundrecorderringptr`),
//! of the struct in ring.rs -- shared with stz_sound, as soundring.zig is compiled into both Zig DLLs. An address
//! typed by a script is checked before a byte is read through it: not 0, not negative, aligned to the ring's 64,
//! committed writable memory for the header and for the samples (asked of the operating system), the ring's magic and
//! version. The Zig checks the first, the alignment and the magic; an aligned address with no memory behind it stops
//! the Zig host, and is refused and counted here.
//!
//! The process-wide state of the Zig file (counters, the last error, the context, the device lists, the sink and
//! capture tables) is one static Mutex. The device callbacks never take it: each device's callback reads one boxed
//! object of atomics (`Shared`), which never moves while the device runs, and the ring. Sink and capture ids are the
//! Zig's numbers, (generation << 32) | (slot + 1); at most 8 of each at once, as the Zig refuses a ninth.

use crate::ffi;
use crate::ring::Ring;
use std::ffi::{CStr, c_int, c_void};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

pub const OK: i32 = 0;
/// no device tier on this machine
pub const FALLBACK: i32 = 1;
pub const BAD_ARG: i32 = 3;

pub const KIND_PLAYBACK: u32 = 0;
pub const KIND_CAPTURE: u32 = 1;

/// sound.device.refusals -- a call with no device
pub const CTR_REFUSALS: usize = 0;
/// sound.device.enumerations
pub const CTR_ENUMERATIONS: usize = 1;
/// sound.device.context.fails
pub const CTR_CONTEXT_FAILS: usize = 2;
const CTR_COUNT: usize = 3;

/// sound.device.callbacks
pub const CTR_CALLBACKS: usize = 3;
/// sound.callback.us (worst seen)
pub const CTR_CALLBACK_US_MAX: usize = 4;
/// sound.device.frames
pub const CTR_FRAMES_OUT: usize = 5;

const MAX_SINKS: usize = 8;
const MAX_CAPTURES: usize = 8;
/// the bytes of a ring header
const RING_BYTES: usize = std::mem::size_of::<Ring>();

/// What one device's callback touches, boxed so its address never moves while the device runs.
struct Shared {
    /// the ring's address; 0 for none
    ring: AtomicUsize,
    callbacks: AtomicU64,
    /// frames played (a sink) or recorded (a capture)
    frames: AtomicU64,
    /// the worst callback, in nanoseconds (a sink)
    worst_ns: AtomicU64,
}

impl Shared {
    fn new(ring: usize) -> Box<Shared> {
        Box::new(Shared {
            ring: AtomicUsize::new(ring),
            callbacks: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            worst_ns: AtomicU64::new(0),
        })
    }
}

/// One sink or capture slot.
struct Slot {
    /// the C device object's address; 0 when none
    dev: usize,
    shared: Option<Box<Shared>>,
    started: bool,
    generation: u32,
    live: bool,
}

impl Slot {
    fn empty(generation: u32) -> Slot {
        Slot { dev: 0, shared: None, started: false, generation, live: false }
    }
}

struct State {
    counters: [f64; CTR_COUNT],
    sink_counters: [f64; 3],
    last_error: Vec<u8>,
    /// the C context object's address; 0 when none
    ctx: usize,
    ctx_failed: bool,
    enumerated: bool,
    sinks: Vec<Slot>,
    caps: Vec<Slot>,
}

static STATE: Mutex<State> = Mutex::new(State {
    counters: [0.0; CTR_COUNT],
    sink_counters: [0.0; 3],
    last_error: Vec::new(),
    ctx: 0,
    ctx_failed: false,
    enumerated: false,
    sinks: Vec::new(),
    caps: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Zig's @floatFromInt of a u64: the nearest double.
fn f64_of_u64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

fn ctx_ptr(addr: usize) -> *mut c_void {
    std::ptr::with_exposed_provenance_mut::<c_void>(addr)
}

/// The ring at an address this library checked when the device was opened. Its producer's contract keeps it alive
/// until the device is closed (stop the device, then the stream), and poisons it before freeing it.
fn ring_ref(addr: usize) -> Option<&'static Ring> {
    if addr == 0 {
        return None;
    }
    // SAFETY: addr was checked by State::ring_at -- aligned, committed writable memory for a whole header, a valid
    // magic and version -- and the producer keeps the ring alive while a device holds it (audiodev.zig's contract).
    Some(unsafe { &*std::ptr::with_exposed_provenance::<Ring>(addr) })
}

impl State {
    fn set_err(&mut self, msg: &str) {
        self.last_error = msg.as_bytes().to_vec();
    }

    fn refuse(&mut self, msg: &str) {
        self.counters[CTR_REFUSALS] += 1.0;
        self.set_err(msg);
    }

    /// The miniaudio context, initialised ONCE; a machine with no audio service fails here, and that is a counted
    /// refusal from then on -- never a retry storm.
    fn ensure_context(&mut self) -> bool {
        if self.ctx != 0 {
            return true;
        }
        if self.ctx_failed {
            return false;
        }
        // SAFETY: a C call with no argument; it answers a context object or NULL.
        let c = unsafe { ffi::stz_ma_context_open() };
        if c.is_null() {
            self.ctx_failed = true;
            self.counters[CTR_CONTEXT_FAILS] += 1.0;
            self.set_err("no audio backend available on this machine");
            return false;
        }
        self.ctx = c.expose_provenance();
        true
    }

    fn refresh(&mut self) -> i32 {
        if !self.ensure_context() {
            self.refuse("refresh: no audio backend");
            return FALLBACK;
        }
        // SAFETY: self.ctx is the live context object stz_ma_context_open answered.
        if unsafe { ffi::stz_ma_context_enumerate(ctx_ptr(self.ctx)) } == 0 {
            self.refuse("refresh: device enumeration failed");
            return FALLBACK;
        }
        self.counters[CTR_ENUMERATIONS] += 1.0;
        self.enumerated = true;
        OK
    }

    fn ensure_enumerated(&mut self) -> bool {
        self.enumerated || self.refresh() == OK
    }

    fn device_count(&mut self, kind: u32) -> f64 {
        if !self.ensure_enumerated() {
            return -1.0;
        }
        match kind {
            // SAFETY: self.ctx is live and enumerated.
            KIND_PLAYBACK | KIND_CAPTURE => f64::from(unsafe { ffi::stz_ma_context_count(ctx_ptr(self.ctx), c_int::from(kind == KIND_CAPTURE)) }),
            _ => {
                self.refuse("deviceCount: kind must be 0 (playback) or 1 (capture)");
                -1.0
            }
        }
    }

    /// The device's name: its bytes up to the NUL, spaces and tabs trimmed at both ends. Never assumed ASCII.
    fn device_name(&mut self, kind: u32, index: u64) -> Vec<u8> {
        if !self.ensure_enumerated() {
            return Vec::new();
        }
        if kind != KIND_PLAYBACK && kind != KIND_CAPTURE {
            self.refuse("deviceName: kind must be 0 (playback) or 1 (capture)");
            return Vec::new();
        }
        let capture = c_int::from(kind == KIND_CAPTURE);
        // SAFETY: self.ctx is live and enumerated.
        let n = unsafe { ffi::stz_ma_context_count(ctx_ptr(self.ctx), capture) };
        let Some(i) = u32::try_from(index).ok().filter(|i| *i < n) else {
            self.refuse("deviceName: index out of range");
            return Vec::new();
        };
        let mut buf = [0u8; 256];
        // SAFETY: buf holds 256 bytes, the most the call copies; i is inside the list.
        let len = unsafe { ffi::stz_ma_context_name(ctx_ptr(self.ctx), capture, i, buf.as_mut_ptr().cast(), buf.len()) };
        let raw = &buf[..len.min(buf.len())];
        let start = raw.iter().position(|b| *b != b' ' && *b != b'\t').unwrap_or(raw.len());
        let end = raw.iter().rposition(|b| *b != b' ' && *b != b'\t').map_or(start, |e| e + 1);
        raw[start..end.max(start)].to_vec()
    }

    fn default_index(&mut self, kind: u32) -> f64 {
        if !self.ensure_enumerated() {
            return -1.0;
        }
        if kind != KIND_PLAYBACK && kind != KIND_CAPTURE {
            self.refuse("defaultIndex: kind must be 0 (playback) or 1 (capture)");
            return -1.0;
        }
        let capture = c_int::from(kind == KIND_CAPTURE);
        // SAFETY: self.ctx is live and enumerated.
        let n = unsafe { ffi::stz_ma_context_count(ctx_ptr(self.ctx), capture) };
        for i in 0..n {
            // SAFETY: as above, and i < n.
            if unsafe { ffi::stz_ma_context_is_default(ctx_ptr(self.ctx), capture, i) } != 0 {
                return f64::from(i);
            }
        }
        -1.0
    }

    /// The ring at `ring_ptr`, checked as the module header says; None, refused and counted, otherwise.
    fn ring_at(&mut self, ring_ptr: i64, what: &str) -> Option<usize> {
        if ring_ptr == 0 {
            self.refuse(&format!("{what}: null ring pointer"));
            return None;
        }
        let Ok(addr) = usize::try_from(ring_ptr) else {
            self.refuse(&format!("{what}: that address is not a ring buffer (a negative number)"));
            return None;
        };
        if addr % std::mem::align_of::<Ring>() != 0 {
            self.refuse(&format!("{what}: that address is not a ring buffer (misaligned)"));
            return None;
        }
        // SAFETY: a question to the operating system about an address; nothing is read through it.
        if unsafe { ffi::stz_ma_writable(std::ptr::with_exposed_provenance::<c_void>(addr), RING_BYTES) } == 0 {
            self.refuse(&format!("{what}: that address is not a ring buffer (no memory there)"));
            return None;
        }
        let ring = ring_ref(addr)?;
        if !ring.valid() {
            self.refuse(&format!("{what}: that is not a live ring buffer (wrong magic or version)"));
            return None;
        }
        let samples = u64::from(ring.capacity) * u64::from(ring.channels) * 4;
        let data = ring.data.load(Ordering::Relaxed);
        let fits = usize::try_from(samples).ok().is_some_and(|len| {
            // SAFETY: a question to the operating system about an address; nothing is read through it.
            !data.is_null() && unsafe { ffi::stz_ma_writable(data.cast_const().cast(), len) } != 0
        });
        if !fits {
            self.refuse(&format!("{what}: that is not a live ring buffer (its samples are not memory)"));
            return None;
        }
        Some(addr)
    }

    /// A free slot of `table` (a dead one first), or None when `cap` are live -- the caller refuses.
    fn slot_for(table: &mut Vec<Slot>, cap: usize) -> Option<usize> {
        if let Some(i) = table.iter().position(|s| !s.live) {
            return Some(i);
        }
        if table.len() >= cap {
            return None;
        }
        table.push(Slot::empty(1));
        Some(table.len() - 1)
    }

    /// Opens a device of `kind` on the checked ring, into the slot; the id, or 0.
    fn open(&mut self, capture: bool, ring_ptr: i64, period_frames: u32) -> i64 {
        let what = if capture { "captureOpen" } else { "playbackOpen" };
        if !self.ensure_context() {
            self.refuse(&format!("{what}: no audio backend"));
            return 0;
        }
        let Some(addr) = self.ring_at(ring_ptr, what) else {
            return 0;
        };
        let (cap, table) = if capture { (MAX_CAPTURES, &mut self.caps) } else { (MAX_SINKS, &mut self.sinks) };
        let Some(slot) = State::slot_for(table, cap) else {
            let msg = if capture {
                "captureOpen: 8 input devices are already open -- close one first"
            } else {
                "playbackOpen: 8 output devices are already open -- close one first"
            };
            self.refuse(msg);
            return 0;
        };
        let Some(ring) = ring_ref(addr) else {
            return 0;
        };
        let (channels, rate) = (ring.channels, ring.rate);
        let shared = Shared::new(addr);
        let user = std::ptr::from_ref::<Shared>(&shared).cast_mut().cast::<c_void>();
        let proc_: ffi::DeviceProc = if capture { capture_proc } else { sink_proc };
        // SAFETY: `user` is the boxed Shared, kept in the slot until stz_ma_device_close returns; the callback reads
        // it and the ring only.
        let dev = unsafe { ffi::stz_ma_device_open(c_int::from(capture), channels, rate, period_frames, proc_, user) };
        let table = if capture { &mut self.caps } else { &mut self.sinks };
        let generation = table[slot].generation;
        if dev.is_null() {
            table[slot] = Slot::empty(generation);
            let msg = if capture {
                "captureOpen: the device refused this configuration"
            } else {
                "playbackOpen: the device refused this configuration"
            };
            self.refuse(msg);
            return 0;
        }
        table[slot] = Slot { dev: dev.expose_provenance(), shared: Some(shared), started: false, generation, live: true };
        make_id(slot, generation)
    }

    fn start(&mut self, capture: bool, id: i64) -> i32 {
        let table = if capture { &mut self.caps } else { &mut self.sinks };
        let Some(s) = slot_of(table, id) else {
            return BAD_ARG;
        };
        // SAFETY: the slot's device object is live (the slot is).
        if unsafe { ffi::stz_ma_device_start(ctx_ptr(table[s].dev)) } == 0 {
            let msg = if capture { "captureStart: the device would not start" } else { "playbackStart: the device would not start" };
            self.refuse(msg);
            return FALLBACK;
        }
        table[s].started = true;
        OK
    }

    fn stop(&mut self, capture: bool, id: i64) -> i32 {
        let table = if capture { &mut self.caps } else { &mut self.sinks };
        let Some(s) = slot_of(table, id) else {
            return BAD_ARG;
        };
        if table[s].started {
            // SAFETY: the slot's device object is live.
            unsafe { ffi::stz_ma_device_stop(ctx_ptr(table[s].dev)) };
            table[s].started = false;
        }
        OK
    }

    /// Close the device. THE ORDER MATTERS: the device's thread has stopped calling before the boxed object and the
    /// ring pointer are dropped; the ring itself belongs to its producer.
    fn close(&mut self, capture: bool, id: i64) -> i32 {
        let table = if capture { &mut self.caps } else { &mut self.sinks };
        let Some(s) = slot_of(table, id) else {
            return BAD_ARG;
        };
        let sl = &mut table[s];
        if sl.started {
            // SAFETY: the slot's device object is live.
            unsafe { ffi::stz_ma_device_stop(ctx_ptr(sl.dev)) };
            sl.started = false;
        }
        // SAFETY: the slot's device object is live; after this it is freed and never used again.
        unsafe { ffi::stz_ma_device_close(ctx_ptr(sl.dev)) };
        sl.dev = 0;
        let shared = sl.shared.take();
        sl.live = false;
        sl.generation = sl.generation.wrapping_add(1);
        if sl.generation == 0 {
            sl.generation = 1;
        }
        if !capture && let Some(sh) = shared {
            self.sink_counters[0] += f64_of_u64(sh.callbacks.load(Ordering::Relaxed));
            self.sink_counters[2] += f64_of_u64(sh.frames.load(Ordering::Relaxed));
            let us = f64_of_u64(sh.worst_ns.load(Ordering::Relaxed)) / 1000.0;
            if us > self.sink_counters[1] {
                self.sink_counters[1] = us;
            }
        }
        OK
    }

    fn shared_of(&self, capture: bool, id: i64) -> Option<&Shared> {
        let table = if capture { &self.caps } else { &self.sinks };
        let s = slot_of(table, id)?;
        table[s].shared.as_deref()
    }
}

fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).unwrap_or(0)
}

/// The live slot an id names, or None: an index past the table, a dead slot or another generation.
fn slot_of(table: &[Slot], id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    if idx <= 0 || idx > i64::try_from(table.len()).unwrap_or(i64::MAX) {
        return None;
    }
    let s = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    if !table[s].live || table[s].generation != generation {
        return None;
    }
    Some(s)
}

/// THE PLAYBACK CALLBACK, on the operating system's audio thread: drain the ring, record how long that took. No
/// allocation, no lock, no call back into the host.
unsafe extern "C" fn sink_proc(user: *mut c_void, out: *mut f32, _input: *const f32, frames: u32, channels: u32) {
    let t0 = Instant::now();
    if user.is_null() || out.is_null() {
        return;
    }
    // SAFETY: user is the boxed Shared handed to stz_ma_device_open, alive until stz_ma_device_close returns.
    let sk = unsafe { &*user.cast_const().cast::<Shared>() };
    let n = usize::try_from(u64::from(frames) * u64::from(channels)).unwrap_or(0);
    // SAFETY: miniaudio hands an output of frames * channels f32 for a playback device in f32.
    let buf = unsafe { std::slice::from_raw_parts_mut(out, n) };
    let frames_us = usize::try_from(frames).unwrap_or(0);
    match ring_ref(sk.ring.load(Ordering::Acquire)) {
        // short reads are silence, COUNTED inside the ring; a stale ring answers silence
        Some(r) => {
            r.pop_interleaved(buf, frames_us);
        }
        None => buf.fill(0.0),
    }
    sk.callbacks.fetch_add(1, Ordering::Relaxed);
    sk.frames.fetch_add(u64::from(frames), Ordering::Relaxed);
    let took = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
    sk.worst_ns.fetch_max(took, Ordering::Relaxed);
}

/// THE CAPTURE CALLBACK: the device is the producer; copy what it recorded into the ring and return.
unsafe extern "C" fn capture_proc(user: *mut c_void, _out: *mut f32, input: *const f32, frames: u32, channels: u32) {
    if user.is_null() || input.is_null() {
        return;
    }
    // SAFETY: as in sink_proc.
    let sk = unsafe { &*user.cast_const().cast::<Shared>() };
    let n = usize::try_from(u64::from(frames) * u64::from(channels)).unwrap_or(0);
    // SAFETY: miniaudio hands an input of frames * channels f32 for a capture device in f32.
    let src = unsafe { std::slice::from_raw_parts(input, n) };
    if let Some(r) = ring_ref(sk.ring.load(Ordering::Acquire)) {
        r.push_interleaved(src, usize::try_from(frames).unwrap_or(0));
    }
    sk.callbacks.fetch_add(1, Ordering::Relaxed);
    sk.frames.fetch_add(u64::from(frames), Ordering::Relaxed);
}

// ---------------------------------------------------------------- the faces (ring_bridge_audiodev.zig)

/// isavailable() -> 1 when a device tier exists, 0 otherwise
pub fn is_available() -> i32 {
    i32::from(state().ensure_context())
}

/// lasterror() -> the last refusal's words
pub fn last_error() -> Vec<u8> {
    state().last_error.clone()
}

/// backendname() -> miniaudio's name for the backend, or "none"
pub fn backend_name() -> Vec<u8> {
    let mut st = state();
    if !st.ensure_context() {
        return b"none".to_vec();
    }
    // SAFETY: st.ctx is live; the answer is a static NUL-terminated text of miniaudio's.
    let p = unsafe { ffi::stz_ma_context_backend(ctx_ptr(st.ctx)) };
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: p is miniaudio's static, NUL-terminated backend name.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

/// refresh() -> 0, or 1 (refused, counted) with no backend or a failed enumeration
pub fn refresh() -> i32 {
    state().refresh()
}

/// count(kind) -> the devices of kind 0 (playback) or 1 (capture); -1 refused
pub fn count(kind: u32) -> f64 {
    state().device_count(kind)
}

/// name(kind, index from 1) -> the device's name; "" below 1, past the list, or refused
pub fn name(kind: u32, index1: i64) -> Vec<u8> {
    if index1 < 1 {
        return Vec::new();
    }
    let i0 = u64::try_from(index1 - 1).unwrap_or(u64::MAX);
    state().device_name(kind, i0)
}

/// defaultindex(kind) -> the default device's index from 1, or -1 when there is none ("no default" is an answer)
pub fn default_index(kind: u32) -> f64 {
    let d = state().default_index(kind);
    if d < 0.0 { -1.0 } else { d + 1.0 }
}

/// counter(i) -> counter i (0 refusals, 1 enumerations, 2 context failures); 0 past them
pub fn counter(i: usize) -> f64 {
    state().counters.get(i).copied().unwrap_or(0.0)
}

/// countersreset() -> 1
pub fn counters_reset() -> i32 {
    state().counters = [0.0; CTR_COUNT];
    1
}

/// shutdown() -> 1: the context is released (devices opened keep their own); the next call makes a new one
pub fn shutdown() -> i32 {
    let mut st = state();
    if st.ctx != 0 {
        // SAFETY: st.ctx is the live context; it is forgotten right after.
        unsafe { ffi::stz_ma_context_close(ctx_ptr(st.ctx)) };
        st.ctx = 0;
        st.enumerated = false;
    }
    1
}

/// playbackopen(ring address, period frames) -> a sink id, or 0 (refused, counted)
pub fn playback_open(ring_ptr: i64, period_frames: u32) -> i64 {
    state().open(false, ring_ptr, period_frames)
}

/// playbackstart(sink) -> 0, 1 (the device would not start) or 3 (no such sink)
pub fn playback_start(id: i64) -> i32 {
    state().start(false, id)
}

/// playbackstop(sink) -> 0, or 3
pub fn playback_stop(id: i64) -> i32 {
    state().stop(false, id)
}

/// playbackclose(sink) -> 0, or 3
pub fn playback_close(id: i64) -> i32 {
    state().close(false, id)
}

/// playbackcallbacks(sink) -> callbacks so far; -1 for no such sink
pub fn playback_callbacks(id: i64) -> f64 {
    state().shared_of(false, id).map_or(-1.0, |s| f64_of_u64(s.callbacks.load(Ordering::Relaxed)))
}

/// playbackframesout(sink) -> frames played so far; -1 for no such sink
pub fn playback_frames_out(id: i64) -> f64 {
    state().shared_of(false, id).map_or(-1.0, |s| f64_of_u64(s.frames.load(Ordering::Relaxed)))
}

/// playbackworstus(sink) -> the worst callback, in microseconds; -1 for no such sink
pub fn playback_worst_us(id: i64) -> f64 {
    state().shared_of(false, id).map_or(-1.0, |s| f64_of_u64(s.worst_ns.load(Ordering::Relaxed)) / 1000.0)
}

/// playbackunderruns(sink) -> the frames the ring could not supply; -1 for no such sink
pub fn playback_underruns(id: i64) -> f64 {
    let st = state();
    let Some(sh) = st.shared_of(false, id) else {
        return -1.0;
    };
    ring_ref(sh.ring.load(Ordering::Acquire)).map_or(-1.0, |r| f64_of_u64(r.underruns.load(Ordering::Relaxed)))
}

/// sinkcounter(i) -> the closed sinks' totals: 3 callbacks, 4 the worst callback (us), 5 frames; 0 otherwise
pub fn sink_counter(i: usize) -> f64 {
    let st = state();
    match i {
        CTR_CALLBACKS => st.sink_counters[0],
        CTR_CALLBACK_US_MAX => st.sink_counters[1],
        CTR_FRAMES_OUT => st.sink_counters[2],
        _ => 0.0,
    }
}

/// captureopen(ring address, period frames) -> a capture id, or 0 (refused, counted)
pub fn capture_open(ring_ptr: i64, period_frames: u32) -> i64 {
    state().open(true, ring_ptr, period_frames)
}

/// capturestart(capture) -> 0, 1 or 3
pub fn capture_start(id: i64) -> i32 {
    state().start(true, id)
}

/// capturestop(capture) -> 0, or 3
pub fn capture_stop(id: i64) -> i32 {
    state().stop(true, id)
}

/// captureclose(capture) -> 0, or 3
pub fn capture_close(id: i64) -> i32 {
    state().close(true, id)
}

/// captureframesin(capture) -> frames recorded so far; -1 for no such capture
pub fn capture_frames_in(id: i64) -> f64 {
    state().shared_of(true, id).map_or(-1.0, |s| f64_of_u64(s.frames.load(Ordering::Relaxed)))
}

/// captureoverruns(capture) -> the frames the ring could not accept; -1 for no such capture
pub fn capture_overruns(id: i64) -> f64 {
    let st = state();
    let Some(sh) = st.shared_of(true, id) else {
        return -1.0;
    };
    ring_ref(sh.ring.load(Ordering::Acquire)).map_or(-1.0, |r| f64_of_u64(r.underruns.load(Ordering::Relaxed)))
}
