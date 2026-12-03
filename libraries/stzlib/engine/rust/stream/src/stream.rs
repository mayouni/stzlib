//! Byte streams: 32 streams, numbered 0 to 31 by the caller, each a buffer of up to 65,536 bytes with a write cursor
//! and a read cursor. Writing appends at the write cursor; reading takes from the read cursor and moves it; peeking
//! reads without moving it; seeking moves it anywhere up to what was written.
//!
//! Ported from `engine/src/stream.zig` and `ring_bridge_stream.zig` at stzlib 9f08c4dec, function for function. The
//! Zig file-level `var streams` is one static `Mutex` here, taken back when poisoned. A stream's bytes are a `Vec`
//! whose length is Zig's `write_pos`, never longer than Zig's fixed buffer of 65,536 bytes, so every answer is the
//! Zig one. A stream number is chosen by the caller and is no handle.
//!
//! Every function answers -1 for a number past the table or a stream that is not open, as in Zig; `read` and `peek`
//! then answer the empty text, as the Zig bridge does for any count that is not above 0.

use std::sync::{Mutex, MutexGuard};

const MAX_STREAMS: usize = 32;
const STREAM_BUF_SIZE: usize = 65536;

struct Stream {
    /// the bytes written since the stream was opened or reset: its length is Zig's `write_pos`
    buf: Vec<u8>,
    read_pos: usize,
    active: bool,
}

impl Stream {
    const CLOSED: Stream = Stream { buf: Vec::new(), read_pos: 0, active: false };
}

static STREAMS: Mutex<[Stream; MAX_STREAMS]> = Mutex::new([const { Stream::CLOSED }; MAX_STREAMS]);

fn streams() -> MutexGuard<'static, [Stream; MAX_STREAMS]> {
    // each stream's cursors are plain numbers, whole after any panic, so a poisoned lock is taken back
    STREAMS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The stream numbered `id`, open or not; None past the table (Zig's `id >= MAX_STREAMS`).
fn any(s: &mut [Stream; MAX_STREAMS], id: u32) -> Option<&mut Stream> {
    usize::try_from(id).ok().and_then(|i| s.get_mut(i))
}

/// The open stream numbered `id`; None past the table or when it is not open.
fn open_one(s: &mut [Stream; MAX_STREAMS], id: u32) -> Option<&mut Stream> {
    any(s, id).filter(|st| st.active)
}

/// A count of bytes as the i32 Zig answers it (`@intCast`); never more than 65,536 here.
fn count(n: usize) -> i32 {
    i32::try_from(n).expect("a stream holds at most 65,536 bytes")
}

pub fn open(id: u32) -> i32 {
    let mut s = streams();
    match any(&mut s, id) {
        Some(st) => {
            *st = Stream { buf: Vec::new(), read_pos: 0, active: true };
            0
        }
        None => -1,
    }
}

/// Closes any stream of the table, open or not, as Zig does.
pub fn close(id: u32) -> i32 {
    let mut s = streams();
    match any(&mut s, id) {
        Some(st) => {
            st.active = false;
            0
        }
        None => -1,
    }
}

/// Appends `data` whole, or nothing and -2 when it does not fit in what is left of the 65,536 bytes.
pub fn write(id: u32, data: &[u8]) -> i32 {
    let mut s = streams();
    let Some(st) = open_one(&mut s, id) else { return -1 };
    let avail = STREAM_BUF_SIZE - st.buf.len();
    if data.len() > avail {
        return -2;
    }
    st.buf.extend_from_slice(data);
    count(data.len())
}

/// Up to `max` bytes from the read cursor, which moves past them.
pub fn read(id: u32, max: usize) -> Vec<u8> {
    let mut s = streams();
    let Some(st) = open_one(&mut s, id) else { return Vec::new() };
    // the bridge reads at most 65,536 bytes, which is a whole stream
    let n = (st.buf.len() - st.read_pos).min(max.min(STREAM_BUF_SIZE));
    let out = st.buf[st.read_pos..st.read_pos + n].to_vec();
    st.read_pos += n;
    out
}

pub fn available(id: u32) -> i32 {
    let mut s = streams();
    match open_one(&mut s, id) {
        Some(st) => count(st.buf.len() - st.read_pos),
        None => -1,
    }
}

/// Empties the stream: both cursors back to 0.
pub fn reset(id: u32) -> i32 {
    let mut s = streams();
    match open_one(&mut s, id) {
        Some(st) => {
            st.buf.clear();
            st.read_pos = 0;
            0
        }
        None => -1,
    }
}

/// Moves the read cursor to `pos`, from 0 to the bytes written; -2 past them.
pub fn seek(id: u32, pos: u32) -> i32 {
    let mut s = streams();
    let Some(st) = open_one(&mut s, id) else { return -1 };
    let Ok(p) = usize::try_from(pos) else { return -2 };
    if p > st.buf.len() {
        return -2;
    }
    st.read_pos = p;
    0
}

/// The bytes written since the stream was opened or reset (reading does not change it).
pub fn size(id: u32) -> i32 {
    let mut s = streams();
    match open_one(&mut s, id) {
        Some(st) => count(st.buf.len()),
        None => -1,
    }
}

pub fn is_open(id: u32) -> i32 {
    let mut s = streams();
    match any(&mut s, id) {
        Some(st) if st.active => 1,
        _ => 0,
    }
}

/// Up to `max` bytes from the read cursor, which stays where it is.
pub fn peek(id: u32, max: usize) -> Vec<u8> {
    let mut s = streams();
    let Some(st) = open_one(&mut s, id) else { return Vec::new() };
    let n = (st.buf.len() - st.read_pos).min(max.min(STREAM_BUF_SIZE));
    st.buf[st.read_pos..st.read_pos + n].to_vec()
}
