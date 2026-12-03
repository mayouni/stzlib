//! The perf group: the engine's senses (memory, CPU), the metric series, the request trace ring, the frame profiler,
//! the trace scope and the metric family. Ported from engine/src/perf.zig (stzlib 9f08c4dec) function for function,
//! with the bridge's answers of ring_bridge_perf.zig. The senses are `os.rs`.
//!
//! Objects cross as handles in Haro's one table. The null handle 0 is "no object" and answers the neutral value the
//! Zig function answers for a null pointer; a destroyed object's handle is refused, as the Zig bridge's
//! `getHandleOrRaise` raises.
//!
//! RUSTPORT-SHAREDOBJECT-01: a timer family's child histogram is `stz_histcore::Histogram`, the type stz_histogram's
//! natives read, so stzLatencyHistogram.haro hands it to them and both libraries see one object.
//!
//! Differences from the Zig, each recorded in the group's report:
//!
//! * texts are kept whole: a trace id (Zig keeps 64 bytes), a trace path (96), a frame name (48), a profiler path
//!   (Zig drops the frames that pass 255 bytes), the trace scope (64) and a family key (128, so two keys sharing their
//!   first 128 bytes were one child);
//! * a value or a time recorded in a series, and a percentile, are finite: NaN and the infinities are refused (Zig
//!   stores them, and answers a NaN percentile with a sample of no defined rank: 1 in perf's guard, scene 9);
//! * a capacity, an index and a kind are whole numbers: a fraction is refused (Zig cuts it), and so is a kind past
//!   255 or below 0 (Zig's cast to u8 stops the host);
//! * a family's children are its own: destroying a child series alone is refused (Zig frees it, and the family frees
//!   it again), and after the family is destroyed its child series' handles are refused. Its child histograms stay
//!   live in Haro's table (the seam has no way for a library to retire an id it holds without being passed it); Zig
//!   frees them and leaves every copy of their handle pointing at freed memory;
//! * the sampler waits on a condition, so stopping it wakes it at once; Zig's sleeps the whole interval first, so a
//!   long interval held the stop (and destroy) that long.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use stz_seam::{Answer, Args, Refusal};

/// A lock taken back when poisoned: every guarded state here is plain numbers and buffers, whole after any panic.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Zig's `@floatFromInt` of a count: exact below 2^53, which every count of a buffer in memory is.
fn float(n: usize) -> f64 {
    n as f64
}

/// A 1-based index `i` inside 1..=n, as the 0-based position; None outside (Zig's `i_f < 1 or i_f > n`).
fn position(i: i64, n: usize) -> Option<usize> {
    usize::try_from(i).ok().filter(|&i| i >= 1 && i <= n).map(|i| i - 1)
}

/// A capacity of at least `min`, as Zig's `if (cap_f < min) return null; @intFromFloat(cap_f)`.
fn capacity(cap: i64, min: i64) -> Option<usize> {
    if cap < min {
        return None;
    }
    usize::try_from(cap).ok()
}

/// A vector of `n` copies of `x`, or None when the memory cannot be had (Zig's allocator answers null there).
fn filled<T: Clone>(n: usize, x: T) -> Option<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, x);
    Some(v)
}

/// A count read back as the i64 the seam carries.
fn int(x: u64) -> Result<i64, String> {
    i64::try_from(x).map_err(|_| format!("the count {x} passes the largest 64-bit integer"))
}

// ---- the senses ------------------------------------------------------------------------------------------------------

pub use crate::os::{cpu_ns, mem_peak, mem_rss, sys_mem_free, sys_mem_total};

// ---- the metric series -----------------------------------------------------------------------------------------------

struct SeriesData {
    times: Vec<f64>,
    values: Vec<f64>,
    cap: usize,
    count: u64,
    head: usize,
    /// set when the family that owned the series was destroyed
    dead: bool,
}

impl SeriesData {
    fn full(&self) -> bool {
        usize::try_from(self.count).map_or(true, |c| c >= self.cap)
    }

    fn size(&self) -> usize {
        if self.full() { self.cap } else { usize::try_from(self.count).unwrap_or(self.cap) }
    }

    /// The physical slot of logical position i (0-based, oldest first).
    fn phys(&self, i: usize) -> usize {
        if self.full() { (self.head + i) % self.cap } else { i }
    }
}

/// A fixed-capacity (time, value) ring; past capacity the oldest sample is overwritten.
pub struct Series {
    data: Arc<Mutex<SeriesData>>,
    /// a metric family's child: its family frees it
    owned: bool,
}

impl Series {
    fn new(cap: usize, owned: bool) -> Option<Series> {
        let times = filled(cap, 0.0)?;
        let values = filled(cap, 0.0)?;
        let data = SeriesData { times, values, cap, count: 0, head: 0, dead: false };
        Some(Series { data: Arc::new(Mutex::new(data)), owned })
    }

    /// The same series, for a second holder (a family and Haro's table).
    fn share(&self) -> Series {
        Series { data: Arc::clone(&self.data), owned: self.owned }
    }

    /// Whether the series belongs to a metric family.
    pub fn owned(&self) -> bool {
        self.owned
    }
}

/// Runs `f` on the series' data; `neutral` for the null handle; refused once the series' family was destroyed.
fn series<R>(s: Option<&Series>, neutral: R, f: impl FnOnce(&mut SeriesData) -> R) -> Result<R, String> {
    let Some(s) = s else { return Ok(neutral) };
    let mut d = lock(&s.data);
    if d.dead {
        return Err(String::from("this series belonged to a metric family that was destroyed"));
    }
    Ok(f(&mut d))
}

pub fn series_create(cap: i64) -> Option<Series> {
    Series::new(capacity(cap, 1)?, false)
}

pub fn series_record(s: Option<&Series>, t_ms: f64, v: f64) -> Result<(), String> {
    series(s, (), |d| {
        let h = d.head;
        d.times[h] = t_ms;
        d.values[h] = v;
        d.head = (d.head + 1) % d.cap;
        d.count += 1;
    })
}

/// How many samples were ever recorded.
pub fn series_count(s: Option<&Series>) -> Result<u64, String> {
    series(s, 0, |d| d.count)
}

/// How many samples the series retains (at most its capacity).
pub fn series_size(s: Option<&Series>) -> Result<usize, String> {
    series(s, 0, |d| d.size())
}

/// The time of retained sample i, 1-based, oldest first; -1 outside.
pub fn series_time_at(s: Option<&Series>, i: i64) -> Result<f64, String> {
    series(s, -1.0, |d| position(i, d.size()).map_or(-1.0, |p| d.times[d.phys(p)]))
}

pub fn series_value_at(s: Option<&Series>, i: i64) -> Result<f64, String> {
    series(s, -1.0, |d| position(i, d.size()).map_or(-1.0, |p| d.values[d.phys(p)]))
}

pub fn series_last(s: Option<&Series>) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n == 0 { 0.0 } else { d.values[d.phys(n - 1)] }
    })
}

pub fn series_min(s: Option<&Series>) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n == 0 {
            return 0.0;
        }
        let mut m = d.values[d.phys(0)];
        for i in 1..n {
            let v = d.values[d.phys(i)];
            if v < m {
                m = v;
            }
        }
        m
    })
}

pub fn series_max(s: Option<&Series>) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n == 0 {
            return 0.0;
        }
        let mut m = d.values[d.phys(0)];
        for i in 1..n {
            let v = d.values[d.phys(i)];
            if v > m {
                m = v;
            }
        }
        m
    })
}

/// The mean of the retained window, Kahan-compensated as Zig's.
pub fn series_mean(s: Option<&Series>) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n == 0 {
            return 0.0;
        }
        let mut sum = 0.0;
        let mut comp = 0.0;
        for i in 0..n {
            let y = d.values[d.phys(i)] - comp;
            let t = sum + y;
            comp = (t - sum) - y;
            sum = t;
        }
        sum / float(n)
    })
}

/// The least-squares slope of value over time, per ms of the series' own clock; 0 when underdetermined.
pub fn series_slope_per_ms(s: Option<&Series>) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n < 2 {
            return 0.0;
        }
        let nf = float(n);
        let mut st = 0.0;
        let mut sv = 0.0;
        for i in 0..n {
            st += d.times[d.phys(i)];
            sv += d.values[d.phys(i)];
        }
        let mt = st / nf;
        let mv = sv / nf;
        let mut num = 0.0;
        let mut den = 0.0;
        for i in 0..n {
            let dt = d.times[d.phys(i)] - mt;
            num += dt * (d.values[d.phys(i)] - mv);
            den += dt * dt;
        }
        if den == 0.0 { 0.0 } else { num / den }
    })
}

/// The exact nearest-rank percentile of the retained window; p is read inside 0..=100.
pub fn series_percentile(s: Option<&Series>, p: f64) -> Result<f64, String> {
    series(s, 0.0, |d| {
        let n = d.size();
        if n == 0 {
            return 0.0;
        }
        let mut tmp: Vec<f64> = Vec::new();
        if tmp.try_reserve_exact(n).is_err() {
            return 0.0;
        }
        for i in 0..n {
            tmp.push(d.values[d.phys(i)]);
        }
        // every value is finite (a record refuses the others), so this is Zig's ascending order
        tmp.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let pp = p.clamp(0.0, 100.0);
        let rank_f = float(n) * pp / 100.0;
        // rank_f lies in 0..=n (pp is finite and clamped), so its ceiling is a whole number a usize holds
        let rank = stz_seam::exact_u64(rank_f.ceil()).and_then(|r| usize::try_from(r).ok()).unwrap_or(n);
        tmp[rank.clamp(1, n) - 1]
    })
}

pub fn series_reset(s: Option<&Series>) -> Result<(), String> {
    series(s, (), |d| {
        d.count = 0;
        d.head = 0;
    })
}

/// The destroy native: a stale handle is refused (as Zig's getHandleOrRaise raises), and so is a family's child,
/// which its family frees; the null handle 0 destroys nothing.
pub fn series_destroy(a: &Args) -> Result<Answer, Refusal> {
    a.expect(1)?;
    if let Some(s) = a.nullable::<Series>(1)?
        && s.owned()
    {
        return Err(a.refuse(String::from("this series belongs to a metric family, and destroying the family frees it")));
    }
    drop(a.release::<Series>(1)?);
    Ok(Answer::Int(0))
}

// ---- the trace ring --------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct TraceSlot {
    id: Vec<u8>,
    path: Vec<u8>,
    status: f64,
    dur: f64,
    wall: f64,
}

struct TraceData {
    slots: Vec<TraceSlot>,
    cap: usize,
    count: u64,
    head: usize,
}

impl TraceData {
    fn full(&self) -> bool {
        usize::try_from(self.count).map_or(true, |c| c >= self.cap)
    }

    fn size(&self) -> usize {
        if self.full() { self.cap } else { usize::try_from(self.count).unwrap_or(self.cap) }
    }

    fn phys(&self, i: usize) -> usize {
        if self.full() { (self.head + i) % self.cap } else { i }
    }

    /// The slot of retained trace i, 1-based, oldest first.
    fn at(&self, i: i64) -> Option<&TraceSlot> {
        position(i, self.size()).map(|p| &self.slots[self.phys(p)])
    }
}

/// A bounded ring of request traces: [trace id, path, status, duration ms, wall ms], oldest overwritten.
pub struct TraceRing {
    data: Mutex<TraceData>,
}

pub fn trace_create(cap: i64) -> Option<TraceRing> {
    let cap = capacity(cap, 1)?;
    let slots = filled(cap, TraceSlot::default())?;
    Some(TraceRing { data: Mutex::new(TraceData { slots, cap, count: 0, head: 0 }) })
}

pub fn trace_record(t: Option<&TraceRing>, id: &[u8], path: &[u8], status: f64, dur_ms: f64, wall_ms: f64) {
    let Some(t) = t else { return };
    let mut d = lock(&t.data);
    let h = d.head;
    let slot = &mut d.slots[h];
    slot.id.clear();
    slot.id.extend_from_slice(id);
    slot.path.clear();
    slot.path.extend_from_slice(path);
    slot.status = status;
    slot.dur = dur_ms;
    slot.wall = wall_ms;
    d.head = (d.head + 1) % d.cap;
    d.count += 1;
}

pub fn trace_count(t: Option<&TraceRing>) -> u64 {
    t.map_or(0, |t| lock(&t.data).count)
}

pub fn trace_size(t: Option<&TraceRing>) -> usize {
    t.map_or(0, |t| lock(&t.data).size())
}

/// The trace id of retained trace i, whole; empty outside the window. The Zig bridge reads it through 128 bytes.
pub fn trace_id_at(t: Option<&TraceRing>, i: i64) -> Vec<u8> {
    t.and_then(|t| lock(&t.data).at(i).map(|s| s.id.clone())).unwrap_or_default()
}

pub fn trace_path_at(t: Option<&TraceRing>, i: i64) -> Vec<u8> {
    t.and_then(|t| lock(&t.data).at(i).map(|s| s.path.clone())).unwrap_or_default()
}

pub fn trace_status_at(t: Option<&TraceRing>, i: i64) -> f64 {
    t.and_then(|t| lock(&t.data).at(i).map(|s| s.status)).unwrap_or(-1.0)
}

pub fn trace_dur_at(t: Option<&TraceRing>, i: i64) -> f64 {
    t.and_then(|t| lock(&t.data).at(i).map(|s| s.dur)).unwrap_or(-1.0)
}

pub fn trace_wall_at(t: Option<&TraceRing>, i: i64) -> f64 {
    t.and_then(|t| lock(&t.data).at(i).map(|s| s.wall)).unwrap_or(-1.0)
}

pub fn trace_reset(t: Option<&TraceRing>) {
    if let Some(t) = t {
        let mut d = lock(&t.data);
        d.count = 0;
        d.head = 0;
    }
}

pub fn trace_destroy(a: &Args) -> Result<Answer, Refusal> {
    a.expect(1)?;
    a.nullable::<TraceRing>(1)?;
    drop(a.release::<TraceRing>(1)?);
    Ok(Answer::Int(0))
}

// ---- the frame profiler ----------------------------------------------------------------------------------------------

/// Frames deeper than this are not stacked: they fold into their parent (Zig's PROF_DEPTH_MAX).
const PROF_DEPTH_MAX: usize = 32;
const OVERFLOW_LABEL: &[u8] = b"_overflow";

/// The profiler's clock: monotonic nanoseconds from its first reading in the process (Zig's `g_prof_base`, a
/// `std.time.Instant`).
fn prof_now_ns() -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    let base = BASE.get_or_init(Instant::now);
    u64::try_from(base.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

struct Frame {
    name: Vec<u8>,
    start: u64,
    /// ns spent in already-closed children
    child: u64,
}

struct PathStat {
    path: Vec<u8>,
    calls: u64,
    total_ns: u64,
    self_ns: u64,
    samples: u64,
}

struct ProfState {
    frames: Vec<Frame>,
    max_paths: usize,
    paths: Vec<PathStat>,
    overflow_slot: Option<usize>,
    ticks: u64,
}

impl ProfState {
    /// The path of the live frames, joined by ';', whole.
    fn current_path(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            if i > 0 {
                out.push(b';');
            }
            out.extend_from_slice(&f.name);
        }
        out
    }

    /// The slot of `path`, made when new and room remains; when full, the last slot is relabelled "_overflow" (once)
    /// and absorbs every new path, keeping what it held.
    fn slot_for(&mut self, path: &[u8]) -> usize {
        if let Some(i) = self.paths.iter().position(|p| p.path == path) {
            return i;
        }
        if self.paths.len() < self.max_paths {
            self.paths.push(PathStat { path: path.to_vec(), calls: 0, total_ns: 0, self_ns: 0, samples: 0 });
            return self.paths.len() - 1;
        }
        if let Some(s) = self.overflow_slot {
            return s;
        }
        let s = self.max_paths - 1;
        self.paths[s].path = OVERFLOW_LABEL.to_vec();
        self.overflow_slot = Some(s);
        s
    }
}

struct ProfInner {
    state: Mutex<ProfState>,
    /// whether the sampler runs; the condition wakes it when it is stopped
    sampling: Mutex<bool>,
    wake: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// A frame profiler: cooperative frames (enter, leave) accumulated per path, and a sampler thread that photographs
/// the live path at a fixed interval.
pub struct Profiler {
    inner: Arc<ProfInner>,
}

impl Drop for Profiler {
    /// Zig's destroy stops the sampler before it frees the profiler.
    fn drop(&mut self) {
        stop_sampler(&self.inner);
    }
}

pub fn prof_create(max_paths: i64) -> Option<Profiler> {
    let maxp = capacity(max_paths, 2)?;
    let mut paths = Vec::new();
    paths.try_reserve_exact(maxp).ok()?;
    let state = ProfState { frames: Vec::new(), max_paths: maxp, paths, overflow_slot: None, ticks: 0 };
    let inner = ProfInner {
        state: Mutex::new(state),
        sampling: Mutex::new(false),
        wake: Condvar::new(),
        thread: Mutex::new(None),
    };
    Some(Profiler { inner: Arc::new(inner) })
}

pub fn prof_enter(p: Option<&Profiler>, name: &[u8]) {
    let Some(p) = p else { return };
    let mut st = lock(&p.inner.state);
    if st.frames.len() >= PROF_DEPTH_MAX {
        return;
    }
    st.frames.push(Frame { name: name.to_vec(), start: prof_now_ns(), child: 0 });
}

pub fn prof_leave(p: Option<&Profiler>) {
    let Some(p) = p else { return };
    let mut st = lock(&p.inner.state);
    if st.frames.is_empty() {
        return;
    }
    let path = st.current_path(); // the path INCLUDING the leaving frame
    let d = st.frames.len() - 1;
    let elapsed = prof_now_ns() - st.frames[d].start;
    let self_time = elapsed.saturating_sub(st.frames[d].child);
    let s = st.slot_for(&path);
    st.paths[s].calls += 1;
    st.paths[s].total_ns += elapsed;
    st.paths[s].self_ns += self_time;
    st.frames.pop();
    if let Some(parent) = st.frames.last_mut() {
        parent.child += elapsed;
    }
}

pub fn prof_depth(p: Option<&Profiler>) -> usize {
    p.map_or(0, |p| lock(&p.inner.state).frames.len())
}

/// Waits one interval, or until the sampler is stopped: false when it was stopped.
fn wait_interval(inner: &ProfInner, interval: Duration) -> bool {
    let deadline = Instant::now().checked_add(interval);
    let mut on = lock(&inner.sampling);
    loop {
        if !*on {
            return false;
        }
        let now = Instant::now();
        let left = match deadline {
            Some(d) if d > now => d - now,
            Some(_) => return true,
            // an interval past the clock's range: wait until stopped, an hour at a time
            None => Duration::from_secs(3600),
        };
        on = inner.wake.wait_timeout(on, left).map_or_else(|p| p.into_inner().0, |(g, _)| g);
    }
}

fn sampler_loop(inner: &ProfInner, interval: Duration) {
    while wait_interval(inner, interval) {
        let mut st = lock(&inner.state);
        st.ticks += 1;
        if !st.frames.is_empty() {
            let path = st.current_path();
            let s = st.slot_for(&path);
            st.paths[s].samples += 1;
        }
    }
}

/// Starts the sampler every `interval_ms` (below 1, every 1 ms): 0, -1 for no profiler, -2 when it already samples,
/// -3 when no thread could be started.
pub fn prof_sample_start(p: Option<&Profiler>, interval_ms: f64) -> Result<i32, String> {
    let Some(p) = p else { return Ok(-1) };
    let mut on = lock(&p.inner.sampling);
    if *on {
        return Ok(-2);
    }
    let ms = if interval_ms < 1.0 {
        1
    } else {
        stz_seam::exact_u64(interval_ms.trunc())
            .ok_or_else(|| format!("an interval of {interval_ms} ms passes the largest 64-bit count"))?
    };
    *on = true;
    drop(on);
    let inner = Arc::clone(&p.inner);
    let spawned = std::thread::Builder::new()
        .name(String::from("stz-perf-sampler"))
        .spawn(move || sampler_loop(&inner, Duration::from_millis(ms)));
    match spawned {
        Ok(t) => {
            *lock(&p.inner.thread) = Some(t);
            Ok(0)
        }
        Err(_) => {
            *lock(&p.inner.sampling) = false;
            Ok(-3)
        }
    }
}

fn stop_sampler(inner: &ProfInner) {
    {
        let mut on = lock(&inner.sampling);
        if !*on {
            return;
        }
        *on = false;
    }
    inner.wake.notify_all();
    let t = lock(&inner.thread).take();
    if let Some(t) = t {
        // a sampler that panicked has stopped all the same
        let _ = t.join();
    }
}

pub fn prof_sample_stop(p: Option<&Profiler>) {
    if let Some(p) = p {
        stop_sampler(&p.inner);
    }
}

pub fn prof_is_sampling(p: Option<&Profiler>) -> i32 {
    p.map_or(0, |p| i32::from(*lock(&p.inner.sampling)))
}

pub fn prof_ticks(p: Option<&Profiler>) -> u64 {
    p.map_or(0, |p| lock(&p.inner.state).ticks)
}

pub fn prof_path_count(p: Option<&Profiler>) -> usize {
    p.map_or(0, |p| lock(&p.inner.state).paths.len())
}

/// Path i, 1-based in the order first seen, whole; empty outside. The Zig bridge reads it through 256 bytes.
pub fn prof_path_at(p: Option<&Profiler>, i: i64) -> Vec<u8> {
    let Some(p) = p else { return Vec::new() };
    let st = lock(&p.inner.state);
    position(i, st.paths.len()).map(|k| st.paths[k].path.clone()).unwrap_or_default()
}

/// A field of path i; -1 for no profiler or an index outside.
fn prof_field(p: Option<&Profiler>, i: i64, field: fn(&PathStat) -> u64) -> Result<i64, String> {
    let Some(p) = p else { return Ok(-1) };
    let st = lock(&p.inner.state);
    match position(i, st.paths.len()) {
        Some(k) => int(field(&st.paths[k])),
        None => Ok(-1),
    }
}

pub fn prof_calls_at(p: Option<&Profiler>, i: i64) -> Result<i64, String> {
    prof_field(p, i, |s| s.calls)
}

pub fn prof_total_ns_at(p: Option<&Profiler>, i: i64) -> Result<i64, String> {
    prof_field(p, i, |s| s.total_ns)
}

pub fn prof_self_ns_at(p: Option<&Profiler>, i: i64) -> Result<i64, String> {
    prof_field(p, i, |s| s.self_ns)
}

pub fn prof_samples_at(p: Option<&Profiler>, i: i64) -> Result<i64, String> {
    prof_field(p, i, |s| s.samples)
}

/// Empties the paths, the frames and the ticks; a running sampler goes on.
pub fn prof_reset(p: Option<&Profiler>) {
    if let Some(p) = p {
        let mut st = lock(&p.inner.state);
        st.paths.clear();
        st.frames.clear();
        st.ticks = 0;
        st.overflow_slot = None;
    }
}

pub fn prof_destroy(a: &Args) -> Result<Answer, Refusal> {
    a.expect(1)?;
    a.nullable::<Profiler>(1)?;
    // dropping the profiler stops its sampler first
    drop(a.release::<Profiler>(1)?);
    Ok(Answer::Int(0))
}

// ---- the trace scope -------------------------------------------------------------------------------------------------

/// The ACTIVE traceparent of the process (Zig's `g_scope_buf`), whole.
static SCOPE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

pub fn trace_scope_set(value: &[u8]) {
    let mut s = lock(&SCOPE);
    s.clear();
    s.extend_from_slice(value);
}

pub fn trace_scope_get() -> Vec<u8> {
    lock(&SCOPE).clone()
}

pub fn trace_scope_clear() {
    lock(&SCOPE).clear();
}

// ---- the metric family -----------------------------------------------------------------------------------------------

/// A timer child's histogram: made with the child, put in Haro's table when first asked for, its handle kept.
enum HistSlot {
    Absent,
    Fresh(stz_histcore::Histogram),
    Stored(i64),
}

struct Child {
    key: Vec<u8>,
    series: Series,
    series_id: Option<i64>,
    hist: HistSlot,
}

struct FamState {
    /// 0 counter, 1 gauge, 2 timer (a timer's children get a histogram)
    kind: u8,
    /// each child series' capacity
    window: usize,
    max_children: usize,
    children: Vec<Child>,
}

impl FamState {
    /// The slot of `key`, made with its stores when new and room remains; None when full and new, or when the
    /// child's series could not be allocated.
    fn slot(&mut self, key: &[u8]) -> Option<usize> {
        if let Some(i) = self.children.iter().position(|c| c.key == key) {
            return Some(i);
        }
        if self.children.len() >= self.max_children {
            return None;
        }
        let series = Series::new(self.window, true)?;
        let hist = if self.kind == 2 { HistSlot::Fresh(stz_histcore::create()) } else { HistSlot::Absent };
        self.children.push(Child { key: key.to_vec(), series, series_id: None, hist });
        Some(self.children.len() - 1)
    }
}

/// A metric family: a metric whose label values each have a child with its own series (and, for timers, histogram).
pub struct Family {
    state: Mutex<FamState>,
}

/// kind 0 counter, 1 gauge, 2 timer; window, each child series' capacity; max_children, the bound on children. A
/// window or a bound below 1 answers no family; a kind outside 0 to 255 is refused.
pub fn family_create(kind: i64, window: i64, max_children: i64) -> Result<Option<Family>, String> {
    let (Some(maxc), Some(window)) = (capacity(max_children, 1), capacity(window, 1)) else { return Ok(None) };
    let mut children = Vec::new();
    if children.try_reserve_exact(maxc).is_err() {
        return Ok(None);
    }
    let kind = u8::try_from(kind).map_err(|_| format!("the kind {kind} is no family kind (0 counter, 1 gauge, 2 timer)"))?;
    Ok(Some(Family { state: Mutex::new(FamState { kind, window, max_children: maxc, children }) }))
}

/// 1 when the key has a child or room remains for one; 0 when the family is full and the key is new.
pub fn family_can_add(f: Option<&Family>, key: &[u8]) -> i32 {
    let Some(f) = f else { return 0 };
    let st = lock(&f.state);
    i32::from(st.children.iter().any(|c| c.key == key) || st.children.len() < st.max_children)
}

/// The child series of `key`, made when new: one handle per child, however often it is asked for. The null handle 0
/// when the family is full and the key new.
pub fn family_child_series(a: &Args) -> Result<Answer, Refusal> {
    a.expect(2)?;
    let f = a.nullable::<Family>(1)?;
    let key = a.bytes(2)?;
    let Some(f) = f else { return Ok(Answer::Int(0)) };
    let mut st = lock(&f.state);
    let Some(i) = st.slot(key) else { return Ok(Answer::Int(0)) };
    let child = &mut st.children[i];
    if let Some(id) = child.series_id {
        return Ok(Answer::Int(id));
    }
    let answer = stz_seam::store(child.series.share(), a)?;
    if let Answer::Int(id) = answer {
        child.series_id = Some(id);
    }
    Ok(answer)
}

/// The child histogram of `key` (a timer's), made when new: one handle per child. The null handle 0 for a family
/// that is not a timer, or full with the key new.
pub fn family_child_hist(a: &Args) -> Result<Answer, Refusal> {
    a.expect(2)?;
    let f = a.nullable::<Family>(1)?;
    let key = a.bytes(2)?;
    let Some(f) = f else { return Ok(Answer::Int(0)) };
    let mut st = lock(&f.state);
    let Some(i) = st.slot(key) else { return Ok(Answer::Int(0)) };
    let child = &mut st.children[i];
    match std::mem::replace(&mut child.hist, HistSlot::Absent) {
        HistSlot::Absent => Ok(Answer::Int(0)),
        HistSlot::Stored(id) => {
            child.hist = HistSlot::Stored(id);
            Ok(Answer::Int(id))
        }
        HistSlot::Fresh(h) => match stz_seam::store(h, a) {
            Ok(Answer::Int(id)) => {
                child.hist = HistSlot::Stored(id);
                Ok(Answer::Int(id))
            }
            Ok(other) => Ok(other),
            Err(e) => {
                child.hist = HistSlot::Fresh(stz_histcore::create());
                Err(e)
            }
        },
    }
}

pub fn family_size(f: Option<&Family>) -> usize {
    f.map_or(0, |f| lock(&f.state).children.len())
}

/// Key i, 1-based in creation order, whole; empty outside. The Zig bridge reads it through 128 bytes.
pub fn family_key_at(f: Option<&Family>, i: i64) -> Vec<u8> {
    let Some(f) = f else { return Vec::new() };
    let st = lock(&f.state);
    position(i, st.children.len()).map(|k| st.children[k].key.clone()).unwrap_or_default()
}

/// Destroys a family: its child series are freed, and every handle to them is refused from here on.
pub fn family_destroy(a: &Args) -> Result<Answer, Refusal> {
    a.expect(1)?;
    a.nullable::<Family>(1)?;
    if let Some(f) = a.release::<Family>(1)? {
        let st = f.state.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
        for c in st.children {
            let mut d = lock(&c.series.data);
            d.dead = true;
            d.times = Vec::new();
            d.values = Vec::new();
        }
    }
    Ok(Answer::Int(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senses_are_sane_and_ordered() {
        let rss = mem_rss();
        assert!(rss > 1024 * 1024);
        assert!(mem_peak() >= rss);
        let total = sys_mem_total();
        let free = sys_mem_free();
        assert!(total > 1024 * 1024 * 1024);
        assert!(free > 0 && free < total);
        let a = cpu_ns();
        let mut x = 1.0001_f64;
        for _ in 0..5_000_000 {
            x = x * 1.000_000_1 + 0.000_001;
        }
        std::hint::black_box(x);
        assert!(cpu_ns() >= a);
    }

    #[test]
    fn series_below_and_past_capacity() {
        let s = series_create(8).unwrap();
        for (t, v) in [(1.0, 10.0), (2.0, 30.0), (3.0, 20.0)] {
            series_record(Some(&s), t, v).unwrap();
        }
        assert_eq!(series_count(Some(&s)), Ok(3));
        assert_eq!(series_last(Some(&s)), Ok(20.0));
        assert_eq!(series_min(Some(&s)), Ok(10.0));
        assert_eq!(series_max(Some(&s)), Ok(30.0));
        assert_eq!(series_mean(Some(&s)), Ok(20.0));
        assert_eq!(series_value_at(Some(&s), 1), Ok(10.0));
        assert_eq!(series_time_at(Some(&s), 3), Ok(3.0));

        let s = series_create(3).unwrap();
        for i in 1..=5 {
            let t = f64::from(i);
            series_record(Some(&s), t, t * 100.0).unwrap();
        }
        assert_eq!(series_size(Some(&s)), Ok(3));
        assert_eq!(series_value_at(Some(&s), 1), Ok(300.0));
        assert_eq!(series_value_at(Some(&s), 3), Ok(500.0));
    }

    #[test]
    fn series_slope_and_percentile() {
        let s = series_create(16).unwrap();
        for t in 0..=10 {
            let t = f64::from(t);
            series_record(Some(&s), t, 2.0 * t + 5.0).unwrap();
        }
        assert_eq!(series_slope_per_ms(Some(&s)), Ok(2.0));
        let s = series_create(100).unwrap();
        for i in 1..=100 {
            series_record(Some(&s), f64::from(i), f64::from(i)).unwrap();
        }
        assert_eq!(series_percentile(Some(&s), 50.0), Ok(50.0));
        assert_eq!(series_percentile(Some(&s), 95.0), Ok(95.0));
        assert_eq!(series_percentile(Some(&s), 100.0), Ok(100.0));
        assert_eq!(series_percentile(Some(&s), 0.0), Ok(1.0));
    }

    #[test]
    fn profiler_paths_and_overflow() {
        let p = prof_create(16).unwrap();
        prof_enter(Some(&p), b"a");
        prof_enter(Some(&p), b"b");
        std::thread::sleep(Duration::from_millis(2));
        prof_leave(Some(&p));
        prof_leave(Some(&p));
        assert_eq!(prof_path_count(Some(&p)), 2);
        assert_eq!(prof_path_at(Some(&p), 1), b"a;b");
        assert_eq!(prof_path_at(Some(&p), 2), b"a");
        let a_total = prof_total_ns_at(Some(&p), 2).unwrap();
        let b_total = prof_total_ns_at(Some(&p), 1).unwrap();
        assert_eq!(prof_self_ns_at(Some(&p), 2).unwrap() + b_total, a_total);

        let p = prof_create(2).unwrap();
        let names: [&[u8]; 3] = [b"one", b"two", b"three"];
        for n in names {
            prof_enter(Some(&p), n);
            prof_leave(Some(&p));
        }
        assert_eq!(prof_path_count(Some(&p)), 2);
        assert_eq!(prof_path_at(Some(&p), 2), b"_overflow");
        assert_eq!(prof_calls_at(Some(&p), 2), Ok(2));
    }

    #[test]
    fn the_sampler_photographs_the_active_path() {
        let p = prof_create(16).unwrap();
        assert_eq!(prof_sample_start(Some(&p), 1.0), Ok(0));
        assert_eq!(prof_sample_start(Some(&p), 1.0), Ok(-2));
        prof_enter(Some(&p), b"hot");
        std::thread::sleep(Duration::from_millis(60));
        prof_leave(Some(&p));
        prof_sample_stop(Some(&p));
        assert_eq!(prof_is_sampling(Some(&p)), 0);
        assert!(prof_ticks(Some(&p)) > 2);
        assert_eq!(prof_path_at(Some(&p), 1), b"hot");
        assert!(prof_samples_at(Some(&p), 1).unwrap() > 1);
    }

    #[test]
    fn trace_scope_and_ring() {
        trace_scope_set(b"00-abc-def-01");
        assert_eq!(trace_scope_get(), b"00-abc-def-01");
        trace_scope_clear();
        assert_eq!(trace_scope_get(), b"");

        let t = trace_create(3).unwrap();
        trace_record(Some(&t), b"aaa", b"/one", 200.0, 1.5, 1000.0);
        trace_record(Some(&t), b"bbbb", b"/two", 404.0, 2.5, 2000.0);
        assert_eq!(trace_id_at(Some(&t), 1), b"aaa");
        assert_eq!(trace_status_at(Some(&t), 2), 404.0);
        trace_record(Some(&t), b"cccc", b"/three", 200.0, 3.5, 3000.0);
        trace_record(Some(&t), b"dddd", b"/four", 500.0, 4.5, 4000.0);
        assert_eq!(trace_size(Some(&t)), 3);
        assert_eq!(trace_id_at(Some(&t), 1), b"bbbb");
    }

    #[test]
    fn family_children_are_keyed_and_bounded() {
        let f = family_create(2, 16, 3).unwrap().unwrap();
        let mut st = lock(&f.state);
        let a = st.slot(b"GET|/a").unwrap();
        let b = st.slot(b"GET|/b").unwrap();
        assert_ne!(a, b);
        assert_eq!(st.slot(b"GET|/a"), Some(a));
        assert!(matches!(st.children[a].hist, HistSlot::Fresh(_)));
        st.slot(b"GET|/c").unwrap();
        assert_eq!(st.slot(b"GET|/d"), None);
        drop(st);
        assert_eq!(family_size(Some(&f)), 3);
        assert_eq!(family_key_at(Some(&f), 2), b"GET|/b");
        assert!(family_create(300, 8, 2).is_err());
        let counter = family_create(0, 8, 2).unwrap().unwrap();
        let i = lock(&counter.state).slot(b"x").unwrap();
        assert!(matches!(lock(&counter.state).children[i].hist, HistSlot::Absent));
    }
}
