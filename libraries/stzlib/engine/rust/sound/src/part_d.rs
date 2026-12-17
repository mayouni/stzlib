//! SOUND-SPLIT-01 part (d): analysis -- spectrum, spectrogram, dominant frequency, onsets, tempo, loudness (integrated,
//! momentary, short-term, of the support) and the result GRIDS: engine/src/soundanalysis.zig at stzlib 9f08c4dec, on
//! fft.rs (sound's own fft.zig), behind the bridge functions of ring_bridge_sound.zig -- 20 names.
//!
//! Every result is a GRID, rows x cols of f64 with what a row and a column mean (seconds per row, hertz per column),
//! gen-keyed like every other handle: a spectrum is 1 x (n/2 + 1), a spectrogram rows x bins, onset times 1 x count.
//! The grid table, the three analysis counters and the analysis lasterror are process-wide in the Zig: one static
//! Mutex here. A buffer's samples are read through `buffers::sound().view(id)` and the lock is let go before any
//! transform runs.
//!
//! Kept as the Zig has it, because a counter or an id shows it:
//! * the buffer's shape is asked as many times as the Zig asks it (frameCount, channelCount, sampleRate each look the
//!   id up), so a stale id adds to sound.stale.hits as often: twice for spectrum and spectrogram (and what rides them:
//!   dominantfrequency, onsets, tempo), three times for loudness and the windowed loudnesses, once for the support
//!   measure's own check;
//! * a channel past the buffer's is read as 0 sample by sample and each read adds 1 to sound.refusals, as getSample
//!   does (the spectrogram adds them all at once, where the Zig's threads add them unsynchronised and can lose some);
//! * a grid an analysis makes on the way (the spectrum of dominantfrequency, the spectrogram of onsets, the onsets of
//!   tempo) is adopted and freed exactly where the Zig adopts and frees it, so the ids that follow are the Zig's;
//! * the spectrogram splits its rows over at most 32 threads (one when there are fewer than two rows a thread), and
//!   every row is the same arithmetic whatever thread computes it.
//!
//! Where this answers otherwise than the Zig (the desk's rule: answer whole or refuse, never stop):
//! * a start frame below 1 (the engine's "out of range", usize::MAX) reads past the end: the spectrum of silence. The
//!   Zig computes start + i and stops the host on the overflow;
//! * an fft size past 2^63 is refused like any size past the range. The Zig's power-of-two search overflows to 0 and
//!   never ends;
//! * a channel past u32 is u32::MAX (out of range), where the Zig keeps its low 32 bits;
//! * an onset grid with no onset holds one 0 behind its 0 columns, so gridmax answers 0. The Zig's holds one
//!   uninitialised double, which gridmax reads;
//! * the last error keeps a message whole (every message here is under the Zig's 512 bytes, so none differs).

/// sound's own fft.zig, which only the analysis rides (declared here, so the part owns its file and lib.rs is untouched)
#[path = "fft.rs"]
pub mod fft;

use crate::buffers::{self, View};
use crate::num::{f64_of_usize, usize_trunc};
use std::sync::{Mutex, MutexGuard};
use stz_zmath::ZigMath;

pub const OK: i32 = 0;
pub const STALE: i32 = 2;

/// sound.analysis.grids.live (a gauge)
pub const CTR_GRIDS_LIVE: usize = 0;
/// sound.analysis.transforms -- FFTs performed
pub const CTR_TRANSFORMS: usize = 1;
/// sound.analysis.refusals
pub const CTR_REFUSALS: usize = 2;
pub const CTR_COUNT: usize = 3;

/// One result: rows x cols of f64, row-major.
struct Grid {
    data: Vec<f64>,
    rows: usize,
    cols: usize,
    /// seconds per row (a spectrogram's hop), or 0
    x_step: f64,
    /// hertz per column (the bin width), or 0
    y_step: f64,
    generation: u32,
    live: bool,
}

struct Analysis {
    counters: [f64; CTR_COUNT],
    last_error: Vec<u8>,
    grids: Vec<Grid>,
}

static ANALYSIS: Mutex<Analysis> = Mutex::new(Analysis { counters: [0.0; CTR_COUNT], last_error: Vec::new(), grids: Vec::new() });

fn analysis() -> MutexGuard<'static, Analysis> {
    ANALYSIS.lock().unwrap_or_else(|p| p.into_inner())
}

impl Analysis {
    fn set_err(&mut self, msg: &str) {
        self.last_error = msg.as_bytes().to_vec();
    }

    fn refuse(&mut self, msg: &str) {
        self.counters[CTR_REFUSALS] += 1.0;
        self.set_err(msg);
    }

    fn slot_of(&self, id: i64) -> Option<usize> {
        let (s, generation) = buffers::split_id(id)?;
        let g = self.grids.get(s)?;
        if !g.live || g.generation != generation {
            return None;
        }
        Some(s)
    }

    fn adopt(&mut self, data: Vec<f64>, rows: usize, cols: usize, x_step: f64, y_step: f64) -> i64 {
        if let Some(i) = self.grids.iter().position(|g| !g.live) {
            let generation = self.grids[i].generation;
            self.grids[i] = Grid { data, rows, cols, x_step, y_step, generation, live: true };
            self.counters[CTR_GRIDS_LIVE] += 1.0;
            return buffers::make_id(i, generation);
        }
        if self.grids.try_reserve(1).is_err() {
            self.set_err("out of memory growing the grid table");
            return 0;
        }
        self.grids.push(Grid { data, rows, cols, x_step, y_step, generation: 1, live: true });
        self.counters[CTR_GRIDS_LIVE] += 1.0;
        buffers::make_id(self.grids.len() - 1, 1)
    }

    fn free(&mut self, id: i64) -> i32 {
        let Some(s) = self.slot_of(id) else {
            return STALE;
        };
        let g = &mut self.grids[s];
        g.data = Vec::new();
        g.live = false;
        g.generation = buffers::next_generation(g.generation);
        self.counters[CTR_GRIDS_LIVE] -= 1.0;
        OK
    }

    fn rows(&self, id: i64) -> f64 {
        self.slot_of(id).map_or(-1.0, |s| f64_of_usize(self.grids[s].rows))
    }

    fn cols(&self, id: i64) -> f64 {
        self.slot_of(id).map_or(-1.0, |s| f64_of_usize(self.grids[s].cols))
    }

    fn y_step(&self, id: i64) -> f64 {
        self.slot_of(id).map_or(-1.0, |s| self.grids[s].y_step)
    }

    /// 0-based; 0 outside the grid or for a stale id.
    fn at(&self, id: i64, row: usize, col: usize) -> f64 {
        let Some(s) = self.slot_of(id) else {
            return 0.0;
        };
        let g = &self.grids[s];
        if row >= g.rows || col >= g.cols {
            return 0.0;
        }
        g.data[row * g.cols + col]
    }

    /// The column of the row's largest value, 0-based; -1 for a stale id or a row outside the grid.
    fn arg_max_in_row(&self, id: i64, row: usize) -> f64 {
        let Some(s) = self.slot_of(id) else {
            return -1.0;
        };
        let g = &self.grids[s];
        if row >= g.rows {
            return -1.0;
        }
        let mut best: usize = 0;
        let mut bv: f64 = -1.0;
        for c in 0..g.cols {
            let v = g.data[row * g.cols + c];
            if v > bv {
                bv = v;
                best = c;
            }
        }
        f64_of_usize(best)
    }
}

// ---------------------------------------------------------------- reading a buffer as the Zig reads it

/// The buffer `id` names, looked up `lookups` times (each lookup of a stale id is counted, as each of the Zig's
/// frameCount, channelCount and sampleRate counts it); None when it names no live buffer.
fn buffer(id: i64, lookups: usize) -> Option<View> {
    let mut s = buffers::sound();
    // every lookup is made, as the Zig asks each of its shape functions before it tests any answer
    for _ in 1..lookups {
        let _ = s.slot_of(id);
    }
    s.view(id)
}

/// Adds n to sound.refusals: the Zig's getSample counts each read of a channel past the buffer's.
fn count_bad_reads(n: usize) {
    if n > 0 {
        buffers::sound().bump(buffers::CTR_REFUSALS, f64_of_usize(n));
    }
}

/// One sample as getSample reads it, the frame known to be in range: 0 for a channel past the buffer's.
fn sample(v: &View, frame: usize, ch: u32) -> f64 {
    if ch >= v.channels {
        return 0.0;
    }
    let at = frame * usize::try_from(v.channels).unwrap_or(0) + usize::try_from(ch).unwrap_or(0);
    f64::from(v.data[at])
}

/// The Ring face's 1-based index as the engine's 0-based one: below 1 is out of range (usize::MAX).
fn idx0(i1: i64) -> usize {
    if i1 < 1 {
        return usize::MAX;
    }
    usize::try_from(i1 - 1).unwrap_or(usize::MAX)
}

/// The Ring face's 1-based channel: below 1, or past u32, is out of range (u32::MAX).
fn chan0(ch1: i64) -> u32 {
    if ch1 < 1 {
        return u32::MAX;
    }
    u32::try_from(ch1 - 1).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------- windows

/// Hann: a rectangular window would smear a pure tone across every bin.
fn hann(n: usize, i: usize) -> f64 {
    if n <= 1 {
        return 1.0;
    }
    let x = f64_of_usize(i) / f64_of_usize(n - 1);
    0.5 - 0.5 * (2.0 * std::f64::consts::PI * x).zcos()
}

/// The smallest power of two at least n, or None past 2^63 (where the Zig's search never ends).
fn next_pow2(n: usize) -> Option<usize> {
    let mut m: usize = 1;
    while m < n {
        m = m.checked_shl(1).filter(|&x| x != 0)?;
    }
    Some(m)
}

fn zeros(n: usize) -> Option<Vec<f64>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0.0);
    Some(v)
}

// ---------------------------------------------------------------- spectrum

/// The scaled magnitudes of one window starting at `start`, and how many reads hit a channel past the buffer's.
fn window_magnitudes(v: &View, ch: u32, start: usize, n: usize, bins: usize) -> Option<(Vec<f64>, usize)> {
    let mut re = zeros(n)?;
    let mut im = zeros(n)?;
    let mut mag = zeros(n)?;
    let mut bad = 0usize;
    for (i, r) in re.iter_mut().enumerate() {
        let f = start.saturating_add(i);
        let x = if f < v.frames {
            if ch >= v.channels {
                bad += 1;
            }
            sample(v, f, ch)
        } else {
            0.0
        };
        *r = x * hann(n, i);
    }
    fft::magnitudes(&mut re, &mut im, &mut mag).ok()?;
    // a full-scale sine reads ~1.0: the window halves the energy and the FFT multiplies by n
    let scale = 2.0 / (f64_of_usize(n) * 0.5);
    let out: Vec<f64> = mag[..bins].iter().map(|m| m * scale).collect();
    Some((out, bad))
}

fn spectrum_in(a: &mut Analysis, id: i64, ch: u32, start: usize, fft_size: usize) -> i64 {
    let view = buffer(id, 2);
    let (frames, rate) = view.as_ref().map_or((0, -1.0), |v| (v.frames, f64::from(v.rate)));
    let Some(v) = view.filter(|_| frames > 0 && rate > 0.0) else {
        a.refuse("spectrum: that buffer is empty or stale");
        return 0;
    };
    let n = match next_pow2(fft_size) {
        Some(n) if (8..=1 << 20).contains(&n) => n,
        _ => {
            a.refuse("spectrum: fft size must be 8..1048576");
            return 0;
        }
    };
    let bins = n / 2 + 1;
    let Some((out, bad)) = window_magnitudes(&v, ch, start, n, bins) else {
        return 0;
    };
    count_bad_reads(bad);
    a.counters[CTR_TRANSFORMS] += 1.0;
    a.adopt(out, 1, bins, 0.0, rate / f64_of_usize(n))
}

/// spectrum(buffer, channel from 1, start frame from 1, fft size) -> a grid, or 0
pub fn spectrum(id: i64, ch1: i64, start1: i64, fft_size: usize) -> Result<i64, String> {
    let mut a = analysis();
    Ok(spectrum_in(&mut a, id, chan0(ch1), idx0(start1), fft_size))
}

/// dominantfrequency(buffer, channel from 1, fft size) -> Hz, or -1
pub fn dominant_frequency(id: i64, ch1: i64, fft_size: usize) -> Result<f64, String> {
    let mut a = analysis();
    let gid = spectrum_in(&mut a, id, chan0(ch1), 0, fft_size);
    if gid == 0 {
        return Ok(-1.0);
    }
    let bin = a.arg_max_in_row(gid, 0);
    let hz = if bin < 0.0 { -1.0 } else { bin * a.y_step(gid) };
    a.free(gid);
    Ok(hz)
}

// ---------------------------------------------------------------- spectrogram

/// Rows [from, to) of a spectrogram into `out` (those rows' bins only); the reads of a channel past the buffer's. A row
/// whose buffers cannot be had ends the slice, its rows left at 0 (the Zig leaves them uninitialised).
#[allow(clippy::too_many_arguments)]
fn spectrogram_rows(v: &View, ch: u32, n: usize, hop: usize, bins: usize, from: usize, to: usize, out: &mut [f64]) -> usize {
    let mut bad = 0usize;
    for row in from..to {
        let start = row.saturating_mul(hop);
        let Some((mags, b)) = window_magnitudes(v, ch, start, n, bins) else {
            return bad;
        };
        bad += b;
        let at = (row - from) * bins;
        out[at..at + bins].copy_from_slice(&mags);
    }
    bad
}

/// Rows [from, to) on a thread of their own, into a buffer of their own: the rows, and the bad reads.
#[allow(clippy::too_many_arguments)]
fn spectrogram_slice(v: &View, ch: u32, n: usize, hop: usize, bins: usize, from: usize, to: usize) -> (Vec<f64>, usize) {
    let mut out = vec![0.0; (to - from) * bins];
    let bad = spectrogram_rows(v, ch, n, hop, bins, from, to, &mut out);
    (out, bad)
}

fn spectrogram_in(a: &mut Analysis, id: i64, ch: u32, fft_size: usize, hop: usize, threads: u32) -> i64 {
    let view = buffer(id, 2);
    let (frames, rate) = view.as_ref().map_or((0, -1.0), |v| (v.frames, f64::from(v.rate)));
    let Some(v) = view.filter(|_| frames > 0 && rate > 0.0) else {
        a.refuse("spectrogram: that buffer is empty or stale");
        return 0;
    };
    let Some(n) = next_pow2(fft_size).filter(|n| (8..=1 << 18).contains(n)) else {
        a.refuse("spectrogram: fft size 8..262144 and hop > 0");
        return 0;
    };
    let h = if hop == 0 { n / 4 } else { hop };
    if h == 0 {
        a.refuse("spectrogram: fft size 8..262144 and hop > 0");
        return 0;
    }
    if frames <= n {
        a.refuse("spectrogram: the sound is shorter than one window");
        return 0;
    }
    let rows = (frames - n) / h + 1;
    let bins = n / 2 + 1;
    let Some(mut out) = rows.checked_mul(bins).and_then(zeros) else {
        a.set_err("out of memory allocating the spectrogram");
        return 0;
    };

    let mut nthreads = usize::try_from(threads.max(1)).unwrap_or(1);
    if nthreads > 32 {
        nthreads = 32;
    }
    if rows < nthreads * 2 {
        nthreads = 1;
    }

    let bad = if nthreads == 1 {
        spectrogram_rows(&v, ch, n, h, bins, 0, rows, &mut out)
    } else {
        // each slice on a thread of its own, into its own buffer, copied into place once every thread is done; a
        // slice whose thread cannot be spawned is done here rather than lost, as the Zig does it
        let per = rows / nthreads;
        let vr = &v;
        let slices: Vec<(usize, Vec<f64>, usize)> = std::thread::scope(|sc| {
            let mut pending = Vec::new();
            let mut done = Vec::new();
            for t in 0..nthreads {
                let from = t * per;
                let to = if t + 1 == nthreads { rows } else { (t + 1) * per };
                match std::thread::Builder::new().spawn_scoped(sc, move || spectrogram_slice(vr, ch, n, h, bins, from, to)) {
                    Ok(j) => pending.push((from, j)),
                    Err(_) => {
                        let (rows_out, b) = spectrogram_slice(vr, ch, n, h, bins, from, to);
                        done.push((from, rows_out, b));
                    }
                }
            }
            for (from, j) in pending {
                let (rows_out, b) = j.join().unwrap_or_default();
                done.push((from, rows_out, b));
            }
            done
        });
        let mut bad = 0usize;
        for (from, rows_out, b) in slices {
            let at = from * bins;
            let len = rows_out.len().min(out.len().saturating_sub(at));
            out[at..at + len].copy_from_slice(&rows_out[..len]);
            bad += b;
        }
        bad
    };
    count_bad_reads(bad);
    a.counters[CTR_TRANSFORMS] += f64_of_usize(rows);
    a.adopt(out, rows, bins, f64_of_usize(h) / rate, rate / f64_of_usize(n))
}

/// spectrogram(buffer, channel from 1, fft size, hop, threads) -> a grid, or 0
pub fn spectrogram(id: i64, ch1: i64, fft_size: usize, hop: usize, threads: u32) -> Result<i64, String> {
    let mut a = analysis();
    Ok(spectrogram_in(&mut a, id, chan0(ch1), fft_size, hop, threads))
}

// ---------------------------------------------------------------- onsets and tempo

fn onsets_in(a: &mut Analysis, id: i64, ch: u32, fft_size: usize, hop: usize, sensitivity: f64) -> i64 {
    let sg = spectrogram_in(a, id, ch, fft_size, hop, 4);
    if sg == 0 {
        return 0;
    }
    let result = onsets_of(a, sg, sensitivity);
    a.free(sg);
    result
}

/// The onset grid of spectrogram `sg` (still live): spectral flux, an absolute floor, a moving average, local peaks,
/// at most one onset per 50 ms.
fn onsets_of(a: &mut Analysis, sg: i64, sensitivity: f64) -> i64 {
    let Some(s) = a.slot_of(sg) else {
        return 0;
    };
    let (rows, cols, x_step) = (a.grids[s].rows, a.grids[s].cols, a.grids[s].x_step);
    if rows < 3 {
        a.refuse("onsets: too short to find anything");
        return 0;
    }
    let Some(mut flux) = zeros(rows) else {
        return 0;
    };
    let mut mag_total: f64 = 0.0;
    {
        let d = &a.grids[s].data;
        for r in 1..rows {
            let mut sum: f64 = 0.0;
            let mut tot: f64 = 0.0;
            for c in 0..cols {
                let cur = d[r * cols + c];
                let delta = cur - d[(r - 1) * cols + c];
                if delta > 0.0 {
                    sum += delta;
                }
                tot += cur;
            }
            flux[r] = sum;
            mag_total += tot;
        }
    }

    // an absolute floor as well as a relative one: a steady tone's flux is noise with peaks above its own mean
    let mean_mag = mag_total / f64_of_usize(rows - 1);
    let floor_abs = mean_mag * 0.02;

    const W: usize = 8;
    let mut times: Vec<f64> = Vec::new();
    let mut last_row: usize = 0;
    let mut found_any = false;
    for r in 1..rows - 1 {
        let lo = if r > W { r - W } else { 0 };
        let hi = rows.min(r + W);
        let mut mean: f64 = 0.0;
        for f in &flux[lo..hi] {
            mean += f;
        }
        mean /= f64_of_usize(hi - lo);
        if flux[r] <= floor_abs {
            continue;
        }
        if flux[r] <= mean * (1.0 + sensitivity) {
            continue;
        }
        if flux[r] < flux[r - 1] || flux[r] < flux[r + 1] {
            continue;
        }
        if found_any && (f64_of_usize(r - last_row) * x_step) < 0.05 {
            continue;
        }
        if times.try_reserve(1).is_err() {
            break;
        }
        times.push(f64_of_usize(r) * x_step);
        last_row = r;
        found_any = true;
    }

    let count = times.len();
    let Some(mut out) = zeros(count.max(1)) else {
        return 0;
    };
    out[..count].copy_from_slice(&times);
    a.adopt(out, 1, count, 0.0, 0.0)
}

/// onsets(buffer, channel from 1, fft size, hop, sensitivity) -> a grid of onset times in seconds, or 0
pub fn onsets(id: i64, ch1: i64, fft_size: usize, hop: usize, sensitivity: f64) -> Result<i64, String> {
    let mut a = analysis();
    Ok(onsets_in(&mut a, id, chan0(ch1), fft_size, hop, sensitivity))
}

/// tempo(buffer, channel from 1) -> beats per minute from the MEDIAN gap between onsets, or -1
pub fn tempo(id: i64, ch1: i64) -> Result<f64, String> {
    let mut a = analysis();
    let oid = onsets_in(&mut a, id, chan0(ch1), 2048, 512, 0.35);
    if oid == 0 {
        return Ok(-1.0);
    }
    let bpm = tempo_of(&mut a, oid);
    a.free(oid);
    Ok(bpm)
}

fn tempo_of(a: &mut Analysis, oid: i64) -> f64 {
    let n = usize_trunc(a.cols(oid).max(0.0)).unwrap_or(0);
    if n < 3 {
        a.refuse("tempo: fewer than three onsets -- not enough to time anything");
        return -1.0;
    }
    let mut gaps: Vec<f64> = (0..n - 1).map(|i| a.at(oid, 0, i + 1) - a.at(oid, 0, i)).collect();
    gaps.sort_by(f64::total_cmp);
    let med = gaps[gaps.len() / 2];
    if med <= 0.0001 {
        return -1.0;
    }
    60.0 / med
}

// ---------------------------------------------------------------- loudness (ITU-R BS.1770-4)

const PRE_B: [f64; 3] = [1.53512485958697, -2.69169618940638, 1.19839281085285];
const PRE_A: [f64; 3] = [1.0, -1.69065929318241, 0.73248077421585];
const RLB_B: [f64; 3] = [1.0, -2.0, 1.0];
const RLB_A: [f64; 3] = [1.0, -1.99004745483398, 0.99007225036621];

fn biquad_in_place(x: &mut [f64], b: [f64; 3], a: [f64; 3]) {
    let mut x1: f64 = 0.0;
    let mut x2: f64 = 0.0;
    let mut y1: f64 = 0.0;
    let mut y2: f64 = 0.0;
    for v in x.iter_mut() {
        let input = *v;
        let out = b[0] * input + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
        x2 = x1;
        x1 = input;
        y2 = y1;
        y1 = out;
        *v = out;
    }
}

/// Channel `ch` of the buffer, K-weighted, into `buf`.
fn k_weighted(v: &View, ch: u32, buf: &mut [f64]) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = sample(v, i, ch);
    }
    biquad_in_place(buf, PRE_B, PRE_A);
    biquad_in_place(buf, RLB_B, RLB_A);
}

/// The live buffer's frames, channels and rate after `lookups` lookups; None (frames 0) for a stale id.
fn shape(id: i64, lookups: usize) -> Option<(View, usize, u32, f64)> {
    let v = buffer(id, lookups)?;
    let (frames, chans, rate) = (v.frames, v.channels, f64::from(v.rate));
    Some((v, frames, chans, rate))
}

/// One implementation behind the momentary, short-term and support measures: the LOUDEST window, ungated.
fn windowed_loudness(a: &mut Analysis, id: i64, window: usize, hop: usize, require_full: bool) -> f64 {
    let got = shape(id, 3);
    let (frames, chans) = got.as_ref().map_or((0, 0), |g| (g.1, g.2));
    let Some((v, _, _, rate)) = got.filter(|_| frames > 0 && chans > 0) else {
        a.refuse("windowed loudness: that buffer is empty or stale");
        return -1000.0;
    };
    if (rate - 48000.0).abs() > 0.5 {
        a.refuse("windowed loudness: BS.1770 K-weighting is specified at 48 kHz -- resample first");
        return -1000.0;
    }
    if require_full && frames < window {
        a.refuse("windowed loudness: shorter than one window");
        return -1000.0;
    }
    let win = window.min(frames);
    let n_windows = if frames <= win { 1 } else { (frames - win) / hop + 1 };
    let (Some(mut z), Some(mut buf)) = (zeros(n_windows), zeros(frames)) else {
        return -1000.0;
    };
    for ch in 0..chans {
        k_weighted(&v, ch, &mut buf);
        let gw: f64 = 1.0; // L/R/C weigh 1.0; this plane does not claim surround
        for (wi, zw) in z.iter_mut().enumerate() {
            let from = wi * hop;
            let mut acc: f64 = 0.0;
            for x in &buf[from..from + win] {
                acc += x * x;
            }
            *zw += gw * (acc / f64_of_usize(win));
        }
    }
    let mut best: f64 = 0.0;
    for x in &z {
        best = best.max(*x);
    }
    if best <= 0.0 {
        return -1000.0;
    }
    -0.691 + 10.0 * best.zlog10()
}

/// loudnessmomentary(buffer) -> the loudest 400 ms window, ungated, LUFS; -1000 when shorter than one window
pub fn loudness_momentary(id: i64) -> Result<f64, String> {
    let mut a = analysis();
    Ok(windowed_loudness(&mut a, id, 4800 * 4, 4800, true))
}

/// loudnessshortterm(buffer) -> the loudest 3 s window, ungated, LUFS; -1000 when shorter than one window
pub fn loudness_short_term(id: i64) -> Result<f64, String> {
    let mut a = analysis();
    Ok(windowed_loudness(&mut a, id, 48000 * 3, 4800 * 4, true))
}

/// loudnessofsupport(buffer) -> the K-weighted level over the sound's own length (NOT a standard LUFS figure)
pub fn loudness_of_support(id: i64) -> Result<f64, String> {
    let mut a = analysis();
    let frames = buffer(id, 1).map_or(0, |v| v.frames);
    if frames == 0 {
        a.refuse("loudnessOfSupport: that buffer is empty or stale");
        return Ok(-1000.0);
    }
    Ok(windowed_loudness(&mut a, id, frames, frames, false))
}

/// loudnessmetricname() -> the name of what loudnessofsupport measures
pub fn loudness_metric_name() -> Result<Vec<u8>, String> {
    Ok(b"K-weighted level over the sound's support (BS.1770 weighting, NOT integrated LUFS)".to_vec())
}

/// loudness(buffer) -> integrated loudness, LUFS: 400 ms blocks at 75% overlap, an absolute gate at -70 LUFS, a
/// relative gate 10 LU below the gated mean; -1000 for silence, another rate than 48 kHz, or less than one block
pub fn loudness(id: i64) -> Result<f64, String> {
    let mut a = analysis();
    let got = shape(id, 3);
    let (frames, chans) = got.as_ref().map_or((0, 0), |g| (g.1, g.2));
    let Some((v, _, _, rate)) = got.filter(|_| frames > 0 && chans > 0) else {
        a.refuse("loudness: that buffer is empty or stale");
        return Ok(-1000.0);
    };
    if (rate - 48000.0).abs() > 0.5 {
        a.refuse("loudness: BS.1770 K-weighting is specified at 48 kHz -- resample first");
        return Ok(-1000.0);
    }
    let block: usize = 4800 * 4; // 400 ms
    let step: usize = 4800; // 100 ms -> 75% overlap
    if frames < block {
        a.refuse("loudness: shorter than one 400 ms block");
        return Ok(-1000.0);
    }
    let (Some(mut z_sum), Some(mut buf)) = (zeros((frames - block) / step + 1), zeros(frames)) else {
        return Ok(-1000.0);
    };
    for ch in 0..chans {
        k_weighted(&v, ch, &mut buf);
        let gw: f64 = 1.0;
        for (bi, zs) in z_sum.iter_mut().enumerate() {
            let from = bi * step;
            let mut acc: f64 = 0.0;
            for x in &buf[from..from + block] {
                acc += x * x;
            }
            *zs += gw * (acc / f64_of_usize(block));
        }
    }

    // absolute gate at -70 LUFS
    let mut kept: Vec<f64> = Vec::new();
    for &z in &z_sum {
        if z <= 0.0 {
            continue;
        }
        let l = -0.691 + 10.0 * z.zlog10();
        if l > -70.0 && kept.try_reserve(1).is_ok() {
            kept.push(z);
        }
    }
    if kept.is_empty() {
        return Ok(-1000.0);
    }

    // relative gate: 10 LU below the mean of what survived the absolute gate
    let mut mean: f64 = 0.0;
    for z in &kept {
        mean += z;
    }
    mean /= f64_of_usize(kept.len());
    let rel = -0.691 + 10.0 * mean.zlog10() - 10.0;

    let mut final_sum: f64 = 0.0;
    let mut final_n: usize = 0;
    for &z in &kept {
        let l = -0.691 + 10.0 * z.zlog10();
        if l > rel {
            final_sum += z;
            final_n += 1;
        }
    }
    if final_n == 0 {
        return Ok(-1000.0);
    }
    Ok(-0.691 + 10.0 * (final_sum / f64_of_usize(final_n)).zlog10())
}

// ---------------------------------------------------------------- the grids, from the Ring face

/// gridrows(grid) -> its rows, or -1
pub fn grid_rows(id: i64) -> Result<f64, String> {
    Ok(analysis().rows(id))
}

/// gridcols(grid) -> its columns, or -1
pub fn grid_cols(id: i64) -> Result<f64, String> {
    Ok(analysis().cols(id))
}

/// gridxstep(grid) -> the seconds per row, or -1
pub fn grid_x_step(id: i64) -> Result<f64, String> {
    let a = analysis();
    Ok(a.slot_of(id).map_or(-1.0, |s| a.grids[s].x_step))
}

/// gridystep(grid) -> the hertz per column, or -1
pub fn grid_y_step(id: i64) -> Result<f64, String> {
    Ok(analysis().y_step(id))
}

/// gridat(grid, row from 1, column from 1) -> the value, or 0
pub fn grid_at(id: i64, row1: i64, col1: i64) -> Result<f64, String> {
    Ok(analysis().at(id, idx0(row1), idx0(col1)))
}

/// gridmax(grid) -> the largest value (0 at least), or 0
pub fn grid_max(id: i64) -> Result<f64, String> {
    let a = analysis();
    let Some(s) = a.slot_of(id) else {
        return Ok(0.0);
    };
    let mut mx: f64 = 0.0;
    for v in &a.grids[s].data {
        mx = mx.max(*v);
    }
    Ok(mx)
}

/// gridargmaxinrow(grid, row from 1) -> the column of the row's largest value, from 1; -1 stays -1
pub fn grid_arg_max_in_row(id: i64, row1: i64) -> Result<f64, String> {
    let v = analysis().arg_max_in_row(id, idx0(row1));
    Ok(if v < 0.0 { -1.0 } else { v + 1.0 })
}

/// gridfree(grid) -> 0, or 2 (stale)
pub fn grid_free(id: i64) -> Result<i32, String> {
    Ok(analysis().free(id))
}

/// analysiscounter(i) -> analysis counter i (0 grids live, 1 transforms, 2 refusals), 0 past them
pub fn analysis_counter(i: usize) -> Result<f64, String> {
    Ok(analysis().counters.get(i).copied().unwrap_or(0.0))
}

/// analysislasterror() -> the last analysis refusal's words
pub fn analysis_last_error() -> Result<Vec<u8>, String> {
    Ok(analysis().last_error.clone())
}

#[cfg(test)]
mod tests {
    //! soundanalysis.zig's own tests, ported (their channels and frames 1-based here, as the Ring face takes them).
    use super::*;
    use crate::num::f32_of;

    fn tone(hz: f64, secs: f64, amp: f64, rate: u32) -> i64 {
        let n = usize_trunc(secs * f64::from(rate)).unwrap_or(0);
        let data: Vec<f32> = (0..n)
            .map(|i| f32_of(amp * (2.0 * std::f64::consts::PI * hz * (f64_of_usize(i) / f64::from(rate))).sin()))
            .collect();
        buffers::sound().adopt(data, n, 1, rate)
    }

    fn ok<T: Default>(r: Result<T, String>) -> T {
        r.unwrap_or_default()
    }

    #[test]
    fn a_1khz_sine_is_in_the_1khz_bin() {
        let id = tone(1000.0, 0.5, 0.8, 48000);
        let g = ok(spectrum(id, 1, 1, 4096));
        assert!(g != 0);
        assert_eq!(ok(grid_rows(g)), 1.0);
        assert_eq!(ok(grid_cols(g)), 2049.0);
        let bin = ok(grid_arg_max_in_row(g, 1)) - 1.0;
        let hz = bin * ok(grid_y_step(g));
        assert!((hz - 1000.0).abs() <= ok(grid_y_step(g)) * 1.5);
        let far = ok(grid_at(g, 1, stz_seam::exact_i64(bin + 201.0).unwrap_or(1)));
        assert!(far < ok(grid_max(g)) * 0.01);
        assert_eq!(ok(grid_free(g)), OK);
        assert_eq!(ok(grid_free(g)), STALE);
        assert_eq!(ok(grid_rows(g)), -1.0);
        buffers::sound().free(id);
    }

    #[test]
    fn amplitude_on_a_bin_and_off_one() {
        let bin_hz = 48000.0 / 4096.0;
        let a = tone(bin_hz * 85.0, 0.5, 0.8, 48000);
        let ga = ok(spectrum(a, 1, 1, 4096));
        assert!((ok(grid_max(ga)) - 0.8).abs() < 0.01);
        let b = tone(1000.0, 0.5, 0.8, 48000);
        let gb = ok(spectrum(b, 1, 1, 4096));
        assert!(ok(grid_max(gb)) < ok(grid_max(ga)));
        assert!((ok(grid_max(gb)) - 0.744).abs() < 0.01);
    }

    #[test]
    fn dominant_frequency_names_the_pitch() {
        let id = tone(440.0, 0.3, 0.5, 48000);
        assert!((ok(dominant_frequency(id, 1, 8192)) - 440.0).abs() < 8.0);
    }

    #[test]
    fn one_thread_and_four_agree_exactly() {
        let id = tone(700.0, 1.0, 0.6, 48000);
        let a = ok(spectrogram(id, 1, 1024, 256, 1));
        let b = ok(spectrogram(id, 1, 1024, 256, 4));
        let st = analysis();
        let (sa, sb) = (st.slot_of(a).unwrap_or(0), st.slot_of(b).unwrap_or(0));
        assert_eq!(st.grids[sa].rows, st.grids[sb].rows);
        assert_eq!(st.grids[sa].data, st.grids[sb].data);
        assert_eq!(st.grids[sa].x_step, 256.0 / 48000.0);
        assert_eq!(st.grids[sa].y_step, 48000.0 / 1024.0);
    }

    #[test]
    fn four_clicks_and_their_tempo() {
        let rate: u32 = 48000;
        let n = 96000;
        let mut data = vec![0.0f32; n];
        for k in 0..4usize {
            let at = k * 24000;
            for i in 0..2000usize {
                let env = 1.0 - f64_of_usize(i) / 2000.0;
                let t = f64_of_usize(i) / 48000.0;
                data[at + i] = f32_of(0.9 * env * (2.0 * std::f64::consts::PI * 1200.0 * t).sin());
            }
        }
        let id = buffers::sound().adopt(data, n, 1, rate);
        let o = ok(onsets(id, 1, 1024, 256, 0.5));
        let found = ok(grid_cols(o));
        assert!((3.0..=6.0).contains(&found), "{found}");
        assert!((ok(tempo(id, 1)) - 120.0).abs() < 12.0);
        // the guard's values, worked out from the Zig's arithmetic
        assert_eq!(found, 4.0);
        for (k, t) in [0.032, 0.48533333333333334, 0.9866666666666666, 1.488].iter().enumerate() {
            let col = i64::try_from(k + 1).unwrap_or(0);
            assert!((ok(grid_at(o, 1, col)) - t).abs() < 1e-12);
        }
        assert!((ok(tempo(id, 1)) - 122.28260869565217).abs() < 1e-9);
    }

    #[test]
    fn a_steady_tone_has_no_onsets() {
        let id = tone(440.0, 2.0, 0.5, 48000);
        let o = ok(onsets(id, 1, 2048, 512, 0.35));
        assert!(ok(grid_cols(o)) <= 1.0);
        assert_eq!(ok(tempo(id, 1)), -1.0);
    }

    #[test]
    fn loudness_doubles_by_six() {
        let q = tone(1000.0, 1.0, 0.1, 48000);
        let l = tone(1000.0, 1.0, 0.2, 48000);
        let (lq, ll) = (ok(loudness(q)), ok(loudness(l)));
        assert!(lq > -1000.0 && ll > -1000.0);
        assert!((ll - lq - 6.02).abs() < 0.1);
        let other = tone(1000.0, 1.0, 0.5, 44100);
        assert_eq!(ok(loudness(other)), -1000.0);
        let silent = buffers::sound().adopt(vec![0.0; 96000], 96000, 1, 48000);
        assert_eq!(ok(loudness(silent)), -1000.0);
    }

    /// A tone built as the guard builds it: w = 2 pi hz / 48000, sample i = amp * sin(w * i).
    fn guard_tone(hz: f64, frames: usize, amp: f64) -> i64 {
        let w = 2.0 * 3.141592653589793 * hz / 48000.0;
        let data: Vec<f32> = (0..frames).map(|i| f32_of(amp * (w * f64_of_usize(i)).sin())).collect();
        buffers::sound().adopt(data, frames, 1, 48000)
    }

    #[test]
    fn the_guard_values() {
        let near = |a: f64, b: f64, t: f64| assert!((a - b).abs() <= t, "{a} vs {b}");
        let dc = buffers::sound().adopt(vec![1.0; 64], 64, 1, 8000);
        let g = ok(spectrum(dc, 1, 1, 8));
        near(ok(grid_at(g, 1, 1)), 1.75, 1e-12);
        let t1 = guard_tone(1000.0, 24000, 0.8);
        let g1 = ok(spectrum(t1, 1, 1, 4096));
        assert_eq!(ok(grid_arg_max_in_row(g1, 1)), 86.0);
        near(ok(grid_max(g1)), 0.7441386939643901, 1e-9);
        near(ok(grid_at(g1, 1, 286)), 2.868769086431677e-08, 1e-12);
        let t440 = guard_tone(440.0, 14400, 0.5);
        assert_eq!(ok(dominant_frequency(t440, 1, 8192)), 439.453125);
        let t700 = guard_tone(700.0, 48000, 0.6);
        let sg = ok(spectrogram(t700, 1, 1024, 256, 1));
        assert_eq!(ok(grid_arg_max_in_row(sg, 11)), 16.0);
        near(ok(grid_at(sg, 100, 16)), 0.5976996802079309, 1e-9);
        let q = guard_tone(1000.0, 48000, 0.1);
        near(ok(loudness(q)), -23.003638357770598, 1e-9);
        let short = guard_tone(880.0, 2880, 0.5);
        near(ok(loudness_of_support(short)), -9.258202617126496, 1e-9);
    }

    #[test]
    fn the_support_measure_sees_an_earcon() {
        let short = tone(880.0, 0.06, 0.5, 48000);
        let block = tone(880.0, 0.40, 0.5, 48000);
        assert_eq!(ok(loudness(short)), -1000.0);
        assert_eq!(ok(loudness_momentary(short)), -1000.0);
        let l_block = ok(loudness(block));
        assert!(l_block > -20.0 && l_block < 0.0);
        let (s_short, s_block) = (ok(loudness_of_support(short)), ok(loudness_of_support(block)));
        assert!(s_short > -20.0 && s_short < 0.0);
        assert!((s_block - s_short).abs() < 1.0);
        assert!((l_block - s_block).abs() < 1.0);
        let name = ok(loudness_metric_name());
        assert!(String::from_utf8_lossy(&name).contains("NOT integrated LUFS"));
    }
}
