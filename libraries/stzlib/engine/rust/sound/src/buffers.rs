//! The sample-buffer table, the counters and the last error of sound.zig -- the state every part of stz_sound shares
//! (the synthesis of part (b) adopts what it renders, the graph of part (c) plays buffers, the analysis of part (d)
//! reads them). Written once, here, for all four parts.
//!
//! f32 samples, interleaved. A buffer id is the Zig's number, (generation << 32) | (slot + 1): freeing bumps the
//! slot's generation, so a stale id is DETECTED (counted in CTR_STALE_HITS), never silently reused, and a freed slot
//! is reused before the table grows. At most MAX_BUFFERS alive at once, as the Zig refuses past its reserved table.
//!
//! One static Mutex holds it all, as the Zig's file-level vars are process-wide. The samples of a buffer are an
//! `Arc<Vec<f32>>`: a caller that must read them off the Ring thread (a source or a timeline note, part (c)) takes a
//! `View` -- a counted reference to the samples, never the table -- so a buffer freed while a timeline still plays it
//! keeps its samples alive instead of leaving the Zig's contract ("must not be freed while a timeline holds it") to
//! the caller. Writing a buffer (set, mix) writes in place when nothing else holds its samples, and otherwise gives
//! the table a fresh copy: a timeline already playing it keeps the samples it was handed.

use std::sync::{Arc, Mutex, MutexGuard};

pub const OK: i32 = 0;
pub const FALLBACK: i32 = 1;
/// generation mismatch: the buffer was freed
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;
pub const TOO_LARGE: i32 = 4;
/// could not open, read or write the file
pub const IO_ERROR: i32 = 5;
/// a format this vendor does not encode
pub const UNSUPPORTED: i32 = 6;

/// sound.buffers.live (a gauge)
pub const CTR_BUFFERS_LIVE: usize = 0;
/// sound.buffers.created
pub const CTR_BUFFERS_CREATED: usize = 1;
/// sound.frames.decoded
pub const CTR_FRAMES_DECODED: usize = 2;
/// sound.decode.bytes
pub const CTR_DECODE_BYTES: usize = 3;
/// sound.decode.errors
pub const CTR_DECODE_ERRORS: usize = 4;
/// sound.encode.frames
pub const CTR_ENCODE_FRAMES: usize = 5;
/// sound.encode.errors
pub const CTR_ENCODE_ERRORS: usize = 6;
/// sound.resample.frames
pub const CTR_RESAMPLE_FRAMES: usize = 7;
/// sound.stale.hits -- a dead id was used
pub const CTR_STALE_HITS: usize = 8;
/// sound.refusals -- bad argument, unsupported
pub const CTR_REFUSALS: usize = 9;
pub const CTR_COUNT: usize = 10;

/// The most buffers alive at once.
pub const MAX_BUFFERS: usize = 65536;

/// One slot of the table.
pub struct Buf {
    /// interleaved: frames * channels
    pub data: Arc<Vec<f32>>,
    pub frames: usize,
    pub channels: u32,
    pub rate: u32,
    pub generation: u32,
    pub live: bool,
}

/// A buffer's samples and shape, taken once: what a reader off the Ring thread holds instead of the id.
#[derive(Clone)]
pub struct View {
    pub data: Arc<Vec<f32>>,
    pub frames: usize,
    pub channels: u32,
    pub rate: u32,
}

/// The state of sound.zig.
pub struct Sound {
    pub counters: [f64; CTR_COUNT],
    pub last_error: Vec<u8>,
    pub bufs: Vec<Buf>,
}

static SOUND: Mutex<Sound> = Mutex::new(Sound { counters: [0.0; CTR_COUNT], last_error: Vec::new(), bufs: Vec::new() });

/// The state, taken back when a panic poisoned it.
pub fn sound() -> MutexGuard<'static, Sound> {
    SOUND.lock().unwrap_or_else(|p| p.into_inner())
}

/// (generation << 32) | (slot + 1)
pub fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).unwrap_or(0)
}

/// The slot index and generation an id names, before any table is consulted: None for an index of 0 or below.
pub fn split_id(id: i64) -> Option<(usize, u32)> {
    let idx = id & 0xffff_ffff;
    if idx <= 0 {
        return None;
    }
    let slot = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    Some((slot, generation))
}

/// The generation after a free: +1, wrapping, and never 0.
pub fn next_generation(g: u32) -> u32 {
    let n = g.wrapping_add(1);
    if n == 0 { 1 } else { n }
}

/// `n` zeros, or None where an allocation of that size fails (the Zig's allocator answers OutOfMemory there).
pub fn zeros(n: usize) -> Option<Vec<f32>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0.0);
    Some(v)
}

impl Sound {
    pub fn bump(&mut self, i: usize, v: f64) {
        self.counters[i] += v;
    }

    pub fn set_err(&mut self, msg: &str) {
        self.last_error = msg.as_bytes().to_vec();
    }

    /// A counted refusal with its reason: the Zig's bump(CTR_REFUSALS, 1) then setErr.
    pub fn refuse(&mut self, msg: &str) {
        self.bump(CTR_REFUSALS, 1.0);
        self.set_err(msg);
    }

    /// The live slot an id names, or None -- and a stale or dead id is COUNTED, so a guard can prove the detection.
    pub fn slot_of(&mut self, id: i64) -> Option<usize> {
        let (s, generation) = split_id(id)?;
        if s >= self.bufs.len() {
            return None;
        }
        if !self.bufs[s].live || self.bufs[s].generation != generation {
            self.bump(CTR_STALE_HITS, 1.0);
            return None;
        }
        Some(s)
    }

    /// Takes `data` (frames * channels samples) into the table: the new buffer's id, or 0 when the table is full.
    pub fn adopt(&mut self, data: Vec<f32>, frames: usize, channels: u32, rate: u32) -> i64 {
        if let Some(i) = self.bufs.iter().position(|b| !b.live) {
            let generation = self.bufs[i].generation;
            self.bufs[i] = Buf { data: Arc::new(data), frames, channels, rate, generation, live: true };
            self.bump(CTR_BUFFERS_LIVE, 1.0);
            self.bump(CTR_BUFFERS_CREATED, 1.0);
            return make_id(i, generation);
        }
        if self.bufs.len() >= MAX_BUFFERS {
            self.set_err("the sample-buffer table is full: 65536 buffers are alive at once -- release some");
            return 0;
        }
        self.bufs.push(Buf { data: Arc::new(data), frames, channels, rate, generation: 1, live: true });
        self.bump(CTR_BUFFERS_LIVE, 1.0);
        self.bump(CTR_BUFFERS_CREATED, 1.0);
        make_id(self.bufs.len() - 1, 1)
    }

    /// Frees a buffer: OK, or STALE for an id that names no live buffer. The generation bump makes the id stale.
    pub fn free(&mut self, id: i64) -> i32 {
        let Some(s) = self.slot_of(id) else {
            return STALE;
        };
        let b = &mut self.bufs[s];
        b.data = Arc::new(Vec::new());
        b.live = false;
        b.frames = 0;
        b.generation = next_generation(b.generation);
        self.bump(CTR_BUFFERS_LIVE, -1.0);
        OK
    }

    /// How many buffers are live, read from the table (not from the gauge, so a guard can compare the two).
    pub fn live_count(&self) -> usize {
        self.bufs.iter().filter(|b| b.live).count()
    }

    /// A live buffer's samples and shape, or None (a stale id is counted). An empty buffer has a view too; the
    /// timeline (part (c)) refuses one with no frames, as the Zig's rawView does.
    pub fn view(&mut self, id: i64) -> Option<View> {
        let s = self.slot_of(id)?;
        let b = &self.bufs[s];
        Some(View { data: Arc::clone(&b.data), frames: b.frames, channels: b.channels, rate: b.rate })
    }

    /// The samples of slot `s`, writable: in place when nothing else holds them, otherwise a fresh copy for the table.
    pub fn samples_mut(&mut self, s: usize) -> &mut Vec<f32> {
        Arc::make_mut(&mut self.bufs[s].data)
    }
}
