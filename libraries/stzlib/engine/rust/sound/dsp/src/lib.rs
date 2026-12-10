//! stz_sounddsp: the arithmetic of a sound, as a crate of its own -- sounddsp.zig and soundinstr.zig at stzlib
//! 9f08c4dec, the two files the Zig compiles into both the native sound library and stz.wasm, so that there is ONE
//! definition of what a sawtooth is (sounddsp.zig's own law). Here too both sides read one Rust source
//! (RUSTPORT-WASM-01):
//!
//! * stz_sound.dll, which re-exports these modules under the paths they always had there (`stz_sound::num`,
//!   `stz_sound::part_b::{dsp, instr}`, `stz_sound::part_c::dsp`), so its faces, its graph and its stream name them
//!   unchanged;
//! * stz.wasm (soundwasm.zig and stz_wasm_entry.zig), the browser build, for wasm32, where stz_sound cannot go (it
//!   links miniaudio, C, and owns a thread).
//!
//! Pure Rust: the standard library and stz_seam's exact conversions; no C, no call to the system, no device, no
//! thread. The module tree is stz_sound's own, part for part (SOUND-SPLIT-01), so the five files moved here unchanged
//! and every `crate::` path inside them still names what it named:
//!
//! * `num` -- the Zig's number conversions, written once;
//! * `part_b::dsp` -- the second half of sounddsp.zig: the earcons and the plucked string;
//! * `part_b::instr` -- soundinstr.zig: the twenty instruments, notes, the formant voice, pitch reading, retuning;
//! * `part_c::dsp` -- the first half of sounddsp.zig: the band-limited waveforms, the RBJ biquad and the envelope.

pub mod num;

/// SOUND-SPLIT-01 part (b)'s arithmetic: the earcons and the plucked string, and the instruments.
pub mod part_b {
    pub mod dsp;
    pub mod instr;
}

/// SOUND-SPLIT-01 part (c)'s arithmetic: the waveforms, the biquad and the envelope the graph renders with.
pub mod part_c {
    pub mod dsp;
}
