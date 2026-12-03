//! The real-time tier's producer side, ported from engine/src/soundgraph.zig (SN3): a stream is a graph, a ring
//! (`crate::ring`, the layout stz_audiodev reads, Zig's or Rust's) and a thread that keeps one feeding the other. The
//! device callback only drains the ring; this thread does the work and has no deadline.
//!
//! The producer renders whenever the ring has room for a block and sleeps 1 ms when it has not (a full ring is the
//! healthy state). It renders through the graph TABLE by id, block by block, as the Zig's producer does, so a graph
//! freed under a running stream stops it at the next block, counted stale. A stream holds its ring by a counted
//! reference: stopping joins the producer, then the last reference poisons the ring's magic and frees it -- a
//! consumer still holding the address then reads an invalid ring and answers silence.
//!
//! At most 16 streams at once, as the Zig refuses a seventeenth.

use super::graph::{self, CTR_STALE_HITS, GraphRef, OK, STALE, count_alloc, gstate, refuse, set_err};
use crate::buffers::{make_id, next_generation, split_id};
use crate::ring::OwnedRing;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const MAX_STREAMS: usize = 16;
/// sound.streams.live
pub const CTR_STREAMS_LIVE: usize = 0;
/// sound.producer.blocks
pub const CTR_PRODUCER_BLOCKS: usize = 1;
/// sound.producer.stalls -- the ring was full
pub const CTR_PRODUCER_STALLS: usize = 2;

pub struct StreamSlot {
    pub generation: u32,
    pub live: bool,
    pub ring: Option<Arc<OwnedRing>>,
    running: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

static STREAMS: Mutex<Vec<StreamSlot>> = Mutex::new(Vec::new());

fn streams() -> MutexGuard<'static, Vec<StreamSlot>> {
    STREAMS.lock().unwrap_or_else(|p| p.into_inner())
}

/// The ring of the live stream an id names, or None; a dead slot or another generation is counted stale (in the
/// graph counters, as the Zig's streamSlotOf counts it).
pub fn ring_of(id: i64) -> Option<Arc<OwnedRing>> {
    let (s, generation) = split_id(id)?;
    let found = {
        let t = streams();
        if s >= t.len() {
            return None;
        }
        if t[s].live && t[s].generation == generation { t[s].ring.clone() } else { None }
    };
    if found.is_none() {
        gstate().counters[CTR_STALE_HITS] += 1.0;
    }
    found
}

/// Renders one block of the graph `graph_id` names and pushes its output into the ring, under the graph's lock; false
/// when the graph is stale or not prepared (the producer stops, as the Zig's does when renderBlock refuses).
fn render_and_push(graph_id: i64, ring: &OwnedRing) -> bool {
    let Some(gr) = graph::graph_of(graph_id) else {
        return false;
    };
    let mut g = graph::lock(&gr);
    if !g.prepared {
        drop(g);
        refuse("renderBlock: prepare the graph first");
        return false;
    }
    g.render();
    let nch = usize::try_from(g.channels).unwrap_or(0);
    let blk = g.block;
    let off = g.nodes[usize::try_from(g.output).unwrap_or(0)].out_off;
    let mut planes: [&[f32]; 8] = [&[]; 8];
    for (ch, plane) in planes.iter_mut().enumerate().take(nch) {
        *plane = g.chan(off, ch);
    }
    ring.header.push_planar(&planes[..nch], blk);
    drop(g);
    let mut st = gstate();
    st.counters[graph::CTR_BLOCKS_RENDERED] += 1.0;
    st.counters[graph::CTR_FRAMES_RENDERED] += crate::num::f64_of_usize(blk);
    st.sn3[CTR_PRODUCER_BLOCKS] += 1.0;
    true
}

/// The producer: renders while there is room, yields while there is not.
fn producer(graph_id: i64, block: usize, ring: Arc<OwnedRing>, running: Arc<AtomicBool>) {
    let blk = u64::try_from(block).unwrap_or(u64::MAX);
    while running.load(Ordering::Acquire) {
        if ring.header.writable() >= blk {
            if !render_and_push(graph_id, &ring) {
                break;
            }
        } else {
            gstate().sn3[CTR_PRODUCER_STALLS] += 1.0;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// streamStart: a fresh ring of at least two blocks (a power of two) fed by a producer thread; the stream's id, or 0.
pub fn stream_start(graph_id: i64, capacity_frames: usize) -> Result<i64, String> {
    let Some(gr): Option<GraphRef> = graph::graph_of(graph_id) else {
        return Ok(0);
    };
    let (prepared, channels, rate, block) = {
        let g = graph::lock(&gr);
        (g.prepared, g.channels, g.rate, g.block)
    };
    if !prepared {
        refuse("streamStart: prepare the graph first");
        return Ok(0);
    }
    // the Zig's roundUpPow2 stops the host past 2^63; a capacity past u32 is past any ring's header, and past every
    // allocation this machine could make
    let cap = capacity_frames.max(block.saturating_mul(2)).checked_next_power_of_two();
    let Some(cap) = cap else {
        return Err(String::from("streamStart: no power of two holds that capacity"));
    };
    let Some(ring) = u32::try_from(cap).ok().and_then(|c| OwnedRing::new(channels, c, rate)) else {
        set_err("out of memory allocating the ring buffer");
        return Ok(0);
    };
    let ring = Arc::new(ring);
    let mut t = streams();
    let slot = match t.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            if t.len() >= MAX_STREAMS {
                drop(t);
                refuse("streamStart: 16 streams are already live -- stop one first");
                return Ok(0);
            }
            t.push(StreamSlot { generation: 1, live: false, ring: None, running: None, thread: None });
            t.len() - 1
        }
    };
    let running = Arc::new(AtomicBool::new(true));
    let (r2, run2) = (Arc::clone(&ring), Arc::clone(&running));
    let spawned = std::thread::Builder::new()
        .name(String::from("stz_sound producer"))
        .spawn(move || producer(graph_id, block, r2, run2));
    let Ok(handle) = spawned else {
        drop(t);
        set_err("could not spawn the producer thread");
        return Ok(0);
    };
    let generation = t[slot].generation;
    t[slot] = StreamSlot { generation, live: true, ring: Some(ring), running: Some(running), thread: Some(handle) };
    drop(t);
    count_alloc(2);
    gstate().sn3[CTR_STREAMS_LIVE] += 1.0;
    Ok(make_id(slot, generation))
}

/// streamStop: the producer stopped and joined, then the ring poisoned and freed; OK, or STALE.
pub fn stream_stop(id: i64) -> i32 {
    let Some((s, generation)) = split_id(id) else {
        return STALE;
    };
    let (thread, ring) = {
        let mut t = streams();
        if s >= t.len() {
            return STALE;
        }
        if !t[s].live || t[s].generation != generation {
            drop(t);
            gstate().counters[CTR_STALE_HITS] += 1.0;
            return STALE;
        }
        let sl = &mut t[s];
        if let Some(r) = sl.running.take() {
            r.store(false, Ordering::Release);
        }
        sl.live = false;
        sl.generation = next_generation(sl.generation);
        (sl.thread.take(), sl.ring.take())
    };
    if let Some(h) = thread {
        let _ = h.join();
    }
    // the last reference: OwnedRing's drop poisons the magic before the memory goes
    drop(ring);
    gstate().sn3[CTR_STREAMS_LIVE] -= 1.0;
    OK
}
