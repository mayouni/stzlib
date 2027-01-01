//! The reactor, ported from engine/src/reactor.zig at stzlib 9f08c4dec: work run off the caller's thread -- timers,
//! TCP requests (connect, write, read to the end), child processes (their output and exit code), HTTP requests -- and
//! drained by the caller with poll and await, so the caller never sees a callback. Servers and client channels are in
//! server.rs, TLS in tls.rs, the STZM format in stzm.rs.
//!
//! The Zig reactor runs a libuv loop on one thread. This one is built on the standard library: one thread keeps the
//! timers of a reactor (a heap of deadlines and a condition variable), and each TCP request, child process, HTTP
//! request, listener and connection has its own thread, every wait in slices of at most 50 ms (poll.rs) so a stop is
//! seen. What the caller observes is kept: one id counter for jobs and servers, from 1; poll answering -2 for an id it
//! does not hold, -1 while the job runs, else its status, then forgetting the job; await polling until its timeout;
//! statuses in libuv's numbers (uv.rs); the last status of each kind process-wide, as the Zig globals are.
//!
//! Like reactor.zig, the first reactor of the process asks Windows for a 1 ms timer resolution (timeBeginPeriod(1),
//! CLAUDE.md perf law 4): at the default 15.6 ms every short wait of an await rounds up, and an in-process round trip
//! costs ~22 ms where it should cost ~5. It is asked once and never ended, as there.
//!
//! Differences from the Zig column, each recorded in the batch report:
//! * an answer is whole -- the Zig bridge copies a TCP, spawn or HTTP answer through a 4 MiB buffer and answers an
//!   empty text past it (-3);
//! * a child process takes every argument -- reactor.zig keeps the first 64;
//! * a destroy closes every connection and forgets every job at once, as reactor_destroy does; a thread blocked in a
//!   connect or in reading a child's output ends when that returns (the operating system's connect timeout, the end of
//!   the child), where libuv closes the handle under it;
//! * HTTP requests run side by side: curlcore.zig's last body length is a process global, so reactor.zig runs one at a
//!   time; their transport is stz_http's client.rs, https over stz_tls (HTTP-HTTPS-01);
//! * the version names this library, where the Zig one answers libuv's version.

use crate::client;
use crate::uv;
use std::collections::{BinaryHeap, HashMap};
use std::cmp::Reverse;
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Every bounded wait of this library is cut in slices of at most this, so a stop is seen within one.
pub const SLICE: Duration = Duration::from_millis(50);
/// The most bytes a TCP request reads back; past it the answer is ENOBUFS (RADAR-READBOUND-01).
const TCP_MOST: usize = 16 * 1024 * 1024;
/// Bytes a TCP request reads at a time (TCP_SCRATCH).
const TCP_SCRATCH: usize = 16 * 1024;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Timer,
    Tcp,
    Spawn,
    Curl,
}

pub(crate) struct Job {
    kind: Kind,
    ready: bool,
    status: i32,
    resp: Vec<u8>,
    /// a spawn's child, while it runs: what spawnkill signals
    child: Option<Arc<Mutex<Child>>>,
    proc_exited: bool,
    /// A terminating signal already reached the child: libuv's TerminateProcess is then refused and it answers ESRCH.
    killed: bool,
}

impl Job {
    fn new(kind: Kind) -> Job {
        Job { kind, ready: false, status: 0, resp: Vec::new(), child: None, proc_exited: false, killed: false }
    }
}

/// Everything the reactor's mutex guards.
pub(crate) struct State {
    pub next_id: u64,
    /// jobs submitted whose thread has not started yet
    pub pending: usize,
    pub jobs: HashMap<u64, Job>,
    pub servers: HashMap<u64, crate::server::Server>,
}

impl State {
    pub fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

#[derive(Default)]
struct Timers {
    heap: BinaryHeap<Reverse<(Instant, u64)>>,
}

pub(crate) struct Inner {
    pub st: Mutex<State>,
    /// notified whenever a job finishes or a server gains an event
    pub cv: Condvar,
    pub stopping: AtomicBool,
    timers: Mutex<Timers>,
    timer_cv: Condvar,
    timer_thread: Mutex<Option<JoinHandle<()>>>,
}

/// A reactor, as a handle crosses the seam. Dropping it stops it (a destroy).
pub struct Reactor {
    pub(crate) inner: Arc<Inner>,
}

impl Drop for Reactor {
    fn drop(&mut self) {
        self.inner.stop();
    }
}

impl Inner {
    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    pub fn notify(&self) {
        self.cv.notify_all();
    }

    /// reactor_destroy: the timers stopped and their thread joined, every connection closed at once, every job and
    /// server forgotten. Threads still running see `stopping` within one slice and end.
    fn stop(&self) {
        if self.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        {
            let _t = lock(&self.timers);
            self.timer_cv.notify_all();
        }
        if let Some(h) = lock(&self.timer_thread).take() {
            let _ = h.join();
        }
        let servers = {
            let mut st = lock(&self.st);
            st.jobs.clear();
            st.pending = 0;
            std::mem::take(&mut st.servers)
        };
        for s in servers.values() {
            s.close_all_now();
        }
        drop(servers);
        self.notify();
    }

    /// A job's thread has started: it is no longer pending.
    fn started(&self) {
        let mut st = lock(&self.st);
        st.pending = st.pending.saturating_sub(1);
    }

    /// Marks job `id` done with `status` and `resp`, once.
    fn finish(&self, id: u64, status: i32, resp: Vec<u8>) {
        let mut st = lock(&self.st);
        if let Some(job) = st.jobs.get_mut(&id) {
            if !job.ready {
                job.status = status;
                job.resp = resp;
                job.ready = true;
            }
        }
        drop(st);
        self.notify();
    }

    /// Waits until `f` answers, or `timeout_ms` passes (None then). `f` runs under the reactor's mutex; it is asked
    /// once before any wait, so a timeout of 0 polls once.
    pub fn await_with<T>(&self, timeout_ms: u64, mut f: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let deadline = Instant::now().checked_add(Duration::from_millis(timeout_ms));
        let mut st = lock(&self.st);
        loop {
            if let Some(v) = f(&mut st) {
                return Some(v);
            }
            let now = Instant::now();
            let wait = match deadline {
                Some(d) if now >= d => return None,
                Some(d) => (d - now).min(SLICE),
                None => SLICE,
            };
            st = match self.cv.wait_timeout(st, wait) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
    }
}

// ---- the timer thread -------------------------------------------------------------------------------------------------------

fn timer_loop(inner: Arc<Inner>) {
    let mut t = lock(&inner.timers);
    loop {
        if inner.stopping() {
            return;
        }
        let now = Instant::now();
        let mut fired: Vec<u64> = Vec::new();
        while let Some(&Reverse((at, id))) = t.heap.peek() {
            if at > now {
                break;
            }
            t.heap.pop();
            fired.push(id);
        }
        if !fired.is_empty() {
            drop(t);
            for id in fired {
                inner.finish(id, 0, Vec::new());
            }
            t = lock(&inner.timers);
            continue;
        }
        let wait = t.heap.peek().map(|&Reverse((at, _))| at.saturating_duration_since(now));
        t = match wait {
            Some(d) => match inner.timer_cv.wait_timeout(t, d) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            },
            None => match inner.timer_cv.wait(t) {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            },
        };
    }
}

// ---- the 1 ms timer resolution -------------------------------------------------------------------------------------------------

#[cfg(windows)]
fn fine_timer_resolution() {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if ASKED.swap(true, Ordering::AcqRel) {
        return;
    }
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(u_period: u32) -> u32;
    }
    // SAFETY: timeBeginPeriod takes a number and touches no memory of this library; it is asked once per process and
    // never ended, as reactor.zig's ensureFineTimerResolution does.
    unsafe {
        timeBeginPeriod(1);
    }
}

#[cfg(not(windows))]
fn fine_timer_resolution() {}

// ---- creating, destroying, testing ----------------------------------------------------------------------------------------------

pub fn version() -> String {
    String::from("stz_reactor 1 (Rust standard library: threads, std::net, std::process)")
}

/// reactor_selftest: a timer of 1 ms on a private thread, and how many times it fired (1).
pub fn selftest() -> i32 {
    let fired = Arc::new(AtomicI32::new(0));
    let f = Arc::clone(&fired);
    let h = thread::Builder::new().spawn(move || {
        thread::sleep(Duration::from_millis(1));
        f.fetch_add(1, Ordering::AcqRel);
    });
    match h.map(|h| h.join()) {
        Ok(Ok(())) => fired.load(Ordering::Acquire),
        _ => -1,
    }
}

/// reactor_create: None when its timer thread cannot start (the bridge then answers 0).
pub fn create() -> Option<Reactor> {
    fine_timer_resolution();
    let inner = Arc::new(Inner {
        st: Mutex::new(State { next_id: 1, pending: 0, jobs: HashMap::new(), servers: HashMap::new() }),
        cv: Condvar::new(),
        stopping: AtomicBool::new(false),
        timers: Mutex::new(Timers::default()),
        timer_cv: Condvar::new(),
        timer_thread: Mutex::new(None),
    });
    let t = Arc::clone(&inner);
    let h = thread::Builder::new().name(String::from("stz-reactor-timers")).spawn(move || timer_loop(t)).ok()?;
    *lock(&inner.timer_thread) = Some(h);
    Some(Reactor { inner })
}

pub fn destroy(r: Option<Reactor>) {
    drop(r);
}

// ---- the job table ---------------------------------------------------------------------------------------------------------------

/// Registers a job of `kind` and starts `work` on its own thread: the id, or -1 (a stopped reactor, or no thread).
fn submit(inner: &Arc<Inner>, kind: Kind, work: impl FnOnce(Arc<Inner>, u64) + Send + 'static) -> i64 {
    if inner.stopping() {
        return -1;
    }
    let id = {
        let mut st = lock(&inner.st);
        let id = st.take_id();
        st.jobs.insert(id, Job::new(kind));
        st.pending += 1;
        id
    };
    let me = Arc::clone(inner);
    let spawned = thread::Builder::new().name(String::from("stz-reactor-job")).spawn(move || {
        me.started();
        work(me, id);
    });
    if spawned.is_err() {
        let mut st = lock(&inner.st);
        st.jobs.remove(&id);
        st.pending = st.pending.saturating_sub(1);
        return -1;
    }
    i64::try_from(id).unwrap_or(-1)
}

/// What a poll finds: None, no such job; Some(None), it runs; Some(Some((status, body))), it is done -- and it is
/// forgotten, as reapLocked frees a drained job.
fn take(st: &mut State, id: u64) -> Option<Option<(i32, Vec<u8>)>> {
    let job = st.jobs.get(&id)?;
    if !job.ready {
        return Some(None);
    }
    let job = st.jobs.remove(&id)?;
    Some(Some((job.status, job.resp)))
}

/// reactor_submit_timer: a job that is done after `delay_ms`.
pub fn submit_timer(r: Option<&Reactor>, delay_ms: u64) -> i64 {
    let Some(r) = r else { return -1 };
    let inner = &r.inner;
    if inner.stopping() {
        return -1;
    }
    let id = {
        let mut st = lock(&inner.st);
        let id = st.take_id();
        st.jobs.insert(id, Job::new(Kind::Timer));
        id
    };
    // a delay past what an Instant can hold never ends, as libuv clamps it to the end of time
    if let Some(at) = Instant::now().checked_add(Duration::from_millis(delay_ms)) {
        let mut t = lock(&inner.timers);
        t.heap.push(Reverse((at, id)));
        inner.timer_cv.notify_all();
    }
    i64::try_from(id).unwrap_or(-1)
}

/// reactor_poll: -2 no such job, -1 running, else its status (the job then forgotten).
pub fn poll(r: Option<&Reactor>, id: u64) -> i32 {
    let Some(r) = r else { return -2 };
    match take(&mut lock(&r.inner.st), id) {
        None => -2,
        Some(None) => -1,
        Some(Some((status, _))) => status,
    }
}

/// reactor_job_state: as poll, without forgetting: 0 when done.
pub fn job_state(r: Option<&Reactor>, id: u64) -> i32 {
    let Some(r) = r else { return -2 };
    match lock(&r.inner.st).jobs.get(&id) {
        None => -2,
        Some(j) if !j.ready => -1,
        Some(_) => 0,
    }
}

/// reactor_await: poll until the job is done or `timeout_ms` passes (-1).
pub fn await_job(r: Option<&Reactor>, id: u64, timeout_ms: u64) -> i32 {
    let Some(r) = r else { return -2 };
    r.inner
        .await_with(timeout_ms, |st| match take(st, id) {
            None => Some(-2),
            Some(None) => None,
            Some(Some((status, _))) => Some(status),
        })
        .unwrap_or(-1)
}

/// reactor_pending: jobs submitted whose thread has not started yet.
pub fn pending(r: Option<&Reactor>) -> i32 {
    let Some(r) = r else { return -1 };
    i32::try_from(lock(&r.inner.st).pending).unwrap_or(i32::MAX)
}

// ---- answers with a body: TCP requests, child processes, HTTP requests --------------------------------------------------------

static TCP_LAST_STATUS: AtomicI32 = AtomicI32::new(0);
static SPAWN_LAST_STATUS: AtomicI32 = AtomicI32::new(0);
static CURL_LAST_STATUS: AtomicI32 = AtomicI32::new(0);

/// A poll answering the body (whole) and keeping the status in `last`: "" while running, for no such job, or on an
/// error, as the bridge answers an empty text for a negative count.
fn body_poll(r: Option<&Reactor>, id: u64, last: &AtomicI32) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    match take(&mut lock(&r.inner.st), id) {
        Some(Some((status, body))) => {
            last.store(status, Ordering::Relaxed);
            body
        }
        _ => Vec::new(),
    }
}

fn body_await(r: Option<&Reactor>, id: u64, timeout_ms: u64, last: &AtomicI32) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    r.inner
        .await_with(timeout_ms, |st| match take(st, id) {
            None => Some(Vec::new()),
            Some(None) => None,
            Some(Some((status, body))) => {
                last.store(status, Ordering::Relaxed);
                Some(body)
            }
        })
        .unwrap_or_default()
}

// ---- TCP requests: connect, write, read to the end ---------------------------------------------------------------------------

/// reactor_submit_tcp_request.
pub fn submit_tcp(r: Option<&Reactor>, host: &[u8], port: u16, payload: &[u8]) -> i64 {
    let Some(r) = r else { return -1 };
    let host = host.to_vec();
    let payload = payload.to_vec();
    submit(&r.inner, Kind::Tcp, move |inner, id| {
        let (status, resp) = tcp_exchange(&inner, &host, port, &payload);
        inner.finish(id, status, resp);
    })
}

/// The host as getaddrinfo reads its C string: up to its first NUL.
fn c_text(b: &[u8]) -> &[u8] {
    b.split(|&c| c == 0).next().unwrap_or(b"")
}

/// The request: the host's FIRST address, as reactor.zig connects to ai_addr only; the payload; then every byte to the
/// end of the stream, TCP_MOST of them at most. (status, what was read): 0 at the end, else libuv's number for the
/// error.
fn tcp_exchange(inner: &Inner, host: &[u8], port: u16, payload: &[u8]) -> (i32, Vec<u8>) {
    let Ok(h) = std::str::from_utf8(c_text(host)) else { return (uv::EAI_NONAME, Vec::new()) };
    let addr = match (h, port).to_socket_addrs().map(|mut a| a.next()) {
        Ok(Some(a)) => a,
        _ => return (uv::EAI_NONAME, Vec::new()),
    };
    // libuv's rule: no SYN retransmissions to 127.0.0.0/8 and ::1, so a refused loopback connect fails at once
    let mut s = match crate::loopback::connect(&addr, None, crate::loopback::Rule::Libuv) {
        Ok(s) => s,
        Err(e) => return (uv::code(&e), Vec::new()),
    };
    if let Err(e) = s.write_all(payload) {
        return (uv::code(&e), Vec::new());
    }
    let mut resp: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; TCP_SCRATCH];
    loop {
        if inner.stopping() {
            return (uv::ECANCELED, resp);
        }
        match crate::poll::readable(&s, 50) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(e) => return (uv::code(&e), resp),
        }
        match s.read(&mut buf) {
            Ok(0) => return (0, resp),
            Ok(n) if resp.len() + n > TCP_MOST => return (uv::ENOBUFS, Vec::new()),
            Ok(n) => resp.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => {}
            Err(e) => return (uv::code(&e), resp),
        }
    }
}

pub fn tcp_poll(r: Option<&Reactor>, id: u64) -> Vec<u8> {
    body_poll(r, id, &TCP_LAST_STATUS)
}

pub fn tcp_await(r: Option<&Reactor>, id: u64, timeout_ms: u64) -> Vec<u8> {
    body_await(r, id, timeout_ms, &TCP_LAST_STATUS)
}

pub fn tcp_last_status() -> i32 {
    TCP_LAST_STATUS.load(Ordering::Relaxed)
}

// ---- child processes ----------------------------------------------------------------------------------------------------------

/// One spawn at a time in this library, as reactor.zig's spawn_mutex: a child must not inherit the pipe ends of a
/// child created beside it.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// reactor_submit_spawn: `cmd` is the program and its arguments joined by LF.
pub fn submit_spawn(r: Option<&Reactor>, cmd: &[u8]) -> i64 {
    let Some(r) = r else { return -1 };
    let cmd = cmd.to_vec();
    submit(&r.inner, Kind::Spawn, move |inner, id| run_spawn(&inner, id, &cmd))
}

/// An exit code as libuv reports it on Windows: the process's DWORD, widened, then clamped into i32 as
/// maybeFinishSpawn clamps it (so 0xC0000005 reads 2147483647).
fn exit_code(s: ExitStatus) -> i64 {
    #[cfg(windows)]
    {
        s.code().map(|c| i64::from(u32::from_ne_bytes(c.to_ne_bytes()))).unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        s.code().map(i64::from).unwrap_or(0)
    }
}

fn clamp_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

fn run_spawn(inner: &Arc<Inner>, id: u64, cmd: &[u8]) {
    if cmd.is_empty() {
        inner.finish(id, -1, Vec::new());
        return;
    }
    // each LF ends a C string, so an argument also ends at its first NUL, as startSpawn's argv reads it
    let mut args: Vec<String> = Vec::new();
    for seg in cmd.split(|&b| b == b'\n') {
        match std::str::from_utf8(c_text(seg)) {
            Ok(s) => args.push(s.to_string()),
            Err(_) => {
                inner.finish(id, uv::EINVAL, Vec::new());
                return;
            }
        }
    }
    let mut c = Command::new(&args[0]);
    c.args(&args[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let spawned = {
        let _g = lock(&SPAWN_LOCK);
        c.spawn()
    };
    let mut child = match spawned {
        Ok(ch) => ch,
        Err(e) => {
            inner.finish(id, uv::code(&e), Vec::new());
            return;
        }
    };
    let out = child.stdout.take();
    let child = Arc::new(Mutex::new(child));
    {
        let mut st = lock(&inner.st);
        match st.jobs.get_mut(&id) {
            Some(j) => j.child = Some(Arc::clone(&child)),
            // forgotten by a destroy: the child runs on, as libuv leaves it
            None => return,
        }
    }
    let reader = out.and_then(|mut o| {
        thread::Builder::new()
            .name(String::from("stz-reactor-stdout"))
            .spawn(move || {
                let mut v = Vec::new();
                let _ = o.read_to_end(&mut v);
                v
            })
            .ok()
    });
    // the exit, watched every 2 ms (the await period of reactor.zig); a kill takes the same lock
    let code = loop {
        if inner.stopping() {
            return;
        }
        match lock(&child).try_wait() {
            Ok(Some(s)) => break exit_code(s),
            Ok(None) => {}
            Err(e) => break i64::from(uv::code(&e)),
        }
        thread::sleep(Duration::from_millis(2));
    };
    {
        let mut st = lock(&inner.st);
        if let Some(j) = st.jobs.get_mut(&id) {
            j.proc_exited = true;
            j.child = None;
        }
    }
    // ready once the output pipe is closed too, as maybeFinishSpawn waits for both
    let output = reader.and_then(|h| h.join().ok()).unwrap_or_default();
    inner.finish(id, clamp_i32(code), output);
}

pub fn spawn_poll(r: Option<&Reactor>, id: u64) -> Vec<u8> {
    body_poll(r, id, &SPAWN_LAST_STATUS)
}

pub fn spawn_await(r: Option<&Reactor>, id: u64, timeout_ms: u64) -> Vec<u8> {
    body_await(r, id, timeout_ms, &SPAWN_LAST_STATUS)
}

pub fn spawn_last_status() -> i32 {
    SPAWN_LAST_STATUS.load(Ordering::Relaxed)
}

/// reactor_spawn_kill: 0, -2 no such job, -3 the child already exited, -4 not a child (or not started yet), else
/// libuv's uv_process_kill on Windows: a signal outside 0..22 is EINVAL; 2, 3, 9 and 15 terminate the child (exit
/// code 1) and answer ESRCH when it has already ended; 0 asks whether it lives; any other is ENOSYS.
pub fn spawn_kill(r: Option<&Reactor>, id: u64, signum: i32) -> i32 {
    let Some(r) = r else { return -2 };
    let mut st = lock(&r.inner.st);
    let Some(job) = st.jobs.get_mut(&id) else { return -2 };
    if job.kind != Kind::Spawn {
        return -4;
    }
    if job.proc_exited {
        return -3;
    }
    let Some(child) = job.child.clone() else { return -4 };
    if !(0..23).contains(&signum) {
        return uv::EINVAL;
    }
    let mut c = lock(&child);
    // A child this call's twin has already terminated counts as ended at once: Windows may take a moment to signal
    // the handle, and libuv answers ESRCH for the second kill without waiting for it.
    let ended = job.killed
        || match c.try_wait() {
            Ok(s) => s.is_some(),
            Err(e) => return uv::code(&e),
        };
    let rc = match signum {
        0 if ended => uv::ESRCH,
        0 => 0,
        2 | 3 | 9 | 15 if ended => uv::ESRCH,
        // Windows: TerminateProcess with exit code 1, for each of the four; elsewhere Child::kill sends SIGKILL
        9 => kill(&mut c),
        2 | 3 | 15 if cfg!(windows) => kill(&mut c),
        _ => uv::ENOSYS,
    };
    if rc == 0 && signum != 0 {
        job.killed = true;
    }
    rc
}

fn kill(c: &mut Child) -> i32 {
    match c.kill() {
        Ok(()) => 0,
        Err(e) => uv::code(&e),
    }
}

// ---- HTTP requests --------------------------------------------------------------------------------------------------------------

/// reactor.zig's CURL_OUT_CAP: the most bytes a request's answer may hold.
const CURL_OUT_CAP: usize = 4 * 1024 * 1024;

/// reactor_submit_curl: method 0 GET, 1 POST, 2 PUT, 3 DELETE, 4 HEAD, 5 OPTIONS, 6 PATCH.
pub fn submit_curl(r: Option<&Reactor>, method: i32, url: &[u8], body: &[u8]) -> i64 {
    let Some(r) = r else { return -1 };
    let url = url.to_vec();
    let body = body.to_vec();
    submit(&r.inner, Kind::Curl, move |inner, id| {
        let mut out: Vec<u8> = Vec::new();
        let call = client::Call {
            method,
            url: &url,
            ct: b"",
            body: &body,
            headers: b"",
            connect_ms: 0,
            request_ms: 0,
            opts: b"",
            most: CURL_OUT_CAP,
            download: false,
        };
        let mut sink = |piece: &[u8]| {
            out.extend_from_slice(piece);
            true
        };
        let r = client::perform(&call, &mut sink);
        // the status is the HTTP code, -2 for an answer past the limit, or -1 for a request that got none, as curl_request
        let (status, resp) = match r {
            Ok(code) => {
                let s = clamp_i32(code);
                if s > 0 { (s, out) } else { (s, Vec::new()) }
            }
            Err(client::Fail::TooLarge) => (-2, Vec::new()),
            Err(_) => (-1, Vec::new()),
        };
        inner.finish(id, status, resp);
    })
}

pub fn curl_poll(r: Option<&Reactor>, id: u64) -> Vec<u8> {
    body_poll(r, id, &CURL_LAST_STATUS)
}

pub fn curl_await(r: Option<&Reactor>, id: u64, timeout_ms: u64) -> Vec<u8> {
    body_await(r, id, timeout_ms, &CURL_LAST_STATUS)
}

pub fn curl_last_status() -> i32 {
    CURL_LAST_STATUS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_fire_in_order_and_are_forgotten_once_drained() {
        let r = create();
        assert!(r.is_some());
        let r = r.as_ref();
        let a = submit_timer(r, 60);
        let b = submit_timer(r, 1);
        assert_eq!((a, b), (1, 2));
        assert_eq!(poll(r, 1), -1);
        assert_eq!(await_job(r, 2, 2000), 0);
        assert_eq!(poll(r, 2), -2);
        assert_eq!(await_job(r, 1, 5), -1);
        assert_eq!(await_job(r, 1, 2000), 0);
        assert_eq!(job_state(r, 1), -2);
        assert_eq!(pending(r), 0);
        assert_eq!(selftest(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_child_gives_its_output_and_exit_code() {
        let r = create();
        let r = r.as_ref();
        let j = u64::try_from(submit_spawn(r, b"cmd\n/c\necho\nhi")).unwrap_or(0);
        assert_eq!(spawn_await(r, j, 10_000), b"hi\r\n".to_vec());
        assert_eq!(spawn_last_status(), 0);
        let j = u64::try_from(submit_spawn(r, b"no-such-program-stz")).unwrap_or(0);
        let _ = spawn_await(r, j, 10_000);
        assert_eq!(spawn_last_status(), uv::ENOENT);
    }

    // ---- a client that declares too much, or sends without end (RADAR-READBOUND-01) ----

    use crate::server;
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    fn dialled(r: Option<&Reactor>, mode: i32) -> (u64, std::net::TcpStream) {
        let sid = u64::try_from(server::listen(r, b"127.0.0.1", 0, mode)).unwrap();
        let port = u16::try_from(server::port(r, sid)).unwrap();
        let s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_write_timeout(Some(Duration::from_millis(500))).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
        (sid, s)
    }

    #[test]
    fn an_answer_over_tcp_without_end_stops_at_the_limit() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let piece = [b'x'; 65536];
            let mut sent = 0usize;
            while sent < 64 << 20 && s.write_all(&piece).is_ok() {
                sent += piece.len();
            }
            sent
        });
        let r = create();
        let r = r.as_ref();
        let id = u64::try_from(submit_tcp(r, b"127.0.0.1", port, b"hi")).unwrap();
        let got = tcp_await(r, id, 8000);
        assert_eq!((got.len(), tcp_last_status()), (0, uv::ENOBUFS));
        let sent = h.join().unwrap();
        assert!(sent < 32 << 20, "{sent} bytes were taken");
    }

    #[test]
    fn a_frame_that_declares_too_much_is_turned_away_at_once() {
        // a real frame's header, its length made 4 GB
        let mut e = crate::stzm::Emit::default();
        e.num(crate::stzm::Enc::Stzb, 1.0);
        let mut f = crate::stzm::finish_pack(e, crate::stzm::Enc::Stzb, 0, 0).unwrap_or_default();
        assert_eq!(crate::stzm::declared_len(&f), f.len());
        f[6..10].copy_from_slice(&[0xF0, 0xFF, 0xFF, 0xFF]);
        assert!(turned_away_by(2, &f));
    }

    /// Sends `bytes`; true when the server closed the connection within a second and a half and gave no request.
    fn turned_away(bytes: &[u8]) -> bool {
        turned_away_by(1, bytes)
    }

    fn turned_away_by(mode: i32, bytes: &[u8]) -> bool {
        let r = create();
        let r = r.as_ref();
        let (sid, mut s) = dialled(r, mode);
        let _ = s.write_all(bytes);
        let closed = match s.read(&mut [0u8; 16]) {
            Ok(n) => n == 0,
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
        };
        let mut data = false;
        while server::poll(r, sid) > 0 {
            data |= !server::last_data().is_empty();
        }
        closed && !data
    }

    #[test]
    fn a_request_that_declares_too_much_is_turned_away_at_once() {
        assert!(turned_away(b"POST / HTTP/1.1\r\nContent-Length: 9000000000\r\n\r\nfew"));
        assert!(turned_away(b"POST / HTTP/1.1\r\nContent-Length: 9000000\r\n\r\nfew"));
    }

    #[test]
    fn a_head_without_end_is_turned_away() {
        let mut b = b"GET / HTTP/1.1\r\n".to_vec();
        b.extend(b"X-More: 0123456789\r\n".iter().copied().cycle().take(400 * 1024));
        assert!(turned_away(&b));
    }

    #[test]
    fn a_body_whose_length_is_unsure_is_turned_away() {
        for h in [
            "Content-Length: 5\r\nContent-Length: 50\r\n",
            "Content-Length: 99999999999999999999999\r\n",
            "Content-Length: 5x\r\n",
            "Transfer-Encoding: chunked\r\n",
            "Content-Length: 5\r\nTransfer-Encoding: chunked\r\n",
        ] {
            assert!(turned_away(format!("POST / HTTP/1.1\r\n{h}\r\n5\r\nhello\r\n0\r\n\r\n").as_bytes()), "{h}");
        }
    }

    #[test]
    fn what_nobody_reads_is_not_taken_without_end() {
        for (mode, piece) in [(0, vec![b'x'; 65536]), (1, b"GET / HTTP/1.1\r\nHost: h\r\n\r\n".repeat(2000))] {
            let r = create();
            let r = r.as_ref();
            let (_, mut s) = dialled(r, mode);
            let mut sent = 0usize;
            let t = Instant::now();
            while sent < 96 << 20 && t.elapsed() < Duration::from_secs(10) && s.write_all(&piece).is_ok() {
                sent += piece.len();
            }
            assert!(sent < 40 << 20, "mode {mode}: {sent} bytes were taken");
        }
    }

    #[test]
    fn what_waits_is_read_once_the_caller_drains() {
        let r = create();
        let r = r.as_ref();
        let (sid, mut s) = dialled(r, 0);
        let total = 30usize << 20;
        let h = std::thread::spawn(move || {
            s.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
            s.write_all(&vec![b'x'; total]).is_ok()
        });
        std::thread::sleep(Duration::from_millis(300));
        let mut got = 0usize;
        let t = Instant::now();
        while got < total && t.elapsed() < Duration::from_secs(10) {
            if server::await_event(r, sid, 200) == server::DATA {
                got += server::last_data().len();
            }
        }
        assert_eq!((got, h.join().unwrap()), (total, true));
    }
}
