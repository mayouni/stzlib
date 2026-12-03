//! A bounded pool of worker threads with a work queue, and cancellation tokens. A pool and a token cross the seam as
//! handles in Haro's one table.
//!
//! Ported from `engine/src/pool.zig`, `engine/src/cancel.zig` and `ring_bridge_pool.zig` at stzlib 9f08c4dec, function
//! for function, with the bridge's own state: the status of the last poll, read by `pool_last_status`. A job is
//! submitted with a kind and an argument and answers an id from 1; a worker runs it; a poll answers -1 while it waits
//! or runs, -2 for an id the pool does not hold, and once it is done drains it and answers its status -- the body is
//! answered only for a status of 0 or more. Job kind 0 is an HTTP GET of the argument (http.rs); any other kind
//! answers -99, "unknown job kind". A job whose token is signalled before its worker takes it is skipped: -5.
//!
//! Differences from the Zig column:
//! * a body is answered whole; the Zig bridge copies it into a buffer of 4 MiB and answers -3 and the empty text past
//!   it, leaving the job in the pool;
//! * a job holds its token by a shared reference, so a token destroyed while its job waits is still read safely (in
//!   Zig the job reads freed memory); a token crosses between libraries only as this library's handle;
//! * times are read from the monotonic clock; Zig reads the wall clock;
//! * a worker that cannot be started is left out; Zig keeps its slot uninitialised and joins it at destroy;
//! * the HTTP GET is std::net's, with the differences listed in http.rs (no TLS, no compression).

use crate::http;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What a poll answers for a job skipped because its token was signalled (pool.zig's JOB_CANCELLED).
pub const JOB_CANCELLED: i32 = -5;
/// pool.zig keeps 512 bytes of the last error.
const ERROR_CAP: usize = 512;

static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// The bridge's `last_pool_status`: the code of the last poll.
static LAST_STATUS: AtomicI32 = AtomicI32::new(0);

fn set_error(msg: &str) {
    let mut e = LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner());
    e.clear();
    e.extend_from_slice(&msg.as_bytes()[..msg.len().min(ERROR_CAP)]);
}

fn clear_error() {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

// ---- cancellation tokens (cancel.zig) --------------------------------------------------------------------------------

pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

pub fn cancel_create() -> CancelToken {
    CancelToken { flag: Arc::new(AtomicBool::new(false)) }
}

pub fn cancel_signal(t: Option<&CancelToken>) {
    if let Some(t) = t {
        t.flag.store(true, Ordering::Release);
    }
}

pub fn cancel_is_cancelled(t: Option<&CancelToken>) -> i32 {
    match t {
        Some(t) if t.flag.load(Ordering::Acquire) => 1,
        _ => 0,
    }
}

/// The token's handle goes stale; a job that holds the token keeps reading it.
pub fn cancel_destroy(t: Option<CancelToken>) {
    drop(t);
}

// ---- the pool ----------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum JobStatus {
    Pending,
    Running,
    Done,
}

struct Job {
    kind: u32,
    arg: Vec<u8>,
    status: JobStatus,
    result_status: i32,
    result_body: Vec<u8>,
    cancel: Option<Arc<AtomicBool>>,
}

struct Work {
    /// the ids of the jobs waiting, oldest first
    queue: VecDeque<u64>,
    jobs: HashMap<u64, Job>,
    next_id: u64,
    stop: bool,
}

struct Shared {
    work: Mutex<Work>,
    cond: Condvar,
    accepting: AtomicBool,
    max_queue: usize,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Work> {
        // a worker that panicked leaves the queue and the table whole, so a poisoned lock is taken back
        self.work.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

/// pool_destroy: the workers run what is queued, then stop, and are joined; the jobs left are freed.
impl Drop for Pool {
    fn drop(&mut self) {
        {
            let mut w = self.shared.lock();
            w.stop = true;
            self.shared.cond.notify_all();
        }
        for t in self.workers.drain(..) {
            let _ = t.join();
        }
    }
}

pub fn pool_create(num_workers: u32) -> Pool {
    pool_create_xt(num_workers, 0)
}

/// A pool of `num_workers` threads (0: 4; at most 256) whose queue holds `max_queue` jobs (0: no bound).
pub fn pool_create_xt(num_workers: u32, max_queue: u32) -> Pool {
    clear_error();
    let n = if num_workers == 0 { 4 } else { num_workers.min(256) };
    let shared = Arc::new(Shared {
        work: Mutex::new(Work { queue: VecDeque::new(), jobs: HashMap::new(), next_id: 1, stop: false }),
        cond: Condvar::new(),
        accepting: AtomicBool::new(true),
        max_queue: usize::try_from(max_queue).unwrap_or(usize::MAX),
    });
    let mut workers = Vec::new();
    for _ in 0..n {
        let sh = Arc::clone(&shared);
        match std::thread::Builder::new().name(String::from("stz_pool worker")).spawn(move || worker_loop(&sh)) {
            Ok(t) => workers.push(t),
            Err(_) => set_error("partial worker init"),
        }
    }
    Pool { shared, workers }
}

pub fn pool_submit(pool: Option<&Pool>, kind: u32, arg: &[u8]) -> i64 {
    submit_internal(pool, kind, arg, None)
}

/// Like pool_submit, with a token: a job whose token is signalled before a worker takes it is skipped (-5).
pub fn pool_submit_with_cancel(pool: Option<&Pool>, kind: u32, arg: &[u8], token: Option<&CancelToken>) -> i64 {
    submit_internal(pool, kind, arg, token)
}

/// The job's id from 1; -1 for the null pool, -4 once the pool drains, -2 when its queue is full.
fn submit_internal(pool: Option<&Pool>, kind: u32, arg: &[u8], token: Option<&CancelToken>) -> i64 {
    clear_error();
    let Some(p) = pool else {
        set_error("null pool");
        return -1;
    };
    if !p.shared.accepting.load(Ordering::Acquire) {
        set_error("pool draining");
        return -4;
    }
    let arg_copy = arg.to_vec();
    let mut w = p.shared.lock();
    if p.shared.max_queue != 0 && w.queue.len() >= p.shared.max_queue {
        set_error("queue full (backpressure)");
        return -2;
    }
    let id = w.next_id;
    w.next_id += 1;
    w.jobs.insert(
        id,
        Job {
            kind,
            arg: arg_copy,
            status: JobStatus::Pending,
            result_status: 0,
            result_body: Vec::new(),
            cancel: token.map(|t| Arc::clone(&t.flag)),
        },
    );
    w.queue.push_back(id);
    p.shared.cond.notify_one();
    i64::try_from(id).expect("a job id passes the largest i64")
}

/// The jobs waiting in the queue; -1 for the null pool.
pub fn pool_pending(pool: Option<&Pool>) -> i32 {
    let Some(p) = pool else { return -1 };
    let w = p.shared.lock();
    i32::try_from(w.queue.len()).expect("a queue past the largest i32")
}

/// The jobs a worker runs now; -1 for the null pool.
pub fn pool_inflight(pool: Option<&Pool>) -> i32 {
    let Some(p) = pool else { return -1 };
    let w = p.shared.lock();
    let mut n: i32 = 0;
    for j in w.jobs.values() {
        if j.status == JobStatus::Running {
            n += 1;
        }
    }
    n
}

/// Stops taking jobs, then waits up to `timeout_ms` for the queued and running ones: 0 when all finished, or how
/// many remain. -1 for the null pool.
pub fn pool_drain(pool: Option<&Pool>, timeout_ms: u64) -> i32 {
    let Some(p) = pool else { return -1 };
    p.shared.accepting.store(false, Ordering::Release);
    let start = Instant::now();
    let limit = Duration::from_millis(timeout_ms);
    loop {
        let (pending, running) = {
            let w = p.shared.lock();
            let running = w.jobs.values().filter(|j| j.status == JobStatus::Running).count();
            (w.queue.len(), running)
        };
        if pending == 0 && running == 0 {
            return 0;
        }
        if start.elapsed() >= limit {
            return i32::try_from(pending + running).expect("a count past the largest i32");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// pool.zig's jobPeekDone: -2 not found, -1 not done, 0 done (nothing drained).
fn job_peek_done(pool: Option<&Pool>, job_id: u64) -> i32 {
    let Some(p) = pool else { return -2 };
    let w = p.shared.lock();
    match w.jobs.get(&job_id) {
        None => -2,
        Some(j) if j.status == JobStatus::Done => 0,
        Some(_) => -1,
    }
}

/// pool.zig's pool_poll: the code and, for a done job, its body; a done job is drained.
fn poll_code(pool: Option<&Pool>, job_id: u64) -> (i32, Vec<u8>) {
    let Some(p) = pool else { return (-2, Vec::new()) };
    let mut w = p.shared.lock();
    match w.jobs.get(&job_id) {
        None => return (-2, Vec::new()),
        Some(j) if j.status != JobStatus::Done => return (-1, Vec::new()),
        Some(_) => {}
    }
    match w.jobs.remove(&job_id) {
        Some(j) => (j.result_status, j.result_body),
        None => (-2, Vec::new()),
    }
}

/// What the bridge answers for a code: the body for 0 or more, the empty text otherwise; the code is kept.
fn answer(code: i32, body: Vec<u8>) -> Vec<u8> {
    LAST_STATUS.store(code, Ordering::Release);
    if code >= 0 { body } else { Vec::new() }
}

/// The job's body once it is done (and its status in pool_last_status), drained from the pool.
pub fn pool_poll(pool: Option<&Pool>, job_id: u64) -> Vec<u8> {
    let (code, body) = poll_code(pool, job_id);
    answer(code, body)
}

/// Waits up to `deadline_ms` for the job to finish, then polls it; -4 when the time ran out first. 0 polls at once.
pub fn pool_poll_with_deadline(pool: Option<&Pool>, job_id: u64, deadline_ms: u64) -> Vec<u8> {
    if deadline_ms == 0 {
        return pool_poll(pool, job_id);
    }
    let start = Instant::now();
    let limit = Duration::from_millis(deadline_ms);
    loop {
        let peek = job_peek_done(pool, job_id);
        if peek == -2 {
            return answer(-2, Vec::new());
        }
        if peek == 0 {
            return pool_poll(pool, job_id);
        }
        if start.elapsed() >= limit {
            return answer(-4, Vec::new());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn pool_last_status() -> i32 {
    LAST_STATUS.load(Ordering::Acquire)
}

/// The pool's memory is freed, and its workers joined, when the released object is dropped; a stale or null handle
/// releases nothing.
pub fn pool_destroy(pool: Option<Pool>) {
    drop(pool);
}

pub fn pool_last_error() -> Vec<u8> {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

// ---- the worker ----------------------------------------------------------------------------------------------------------

fn worker_loop(sh: &Shared) {
    loop {
        let (id, kind, arg, cancel) = {
            let mut w = sh.lock();
            while w.queue.is_empty() && !w.stop {
                w = sh.cond.wait(w).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            let Some(id) = w.queue.pop_front() else { return };
            let Some(job) = w.jobs.get_mut(&id) else { continue };
            job.status = JobStatus::Running;
            (id, job.kind, std::mem::take(&mut job.arg), job.cancel.clone())
        };

        // the one safe checkpoint of a job: before it starts
        let (status, body) = if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            (JOB_CANCELLED, b"cancelled".to_vec())
        } else {
            run_job(kind, &arg)
        };

        let mut w = sh.lock();
        if let Some(job) = w.jobs.get_mut(&id) {
            job.result_status = status;
            job.result_body = body;
            job.status = JobStatus::Done;
        }
    }
}

/// Runs one job outside the lock. A panic inside a job is caught here, so its worker lives on and the job answers a
/// transport error; in Zig a stop in a job stops the host.
fn run_job(kind: u32, arg: &[u8]) -> (i32, Vec<u8>) {
    match kind {
        0 => std::panic::catch_unwind(|| http::get(arg)).unwrap_or_else(|_| (-1, b"transport error".to_vec())),
        _ => (-99, b"unknown job kind".to_vec()),
    }
}
