//! The reactor's servers and client channels, ported from the server side of engine/src/reactor.zig at stzlib
//! 9f08c4dec. A server listens on a dotted IPv4 address (or "localhost", read as 127.0.0.1) and queues EVENTS the
//! caller drains with poll and await: 1 accept, 2 data, 3 closed. Its framing mode makes a data event one raw chunk as
//! it was read (mode 0), one complete HTTP/1.1 request (mode 1, up to 8 MiB buffered), or one complete STZM frame
//! (mode 2; bytes that prove not to be a frame close the connection). A client channel is the same server with no
//! listener and one connection it dials: link-up is an accept event, a failed dial a closed event (conn 0 when the
//! host is no address). Writes and closes are queued per connection and done in order on its writer thread; the
//! bounded inbox counts every overflow and applies its policy (1 DropOldest, 2 DropNewest, 3 Refuse: the connection
//! closed).
//!
//! Each listener and each connection has its own thread here (libuv runs them all on its loop); every wait is a
//! slice of at most 50 ms, so a close, a stop or a destroy is seen within one. The listener does not set SO_REUSEADDR
//! (TCP-REUSEADDR-01: the standard library sets none on Windows).
//!
//! TLS (REACTOR-HTTPS-01, over the vendored Mbed TLS through stz_tls): a server made by listentls runs a TLS handshake
//! on each connection it accepts -- the accept event is queued first, as reactor.zig queues it -- and its data events
//! are the plaintext; a channel made by connecttls runs a client handshake after its dial, and its link-up (accept)
//! comes only when the handshake is done. A handshake that fails closes the connection (a closed event). The session
//! is shared by the connection's reader and writer threads under its own lock.
//!
//! Differences from the Zig column, recorded in the batch report: a data event is answered whole -- the Zig bridge
//! copies it through a 4 MiB buffer and answers -3, the event dropped, past it; a write or close queued to a channel
//! still dialing waits for the link, where libuv fails it; a stop closes each connection after the writes queued
//! before it, where libuv cancels a write still in flight.

use crate::reactor::{Inner, Reactor, State, lock};
use crate::{framing, poll, stzm, uv};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// Bytes a connection reads at a time (SRV_SCRATCH).
const SRV_SCRATCH: usize = 64 * 1024;
/// The framing buffer's bound per connection (SRV_MAX_INBOX): past it the connection is closed.
const SRV_MAX_INBOX: usize = 8 * 1024 * 1024;
/// What an event weighs beside its bytes, in the count of what a connection has waiting.
const EVENT_WEIGHT: usize = 128;
/// The most a server's connections have waiting together; past it none of them is read until the caller takes some.
const SRV_MOST_WAITING: usize = 64 * 1024 * 1024;

pub const ACCEPT: i32 = 1;
pub const DATA: i32 = 2;
pub const CLOSED: i32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Raw,
    Http,
    Stzm,
}

fn mode_of(m: i32) -> Mode {
    match m {
        1 => Mode::Http,
        2 => Mode::Stzm,
        _ => Mode::Raw,
    }
}

pub(crate) struct Event {
    kind: i32,
    conn: u64,
    data: Option<Vec<u8>>,
    /// where an accepted connection comes from; none for a channel, and for a closed event
    peer: Option<IpAddr>,
}

enum Op {
    Write(Vec<u8>, bool),
    Close,
}

/// What a connection's threads share: the stream once it is connected, its TLS session when it has one, and whether
/// it is closing.
pub(crate) struct ConnShared {
    closing: AtomicBool,
    stream: OnceLock<TcpStream>,
    tls: OnceLock<Mutex<stz_tls::Session>>,
    /// bytes of its events nobody has taken yet; past SRV_MAX_INBOX the connection is not read, so the peer waits
    waiting: AtomicUsize,
    /// the same over all the connections of its server
    total: Arc<AtomicUsize>,
    /// the address the operating system accepted it from; none for a connection this program dialed
    peer: Option<IpAddr>,
}

impl ConnShared {
    fn new(peer: Option<IpAddr>, total: Arc<AtomicUsize>) -> ConnShared {
        ConnShared {
            closing: AtomicBool::new(false),
            stream: OnceLock::new(),
            tls: OnceLock::new(),
            waiting: AtomicUsize::new(0),
            total,
            peer,
        }
    }

    /// Whether so much waits, here or over the whole server, that this connection is not to be read now.
    fn held(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > SRV_MAX_INBOX || self.total.load(Ordering::Acquire) > SRV_MOST_WAITING
    }
}

pub(crate) struct ConnRef {
    shared: Arc<ConnShared>,
    tx: Sender<Op>,
}

pub(crate) struct Server {
    mode: Mode,
    inbox_cap: usize,
    inbox_policy: i32,
    n_data_events: usize,
    n_overflow: u64,
    bound_port: u16,
    conns: HashMap<u64, ConnRef>,
    next_conn_id: u64,
    events: VecDeque<Event>,
    stopping: bool,
    listener_closed: bool,
    /// listentls: the configuration each accepted connection's handshake runs from
    tls: Option<stz_tls::Config>,
    /// bytes of the events nobody has taken yet, over all its connections
    total: Arc<AtomicUsize>,
}

impl Server {
    fn new(mode: Mode, bound_port: u16, is_client: bool) -> Server {
        Server {
            mode,
            inbox_cap: 0,
            inbox_policy: 0,
            n_data_events: 0,
            n_overflow: 0,
            bound_port,
            conns: HashMap::new(),
            next_conn_id: 1,
            events: VecDeque::new(),
            stopping: false,
            // a channel has no listener: its half of the reap is done from birth
            listener_closed: is_client,
            tls: None,
            total: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// A destroy: every connection closed at once.
    pub fn close_all_now(&self) {
        for c in self.conns.values() {
            close_now(&c.shared);
        }
    }

    fn take_conn_id(&mut self) -> u64 {
        let id = self.next_conn_id;
        self.next_conn_id += 1;
        id
    }
}

/// closeConn: marked closing once, and the stream shut both ways, which ends its reads; the reader then reports it.
fn close_now(c: &ConnShared) {
    if c.closing.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some(s) = c.stream.get() {
        let _ = s.shutdown(Shutdown::Both);
    }
}

/// reapServerLocked: a stopped server whose listener is closed and whose connections are all gone is forgotten.
fn reap(st: &mut State, sid: u64) {
    if let Some(s) = st.servers.get(&sid) {
        if s.stopping && s.listener_closed && s.conns.is_empty() {
            st.servers.remove(&sid);
        }
    }
}

/// A dotted IPv4 address, or "localhost": how startServer and startConnect read a host (uv_ip4_addr).
fn ipv4_of(host: &[u8]) -> Option<Ipv4Addr> {
    if host == b"localhost" {
        return Some(Ipv4Addr::LOCALHOST);
    }
    std::str::from_utf8(host).ok()?.parse().ok()
}

// ---- listening ------------------------------------------------------------------------------------------------------------------

/// reactor_listen: the server id, or -1 (no reactor, a stopped one, a host that is no address), or libuv's number for
/// a bind that failed. The id is taken before the bind, as reactor_listen takes it.
pub fn listen(r: Option<&Reactor>, host: &[u8], port: u16, mode: i32) -> i64 {
    listen_with(r, host, port, mode, None)
}

/// listen, or listentls when `tls` is the server configuration its connections' handshakes run from.
pub fn listen_with(r: Option<&Reactor>, host: &[u8], port: u16, mode: i32, tls: Option<stz_tls::Config>) -> i64 {
    let Some(r) = r else { return -1 };
    let inner = &r.inner;
    if inner.stopping() {
        return -1;
    }
    let sid = lock(&inner.st).take_id();
    let Some(ip) = ipv4_of(host) else { return -1 };
    let listener = match TcpListener::bind(SocketAddr::from((ip, port))) {
        Ok(l) => l,
        Err(e) => return i64::from(uv::code(&e)),
    };
    let bound = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    let mut srv = Server::new(mode_of(mode), bound, false);
    srv.tls = tls;
    lock(&inner.st).servers.insert(sid, srv);
    let me = Arc::clone(inner);
    let spawned = thread::Builder::new().name(String::from("stz-reactor-listen")).spawn(move || accept_loop(&me, sid, listener));
    if spawned.is_err() {
        lock(&inner.st).servers.remove(&sid);
        return -1;
    }
    i64::try_from(sid).unwrap_or(-1)
}

fn accept_loop(inner: &Arc<Inner>, sid: u64, listener: TcpListener) {
    loop {
        if inner.stopping() {
            break;
        }
        match lock(&inner.st).servers.get(&sid) {
            Some(s) if !s.stopping => {}
            _ => break,
        }
        match poll::readable(&listener, 50) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => {
                thread::sleep(crate::reactor::SLICE);
                continue;
            }
        }
        let Ok((stream, from)) = listener.accept() else { continue };
        attach(inner, sid, stream, from.ip());
    }
    drop(listener);
    let mut st = lock(&inner.st);
    if let Some(s) = st.servers.get_mut(&sid) {
        s.listener_closed = true;
    }
    reap(&mut st, sid);
    drop(st);
    inner.notify();
}

/// onNewConnection: the connection numbered, mapped and announced (accept), then read and written by its threads.
fn attach(inner: &Arc<Inner>, sid: u64, stream: TcpStream, from: IpAddr) {
    let Some(total) = lock(&inner.st).servers.get(&sid).map(|s| Arc::clone(&s.total)) else { return };
    let shared = Arc::new(ConnShared::new(Some(from), total));
    let _ = shared.stream.set(stream);
    let (tx, rx) = mpsc::channel();
    let (cid, mode, tls) = {
        let mut st = lock(&inner.st);
        let Some(s) = st.servers.get_mut(&sid) else { return };
        if s.stopping {
            return;
        }
        let cid = s.take_conn_id();
        s.conns.insert(cid, ConnRef { shared: Arc::clone(&shared), tx });
        s.events.push_back(Event { kind: ACCEPT, conn: cid, data: None, peer: Some(from) });
        (cid, s.mode, s.tls.clone())
    };
    inner.notify();
    let me = Arc::clone(inner);
    let sh = Arc::clone(&shared);
    let run = move || {
        // a TLS connection's handshake first, on this thread; its writes wait for it, queued
        if let Some(conf) = tls {
            if !tls_server_up(&me, &sh, &conf) {
                close_now(&sh);
                finalize(&me, sid, cid);
                return;
            }
        }
        start_writer(&sh, rx);
        read_loop(&me, sid, cid, mode, &sh);
    };
    if thread::Builder::new().name(String::from("stz-reactor-conn")).spawn(run).is_err() {
        close_now(&shared);
        finalize(inner, sid, cid);
    }
}

/// The server's TLS handshake on an accepted connection, with no deadline (as reactor.zig, which waits for the
/// ciphertext as it comes) but ended by a close or a stop.
fn tls_server_up(inner: &Inner, c: &ConnShared, conf: &stz_tls::Config) -> bool {
    let Some(sock) = c.stream.get().and_then(|s| s.try_clone().ok()) else { return false };
    let stop = || c.closing.load(Ordering::Acquire) || inner.stopping();
    match conf.accept(sock, None, &stop) {
        Ok(sess) => c.tls.set(Mutex::new(sess)).is_ok(),
        Err(_) => false,
    }
}

fn start_writer(shared: &Arc<ConnShared>, rx: Receiver<Op>) {
    let sh = Arc::clone(shared);
    if thread::Builder::new().name(String::from("stz-reactor-write")).spawn(move || write_loop(&sh, &rx)).is_err() {
        close_now(shared);
    }
}

/// The connection's writes and closes, in the order they were queued; it ends when the connection is forgotten.
fn write_loop(c: &ConnShared, rx: &Receiver<Op>) {
    for op in rx {
        match op {
            Op::Write(data, close_after) => {
                if c.closing.load(Ordering::Acquire) {
                    continue;
                }
                let Some(mut s) = c.stream.get() else { continue };
                // the plaintext is encrypted when the connection carries TLS (startWrite's mbedtls_ssl_write)
                let failed = match c.tls.get() {
                    Some(t) => lock(t).write_all(&data, None).is_err(),
                    None => s.write_all(&data).is_err(),
                };
                // onSrvWrite: a write that failed closes the connection, as close_after does once it is done
                if failed || close_after {
                    close_now(c);
                }
            }
            Op::Close => close_now(c),
        }
    }
}

/// The connection's reads: framed into data events until its end, an error, or a close; then it is reported closed.
fn read_loop(inner: &Arc<Inner>, sid: u64, cid: u64, mode: Mode, c: &Arc<ConnShared>) {
    let mut scratch = vec![0u8; SRV_SCRATCH];
    let mut inbox = Inbox { bytes: Vec::new(), seen: 0 };
    if let (Some(stream), Some(t)) = (c.stream.get(), c.tls.get()) {
        // TLS: what the session holds or the socket brings now, else a wait for the socket outside the session's lock,
        // so the writer is never kept waiting by a read
        loop {
            if c.closing.load(Ordering::Acquire) || inner.stopping() {
                break;
            }
            if c.held() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let r = lock(t).read(&mut scratch, Some(Instant::now()));
            match r {
                Ok(n) => {
                    if !feed(inner, sid, cid, mode, c, &mut inbox, &scratch[..n]) {
                        break;
                    }
                }
                Err(stz_tls::ReadError::Timeout) => {
                    let _ = poll::readable(stream, 50);
                }
                // a clean close by the peer, or a fatal error: the connection goes either way
                Err(_) => break,
            }
        }
    } else if let Some(stream) = c.stream.get() {
        let mut s = stream;
        loop {
            if c.closing.load(Ordering::Acquire) || inner.stopping() {
                break;
            }
            if c.held() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            match poll::readable(stream, 50) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => break,
            }
            match s.read(&mut scratch) {
                // EOF or an error: the peer is gone either way
                Ok(0) => break,
                Ok(n) => {
                    if !feed(inner, sid, cid, mode, c, &mut inbox, &scratch[..n]) {
                        break;
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => {}
                Err(_) => break,
            }
        }
    }
    close_now(c);
    finalize(inner, sid, cid);
}

/// onConnClosed: the connection forgotten and, if the server still knew it, a closed event; the server reaped.
fn finalize(inner: &Inner, sid: u64, cid: u64) {
    let mut st = lock(&inner.st);
    if let Some(s) = st.servers.get_mut(&sid) {
        if s.conns.remove(&cid).is_some() {
            s.events.push_back(Event { kind: CLOSED, conn: cid, data: None, peer: None });
        }
    }
    reap(&mut st, sid);
    drop(st);
    inner.notify();
}

/// What a connection has sent of a message not whole yet, and how far the end of its head was looked for.
struct Inbox {
    bytes: Vec<u8>,
    seen: usize,
}

/// feedPlaintext: bytes read, framed by the server's mode. False when the connection was closed.
fn feed(inner: &Inner, sid: u64, cid: u64, mode: Mode, c: &ConnShared, held: &mut Inbox, bytes: &[u8]) -> bool {
    let Inbox { bytes: inbox, seen } = held;
    match mode {
        Mode::Raw => push_data(inner, sid, cid, c, bytes.to_vec()),
        Mode::Http => {
            inbox.extend_from_slice(bytes);
            // it never holds more than one message: a longer one is refused when its length is declared
            loop {
                match framing::next(inbox, seen, SRV_MAX_INBOX) {
                    framing::Next::More => return true,
                    framing::Next::Refused => {
                        close_now(c);
                        return false;
                    }
                    framing::Next::Whole(n) => {
                        let req: Vec<u8> = inbox.drain(..n).collect();
                        *seen = 0;
                        if !push_data(inner, sid, cid, c, req) {
                            return false;
                        }
                    }
                }
            }
        }
        Mode::Stzm => {
            inbox.extend_from_slice(bytes);
            // a framed link has no point to resynchronise at: bytes that prove not to be a frame close it
            if !stzm::magic_ok(inbox) {
                close_now(c);
                return false;
            }
            while let Some(n) = stzm::frame_len(inbox) {
                let frame: Vec<u8> = inbox.drain(..n).collect();
                if !push_data(inner, sid, cid, c, frame) {
                    return false;
                }
                if !stzm::magic_ok(inbox) {
                    close_now(c);
                    return false;
                }
            }
            // a frame it could never hold is refused when its header says so (RADAR-READBOUND-01)
            if inbox.len() > SRV_MAX_INBOX || stzm::declared_len(inbox) > SRV_MAX_INBOX {
                close_now(c);
                return false;
            }
            true
        }
    }
}

/// An event left the queue: its connection, if it is still there, has that much less waiting.
fn taken(s: &Server, ev: &Event) {
    let Some(d) = &ev.data else { return };
    s.total.fetch_sub(d.len() + EVENT_WEIGHT, Ordering::AcqRel);
    if let Some(c) = s.conns.get(&ev.conn) {
        c.shared.waiting.fetch_sub(d.len() + EVENT_WEIGHT, Ordering::AcqRel);
    }
}

/// pushDataEvent: a data event under the bounded inbox. False when the connection was closed (Refuse).
fn push_data(inner: &Inner, sid: u64, cid: u64, c: &ConnShared, data: Vec<u8>) -> bool {
    let mut st = lock(&inner.st);
    let Some(s) = st.servers.get_mut(&sid) else { return false };
    if s.inbox_cap > 0 && s.n_data_events >= s.inbox_cap {
        s.n_overflow += 1;
        match s.inbox_policy {
            // DropOldest: the oldest queued data event goes
            1 => {
                if let Some(i) = s.events.iter().position(|e| e.kind == DATA) {
                    if let Some(gone) = s.events.remove(i) {
                        taken(s, &gone);
                    }
                    s.n_data_events -= 1;
                }
            }
            // Refuse: the incoming one goes and the connection is closed, so the sender observes it
            3 => {
                drop(st);
                close_now(c);
                return false;
            }
            // DropNewest: the incoming one is the loss
            _ => return true,
        }
    }
    c.waiting.fetch_add(data.len() + EVENT_WEIGHT, Ordering::AcqRel);
    c.total.fetch_add(data.len() + EVENT_WEIGHT, Ordering::AcqRel);
    s.events.push_back(Event { kind: DATA, conn: cid, data: Some(data), peer: c.peer });
    s.n_data_events += 1;
    drop(st);
    inner.notify();
    true
}

// ---- client channels ---------------------------------------------------------------------------------------------------------

/// reactor_connect: the channel id at once; the dial is done on its own thread.
pub fn connect(r: Option<&Reactor>, host: &[u8], port: u16, mode: i32) -> i64 {
    connect_with(r, host, port, mode, None)
}

/// connect, or connecttls when `tls` is the client configuration its handshake runs from.
pub fn connect_with(r: Option<&Reactor>, host: &[u8], port: u16, mode: i32, tls: Option<stz_tls::Config>) -> i64 {
    let Some(r) = r else { return -1 };
    let inner = &r.inner;
    if inner.stopping() {
        return -1;
    }
    let ip = ipv4_of(host);
    // the name the TLS handshake sends and checks: the host as given (reactor.zig sets s.host)
    let tls_host = String::from_utf8_lossy(host).into_owned();
    let (tx, rx) = mpsc::channel();
    let mut s = Server::new(mode_of(mode), 0, true);
    let shared = Arc::new(ConnShared::new(None, Arc::clone(&s.total)));
    let (sid, cid, m) = {
        let mut st = lock(&inner.st);
        let sid = st.take_id();
        let cid = match ip {
            // connectFailed: no connection exists, so the dialer is told with conn 0
            None => {
                s.events.push_back(Event { kind: CLOSED, conn: 0, data: None, peer: None });
                0
            }
            Some(_) => {
                let cid = s.take_conn_id();
                s.conns.insert(cid, ConnRef { shared: Arc::clone(&shared), tx });
                cid
            }
        };
        let m = s.mode;
        st.servers.insert(sid, s);
        (sid, cid, m)
    };
    inner.notify();
    if let Some(ip) = ip {
        let me = Arc::clone(inner);
        let sh = Arc::clone(&shared);
        let addr = SocketAddr::from((ip, port));
        let spawned = thread::Builder::new()
            .name(String::from("stz-reactor-dial"))
            .spawn(move || dial(&me, sid, cid, m, addr, &sh, rx, tls.map(|c| (c, tls_host))));
        if spawned.is_err() {
            close_now(&shared);
            finalize(inner, sid, cid);
        }
    }
    i64::try_from(sid).unwrap_or(-1)
}

/// startConnect and onChanConnect: dialed, then announced (accept) and run as an accepted connection is; a dial that
/// fails closes the connection (a closed event for it).
#[allow(clippy::too_many_arguments)]
fn dial(
    inner: &Arc<Inner>,
    sid: u64,
    cid: u64,
    mode: Mode,
    addr: SocketAddr,
    c: &Arc<ConnShared>,
    rx: Receiver<Op>,
    tls: Option<(stz_tls::Config, String)>,
) {
    // libuv's rule, as the TCP request: a refused loopback dial fails at once
    let Ok(stream) = crate::loopback::connect(&addr, None, crate::loopback::Rule::Libuv) else {
        close_now(c);
        finalize(inner, sid, cid);
        return;
    };
    let _ = c.stream.set(stream);
    if c.closing.load(Ordering::Acquire) || inner.stopping() {
        close_now(c);
        finalize(inner, sid, cid);
        return;
    }
    // a TLS channel is up when its handshake is done: the link-up (accept) waits for it, as tlsProcess defers it
    if let Some((conf, host)) = tls {
        let sock = c.stream.get().and_then(|s| s.try_clone().ok());
        let stop = || c.closing.load(Ordering::Acquire) || inner.stopping();
        let up = sock.map(|s| conf.connect(s, &host, None, &stop));
        match up {
            Some(Ok(sess)) => {
                let _ = c.tls.set(Mutex::new(sess));
            }
            _ => {
                close_now(c);
                finalize(inner, sid, cid);
                return;
            }
        }
    }
    {
        let mut st = lock(&inner.st);
        if let Some(s) = st.servers.get_mut(&sid) {
            s.events.push_back(Event { kind: ACCEPT, conn: cid, data: None, peer: None });
        }
    }
    inner.notify();
    start_writer(c, rx);
    read_loop(inner, sid, cid, mode, c);
}

// ---- what the caller asks of a server ---------------------------------------------------------------------------------------

static LAST_CONN: AtomicU64 = AtomicU64::new(0);
static LAST_DATA: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static LAST_PEER: Mutex<Option<IpAddr>> = Mutex::new(None);

/// reactor_server_poll under the lock: 0 none, -2 no such server, else the event's kind, its conn and bytes kept.
fn take_event(st: &mut State, sid: u64) -> i32 {
    let Some(s) = st.servers.get_mut(&sid) else { return -2 };
    let Some(ev) = s.events.pop_front() else { return 0 };
    taken(s, &ev);
    if ev.kind == DATA && s.n_data_events > 0 {
        s.n_data_events -= 1;
    }
    LAST_CONN.store(ev.conn, Ordering::Relaxed);
    *lock(&LAST_PEER) = ev.peer;
    *lock(&LAST_DATA) = ev.data.unwrap_or_default();
    ev.kind
}

pub fn poll(r: Option<&Reactor>, sid: u64) -> i32 {
    let Some(r) = r else { return -2 };
    take_event(&mut lock(&r.inner.st), sid)
}

/// reactor_server_await: an event, or 0 once `timeout_ms` passed with none.
pub fn await_event(r: Option<&Reactor>, sid: u64, timeout_ms: u64) -> i32 {
    let Some(r) = r else { return -2 };
    r.inner
        .await_with(timeout_ms, |st| match take_event(st, sid) {
            0 => None,
            k => Some(k),
        })
        .unwrap_or(0)
}

pub fn last_conn() -> u64 {
    LAST_CONN.load(Ordering::Relaxed)
}

/// The bytes of the last event polled, whole ("" for an event without data).
pub fn last_data() -> Vec<u8> {
    lock(&LAST_DATA).clone()
}

/// The address the last event polled came from, as the operating system gave it when it accepted the connection
/// (RADAR-AGENTDOOR-01): "" for a closed event and for a channel this program dialed. It travels with the event, so it
/// is there when the peer has already gone.
pub fn last_peer() -> Vec<u8> {
    lock(&LAST_PEER).map_or_else(Vec::new, |a| a.to_string().into_bytes())
}

pub fn port(r: Option<&Reactor>, sid: u64) -> i32 {
    let Some(r) = r else { return -2 };
    lock(&r.inner.st).servers.get(&sid).map_or(-2, |s| i32::from(s.bound_port))
}

pub fn conns(r: Option<&Reactor>, sid: u64) -> i32 {
    let Some(r) = r else { return -2 };
    lock(&r.inner.st).servers.get(&sid).map_or(-2, |s| i32::try_from(s.conns.len()).unwrap_or(i32::MAX))
}

/// reactor_server_write: queued (0) whether or not the connection is still there; -1 no reactor or no such server.
pub fn write(r: Option<&Reactor>, sid: u64, cid: u64, data: &[u8], close_after: i32) -> i32 {
    let Some(r) = r else { return -1 };
    if r.inner.stopping() {
        return -1;
    }
    let st = lock(&r.inner.st);
    let Some(s) = st.servers.get(&sid) else { return -1 };
    if let Some(c) = s.conns.get(&cid) {
        let _ = c.tx.send(Op::Write(data.to_vec(), close_after != 0));
    }
    0
}

/// reactor_server_set_inbox: 0, or -2 no such server.
pub fn set_inbox(r: Option<&Reactor>, sid: u64, cap: u64, policy: i32) -> i32 {
    let Some(r) = r else { return -2 };
    let mut st = lock(&r.inner.st);
    let Some(s) = st.servers.get_mut(&sid) else { return -2 };
    s.inbox_cap = usize::try_from(cap).unwrap_or(usize::MAX);
    s.inbox_policy = policy;
    0
}

pub fn overflow(r: Option<&Reactor>, sid: u64) -> i64 {
    let Some(r) = r else { return -1 };
    lock(&r.inner.st).servers.get(&sid).map_or(-1, |s| i64::try_from(s.n_overflow).unwrap_or(i64::MAX))
}

pub fn pending_data(r: Option<&Reactor>, sid: u64) -> i64 {
    let Some(r) = r else { return -1 };
    lock(&r.inner.st).servers.get(&sid).map_or(-1, |s| i64::try_from(s.n_data_events).unwrap_or(i64::MAX))
}

/// reactor_server_close_conn: queued after the connection's writes (0); -1 no reactor or no such server.
pub fn close_conn(r: Option<&Reactor>, sid: u64, cid: u64) -> i32 {
    let Some(r) = r else { return -1 };
    let st = lock(&r.inner.st);
    let Some(s) = st.servers.get(&sid) else { return -1 };
    if let Some(c) = s.conns.get(&cid) {
        let _ = c.tx.send(Op::Close);
    }
    0
}

/// reactor_server_stop: every connection closed after its queued writes, the listener closed; the server is forgotten
/// once all are gone. 0, or -1.
pub fn stop(r: Option<&Reactor>, sid: u64) -> i32 {
    let Some(r) = r else { return -1 };
    let mut st = lock(&r.inner.st);
    let Some(s) = st.servers.get_mut(&sid) else { return -1 };
    s.stopping = true;
    for c in s.conns.values() {
        let _ = c.tx.send(Op::Close);
    }
    // a channel whose connection is already gone (or never was) goes now
    reap(&mut st, sid);
    drop(st);
    r.inner.notify();
    0
}

/// The tests that read the process-wide last conn and data run one at a time.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactor;

    #[test]
    fn a_tcp_request_meets_the_reactors_own_server_and_its_inbox() {
        let _serial = lock(&TEST_LOCK);
        let r = reactor::create();
        let r = r.as_ref();
        let sid = u64::try_from(listen(r, b"127.0.0.1", 0, 0)).unwrap_or(0);
        assert_eq!(sid, 1);
        let p = u16::try_from(port(r, sid)).unwrap_or(0);
        let job = u64::try_from(reactor::submit_tcp(r, b"127.0.0.1", p, b"hello")).unwrap_or(0);
        assert_eq!(await_event(r, sid, 3000), ACCEPT);
        assert_eq!(last_peer(), b"127.0.0.1".to_vec());
        let c = last_conn();
        assert_eq!(await_event(r, sid, 3000), DATA);
        assert_eq!(last_data(), b"hello".to_vec());
        assert_eq!(last_peer(), b"127.0.0.1".to_vec());
        assert_eq!(write(r, sid, c, b"world", 1), 0);
        assert_eq!(reactor::tcp_await(r, job, 3000), b"world".to_vec());
        assert_eq!(reactor::tcp_last_status(), 0);
        assert_eq!(await_event(r, sid, 3000), CLOSED);
        assert!(last_peer().is_empty());
        assert_eq!(conns(r, sid), 0);
        assert!(listen(r, b"127.0.0.1", p, 0) < 0);
        assert_eq!(listen(r, b"not.an.ip", 0, 0), -1);
        assert_eq!(stop(r, sid), 0);

        // the inbox under Refuse (one test: the last conn and data are process-wide)
        let sid = u64::try_from(listen(r, b"127.0.0.1", 0, 1)).unwrap_or(0);
        assert_eq!(set_inbox(r, sid, 1, 3), 0);
        let p = u16::try_from(port(r, sid)).unwrap_or(0);
        let job = u64::try_from(reactor::submit_tcp(r, b"127.0.0.1", p, b"GET /1 HTTP/1.1\r\n\r\nGET /2 HTTP/1.1\r\n\r\n"))
            .unwrap_or(0);
        assert_eq!(await_event(r, sid, 3000), ACCEPT);
        assert_eq!(await_event(r, sid, 3000), DATA);
        assert_eq!(last_data(), b"GET /1 HTTP/1.1\r\n\r\n".to_vec());
        assert_eq!(await_event(r, sid, 3000), CLOSED);
        assert_eq!((pending_data(r, sid), overflow(r, sid)), (0, 1));
        let _ = reactor::tcp_await(r, job, 3000);
    }

    #[test]
    fn the_address_comes_with_the_event_of_a_caller_already_gone() {
        let _serial = lock(&TEST_LOCK);
        let r = reactor::create();
        let r = r.as_ref();
        let sid = u64::try_from(listen(r, b"127.0.0.1", 0, 0)).unwrap_or(0);
        let p = u16::try_from(port(r, sid)).unwrap_or(0);
        // the caller says where it dialed from, and leaves
        let sent = TcpStream::connect(("127.0.0.1", p)).and_then(|mut s| {
            let me = s.local_addr()?.ip().to_string();
            s.write_all(me.as_bytes())
        });
        assert!(sent.is_ok());
        for _ in 0..200 {
            if conns(r, sid) == 0 && pending_data(r, sid) == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(conns(r, sid), 0);
        assert_eq!(await_event(r, sid, 3000), ACCEPT);
        assert_eq!(await_event(r, sid, 3000), DATA);
        assert_eq!(last_peer(), last_data());
    }

    #[test]
    fn what_waits_is_counted_over_all_the_connections() {
        let _serial = lock(&TEST_LOCK);
        let r = reactor::create();
        let r = r.as_ref();
        let sid = u64::try_from(listen(r, b"127.0.0.1", 0, 0)).unwrap_or(0);
        let p = u16::try_from(port(r, sid)).unwrap_or(0);
        // twelve callers that would leave 8 MB each: 96 MB in all
        const EACH: usize = 8 * 1024 * 1024;
        let callers: Vec<_> = (0..12)
            .map(|_| {
                thread::spawn(move || {
                    let Ok(mut s) = TcpStream::connect(("127.0.0.1", p)) else { return };
                    let _ = s.write_all(&vec![7u8; EACH]);
                })
            })
            .collect();
        let waiting = || r.and_then(|r| lock(&r.inner.st).servers.get(&sid).map(|s| s.total.load(Ordering::Acquire))).unwrap_or(0);
        let mut most = 0;
        let mut same = 0;
        while same < 40 {
            thread::sleep(Duration::from_millis(25));
            let now = waiting();
            same = if now > most { 0 } else { same + 1 };
            most = most.max(now);
        }
        // each reader may have had one read under way when the total was reached
        assert!(most > SRV_MOST_WAITING && most <= SRV_MOST_WAITING + 12 * (SRV_SCRATCH + EVENT_WEIGHT), "{most}");
        // and everything arrives once it is read
        let mut got = 0;
        while got < 12 * EACH {
            match await_event(r, sid, 3000) {
                0 => break,
                DATA => got += last_data().len(),
                _ => {}
            }
        }
        assert_eq!(got, 12 * EACH);
        assert_eq!(waiting(), 0);
        for c in callers {
            let _ = c.join();
        }
    }
}
