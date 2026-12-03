//! The WebSocket SERVER, ported from `engine/src/ws_server.zig` at stzlib 9f08c4dec: a listener that hands out
//! server-side connections. Accept waits for a client, runs the opening handshake (Core::accept_handshake) and answers
//! the open connection as a client object in server mode: the same handle type, the same send, recv and close;
//! frames not masked going out and required to be masked coming in. BeginAccept runs the wait on a thread, so one
//! program can be both ends, and EndAccept joins it.
//!
//! Differences from the Zig column, recorded in the batch report: the listener does not set SO_REUSEADDR (TCP-REUSEADDR-01:
//! on Windows it lets a second socket bind a port another listens on); wss is refused (a certificate and key are read,
//! then no server is made: WS-HTTPS-01); the last error is kept whole (256 bytes in Zig).

use crate::poll;
use crate::ws::{Client, Core, DEFAULT_MAX_MESSAGE};
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

struct Settings {
    max_message: u64,
    handshake_ms: u32,
    close_wait_ms: u32,
    subprotocols: Vec<u8>,
    origins: Vec<u8>,
    compression: bool,
    timed_out: bool,
    accepted: u32,
    refused: u32,
    err: Vec<u8>,
}

struct Inner {
    listener: TcpListener,
    port: u16,
    settings: Mutex<Settings>,
}

pub struct Server {
    inner: Arc<Inner>,
    /// a BeginAccept in flight: the thread waiting for a client, and what it will hand over
    pending: Mutex<Option<JoinHandle<Option<Client>>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    fn settings(&self) -> MutexGuard<'_, Settings> {
        lock(&self.settings)
    }
}

/// Listens on host (empty: 127.0.0.1), port (0: one the system chooses). A certificate or a key asks for wss: both
/// must be named and readable, and then no server is made, wss being owed (WS-HTTPS-01). None when it cannot listen.
pub fn listen(host: &[u8], port: u16, cert: &[u8], key: &[u8]) -> Option<Server> {
    let h: &[u8] = if host.is_empty() { b"127.0.0.1" } else { host };
    let ip: IpAddr = std::str::from_utf8(h).ok()?.parse().ok()?;
    let want_tls = !cert.is_empty() || !key.is_empty();
    if want_tls {
        if cert.is_empty() || key.is_empty() {
            return None;
        }
        std::fs::read(std::str::from_utf8(cert).ok()?).ok()?;
        std::fs::read(std::str::from_utf8(key).ok()?).ok()?;
        return None;
    }
    let listener = TcpListener::bind(SocketAddr::new(ip, port)).ok()?;
    let bound = listener.local_addr().ok()?.port();
    Some(Server {
        inner: Arc::new(Inner {
            listener,
            port: bound,
            settings: Mutex::new(Settings {
                max_message: DEFAULT_MAX_MESSAGE,
                handshake_ms: 5000,
                close_wait_ms: 2000,
                subprotocols: Vec::new(),
                origins: Vec::new(),
                compression: false,
                timed_out: false,
                accepted: 0,
                refused: 0,
                err: Vec::new(),
            }),
        }),
        pending: Mutex::new(None),
    })
}

/// Closes the listener; an accept still waiting on its thread is joined first (it is bounded by its timeout), and a
/// connection it took is closed rather than kept.
pub fn close(s: Option<Server>) {
    if let Some(s) = s {
        drop(end_accept(Some(&s)));
    }
}

pub fn port(s: Option<&Server>) -> i32 {
    s.map_or(0, |s| i32::from(s.inner.port))
}

fn with<T>(s: Option<&Server>, none: T, f: impl FnOnce(&mut Settings) -> T) -> T {
    match s {
        Some(s) => f(&mut s.inner.settings()),
        None => none,
    }
}

pub fn set_max_message(s: Option<&Server>, max: u64) {
    with(s, (), |k| k.max_message = if max == 0 { DEFAULT_MAX_MESSAGE } else { max });
}

pub fn set_handshake_timeout(s: Option<&Server>, ms: u32) {
    with(s, (), |k| k.handshake_ms = ms);
}

pub fn set_close_wait(s: Option<&Server>, ms: u32) {
    with(s, (), |k| k.close_wait_ms = ms);
}

pub fn set_subprotocols(s: Option<&Server>, v: &[u8]) {
    with(s, (), |k| k.subprotocols = v.to_vec());
}

pub fn set_compression(s: Option<&Server>, on: i32) {
    with(s, (), |k| k.compression = on != 0);
}

pub fn set_origins(s: Option<&Server>, v: &[u8]) {
    with(s, (), |k| k.origins = v.to_vec());
}

pub fn timed_out(s: Option<&Server>) -> i32 {
    with(s, 0, |k| i32::from(k.timed_out))
}

pub fn accepted(s: Option<&Server>) -> u32 {
    with(s, 0, |k| k.accepted)
}

pub fn refused(s: Option<&Server>) -> u32 {
    with(s, 0, |k| k.refused)
}

pub fn last_error(s: Option<&Server>) -> Vec<u8> {
    with(s, Vec::new(), |k| k.err.clone())
}

fn accept_on(inner: &Inner, timeout_ms: i32) -> Option<Client> {
    {
        let mut k = inner.settings();
        k.err.clear();
        k.timed_out = false;
    }
    match poll::readable(&inner.listener, timeout_ms) {
        Err(_) => {
            inner.settings().err = b"accept poll failed".to_vec();
            return None;
        }
        Ok(false) => {
            inner.settings().timed_out = true;
            return None;
        }
        Ok(true) => {}
    }
    let Ok((stream, _)) = inner.listener.accept() else {
        inner.settings().err = b"accept failed".to_vec();
        return None;
    };
    let (max, hs, cw, comp, subs, origins) = {
        let k = inner.settings();
        (k.max_message, k.handshake_ms, k.close_wait_ms, k.compression, k.subprotocols.clone(), k.origins.clone())
    };
    let mut core = Core::accepted(stream, max, hs, cw, comp);
    if !core.accept_handshake(&subs, &origins) {
        let mut k = inner.settings();
        k.err = core.last_error().to_vec();
        k.refused = k.refused.wrapping_add(1);
        return None;
    }
    {
        let mut k = inner.settings();
        k.accepted = k.accepted.wrapping_add(1);
    }
    Some(Client::new(core))
}

/// Waits up to `timeout_ms` (-1: for ever, 0: poll) for a client and runs its handshake: the open server-side
/// connection, or None -- with timed_out set when nobody came, with the cause in the last error when a client was
/// refused (the refusal answered on the wire).
pub fn accept(s: Option<&Server>, timeout_ms: i32) -> Option<Client> {
    accept_on(&s?.inner, timeout_ms)
}

/// Starts waiting for a client on a thread; `timeout_ms` must be positive (a thread that waits for ever could not be
/// joined). 1 started, 0 when one is already in flight or the thread could not start.
pub fn begin_accept(s: Option<&Server>, timeout_ms: i32) -> i32 {
    let Some(s) = s else { return 0 };
    let mut pending = lock(&s.pending);
    if pending.is_some() || timeout_ms <= 0 {
        return 0;
    }
    let inner = Arc::clone(&s.inner);
    match std::thread::Builder::new().spawn(move || accept_on(&inner, timeout_ms)) {
        Ok(t) => {
            *pending = Some(t);
            1
        }
        Err(_) => 0,
    }
}

/// Joins the background accept and hands over what it got; None too when none was started.
pub fn end_accept(s: Option<&Server>) -> Option<Client> {
    let s = s?;
    let t = lock(&s.pending).take()?;
    t.join().unwrap_or(None)
}
