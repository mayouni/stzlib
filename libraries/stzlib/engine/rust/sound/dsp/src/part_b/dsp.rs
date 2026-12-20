//! The second half of sounddsp.zig in Rust: the five earcon motifs and the Karplus-Strong plucked string. The first
//! half -- the band-limited oscillators, the RBJ biquad and the ADSR envelope -- is part (c)'s `crate::part_c::dsp`, and
//! the motifs take their waveform codes from it, so there is one definition of each. Ported function for function from
//! the Zig at 9f08c4dec, the same arithmetic in the same order: f64 where the Zig computes in f64, f32 where it
//! computes in f32, and every conversion through `crate::num`.
//!
//! Where the Zig's ReleaseSafe build would stop the host, the Rust answers `Err(HostStop)` naming the Zig place, so the
//! caller refuses: `pluck_frames` and `render_pluck`, for an @intFromFloat out of range. A NaN reaching the same
//! conversion does NOT stop the Zig 0.15.2 build -- its check lets NaN through as an unspecified integer (measured: 0
//! in one build, 140695481070384 in another) -- and is answered with the same Err. Every other function here is total
//! for every input, as its Zig is.
//!
//! The sines come from Rust's f64 methods (the platform's libm), not from the compiler-rt the Zig links: every motif
//! sample depends on them; the plucked string does not, and matches the Zig to the bit. Measured against the Zig 0.15.2 ReleaseSafe build on x86-64 Windows:
//! the sine differs by one unit in the last place on 27 of 1000 phases, and at a multiple of pi by more in relative
//! terms (sin of the double nearest pi: 1.22460e-16 here, 1.22465e-16 in Zig), so 48 of 29,760 motif samples at
//! 48 kHz differ from the Zig's -- every one of them below 1e-13 in size, by at most 9.3e-19.

use crate::num::{f32_of, f64_of_usize, usize_trunc};
use crate::part_c::dsp::{WAVE_SINE, WAVE_SQUARE, WAVE_TRIANGLE};
use std::f64::consts::PI;
use stz_zmath::ZigMath;

/// No Zig item: where the Zig's ReleaseSafe build would stop the host (or convert a NaN to an unspecified integer),
/// this names the Zig place, so a caller refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostStop(pub &'static str);

impl std::fmt::Display for HostStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// Zig's @intFromFloat into usize where a value out of range would stop the Zig host and a NaN would become an
/// unspecified integer: either, named, as an Err.
fn to_usize(x: f64, place: &'static str) -> Result<usize, HostStop> {
    usize_trunc(x).ok_or(HostStop(place))
}

/// Zig's @intFromFloat into usize at a place where every input keeps the value in [0, 2^64) -- each use says why --
/// so the Zig cannot stop there and the 0 is never reached.
fn whole(x: f64) -> usize {
    usize_trunc(x).unwrap_or(0)
}

// ── the earcon vocabulary ───────────────────────────────────────────────────

/// EARCON_DANGER
pub const EARCON_DANGER: u32 = 0;
/// EARCON_WARNING
pub const EARCON_WARNING: u32 = 1;
/// EARCON_INFO
pub const EARCON_INFO: u32 = 2;
/// EARCON_SUCCESS
pub const EARCON_SUCCESS: u32 = 3;
/// EARCON_MUTED: renders as nothing, and that is a rendering.
pub const EARCON_MUTED: u32 = 4;

/// EARCON_COUNT
pub const EARCON_COUNT: u32 = 5;
/// EARCON_RAMP_SECONDS: every note is shaped at both ends over 6 ms.
pub const EARCON_RAMP_SECONDS: f64 = 0.006;

/// Motif: a short run of notes at one duration each, one waveform, one amplitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motif {
    /// Motif.notes
    pub notes: &'static [f64],
    /// Motif.seconds
    pub seconds: f64,
    /// Motif.waveform
    pub waveform: u32,
    /// Motif.amplitude
    pub amplitude: f64,
}

static M_DANGER: [f64; 3] = [990.0, 880.0, 660.0];
static M_WARNING: [f64; 2] = [990.0, 660.0];
static M_INFO: [f64; 1] = [770.0];
static M_SUCCESS: [f64; 2] = [660.0, 990.0];

/// motifOf: the table; muted (and any other value) is present with no notes.
pub fn motif_of(value: u32) -> Motif {
    match value {
        EARCON_DANGER => Motif { notes: &M_DANGER, seconds: 0.06, waveform: WAVE_SQUARE, amplitude: 0.45 },
        EARCON_WARNING => Motif { notes: &M_WARNING, seconds: 0.09, waveform: WAVE_TRIANGLE, amplitude: 0.40 },
        EARCON_INFO => Motif { notes: &M_INFO, seconds: 0.10, waveform: WAVE_SINE, amplitude: 0.32 },
        EARCON_SUCCESS => Motif { notes: &M_SUCCESS, seconds: 0.08, waveform: WAVE_TRIANGLE, amplitude: 0.36 },
        _ => Motif { notes: &[], seconds: 0.0, waveform: WAVE_SINE, amplitude: 0.0 },
    }
}

/// motifFrames: how many frames renderMotif will write; 0 for muted, which is not an error.
pub fn motif_frames(value: u32, rate: u32) -> usize {
    let m = motif_of(value);
    if m.notes.is_empty() {
        return 0;
    }
    // seconds <= 0.1 and rate < 2^32: the product is in range for every rate
    let per = whole(m.seconds * f64::from(rate));
    // at most 3 notes of at most 0.1 * 2^32 frames: no overflow
    per * m.notes.len()
}

/// motifWave: additive and band-limited by construction (odd harmonics to the 15th).
fn motif_wave(waveform: u32, phase_cycles: f64) -> f64 {
    let p = 2.0 * PI * phase_cycles;
    match waveform {
        WAVE_TRIANGLE => {
            let mut sum: f64 = 0.0;
            let mut h: f64 = 1.0;
            while h <= 15.0 {
                sum += (0.81 / (h * h)) * (h * p).zsin();
                h += 2.0;
            }
            sum
        }
        WAVE_SQUARE => {
            let mut sum: f64 = 0.0;
            let mut h: f64 = 1.0;
            while h <= 15.0 {
                sum += (0.64 / h) * (h * p).zsin();
                h += 2.0;
            }
            sum
        }
        _ => p.zsin(),
    }
}

/// motifSampleAt: one sample of a motif, computed from its frame index alone (stateless on purpose).
pub fn motif_sample_at(value: u32, rate: u32, frame: usize) -> f32 {
    let m = motif_of(value);
    if m.notes.is_empty() {
        return 0.0;
    }
    let ratef = f64::from(rate);
    // seconds <= 0.1 and rate < 2^32: in range for every rate
    let per = whole(m.seconds * ratef);
    if per == 0 {
        return 0.0;
    }
    let k = frame / per;
    if k >= m.notes.len() {
        return 0.0;
    }
    let i = frame % per;
    // 0.006 * rate < 2^32: in range; and ramp <= per, since every motif's seconds is above 0.006
    let ramp = whole(EARCON_RAMP_SECONDS * ratef);

    let mut e: f64 = 1.0;
    if ramp > 0 {
        if i < ramp {
            e = f64_of_usize(i) / f64_of_usize(ramp);
        } else if i > per - ramp {
            e = f64_of_usize(per - i) / f64_of_usize(ramp);
        }
    }
    let t = f64_of_usize(i) / ratef;
    f32_of(m.amplitude * e * motif_wave(m.waveform, m.notes[k] * t))
}

/// renderMotifRange: render a range of the motif from `from`; the frames written, 0 once `from` is past the end.
pub fn render_motif_range(value: u32, rate: u32, from: usize, out: &mut [f32]) -> usize {
    let total = motif_frames(value, rate);
    if from >= total {
        return 0;
    }
    let n = out.len().min(total - from);
    for (i, o) in out.iter_mut().take(n).enumerate() {
        *o = motif_sample_at(value, rate, from + i);
    }
    n
}

/// renderMotif: render one whole motif into `out`; nothing and 0 for muted or a buffer too small.
pub fn render_motif(value: u32, rate: u32, out: &mut [f32]) -> usize {
    let need = motif_frames(value, rate);
    if need == 0 || out.len() < need {
        return 0;
    }
    render_motif_range(value, rate, 0, &mut out[..need])
}

// ── the plucked string ─────────────────────────────────────────────────────

/// PLUCK_MAX_PERIOD: the longest delay line a pluck uses (48000 / 4096 = 11.7 Hz); a longer period is refused.
pub const PLUCK_MAX_PERIOD: usize = 4096;

/// pluckFrames: the frames a pluck will occupy. Err where the Zig would stop (seconds * rate past usize) and for
/// seconds NaN, which the Zig converts to an unspecified integer.
pub fn pluck_frames(rate: u32, seconds: f64) -> Result<usize, HostStop> {
    if seconds <= 0.0 {
        return Ok(0);
    }
    to_usize(seconds * f64::from(rate), "pluckFrames: @intFromFloat(seconds * rate) of NaN or past usize")
}

/// renderPluck: a Karplus-Strong string at `hz` into `out`; 0 for a period that does not fit or a buffer too small.
/// Err where the Zig would stop: pluckFrames' stop, or hz infinite (the period rounds to -1) or so small that rate / hz
/// is past usize; and for hz NaN (or seconds NaN), which the Zig converts to an unspecified integer.
pub fn render_pluck(hz: f64, rate: u32, seconds: f64, decay: f64, out: &mut [f32]) -> Result<usize, HostStop> {
    let need = pluck_frames(rate, seconds)?;
    if need == 0 || out.len() < need || hz <= 0.0 {
        return Ok(0);
    }
    let period_f = f64::from(rate) / hz;
    let n = to_usize(
        (period_f - 0.5).round(),
        "renderPluck: @intFromFloat(@round(rate / hz - 0.5)) of NaN, a negative or past usize",
    )?;
    if !(2..=PLUCK_MAX_PERIOD).contains(&n) {
        return Ok(0);
    }

    // Zig's line is `undefined`; only [0, n) is ever read, and every one of those is written first
    let mut line = vec![0.0f32; PLUCK_MAX_PERIOD];
    // the pluck: white noise, from a fixed sequence so both tiers agree
    let mut seed: u32 = 0x2545_F491;
    for slot in line.iter_mut().take(n) {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // seed >> 8 < 2^24: exact in f32, as Zig's @floatFromInt
        *slot = (f32_of(f64::from(seed >> 8)) / 8_388_608.0) - 1.0; // -1..1
    }
    let d = f32_of(decay);
    let mut p: usize = 0;
    for o in out.iter_mut().take(need) {
        let cur = line[p];
        let nxt = line[if p + 1 == n { 0 } else { p + 1 }];
        *o = cur;
        line[p] = d * 0.5 * (cur + nxt); // the averaging IS the string's damping
        p = if p + 1 == n { 0 } else { p + 1 };
    }
    Ok(need)
}

// ── tests: every Zig test block of sounddsp.zig, with its own inputs and assertions ──

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motif_renders_the_frames_it_promised_and_muted_renders_none() {
        // 16384, not 8192: danger is 8640 frames at 48 kHz
        let mut buf = vec![0.0f32; 16384];
        for v in 0..EARCON_COUNT {
            let n = render_motif(v, 48000, &mut buf);
            assert_eq!(motif_frames(v, 48000), n);
        }
        assert_eq!(0usize, motif_frames(EARCON_MUTED, 48000));
        // and the negative sibling: the four that DO sound must not be empty
        assert!(motif_frames(EARCON_DANGER, 48000) > 0);
    }

    #[test]
    fn a_motif_starts_and_ends_at_silence() {
        let mut buf = vec![0.0f32; 8192];
        let n = render_motif(EARCON_INFO, 48000, &mut buf);
        assert!(n > 0);
        assert!((0.0f32 - buf[0]).abs() <= 1e-6);
        assert!(buf[n - 1].abs() < 0.02);
        // and it is LOUD in the middle, or "starts and ends quiet" would pass for a buffer of zeros
        let mut peak: f32 = 0.0;
        for &x in &buf[..n] {
            if x.abs() > peak {
                peak = x.abs();
            }
        }
        assert!(peak > 0.2);
    }

    #[test]
    fn rendering_in_chunks_gives_the_same_samples_as_rendering_at_once() {
        let mut whole_buf = vec![0.0f32; 8192];
        let n = render_motif(EARCON_DANGER, 44100, &mut whole_buf);
        assert!(n > 0);

        let mut chunk = [0.0f32; 37]; // deliberately a divisor of nothing
        let mut at: usize = 0;
        loop {
            let got = render_motif_range(EARCON_DANGER, 44100, at, &mut chunk);
            if got == 0 {
                break;
            }
            for i in 0..got {
                assert_eq!(whole_buf[at + i].to_bits(), chunk[i].to_bits());
            }
            at += got;
        }
        assert_eq!(n, at);
    }

    #[test]
    fn a_buffer_too_small_yields_nothing_rather_than_half_a_motif() {
        let mut small = [0.0f32; 4];
        assert_eq!(0usize, render_motif(EARCON_DANGER, 48000, &mut small));
        assert_eq!(0.0f32, small[0]);
    }

    #[test]
    fn a_pluck_renders_its_frames_starts_loud_and_decays() {
        let mut buf = vec![0.0f32; 48000];
        let n = render_pluck(220.0, 48000, 1.0, 0.996, &mut buf).expect("no host stop");
        assert_eq!(48000usize, n);
        let mut early: f32 = 0.0;
        let mut late: f32 = 0.0;
        for &x in &buf[0..4800] {
            early = early.max(x.abs());
        }
        for &x in &buf[43200..48000] {
            late = late.max(x.abs());
        }
        assert!(early > 0.3);
        assert!(late < early * 0.2);
    }

    #[test]
    fn a_plucks_period_is_the_period_asked_for_read_off_its_autocorrelation() {
        let mut buf = vec![0.0f32; 48000];
        let _ = render_pluck(200.0, 48000, 1.0, 0.999, &mut buf).expect("no host stop"); // wants a 240-frame period
        let mut best_lag: usize = 0;
        let mut best: f64 = -1e9;
        let mut lag: usize = 200;
        while lag <= 280 {
            let mut acc: f64 = 0.0;
            let mut i: usize = 12000;
            while i < 36000 {
                acc += f64::from(buf[i]) * f64::from(buf[i + lag]);
                i += 1;
            }
            if acc > best {
                best = acc;
                best_lag = lag;
            }
            lag += 1;
        }
        // N + 0.5 = 240 exactly, so the peak sits at 240 or its neighbour
        assert!((239..=241).contains(&best_lag));
    }

    #[test]
    fn a_pluck_refuses_a_period_that_does_not_fit_rather_than_aliasing_it() {
        let mut small = [0.0f32; 8];
        assert_eq!(Ok(0usize), render_pluck(220.0, 48000, 1.0, 0.996, &mut small));
        let mut buf = vec![0.0f32; 4800];
        assert_eq!(Ok(0usize), render_pluck(5.0, 48000, 0.1, 0.996, &mut buf)); // 9600-frame period
    }

    // Not a Zig test block: each Err case below was run against the Zig 0.15.2 ReleaseSafe build of sounddsp.zig at
    // 9f08c4dec, where the out-of-range ones stop the host ("integer part of floating point value out of bounds")
    // and the NaN ones pass the check as an unspecified integer; the controls answer there as here.
    #[test]
    fn where_the_zig_stops_the_host_the_rust_answers_err() {
        let mut buf = vec![0.25f32; 60000];
        assert!(pluck_frames(48000, 1e300).is_err());
        assert!(render_pluck(f64::INFINITY, 48000, 1.0, 0.996, &mut buf).is_err());
        assert!(render_pluck(1e-300, 48000, 1.0, 0.996, &mut buf).is_err());
        assert!(pluck_frames(48000, f64::NAN).is_err());
        assert!(render_pluck(f64::NAN, 48000, 1.0, 0.996, &mut buf).is_err());
        assert_eq!(Ok(0usize), pluck_frames(48000, -1.0));
        assert_eq!(Ok(0usize), render_pluck(200000.0, 48000, 1.0, 0.996, &mut buf));
    }
}
