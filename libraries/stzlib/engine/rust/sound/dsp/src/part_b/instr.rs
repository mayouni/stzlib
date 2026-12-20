//! soundinstr.zig in Rust -- MU1's instruments as arithmetic: the SPECS table, the pitch instruments (measureHz,
//! measureHzWide, readPitch, peakHz), the physical models (pluck, bow, the four mouths of one bore, two-operator FM,
//! the struck membrane and the kit), the self-tuning renderNote, the formant voice, the unguided pitch reader and the
//! PSOLA retune. Ported function for function from the Zig at 9f08c4dec: the same arithmetic in the same order, f64
//! where the Zig computes in f64 and f32 where it computes in f32, every conversion through `crate::num`.
//!
//! * The Zig's file-level vars are one process-wide `STATE`, set where and when the Zig sets them.
//! * Where the Zig's ReleaseSafe build would stop the host, the function answers `Err(HostStop)` naming the Zig place:
//!   note_frames, measure_hz, measure_hz_wide, read_pitch, peak_hz, render_note, render_vowel, detect_pitch, retune.
//!   A NaN reaching an @intFromFloat does not stop the Zig 0.15.2 build (its check lets NaN through as an unspecified
//!   integer) and is answered with the same Err.
//! * Zig folds an expression of untyped constants at comptime, in f128, and rounds once to f64. Where that value is not
//!   what the same expression gives evaluated in f64 step by step, the folded value is written as a literal, and says
//!   so (body resonance, lip, membrane snares); where both agree, the expression is kept.
//! * The transcendental functions (sin, cos, exp, ln, log2, powf, atan2) are Rust's f64 methods and may differ from
//!   the Zig's in the last bit -- and Zig's std.math.pow is Go's algorithm (exp-log for the fraction, repeated
//!   squaring for the integer part), which can differ by a few units in the last place. Every model's samples, every
//!   pitch reading and the tuning loop depend on them; the integer steps (the LCG, the delay indexing) do not.
//!   Measured against the Zig 0.15.2 ReleaseSafe build on x86-64 Windows: all twenty instruments' notes, the nine kit
//!   strokes, two glides, five vowels, a retune and its marks, measureHz, measureHzWide and detectPitch match the
//!   Zig to the bit; the flute's last_tuning_cents and one peakHz reading differ in their last bits.

use super::dsp::HostStop;
use crate::num::{f32_of, f64_of_usize, usize_trunc};
use std::sync::{Mutex, MutexGuard};
use stz_zmath::ZigMath;

const PI: f64 = std::f64::consts::PI;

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

/// A u32 as an index (usize holds every u32 on every target this crate builds for).
fn idx(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// std.math.clamp of a float: @max(lower, @min(val, upper)) -- a NaN answers `upper`, as Zig's @min answers its other
/// operand. Zig's clamp also asserts lower <= upper; every bound here is a constant pair or lc -/+ 400 with lc finite.
fn clamp(val: f64, lower: f64, upper: f64) -> f64 {
    lower.max(val.min(upper))
}

// ── engines, mouths, pitch classes ──────────────────────────────────────────

/// ENGINE_PLUCK
pub const ENGINE_PLUCK: u32 = 0;
/// ENGINE_BOW
pub const ENGINE_BOW: u32 = 1;
/// ENGINE_WIND
pub const ENGINE_WIND: u32 = 2;
/// ENGINE_FM
pub const ENGINE_FM: u32 = 3;
/// ENGINE_MEMBRANE
pub const ENGINE_MEMBRANE: u32 = 4;

/// MOUTH_SINGLE_REED
pub const MOUTH_SINGLE_REED: u32 = 0;
/// MOUTH_DOUBLE_REED
pub const MOUTH_DOUBLE_REED: u32 = 1;
/// MOUTH_LIP
pub const MOUTH_LIP: u32 = 2;
/// MOUTH_JET
pub const MOUTH_JET: u32 = 3;

/// PITCH_HARMONIC: held to 2 cents.
pub const PITCH_HARMONIC: u32 = 0;
/// PITCH_INHARMONIC: a pitch the ear infers from modes or a bar.
pub const PITCH_INHARMONIC: u32 = 1;
/// PITCH_NONE: hats, snares, frame-drum buzz.
pub const PITCH_NONE: u32 = 2;

/// Spec: one instrument -- its name, its honest fallback name, its engine and the engine's parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    /// Spec.name
    pub name: &'static [u8],
    /// Spec.honest: the name it ships under if the author's ear says the real name is a lie.
    pub honest: &'static [u8],
    /// Spec.engine
    pub engine: u32,
    /// Spec.pitch
    pub pitch: u32,
    /// Spec.tail: seconds rendered after the hold.
    pub tail: f64,
    /// Spec.lo
    pub lo: f64,
    /// Spec.hi
    pub hi: f64,
    /// Spec.decay: loss per pass round the loop (pluck).
    pub decay: f64,
    /// Spec.bright: 1 = a white-noise pluck; lower = finger or plectrum.
    pub bright: f64,
    /// Spec.hammer
    pub hammer: bool,
    /// Spec.body: a body or gourd resonance in Hz; 0 = none.
    pub body: f64,
    /// Spec.mouth (wind)
    pub mouth: u32,
    /// Spec.noise (wind and bow)
    pub noise: f64,
    /// Spec.vibrato (wind and bow)
    pub vibrato: f64,
    /// Spec.pair_cents: a second, detuned voice.
    pub pair_cents: f64,
    /// Spec.ratio (fm)
    pub ratio: f64,
    /// Spec.index (fm)
    pub index: f64,
    /// Spec.index_decay (fm)
    pub index_decay: f64,
    /// Spec.amp_decay (fm)
    pub amp_decay: f64,
    /// Spec.attack (fm)
    pub attack: f64,
    /// Spec.sustained (fm)
    pub sustained: bool,
    /// Spec.tine (fm)
    pub tine: f64,
    /// Spec.kind (membrane): 0 hand drum, 1 frame drum with snares, 2 drum kit.
    pub kind: u32,
    /// Spec.tau (membrane)
    pub tau: f64,
}

/// Spec's field defaults (name, honest and engine have none in the Zig; every entry of SPECS sets them).
const BASE: Spec = Spec {
    name: b"",
    honest: b"",
    engine: ENGINE_PLUCK,
    pitch: PITCH_HARMONIC,
    tail: 0.25,
    lo: 40.0,
    hi: 2000.0,
    decay: 0.996,
    bright: 1.0,
    hammer: false,
    body: 0.0,
    mouth: 0,
    noise: 0.2,
    vibrato: 0.0,
    pair_cents: 0.0,
    ratio: 1.0,
    index: 1.0,
    index_decay: 0.0,
    amp_decay: 0.0,
    attack: 0.002,
    sustained: false,
    tine: 0.0,
    kind: 0,
    tau: 0.3,
};

/// SPECS: the twenty, in the plan's order -- twelve general, four Tunisian, four Nigerien.
pub static SPECS: [Spec; 20] = [
    Spec { name: b"piano", honest: b"hammeredstring", engine: ENGINE_PLUCK, hammer: true, decay: 0.998, bright: 0.55, tail: 0.4, lo: 55.0, hi: 2000.0, ..BASE },
    Spec { name: b"guitar", honest: b"pluckedstring", engine: ENGINE_PLUCK, decay: 0.996, bright: 0.8, body: 110.0, lo: 80.0, hi: 1200.0, ..BASE },
    Spec { name: b"harp", honest: b"ringingstring", engine: ENGINE_PLUCK, decay: 0.999, bright: 0.6, tail: 0.8, lo: 55.0, hi: 2000.0, ..BASE },
    Spec { name: b"bell", honest: b"fmbell", engine: ENGINE_FM, pitch: PITCH_INHARMONIC, ratio: 1.4, index: 6.0, index_decay: 1.5, amp_decay: 0.9, tail: 2.5, lo: 100.0, hi: 2000.0, ..BASE },
    Spec { name: b"epiano", honest: b"fmkeys", engine: ENGINE_FM, ratio: 1.0, index: 1.8, index_decay: 5.0, amp_decay: 1.2, tine: 0.12, tail: 0.6, lo: 40.0, hi: 2000.0, ..BASE },
    Spec { name: b"brass", honest: b"fmbrass", engine: ENGINE_FM, ratio: 1.0, index: 3.5, attack: 0.06, sustained: true, tail: 0.2, lo: 60.0, hi: 1000.0, ..BASE },
    Spec { name: b"flute", honest: b"jetpipe", engine: ENGINE_WIND, mouth: MOUTH_JET, noise: 0.15, vibrato: 0.05, tail: 0.15, lo: 250.0, hi: 2000.0, ..BASE },
    Spec { name: b"oud", honest: b"darkpluck", engine: ENGINE_PLUCK, decay: 0.994, bright: 0.45, body: 150.0, lo: 70.0, hi: 700.0, ..BASE },
    Spec { name: b"koto", honest: b"brightpluck", engine: ENGINE_PLUCK, decay: 0.997, bright: 0.95, lo: 100.0, hi: 1200.0, ..BASE },
    Spec { name: b"kora", honest: b"gourdpluck", engine: ENGINE_PLUCK, decay: 0.998, bright: 0.7, body: 200.0, tail: 0.6, lo: 80.0, hi: 1000.0, ..BASE },
    Spec { name: b"metallophone", honest: b"fmbar", engine: ENGINE_FM, pitch: PITCH_INHARMONIC, ratio: 2.76, index: 1.2, index_decay: 3.0, amp_decay: 1.1, tail: 1.5, lo: 150.0, hi: 1500.0, ..BASE },
    Spec { name: b"drumkit", honest: b"synthkit", engine: ENGINE_MEMBRANE, pitch: PITCH_NONE, kind: 2, tail: 0.0, lo: 40.0, hi: 400.0, ..BASE },
    Spec { name: b"mezwed", honest: b"twinreedpipe", engine: ENGINE_WIND, mouth: MOUTH_SINGLE_REED, noise: 0.08, vibrato: 0.0, pair_cents: 12.0, tail: 0.15, lo: 200.0, hi: 900.0, ..BASE },
    Spec { name: b"zokra", honest: b"shawm", engine: ENGINE_WIND, mouth: MOUTH_DOUBLE_REED, noise: 0.1, vibrato: 0.0, tail: 0.15, lo: 200.0, hi: 1200.0, ..BASE },
    Spec { name: b"darbouka", honest: b"gobletdrum", engine: ENGINE_MEMBRANE, pitch: PITCH_INHARMONIC, kind: 0, tau: 0.3, tail: 0.0, lo: 80.0, hi: 400.0, ..BASE },
    Spec { name: b"bendir", honest: b"snaredframe", engine: ENGINE_MEMBRANE, pitch: PITCH_NONE, kind: 1, tau: 0.45, tail: 0.0, lo: 50.0, hi: 250.0, ..BASE },
    Spec { name: b"kakaki", honest: b"liptrumpet", engine: ENGINE_WIND, mouth: MOUTH_LIP, noise: 0.0, tail: 0.15, lo: 60.0, hi: 400.0, ..BASE },
    Spec { name: b"sarewa", honest: b"breathyflute", engine: ENGINE_WIND, mouth: MOUTH_JET, noise: 0.35, vibrato: 0.02, tail: 0.15, lo: 250.0, hi: 1500.0, ..BASE },
    Spec { name: b"imzad", honest: b"bowedstring", engine: ENGINE_BOW, vibrato: 0.004, tail: 0.25, lo: 150.0, hi: 1000.0, ..BASE },
    Spec { name: b"kalangu", honest: b"talkingdrum", engine: ENGINE_MEMBRANE, pitch: PITCH_INHARMONIC, kind: 0, tau: 0.5, tail: 0.0, lo: 70.0, hi: 400.0, ..BASE },
];

/// count: how many instruments SPECS holds.
pub fn count() -> u32 {
    u32::try_from(SPECS.len()).unwrap_or(u32::MAX)
}

/// indexOf: the instrument's index by a case-insensitive (ASCII) name; -1 when there is no such instrument.
pub fn index_of(name: &[u8]) -> i32 {
    for (i, s) in SPECS.iter().enumerate() {
        if s.name.eq_ignore_ascii_case(name) {
            return i32::try_from(i).unwrap_or(-1);
        }
    }
    -1
}

/// The spec of instrument `inst`, or None for `inst >= SPECS.len`.
fn spec_of(inst: u32) -> Option<&'static Spec> {
    SPECS.get(idx(inst))
}

// ── refusal reasons, readable after a render returns 0 ─────────────────────

/// R_OK
pub const R_OK: u32 = 0;
/// R_UNKNOWN
pub const R_UNKNOWN: u32 = 1;
/// R_RANGE
pub const R_RANGE: u32 = 2;
/// R_GLIDE
pub const R_GLIDE: u32 = 3;
/// R_ARGS
pub const R_ARGS: u32 = 4;
/// R_VARIANT
pub const R_VARIANT: u32 = 5;
/// R_BUFFER
pub const R_BUFFER: u32 = 6;
/// R_SILENT
pub const R_SILENT: u32 = 7;

/// soundinstr.zig's file-level vars, process-wide: last_reason, last_raw_cents, last_tuning_cents, last_clarity,
/// last_retune_marks, last_retune_from_hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// last_reason: why the last render returned 0 (an R_ code).
    pub last_reason: u32,
    /// last_raw_cents: how far the untuned model was from the pitch asked for, in cents.
    pub last_raw_cents: f64,
    /// last_tuning_cents: the correction the self-tuning applied, in cents (0 for FM and membrane).
    pub last_tuning_cents: f64,
    /// last_clarity: how periodic the last detectPitch window was, 0..1.
    pub last_clarity: f64,
    /// last_retune_marks: how many periods the last retune found.
    pub last_retune_marks: usize,
    /// last_retune_from_hz: the last retuned syllable's own pitch, at its voiced middle.
    pub last_retune_from_hz: f64,
}

/// soundinstr.zig's file-level vars, with their initial values, behind one process-wide lock.
pub static STATE: Mutex<State> = Mutex::new(State {
    last_reason: R_OK,
    last_raw_cents: 0.0,
    last_tuning_cents: 0.0,
    last_clarity: 0.0,
    last_retune_marks: 0,
    last_retune_from_hz: 0.0,
});

/// The file-level vars, locked (taken back when poisoned).
pub fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// reasonText: the words of a refusal reason; "" for R_OK and any other code.
pub fn reason_text(r: u32) -> &'static str {
    match r {
        R_UNKNOWN => "no instrument with that index",
        R_RANGE => "that pitch is outside this instrument's range",
        R_GLIDE => "this instrument cannot glide: a pluck and an FM voice hold one pitch",
        R_ARGS => "hold must be 0..60 s and velocity 0..1",
        R_VARIANT => "that stroke is not one this instrument has",
        R_BUFFER => "the buffer is smaller than the note",
        R_SILENT => {
            "the model did not sound -- a waveguide that fails to oscillate is refused, not returned as silence"
        }
        _ => "",
    }
}

// ── sizes ───────────────────────────────────────────────────────────────────

/// noteFrames: the frames a note of `hold` seconds occupies, tail included; 0 for no such instrument or hold <= 0.
/// Err where the Zig would stop: (hold + tail) * rate past usize (hold is not bounded here; renderNote bounds it).
pub fn note_frames(inst: u32, rate: u32, hold: f64) -> Result<usize, HostStop> {
    let Some(s) = spec_of(inst) else {
        return Ok(0);
    };
    if !(hold > 0.0) {
        return Ok(0);
    }
    to_usize((hold + s.tail) * f64::from(rate), "noteFrames: @intFromFloat((hold + tail) * rate) past usize")
}

/// scratchFrames: the scratch a self-tuning render needs for its probe notes, 1.2 s.
pub fn scratch_frames(rate: u32) -> usize {
    // 1.2 * rate < 2^33: in range for every rate
    whole(1.2 * f64::from(rate))
}

/// wanders: does this instrument's pitch move on purpose? Then it is read as an average of many readings.
pub fn wanders(s: &Spec) -> bool {
    s.vibrato > 0.001 || s.noise >= 0.3
}

/// READ_FROM_S: where the tuner's first reading starts, in seconds.
pub const READ_FROM_S: f64 = 0.25;
/// READ_COUNT: how many readings an averaged reading takes.
pub const READ_COUNT: usize = 16;
/// READ_STEP: frames between two averaged readings (50 ms at 48 kHz).
pub const READ_STEP: usize = 2400;

// ── the finer pitch instrument ──────────────────────────────────────────────

/// MEASURE_WINDOW: the frames one McLeod reading sums over.
pub const MEASURE_WINDOW: usize = 4096;
/// The most lags one search may hold; a wider search is refused (answers 0), never cut.
const MAX_LAGS: usize = 4096;

/// The normalised square difference at the lags lo..lo+n over MEASURE_WINDOW frames from `from`, as measureHz and
/// measureHzWide each compute it in their own loop. The caller has checked from + MEASURE_WINDOW + lo + n + 1 <= len.
fn nsdf_window(x: &[f32], from: usize, lo: usize, n: usize) -> Vec<f64> {
    let mut nsdf = vec![0.0f64; n];
    let xa = &x[from..from + MEASURE_WINDOW];
    for (j, slot) in nsdf.iter_mut().enumerate() {
        let l = lo + j;
        let xb = &x[from + l..from + l + MEASURE_WINDOW];
        let mut acf: f64 = 0.0;
        let mut m: f64 = 0.0;
        for (&pa, &pb) in xa.iter().zip(xb) {
            let a = f64::from(pa);
            let b = f64::from(pb);
            acf += a * b;
            m += a * a + b * b;
        }
        *slot = if m > 0.0 { 2.0 * acf / m } else { 0.0 };
    }
    nsdf
}

/// from + MEASURE_WINDOW + hi + 2, in the Zig's order, or the stop its overflow would be.
fn window_end(from: usize, hi: usize, place: &'static str) -> Result<usize, HostStop> {
    from.checked_add(MEASURE_WINDOW)
        .and_then(|v| v.checked_add(hi))
        .and_then(|v| v.checked_add(2))
        .ok_or(HostStop(place))
}

/// measureHz: McLeod's normalised square difference between 0.8 and 1.25 of the expected period, octave-guarded at a
/// half and a third of the lag, the peak refined by a parabola; 0 for no measurement. Err where the Zig would stop:
/// hz_guess so small that rate / hz_guess is past usize, or from + MEASURE_WINDOW + hi + 2 overflowing usize.
pub fn measure_hz(x: &[f32], rate: u32, from: usize, hz_guess: f64) -> Result<f64, HostStop> {
    if !(hz_guess > 0.0) {
        return Ok(0.0);
    }
    let ratef = f64::from(rate);
    let period = ratef / hz_guess;
    let lo = to_usize((period * 0.8).floor(), "measureHz: @intFromFloat(@floor(period * 0.8)) past usize")?;
    let hi = to_usize((period * 1.25).ceil(), "measureHz: @intFromFloat(@ceil(period * 1.25)) past usize")?;
    // lo >= 2 is checked first, and floor(0.8 p) <= ceil(1.25 p): hi - lo + 1 cannot overflow
    if lo < 2 || hi - lo + 1 > MAX_LAGS {
        return Ok(0.0);
    }
    if window_end(from, hi, "measureHz: from + MEASURE_WINDOW + hi + 2 overflows usize")? > x.len() {
        return Ok(0.0);
    }
    let nsdf = nsdf_window(x, from, lo, hi - lo + 1);
    let mut best: usize = 0;
    let mut k: usize = 1;
    while k <= hi - lo {
        if nsdf[k] > nsdf[best] {
            best = k;
        }
        k += 1;
    }
    if best == 0 || best == hi - lo {
        return Ok(0.0); // on the edge: not a measurement
    }
    if nsdf[best] < 0.3 {
        return Ok(0.0); // no periodicity worth the name
    }
    let lag = lo + best;
    for div in [2usize, 3] {
        let sub = lag / div;
        if sub < 2 {
            continue;
        }
        let mut acf: f64 = 0.0;
        let mut m: f64 = 0.0;
        let xa = &x[from..from + MEASURE_WINDOW];
        let xb = &x[from + sub..from + sub + MEASURE_WINDOW];
        for (&pa, &pb) in xa.iter().zip(xb) {
            let a = f64::from(pa);
            let b = f64::from(pb);
            acf += a * b;
            m += a * a + b * b;
        }
        let ns = if m > 0.0 { 2.0 * acf / m } else { 0.0 };
        if ns > 0.9 * nsdf[best] {
            return Ok(0.0); // it repeats sooner: not this pitch
        }
    }
    let a = nsdf[best - 1];
    let b = nsdf[best];
    let c = nsdf[best + 1];
    let den = a - 2.0 * b + c;
    let delta = if den != 0.0 { 0.5 * (a - c) / den } else { 0.0 };
    Ok(ratef / (f64_of_usize(lo + best) + delta))
}

/// measureHzWide: the first reading -- lags from half to twice the expected period, and the first peak within 0.9 of
/// the highest. Err where the Zig would stop, as measure_hz.
pub fn measure_hz_wide(x: &[f32], rate: u32, from: usize, hz_guess: f64) -> Result<f64, HostStop> {
    if !(hz_guess > 0.0) {
        return Ok(0.0);
    }
    let ratef = f64::from(rate);
    let period = ratef / hz_guess;
    let lo = to_usize((period * 0.5).floor(), "measureHzWide: @intFromFloat(@floor(period * 0.5)) past usize")?;
    let hi = to_usize((period * 2.0).ceil(), "measureHzWide: @intFromFloat(@ceil(period * 2.0)) past usize")?;
    // lo >= 2 is checked first, and floor(0.5 p) <= ceil(2 p): hi - lo + 1 cannot overflow
    if lo < 2 || hi - lo + 1 > MAX_LAGS {
        return Ok(0.0);
    }
    if window_end(from, hi, "measureHzWide: from + MEASURE_WINDOW + hi + 2 overflows usize")? > x.len() {
        return Ok(0.0);
    }
    let n = hi - lo + 1;
    let nsdf = nsdf_window(x, from, lo, n);
    let mut top: f64 = 0.0;
    for &v in &nsdf {
        top = top.max(v);
    }
    if top < 0.3 {
        return Ok(0.0);
    }
    let mut k: usize = 1;
    while k + 1 < n {
        if nsdf[k] >= nsdf[k - 1] && nsdf[k] >= nsdf[k + 1] && nsdf[k] >= 0.9 * top {
            break;
        }
        k += 1;
    }
    if k + 1 >= n {
        return Ok(0.0);
    }
    let a = nsdf[k - 1];
    let b = nsdf[k];
    let c = nsdf[k + 1];
    let den = a - 2.0 * b + c;
    let delta = if den != 0.0 { 0.5 * (a - c) / den } else { 0.0 };
    Ok(ratef / (f64_of_usize(lo + k) + delta))
}

/// readPitch: the tuner's reading -- wide or narrow, and for a pitch that wanders the log-average of READ_COUNT
/// readings READ_STEP apart (0 when fewer than three quarters read). Err where the Zig would stop: a stop of the
/// measurement, or from + k * READ_STEP overflowing usize.
pub fn read_pitch(x: &[f32], rate: u32, from: usize, hz: f64, averaged: bool, wide: bool) -> Result<f64, HostStop> {
    if !averaged {
        return if wide { measure_hz_wide(x, rate, from, hz) } else { measure_hz(x, rate, from, hz) };
    }
    let mut acc: f64 = 0.0;
    let mut got: f64 = 0.0;
    for k in 0..READ_COUNT {
        let at = from
            .checked_add(k * READ_STEP)
            .ok_or(HostStop("readPitch: from + k * READ_STEP overflows usize"))?;
        let v = if wide { measure_hz_wide(x, rate, at, hz)? } else { measure_hz(x, rate, at, hz)? };
        if v > 0.0 {
            acc += (v / hz).zlog2();
            got += 1.0;
        }
    }
    if got < f64_of_usize(READ_COUNT * 3 / 4) {
        return Ok(0.0); // mostly unreadable: not a measurement
    }
    Ok(hz * 2.0f64.zpow(acc / got))
}

// ── the spectral instrument, for sounds that are not harmonic ──────────────

/// peakHz: the spectrum evaluated directly at 241 frequencies within +-span of the guess, under a Hann window, the
/// peak refined by a parabola through the log magnitudes; 0 when the peak is outside the span. Err where the Zig
/// would stop: from + window overflowing usize.
pub fn peak_hz(x: &[f32], rate: u32, from: usize, window: usize, hz_guess: f64, span: f64) -> Result<f64, HostStop> {
    if !(hz_guess > 0.0) || window < 256 {
        return Ok(0.0);
    }
    let end = from.checked_add(window).ok_or(HostStop("peakHz: from + window overflows usize"))?;
    if end > x.len() {
        return Ok(0.0);
    }
    let ratef = f64::from(rate);
    const STEPS: usize = 240;
    let stepsf = f64_of_usize(STEPS);
    let mut mag = [0.0f64; STEPS + 1];
    let seg = &x[from..end];
    let wm1 = f64_of_usize(window - 1);
    for (k, slot) in mag.iter_mut().enumerate() {
        let f = hz_guess * (1.0 - span + 2.0 * span * f64_of_usize(k) / stepsf);
        let w = 2.0 * PI * f / ratef;
        let mut re: f64 = 0.0;
        let mut im: f64 = 0.0;
        let mut cr: f64 = 1.0;
        let mut ci: f64 = 0.0;
        let rr = w.zcos();
        let ri = -w.zsin();
        for (i, &xi) in seg.iter().enumerate() {
            let hann = 0.5 - 0.5 * (2.0 * PI * f64_of_usize(i) / wm1).zcos();
            let v: f64 = hann * f64::from(xi);
            re += v * cr;
            im += v * ci;
            let nr = cr * rr - ci * ri;
            ci = cr * ri + ci * rr;
            cr = nr;
        }
        *slot = ((re * re + im * im).sqrt() + 1e-30).zln();
    }
    let mut best: usize = 0;
    for k in 1..=STEPS {
        if mag[k] > mag[best] {
            best = k;
        }
    }
    if best == 0 || best == STEPS {
        return Ok(0.0); // the peak is outside the span
    }
    let a = mag[best - 1];
    let b = mag[best];
    let c = mag[best + 1];
    let den = a - 2.0 * b + c;
    let delta = if den != 0.0 { 0.5 * (a - c) / den } else { 0.0 };
    let kk = f64_of_usize(best) + delta;
    Ok(hz_guess * (1.0 - span + 2.0 * span * kk / stepsf))
}

// ── shared parts ────────────────────────────────────────────────────────────

/// Lcg: the fixed noise sequence every model shares, so both tiers render the same noise to the bit.
struct Lcg {
    s: u32,
}

impl Lcg {
    /// Lcg{}: the default seed.
    fn new() -> Lcg {
        Lcg { s: 0x2545_F491 }
    }

    /// Lcg.next: the next value in -1..1.
    fn next(&mut self) -> f32 {
        self.s = self.s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // s >> 8 < 2^24: exact in f32, as Zig's @floatFromInt
        (f32_of(f64::from(self.s >> 8)) / 8_388_608.0) - 1.0
    }
}

/// MAXD: a delay line's length, a power of two so the wrap is a mask.
const MAXD: usize = 4096;

/// Delay: STK's DelayL -- `tick` writes the input and returns the sample `d` behind it, linearly interpolated.
struct Delay {
    buf: Vec<f32>,
    w: usize,
    last: f32,
}

impl Delay {
    /// Delay{}: silent.
    fn new() -> Delay {
        Delay { buf: vec![0.0f32; MAXD], w: 0, last: 0.0 }
    }

    /// Delay.tick
    fn tick(&mut self, input: f64, d: f64) -> f32 {
        self.buf[self.w] = f32_of(input);
        // @max and @min answer their other operand for a NaN, so dd is in [1, MAXD - 2] for every d
        let dd = f64::max(1.0, f64::min(d, f64_of_usize(MAXD - 2)));
        let di = whole(dd.floor());
        let fr = f32_of(dd - dd.floor());
        let a = self.buf[(self.w + MAXD - di) & (MAXD - 1)];
        let b = self.buf[(self.w + MAXD - di - 1) & (MAXD - 1)];
        let o = a + (b - a) * fr;
        self.w = (self.w + 1) & (MAXD - 1);
        self.last = o;
        o
    }
}

/// hzAt: a glide in log frequency, so equal times cover equal musical intervals.
fn hz_at(hz0: f64, hz1: f64, t: f64, hold: f64) -> f64 {
    if hz1 == hz0 || !(hold > 0.0) {
        return hz0;
    }
    let u = f64::min(1.0, f64::max(0.0, t / hold));
    hz0 * (u * (hz1 / hz0).zln()).zexp()
}

/// bodyResonance: a two-pole body or gourd resonance, mixed back into the signal.
fn body_resonance(out: &mut [f32], fhz: f64, rate: u32, mix: f64) {
    let w = 2.0 * PI * fhz / f64::from(rate);
    // r = 0.985, an untyped constant: Zig folds -2.0 * r, r * r and (1.0 - r * r) * 0.5 at comptime and rounds once.
    // -2.0 * r and r * r agree with f64 step by step; (1.0 - r * r) * 0.5 does not (0.014887499999999998), so it is
    // written as the folded value.
    let a1 = -2.0 * 0.985 * w.zcos();
    let a2: f64 = 0.985 * 0.985;
    let b0: f64 = 0.0148875;
    let mut y1: f64 = 0.0;
    let mut y2: f64 = 0.0;
    for o in out.iter_mut() {
        let x = f64::from(*o);
        let y = b0 * x - a1 * y1 - a2 * y2;
        y2 = y1;
        y1 = y;
        *o = f32_of(x + mix * y);
    }
}

// ── PLUCK: Karplus-Strong with an allpass fractional delay ──────────────────

/// rawPluck: the loop is N whole samples plus half a sample for the average plus an allpass's d in [0.5, 1.5).
fn raw_pluck(s: &Spec, hz: f64, hold_f: usize, vel: f64, rate: u32, out: &mut [f32]) -> Result<bool, HostStop> {
    let ratef = f64::from(rate);
    let p_len = ratef / hz;
    let nf = (p_len - 1.0).floor();
    if nf < 2.0 || nf >= f64_of_usize(MAXD) {
        return Ok(false);
    }
    // a NaN period passes the test above, as in the Zig, whose @intFromFloat then answers an unspecified integer
    // (unreachable: renderNote's range check keeps hz finite and positive)
    let n_len = to_usize(nf, "rawPluck: @intFromFloat(@floor(rate / hz - 1)) of NaN")?;
    let d = p_len - 0.5 - nf;
    let cc: f64 = (1.0 - d) / (1.0 + d);

    let mut line = vec![0.0f32; MAXD];
    let mut rng = Lcg::new();
    let mut lp: f32 = 0.0;
    let br = f32_of(clamp(s.bright * (0.6 + 0.4 * vel), 0.05, 1.0));
    let nf_len = f64_of_usize(n_len);
    for (i, slot) in line.iter_mut().take(n_len).enumerate() {
        let mut x = rng.next();
        if s.hammer {
            // a felt hammer: a smooth bump struck at a seventh of the string
            let pos = f64_of_usize(i) / nf_len;
            let w = 0.12;
            let cpos = 1.0 / 7.0;
            let mut bump: f64 = 0.0;
            if (pos - cpos).abs() < w {
                bump = 0.5 * (1.0 + (PI * (pos - cpos) / w).zcos());
            }
            x = f32_of(bump * 1.6 + 0.15 * f64::from(x));
        }
        lp += br * (x - lp);
        *slot = lp;
    }
    // remove the excitation's mean, or the string rings about an offset
    let mut mean: f32 = 0.0;
    for &v in line.iter().take(n_len) {
        mean += v;
    }
    // n_len < 4096: exact in f32
    mean /= f32_of(nf_len);
    for v in line.iter_mut().take(n_len) {
        *v -= mean;
    }

    let mut p: usize = 0;
    let mut prev: f32 = 0.0;
    let mut apx: f64 = 0.0;
    let mut apy: f64 = 0.0;
    let dh = f32_of(s.decay);
    for (f, o) in out.iter_mut().enumerate() {
        let cur = line[p];
        let avg = 0.5 * (cur + prev);
        prev = cur;
        // after the hold the string is DAMPED rather than cut, which would be a click
        let dmp: f32 = if f < hold_f { dh } else { 0.93 };
        // an f32 product, widened
        let x = f64::from(dmp * avg);
        let y = cc * x + apx - cc * apy;
        apx = x;
        apy = y;
        line[p] = f32_of(y);
        p += 1;
        if p == n_len {
            p = 0;
        }
        *o = cur;
    }
    if s.body > 0.0 {
        body_resonance(out, s.body, rate, 0.6);
    }
    Ok(true)
}

// ── BOW: STK's Bowed, a string excited by stick-slip friction ───────────────

/// BOW_SLOPE: slope 2 holds the fundamental where STK's 3 breaks to the octave from about 600 Hz.
const BOW_SLOPE: f64 = 2.0;

/// bowTable
fn bow_table(v: f64) -> f64 {
    let s = (v + 0.001) * BOW_SLOPE;
    let o = 1.0 / (s.abs() + 0.75).zpow(4.0);
    clamp(o, 0.01, 0.98)
}

/// rawBow
#[allow(clippy::too_many_arguments)]
fn raw_bow(s: &Spec, hz0: f64, hz1: f64, hold: f64, vel: f64, rate: u32, out: &mut [f32]) -> Result<bool, HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "rawBow: @intFromFloat(hold * rate) past usize")?;
    let mut neck = Delay::new();
    let mut bridge = Delay::new();
    // beta = 0.127236, an untyped constant: Zig folds 1.0 - beta at comptime; f64 step by step agrees (0.872764)
    let beta: f64 = 0.127236;
    let one_minus_beta: f64 = 1.0 - 0.127236;
    // 0.2 * 22050.0 is folded at comptime: 4410 exactly, as f64 step by step gives
    let sp = 0.75 - 0.2 * 22050.0 / ratef;
    let mut sfy: f64 = 0.0;
    let maxv = 0.03 + 0.2 * vel;
    let atk = vel * 0.001;
    let rel = 1.0 / (0.01 * ratef);
    let mut env: f64 = 0.0;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let mut hz = hz_at(hz0, hz1, t, hold);
        if s.vibrato > 0.0 {
            hz *= 1.0 + s.vibrato * (2.0 * PI * 5.5 * t).zsin();
        }
        let mut base = ratef / hz - 4.0;
        if base < 0.3 {
            base = 0.3;
        }
        if f < hold_f {
            env = f64::min(1.0, env + atk);
        } else {
            env = f64::max(0.0, env - rel);
        }
        let bowv = maxv * env;
        sfy = 0.95 * (1.0 - sp) * f64::from(bridge.last) + sp * sfy;
        let br = -sfy;
        let nr: f64 = -f64::from(neck.last);
        let sv = br + nr;
        let dv = bowv - sv;
        let nv = dv * bow_table(dv);
        let _ = neck.tick(br + nv, base * one_minus_beta);
        let _ = bridge.tick(nr + nv, base * beta);
        *o = bridge.last;
    }
    Ok(true)
}

// ── WIND: one bore, four mouths ─────────────────────────────────────────────

/// reedTable
fn reed_table(pd: f64, offset: f64, slope: f64) -> f64 {
    clamp(offset + slope * pd, -1.0, 1.0)
}

/// jetTable
fn jet_table(x: f64) -> f64 {
    clamp(x * (x * x - 1.0), -1.0, 1.0)
}

/// Zig's @mod of floats: the remainder with the sign of the denominator.
fn float_mod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && ((r < 0.0) != (b < 0.0)) { r + b } else { r }
}

/// addSingleReed: a single reed on a cylinder (STK Clarinet); adds into `out`.
#[allow(clippy::too_many_arguments)]
fn add_single_reed(
    s: &Spec,
    hz0: f64,
    hz1: f64,
    detune: f64,
    hold: f64,
    vel: f64,
    rate: u32,
    out: &mut [f32],
) -> Result<(), HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "addSingleReed: @intFromFloat(hold * rate) past usize")?;
    let mut dl = Delay::new();
    let mut fx1: f64 = 0.0;
    let seed = to_usize(
        float_mod(detune * 1000.0, 65536.0),
        "addSingleReed: @intFromFloat(@mod(detune * 1000, 65536)) of NaN",
    )?;
    let seed = u32::try_from(seed).map_err(|_| HostStop("addSingleReed: the seed past u32"))?;
    let mut rng = Lcg { s: seed.wrapping_add(7) };
    let target = 0.55 + 0.3 * vel;
    let up = vel * 0.005;
    let down = vel * 0.01;
    let mut env: f64 = 0.0;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let hz = hz_at(hz0, hz1, t, hold) * detune;
        if f < hold_f {
            env = f64::min(target, env + up);
        } else {
            env = f64::max(0.0, env - down);
        }
        let mut breath = env;
        breath += breath * s.noise * f64::from(rng.next());
        breath += breath * s.vibrato * (2.0 * PI * 5.735 * t).zsin();
        let x: f64 = f64::from(dl.last);
        let filt = 0.5 * x + 0.5 * fx1;
        fx1 = x;
        let pd = -0.95 * filt - breath;
        let d = ratef / hz * 0.5 - 0.5 - 1.0;
        *o += dl.tick(breath + pd * reed_table(pd, 0.7, -0.3), d);
    }
    Ok(())
}

/// rawDoubleReed: a double reed on a cone (STK Saxofony).
#[allow(clippy::too_many_arguments)]
fn raw_double_reed(s: &Spec, hz0: f64, hz1: f64, hold: f64, vel: f64, rate: u32, out: &mut [f32]) -> Result<(), HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "rawDoubleReed: @intFromFloat(hold * rate) past usize")?;
    let mut d0 = Delay::new();
    let mut d1 = Delay::new();
    let mut fx1: f64 = 0.0;
    let mut rng = Lcg::new();
    let target = 0.55 + 0.3 * vel;
    let up = vel * 0.005;
    let down = vel * 0.01;
    let mut env: f64 = 0.0;
    // pos = 0.2, an untyped constant: Zig folds 1.0 - pos at comptime; f64 step by step agrees (0.8)
    let pos: f64 = 0.2;
    let one_minus_pos: f64 = 1.0 - 0.2;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let hz = hz_at(hz0, hz1, t, hold);
        if f < hold_f {
            env = f64::min(target, env + up);
        } else {
            env = f64::max(0.0, env - down);
        }
        let mut breath = env;
        breath += breath * s.noise * f64::from(rng.next());
        breath += breath * s.vibrato * (2.0 * PI * 5.735 * t).zsin();
        let dtot = ratef / hz - 0.5 - 1.0;
        let x: f64 = f64::from(d0.last);
        let filt = 0.5 * x + 0.5 * fx1;
        fx1 = x;
        let temp = -0.95 * filt;
        let outv = temp - f64::from(d1.last);
        let pd = breath - outv;
        let _ = d1.tick(temp, pos * dtot);
        let _ = d0.tick(breath - pd * reed_table(pd, 0.7, 0.3) - temp, one_minus_pos * dtot);
        *o = f32_of(outv);
    }
    Ok(())
}

/// LIP_REST: the lips' rest opening, which they oscillate about.
const LIP_REST: f64 = 0.7;
/// LIP_GAIN: the band-pass's input gain.
const LIP_GAIN: f64 = 16.0;

/// rawLip: lips as the reed, after STK's Brass, with a rest opening; the tube carries the tuner's correction.
#[allow(clippy::too_many_arguments)]
fn raw_lip(
    _s: &Spec,
    hz0: f64,
    hz1: f64,
    hold: f64,
    vel: f64,
    rate: u32,
    out: &mut [f32],
    tube_c: f64,
) -> Result<(), HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "rawLip: @intFromFloat(hold * rate) past usize")?;
    let mut dl = Delay::new();
    let mut x1: f64 = 0.0;
    let mut x2: f64 = 0.0;
    let mut y1: f64 = 0.0;
    let mut y2: f64 = 0.0;
    let mut dcx: f64 = 0.0;
    let mut dcy: f64 = 0.0;
    let atk = vel * 0.001;
    let rel = 1.0 / (0.01 * ratef);
    let mut env: f64 = 0.0;
    // r = 0.997, an untyped constant: Zig folds -2.0 * r, a2 = r * r and b0 = 0.5 - 0.5 * a2 at comptime and rounds
    // once. The first two agree with f64 step by step; b0 does not (0.0029954999999999843), so it is the folded value.
    let a2: f64 = 0.997 * 0.997;
    let b0: f64 = 0.0029955;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let hz = hz_at(hz0, hz1, t, hold);
        if f < hold_f {
            env = f64::min(1.0, env + atk);
        } else {
            env = f64::max(0.0, env - rel);
        }
        let breath = vel * env;
        let mouth = 0.3 * breath;
        let bore = 0.85 * f64::from(dl.last);
        // the lips stay at the asked pitch; only the tube carries the tuner's correction
        let w = 2.0 * PI * (hz / tube_c) / ratef;
        let a1 = -2.0 * 0.997 * w.zcos();
        let xin = LIP_GAIN * (mouth - bore);
        let lip = b0 * xin - b0 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = xin;
        y2 = y1;
        y1 = lip;
        let opening = LIP_REST + lip;
        let mut dp = opening * opening;
        if dp > 1.0 {
            dp = 1.0;
        }
        let o1 = dp * mouth + (1.0 - dp) * bore;
        let dc = o1 - dcx + 0.99 * dcy;
        dcx = o1;
        dcy = dc;
        let _ = dl.tick(dc, ratef / hz * 2.0 + 3.0);
        *o = dl.last;
    }
    Ok(())
}

/// rawJet: an air jet across an edge (STK Flute).
#[allow(clippy::too_many_arguments)]
fn raw_jet(s: &Spec, hz0: f64, hz1: f64, hold: f64, vel: f64, rate: u32, out: &mut [f32]) -> Result<(), HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "rawJet: @intFromFloat(hold * rate) past usize")?;
    let mut bore = Delay::new();
    let mut jet = Delay::new();
    let mut rng = Lcg::new();
    // 0.1 * 22050.0 is folded at comptime: 2205 exactly, as f64 step by step gives
    let p = 0.7 - 0.1 * 22050.0 / ratef;
    let mut fy: f64 = 0.0;
    let mut dcx: f64 = 0.0;
    let mut dcy: f64 = 0.0;
    let maxp = (1.1 + 0.2 * vel) / 0.8;
    let atk = vel * 0.02;
    let rel = 1.0 / (0.01 * ratef);
    let mut env: f64 = 0.0;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let hz = hz_at(hz0, hz1, t, hold);
        let feff = hz * 0.66666;
        let w = 2.0 * PI * feff / ratef;
        let pdel = (p * w.zsin()).zatan2(1.0 - p * w.zcos()) / w;
        let bd = ratef / feff - pdel - 1.0;
        if f < hold_f {
            env = f64::min(0.8, env + atk);
        } else {
            env = f64::max(0.0, env - rel);
        }
        let mut breath = maxp * env;
        breath += breath * (s.noise * f64::from(rng.next()) + s.vibrato * (2.0 * PI * 5.925 * t).zsin());
        fy = (1.0 - p) * f64::from(bore.last) + p * fy;
        let mut temp = -fy;
        let dc = temp - dcx + 0.99 * dcy;
        dcx = temp;
        dcy = dc;
        temp = dc;
        let mut pd = breath - 0.5 * temp;
        pd = f64::from(jet.tick(pd, bd * 0.32));
        pd = jet_table(pd) + 0.5 * temp;
        *o = f32_of(0.3 * f64::from(bore.tick(pd, bd)));
    }
    Ok(())
}

/// rawWind: one bore, four mouths.
#[allow(clippy::too_many_arguments)]
fn raw_wind(
    s: &Spec,
    hz0: f64,
    hz1: f64,
    hold: f64,
    vel: f64,
    rate: u32,
    out: &mut [f32],
    tube_c: f64,
) -> Result<(), HostStop> {
    match s.mouth {
        MOUTH_SINGLE_REED => {
            out.fill(0.0);
            add_single_reed(s, hz0, hz1, 1.0, hold, vel, rate, out)?;
            if s.pair_cents != 0.0 {
                add_single_reed(s, hz0, hz1, 2.0f64.zpow(s.pair_cents / 1200.0), hold, vel, rate, out)?;
            }
        }
        MOUTH_DOUBLE_REED => raw_double_reed(s, hz0, hz1, hold, vel, rate, out)?,
        MOUTH_LIP => raw_lip(s, hz0, hz1, hold, vel, rate, out, tube_c)?,
        _ => raw_jet(s, hz0, hz1, hold, vel, rate, out)?,
    }
    Ok(())
}

// ── FM: two operators ───────────────────────────────────────────────────────

/// rawFm
fn raw_fm(s: &Spec, hz: f64, hold: f64, rate: u32, out: &mut [f32]) -> Result<(), HostStop> {
    let ratef = f64::from(rate);
    let hold_f = to_usize(hold * ratef, "rawFm: @intFromFloat(hold * rate) past usize")?;
    let mut pc: f64 = 0.0;
    let mut pm: f64 = 0.0;
    let mut pt: f64 = 0.0;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let env: f64 = if s.sustained {
            if t < s.attack {
                t / s.attack
            } else if f < hold_f {
                1.0
            } else {
                f64::max(0.0, 1.0 - f64_of_usize(f - hold_f) / (0.15 * ratef))
            }
        } else if t < s.attack {
            t / s.attack
        } else {
            (-s.amp_decay * (t - s.attack)).zexp()
        };
        let idx = if s.sustained { s.index * env } else { s.index * (-s.index_decay * t).zexp() };
        let mut y = env * (2.0 * PI * pc + idx * (2.0 * PI * pm).zsin()).zsin();
        if s.tine > 0.0 {
            let te = (-30.0 * t).zexp();
            y += s.tine * te * (2.0 * PI * pc + 0.8 * te * (2.0 * PI * pt).zsin()).zsin();
        }
        pc += hz / ratef;
        pm += hz * s.ratio / ratef;
        pt += hz * 14.0 / ratef;
        pc -= pc.floor();
        pm -= pm.floor();
        pt -= pt.floor();
        *o = f32_of(y);
    }
    Ok(())
}

// ── MEMBRANE: a circular membrane, struck ───────────────────────────────────

const MODE_R: [f64; 8] = [1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501];
const W_DUM: [f64; 8] = [1.0, 0.25, 0.1, 0.35, 0.05, 0.1, 0.03, 0.05];
const W_TAK: [f64; 8] = [0.15, 0.7, 0.8, 0.3, 0.7, 0.5, 0.5, 0.4];
const W_KA: [f64; 8] = [0.1, 0.4, 0.5, 0.2, 0.45, 0.35, 0.3, 0.25];

/// rawMembrane: modes at the Bessel-zero ratios, weighted by where the head is struck (0 dum, 1 tak, 2 ka).
#[allow(clippy::too_many_arguments)]
fn raw_membrane(s: &Spec, hz0: f64, hz1: f64, hold: f64, variant: u32, rate: u32, out: &mut [f32]) {
    let ratef = f64::from(rate);
    if s.kind == 2 {
        return raw_kit(hz0, variant, rate, out);
    }
    let wts = match variant {
        1 => W_TAK,
        2 => W_KA,
        _ => W_DUM,
    };
    let tau0 = s.tau
        * (match variant {
            1 => 0.35,
            2 => 0.25,
            _ => 1.0,
        });
    let vamp: f64 = if variant == 2 { 0.6 } else { 1.0 };
    let click: f64 = if variant == 0 { 0.1 } else { 0.3 };
    let mut amp = [0.0f64; 8];
    let mut mult = [0.0f64; 8];
    let mut ph = [0.0f64; 8];
    for k in 0..8 {
        amp[k] = wts[k];
        let tk = tau0 / MODE_R[k].zpow(0.8);
        mult[k] = (-1.0 / (tk * ratef)).zexp();
    }
    let mut rng = Lcg::new();
    let mut n1: f64 = 0.0;
    // the bendir's snares: noise gated by how hard the head moves, through a resonance near 2.5 kHz.
    // br = 0.95, an untyped constant: Zig folds -2.0 * br, br * br and 1.0 - br at comptime and rounds once. The first
    // two agree with f64 step by step; 1.0 - br does not (0.050000000000000044), so it is the folded value.
    let bw = 2.0 * PI * 2500.0 / ratef;
    let ba1 = -2.0 * 0.95 * bw.zcos();
    let ba2: f64 = 0.95 * 0.95;
    let one_minus_br: f64 = 0.05;
    let mut by1: f64 = 0.0;
    let mut by2: f64 = 0.0;
    let env_mult = (-1.0 / (tau0 * ratef)).zexp();
    let mut env0: f64 = 1.0;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let f0 = hz_at(hz0, hz1, t, hold);
        let mut y: f64 = 0.0;
        for k in 0..8 {
            y += amp[k] * (2.0 * PI * ph[k]).zsin();
            amp[k] *= mult[k];
            ph[k] += f0 * MODE_R[k] / ratef;
            ph[k] -= ph[k].floor();
        }
        let nz: f64 = f64::from(rng.next());
        if t < 0.004 {
            y += click * (nz - n1) * (1.0 - t / 0.004);
        }
        if s.kind == 1 && t > 0.003 {
            let bx = nz * env0 * 0.35;
            let by = one_minus_br * bx - ba1 * by1 - ba2 * by2;
            by2 = by1;
            by1 = by;
            y += by * 6.0;
        }
        n1 = nz;
        env0 *= env_mult;
        *o = f32_of(y * vamp);
    }
}

const CYMBAL_R: [f64; 6] = [1.0, 1.4831, 1.9318, 2.5460, 2.6302, 3.8970];
const TOM_F: [f64; 3] = [1.75, 1.3, 0.85];
const TOM_TAU: [f64; 3] = [0.35, 0.45, 0.6];

/// rawKit: kick 0, snare 1, closed hi-hat 2, crash 3, ride 4, toms 5 6 7, open hi-hat 8 (and any other: hi-hat).
fn raw_kit(hz: f64, variant: u32, rate: u32, out: &mut [f32]) {
    let ratef = f64::from(rate);
    let mut rng = Lcg::new();
    let mut ph0: f64 = 0.0;
    let mut ph1: f64 = 0.0;
    let mut n1: f64 = 0.0;
    // the Zig's h1 is written every sample and never read: left out, with no effect on any sample
    let mut hp1: f64 = 0.0;
    let mut mph = [0.0f64; 6];
    let mut m1: f64 = 0.0;
    let mut mh1: f64 = 0.0;
    let base = 3.2 * hz;
    for (f, o) in out.iter_mut().enumerate() {
        let t = f64_of_usize(f) / ratef;
        let nz: f64 = f64::from(rng.next());
        let mut y: f64;
        match variant {
            0 => {
                let fk = hz * (1.0 + 1.5 * (-t / 0.03).zexp());
                y = (2.0 * PI * ph0).zsin() * (-t / 0.25).zexp() + 0.2 * (2.0 * PI * ph1).zsin() * (-t / 0.12).zexp();
                ph0 += fk / ratef;
                ph1 += fk * MODE_R[1] / ratef;
                if t < 0.003 {
                    y += 0.4 * (nz - n1);
                }
            }
            1 => {
                // the Zig's empty `for (0..8) |k| { _ = k; }` does nothing and is left out
                y = 0.6 * ((2.0 * PI * ph0).zsin() * 0.3 + (2.0 * PI * ph1).zsin() * 0.6) * (-t / 0.12).zexp();
                ph0 += hz / ratef;
                ph1 += hz * MODE_R[2] / ratef;
                y += 0.8 * (nz - n1) * (-t / 0.15).zexp();
            }
            3 | 4 => {
                let mut m: f64 = 0.0;
                for (k, q) in mph.iter_mut().enumerate() {
                    m += if (2.0 * PI * *q).zsin() >= 0.0 { 1.0 / 6.0 } else { -1.0 / 6.0 };
                    *q += base * CYMBAL_R[k] / ratef;
                    *q -= q.floor();
                }
                let mh = m - m1;
                let mh2 = mh - mh1;
                m1 = m;
                mh1 = mh;
                let hp = nz - n1;
                let hp2 = hp - hp1;
                hp1 = hp;
                if variant == 3 {
                    y = (0.55 * mh2 + 0.45 * hp2) * (-t / 1.1).zexp() * 0.6;
                } else {
                    y = 0.45 * mh2 * (-t / 0.9).zexp()
                        + 0.2 * hp2 * (-t / 0.35).zexp()
                        + 0.3 * (2.0 * PI * ph0).zsin() * (-t / 0.3).zexp();
                    ph0 += 4.0 * base / ratef;
                }
            }
            5..=7 => {
                let k = idx(variant - 5);
                let f0 = hz * TOM_F[k];
                let fk = f0 * (1.0 + 0.3 * (-t / 0.04).zexp());
                y = (2.0 * PI * ph0).zsin() * (-t / TOM_TAU[k]).zexp()
                    + 0.35 * (2.0 * PI * ph1).zsin() * (-t / (TOM_TAU[k] * 0.6)).zexp();
                ph0 += fk / ratef;
                ph1 += fk * MODE_R[1] / ratef;
                if t < 0.002 {
                    y += 0.3 * (nz - n1);
                }
            }
            8 => {
                let hp = nz - n1;
                let hp2 = hp - hp1;
                hp1 = hp;
                y = (0.7 * hp2 + 0.3 * hp) * (-t / 0.35).zexp() * 0.5;
            }
            _ => {
                let hp = nz - n1;
                let hp2 = hp - hp1;
                hp1 = hp;
                y = hp2 * (-t / 0.05).zexp() * 0.5;
            }
        }
        ph0 -= ph0.floor();
        ph1 -= ph1.floor();
        n1 = nz;
        *o = f32_of(y);
    }
}

// ── dispatch, finishing, and the self-tuning render ─────────────────────────

/// raw: dispatch to the instrument's engine; false when the model cannot play that pitch.
#[allow(clippy::too_many_arguments)]
fn raw(
    s: &Spec,
    hz0: f64,
    hz1: f64,
    hold: f64,
    vel: f64,
    variant: u32,
    rate: u32,
    out: &mut [f32],
    tube_c: f64,
) -> Result<bool, HostStop> {
    let hold_f = to_usize(hold * f64::from(rate), "raw: @intFromFloat(hold * rate) past usize")?;
    match s.engine {
        ENGINE_PLUCK => raw_pluck(s, hz0, hold_f, vel, rate, out),
        ENGINE_BOW => raw_bow(s, hz0, hz1, hold, vel, rate, out),
        ENGINE_WIND => {
            raw_wind(s, hz0, hz1, hold, vel, rate, out, tube_c)?;
            Ok(true)
        }
        ENGINE_FM => {
            raw_fm(s, hz0, hold, rate, out)?;
            Ok(true)
        }
        _ => {
            raw_membrane(s, hz0, hz1, hold, variant, rate, out);
            Ok(true)
        }
    }
}

/// finish: DC out, silence and non-finite refused (false), the last 5 ms faded, peak-normalised to 0.7 x velocity.
/// Err where the Zig would stop: rate * 5 overflowing u32 (a rate above 858,993,459), once the note has sounded.
fn finish(out: &mut [f32], vel: f64, rate: u32) -> Result<bool, HostStop> {
    let mut x1: f32 = 0.0;
    let mut y1: f32 = 0.0;
    for o in out.iter_mut() {
        let x = *o;
        let y = x - x1 + 0.999 * y1;
        x1 = x;
        y1 = y;
        *o = y;
    }
    let mut peak: f32 = 0.0;
    for &o in out.iter() {
        if !o.is_finite() {
            return Ok(false);
        }
        peak = peak.max(o.abs());
    }
    if peak < 1e-5 {
        return Ok(false);
    }
    let r5 = rate.checked_mul(5).ok_or(HostStop("finish: rate * 5 overflows u32"))?;
    let fade = out.len().min(idx(r5 / 1000));
    let len = out.len();
    // fade <= rate * 5 / 1000 < 2^24: exact in f32
    let fadef = f32_of(f64_of_usize(fade));
    for i in 0..fade {
        let k = len - fade + i;
        out[k] *= f32_of(f64_of_usize(fade - i)) / fadef;
    }
    let g = f32_of(0.7 * vel / f64::from(peak));
    for o in out.iter_mut() {
        *o *= g;
    }
    Ok(true)
}

/// renderNote: one note of instrument `inst` into `out` (a pluck, bow or wind tunes itself first, in `scratch`); the
/// frames written, or 0 with the reason in state().last_reason. Err where the Zig would stop: finish's rate * 5
/// overflow (a rate above 858,993,459 Hz), or a model's conversion (none reachable after the checks here).
#[allow(clippy::too_many_arguments)]
pub fn render_note(
    inst: u32,
    hz: f64,
    hz_end: f64,
    hold: f64,
    vel: f64,
    variant: u32,
    rate: u32,
    out: &mut [f32],
    scratch: &mut [f32],
) -> Result<usize, HostStop> {
    {
        let mut st = state();
        st.last_reason = R_OK;
        st.last_raw_cents = 0.0;
        st.last_tuning_cents = 0.0;
    }
    let Some(s) = spec_of(inst) else {
        state().last_reason = R_UNKNOWN;
        return Ok(0);
    };
    if !(hold > 0.0 && hold <= 60.0) || !(vel > 0.0 && vel <= 1.0) || rate < 8000 {
        state().last_reason = R_ARGS;
        return Ok(0);
    }
    let end = if hz_end > 0.0 { hz_end } else { hz };
    if !(hz >= s.lo && hz <= s.hi && end >= s.lo && end <= s.hi) {
        state().last_reason = R_RANGE;
        return Ok(0);
    }
    if end != hz && (s.engine == ENGINE_PLUCK || s.engine == ENGINE_FM) {
        state().last_reason = R_GLIDE;
        return Ok(0);
    }
    // a hand drum has three strokes; the kit nine
    let most: u32 = if s.engine == ENGINE_MEMBRANE && s.kind == 2 { 8 } else { 2 };
    if (s.engine == ENGINE_MEMBRANE && variant > most) || (s.engine != ENGINE_MEMBRANE && variant != 0) {
        state().last_reason = R_VARIANT;
        return Ok(0);
    }
    // hold <= 60 here: in range
    let need = note_frames(inst, rate, hold)?;
    if need == 0 || out.len() < need {
        state().last_reason = R_BUFFER;
        return Ok(0);
    }

    let mut c: f64 = 1.0;
    let listens = s.engine == ENGINE_PLUCK || s.engine == ENGINE_BOW || s.engine == ENGINE_WIND;
    if listens {
        let pf = scratch_frames(rate);
        if scratch.len() < pf {
            state().last_reason = R_BUFFER;
            return Ok(0);
        }
        let probe = &mut scratch[..pf];
        // 0.25 * rate < 2^31: in range
        let from = whole(READ_FROM_S * f64::from(rate));
        // the probe is played as the note will be -- vibrato and all -- and read as an average where it wanders
        let averaged = wanders(s);
        // only a probed correction is ever used, and it steps by what it measured (a secant after the first pass)
        let mut best_c: f64 = 1.0;
        let mut best_err: f64 = f64::INFINITY;
        let mut lc: f64 = 0.0; // the correction, in cents
        let mut prev_lc: f64 = 0.0;
        let mut prev_err: f64 = 0.0;
        let mut have_prev = false;
        for it in 0..8usize {
            c = 2.0f64.zpow(lc / 1200.0);
            probe.fill(0.0);
            // held to 1.15 s so every reading lands in the hold
            if !raw(s, hz * c, hz * c, 1.15, vel, 0, rate, probe, c)? {
                break;
            }
            let m = read_pitch(probe, rate, from, hz, averaged, it == 0)?;
            if m <= 0.0 {
                break;
            }
            let err = 1200.0 * (m / hz).zlog2();
            if it == 0 {
                state().last_raw_cents = err;
            }
            if err.abs() < best_err.abs() {
                best_err = err;
                best_c = c;
            }
            if err.abs() < 0.05 {
                break;
            }
            let mut next = lc - err;
            if have_prev && err != prev_err && lc != prev_lc {
                let slope = (err - prev_err) / (lc - prev_lc);
                if slope > 0.05 && slope < 20.0 {
                    next = lc - err / slope;
                }
            }
            // lc starts at 0 and stays within +-400 of itself, so it is finite and the Zig's assert holds
            next = clamp(next, lc - 400.0, lc + 400.0);
            prev_lc = lc;
            prev_err = err;
            have_prev = true;
            lc = next;
        }
        c = best_c;
        state().last_tuning_cents = 1200.0 * c.zlog2();
    }

    let o = &mut out[..need];
    o.fill(0.0);
    if !raw(s, hz * c, end * c, hold, vel, variant, rate, o, c)? || !finish(o, vel, rate)? {
        state().last_reason = R_SILENT;
        return Ok(0);
    }
    Ok(need)
}

// ── MU5: the formant voice -- five vowels, a pitch, a breath ───────────────

/// VOWEL_COUNT: a e i o u.
pub const VOWEL_COUNT: u32 = 5;

/// Formant5: five formants -- their centres, levels in dB and bandwidths.
struct Formant5 {
    f: [f64; 5],
    db: [f64; 5],
    bw: [f64; 5],
}

// Csound manual, "Formant values" (MiscFormants): tenor and soprano, a e i o u.
static TENOR: [Formant5; 5] = [
    Formant5 { f: [650.0, 1080.0, 2650.0, 2900.0, 3250.0], db: [0.0, -6.0, -7.0, -8.0, -22.0], bw: [80.0, 90.0, 120.0, 130.0, 140.0] },
    Formant5 { f: [400.0, 1700.0, 2600.0, 3200.0, 3580.0], db: [0.0, -14.0, -12.0, -14.0, -20.0], bw: [70.0, 80.0, 100.0, 120.0, 120.0] },
    Formant5 { f: [290.0, 1870.0, 2800.0, 3250.0, 3540.0], db: [0.0, -15.0, -18.0, -20.0, -30.0], bw: [40.0, 90.0, 100.0, 120.0, 120.0] },
    Formant5 { f: [400.0, 800.0, 2600.0, 2800.0, 3000.0], db: [0.0, -10.0, -12.0, -12.0, -26.0], bw: [70.0, 80.0, 100.0, 130.0, 135.0] },
    Formant5 { f: [350.0, 600.0, 2700.0, 2900.0, 3300.0], db: [0.0, -20.0, -17.0, -14.0, -26.0], bw: [40.0, 60.0, 100.0, 120.0, 120.0] },
];
static SOPRANO: [Formant5; 5] = [
    Formant5 { f: [800.0, 1150.0, 2900.0, 3900.0, 4950.0], db: [0.0, -6.0, -32.0, -20.0, -50.0], bw: [80.0, 90.0, 120.0, 130.0, 140.0] },
    Formant5 { f: [350.0, 2000.0, 2800.0, 3600.0, 4950.0], db: [0.0, -20.0, -15.0, -40.0, -56.0], bw: [60.0, 100.0, 120.0, 150.0, 200.0] },
    Formant5 { f: [270.0, 2140.0, 2950.0, 3900.0, 4950.0], db: [0.0, -12.0, -26.0, -26.0, -44.0], bw: [60.0, 90.0, 100.0, 120.0, 120.0] },
    Formant5 { f: [450.0, 800.0, 2830.0, 3800.0, 4950.0], db: [0.0, -11.0, -22.0, -22.0, -50.0], bw: [40.0, 80.0, 100.0, 120.0, 120.0] },
    Formant5 { f: [325.0, 700.0, 2700.0, 3800.0, 4950.0], db: [0.0, -16.0, -35.0, -40.0, -60.0], bw: [50.0, 60.0, 170.0, 180.0, 200.0] },
];

/// VOICE_LO: the lowest pitch the voice sings.
pub const VOICE_LO: f64 = 80.0;
/// VOICE_HI: the highest pitch the voice sings.
pub const VOICE_HI: f64 = 1100.0;
/// VOICE_TAIL: seconds rendered after the hold.
pub const VOICE_TAIL: f64 = 0.15;
/// VOICE_SPLIT: below it the tenor table; at or above it the soprano.
pub const VOICE_SPLIT: f64 = 330.0;

/// vowelFormants: [F1, F2] of a vowel at a pitch, in Hz; zeros for a vowel that is not one.
pub fn vowel_formants(vowel: u32, hz: f64) -> [f64; 2] {
    if vowel >= VOWEL_COUNT {
        return [0.0, 0.0];
    }
    let v = idx(vowel);
    let t = if hz < VOICE_SPLIT { &TENOR[v] } else { &SOPRANO[v] };
    [t.f[0], t.f[1]]
}

/// vowelFrames: the frames a vowel of `hold` seconds occupies, tail included; 0 for hold outside (0, 60].
pub fn vowel_frames(rate: u32, hold: f64) -> usize {
    if !(hold > 0.0 && hold <= 60.0) {
        return 0;
    }
    // hold <= 60 and rate < 2^32: in range
    whole((hold + VOICE_TAIL) * f64::from(rate))
}

/// renderVowel: one sung vowel from hz0 to hz1 (a glide when they differ) over `hold` seconds, `breath` in [0, 1], a
/// vibrato of +-`vibrato_cents`; the frames written, or 0 with the reason in state().last_reason. Err where the Zig
/// would stop: finish's rate * 5 overflow (a rate above 858,993,459 Hz).
#[allow(clippy::too_many_arguments)]
pub fn render_vowel(
    vowel: u32,
    hz0: f64,
    hz1_in: f64,
    hold: f64,
    vel: f64,
    breath: f64,
    vibrato_cents: f64,
    rate: u32,
    out: &mut [f32],
) -> Result<usize, HostStop> {
    state().last_reason = R_OK;
    let hz1 = if hz1_in > 0.0 { hz1_in } else { hz0 };
    if vowel >= VOWEL_COUNT {
        state().last_reason = R_VARIANT;
        return Ok(0);
    }
    if !(hz0 >= VOICE_LO && hz0 <= VOICE_HI && hz1 >= VOICE_LO && hz1 <= VOICE_HI) {
        state().last_reason = R_RANGE;
        return Ok(0);
    }
    if !(vel > 0.0 && vel <= 1.0)
        || !(breath >= 0.0 && breath <= 1.0)
        || !(vibrato_cents >= 0.0 && vibrato_cents <= 100.0)
        || rate < 8000
    {
        state().last_reason = R_ARGS;
        return Ok(0);
    }
    let need = vowel_frames(rate, hold);
    if need == 0 || out.len() < need {
        state().last_reason = R_BUFFER;
        return Ok(0);
    }
    let ratef = f64::from(rate);
    let v = idx(vowel);
    let tab = if (hz0 * hz1).sqrt() < VOICE_SPLIT { &TENOR[v] } else { &SOPRANO[v] };

    // five resonators, each normalised to unit gain at its centre, then weighted by the table's level
    let mut a1 = [0.0f64; 5];
    let mut a2 = [0.0f64; 5];
    let mut b0 = [0.0f64; 5];
    let mut y1 = [0.0f64; 5];
    let mut y2 = [0.0f64; 5];
    for k in 0..5 {
        let r = (-PI * tab.bw[k] / ratef).zexp();
        let th = 2.0 * PI * tab.f[k] / ratef;
        a1[k] = -2.0 * r * th.zcos();
        a2[k] = r * r;
        b0[k] = (1.0 - r) * (1.0 - 2.0 * r * (2.0 * th).zcos() + r * r).sqrt() * 10.0f64.zpow(tab.db[k] / 20.0);
    }

    const OPEN: f64 = 0.40; // the folds opening, as a fraction of the period
    const CLOSE: f64 = 0.16; // closing -- faster, which gives the pulse its edge
    const VIB_HZ: f64 = 5.5;
    // the vibrato's depth is the caller's, reached by 0.35 s
    let vib_cents: f64 = vibrato_cents;
    const ATTACK: f64 = 0.06;
    let mut rng = Lcg::new();
    let mut ph: f64 = 0.0;
    let mut g_prev: f64 = 0.0;
    let hold_f: f64 = hold * ratef;
    for (n, o) in out[..need].iter_mut().enumerate() {
        let t = f64_of_usize(n) / ratef;
        let depth = vib_cents * f64::min(1.0, t / 0.35);
        let f = hz_at(hz0, hz1, t, hold) * 2.0f64.zpow(depth * (2.0 * PI * VIB_HZ * t).zsin() / 1200.0);
        ph += f / ratef;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        let g: f64 = if ph < OPEN {
            0.5 * (1.0 - (PI * ph / OPEN).zcos())
        } else if ph < OPEN + CLOSE {
            (PI * (ph - OPEN) / (2.0 * CLOSE)).zcos()
        } else {
            0.0
        };
        let mut x = g - g_prev; // the lips radiate the DERIVATIVE of the flow
        g_prev = g;
        x += breath * 0.02 * g * f64::from(rng.next()); // aspiration, only while open
        let mut s: f64 = 0.0;
        for k in 0..5 {
            let y = b0[k] * x - a1[k] * y1[k] - a2[k] * y2[k];
            y2[k] = y1[k];
            y1[k] = y;
            s += y;
        }
        // attack, hold, then a release over the tail
        let nf = f64_of_usize(n);
        let mut env: f64 = 1.0;
        if t < ATTACK {
            env = 0.5 * (1.0 - (PI * t / ATTACK).zcos());
        }
        if nf > hold_f {
            env = f64::max(0.0, 1.0 - (nf - hold_f) / (VOICE_TAIL * ratef));
        }
        *o = f32_of(s * env);
    }
    if !finish(&mut out[..need], vel, rate)? {
        state().last_reason = R_SILENT;
        return Ok(0);
    }
    Ok(need)
}

// ── MU7: a pitch reader that does not need to be told the answer ────────────

/// detectPitch: the pitch of x at `from` with no guess, anywhere in fmin..fmax, over `win` frames; 0 when there is
/// none, and how periodic the window was in state().last_clarity. Err where the Zig would stop: rate / fmax or
/// rate / fmin past usize (a tiny fmin or fmax), fmin above the rate (hi below lo, so hi - lo overflows), or
/// from + win + hi + 2 overflowing usize.
pub fn detect_pitch(x: &[f32], rate: u32, from: usize, win: usize, fmin: f64, fmax: f64) -> Result<f64, HostStop> {
    state().last_clarity = 0.0;
    if !(fmin > 0.0 && fmax > fmin) {
        return Ok(0.0);
    }
    let ratef = f64::from(rate);
    let lo = to_usize(
        f64::max(2.0, (ratef / fmax).floor()),
        "detectPitch: @intFromFloat(@max(2, @floor(rate / fmax))) past usize",
    )?;
    let hi = to_usize((ratef / fmin).ceil(), "detectPitch: @intFromFloat(@ceil(rate / fmin)) past usize")?;
    let n = hi
        .checked_sub(lo)
        .and_then(|v| v.checked_add(1))
        .ok_or(HostStop("detectPitch: hi - lo + 1 overflows (fmin above the rate: hi below lo)"))?;
    if n > MAX_LAGS {
        return Ok(0.0);
    }
    let end = from
        .checked_add(win)
        .and_then(|v| v.checked_add(hi))
        .and_then(|v| v.checked_add(2))
        .ok_or(HostStop("detectPitch: from + win + hi + 2 overflows usize"))?;
    if end > x.len() {
        return Ok(0.0);
    }
    let mut nsdf = vec![0.0f64; n];
    for (j, slot) in nsdf.iter_mut().enumerate() {
        *slot = nsdf_at(x, from, lo + j, win);
    }
    let mut top: f64 = 0.0;
    for &v in &nsdf {
        top = top.max(v);
    }
    if top < 0.3 {
        return Ok(0.0);
    }
    let mut k: usize = 1;
    while k + 1 < n {
        if nsdf[k] >= nsdf[k - 1] && nsdf[k] >= nsdf[k + 1] && nsdf[k] >= 0.9 * top {
            break;
        }
        k += 1;
    }
    if k + 1 >= n {
        return Ok(0.0);
    }
    let a = nsdf[k - 1];
    let b = nsdf[k];
    let c = nsdf[k + 1];
    let den = a - 2.0 * b + c;
    let d = if den != 0.0 { 0.5 * (a - c) / den } else { 0.0 };
    state().last_clarity = b;
    Ok(ratef / (f64_of_usize(lo + k) + d))
}

// ── MU5 (a'): a speaking voice, retuned -- PSOLA ────────────────────────────

/// RETUNE_MIN_MARKS: fewer pitch marks than this is no voiced syllable.
pub const RETUNE_MIN_MARKS: usize = 4;

/// nsdfAt: the normalised square difference of `x` at `at` for lag `lag` over `win` frames (0 past the end). Both
/// callers have checked at + win + (the largest lag) + 2 against x.len, so the sum cannot overflow.
fn nsdf_at(x: &[f32], at: usize, lag: usize, win: usize) -> f64 {
    let end = match at.checked_add(win).and_then(|v| v.checked_add(lag)) {
        Some(e) if e < x.len() => e,
        _ => return 0.0,
    };
    let xa = &x[at..at + win];
    let xb = &x[at + lag..end];
    let mut acf: f64 = 0.0;
    let mut m: f64 = 0.0;
    for (&pa, &pb) in xa.iter().zip(xb) {
        let a = f64::from(pa);
        let b = f64::from(pb);
        acf += a * b;
        m += a * a + b * b;
    }
    if m > 0.0 { 2.0 * acf / m } else { 0.0 }
}

/// localPeriod: the local period near `at`, searched between 0.7 and 1.4 of `guess` over two guesses; 0 = unvoiced.
/// Err for a guess past usize (a stop in the Zig) or NaN (an unspecified integer in the Zig); unreachable from retune,
/// which answers Err on a NaN period before passing it here.
fn local_period(x: &[f32], at: usize, guess: f64) -> Result<f64, HostStop> {
    let lo = to_usize(f64::max(2.0, (guess * 0.7).floor()), "localPeriod: @intFromFloat(lo) past usize")?;
    let hi = to_usize((guess * 1.4).ceil(), "localPeriod: @intFromFloat(@ceil(guess * 1.4)) of NaN or past usize")?;
    let win = to_usize((guess * 2.0).ceil(), "localPeriod: @intFromFloat(@ceil(guess * 2.0)) of NaN or past usize")?;
    let end = at
        .checked_add(win)
        .and_then(|v| v.checked_add(hi))
        .and_then(|v| v.checked_add(2))
        .ok_or(HostStop("localPeriod: at + win + hi + 2 overflows usize"))?;
    if end >= x.len() {
        return Ok(0.0);
    }
    let mut best: f64 = -1.0;
    let mut bl: usize = 0;
    let mut l = lo;
    while l <= hi {
        let v = nsdf_at(x, at, l, win);
        if v > best {
            best = v;
            bl = l;
        }
        l += 1;
    }
    if best < 0.6 || bl == lo || bl == hi {
        return Ok(0.0);
    }
    let a = nsdf_at(x, at, bl - 1, win);
    let c = nsdf_at(x, at, bl + 1, win);
    let den = a - 2.0 * best + c;
    let d = if den != 0.0 { 0.5 * (a - c) / den } else { 0.0 };
    Ok(f64_of_usize(bl) + d)
}

/// retune: a spoken syllable `x` (mono, at `rate`) retuned by PSOLA onto `target_hz`, held `hold` seconds with a
/// vibrato of +-`vib_cents`; the frames written to `out` (hold + 0.05 s), or 0 with the reason in
/// state().last_reason. The pitch marks are kept in a list that grows as the syllable needs -- the Zig's `marks`
/// argument, a caller's fixed scratch that silently stopped the marking when full, is gone (a divergence).
/// Err where the Zig would stop -- finish's rate * 5 overflow (a rate above 858,993,459 Hz) -- and where a non-finite
/// sample makes a local period NaN, which the Zig's pitch-mark step converts to an unspecified integer.
pub fn retune(x: &[f32], rate: u32, target_hz: f64, hold: f64, vib_cents: f64, out: &mut [f32]) -> Result<usize, HostStop> {
    {
        let mut st = state();
        st.last_reason = R_OK;
        st.last_retune_marks = 0;
        st.last_retune_from_hz = 0.0;
    }
    let ratef = f64::from(rate);
    if !(target_hz >= 60.0 && target_hz <= 1000.0) || !(hold > 0.05 && hold <= 30.0) || !(vib_cents >= 0.0 && vib_cents <= 100.0) {
        state().last_reason = R_ARGS;
        return Ok(0);
    }
    // hold <= 30 and rate < 2^32: in range
    let total = whole((hold + 0.05) * ratef);
    if out.len() < total || x.len() < 4096 {
        state().last_reason = R_BUFFER;
        return Ok(0);
    }
    // 1. the sound's extent, and its pitch where it is loudest
    let mut peak: f32 = 0.0;
    let mut pk_at: usize = 0;
    for (i, &v) in x.iter().enumerate() {
        if v.abs() > peak {
            peak = v.abs();
            pk_at = i;
        }
    }
    if peak < 1e-4 {
        state().last_reason = R_SILENT;
        return Ok(0);
    }
    let mut onset: usize = 0;
    while onset < x.len() && x[onset].abs() < 0.02 * peak {
        onset += 1;
    }
    let mid = if pk_at > MEASURE_WINDOW / 2 { pk_at - MEASURE_WINDOW / 2 } else { 0 };
    let f_mid = measure_hz_wide(x, rate, mid, 170.0)?;
    if !(f_mid > 0.0) {
        state().last_reason = R_SILENT; // no voiced part found: nothing to retune
        return Ok(0);
    }
    state().last_retune_from_hz = f_mid;
    let mut guess = ratef / f_mid;
    // where voicing starts: walk forward from the onset until periodic
    let mut vstart: usize = onset;
    loop {
        let g = to_usize(guess, "retune: @intFromFloat(guess) past usize")?;
        let ahead = g
            .checked_mul(3)
            .and_then(|v| vstart.checked_add(v))
            .ok_or(HostStop("retune: vstart + 3 * guess overflows usize"))?;
        if !(ahead < x.len() && local_period(x, vstart, guess)? == 0.0) {
            break;
        }
        vstart += to_usize(guess / 2.0, "retune: @intFromFloat(guess / 2) past usize")?;
    }
    // 2. pitch marks: each cycle's largest positive peak, tracked
    let p0 = to_usize(guess, "retune: @intFromFloat(guess) past usize")?;
    let mut m: usize = vstart;
    {
        let mut i = vstart;
        while i < vstart + p0 && i < x.len() {
            if x[i] > x[m] {
                m = i;
            }
            i += 1;
        }
    }
    let mut marks: Vec<usize> = Vec::new();
    loop {
        marks.push(m);
        let p = local_period(x, m, guess)?;
        if p == 0.0 {
            break; // the voice has stopped
        }
        guess = p;
        let lo = to_usize(p * 0.85, "retune: @intFromFloat(p * 0.85) of a NaN period")?
            .checked_add(m)
            .ok_or(HostStop("retune: m + p * 0.85 overflows usize"))?;
        let hi = to_usize(p * 1.15, "retune: @intFromFloat(p * 1.15) of a NaN period")?
            .checked_add(m)
            .ok_or(HostStop("retune: m + p * 1.15 overflows usize"))?;
        if hi >= x.len() {
            break;
        }
        let mut nx = lo;
        let mut i = lo;
        while i <= hi {
            if x[i] > x[nx] {
                nx = i;
            }
            i += 1;
        }
        m = nx;
    }
    let nm = marks.len();
    state().last_retune_marks = nm;
    if nm < RETUNE_MIN_MARKS {
        state().last_reason = R_SILENT;
        return Ok(0);
    }
    let vend = marks[nm - 1];
    // 3. the output: the unvoiced start as it was, then grains at the target period
    out[..total].fill(0.0);
    let prefix: usize = (vstart - onset).min(total / 4);
    out[..prefix].copy_from_slice(&x[onset..onset + prefix]);
    let vlen_in = f64_of_usize(vend - marks[0]);
    let totalf = f64_of_usize(total);
    let prefixf = f64_of_usize(prefix);
    let vlen_out: f64 = totalf - prefixf - 0.05 * ratef;
    let mut s: f64 = prefixf;
    let mut k: usize = 0;
    while s < totalf - 0.05 * ratef {
        let u = (s - prefixf) / vlen_out;
        let ta = f64_of_usize(marks[0]) + u * vlen_in;
        while k + 1 < nm && f64_of_usize(marks[k + 1]) <= ta {
            k += 1;
        }
        if k + 1 < nm && ta - f64_of_usize(marks[k]) > f64_of_usize(marks[k + 1]) - ta {
            k += 1;
        }
        let mk = marks[k];
        let left: usize = if k > 0 {
            mk - marks[k - 1]
        } else if k + 1 < nm {
            marks[k + 1] - mk
        } else {
            p0
        };
        let right: usize = if k + 1 < nm { marks[k + 1] - mk } else { left };
        // prefix <= s < total: in range
        let si = whole(s.round());
        let leftf = f64_of_usize(left);
        let rightf = f64_of_usize(right);
        for j in 0..left + right {
            let src = mk + j;
            if src < left || src - left >= x.len() {
                continue;
            }
            let dst = si + j;
            if dst < left || dst - left >= total {
                continue;
            }
            // an asymmetric Hann: up over the left period, down over the right
            let w: f64 = if j < left {
                0.5 - 0.5 * (PI * f64_of_usize(j) / leftf).zcos()
            } else {
                0.5 + 0.5 * (PI * f64_of_usize(j - left) / rightf).zcos()
            };
            out[dst - left] += f32_of(w * f64::from(x[src - left]));
        }
        let t = s / ratef;
        let depth = vib_cents * f64::min(1.0, t / 0.35);
        let f = target_hz * 2.0f64.zpow(depth * (2.0 * PI * 5.5 * t).zsin() / 1200.0);
        s += ratef / f;
    }
    // the last 40 ms fade, so the note ends rather than stops
    // 0.04 * rate < 2^32, and total - 0.05 * rate is in [0, total] for every rate measureHzWide accepts (>= 680)
    let fade = whole(0.04 * ratef);
    let endv = to_usize(totalf - 0.05 * ratef, "retune: @intFromFloat(total - 0.05 * rate) below 0")?;
    let mut q: usize = 0;
    while q < fade && endv > q {
        out[endv - q - 1] *= f32_of(f64_of_usize(q) / f64_of_usize(fade));
        q += 1;
    }
    for o in &mut out[endv..total] {
        *o = 0.0;
    }
    if !finish(&mut out[..total], 0.8, rate)? {
        state().last_reason = R_SILENT;
        return Ok(0);
    }
    Ok(total)
}

// ── tests: every Zig test block of soundinstr.zig, with its own inputs and assertions ──

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE is process-wide and the test harness runs tests in parallel: every test here holds this lock, so a
    /// reading of state() after a render is the reading of that render.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn name_of(s: &Spec) -> String {
        String::from_utf8_lossy(s.name).into_owned()
    }

    #[test]
    fn the_pitch_instrument_reads_a_pure_sine_to_a_hundredth_of_a_cent() {
        let _g = serial();
        let mut buf = vec![0.0f32; 16384];
        let hz = 293.6648;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = f32_of(0.5 * (2.0 * PI * hz * f64_of_usize(i) / 48000.0).sin());
        }
        let m = measure_hz(&buf, 48000, 1000, hz).expect("no host stop");
        assert!((1200.0 * (m / hz).log2()).abs() < 0.01);
    }

    #[test]
    fn and_a_decaying_sine_which_is_what_a_plucked_string_is() {
        let _g = serial();
        let mut buf = vec![0.0f32; 16384];
        let hz = 220.0;
        for (i, b) in buf.iter_mut().enumerate() {
            let t = f64_of_usize(i) / 48000.0;
            *b = f32_of(0.8 * (-t * 3.0).exp() * (2.0 * PI * hz * t).sin());
        }
        let m = measure_hz(&buf, 48000, 1000, hz).expect("no host stop");
        assert!((1200.0 * (m / hz).log2()).abs() < 0.05);
    }

    #[test]
    fn the_pitch_instrument_refuses_rather_than_report_an_edge() {
        let _g = serial();
        let mut buf = vec![0.0f32; 16384];
        assert_eq!(Ok(0.0), measure_hz(&buf, 48000, 1000, 220.0)); // silence
        for (i, b) in buf.iter_mut().enumerate() {
            *b = f32_of((2.0 * PI * 440.0 * f64_of_usize(i) / 48000.0).sin());
        }
        assert_eq!(Ok(0.0), measure_hz(&buf, 48000, 1000, 220.0)); // an octave away
    }

    #[test]
    fn diagnostic_every_instrument_renders_and_its_pitch_is_where_it_was_asked() {
        let _g = serial();
        let mut out = vec![0.0f32; 48000 * 4];
        let mut scr = vec![0.0f32; scratch_frames(48000)];
        println!("\n  {:<14} {:>8} {:>9} {:>9} {:>7}", "instrument", "hz", "raw c", "tuned c", "peak");
        for (i, s) in SPECS.iter().enumerate() {
            let hz: f64 = match s.engine {
                ENGINE_MEMBRANE => {
                    if s.kind == 2 {
                        55.0
                    } else {
                        150.0
                    }
                }
                _ => f64::max(s.lo * 1.5, f64::min(330.0, s.hi * 0.5)),
            };
            let inst = u32::try_from(i).expect("an index under 20");
            let n = render_note(inst, hz, hz, 1.2, 0.8, 0, 48000, &mut out, &mut scr).expect("no host stop");
            let mut peak: f32 = 0.0;
            for &x in &out[..n] {
                peak = peak.max(x.abs());
            }
            let mut m: f64 = 0.0;
            if n > 0 && s.pitch != PITCH_NONE {
                if s.pitch == PITCH_INHARMONIC {
                    m = peak_hz(&out[..n], 48000, 480, 16384, hz, 0.06).expect("no host stop");
                } else {
                    m = read_pitch(&out[..n], 48000, 12000, hz, wanders(s), false).expect("no host stop");
                }
            }
            let tc = if m > 0.0 { 1200.0 * (m / hz).log2() } else { 999.0 };
            let st = *state();
            println!(
                "  {:<14} {:>8.2} {:>9.2} {:>9.3} {:>7.3}  {}",
                name_of(s),
                hz,
                st.last_raw_cents,
                tc,
                peak,
                if n == 0 { reason_text(st.last_reason) } else { "" }
            );
        }
    }

    #[test]
    fn every_pitched_instrument_low_middle_and_high_is_within_2_cents() {
        let _g = serial();
        let mut out = vec![0.0f32; 48000 * 4];
        let mut scr = vec![0.0f32; scratch_frames(48000)];
        println!("\n  {:<13} {:>24}   {:>26}", "instrument", "hz lo / mid / hi", "cents lo / mid / hi");
        let mut bad: usize = 0;
        for (i, s) in SPECS.iter().enumerate() {
            if s.pitch == PITCH_NONE {
                continue;
            }
            let lo = s.lo * 1.2;
            let hi = s.hi * 0.8;
            let hzs = [lo, (lo * hi).sqrt(), hi];
            let mut cs = [0.0f64; 3];
            let inst = u32::try_from(i).expect("an index under 20");
            for (j, &hz) in hzs.iter().enumerate() {
                let n = render_note(inst, hz, hz, 1.2, 0.8, 0, 48000, &mut out, &mut scr).expect("no host stop");
                let mut m: f64 = 0.0;
                if n > 0 {
                    if s.pitch == PITCH_INHARMONIC {
                        m = peak_hz(&out[..n], 48000, 480, 16384, hz, 0.06).expect("no host stop");
                    } else {
                        m = read_pitch(&out[..n], 48000, 12000, hz, wanders(s), false).expect("no host stop");
                    }
                }
                cs[j] = if m > 0.0 { 1200.0 * (m / hz).log2() } else { 999.0 };
                if n == 0 {
                    cs[j] = -999.0;
                }
            }
            println!(
                "  {:<13} {:>7.1} {:>7.1} {:>7.1}   {:>8.3} {:>8.3} {:>8.3}",
                name_of(s),
                hzs[0],
                hzs[1],
                hzs[2],
                cs[0],
                cs[1],
                cs[2]
            );
            for &c in &cs {
                if !(c.abs() <= 2.0) {
                    bad += 1;
                }
            }
        }
        assert_eq!(0usize, bad);
    }

    #[test]
    fn mu5_a_sung_vowel_is_on_its_pitch_held_and_centred_under_its_vibrato() {
        let _g = serial();
        let rate: u32 = 48000;
        let mut buf = vec![0.0f32; 120000];
        let vowels = [0u32, 1, 2, 3, 4];
        let pitches = [147.0f64, 220.0, 440.0, 660.0];
        // with no vibrato the pitch instrument has one pitch to read: "exact by construction", held to 2 cents
        let mut worst: f64 = 0.0;
        for &v in &vowels {
            for &hz in &pitches {
                buf.fill(0.0);
                let n = render_vowel(v, hz, hz, 2.0, 0.8, 0.2, 0.0, rate, &mut buf).expect("no host stop");
                assert!(n > 0);
                let r = measure_hz(&buf[..n], rate, 24000, hz).expect("no host stop");
                assert!(r > 0.0);
                worst = worst.max((1200.0 * (r / hz).log2()).abs());
            }
        }
        println!("\n  MU5 formant voice, no vibrato: worst over 5 vowels x 4 pitches {worst:.3} cents");
        assert!(worst < 2.0);

        // with a singer's vibrato the centre is still the note -- read 32 times, evenly across four vibrato cycles
        let mut worst_v: f64 = 0.0;
        for &v in &[0u32, 4] {
            for &hz in &[220.0f64, 440.0] {
                buf.fill(0.0);
                let n = render_vowel(v, hz, hz, 2.0, 0.8, 0.2, 25.0, rate, &mut buf).expect("no host stop");
                let per: f64 = 48000.0 / 5.5; // one vibrato cycle, in frames
                let mut acc: f64 = 0.0;
                let mut k: usize = 0;
                while k < 32 {
                    let at = usize_trunc(24000.0 + per * 4.0 * f64_of_usize(k) / 32.0).expect("in range");
                    let r = measure_hz(&buf[..n], rate, at, hz).expect("no host stop");
                    assert!(r > 0.0);
                    acc += 1200.0 * (r / hz).log2();
                    k += 1;
                }
                worst_v = worst_v.max((acc / 32.0).abs());
            }
        }
        println!("  MU5 formant voice, 25-cent vibrato: worst centre {worst_v:.3} cents");
        assert!(worst_v < 2.0);

        assert_eq!(Ok(0usize), render_vowel(5, 220.0, 220.0, 1.0, 0.8, 0.2, 25.0, rate, &mut buf));
        assert_eq!(R_VARIANT, state().last_reason);
        assert_eq!(Ok(0usize), render_vowel(0, 50.0, 50.0, 1.0, 0.8, 0.2, 25.0, rate, &mut buf));
        assert_eq!(R_RANGE, state().last_reason);
    }

    #[test]
    fn mu5_a_prime_a_syllable_whose_pitch_falls_is_retuned_to_hold_one_note_and_silence_is_refused() {
        let _g = serial();
        let rate: u32 = 22050;
        let ratef: f64 = 22050.0;
        let mut x = vec![0.0f32; 26460]; // 1.2 s: 0.1 s of silence, then a 'vowel'
        // an impulse per glottal period, the pitch falling 180 -> 140 Hz, through two resonances
        let mut ph: f64 = 0.0;
        let mut y1a: f64 = 0.0;
        let mut y2a: f64 = 0.0;
        let mut y1b: f64 = 0.0;
        let mut y2b: f64 = 0.0;
        let ra = (-PI * 100.0 / ratef).exp();
        let rb = (-PI * 120.0 / ratef).exp();
        let ta = 2.0 * PI * 700.0 / ratef;
        let tb = 2.0 * PI * 1200.0 / ratef;
        let mut n: usize = 2205;
        while n < x.len() {
            let t = f64_of_usize(n - 2205) / ratef;
            let f = 180.0 * (140.0f64 / 180.0).powf(t / 1.1);
            ph += f / ratef;
            let mut e: f64 = 0.0;
            if ph >= 1.0 {
                ph -= 1.0;
                e = 1.0;
            }
            let ya = e - (-2.0 * ra * ta.cos()) * y1a - ra * ra * y2a;
            y2a = y1a;
            y1a = ya;
            let yb = e - (-2.0 * rb * tb.cos()) * y1b - rb * rb * y2b;
            y2b = y1b;
            y1b = yb;
            x[n] = f32_of(0.02 * ya + 0.01 * yb);
            n += 1;
        }
        let mut out = vec![0.0f32; 30000];
        let got = retune(&x, rate, 220.0, 1.2, 0.0, &mut out).expect("no host stop");
        assert!(got > 0);
        let st = *state();
        print!("\n  MU5 (a'): {} marks, source pitch {:.1} Hz", st.last_retune_marks, st.last_retune_from_hz);
        let mut worst: f64 = 0.0;
        for &at in &[0.25f64, 0.55, 0.85] {
            let from = usize_trunc(at * ratef).expect("in range");
            let r = measure_hz(&out[..got], rate, from, 220.0).expect("no host stop");
            assert!(r > 0.0);
            worst = worst.max((1200.0 * (r / 220.0).log2()).abs());
        }
        println!(", retuned to 220 Hz: worst {worst:.3} cents at 0.25 / 0.55 / 0.85 s");
        assert!(worst < 2.0);
        // the NEGATIVE: silence has nothing to retune
        let zero = vec![0.0f32; 8000];
        assert_eq!(Ok(0usize), retune(&zero, rate, 220.0, 1.0, 0.0, &mut out));
    }

    #[test]
    fn mu7_the_unguided_pitch_reader_finds_the_note_with_no_guess_and_noise_has_no_pitch() {
        let _g = serial();
        let rate: u32 = 48000;
        let mut buf = vec![0.0f32; 60000];
        let mut scr = vec![0.0f32; 57600];
        let mut worst: f64 = 0.0;
        let mut clar: f64 = 1.0;
        for &hz in &[110.0f64, 196.0, 330.0, 523.25, 880.0] {
            buf.fill(0.0);
            let n = render_note(1, hz, hz, 1.0, 0.8, 0, rate, &mut buf, &mut scr).expect("no host stop"); // guitar
            assert!(n > 0);
            let r = detect_pitch(&buf[..n], rate, 4800, 2048, 50.0, 2000.0).expect("no host stop");
            assert!(r > 0.0);
            worst = worst.max((1200.0 * (r / hz).log2()).abs());
            clar = clar.min(state().last_clarity);
        }
        println!("\n  MU7 unguided pitch: guitar 110..880 Hz, worst {worst:.3} cents, lowest clarity {clar:.3}");
        assert!(worst < 2.0);
        assert!(clar > 0.8);
        // the NEGATIVE: white noise is not a note
        let mut rng = Lcg::new();
        for v in buf.iter_mut() {
            *v = rng.next() * 0.5;
        }
        let rn = detect_pitch(&buf, rate, 4800, 2048, 50.0, 2000.0).expect("no host stop");
        let lc = state().last_clarity;
        println!("  MU7 unguided pitch on noise: {rn:.1} Hz, clarity {lc:.3}");
        assert!(rn == 0.0 || lc < 0.5);
    }

    #[test]
    fn mu13_the_kits_cymbals_ring_as_metal_the_crash_long_the_ride_with_a_bell_and_a_hand_drum_has_none() {
        let _g = serial();
        let mut out = vec![0.0f32; 48000 * 4];
        let mut scr = vec![0.0f32; scratch_frames(48000)];
        let mut kit: u32 = 0;
        let mut drb: u32 = 0;
        for (i, sp) in SPECS.iter().enumerate() {
            if sp.name == b"drumkit" {
                kit = u32::try_from(i).expect("an index under 20");
            }
            if sp.name == b"darbouka" {
                drb = u32::try_from(i).expect("an index under 20");
            }
        }
        // energy late (0.6 to 1.0 s) over energy early (0 to 0.1 s), per stroke
        let mut late = [0.0f64; 5];
        for v in 0..5u32 {
            let n = render_note(kit, 126.0, 126.0, 1.5, 0.8, v, 48000, &mut out, &mut scr).expect("no host stop");
            assert!(n > 48000);
            let mut e0: f64 = 0.0;
            let mut e1: f64 = 0.0;
            for &x in &out[0..4800] {
                e0 += f64::from(x * x);
            }
            for &x in &out[28800..48000] {
                e1 += f64::from(x * x);
            }
            late[idx(v)] = e1 / (e0 + 1e-12);
        }
        println!(
            "\n  MU13 late/early energy: kick {:.4} snare {:.4} hihat {:.6} crash {:.4} ride {:.4}",
            late[0], late[1], late[2], late[3], late[4]
        );
        // the hihat is gone by 0.6 s; the crash is still ringing
        assert!(late[2] < 0.001);
        assert!(late[3] > 0.05);
        assert!(late[4] > late[2] * 10.0);
        // a darbouka has dum, tak and ka -- no cymbal
        assert_eq!(Ok(0usize), render_note(drb, 150.0, 150.0, 1.0, 0.8, 3, 48000, &mut out, &mut scr));
        assert_eq!(R_VARIANT, state().last_reason);
    }

    #[test]
    fn mu14_three_toms_high_over_mid_over_floor_and_an_open_hi_hat_that_washes_where_the_closed_one_is_gone() {
        let _g = serial();
        let mut out = vec![0.0f32; 48000 * 4];
        let mut scr = vec![0.0f32; scratch_frames(48000)];
        let mut kit: u32 = 0;
        for (i, sp) in SPECS.iter().enumerate() {
            if sp.name == b"drumkit" {
                kit = u32::try_from(i).expect("an index under 20");
            }
        }
        // a tom's pitch: zero crossings over 0.05 to 0.25 s, as cycles a second
        let mut hzs = [0.0f64; 3];
        for k in 0..3u32 {
            let n = render_note(kit, 126.0, 126.0, 1.0, 0.8, 5 + k, 48000, &mut out, &mut scr).expect("no host stop");
            assert!(n >= 48000);
            let mut zc: f64 = 0.0;
            for f in 2400..12000 {
                if (out[f - 1] < 0.0) != (out[f] < 0.0) {
                    zc += 1.0;
                }
            }
            hzs[idx(k)] = zc / 2.0 / 0.2;
        }
        // the open hi-hat against the closed: energy 0.2 to 0.4 s over the first 0.05 s
        let mut late = [0.0f64; 2];
        for (j, &v) in [2u32, 8].iter().enumerate() {
            let _ = render_note(kit, 126.0, 126.0, 1.0, 0.8, v, 48000, &mut out, &mut scr).expect("no host stop");
            let mut e0: f64 = 0.0;
            let mut e1: f64 = 0.0;
            for &x in &out[0..2400] {
                e0 += f64::from(x * x);
            }
            for &x in &out[9600..19200] {
                e1 += f64::from(x * x);
            }
            late[j] = e1 / (e0 + 1e-12);
        }
        println!(
            "\n  MU14 toms: high {:.1} Hz, mid {:.1} Hz, floor {:.1} Hz; late/early: closed hi-hat {:.6}, open {:.4}",
            hzs[0], hzs[1], hzs[2], late[0], late[1]
        );
        assert!(hzs[0] > hzs[1] && hzs[1] > hzs[2]);
        assert!(late[1] > 0.05 && late[0] < 0.001);
        // the kit has nine strokes and no tenth
        assert_eq!(Ok(0usize), render_note(kit, 126.0, 126.0, 1.0, 0.8, 9, 48000, &mut out, &mut scr));
        assert_eq!(R_VARIANT, state().last_reason);
    }

    // Not a Zig test block: the first ten Err cases below were each run against the Zig 0.15.2 ReleaseSafe build of
    // soundinstr.zig at 9f08c4dec and stop the host there ("integer part of floating point value out of bounds" or
    // "integer overflow"); finish's overflow and localPeriod's NaN guess are read off the code. The controls answer
    // 0 there as here.
    #[test]
    fn where_the_zig_stops_the_host_the_rust_answers_err() {
        let _g = serial();
        let buf = vec![0.25f32; 60000];
        let top = usize::MAX;
        assert!(note_frames(0, 48000, 1e300).is_err());
        assert!(note_frames(0, 48000, f64::INFINITY).is_err());
        assert!(measure_hz(&buf, 48000, 0, 1e-300).is_err());
        assert!(measure_hz(&buf, 48000, top - 10, 220.0).is_err());
        assert!(measure_hz_wide(&buf, 48000, 0, 1e-300).is_err());
        assert!(read_pitch(&buf, 48000, top - 100, 220.0, true, false).is_err());
        assert!(peak_hz(&buf, 48000, top, 16384, 220.0, 0.06).is_err());
        assert!(detect_pitch(&buf, 48000, 0, 2048, 50000.0, 60000.0).is_err()); // fmin above the rate
        assert!(detect_pitch(&buf, 48000, 0, 2048, 1e-300, 1.0).is_err());
        assert!(detect_pitch(&buf, 48000, top - 10, 2048, 50.0, 2000.0).is_err());
        let mut short = [0.5f32, -0.5, 0.25, 0.0];
        assert!(finish(&mut short, 0.8, 900_000_000).is_err());
        assert!(local_period(&buf, 0, f64::NAN).is_err());
        assert_eq!(Ok(0.0), measure_hz(&buf, 48000, 0, f64::INFINITY));
        assert_eq!(Ok(0.0), measure_hz(&buf, 0, 0, 220.0));
        assert_eq!(Ok(0.0), detect_pitch(&buf, 48000, 0, 2048, 30000.0, 40000.0));
    }
}
