//! THE PRE-RENDERED RING BUFFER, ported from engine/src/soundring.zig: the seam between the producer in stz_sound (the
//! graph's stream, or the recorder's reader) and the consumer in stz_audiodev (the device callback), and back again
//! for capture.
//!
//! ONE SOURCE, COMPILED INTO BOTH LIBRARIES, as the Zig compiles soundring.zig into both DLLs: stz_audiodev takes this
//! file with `#[path]`. What crosses between the two libraries is the ADDRESS of a `Ring`, never a handle -- and a
//! Zig stz_sound may hand that address to a Rust stz_audiodev, or the other way round, so the layout below is the Zig
//! `extern struct` byte for byte (checked at compile time at the end of the struct): magic, version, channels,
//! capacity and rate in the first line; the producer's line at 64; the consumer's line at 128; `running` and the
//! sample pointer at 192 and 200; 256 bytes, aligned to 64.
//!
//! The u32 and u64 fields the two threads share are atomics, which have the layout of the plain integers the Zig
//! declares; a field the Zig reads or writes plainly is read and written here with Relaxed, which is what a plain
//! access of an aligned word is on x86-64, and the Zig's acquire/release pairs are kept as they are.
//!
//! Single producer, single consumer, lock-free: the producer owns write_pos and reads read_pos, the consumer owns
//! read_pos and reads write_pos. The release on the producer's write_pos publishes the samples written before it.
//!
//! The samples live in memory the PRODUCER's library owns (`data`, capacity * channels f32, interleaved). Every
//! access to them is through a raw pointer, inside the one `unsafe` of each function below, under the contract the
//! Zig states: the address names a live ring (checked by `valid` at every entry, and by the caller's checks before),
//! and its owner poisons `magic` before it frees it.

use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};

/// "SNRG"
pub const MAGIC: u32 = 0x534E_5247;
/// 2 added `rate`
pub const VERSION: u32 = 2;

/// The ring header, laid out as soundring.zig's `extern struct Ring`.
#[repr(C, align(64))]
pub struct Ring {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub channels: u32,
    /// frames; always a power of two, so the wrap is a mask
    pub capacity: u32,
    /// THE RING CARRIES ITS OWN SAMPLE RATE: the device is opened for it (the double-speed defect)
    pub rate: u32,
    _pad_first: [u8; 44],

    // ---- the producer's line
    /// monotonic frame counter, never wraps
    pub write_pos: AtomicU64,
    pub frames_written: AtomicU64,
    _producer_pad: [u8; 48],

    // ---- the consumer's line
    /// monotonic frame counter, never wraps
    pub read_pos: AtomicU64,
    pub frames_read: AtomicU64,
    /// FRAMES the consumer could not supply (or, capturing, could not accept)
    pub underruns: AtomicU64,
    /// how many separate calls went short
    pub underrun_events: AtomicU64,
    _consumer_pad: [u8; 32],

    // ---- shared, written once at setup
    pub running: AtomicU32,
    /// interleaved, capacity * channels (an atomic pointer has the layout of the Zig `[*]f32`)
    pub data: AtomicPtr<f32>,
}

// The Zig layout, field by field: a Rust ring and a Zig ring must be the same bytes.
const _: () = {
    assert!(std::mem::offset_of!(Ring, magic) == 0);
    assert!(std::mem::offset_of!(Ring, version) == 4);
    assert!(std::mem::offset_of!(Ring, channels) == 8);
    assert!(std::mem::offset_of!(Ring, capacity) == 12);
    assert!(std::mem::offset_of!(Ring, rate) == 16);
    assert!(std::mem::offset_of!(Ring, write_pos) == 64);
    assert!(std::mem::offset_of!(Ring, frames_written) == 72);
    assert!(std::mem::offset_of!(Ring, read_pos) == 128);
    assert!(std::mem::offset_of!(Ring, frames_read) == 136);
    assert!(std::mem::offset_of!(Ring, underruns) == 144);
    assert!(std::mem::offset_of!(Ring, underrun_events) == 152);
    assert!(std::mem::offset_of!(Ring, running) == 192);
    assert!(std::mem::offset_of!(Ring, data) == 200);
    assert!(std::mem::size_of::<Ring>() == 256);
    assert!(std::mem::align_of::<Ring>() == 64);
};

impl Ring {
    /// A fresh header over `data` (capacity * channels samples), as the Zig producers fill one.
    pub fn new(channels: u32, capacity: u32, rate: u32, data: *mut f32) -> Ring {
        Ring {
            magic: AtomicU32::new(MAGIC),
            version: AtomicU32::new(VERSION),
            channels,
            capacity,
            rate,
            _pad_first: [0; 44],
            write_pos: AtomicU64::new(0),
            frames_written: AtomicU64::new(0),
            _producer_pad: [0; 48],
            read_pos: AtomicU64::new(0),
            frames_read: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            underrun_events: AtomicU64::new(0),
            _consumer_pad: [0; 32],
            running: AtomicU32::new(1),
            data: AtomicPtr::new(data),
        }
    }

    /// Frames the consumer can take right now.
    pub fn readable(&self) -> u64 {
        let w = self.write_pos.load(Ordering::Acquire);
        let r = self.read_pos.load(Ordering::Relaxed);
        w.wrapping_sub(r)
    }

    /// Frames the producer may write right now.
    pub fn writable(&self) -> u64 {
        let w = self.write_pos.load(Ordering::Relaxed);
        let r = self.read_pos.load(Ordering::Acquire);
        u64::from(self.capacity).wrapping_sub(w.wrapping_sub(r))
    }

    pub fn valid(&self) -> bool {
        self.magic.load(Ordering::Relaxed) == MAGIC && self.version.load(Ordering::Relaxed) == VERSION && self.capacity > 0
    }

    /// Poisons the header, so a consumer still holding the address reads an invalid ring (the owner's last act).
    pub fn poison(&self) {
        self.magic.store(0, Ordering::Relaxed);
    }

    fn slot(&self, pos: u64) -> usize {
        let mask = u64::from(self.capacity) - 1;
        usize::try_from(pos & mask).unwrap_or(0)
    }

    /// PRODUCER ONLY. Copies `frames` of PLANAR source into the ring, interleaving on the way in (a missing plane is
    /// silence). Answers the frames written (0 when full). Never blocks.
    pub fn push_planar(&self, planes: &[&[f32]], frames: usize) -> usize {
        let room = usize::try_from(self.writable()).unwrap_or(usize::MAX);
        let n = frames.min(room);
        if n == 0 {
            return 0;
        }
        let nch = usize::try_from(self.channels).unwrap_or(0);
        let w = self.write_pos.load(Ordering::Relaxed);
        for i in 0..n {
            let base = self.slot(w.wrapping_add(u64::try_from(i).unwrap_or(0))) * nch;
            for ch in 0..nch {
                let v = planes.get(ch).and_then(|p| p.get(i)).copied().unwrap_or(0.0);
                // SAFETY: base + ch < capacity * channels (slot < capacity, ch < channels), the extent of `data` the
                // ring's owner allocated; the producer alone writes the slots between read_pos and read_pos + capacity
                // that the consumer has not been handed yet.
                unsafe { self.data.load(Ordering::Relaxed).add(base + ch).write(v) };
            }
        }
        let n64 = u64::try_from(n).unwrap_or(0);
        self.frames_written.fetch_add(n64, Ordering::Relaxed);
        // RELEASE: everything written above is visible before the new write_pos is
        self.write_pos.store(w.wrapping_add(n64), Ordering::Release);
        n
    }

    /// CONSUMER ONLY -- inside the audio callback: no allocation, no lock. Fills `out` (interleaved, `frames` frames
    /// of this ring's channels, or fewer samples) from the ring; a short read is filled with SILENCE and COUNTED.
    /// An invalid ring answers 0 and silence. Answers the frames read.
    pub fn pop_interleaved(&self, out: &mut [f32], frames: usize) -> usize {
        if !self.valid() {
            out.fill(0.0);
            return 0;
        }
        let nch = usize::try_from(self.channels).unwrap_or(0);
        // the frames `out` can hold, as the Zig's caller sizes it
        let frames = if nch == 0 { 0 } else { frames.min(out.len() / nch) };
        let avail = usize::try_from(self.readable()).unwrap_or(usize::MAX);
        let n = frames.min(avail);
        let r = self.read_pos.load(Ordering::Relaxed);
        for i in 0..n {
            let base = self.slot(r.wrapping_add(u64::try_from(i).unwrap_or(0))) * nch;
            for ch in 0..nch {
                // SAFETY: base + ch < capacity * channels; the acquire load in `readable` made the producer's writes
                // to the slots before write_pos visible, and the producer does not touch them until read_pos passes.
                out[i * nch + ch] = unsafe { self.data.load(Ordering::Relaxed).add(base + ch).read() };
            }
        }
        if n < frames {
            out[n * nch..frames * nch].fill(0.0);
            self.underruns.fetch_add(u64::try_from(frames - n).unwrap_or(0), Ordering::Relaxed);
            self.underrun_events.fetch_add(1, Ordering::Relaxed);
        }
        let n64 = u64::try_from(n).unwrap_or(0);
        self.frames_read.fetch_add(n64, Ordering::Relaxed);
        self.read_pos.store(r.wrapping_add(n64), Ordering::Release);
        n
    }

    /// PRODUCER, from a CAPTURE callback: copies interleaved frames in. Frames the ring has no room for are DROPPED
    /// and COUNTED (overrun), never written over unread audio. Answers the frames written.
    pub fn push_interleaved(&self, src: &[f32], frames: usize) -> usize {
        if !self.valid() {
            return 0;
        }
        let nch = usize::try_from(self.channels).unwrap_or(0);
        let frames = if nch == 0 { 0 } else { frames.min(src.len() / nch) };
        let room = usize::try_from(self.writable()).unwrap_or(usize::MAX);
        let n = frames.min(room);
        let w = self.write_pos.load(Ordering::Relaxed);
        for i in 0..n {
            let base = self.slot(w.wrapping_add(u64::try_from(i).unwrap_or(0))) * nch;
            for ch in 0..nch {
                // SAFETY: as in push_planar.
                unsafe { self.data.load(Ordering::Relaxed).add(base + ch).write(src[i * nch + ch]) };
            }
        }
        if n < frames {
            self.underruns.fetch_add(u64::try_from(frames - n).unwrap_or(0), Ordering::Relaxed);
            self.underrun_events.fetch_add(1, Ordering::Relaxed);
        }
        let n64 = u64::try_from(n).unwrap_or(0);
        self.frames_written.fetch_add(n64, Ordering::Relaxed);
        self.write_pos.store(w.wrapping_add(n64), Ordering::Release);
        n
    }
}

/// Capacity is a power of two: the wrap is then a mask.
pub fn round_up_pow2(n: usize) -> usize {
    let mut m: usize = 1;
    while m < n {
        m <<= 1;
    }
    m
}

/// A ring and the samples it points at, owned together by the producer's library (a stream or a recorder). The
/// header is boxed so its address -- what crosses to the device tier -- never moves.
pub struct OwnedRing {
    pub header: Box<Ring>,
    _samples: Vec<f32>,
}

impl OwnedRing {
    /// A ring of `capacity` frames (a power of two) of `channels` channels at `rate`, its samples zeroed; None when
    /// the samples cannot be allocated (the Zig's allocator answers OutOfMemory there).
    pub fn new(channels: u32, capacity: u32, rate: u32) -> Option<OwnedRing> {
        let len = usize::try_from(capacity).ok()?.checked_mul(usize::try_from(channels).ok()?)?;
        let mut samples: Vec<f32> = Vec::new();
        samples.try_reserve_exact(len).ok()?;
        samples.resize(len, 0.0);
        let header = Box::new(Ring::new(channels, capacity, rate, samples.as_mut_ptr()));
        Some(OwnedRing { header, _samples: samples })
    }

    /// The header's address, the number the device tier is handed.
    pub fn address(&self) -> usize {
        std::ptr::from_ref::<Ring>(&*self.header).expose_provenance()
    }
}

impl Drop for OwnedRing {
    /// Poison before freeing, as the Zig does: a consumer still holding the address then reads an invalid ring.
    fn drop(&mut self) {
        self.header.poison();
    }
}
