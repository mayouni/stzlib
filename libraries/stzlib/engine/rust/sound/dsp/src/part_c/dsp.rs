//! The arithmetic of a sound the graph renders, ported from the first half of engine/src/sounddsp.zig (its waveforms,
//! the RBJ biquad and the ADSR envelope; the earcons and the plucked string after them are part (b)'s): the one
//! definition of what a sawtooth is. Nothing here allocates or holds state.
use stz_zmath::ZigMath;

/// The waveform codes of `graphaddosc`.
pub const WAVE_SINE: u32 = 0;
pub const WAVE_SQUARE: u32 = 1;
pub const WAVE_SAW: u32 = 2;
pub const WAVE_TRIANGLE: u32 = 3;

/// The filter kinds of `graphaddfilter`.
pub const FILTER_LOWPASS: u32 = 0;
pub const FILTER_HIGHPASS: u32 = 1;
pub const FILTER_BANDPASS: u32 = 2;

/// The residual of an ideal step against a band-limited one, over the two samples either side of it: `t` the phase,
/// `dt` one sample of phase.
pub fn poly_blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        return x + x - x * x - 1.0;
    }
    if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        return x * x + x + x + 1.0;
    }
    0.0
}

/// The same one derivative up, for the triangle's jumps in slope: the integral of poly_blep.
pub fn poly_blamp(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt - 1.0;
        return -(1.0 / 3.0) * x * x * x;
    }
    if t > 1.0 - dt {
        let x = (t - 1.0) / dt + 1.0;
        return (1.0 / 3.0) * x * x * x;
    }
    0.0
}

pub fn wrap1(x: f64) -> f64 {
    x - x.floor()
}

/// The band-limited waveform at phase `ph` (0..1), `dt` the phase advanced per sample (hz / rate).
pub fn wave_at_bl(waveform: u32, ph: f64, dt: f64) -> f64 {
    match waveform {
        WAVE_SINE => (2.0 * std::f64::consts::PI * ph).zsin(),
        WAVE_SQUARE => {
            let naive = if ph < 0.5 { 1.0 } else { -1.0 };
            // two jumps a half-period apart: up at 0, down at 0.5
            naive + poly_blep(ph, dt) - poly_blep(wrap1(ph + 0.5), dt)
        }
        WAVE_SAW => (2.0 * ph - 1.0) - poly_blep(ph, dt),
        _ => {
            let naive = if ph < 0.5 { 4.0 * ph - 1.0 } else { 3.0 - 4.0 * ph };
            // half the slope change per sample, 4 dt: poly_blep is normalised for a jump of two
            naive + 4.0 * dt * (poly_blamp(ph, dt) - poly_blamp(wrap1(ph + 0.5), dt))
        }
    }
}

/// RBJ cookbook coefficients, normalised by a0.
#[derive(Clone, Copy)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

/// The coefficients of a filter of `kind` at `freq` Hz and quality `q`, at `rate`: computed once, when the node is built.
pub fn biquad_of(kind: u32, freq: f64, q: f64, rate: u32) -> Biquad {
    let w0 = 2.0 * std::f64::consts::PI * freq / f64::from(rate);
    let cw = w0.zcos();
    let sw = w0.zsin();
    let alpha = sw / (2.0 * q);
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cw;
    let a2 = 1.0 - alpha;
    let (b0, b1, b2) = match kind {
        FILTER_LOWPASS => ((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0),
        FILTER_HIGHPASS => ((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0),
        // bandpass, constant 0 dB peak gain
        _ => (alpha, 0.0, -alpha),
    };
    Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}

/// biquadStep: one sample through a direct-form-I biquad, advancing the four state values; the caller owns the state,
/// because a filter node holds one set per channel. (soundwasm.zig's render calls it; soundgraph.zig's render, ported
/// in part (c)'s graph.rs, writes the same arithmetic in place. Added with RUSTPORT-WASM-01, which wires stz.wasm.)
pub fn biquad_step(bq: Biquad, x: f64, x1: &mut f64, x2: &mut f64, y1: &mut f64, y2: &mut f64) -> f64 {
    let y = bq.b0 * x + bq.b1 * *x1 + bq.b2 * *x2 - bq.a1 * *y1 - bq.a2 * *y2;
    *x2 = *x1;
    *x1 = x;
    *y2 = *y1;
    *y1 = y;
    y
}

/// ADSR in frames; `gate_frames` how long the note is held, `start_frames` when it begins.
pub struct Envelope {
    pub a_frames: usize,
    pub d_frames: usize,
    pub sustain: f64,
    pub r_frames: usize,
    pub gate_frames: usize,
    pub start_frames: usize,
}

/// usize as the double Zig's @floatFromInt makes of it.
fn f64_of(n: usize) -> f64 {
    crate::num::f64_of_usize(n)
}

/// The envelope's level at frame `p0`.
pub fn env_at(e: &Envelope, p0: usize) -> f64 {
    if p0 < e.start_frames {
        return 0.0;
    }
    let p = p0 - e.start_frames;
    if p < e.gate_frames {
        if p < e.a_frames {
            return f64_of(p) / f64_of(e.a_frames);
        }
        let dp = p - e.a_frames;
        if dp < e.d_frames {
            let t = f64_of(dp) / f64_of(e.d_frames);
            return 1.0 + (e.sustain - 1.0) * t;
        }
        return e.sustain;
    }
    let rp = p - e.gate_frames;
    if e.r_frames == 0 || rp >= e.r_frames {
        return 0.0;
    }
    let t = f64_of(rp) / f64_of(e.r_frames);
    e.sustain * (1.0 - t)
}

// The Zig test block of sounddsp.zig at 9f08c4dec that reads biquadStep, its expectations as the Zig writes them.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lowpass_passes_dc_at_unity_and_a_highpass_blocks_it() {
        let lp = biquad_of(FILTER_LOWPASS, 1000.0, 0.707, 48000);
        let hp = biquad_of(FILTER_HIGHPASS, 1000.0, 0.707, 48000);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        let mut last = 0.0;
        for _ in 0..2000 {
            last = biquad_step(lp, 1.0, &mut x1, &mut x2, &mut y1, &mut y2);
        }
        assert!((last - 1.0).abs() <= 1e-6, "{last}");
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for _ in 0..2000 {
            last = biquad_step(hp, 1.0, &mut x1, &mut x2, &mut y1, &mut y2);
        }
        assert!(last.abs() <= 1e-6, "{last}");
    }
}
