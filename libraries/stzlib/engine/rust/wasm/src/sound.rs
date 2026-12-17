//! The sound group's 31 exports, wired as stz_wasm_entry.zig wires soundwasm.zig, sounddsp.zig and soundinstr.zig
//! (stzlib 9f08c4dec): the graph a page builds and renders block by block for its AudioWorklet, the earcons, and the
//! twenty instruments.
//!
//! * THE ARITHMETIC IS NOT HERE. Every sample comes from stz_sounddsp -- the crate stz_sound.dll re-exports, so the
//!   browser and the native engine share one definition of what a sawtooth is, as the Zig compiles one sounddsp.zig
//!   and one soundinstr.zig into both: the waveforms, the biquad and the envelope (`part_c::dsp`), the earcons
//!   (`part_b::dsp`), the instruments and the pitch reader (`part_b::instr`).
//! * THE GRAPH is soundwasm.zig's own, ported here: the browser tier's fixed graph (48 nodes, 2 channels, a block of
//!   128 frames, a shared pool of two 125 ms delay lines), which no registered name reaches and which therefore has no
//!   twin in stz_sound (its part (c) says so). Its counted refusals, its retrigger flag consumed at the top of a
//!   block, and the one interleaved block a worklet reads at stz_snd_block_ptr are the Zig's.
//!
//! The Zig keeps the graph in static arrays, because a static array in stz.wasm is download size and it has no
//! allocator; this module has one, so the nodes and the delay lines are taken from it, once, at the first call, and the
//! module carries no image of them. The block the worklet reads is allocated once too and never moves.
//!
//! Differences from the Zig's column:
//! * a note, a note's frames or a pitch reading where the Zig's conversion has no defined value -- a rate past
//!   858,993,459 Hz, a hold whose frames pass u32 -- answers 0, as stz_sounddsp answers HostStop there;
//! * stz_snd_note writes into the page's two regions in place where both are aligned and apart, and through copies
//!   where not, written back scratch first: two regions that overlap end as the copies leave them.

use crate::mem;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use stz_sounddsp::num::{f32_of, usize_trunc};
use stz_sounddsp::part_b::dsp::{EARCON_COUNT, motif_frames, render_motif_range};
use stz_sounddsp::part_b::instr;
use stz_sounddsp::part_c::dsp::{
    Biquad, Envelope, FILTER_BANDPASS, WAVE_TRIANGLE, biquad_of, biquad_step, env_at, wave_at_bl,
};
use stz_zmath::ZigMath;

// ── soundwasm.zig: the bounds, all fixed ────────────────────────────────────

pub const MAX_NODES: usize = 48;
pub const MAX_INPUTS: usize = 16;
pub const MAX_CHANNELS: usize = 2;
/// exactly an AudioWorklet quantum
pub const MAX_BLOCK: usize = 128;
pub const MAX_DELAY_NODES: usize = 2;
/// 125 ms at 48k: an echo, not a reverb
pub const MAX_DELAY_FRAMES: usize = 6000;

pub const OK: i32 = 0;
pub const BAD_ARG: i32 = 1;
pub const FULL: i32 = 2;
// soundwasm.zig also names NOT_PREPARED (3), which no function of it answers: a render before prepare answers 0 frames

pub const KIND_OSC: u32 = 0;
pub const KIND_GAIN: u32 = 1;
pub const KIND_MIX: u32 = 2;
pub const KIND_PAN: u32 = 3;
pub const KIND_FILTER: u32 = 4;
pub const KIND_DELAY: u32 = 5;
pub const KIND_ENVELOPE: u32 = 6;

/// One node, with soundwasm.zig's field defaults.
struct Node {
    kind: u32,
    inputs: [u32; MAX_INPUTS],
    n_inputs: u32,
    // OSC
    waveform: u32,
    hz: f64,
    amp: f64,
    phase: f64,
    // GAIN / PAN
    gain: f64,
    pan: f64,
    // FILTER
    bq: Biquad,
    x1: [f64; MAX_CHANNELS],
    x2: [f64; MAX_CHANNELS],
    y1: [f64; MAX_CHANNELS],
    y2: [f64; MAX_CHANNELS],
    // DELAY: an index into the shared line pool, or -1 for "not a delay"
    delay_slot: i32,
    delay_frames: usize,
    feedback: f64,
    wet: f64,
    line_pos: usize,
    // ENVELOPE
    env: Envelope,
    env_pos: usize,
    // the retrigger flag, consumed at the top of a block
    trigger_req: u32,
    // this node's output for the current block, planar
    bus: [[f32; MAX_BLOCK]; MAX_CHANNELS],
}

impl Node {
    fn new(kind: u32) -> Node {
        Node {
            kind,
            inputs: [0; MAX_INPUTS],
            n_inputs: 0,
            waveform: 0,
            hz: 440.0,
            amp: 1.0,
            phase: 0.0,
            gain: 1.0,
            pan: 0.5,
            bq: Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 },
            x1: [0.0; MAX_CHANNELS],
            x2: [0.0; MAX_CHANNELS],
            y1: [0.0; MAX_CHANNELS],
            y2: [0.0; MAX_CHANNELS],
            delay_slot: -1,
            delay_frames: 0,
            feedback: 0.0,
            wet: 0.5,
            line_pos: 0,
            env: Envelope { a_frames: 0, d_frames: 0, sustain: 1.0, r_frames: 0, gate_frames: usize::MAX, start_frames: 0 },
            env_pos: 0,
            trigger_req: 0,
            bus: [[0.0; MAX_BLOCK]; MAX_CHANNELS],
        }
    }

    /// A node of `kind` reading `input`.
    fn reading(kind: u32, input: i32) -> Node {
        let mut n = Node::new(kind);
        n.inputs[0] = u32::try_from(input).unwrap_or(0);
        n.n_inputs = 1;
        n
    }
}

/// soundwasm.zig's file-level state.
struct Graph {
    nodes: Vec<Node>,
    /// the shared delay pool: [slot][channel][frame]
    delay_lines: Vec<f32>,
    n_delay_used: usize,
    out_node: usize,
    rate: u32,
    channels: u32,
    block: u32,
    prepared: bool,
    /// interleaved f32, what the worklet reads; allocated once, so its offset never changes
    out_block: Box<[f32; MAX_BLOCK * MAX_CHANNELS]>,
    ctr_refused: u32,
    ctr_blocks: u32,
}

static GRAPH: LazyLock<Mutex<Graph>> = LazyLock::new(|| {
    Mutex::new(Graph {
        nodes: Vec::with_capacity(MAX_NODES),
        delay_lines: vec![0.0; MAX_DELAY_NODES * MAX_CHANNELS * MAX_DELAY_FRAMES],
        n_delay_used: 0,
        out_node: 0,
        rate: 48000,
        channels: 2,
        block: 128,
        prepared: false,
        out_block: Box::new([0.0; MAX_BLOCK * MAX_CHANNELS]),
        ctr_refused: 0,
        ctr_blocks: 0,
    })
});

fn graph() -> MutexGuard<'static, Graph> {
    GRAPH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A u32 or a node number as an index (usize holds every u32 on every target this crate builds for).
fn idx(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The delay line of `slot`, channel `ch`, in the pool.
fn line(lines: &mut [f32], slot: usize, ch: usize) -> &mut [f32] {
    let at = (slot * MAX_CHANNELS + ch) * MAX_DELAY_FRAMES;
    &mut lines[at..at + MAX_DELAY_FRAMES]
}

/// @intFromFloat of a count of frames, as stz.wasm computes it on wasm32: cut toward zero, NaN and below 0 as 0, past
/// the size as the largest size.
fn frames_of(x: f64) -> usize {
    usize_trunc(x).unwrap_or(if x > 0.0 { usize::MAX } else { 0 })
}

/// Restart node `at` and everything upstream of it.
fn reset_subtree(nodes: &mut [Node], lines: &mut [f32], at: usize, depth: u32) {
    if depth > 32 {
        return;
    }
    let Some(n) = nodes.get_mut(at) else { return };
    n.phase = 0.0;
    n.env_pos = 0;
    n.line_pos = 0;
    n.x1 = [0.0; MAX_CHANNELS];
    n.x2 = [0.0; MAX_CHANNELS];
    n.y1 = [0.0; MAX_CHANNELS];
    n.y2 = [0.0; MAX_CHANNELS];
    if let Ok(sl) = usize::try_from(n.delay_slot) {
        for ch in 0..MAX_CHANNELS {
            line(lines, sl, ch).fill(0.0);
        }
    }
    let (inputs, count) = (n.inputs, idx(n.n_inputs));
    for &input in inputs.iter().take(count) {
        reset_subtree(nodes, lines, idx(input), depth + 1);
    }
}

impl Graph {
    fn refuse<T>(&mut self, answer: T) -> T {
        self.ctr_refused = self.ctr_refused.wrapping_add(1);
        answer
    }

    fn valid(&self, i: i32) -> bool {
        usize::try_from(i).is_ok_and(|u| u < self.nodes.len())
    }

    // ── building ────────────────────────────────────────────────────────────

    fn reset(&mut self, rate: u32, channels: u32, block: u32) -> i32 {
        if channels == 0 || idx(channels) > MAX_CHANNELS || block == 0 || idx(block) > MAX_BLOCK || rate == 0 {
            return self.refuse(BAD_ARG);
        }
        self.nodes.clear();
        self.n_delay_used = 0;
        self.out_node = 0;
        self.prepared = false;
        self.rate = rate;
        self.channels = channels;
        self.block = block;
        self.out_block.fill(0.0);
        OK
    }

    fn add_node(&mut self, n: Node) -> i32 {
        if self.nodes.len() >= MAX_NODES {
            return self.refuse(-1);
        }
        self.nodes.push(n);
        i32::try_from(self.nodes.len() - 1).unwrap_or(-1)
    }

    fn add_osc(&mut self, waveform: u32, hz: f64, amp: f64) -> i32 {
        if waveform > WAVE_TRIANGLE || hz <= 0.0 {
            return self.refuse(-1);
        }
        let mut n = Node::new(KIND_OSC);
        (n.waveform, n.hz, n.amp) = (waveform, hz, amp);
        self.add_node(n)
    }

    fn add_gain(&mut self, input: i32, gain: f64) -> i32 {
        if !self.valid(input) {
            return self.refuse(-1);
        }
        let mut n = Node::reading(KIND_GAIN, input);
        n.gain = gain;
        self.add_node(n)
    }

    fn mix_add(&mut self, mix: i32, input: i32) -> i32 {
        if !self.valid(mix) || !self.valid(input) || self.nodes[idx_i(mix)].kind != KIND_MIX {
            return self.refuse(BAD_ARG);
        }
        // ACYCLIC BY CONSTRUCTION: an input must already exist, so it has a lower index
        if input >= mix {
            return self.refuse(BAD_ARG);
        }
        if idx(self.nodes[idx_i(mix)].n_inputs) >= MAX_INPUTS {
            return self.refuse(FULL);
        }
        let n = &mut self.nodes[idx_i(mix)];
        n.inputs[idx(n.n_inputs)] = u32::try_from(input).unwrap_or(0);
        n.n_inputs += 1;
        OK
    }

    fn add_pan(&mut self, input: i32, pan: f64) -> i32 {
        if !self.valid(input) {
            return self.refuse(-1);
        }
        let mut n = Node::reading(KIND_PAN, input);
        n.pan = 0.0f64.max(1.0f64.min(pan));
        self.add_node(n)
    }

    fn add_filter(&mut self, input: i32, kind: u32, freq: f64, q: f64) -> i32 {
        if !self.valid(input) || kind > FILTER_BANDPASS || freq <= 0.0 || q <= 0.0 {
            return self.refuse(-1);
        }
        let mut n = Node::reading(KIND_FILTER, input);
        n.bq = biquad_of(kind, freq, q, self.rate);
        self.add_node(n)
    }

    fn add_delay(&mut self, input: i32, seconds: f64, feedback: f64, wet: f64) -> i32 {
        // feedback >= 1 grows without bound; that is an oscillator, not an effect
        if !self.valid(input) || seconds <= 0.0 || feedback >= 1.0 || feedback < 0.0 {
            return self.refuse(-1);
        }
        let frames = frames_of(seconds * f64::from(self.rate));
        if frames == 0 || frames > MAX_DELAY_FRAMES {
            return self.refuse(-1);
        }
        if self.n_delay_used >= MAX_DELAY_NODES {
            return self.refuse(-1);
        }
        let slot = self.n_delay_used;
        self.n_delay_used += 1;
        for ch in 0..MAX_CHANNELS {
            line(&mut self.delay_lines, slot, ch).fill(0.0);
        }
        let mut n = Node::reading(KIND_DELAY, input);
        n.delay_slot = i32::try_from(slot).unwrap_or(-1);
        n.delay_frames = frames;
        n.feedback = feedback;
        n.wet = 0.0f64.max(1.0f64.min(wet));
        self.add_node(n)
    }

    fn add_envelope(&mut self, input: i32, a: f64, d: f64, sus: f64, r: f64, gate: f64) -> i32 {
        if !self.valid(input) {
            return self.refuse(-1);
        }
        let fr = f64::from(self.rate);
        let mut n = Node::reading(KIND_ENVELOPE, input);
        n.env = Envelope {
            a_frames: frames_of(0.0f64.max(a) * fr),
            d_frames: frames_of(0.0f64.max(d) * fr),
            sustain: sus,
            r_frames: frames_of(0.0f64.max(r) * fr),
            gate_frames: if gate <= 0.0 { usize::MAX } else { frames_of(gate * fr) },
            start_frames: 0,
        };
        self.add_node(n)
    }

    fn set_output(&mut self, node: i32) -> i32 {
        if !self.valid(node) {
            return self.refuse(BAD_ARG);
        }
        self.out_node = idx_i(node);
        OK
    }

    fn prepare(&mut self) -> i32 {
        if self.nodes.is_empty() {
            return self.refuse(BAD_ARG);
        }
        self.prepared = true;
        OK
    }

    /// Restart this node and everything upstream of it: a FLAG, consumed at the top of the next block.
    fn trigger(&mut self, node: i32) -> i32 {
        if !self.valid(node) {
            return self.refuse(BAD_ARG);
        }
        self.nodes[idx_i(node)].trigger_req = 1;
        OK
    }

    // ── rendering ───────────────────────────────────────────────────────────

    /// Fill one block: the frames written, or 0 on refusal.
    fn render(&mut self) -> u32 {
        if !self.prepared {
            return self.refuse(0);
        }
        let blk = idx(self.block);
        let nch = idx(self.channels);
        let rate = f64::from(self.rate);
        let Graph { nodes, delay_lines, out_block, out_node, .. } = self;

        // retriggers first, before a single sample exists
        for t in 0..nodes.len() {
            if nodes[t].trigger_req != 0 {
                nodes[t].trigger_req = 0;
                reset_subtree(nodes, delay_lines, t, 0);
            }
        }

        for i in 0..nodes.len() {
            let (before, rest) = nodes.split_at_mut(i);
            let n = &mut rest[0];
            let first = before.get(idx(n.inputs[0]));
            match n.kind {
                KIND_OSC => {
                    let inc = n.hz / rate;
                    let mut ph = n.phase;
                    for f in 0..blk {
                        n.bus[0][f] = f32_of(n.amp * wave_at_bl(n.waveform, ph, inc));
                        ph += inc;
                        if ph >= 1.0 {
                            ph -= 1.0;
                        }
                    }
                    n.phase = ph;
                    // an oscillator is mono; every other channel carries the same
                    let mono = n.bus[0];
                    for ch in 1..nch {
                        n.bus[ch][..blk].copy_from_slice(&mono[..blk]);
                    }
                }
                KIND_GAIN => {
                    let Some(src) = first else { continue };
                    let g = f32_of(n.gain);
                    for ch in 0..nch {
                        for f in 0..blk {
                            n.bus[ch][f] = src.bus[ch][f] * g;
                        }
                    }
                }
                KIND_MIX => {
                    for ch in 0..nch {
                        n.bus[ch][..blk].fill(0.0);
                    }
                    for k in 0..idx(n.n_inputs) {
                        let Some(src) = before.get(idx(n.inputs[k])) else { continue };
                        for ch in 0..nch {
                            for f in 0..blk {
                                n.bus[ch][f] += src.bus[ch][f];
                            }
                        }
                    }
                }
                KIND_PAN => {
                    let Some(src) = first else { continue };
                    // constant-power: equal loudness across the sweep, which a linear pan does not give
                    let l = f32_of((n.pan * std::f64::consts::PI / 2.0).zcos());
                    let r = f32_of((n.pan * std::f64::consts::PI / 2.0).zsin());
                    for f in 0..blk {
                        let m = src.bus[0][f];
                        n.bus[0][f] = m * l;
                        if nch > 1 {
                            n.bus[1][f] = src.bus[1][f] * r;
                        }
                    }
                }
                KIND_FILTER => {
                    let Some(src) = first else { continue };
                    for ch in 0..nch {
                        for f in 0..blk {
                            let y = biquad_step(
                                n.bq,
                                f64::from(src.bus[ch][f]),
                                &mut n.x1[ch],
                                &mut n.x2[ch],
                                &mut n.y1[ch],
                                &mut n.y2[ch],
                            );
                            n.bus[ch][f] = f32_of(y);
                        }
                    }
                }
                KIND_DELAY => {
                    let Some(src) = first else { continue };
                    let wet = f32_of(n.wet);
                    let fb = f32_of(n.feedback);
                    let Ok(sl) = usize::try_from(n.delay_slot) else { continue };
                    for f in 0..blk {
                        let pos = (n.line_pos + f) % n.delay_frames;
                        for ch in 0..nch {
                            let l = line(delay_lines, sl, ch);
                            let echoed = l[pos];
                            let dry = src.bus[ch][f];
                            l[pos] = dry + echoed * fb;
                            n.bus[ch][f] = dry * (1.0 - wet) + echoed * wet;
                        }
                    }
                    n.line_pos = (n.line_pos + blk) % n.delay_frames;
                }
                KIND_ENVELOPE => {
                    let Some(src) = first else { continue };
                    for ch in 0..nch {
                        let mut p = n.env_pos;
                        for f in 0..blk {
                            n.bus[ch][f] = f32_of(f64::from(src.bus[ch][f]) * env_at(&n.env, p));
                            p += 1;
                        }
                        if ch + 1 == nch {
                            n.env_pos = p;
                        }
                    }
                }
                _ => {}
            }
        }

        // INTERLEAVE ONCE, at the sink: exactly the layout an AudioWorklet wants
        if let Some(src) = nodes.get(*out_node) {
            for f in 0..blk {
                for ch in 0..nch {
                    out_block[f * nch + ch] = src.bus[ch][f];
                }
            }
        }
        self.ctr_blocks = self.ctr_blocks.wrapping_add(1);
        self.block
    }

    /// One sample of the last rendered block (or earcon chunk): 0 outside the block.
    fn sample_at(&self, frame: u32, ch: u32) -> f64 {
        if frame >= self.block || ch >= self.channels {
            return 0.0;
        }
        f64::from(self.out_block[idx(frame) * idx(self.channels) + idx(ch)])
    }
}

/// A node number the caller has checked with `valid`, as an index.
fn idx_i(i: i32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

// ── the exports: the graph ──────────────────────────────────────────────────

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_reset(r: u32, ch: u32, blk: u32) -> i32 {
    graph().reset(r, ch, blk)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_osc(waveform: u32, hz: f64, amp: f64) -> i32 {
    graph().add_osc(waveform, hz, amp)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_gain(input: i32, gain: f64) -> i32 {
    graph().add_gain(input, gain)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_mix() -> i32 {
    graph().add_node(Node::new(KIND_MIX))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_mix_add(mix: i32, input: i32) -> i32 {
    graph().mix_add(mix, input)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_pan(input: i32, pan: f64) -> i32 {
    graph().add_pan(input, pan)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_filter(input: i32, kind: u32, freq: f64, q: f64) -> i32 {
    graph().add_filter(input, kind, freq, q)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_delay(input: i32, seconds: f64, feedback: f64, wet: f64) -> i32 {
    graph().add_delay(input, seconds, feedback, wet)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_envelope(input: i32, a: f64, d: f64, sus: f64, r: f64, gate: f64) -> i32 {
    graph().add_envelope(input, a, d, sus, r, gate)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_set_output(node: i32) -> i32 {
    graph().set_output(node)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_prepare() -> i32 {
    graph().prepare()
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_trigger(node: i32) -> i32 {
    graph().trigger(node)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_render() -> u32 {
    graph().render()
}

/// Where the worklet reads the block: interleaved f32, frames x channels.
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_block_ptr() -> u32 {
    mem::offset_of(graph().out_block.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_node_count() -> u32 {
    u32::try_from(graph().nodes.len()).unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_refusals() -> u32 {
    graph().ctr_refused
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_blocks_rendered() -> u32 {
    graph().ctr_blocks
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_sample_at(frame: u32, ch: u32) -> f64 {
    graph().sample_at(frame, ch)
}

// ── the exports: the earcons ────────────────────────────────────────────────

/// A slice of an earcon motif from frame `from` into the block the worklet reads, MONO: the frames written, 0 at the
/// end. It reuses that block, as the Zig does: a motif is stateless, so streaming it costs no memory.
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_chunk(value: u32, rate: u32, from: u32) -> u32 {
    if rate == 0 {
        return 0;
    }
    let mut g = graph();
    u32::try_from(render_motif_range(value, rate, idx(from), &mut g.out_block[..])).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_frames(value: u32, rate: u32) -> u32 {
    u32::try_from(motif_frames(value, rate)).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_count() -> u32 {
    EARCON_COUNT
}

// ── the exports: the instruments (MU6) ──────────────────────────────────────

fn spec(i: u32) -> Option<&'static instr::Spec> {
    instr::SPECS.get(idx(i))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_count() -> u32 {
    instr::count()
}

/// The name of instrument `i` (from 0) into [ptr, ptr + cap): its length, 0 for no such instrument.
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_name(i: u32, ptr: u32, cap: u32) -> u32 {
    let Some(s) = spec(i) else { return 0 };
    let n = s.name.len().min(idx(cap));
    mem::write_bytes(mem::at_mut(ptr), &s.name[..n]);
    u32::try_from(n).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_engine(i: u32) -> i32 {
    spec(i).map_or(-1, |s| i32::try_from(s.engine).unwrap_or(-1))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_lo(i: u32) -> f64 {
    spec(i).map_or(-1.0, |s| s.lo)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_hi(i: u32) -> f64 {
    spec(i).map_or(-1.0, |s| s.hi)
}

/// The frames a note of `hold` seconds occupies, tail included; 0 for no such instrument or a hold <= 0. Frames past
/// u32 (an infinite hold, or about 89,000 s at 48 kHz) answer u32's largest, as stz.wasm's conversion saturates there
/// (measured against the Zig's module: a hold of 1e9 and an infinite one both answer 4294967295).
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_note_frames(inst: u32, rate: u32, hold: f64) -> u32 {
    instr::note_frames(inst, rate, hold).map_or(u32::MAX, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_scratch_frames(rate: u32) -> u32 {
    u32::try_from(instr::scratch_frames(rate)).unwrap_or(0)
}

/// One note into the page's buffers (out_len and scr_len in f32s): the frames written, or 0 with the reason in
/// stz_snd_note_reason.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_snd_note(
    inst: u32,
    hz: f64,
    hz_end: f64,
    hold: f64,
    vel: f64,
    variant: u32,
    rate: u32,
    out_ptr: u32,
    out_len: u32,
    scr_ptr: u32,
    scr_len: u32,
) -> u32 {
    let (op, sp) = (mem::at_mut::<f32>(out_ptr), mem::at_mut::<f32>(scr_ptr));
    let (ol, sl) = (idx(out_len), idx(scr_len));
    // two views of the page's memory only when the regions are apart (two views of one byte may not exist at once)
    let apart = !mem::overlap(idx(out_ptr), ol.saturating_mul(4), idx(scr_ptr), sl.saturating_mul(4));
    let views = if apart { mem::f32s_mut(op, ol).zip(mem::f32s_mut(sp, sl)) } else { None };
    let r = match views {
        Some((out, scr)) => instr::render_note(inst, hz, hz_end, hold, vel, variant, rate, out, scr),
        None => {
            let (mut out, mut scr) = (mem::copy_f32s(op, ol), mem::copy_f32s(sp, sl));
            let r = instr::render_note(inst, hz, hz_end, hold, vel, variant, rate, &mut out, &mut scr);
            mem::write_f32s(sp, &scr);
            mem::write_f32s(op, &out);
            r
        }
    };
    r.ok().and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_note_reason() -> u32 {
    instr::state().last_reason
}

/// The fine pitch reader, for the browser guard to read a note back: Hz, or 0 when it cannot measure.
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_measure_hz(ptr: u32, len: u32, rate: u32, from: u32, guess: f64) -> f64 {
    let x = mem::f32s(mem::at(ptr), idx(len));
    instr::measure_hz(&x, rate, idx(from), guess).unwrap_or(0.0)
}

// soundwasm.zig's four test blocks at 9f08c4dec, each expectation as the Zig writes it; the graph is the process's,
// so the tests take turns.
#[cfg(test)]
mod tests {
    use super::*;
    use stz_sounddsp::part_c::dsp::WAVE_SINE;

    static TURN: Mutex<()> = Mutex::new(());

    fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn a_graph_with_no_allocator_renders_and_the_bus_is_interleaved() {
        let _t = turn();
        assert_eq!(OK, stz_snd_reset(48000, 2, 128));
        let osc = stz_snd_add_osc(WAVE_SINE, 12000.0, 1.0); // rate/4 -> 0, 1, 0, -1
        assert!(osc >= 0);
        assert_eq!(OK, stz_snd_set_output(osc));
        assert_eq!(OK, stz_snd_prepare());
        assert_eq!(128, stz_snd_render());
        // both channels carry the mono oscillator, and they interleave
        assert!(near(0.0, stz_snd_sample_at(0, 0), 1e-6));
        assert!(near(1.0, stz_snd_sample_at(1, 0), 1e-6));
        assert!(near(0.0, stz_snd_sample_at(2, 0), 1e-6));
        assert!(near(-1.0, stz_snd_sample_at(3, 0), 1e-6));
        assert!(near(stz_snd_sample_at(1, 0), stz_snd_sample_at(1, 1), 1e-9));
    }

    #[test]
    fn the_bounded_record_counts_its_refusals_rather_than_growing() {
        let _t = turn();
        stz_snd_reset(48000, 1, 128);
        let before = stz_snd_refusals();
        // past the cap
        for _ in 0..MAX_NODES + 4 {
            stz_snd_add_osc(WAVE_SINE, 440.0, 0.1);
        }
        assert_eq!(u32::try_from(MAX_NODES).ok(), Some(stz_snd_node_count()));
        assert!(stz_snd_refusals() > before);
        // and the negative sibling: a graph inside the cap refuses nothing
        stz_snd_reset(48000, 1, 128);
        let clean = stz_snd_refusals();
        stz_snd_add_osc(WAVE_SINE, 440.0, 0.5);
        assert_eq!(clean, stz_snd_refusals());
    }

    #[test]
    fn a_cycle_is_not_representable_and_bad_arguments_are_refused() {
        let _t = turn();
        stz_snd_reset(48000, 1, 128);
        let a = stz_snd_add_osc(WAVE_SINE, 440.0, 0.5);
        let mix = stz_snd_add_mix();
        assert_eq!(OK, stz_snd_mix_add(mix, a));
        // a mix cannot take itself or anything later than itself
        assert_eq!(BAD_ARG, stz_snd_mix_add(mix, mix));
        assert_eq!(BAD_ARG, stz_snd_mix_add(mix, 99));
        // feedback at or above 1 is an oscillator, not an effect
        assert!(stz_snd_add_delay(a, 0.01, 1.0, 0.5) < 0);
        assert!(stz_snd_add_delay(a, 0.01, 0.5, 0.5) >= 0);
        // a render before prepare is refused rather than producing noise
        stz_snd_reset(48000, 1, 128);
        let b = stz_snd_add_osc(WAVE_SINE, 440.0, 0.5);
        stz_snd_set_output(b);
        assert_eq!(0, stz_snd_render());
    }

    #[test]
    fn a_retrigger_restarts_a_voice_from_the_top_of_the_next_block() {
        let _t = turn();
        stz_snd_reset(48000, 1, 128);
        let osc = stz_snd_add_osc(WAVE_SINE, 1000.0, 1.0);
        let env = stz_snd_add_envelope(osc, 0.02, 0.0, 1.0, 0.0, 10.0); // 20 ms attack
        stz_snd_set_output(env);
        stz_snd_prepare();
        // climb the attack
        for _ in 0..16 {
            stz_snd_render();
        }
        let loud = (0..128).map(|f| stz_snd_sample_at(f, 0).abs()).fold(0.0, f64::max);
        assert!(loud > 0.8);
        // restart, and the next block starts at the BOTTOM of the attack
        assert_eq!(OK, stz_snd_trigger(env));
        stz_snd_render();
        let quiet = (0..16).map(|f| stz_snd_sample_at(f, 0).abs()).fold(0.0, f64::max);
        assert!(quiet < loud * 0.2);
    }

    #[test]
    fn the_instruments_and_earcons_are_stz_sounddsp_s() {
        let _t = turn();
        assert_eq!(20, stz_snd_inst_count());
        assert_eq!((stz_snd_inst_engine(20), stz_snd_inst_lo(20), stz_snd_inst_hi(20)), (-1, -1.0, -1.0));
        assert_eq!(stz_snd_inst_engine(0), i32::try_from(instr::SPECS[0].engine).unwrap_or(-2));
        assert_eq!((stz_snd_inst_lo(0), stz_snd_inst_hi(0)), (instr::SPECS[0].lo, instr::SPECS[0].hi));
        assert_eq!(5, stz_snd_earcon_count());
        let frames = stz_snd_earcon_frames(0, 48000);
        assert_eq!(Some(frames), u32::try_from(motif_frames(0, 48000)).ok());
        // streamed through the block: 256 frames a chunk, the motif's own samples, 0 past its end
        assert_eq!(256, stz_snd_earcon_chunk(0, 48000, 0));
        assert_eq!(0, stz_snd_earcon_chunk(0, 48000, frames));
        assert_eq!(0, stz_snd_earcon_chunk(0, 0, 0));
        // no instrument 20: 0 frames, the reason R_UNKNOWN
        assert_eq!(0, stz_snd_note(20, 440.0, 440.0, 0.5, 0.8, 0, 48000, 0, 0, 0, 0));
        assert_eq!(instr::R_UNKNOWN, stz_snd_note_reason());
        assert_eq!(0, stz_snd_note_frames(20, 48000, 0.5));
        assert!(stz_snd_note_frames(0, 48000, 0.5) > 0);
    }
}
