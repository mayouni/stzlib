//! SOUND-SPLIT-01 part (c): the graph, the stream and the timeline -- ported from engine/src/soundgraph.zig at
//! stzlib 9f08c4dec, with the faces of ring_bridge_sound.zig. 46 names.
//!
//! * `dsp` -- the waveforms, the biquad and the envelope the graph renders with (sounddsp.zig's first half);
//! * `graph` -- the graph table, the nodes, Prepare, the render, the timeline, the counters and lasterror;
//! * `stream` -- the stream table and the producer thread that feeds a ring;
//! * this file -- the 46 faces, translating the Ring side's 1-based nodes and frames as the bridge does.
//!
//! soundwasm.zig, the browser tier's render, is reached by no registered name: soundgraph.zig imports it for one test
//! (the two tiers render alike), so it has no Rust twin here.
//!
//! THE BRIDGE'S SEAM. A node is 1-based on the Ring side and 0 means "failed": an answered node is node + 1 (or 0), an
//! incoming one below 1 is the engine's -1. A timeline frame is 1-based too: below 1 is -1, which the engine refuses.
//! A tag below 0 is 0; a counter index below 0 is 0. A number the Zig converts with @intFromFloat and cannot hold (a
//! ramp in frames past u32, an envelope time past usize, a NaN where a time is wanted) stops the Zig's host; here the
//! call is refused, naming the function.

// the pure crate stz_sounddsp's part (c), re-exported under this path: stz.wasm reads the same file (RUSTPORT-WASM-01)
pub use stz_sounddsp::part_c::dsp;
pub mod graph;
pub mod stream;

use crate::num::{f32_of, f64_of_usize, usize_trunc};
use graph::{
    ALREADY_PREPARED, BAD_ARG, CTR_COUNT, CTR_GRAPHS_LIVE, KIND_DELAY, KIND_ENVELOPE, KIND_FILTER, KIND_GAIN,
    KIND_MIX, KIND_OSC, KIND_PAN, KIND_SOURCE, KIND_TIMELINE, MAX_INPUTS, NOT_PREPARED, Node, OK, STALE, TL_ARMED,
    TL_PLACED, TL_REFUSED, Timeline, count_alloc, graph_of, gstate, lock, refuse,
};

/// nodeIn: a Ring node (from 1) as the engine's (from 0); below 1 is -1, out of range for the engine.
fn node_in(v: i64) -> i64 {
    if v < 1 { -1 } else { v - 1 }
}

/// retNode: the engine's node as the Ring side's; -1 (refused) is 0.
fn ret_node(n: i64) -> i64 {
    if n < 0 { 0 } else { n + 1 }
}

/// A frame from 1 as the engine's frame, a double: below 1 is -1 (the engine refuses it).
fn frame_in(f1: f64) -> f64 {
    if f1 < 1.0 { -1.0 } else { f1 - 1.0 }
}

/// @intFromFloat of seconds * rate into usize; None where the Zig stops.
fn frames_of(seconds: f64, rate: u32) -> Option<usize> {
    usize_trunc(seconds * f64::from(rate))
}

/// The frames of a ramp in milliseconds, as setGain and setFrequency compute them; refused where the Zig stops.
fn ramp_frames(what: &str, ramp_ms: f64, rate: u32) -> Result<u32, String> {
    if ramp_ms <= 0.0 {
        return Ok(0);
    }
    usize_trunc(ramp_ms * f64::from(rate) / 1000.0)
        .and_then(|f| u32::try_from(f).ok())
        .ok_or_else(|| format!("{what}: a ramp of {ramp_ms} ms is no number of frames a u32 holds"))
}

/// @intFromFloat(@round(frame)) into u64; None where the Zig stops.
fn frame_u64(frame: f64) -> Option<u64> {
    usize_trunc(frame.round()).and_then(|f| u64::try_from(f).ok())
}

// ---------------------------------------------------------------- the graph (SN2)

/// graphnew(channels 1..8, rate, block 1..2^20) -> a graph, or 0 (refused, counted)
pub fn graph_new(channels: u32, rate: u32, block: usize) -> Result<i64, String> {
    Ok(graph::graph_new(channels, rate, block))
}

/// graphfree(graph) -> 0, or 2 (stale)
pub fn graph_free(id: i64) -> Result<i32, String> {
    Ok(graph::graph_free(id))
}

/// graphlasterror() -> the last graph refusal's words
pub fn graph_last_error() -> Result<Vec<u8>, String> {
    Ok(gstate().last_error.clone())
}

/// graphaddosc(graph, waveform 0..3, hz above 0, amplitude) -> a node from 1, or 0
pub fn graph_add_osc(id: i64, waveform: u32, hz: f64, amp: f64) -> Result<i64, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if waveform > dsp::WAVE_TRIANGLE || hz <= 0.0 {
        refuse("addOsc: waveform 0..3 and hz > 0");
        return Ok(0);
    }
    let mut n = Node::of(KIND_OSC);
    n.waveform = waveform;
    n.hz = hz;
    n.amp = amp;
    Ok(ret_node(g.add_node(n)))
}

/// graphaddsource(graph, buffer, loop: not 0) -> a node from 1, or 0 (a stale buffer is refused)
pub fn graph_add_source(id: i64, buffer: i64, looped: f64) -> Result<i64, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    if crate::part_a::frames(buffer) < 0.0 {
        refuse("addSource: the sample buffer id is stale or unknown");
        return Ok(0);
    }
    let mut n = Node::of(KIND_SOURCE);
    n.buffer_id = buffer;
    n.looped = looped != 0.0;
    Ok(ret_node(lock(&gr).add_node(n)))
}

/// graphaddgain(graph, input node from 1, gain) -> a node from 1, or 0
pub fn graph_add_gain(id: i64, input1: i64, gain: f64) -> Result<i64, String> {
    let input = node_in(input1);
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(input) {
        refuse("addGain: input must be an existing earlier node");
        return Ok(0);
    }
    let mut n = Node::with_input(KIND_GAIN, input);
    n.gain = gain;
    let g32 = f32_of(gain);
    n.gain_target = g32;
    n.gain_now = g32;
    n.gain_seen = g32;
    Ok(ret_node(g.add_node(n)))
}

/// graphaddmix(graph) -> a node from 1, or 0
pub fn graph_add_mix(id: i64) -> Result<i64, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    Ok(ret_node(lock(&gr).add_node(Node::of(KIND_MIX))))
}

/// graphmixadd(graph, mix node from 1, input node from 1) -> 0, 2 (stale), 3 (refused) or 8 (after Prepare)
pub fn graph_mix_add(id: i64, mix1: i64, input1: i64) -> Result<i32, String> {
    let (mix, input) = (node_in(mix1), node_in(input1));
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if g.prepared {
        refuse("mixAdd: cannot change the graph after Prepare");
        return Ok(ALREADY_PREPARED);
    }
    if !g.valid_input(mix) || !g.valid_input(input) || input >= mix {
        refuse("mixAdd: both must exist and the input must precede the mix");
        return Ok(BAD_ARG);
    }
    let m = g.node_at(mix);
    if m.kind != KIND_MIX {
        refuse("mixAdd: that node is not a mix");
        return Ok(BAD_ARG);
    }
    let k = usize::try_from(m.n_inputs).unwrap_or(MAX_INPUTS);
    if k >= MAX_INPUTS {
        refuse("mixAdd: a mix takes at most 32 inputs");
        return Ok(BAD_ARG);
    }
    m.inputs[k] = u32::try_from(input).unwrap_or(0);
    m.n_inputs += 1;
    Ok(OK)
}

/// graphaddpan(graph, input node from 1, pan 0..1, clamped) -> a node from 1, or 0
pub fn graph_add_pan(id: i64, input1: i64, pan: f64) -> Result<i64, String> {
    let input = node_in(input1);
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(input) {
        refuse("addPan: input must be an existing earlier node");
        return Ok(0);
    }
    let mut n = Node::with_input(KIND_PAN, input);
    n.pan = 0.0f64.max(1.0f64.min(pan));
    Ok(ret_node(g.add_node(n)))
}

/// graphaddfilter(graph, input node from 1, kind 0..2, frequency below Nyquist, q above 0) -> a node from 1, or 0
pub fn graph_add_filter(id: i64, input1: i64, kind: u32, freq: f64, q: f64) -> Result<i64, String> {
    let input = node_in(input1);
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(input) {
        refuse("addFilter: input must be an existing earlier node");
        return Ok(0);
    }
    if kind > dsp::FILTER_BANDPASS || freq <= 0.0 || freq >= f64::from(g.rate) / 2.0 || q <= 0.0 {
        refuse("addFilter: kind 0..2, 0 < freq < Nyquist, q > 0");
        return Ok(0);
    }
    let mut n = Node::with_input(KIND_FILTER, input);
    n.f_kind = kind;
    n.freq = freq;
    n.q = q;
    n.bq = dsp::biquad_of(kind, freq, q, g.rate);
    Ok(ret_node(g.add_node(n)))
}

/// graphadddelay(graph, input node from 1, seconds 0..60, feedback 0..1, wet) -> a node from 1, or 0
pub fn graph_add_delay(id: i64, input1: i64, seconds: f64, feedback: f64, wet: f64) -> Result<i64, String> {
    let input = node_in(input1);
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(input) {
        refuse("addDelay: input must be an existing earlier node");
        return Ok(0);
    }
    // feedback >= 1 is an oscillator that grows without bound, not an effect
    if seconds <= 0.0 || seconds > 60.0 || feedback < 0.0 || feedback >= 1.0 {
        refuse("addDelay: 0 < seconds <= 60 and 0 <= feedback < 1");
        return Ok(0);
    }
    let frames = frames_of(seconds, g.rate).ok_or_else(|| format!("addDelay: {seconds} s is no number of frames"))?;
    let mut n = Node::with_input(KIND_DELAY, input);
    n.delay_frames = frames.max(1);
    n.feedback = feedback;
    n.wet = wet;
    Ok(ret_node(g.add_node(n)))
}

/// graphaddenvelope(graph, input node from 1, attack, decay, sustain 0..1, release, gate; seconds) -> a node, or 0
pub fn graph_add_envelope(id: i64, input1: i64, a: f64, d: f64, sus: f64, r: f64, gate: f64) -> Result<i64, String> {
    graph_add_envelope_at(id, input1, a, d, sus, r, gate, 0.0)
}

/// graphaddenvelopeat(graph, input node from 1, attack, decay, sustain, release, gate, start; seconds) -> a node, or 0:
/// the same envelope, silent until `start` seconds have passed
#[allow(clippy::too_many_arguments)]
pub fn graph_add_envelope_at(
    id: i64,
    input1: i64,
    a: f64,
    d: f64,
    sus: f64,
    r: f64,
    gate: f64,
    start: f64,
) -> Result<i64, String> {
    let input = node_in(input1);
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(input) {
        refuse("addEnvelope: input must be an existing earlier node");
        return Ok(0);
    }
    if a < 0.0 || d < 0.0 || r < 0.0 || sus < 0.0 || sus > 1.0 {
        refuse("addEnvelope: times >= 0 and 0 <= sustain <= 1");
        return Ok(0);
    }
    let rate = g.rate;
    let frames = |what: &str, v: f64| frames_of(v, rate).ok_or_else(|| format!("addEnvelope: the {what} of {v} s is no number of frames"));
    let mut n = Node::with_input(KIND_ENVELOPE, input);
    n.a_frames = frames("attack", a)?;
    n.d_frames = frames("decay", d)?;
    n.sustain = sus;
    n.r_frames = frames("release", r)?;
    n.gate_frames = if gate <= 0.0 { usize::MAX } else { frames("gate", gate)? };
    n.start_frames = if start <= 0.0 { 0 } else { frames("start", start)? };
    Ok(ret_node(g.add_node(n)))
}

/// graphsetoutput(graph, node from 1) -> 0, 2 or 3
pub fn graph_set_output(id: i64, node1: i64) -> Result<i32, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        refuse("setOutput: that node does not exist");
        return Ok(BAD_ARG);
    }
    g.output = node;
    Ok(OK)
}

/// graphprepare(graph) -> 0, 2, 3 (no node, no output) or 8 (already prepared)
pub fn graph_prepare(id: i64) -> Result<i32, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    Ok(lock(&gr).prepare())
}

/// graphrewind(graph) -> 0, 2 or 7 (not prepared): every stateful node back to the start, nothing reallocated
pub fn graph_rewind(id: i64) -> Result<i32, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    Ok(lock(&gr).rewind())
}

/// graphtriggernode(graph, node from 1) -> 0, 2 or 3: the node and everything feeding it start again at the next block
pub fn graph_trigger_node(id: i64, node1: i64) -> Result<i32, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        refuse("triggerNode: no such node");
        return Ok(BAD_ARG);
    }
    g.node_at(node).trigger_req = 1;
    Ok(OK)
}

/// Renders one block of a locked graph and counts it.
fn render_counted(g: &mut graph::Graph) {
    g.render();
    let blk = f64_of_usize(g.block);
    let mut st = gstate();
    st.counters[graph::CTR_BLOCKS_RENDERED] += 1.0;
    st.counters[graph::CTR_FRAMES_RENDERED] += blk;
}

/// graphrenderblock(graph) -> 0, 2 or 7
pub fn graph_render_block(id: i64) -> Result<i32, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.prepared {
        drop(g);
        refuse("renderBlock: prepare the graph first");
        return Ok(NOT_PREPARED);
    }
    render_counted(&mut g);
    Ok(OK)
}

/// renderToBuffer: `frames` rendered into a NEW buffer of the graph's channels and rate; its id, or 0
fn render_to_buffer(id: i64, frames: usize) -> i64 {
    let Some(gr) = graph_of(id) else {
        return 0;
    };
    let mut g = lock(&gr);
    if !g.prepared {
        drop(g);
        refuse("renderToBuffer: prepare the graph first");
        return 0;
    }
    let out = crate::part_a::new_silent(frames, g.channels, g.rate);
    if out == 0 {
        return 0;
    }
    let nch = usize::try_from(g.channels).unwrap_or(0);
    let mut done: usize = 0;
    while done < frames {
        render_counted(&mut g);
        let n = g.block.min(frames - done);
        let off = g.nodes[usize::try_from(g.output).unwrap_or(0)].out_off;
        // interleave once, at the sink
        let mut st = crate::buffers::sound();
        if let Some(s) = st.slot_of(out) {
            let dst = st.samples_mut(s);
            for ch in 0..nch {
                let plane = g.chan(off, ch);
                for f in 0..n {
                    dst[(done + f) * nch + ch] = plane[f];
                }
            }
        }
        done += n;
    }
    out
}

/// graphtobuffer(graph, frames) -> a buffer of the render, or 0
pub fn graph_to_buffer(id: i64, frames: usize) -> Result<i64, String> {
    Ok(render_to_buffer(id, frames))
}

/// graphtofile(graph, frames, path, bits 16 or 32) -> what savewav answers, or 3 when nothing could be rendered
pub fn graph_to_file(id: i64, frames: usize, path: &[u8], bits: u32) -> Result<i32, String> {
    let buf = render_to_buffer(id, frames);
    if buf == 0 {
        return Ok(BAD_ARG);
    }
    let r = crate::part_a::save_wav(buf, path, bits);
    crate::part_a::free(buf);
    Ok(r)
}

/// graphnodecount(graph) -> its nodes; -1 stale
pub fn graph_node_count(id: i64) -> Result<f64, String> {
    Ok(graph_of(id).map_or(-1.0, |gr| f64_of_usize(lock(&gr).nodes.len())))
}

/// graphisprepared(graph) -> 1 or 0; -1 stale
pub fn graph_is_prepared(id: i64) -> Result<f64, String> {
    Ok(graph_of(id).map_or(-1.0, |gr| if lock(&gr).prepared { 1.0 } else { 0.0 }))
}

/// graphcounter(i) -> 0 graphs live, 1 blocks rendered, 2 frames rendered, 3 refusals, 4 stale hits; 0 past them
pub fn graph_counter(i: usize) -> Result<f64, String> {
    Ok(gstate().counters.get(i).copied().unwrap_or(0.0))
}

/// graphcountersreset() -> 1: every tally to 0, the live gauge restored from the table
pub fn graph_counters_reset() -> Result<i32, String> {
    let live = f64_of_usize(graph::live_graphs());
    let mut st = gstate();
    st.counters = [0.0; CTR_COUNT];
    st.counters[CTR_GRAPHS_LIVE] = live;
    Ok(1)
}

/// graphalloccount() -> the graph's allocations so far: a render moves it not at all
pub fn graph_alloc_count() -> Result<f64, String> {
    Ok(graph::f64_of_ctr(gstate().alloc_calls))
}

// ---------------------------------------------------------------- the stream (SN3)

/// streamstart(graph, ring capacity in frames) -> a stream, or 0
pub fn stream_start(graph_id: i64, capacity: usize) -> Result<i64, String> {
    stream::stream_start(graph_id, capacity)
}

/// streamstop(stream) -> 0, or 2 (stale)
pub fn stream_stop(id: i64) -> Result<i32, String> {
    Ok(stream::stream_stop(id))
}

/// streamringptr(stream) -> the ring's address, for stz_audiodev; 0 stale
pub fn stream_ring_ptr(id: i64) -> Result<i64, String> {
    Ok(stream::ring_of(id).map_or(0, |r| i64::try_from(r.address()).unwrap_or(0)))
}

/// One field of a live stream's ring, or -1.
fn ring_field(id: i64, f: impl Fn(&crate::ring::Ring) -> u64) -> f64 {
    stream::ring_of(id).map_or(-1.0, |r| crate::num::f64_of_u64(f(&r.header)))
}

/// streamunderruns(stream) -> the frames the consumer could not be supplied; -1 stale
pub fn stream_underruns(id: i64) -> Result<f64, String> {
    Ok(ring_field(id, |r| r.underruns.load(std::sync::atomic::Ordering::Relaxed)))
}

/// streamunderrunevents(stream) -> the short reads; -1 stale
pub fn stream_underrun_events(id: i64) -> Result<f64, String> {
    Ok(ring_field(id, |r| r.underrun_events.load(std::sync::atomic::Ordering::Relaxed)))
}

/// streamframeswritten(stream) -> the frames the producer wrote; -1 stale
pub fn stream_frames_written(id: i64) -> Result<f64, String> {
    Ok(ring_field(id, |r| r.frames_written.load(std::sync::atomic::Ordering::Relaxed)))
}

/// streamframesread(stream) -> the frames the consumer read; -1 stale
pub fn stream_frames_read(id: i64) -> Result<f64, String> {
    Ok(ring_field(id, |r| r.frames_read.load(std::sync::atomic::Ordering::Relaxed)))
}

/// streamreadable(stream) -> the frames waiting in the ring; -1 stale
pub fn stream_readable(id: i64) -> Result<f64, String> {
    Ok(ring_field(id, |r| r.readable()))
}

/// streamdrain(stream, frames, buffer or 0) -> the frames the ring gave, drained on THIS thread -- the device-free
/// consumer, with the same short-read silence and underrun count as the callback; each frame (silence included) goes
/// into the buffer from frame 1, as set() puts it there; -1 stale
pub fn stream_drain(id: i64, frames: usize, out_buffer: i64) -> Result<f64, String> {
    let Some(ring) = stream::ring_of(id) else {
        return Ok(-1.0);
    };
    let nch = usize::try_from(ring.header.channels).unwrap_or(1).max(1);
    let mut tmp = [0.0f32; 4096];
    let chunk = frames.min(tmp.len() / nch);
    let (mut done, mut got_total) = (0usize, 0usize);
    while done < frames {
        let want = chunk.min(frames - done);
        let got = ring.header.pop_interleaved(&mut tmp[..want * nch], want);
        got_total += got;
        if out_buffer != 0 {
            for f in 0..want {
                for ch in 0..nch {
                    let frame1 = i64::try_from(done + f + 1).unwrap_or(i64::MAX);
                    let ch1 = i64::try_from(ch + 1).unwrap_or(i64::MAX);
                    crate::part_a::set(out_buffer, frame1, ch1, f64::from(tmp[f * nch + ch]));
                }
            }
        }
        done += want;
    }
    Ok(f64_of_usize(got_total))
}

/// streamcounter(i) -> 0 streams live, 1 producer blocks, 2 producer stalls; 0 past them
pub fn stream_counter(i: usize) -> Result<f64, String> {
    Ok(gstate().sn3.get(i).copied().unwrap_or(0.0))
}

/// graphsetgain(graph, gain node from 1, value, ramp ms) -> 0, 2 or 3: the gain moves to the value over the ramp (0:
/// at once, a click), from the next block
pub fn graph_set_gain(id: i64, node1: i64, value: f64, ramp_ms: f64) -> Result<i32, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        refuse("setGain: that node does not exist");
        return Ok(BAD_ARG);
    }
    if g.node_at(node).kind != KIND_GAIN {
        refuse("setGain: that node is not a gain");
        return Ok(BAD_ARG);
    }
    let frames = ramp_frames("setGain", ramp_ms, g.rate)?;
    let n = g.node_at(node);
    n.gain_ramp_frames = frames;
    n.gain_target = f32_of(value);
    Ok(OK)
}

/// graphcurrentgain(graph, node from 1) -> the gain the render applies now (mid-ramp, between); -1 for no such node
pub fn graph_current_gain(id: i64, node1: i64) -> Result<f64, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(-1.0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        return Ok(-1.0);
    }
    Ok(f64::from(g.node_at(node).gain_now))
}

/// graphsetfrequency(graph, oscillator from 1, hz below Nyquist, ramp ms) -> 0, 2 or 3
pub fn graph_set_frequency(id: i64, node1: i64, hz: f64, ramp_ms: f64) -> Result<i32, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        refuse("setFrequency: that node does not exist");
        return Ok(BAD_ARG);
    }
    if g.node_at(node).kind != KIND_OSC {
        refuse("setFrequency: that node is not an oscillator");
        return Ok(BAD_ARG);
    }
    if hz <= 0.0 || hz >= f64::from(g.rate) / 2.0 {
        refuse("setFrequency: a frequency must be positive and below Nyquist");
        return Ok(BAD_ARG);
    }
    let frames = ramp_frames("setFrequency", ramp_ms, g.rate)?;
    let n = g.node_at(node);
    n.freq_ramp_frames = frames;
    n.freq_target = hz;
    Ok(OK)
}

/// graphcurrentfrequency(graph, oscillator from 1) -> the frequency the render applies now; -1 before the first render,
/// or for a node that is no oscillator
pub fn graph_current_frequency(id: i64, node1: i64) -> Result<f64, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(-1.0);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        return Ok(-1.0);
    }
    let n = g.node_at(node);
    if n.kind != KIND_OSC {
        return Ok(-1.0);
    }
    Ok(n.freq_now)
}

/// graphsetrate(graph, source from 1, ratio 1/16..16) -> 0, 2 or 3: the source played at that rate (2 an octave up)
pub fn graph_set_rate(id: i64, node1: i64, ratio: f64) -> Result<i32, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    if !g.valid_input(node) {
        refuse("setRate: that node does not exist");
        return Ok(BAD_ARG);
    }
    if g.node_at(node).kind != KIND_SOURCE {
        refuse("setRate: that node is not a source");
        return Ok(BAD_ARG);
    }
    if !(0.0625..=16.0).contains(&ratio) {
        refuse("setRate: a rate must be between 1/16 and 16");
        return Ok(BAD_ARG);
    }
    g.node_at(node).rate_target = ratio;
    Ok(OK)
}

// ---------------------------------------------------------------- the timeline (MU2, MU3)

/// graphaddtimeline(graph) -> a node from 1 whose output is the notes placed on it, or 0
pub fn graph_add_timeline(id: i64) -> Result<i64, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(0);
    };
    let mut g = lock(&gr);
    if g.prepared {
        refuse("cannot add nodes after Prepare -- build the graph, then prepare it");
        return Ok(0);
    }
    let mut n = Node::of(KIND_TIMELINE);
    n.tl = Some(Box::new(Timeline::new()));
    count_alloc(1);
    Ok(ret_node(g.add_node(n)))
}

/// timelinePlaceTagged, the engine's: frame 0-based, as a double.
fn place(id: i64, node: i64, buffer: i64, frame: f64, gain: f64, tag: u32) -> Result<i32, String> {
    let Some(gr) = graph_of(id) else {
        return Ok(STALE);
    };
    let mut g = lock(&gr);
    let (rate, channels) = (g.rate, g.channels);
    if graph::timeline_mut(&mut g, node).is_none() {
        drop(g);
        refuse("timelinePlace: that node is not a timeline");
        return Ok(BAD_ARG);
    }
    let view = crate::buffers::sound().view(buffer).filter(|v| v.frames > 0);
    let Some(v) = view else {
        drop(g);
        refuse("timelinePlace: the buffer is stale, unknown or empty");
        return Ok(BAD_ARG);
    };
    if v.rate != rate {
        drop(g);
        refuse("timelinePlace: the note's sample rate is not the graph's -- a different pitch, silently");
        return Ok(BAD_ARG);
    }
    if v.channels != 1 && v.channels != channels {
        drop(g);
        refuse("timelinePlace: the note is neither mono nor of the graph's channel count");
        return Ok(BAD_ARG);
    }
    if !(frame >= 0.0) {
        drop(g);
        refuse("timelinePlace: a frame is 0 or later");
        return Ok(BAD_ARG);
    }
    let at = frame_u64(frame).ok_or_else(|| format!("timelinePlace: frame {frame} is past the frames a u64 counts"))?;
    let Some(t) = graph::timeline_mut(&mut g, node) else {
        return Ok(BAD_ARG);
    };
    if let Some(sl) = t.slots.iter_mut().find(|sl| sl.state == 0) {
        sl.frame = at;
        sl.frames = v.frames;
        sl.channels = v.channels;
        sl.gain = f32_of(gain);
        sl.seen = false;
        sl.tag = tag;
        sl.cancel = 0;
        sl.view = Some(v);
        sl.seq = t.ctr[TL_PLACED];
        t.ctr[TL_PLACED] += 1;
        sl.state = 1;
        return Ok(OK);
    }
    t.ctr[TL_REFUSED] += 1;
    drop(g);
    refuse("timelinePlace: all 512 slots hold a note -- place fewer at once, or wait for some to play out");
    Ok(BAD_ARG)
}

/// graphtimelineplace(graph, timeline from 1, buffer, frame from 1, gain) -> 0, 2 or 3: the buffer (at the graph's
/// rate, mono or of its channels) starts at that frame of the timeline, scaled by the gain
pub fn graph_timeline_place(id: i64, node1: i64, buffer: i64, frame1: f64, gain: f64) -> Result<i32, String> {
    place(id, node_in(node1), buffer, frame_in(frame1), gain, 0)
}

/// graphtimelinenow(graph, timeline from 1) -> the frames the timeline has rendered; -1 for no timeline
pub fn graph_timeline_now(id: i64, node1: i64) -> Result<f64, String> {
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(-1.0);
    };
    let mut g = lock(&gr);
    Ok(graph::timeline_mut(&mut g, node).map_or(-1.0, |t| graph::f64_of_ctr(t.clock)))
}

/// graphtimelineplacetagged(graph, timeline from 1, buffer, frame from 1, gain, tag) -> 0, 2 or 3: the same, the note
/// named by a tag (a live loop; below 0 is 0) so its future can be withdrawn
pub fn graph_timeline_place_tagged(id: i64, node1: i64, buffer: i64, frame1: f64, gain: f64, tag: i64) -> Result<i32, String> {
    let tag = if tag < 0 { 0 } else { u32::try_from(tag).map_err(|_| format!("timelinePlace: tag {tag} is past u32"))? };
    place(id, node_in(node1), buffer, frame_in(frame1), gain, tag)
}

/// graphtimelinecancel(graph, timeline from 1, tag, frame from 1) -> the notes of that tag asked for that frame or
/// later now flagged (each withdrawn at the next block if it has not started, else left to play out); -1 refused
pub fn graph_timeline_cancel(id: i64, node1: i64, tag: i64, frame1: f64) -> Result<f64, String> {
    let tag = if tag < 0 { 0 } else { u32::try_from(tag).map_err(|_| format!("timelineCancel: tag {tag} is past u32"))? };
    let node = node_in(node1);
    let from_frame = frame_in(frame1);
    let Some(gr) = graph_of(id) else {
        refuse("timelineCancel: that node is not a timeline");
        return Ok(-1.0);
    };
    let mut g = lock(&gr);
    if graph::timeline_mut(&mut g, node).is_none() {
        drop(g);
        refuse("timelineCancel: that node is not a timeline");
        return Ok(-1.0);
    }
    if !(from_frame >= 0.0) {
        drop(g);
        refuse("timelineCancel: a frame is 0 or later");
        return Ok(-1.0);
    }
    let from = frame_u64(from_frame).ok_or_else(|| format!("timelineCancel: frame {from_frame} is past the frames a u64 counts"))?;
    let Some(t) = graph::timeline_mut(&mut g, node) else {
        return Ok(-1.0);
    };
    let mut k: f64 = 0.0;
    for sl in t.slots.iter_mut() {
        if sl.state != 1 || sl.tag != tag || sl.frame < from {
            continue;
        }
        sl.cancel = 1;
        k += 1.0;
    }
    Ok(k)
}

/// graphtimelinecounter(graph, timeline from 1, which; below 0 is 0) -> counter `which` of the timeline (0 placed,
/// 1 late, 2 the worst lateness in frames, 3 refused, 4 retired, 5 armed now, 6 cancelled, 7 cancels too late); -1
/// for no timeline or another `which`
pub fn graph_timeline_counter(id: i64, node1: i64, which: i64) -> Result<f64, String> {
    let which = if which < 0 { 0 } else { u32::try_from(which).map_err(|_| format!("timelineCounter: {which} is past u32"))? };
    let node = node_in(node1);
    let Some(gr) = graph_of(id) else {
        return Ok(-1.0);
    };
    let mut g = lock(&gr);
    let Some(t) = graph::timeline_mut(&mut g, node) else {
        return Ok(-1.0);
    };
    let w = usize::try_from(which).unwrap_or(usize::MAX);
    if w == TL_ARMED {
        return Ok(f64_of_usize(t.slots.iter().filter(|s| s.state != 0).count()));
    }
    Ok(t.ctr.get(w).map_or(-1.0, |v| graph::f64_of_ctr(*v)))
}
