//! The sound group's 31 exports (soundwasm.zig, sounddsp.zig, soundinstr.zig at stzlib 9f08c4dec): the graph a page
//! builds and renders block by block for its AudioWorklet, the earcons, and the twenty instruments.
//!
//! WAITING ON THE RUST SOUND CRATE. Until it lands, every export answers as the Zig does when there is nothing to work
//! with, so a page sees an empty sound plane rather than a wrong one:
//! * building or running a graph refuses with -1 (reset, each add, set_output, prepare, trigger);
//! * what is rendered or counted is 0 (render, block_ptr, node_count, refusals, blocks_rendered, sample_at, and the
//!   earcon chunk, frames and count);
//! * no instrument: inst_count 0, so every index is out of range and answers as soundinstr.zig answers one (name 0
//!   bytes, engine -1, lo -1, hi -1), note_frames and scratch_frames 0, and a note renders 0 frames with the reason
//!   R_UNKNOWN (1), "no such instrument", as renderNote gives for an index past the last;
//! * measure_hz answers 0, the Zig's "could not measure".

use std::sync::atomic::{AtomicU32, Ordering};

/// soundinstr.zig's R_UNKNOWN: the instrument asked for does not exist.
const R_UNKNOWN: u32 = 1;
/// soundinstr.zig's last_reason, R_OK (0) until a note is asked for.
static LAST_REASON: AtomicU32 = AtomicU32::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_reset(_r: u32, _ch: u32, _blk: u32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_osc(_waveform: u32, _hz: f64, _amp: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_gain(_input: i32, _gain: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_mix() -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_mix_add(_mix: i32, _input: i32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_pan(_input: i32, _pan: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_filter(_input: i32, _kind: u32, _freq: f64, _q: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_delay(_input: i32, _seconds: f64, _feedback: f64, _wet: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_add_envelope(_input: i32, _a: f64, _d: f64, _sus: f64, _r: f64, _gate: f64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_set_output(_node: i32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_prepare() -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_trigger(_node: i32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_render() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_block_ptr() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_node_count() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_refusals() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_blocks_rendered() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_sample_at(_frame: u32, _ch: u32) -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_chunk(_value: u32, _rate: u32, _from: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_frames(_value: u32, _rate: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_earcon_count() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_count() -> u32 {
    0
}

/// Every index is out of range: no name written, 0.
#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_name(_i: u32, _ptr: u32, _cap: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_engine(_i: u32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_lo(_i: u32) -> f64 {
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_inst_hi(_i: u32) -> f64 {
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_note_frames(_inst: u32, _rate: u32, _hold: f64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_scratch_frames(_rate: u32) -> u32 {
    0
}

/// No instrument exists: 0 frames, the reason R_UNKNOWN.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_snd_note(
    _inst: u32,
    _hz: f64,
    _hz_end: f64,
    _hold: f64,
    _vel: f64,
    _variant: u32,
    _rate: u32,
    _out_ptr: u32,
    _out_len: u32,
    _scr_ptr: u32,
    _scr_len: u32,
) -> u32 {
    LAST_REASON.store(R_UNKNOWN, Ordering::Relaxed);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_note_reason() -> u32 {
    LAST_REASON.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_snd_measure_hz(_ptr: u32, _len: u32, _rate: u32, _from: u32, _guess: f64) -> f64 {
    0.0
}
