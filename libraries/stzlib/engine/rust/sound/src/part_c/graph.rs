//! The sound graph, ported from engine/src/soundgraph.zig (SN2, with SN3's control, SN6's retrigger and MU0 to MU3):
//! nodes in creation order (an input must already exist, so no cycle can be expressed), planar buses in one arena
//! built at Prepare, a render that does arithmetic and nothing else, and the timeline of placed notes.
//!
//! THE LOCKS. The Zig renders a graph lock-free from its producer thread while the Ring thread writes targets
//! atomically. Here each graph is one `Arc<Mutex<Graph>>`: a control call (a gain, a frequency, a rate, a trigger, a
//! note placed) takes the graph's lock for the time of a store, and the render takes it for one block -- the same
//! "seen at the top of the next block" the Zig's flags give, and no data race. The graph table holds the Arcs and is
//! never held while a graph is locked; the process-wide counters and lasterror (`GState`) are a leaf lock. A graph
//! freed while a stream renders it stays alive until that block ends, where the Zig's producer would read freed
//! memory; its id goes stale at once, and the stream's next block stops on it, as the Zig's does.
//!
//! A source node reads its buffer once per block, through the buffer table (`crate::buffers`, taken after the graph's
//! lock, never before), so a buffer freed while it plays answers silence and is counted stale, as the Zig's
//! per-sample reads are -- one count per lookup the Zig makes (frameCount and channelCount), not per sample, where the
//! buffer is live and nothing is counted anyway. A timeline note holds the buffer's samples (`buffers::View`) from
//! the moment it is placed: a buffer freed before its note plays out keeps its samples alive, where the Zig's note
//! reads freed memory.
//!
//! THE ALLOCATION WITNESS. The Zig counts every call through the graph's allocator. Here the count is kept at the
//! graph's own allocation sites (a graph, a node list growing, a timeline, Prepare's arena, scratch and delay lines,
//! a stream's ring), which a render never reaches: the witness's one claim -- a render allocates nothing -- holds the
//! same; the totals are this port's own.

use super::dsp;
use crate::buffers::{View, make_id, next_generation, split_id, sound};
use crate::num::{f32_of, f64_of_u64, f64_of_usize, usize_trunc};
use std::sync::{Arc, Mutex, MutexGuard};
use stz_zmath::ZigMath;

pub const OK: i32 = 0;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;
pub const NOT_PREPARED: i32 = 7;
pub const ALREADY_PREPARED: i32 = 8;

/// sound.graphs.live (a gauge)
pub const CTR_GRAPHS_LIVE: usize = 0;
/// sound.graph.blocks
pub const CTR_BLOCKS_RENDERED: usize = 1;
/// sound.graph.frames
pub const CTR_FRAMES_RENDERED: usize = 2;
/// sound.graph.refusals
pub const CTR_REFUSALS: usize = 3;
/// sound.graph.stale.hits
pub const CTR_STALE_HITS: usize = 4;
pub const CTR_COUNT: usize = 5;

pub const KIND_OSC: u32 = 0;
pub const KIND_SOURCE: u32 = 1;
pub const KIND_GAIN: u32 = 2;
pub const KIND_MIX: u32 = 3;
pub const KIND_PAN: u32 = 4;
pub const KIND_FILTER: u32 = 5;
pub const KIND_DELAY: u32 = 6;
pub const KIND_ENVELOPE: u32 = 7;
pub const KIND_TIMELINE: u32 = 8;

pub const MAX_INPUTS: usize = 32;
pub const MAX_CHANNELS: u32 = 8;
pub const MAX_GRAPHS: usize = 64;

/// the timeline's note slots
pub const TL_SLOTS: usize = 512;
/// notes accepted
pub const TL_PLACED: usize = 0;
/// notes whose frame had already been rendered
pub const TL_LATE: usize = 1;
/// the worst lateness, in frames
pub const TL_LATE_MAX: usize = 2;
/// placements refused: no free slot
pub const TL_REFUSED: usize = 3;
/// notes that played out
pub const TL_RETIRED: usize = 4;
/// slots holding a note right now (read from the table)
pub const TL_ARMED: usize = 5;
/// notes withdrawn before they sounded
pub const TL_CANCELLED: usize = 6;
/// withdrawals refused: the note was already sounding
pub const TL_CANCEL_TOO_LATE: usize = 7;

// ---------------------------------------------------------------- the process-wide state

/// soundgraph.zig's file-level counters, lasterror, the stream counters and the allocation witness.
pub struct GState {
    pub counters: [f64; CTR_COUNT],
    pub last_error: Vec<u8>,
    /// streams live, producer blocks, producer stalls
    pub sn3: [f64; 3],
    pub alloc_calls: u64,
}

static GSTATE: Mutex<GState> =
    Mutex::new(GState { counters: [0.0; CTR_COUNT], last_error: Vec::new(), sn3: [0.0; 3], alloc_calls: 0 });

/// The leaf lock: nothing else is taken while it is held.
pub fn gstate() -> MutexGuard<'static, GState> {
    GSTATE.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn set_err(msg: &str) {
    gstate().last_error = msg.as_bytes().to_vec();
}

/// A counted refusal with its reason.
pub fn refuse(msg: &str) {
    let mut s = gstate();
    s.counters[CTR_REFUSALS] += 1.0;
    s.last_error = msg.as_bytes().to_vec();
}

/// An allocation of the graph's, for the witness.
pub fn count_alloc(n: u64) {
    gstate().alloc_calls += n;
}

// ---------------------------------------------------------------- nodes

/// One placed note.
#[derive(Clone)]
pub struct TlSlot {
    /// 0 free, 1 armed
    pub state: u32,
    /// the frame asked for
    pub frame: u64,
    /// the frame it actually starts, set when the render first sees it
    pub start: u64,
    pub tag: u32,
    pub cancel: u32,
    pub view: Option<View>,
    pub frames: usize,
    pub channels: u32,
    pub gain: f32,
    /// placement order: the tie-break when two notes start on one frame
    pub seq: u64,
    pub seen: bool,
}

impl TlSlot {
    fn free() -> TlSlot {
        TlSlot { state: 0, frame: 0, start: 0, tag: 0, cancel: 0, view: None, frames: 0, channels: 1, gain: 1.0, seq: 0, seen: false }
    }
}

pub struct Timeline {
    pub slots: Vec<TlSlot>,
    /// frames rendered
    pub clock: u64,
    /// the counters TL_*; index TL_ARMED is read from the table instead
    pub ctr: [u64; 8],
}

impl Timeline {
    pub fn new() -> Timeline {
        Timeline { slots: vec![TlSlot::free(); TL_SLOTS], clock: 0, ctr: [0; 8] }
    }

    /// Nothing scheduled, the clock at 0 (the counters stay).
    fn clear(&mut self) {
        for sl in &mut self.slots {
            sl.state = 0;
            sl.view = None;
        }
        self.clock = 0;
    }
}

pub struct Node {
    pub kind: u32,
    pub inputs: [u32; MAX_INPUTS],
    pub n_inputs: u32,

    // OSC
    pub waveform: u32,
    pub hz: f64,
    pub amp: f64,
    pub phase: f64,

    // SOURCE
    pub buffer_id: i64,
    pub pos: usize,
    pub looped: bool,
    /// -1: never set (the integer path)
    pub rate_target: f64,
    /// the fractional read position; -1 seeds it from pos
    pub pos_f: f64,

    // GAIN, PAN
    pub gain: f64,
    pub pan: f64,
    pub gain_target: f32,
    pub gain_now: f32,
    pub gain_ramp_frames: u32,
    pub gain_step: f32,
    pub gain_seen: f32,

    // OSC control (MU0)
    pub freq_target: f64,
    pub freq_now: f64,
    pub freq_ramp_frames: u32,
    pub freq_step: f64,
    pub freq_seen: f64,

    // SN6
    pub trigger_req: u32,

    // MU2
    pub tl: Option<Box<Timeline>>,

    // FILTER
    pub f_kind: u32,
    pub freq: f64,
    pub q: f64,
    pub bq: dsp::Biquad,
    pub x1: [f64; 8],
    pub x2: [f64; 8],
    pub y1: [f64; 8],
    pub y2: [f64; 8],

    // DELAY
    pub delay_frames: usize,
    pub feedback: f64,
    pub wet: f64,
    /// channels * delay_frames, planar; allocated at Prepare
    pub line: Vec<f32>,
    pub line_pos: usize,

    // ENVELOPE
    pub a_frames: usize,
    pub d_frames: usize,
    pub sustain: f64,
    pub r_frames: usize,
    pub gate_frames: usize,
    pub env_pos: usize,
    pub start_frames: usize,

    /// the offset of this node's bus in the arena
    pub out_off: usize,
}

impl Node {
    /// A node of `kind` with the Zig's defaults.
    pub fn of(kind: u32) -> Node {
        Node {
            kind,
            inputs: [0; MAX_INPUTS],
            n_inputs: 0,
            waveform: 0,
            hz: 440.0,
            amp: 1.0,
            phase: 0.0,
            buffer_id: 0,
            pos: 0,
            looped: false,
            rate_target: -1.0,
            pos_f: -1.0,
            gain: 1.0,
            pan: 0.5,
            gain_target: 1.0,
            gain_now: 1.0,
            gain_ramp_frames: 0,
            gain_step: 0.0,
            gain_seen: 1.0,
            freq_target: -1.0,
            freq_now: -1.0,
            freq_ramp_frames: 0,
            freq_step: 0.0,
            freq_seen: -1.0,
            trigger_req: 0,
            tl: None,
            f_kind: 0,
            freq: 1000.0,
            q: 0.707,
            bq: dsp::Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 },
            x1: [0.0; 8],
            x2: [0.0; 8],
            y1: [0.0; 8],
            y2: [0.0; 8],
            delay_frames: 0,
            feedback: 0.0,
            wet: 0.5,
            line: Vec::new(),
            line_pos: 0,
            a_frames: 0,
            d_frames: 0,
            sustain: 1.0,
            r_frames: 0,
            gate_frames: usize::MAX,
            env_pos: 0,
            start_frames: 0,
            out_off: 0,
        }
    }

    /// A node of `kind` reading `input`.
    pub fn with_input(kind: u32, input: i64) -> Node {
        let mut n = Node::of(kind);
        n.inputs[0] = u32::try_from(input).unwrap_or(0);
        n.n_inputs = 1;
        n
    }

    fn envelope(&self) -> dsp::Envelope {
        dsp::Envelope {
            a_frames: self.a_frames,
            d_frames: self.d_frames,
            sustain: self.sustain,
            r_frames: self.r_frames,
            gate_frames: self.gate_frames,
            start_frames: self.start_frames,
        }
    }

    /// Back to the beginning: the oscillator's phase, the source's position, the envelope, the filter and delay state,
    /// the timeline.
    fn reset(&mut self) {
        self.phase = 0.0;
        self.pos = 0;
        self.pos_f = -1.0;
        self.env_pos = 0;
        self.line_pos = 0;
        self.x1 = [0.0; 8];
        self.x2 = [0.0; 8];
        self.y1 = [0.0; 8];
        self.y2 = [0.0; 8];
        self.line.fill(0.0);
        if let Some(t) = self.tl.as_mut() {
            t.clear();
        }
    }
}

// ---------------------------------------------------------------- the graph

pub struct Graph {
    pub nodes: Vec<Node>,
    pub channels: u32,
    pub rate: u32,
    pub block: usize,
    /// node index, -1 = none set
    pub output: i64,
    /// ONE allocation: nodes * channels * block
    pub bus: Vec<f32>,
    /// the interleave scratch Prepare allocates, as the Zig's does
    pub inter: Vec<f32>,
    pub prepared: bool,
}

pub type GraphRef = Arc<Mutex<Graph>>;

/// A graph's lock, taken back when poisoned.
pub fn lock(g: &GraphRef) -> MutexGuard<'_, Graph> {
    g.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct Slot {
    pub generation: u32,
    pub live: bool,
    pub graph: Option<GraphRef>,
}

static GRAPHS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());

pub fn graphs() -> MutexGuard<'static, Vec<Slot>> {
    GRAPHS.lock().unwrap_or_else(|p| p.into_inner())
}

/// The live graph an id names, or None; a dead slot or another generation is counted stale. The table's lock is
/// released before the caller locks the graph.
pub fn graph_of(id: i64) -> Option<GraphRef> {
    let (s, generation) = split_id(id)?;
    let found = {
        let t = graphs();
        if s >= t.len() {
            return None;
        }
        if t[s].live && t[s].generation == generation { t[s].graph.clone() } else { None }
    };
    if found.is_none() {
        gstate().counters[CTR_STALE_HITS] += 1.0;
    }
    found
}

/// graphNew: a graph of channels 1..8, rate above 0, block 1..2^20; its id or 0.
pub fn graph_new(channels: u32, rate: u32, block: usize) -> i64 {
    if channels == 0 || channels > MAX_CHANNELS || rate == 0 || block == 0 || block > 1 << 20 {
        refuse("graphNew: channels 1..8, rate > 0, block 1..1048576");
        return 0;
    }
    let g = Graph { nodes: Vec::new(), channels, rate, block, output: -1, bus: Vec::new(), inter: Vec::new(), prepared: false };
    let mut t = graphs();
    let slot = match t.iter().position(|sl| !sl.live) {
        Some(i) => i,
        None => {
            if t.len() >= MAX_GRAPHS {
                drop(t);
                refuse("graphNew: 64 graphs are already live -- free one first");
                return 0;
            }
            t.push(Slot { generation: 1, live: false, graph: None });
            t.len() - 1
        }
    };
    t[slot].live = true;
    t[slot].graph = Some(Arc::new(Mutex::new(g)));
    let id = make_id(slot, t[slot].generation);
    drop(t);
    let mut st = gstate();
    st.counters[CTR_GRAPHS_LIVE] += 1.0;
    st.alloc_calls += 1;
    id
}

/// graphFree: OK, or STALE.
pub fn graph_free(id: i64) -> i32 {
    let Some((s, generation)) = split_id(id) else {
        return STALE;
    };
    let mut t = graphs();
    if s >= t.len() {
        return STALE;
    }
    if !t[s].live || t[s].generation != generation {
        drop(t);
        gstate().counters[CTR_STALE_HITS] += 1.0;
        return STALE;
    }
    t[s].graph = None;
    t[s].live = false;
    t[s].generation = next_generation(t[s].generation);
    drop(t);
    gstate().counters[CTR_GRAPHS_LIVE] -= 1.0;
    OK
}

/// The live graphs, for the gauge.
pub fn live_graphs() -> usize {
    graphs().iter().filter(|s| s.live).count()
}

impl Graph {
    /// An input must already exist: creation order is a topological order.
    pub fn valid_input(&self, input: i64) -> bool {
        input >= 0 && input < i64::try_from(self.nodes.len()).unwrap_or(i64::MAX)
    }

    pub fn node_at(&mut self, node: i64) -> &mut Node {
        &mut self.nodes[usize::try_from(node).unwrap_or(0)]
    }

    /// addNode: refused after Prepare (the arena is sized for the nodes); the new node's index, or -1.
    pub fn add_node(&mut self, n: Node) -> i64 {
        if self.prepared {
            refuse("cannot add nodes after Prepare -- build the graph, then prepare it");
            return -1;
        }
        let before = self.nodes.capacity();
        if self.nodes.try_reserve(1).is_err() {
            set_err("out of memory adding a node");
            return -1;
        }
        self.nodes.push(n);
        if self.nodes.capacity() != before {
            count_alloc(1);
        }
        i64::try_from(self.nodes.len() - 1).unwrap_or(-1)
    }

    /// Prepare: validates, and allocates every buffer the render touches.
    pub fn prepare(&mut self) -> i32 {
        if self.prepared {
            refuse("prepare: already prepared");
            return ALREADY_PREPARED;
        }
        if self.nodes.is_empty() {
            refuse("prepare: the graph has no nodes");
            return BAD_ARG;
        }
        if self.output < 0 {
            refuse("prepare: no output node was set");
            return BAD_ARG;
        }
        let nch = usize::try_from(self.channels).unwrap_or(0);
        let per_node = nch * self.block;
        let Some(total) = self.nodes.len().checked_mul(per_node) else {
            set_err("out of memory allocating the node arena");
            return BAD_ARG;
        };
        let mut bus: Vec<f32> = Vec::new();
        if bus.try_reserve_exact(total).is_err() {
            set_err("out of memory allocating the node arena");
            return BAD_ARG;
        }
        bus.resize(total, 0.0);
        self.bus = bus;
        count_alloc(1);
        let mut inter: Vec<f32> = Vec::new();
        if inter.try_reserve_exact(per_node).is_err() {
            set_err("out of memory allocating the interleave scratch");
            return BAD_ARG;
        }
        inter.resize(per_node, 0.0);
        self.inter = inter;
        count_alloc(1);
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.out_off = i * per_node;
            if n.kind == KIND_DELAY {
                let len = nch.checked_mul(n.delay_frames);
                let mut line: Vec<f32> = Vec::new();
                if len.is_none_or(|l| line.try_reserve_exact(l).is_err()) {
                    set_err("out of memory allocating a delay line");
                    return BAD_ARG;
                }
                line.resize(len.unwrap_or(0), 0.0);
                n.line = line;
                n.line_pos = 0;
                count_alloc(1);
            }
        }
        self.prepared = true;
        OK
    }

    /// Rewind: every stateful node to the start, without reallocating.
    pub fn rewind(&mut self) -> i32 {
        if !self.prepared {
            refuse("rewind: prepare the graph first");
            return NOT_PREPARED;
        }
        self.bus.fill(0.0);
        for n in &mut self.nodes {
            n.reset();
        }
        OK
    }

    /// The node and everything feeding it, back to its beginning (a diamond may visit a node twice: harmless).
    fn reset_subtree(&mut self, idx: usize, depth: u32) {
        if depth > 64 {
            return;
        }
        self.nodes[idx].reset();
        let n = self.nodes[idx].n_inputs;
        for k in 0..usize::try_from(n).unwrap_or(0) {
            let input = usize::try_from(self.nodes[idx].inputs[k]).unwrap_or(0);
            self.reset_subtree(input, depth + 1);
        }
    }

    fn apply_triggers(&mut self) {
        for idx in 0..self.nodes.len() {
            if self.nodes[idx].trigger_req == 0 {
                continue;
            }
            self.nodes[idx].trigger_req = 0;
            self.reset_subtree(idx, 0);
        }
    }

    /// Channel `ch` of the bus of the node at offset `off`.
    pub fn chan(&self, off: usize, ch: usize) -> &[f32] {
        &self.bus[off + ch * self.block..off + (ch + 1) * self.block]
    }

    /// renderBlock: one block into every node's bus, in creation order. ALLOCATES NOTHING: every slice is in the
    /// arena Prepare built. The caller has checked `prepared` and counts the block.
    pub fn render(&mut self) {
        self.apply_triggers();
        let nch = usize::try_from(self.channels).unwrap_or(0);
        let blk = self.block;
        let per_node = nch * blk;
        let rate = self.rate;
        for i in 0..self.nodes.len() {
            let (before, rest) = self.bus.split_at_mut(i * per_node);
            let out = &mut rest[..per_node];
            let input_off = |k: usize, nodes: &[Node]| -> usize { usize::try_from(nodes[i].inputs[k]).unwrap_or(0) * per_node };
            let in0 = input_off(0, &self.nodes);
            let n = &mut self.nodes[i];
            match n.kind {
                KIND_OSC => render_osc(n, out, nch, blk, rate),
                KIND_SOURCE => render_source(n, out, nch, blk),
                KIND_GAIN => render_gain(n, &before[in0..in0 + per_node], out, nch, blk),
                KIND_MIX => {
                    out.fill(0.0);
                    for k in 0..usize::try_from(n.n_inputs).unwrap_or(0) {
                        let off = usize::try_from(n.inputs[k]).unwrap_or(0) * per_node;
                        for (d, x) in out.iter_mut().zip(&before[off..off + per_node]) {
                            *d += *x;
                        }
                    }
                }
                KIND_PAN => {
                    // constant power: a centred signal keeps its energy
                    let ang = n.pan * std::f64::consts::PI / 2.0;
                    let gl = f32_of(ang.zcos());
                    let gr = f32_of(ang.zsin());
                    let a0 = &before[in0..in0 + blk];
                    if nch >= 2 {
                        for (d, x) in out[..blk].iter_mut().zip(a0) {
                            *d = *x * gl;
                        }
                        for (d, x) in out[blk..2 * blk].iter_mut().zip(a0) {
                            *d = *x * gr;
                        }
                        out[2 * blk..].fill(0.0);
                    } else {
                        out[..blk].copy_from_slice(a0);
                    }
                }
                KIND_FILTER => {
                    for ch in 0..nch {
                        let a = &before[in0 + ch * blk..in0 + (ch + 1) * blk];
                        let o = &mut out[ch * blk..(ch + 1) * blk];
                        // Direct Form I in f64; the state carries across blocks
                        let (mut x1, mut x2, mut y1, mut y2) = (n.x1[ch], n.x2[ch], n.y1[ch], n.y2[ch]);
                        let bq = n.bq;
                        for (d, xs) in o.iter_mut().zip(a) {
                            let x = f64::from(*xs);
                            let y = bq.b0 * x + bq.b1 * x1 + bq.b2 * x2 - bq.a1 * y1 - bq.a2 * y2;
                            x2 = x1;
                            x1 = x;
                            y2 = y1;
                            y1 = y;
                            *d = f32_of(y);
                        }
                        n.x1[ch] = x1;
                        n.x2[ch] = x2;
                        n.y1[ch] = y1;
                        n.y2[ch] = y2;
                    }
                }
                KIND_DELAY => {
                    let dl = n.delay_frames;
                    let fb = f32_of(n.feedback);
                    let wet = f32_of(n.wet);
                    let dry = 1.0f32 - wet;
                    for ch in 0..nch {
                        let a = &before[in0 + ch * blk..in0 + (ch + 1) * blk];
                        let o = &mut out[ch * blk..(ch + 1) * blk];
                        let line = &mut n.line[ch * dl..(ch + 1) * dl];
                        let mut p = n.line_pos;
                        for (d, x) in o.iter_mut().zip(a) {
                            let echoed = line[p];
                            // feedback lives INSIDE the node: the graph stays acyclic
                            line[p] = *x + echoed * fb;
                            *d = *x * dry + echoed * wet;
                            p += 1;
                            if p == dl {
                                p = 0;
                            }
                        }
                        if ch + 1 == nch {
                            n.line_pos = p;
                        }
                    }
                }
                KIND_ENVELOPE => {
                    let env = n.envelope();
                    for ch in 0..nch {
                        let a = &before[in0 + ch * blk..in0 + (ch + 1) * blk];
                        let o = &mut out[ch * blk..(ch + 1) * blk];
                        let mut p = n.env_pos;
                        for (d, x) in o.iter_mut().zip(a) {
                            *d = f32_of(f64::from(*x) * dsp::env_at(&env, p));
                            p += 1;
                        }
                        if ch + 1 == nch {
                            n.env_pos = p;
                        }
                    }
                }
                KIND_TIMELINE => render_timeline(n, out, nch, blk),
                _ => {}
            }
        }
    }
}

fn render_osc(n: &mut Node, out: &mut [f32], nch: usize, blk: usize, rate: u32) {
    let ratef = f64::from(rate);
    let t_raw = n.freq_target;
    let ramp = n.freq_ramp_frames;
    if n.freq_now < 0.0 {
        // the first block: seed from the declaration
        n.freq_now = n.hz;
    }
    let target = if t_raw < 0.0 { n.freq_now } else { t_raw };
    if target != n.freq_seen {
        n.freq_seen = target;
        if ramp == 0 {
            n.freq_now = target;
            n.freq_step = 0.0;
        } else {
            n.freq_step = (target - n.freq_now) / f64::from(ramp);
        }
    }
    let mut fq = n.freq_now;
    let step = n.freq_step;
    let mut ph = n.phase;
    for o in out[..blk].iter_mut() {
        // the increment follows the CURRENT frequency, so the phase stays continuous through a ramp
        let inc = fq / ratef;
        *o = f32_of(n.amp * dsp::wave_at_bl(n.waveform, ph, inc));
        ph += inc;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        if fq != target {
            fq += step;
            if (step > 0.0 && fq > target) || (step < 0.0 && fq < target) {
                fq = target;
            }
        }
    }
    n.phase = ph;
    n.freq_now = fq;
    // an oscillator is mono; every other channel carries the same
    let (first, others) = out.split_at_mut(blk);
    for ch in 1..nch {
        others[(ch - 1) * blk..ch * blk].copy_from_slice(first);
    }
}

/// The buffer a source plays, looked up once per block as the Zig's frameCount and channelCount look it up: a stale
/// id is None, counted twice (once per lookup), as the Zig counts it.
fn source_view(id: i64) -> Option<View> {
    let mut st = sound();
    let v = st.view(id);
    if v.is_none() {
        st.slot_of(id);
    }
    v
}

fn render_source(n: &mut Node, out: &mut [f32], nch: usize, blk: usize) {
    let view = source_view(n.buffer_id);
    let (src_ch, src_frames) = view.as_ref().map_or((0, 0), |v| (usize::try_from(v.channels).unwrap_or(0), v.frames));
    let sample = |k: usize, c: usize| -> f64 { view.as_ref().map_or(0.0, |v| f64::from(v.data[k * src_ch + c])) };
    let ratio = n.rate_target;
    if ratio > 0.0 && ratio != 1.0 {
        // MU1: played at a rate, by linear interpolation between frames
        if n.pos_f < 0.0 {
            n.pos_f = f64_of_usize(n.pos);
        }
        let last = if src_frames >= 2 { f64_of_usize(src_frames - 1) } else { 0.0 };
        for ch in 0..nch {
            let use_ch = if src_ch == 0 { 0 } else { ch.min(src_ch - 1) };
            let mut p = n.pos_f;
            for o in out[ch * blk..(ch + 1) * blk].iter_mut() {
                if src_frames < 2 || p >= last {
                    if n.looped && src_frames >= 2 {
                        p = p.rem_euclid(last);
                    } else {
                        *o = 0.0;
                        p += ratio;
                        continue;
                    }
                }
                let fl = p.floor();
                let k0 = usize_trunc(fl).unwrap_or(0);
                let fr = p - fl;
                let a = sample(k0, use_ch);
                let b = sample(k0 + 1, use_ch);
                *o = f32_of(a + (b - a) * fr);
                p += ratio;
            }
        }
        let mut p2 = n.pos_f + ratio * f64_of_usize(blk);
        if n.looped && src_frames >= 2 {
            p2 = p2.rem_euclid(last);
        }
        n.pos_f = p2;
        n.pos = usize_trunc(p2.floor().min(f64_of_usize(src_frames))).unwrap_or(0);
        return;
    }
    // back at rate 1 after a fractional stretch: resume at the frame
    if n.pos_f >= 0.0 {
        n.pos = usize_trunc(n.pos_f.floor()).unwrap_or(0);
        n.pos_f = -1.0;
    }
    for ch in 0..nch {
        let use_ch = if src_ch == 0 { 0 } else { ch.min(src_ch - 1) };
        let mut p = n.pos;
        for o in out[ch * blk..(ch + 1) * blk].iter_mut() {
            if p >= src_frames {
                if n.looped && src_frames > 0 {
                    p = 0;
                } else {
                    *o = 0.0;
                    continue;
                }
            }
            *o = f32_of(sample(p, use_ch));
            p += 1;
        }
    }
    // advance once, after every channel has read the same span
    let mut p2 = n.pos + blk;
    if n.looped && src_frames > 0 {
        p2 %= src_frames;
    }
    n.pos = p2;
}

fn render_gain(n: &mut Node, src: &[f32], out: &mut [f32], nch: usize, blk: usize) {
    let target = n.gain_target;
    let ramp = n.gain_ramp_frames;
    // a target not planned for yet: fix the step NOW, from where we are, once
    if target != n.gain_seen {
        n.gain_seen = target;
        if ramp == 0 {
            n.gain_now = target;
            n.gain_step = 0.0;
        } else {
            n.gain_step = (target - n.gain_now) / f32_of(f64::from(ramp));
        }
    }
    let from = n.gain_now;
    if from == target {
        for (d, x) in out.iter_mut().zip(src) {
            *d = *x * target;
        }
    } else if ramp == 0 {
        // instant: a step, and therefore a click
        for (d, x) in out.iter_mut().zip(src) {
            *d = *x * target;
        }
        n.gain_now = target;
    } else {
        // walk the PRE-COMPUTED step; every channel walks the same ramp
        let step = n.gain_step;
        for ch in 0..nch {
            let mut cur = from;
            for (d, x) in out[ch * blk..(ch + 1) * blk].iter_mut().zip(&src[ch * blk..(ch + 1) * blk]) {
                *d = *x * cur;
                cur += step;
                if (step > 0.0 && cur > target) || (step < 0.0 && cur < target) {
                    cur = target;
                }
            }
            if ch + 1 == nch {
                n.gain_now = cur;
            }
        }
    }
}

/// Start order: the frame, then the tag, then the placement order.
fn tl_before(x: &TlSlot, y: &TlSlot) -> bool {
    if x.start != y.start {
        return x.start < y.start;
    }
    if x.tag != y.tag {
        return x.tag < y.tag;
    }
    x.seq < y.seq
}

fn render_timeline(n: &mut Node, out: &mut [f32], nch: usize, blk: usize) {
    out.fill(0.0);
    let Some(t) = n.tl.as_mut() else {
        return;
    };
    let blk64 = u64::try_from(blk).unwrap_or(u64::MAX);
    let clock = t.clock;
    // pass 1: which notes sound in this block (and which arrived late)
    let mut act = [0u16; TL_SLOTS];
    let mut na: usize = 0;
    for si in 0..TL_SLOTS {
        let sl = &mut t.slots[si];
        if sl.state != 1 {
            continue;
        }
        // a withdrawal is honoured only if the note has not started; a sounding note plays out, counted
        if sl.cancel == 1 {
            let sounding = sl.seen && sl.start < clock;
            if !sounding {
                t.ctr[TL_CANCELLED] += 1;
                sl.state = 0;
                sl.view = None;
                continue;
            }
            t.ctr[TL_CANCEL_TOO_LATE] += 1;
            sl.cancel = 0;
        }
        if !sl.seen {
            sl.seen = true;
            sl.start = sl.frame;
            if sl.frame < clock {
                let late = clock - sl.frame;
                t.ctr[TL_LATE] += 1;
                t.ctr[TL_LATE_MAX] = t.ctr[TL_LATE_MAX].max(late);
                // shifted to the top of this block, never cut
                sl.start = clock;
            }
        }
        if sl.start >= clock + blk64 {
            continue;
        }
        act[na] = u16::try_from(si).unwrap_or(0);
        na += 1;
    }
    // pass 2: mix IN START ORDER, so live equals the offline mix to the bit
    for a in 1..na {
        let k = act[a];
        let mut b = a;
        while b > 0 && tl_before(&t.slots[usize::from(k)], &t.slots[usize::from(act[b - 1])]) {
            act[b] = act[b - 1];
            b -= 1;
        }
        act[b] = k;
    }
    for &si in &act[..na] {
        let sl = &mut t.slots[usize::from(si)];
        let off = usize::try_from(sl.start.saturating_sub(clock)).unwrap_or(0);
        let from = usize::try_from(clock + u64::try_from(off).unwrap_or(0) - sl.start).unwrap_or(0);
        let count = (blk - off).min(sl.frames - from);
        if let Some(v) = sl.view.as_ref() {
            let stride = usize::try_from(sl.channels).unwrap_or(1);
            for ch in 0..nch {
                let sc = if sl.channels == 1 { 0 } else { ch };
                let dst = &mut out[ch * blk + off..ch * blk + off + count];
                for (i, o) in dst.iter_mut().enumerate() {
                    *o += sl.gain * v.data[(from + i) * stride + sc];
                }
            }
        }
        if from + count >= sl.frames {
            t.ctr[TL_RETIRED] += 1;
            sl.state = 0;
            sl.view = None;
        }
    }
    t.clock = clock + blk64;
}

/// The timeline at `node` of graph `g`, or None.
pub fn timeline_mut(g: &mut Graph, node: i64) -> Option<&mut Timeline> {
    if !g.valid_input(node) {
        return None;
    }
    let n = g.node_at(node);
    if n.kind != KIND_TIMELINE {
        return None;
    }
    n.tl.as_deref_mut()
}

/// The double of a u64 counter.
pub fn f64_of_ctr(v: u64) -> f64 {
    f64_of_u64(v)
}
