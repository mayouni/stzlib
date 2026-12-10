//! The loopback WebSocket ECHO server -- test support for the guards, not a product server -- ported from
//! `engine/src/ws_echo.zig` at stzlib 9f08c4dec. One instance per process on 127.0.0.1, a thread per connection.
//!
//! It accepts, handshakes, echoes text and binary (fragments reassembled, echoed as ONE frame), answers pings, counts
//! pongs and completes the close handshake; and it misbehaves on command, so a client can be shown refusing each
//! violation of the protocol. A text that starts with "!" is a command and is not echoed: !ping:<data>,
//! !frag:<n>:<text>, !fragbig:<n>:<k>, !big:<n>, !text:<n>, !close:<code>:<reason>, !drop, !cut, !masked, !rsv,
//! !badop, !bigctrl, !fragctrl, !cont, !badutf8, !badutf8frag, !close1, !closebad, !huge, !garbage, !nopong, !headers.
//! The handshake misbehaves by a mode set before a client connects (0 correct; 1 to 12 as ws_echo.zig lists them).
//!
//! TLS: with use_tls the certificate and key files are read at start (PEM, up to 1 MiB) and each connection runs a TLS
//! handshake from them (stz_tls, 5 s, as ws_echo.zig gives it) before the opening handshake; a connection whose TLS
//! fails is closed (WS-HTTPS-01).
//!
//! Differences from the Zig column, recorded in the batch report: the listener does not set SO_REUSEADDR
//! (TCP-REUSEADDR-01); the last error is kept whole (256 bytes in Zig).

use crate::util;
use crate::ws::{self, OP_BINARY, OP_CLOSE, OP_CONT, OP_PING, OP_PONG, OP_TEXT, ReadError, Transport};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

const SERVER_MAX: u64 = 32 * 1024 * 1024;
const IDLE_MS: i32 = 30_000;

struct State {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static HANDSHAKE_MODE: AtomicI32 = AtomicI32::new(0);
static CONNECTIONS: AtomicU32 = AtomicU32::new(0);
static MESSAGES: AtomicU32 = AtomicU32::new(0);
static PINGS: AtomicU32 = AtomicU32::new(0);
static PONGS: AtomicU32 = AtomicU32::new(0);
static LAST_ERR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn set_err(msg: &str) {
    let mut e = lock(&LAST_ERR);
    e.clear();
    e.extend_from_slice(msg.as_bytes());
}

pub fn last_error() -> Vec<u8> {
    lock(&LAST_ERR).clone()
}

/// Starts on 127.0.0.1:`port` (0: one the system chooses): the port bound, or -1 with the last error set.
pub fn start(port: u16, use_tls: i32, cert: &[u8], key: &[u8]) -> i32 {
    lock(&LAST_ERR).clear();
    let mut st = lock(&STATE);
    if st.is_some() {
        set_err("echo server already running");
        return -1;
    }
    let mut pems: Option<Arc<(Vec<u8>, Vec<u8>)>> = None;
    if use_tls != 0 {
        let read = |p: &[u8]| std::str::from_utf8(p).ok().and_then(|p| std::fs::read(p).ok()).filter(|b| b.len() <= 1 << 20);
        let Some(c) = read(cert) else {
            set_err("certificate file unreadable");
            return -1;
        };
        let Some(k) = read(key) else {
            set_err("key file unreadable");
            return -1;
        };
        pems = Some(Arc::new((c, k)));
    }
    let Ok(listener) = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) else {
        set_err("listen failed");
        return -1;
    };
    let Ok(addr) = listener.local_addr() else {
        set_err("listen failed");
        return -1;
    };
    let bound = addr.port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let Ok(thread) = thread::Builder::new().spawn(move || accept_loop(listener, flag, pems)) else {
        set_err("thread spawn failed");
        return -1;
    };
    *st = Some(State { port: bound, stop, thread });
    i32::from(bound)
}

/// Stops the server: the accept woken by a connection to itself, its thread joined.
pub fn stop() -> i32 {
    let mut st = lock(&STATE);
    if let Some(s) = st.take() {
        s.stop.store(true, Ordering::Release);
        if let Ok(c) = TcpStream::connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, s.port)) {
            drop(c);
        }
        let _ = s.thread.join();
    }
    1
}

pub fn set_handshake_mode(mode: i32) {
    HANDSHAKE_MODE.store(mode, Ordering::Release);
}

pub fn connections() -> u32 {
    CONNECTIONS.load(Ordering::Acquire)
}

pub fn messages() -> u32 {
    MESSAGES.load(Ordering::Acquire)
}

pub fn pings() -> u32 {
    PINGS.load(Ordering::Acquire)
}

pub fn pongs() -> u32 {
    PONGS.load(Ordering::Acquire)
}

pub fn reset_counters() -> i32 {
    CONNECTIONS.store(0, Ordering::Release);
    MESSAGES.store(0, Ordering::Release);
    PINGS.store(0, Ordering::Release);
    PONGS.store(0, Ordering::Release);
    1
}

fn accept_loop(listener: TcpListener, stop: Arc<AtomicBool>, pems: Option<Arc<(Vec<u8>, Vec<u8>)>>) {
    loop {
        let conn = match listener.accept() {
            Ok((c, _)) => c,
            Err(_) => {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                continue;
            }
        };
        if stop.load(Ordering::Acquire) {
            drop(conn);
            return;
        }
        let slot = Arc::new(Mutex::new(Some(conn)));
        let theirs = Arc::clone(&slot);
        let tls = pems.clone();
        let spawned = thread::Builder::new().spawn(move || {
            let taken = lock(&theirs).take();
            if let Some(c) = taken {
                handle_conn(c, tls.as_deref());
            }
        });
        if spawned.is_err() {
            let taken = lock(&slot).take();
            if let Some(c) = taken {
                handle_conn(c, pems.as_deref());
            }
        }
    }
}

struct Conn {
    tr: Transport,
    rbuf: Vec<u8>,
    rpos: usize,
    msg: Vec<u8>,
    msg_op: u8,
    fragmented: bool,
    pong_enabled: bool,
    head: Vec<u8>,
}

enum FrameError {
    Read,
    Protocol(ws::ParseError),
}

impl Conn {
    fn compact(&mut self) {
        if self.rpos > 0 {
            self.rbuf.drain(..self.rpos);
            self.rpos = 0;
        }
    }

    fn fill(&mut self, timeout_ms: i32) -> Result<(), ReadError> {
        self.compact();
        let mut chunk = vec![0u8; 64 * 1024];
        let n = self.tr.read_some(&mut chunk, timeout_ms)?;
        self.rbuf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        let _ = self.tr.write_all(bytes);
    }

    fn send_frame(&mut self, fin: bool, op: u8, payload: &[u8]) {
        let hdr = ws::write_header(fin, false, op, false, u64::try_from(payload.len()).unwrap_or(u64::MAX), [0; 4]);
        if self.tr.write_all(&hdr).is_err() {
            return;
        }
        let _ = self.tr.write_all(payload);
    }

    fn send_close(&mut self, code: u16, reason: &[u8]) {
        let mut body = code.to_be_bytes().to_vec();
        body.extend_from_slice(&reason[..reason.len().min(123)]);
        self.send_frame(true, OP_CLOSE, &body);
    }

    /// The next client frame, unmasked.
    fn read_frame(&mut self, timeout_ms: i32) -> Result<(ws::Header, Vec<u8>), FrameError> {
        loop {
            let avail_len = self.rbuf.len() - self.rpos;
            let hdr = match ws::parse_header(&self.rbuf[self.rpos..], true, SERVER_MAX, false) {
                Ok(h) => h,
                Err(ws::ParseError::Incomplete) => {
                    self.fill(timeout_ms).map_err(|_| FrameError::Read)?;
                    continue;
                }
                Err(e) => return Err(FrameError::Protocol(e)),
            };
            let need = hdr.header_len + usize::try_from(hdr.len).unwrap_or(usize::MAX);
            if avail_len < need {
                self.fill(timeout_ms).map_err(|_| FrameError::Read)?;
                continue;
            }
            let mut payload = self.rbuf[self.rpos + hdr.header_len..self.rpos + need].to_vec();
            ws::apply_mask(&mut payload, hdr.mask, 0);
            self.rpos += need;
            return Ok((hdr, payload));
        }
    }
}

fn handle_conn(s: TcpStream, tls: Option<&(Vec<u8>, Vec<u8>)>) {
    let tr = match tls {
        None => Transport::new(s),
        // ws_echo.zig: tls.accept(sock, cert, key, 5000), and a failure closes the connection
        Some((cert, key)) => match crate::server::tls_accept(s, cert, key, 5000) {
            Ok(t) => t,
            Err(_) => return,
        },
    };
    let mut conn =
        Conn { tr, rbuf: Vec::new(), rpos: 0, msg: Vec::new(), msg_op: 0, fragmented: false, pong_enabled: true, head: Vec::new() };
    if !handshake(&mut conn) {
        conn.tr.close();
        return;
    }
    CONNECTIONS.fetch_add(1, Ordering::Relaxed);
    serve(&mut conn);
    conn.tr.close();
}

fn handshake(conn: &mut Conn) -> bool {
    let head_end = loop {
        if let Some(he) = util::find(&conn.rbuf, b"\r\n\r\n") {
            break he + 4;
        }
        if conn.rbuf.len() > 16 * 1024 {
            return false;
        }
        if conn.fill(5000).is_err() {
            return false;
        }
    };
    let head = conn.rbuf[..head_end].to_vec();
    conn.head = head.clone();
    let upgrade = util::header_value(&head, b"Upgrade").unwrap_or(b"");
    let connection = util::header_value(&head, b"Connection").unwrap_or(b"");
    let key = util::header_value(&head, b"Sec-WebSocket-Key").unwrap_or(b"");
    let version = util::header_value(&head, b"Sec-WebSocket-Version").unwrap_or(b"");
    if !upgrade.eq_ignore_ascii_case(b"websocket") || !util::has_token(connection, b"upgrade") || key.len() != 24 || version != b"13" {
        conn.send_raw(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return false;
    }
    let accept = util::accept_key(key);
    let mode = HANDSHAKE_MODE.load(Ordering::Acquire);
    if mode == 1 {
        conn.send_raw(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return false;
    }
    let mut w: Vec<u8> = b"HTTP/1.1 101 Switching Protocols\r\n".to_vec();
    if mode == 8 {
        w.extend_from_slice(b"Upgrade: h2c\r\n");
    } else if mode != 3 {
        w.extend_from_slice(b"Upgrade: websocket\r\n");
    }
    if mode != 4 {
        w.extend_from_slice(b"Connection: Upgrade\r\n");
    }
    if mode == 2 {
        w.extend_from_slice(b"Sec-WebSocket-Accept: AAAAAAAAAAAAAAAAAAAAAAAAAAA=\r\n");
    } else if mode != 5 {
        w.extend_from_slice(format!("Sec-WebSocket-Accept: {accept}\r\n").as_bytes());
    }
    if mode == 6 {
        w.extend_from_slice(b"Sec-WebSocket-Protocol: nope\r\n");
    } else if let Some(offered) = util::header_value(&head, b"Sec-WebSocket-Protocol") {
        // the first one offered
        if let Some(first) = offered.split(|&c| c == b',').next() {
            let f = util::trim_ws(first);
            if !f.is_empty() {
                w.extend_from_slice(b"Sec-WebSocket-Protocol: ");
                w.extend_from_slice(f);
                w.extend_from_slice(b"\r\n");
            }
        }
    }
    match mode {
        7 => w.extend_from_slice(b"Sec-WebSocket-Extensions: permessage-deflate\r\n"),
        9 => w.extend_from_slice(b"Sec-WebSocket-Extensions: permessage-deflate; client_max_window_bits=10\r\n"),
        10 => w.extend_from_slice(b"Sec-WebSocket-Extensions: permessage-deflate; bogus\r\n"),
        11 => w.extend_from_slice(b"Sec-WebSocket-Extensions: x-other\r\n"),
        12 => w.extend_from_slice(b"Sec-WebSocket-Extensions: permessage-deflate; server_max_window_bits=7\r\n"),
        _ => {}
    }
    w.extend_from_slice(b"\r\n");
    if conn.tr.write_all(&w).is_err() {
        return false;
    }
    conn.rpos = head_end;
    conn.compact();
    // a refused handshake ends the connection
    mode == 0 || mode >= 2
}

fn serve(conn: &mut Conn) {
    loop {
        let (hdr, payload) = match conn.read_frame(IDLE_MS) {
            Ok(f) => f,
            Err(FrameError::Read) => return,
            Err(FrameError::Protocol(e)) => {
                conn.send_close(1002, e.name().as_bytes());
                return;
            }
        };
        match hdr.opcode {
            OP_PING => {
                PINGS.fetch_add(1, Ordering::Relaxed);
                if conn.pong_enabled {
                    conn.send_frame(true, OP_PONG, &payload);
                }
            }
            OP_PONG => {
                PONGS.fetch_add(1, Ordering::Relaxed);
            }
            OP_CLOSE => {
                let answer: &[u8] = if payload.len() >= 2 { &payload[..2] } else { &[] };
                conn.send_frame(true, OP_CLOSE, answer);
                return;
            }
            OP_TEXT | OP_BINARY => {
                if conn.fragmented {
                    conn.send_close(1002, b"new message while fragmented");
                    return;
                }
                if hdr.fin {
                    if !process(conn, hdr.opcode, &payload) {
                        return;
                    }
                } else {
                    conn.fragmented = true;
                    conn.msg_op = hdr.opcode;
                    conn.msg = payload;
                }
            }
            OP_CONT => {
                if !conn.fragmented {
                    conn.send_close(1002, b"continuation without a start");
                    return;
                }
                conn.msg.extend_from_slice(&payload);
                if hdr.fin {
                    conn.fragmented = false;
                    let whole = std::mem::take(&mut conn.msg);
                    let op = conn.msg_op;
                    if !process(conn, op, &whole) {
                        return;
                    }
                }
            }
            _ => return,
        }
    }
}

fn parse_num(s: &[u8]) -> usize {
    util::parse_usize(s).unwrap_or(0)
}

/// Echo, or run a command. False when the connection is to end.
fn process(conn: &mut Conn, op: u8, data: &[u8]) -> bool {
    MESSAGES.fetch_add(1, Ordering::Relaxed);
    if op == OP_TEXT && data.first() == Some(&b'!') {
        return command(conn, &data[1..]);
    }
    if op == OP_TEXT && std::str::from_utf8(data).is_err() {
        conn.send_close(1007, b"text is not UTF-8");
        return false;
    }
    conn.send_frame(true, op, data);
    true
}

fn command(conn: &mut Conn, cmd: &[u8]) -> bool {
    let mut it = cmd.splitn(3, |&c| c == b':');
    let name = it.next().unwrap_or(b"");
    let a1 = it.next().unwrap_or(b"");
    let rest = it.next().unwrap_or(b"");
    match name {
        b"ping" => {
            conn.send_frame(true, OP_PING, a1);
            conn.send_frame(true, OP_TEXT, b"pinged");
        }
        b"frag" => {
            let parts = parse_num(a1).max(1);
            send_fragmented(conn, OP_TEXT, rest, parts);
        }
        b"fragbig" => {
            let n = parse_num(a1);
            let parts = parse_num(rest).max(1);
            let buf = ws::pattern(n, 3);
            send_fragmented(conn, OP_BINARY, &buf, parts);
        }
        b"big" => {
            let buf = ws::pattern(parse_num(a1), 3);
            conn.send_frame(true, OP_BINARY, &buf);
        }
        b"text" => {
            let buf = vec![b'a'; parse_num(a1)];
            conn.send_frame(true, OP_TEXT, &buf);
        }
        b"close" => {
            let code = u16::try_from(parse_num(a1).min(65535)).unwrap_or(u16::MAX);
            conn.send_close(code, rest);
            // wait for the client's answer, bounded
            let _ = conn.read_frame(2000);
            return false;
        }
        b"drop" => return false,
        b"cut" => {
            conn.send_raw(&[0x82, 0x7E, 0x01]);
            return false;
        }
        b"masked" => conn.send_raw(&[0x81, 0x81, 1, 2, 3, 4, b'x' ^ 1]),
        b"rsv" => conn.send_raw(&[0xC1, 0x01, b'x']),
        b"badop" => conn.send_raw(&[0x83, 0x01, b'x']),
        b"bigctrl" => {
            let mut buf = vec![0x89, 0x7E, 0x00, 126];
            buf.extend_from_slice(&[b'p'; 126]);
            conn.send_raw(&buf);
        }
        b"fragctrl" => conn.send_raw(&[0x09, 0x01, b'x']),
        b"cont" => conn.send_raw(&[0x80, 0x01, b'x']),
        b"badutf8" => conn.send_raw(&[0x81, 0x02, 0xFF, 0xFE]),
        b"badutf8frag" => {
            conn.send_raw(&[0x01, 0x01, b'a']);
            conn.send_raw(&[0x80, 0x01, 0xFF]);
        }
        b"close1" => conn.send_raw(&[0x88, 0x01, 0x03]),
        b"closebad" => conn.send_raw(&[0x88, 0x02, 0x03, 0xE7]),
        b"huge" => conn.send_raw(&[0x82, 0x7F, 0, 0, 0, 1, 0, 0, 0, 0]),
        b"garbage" => conn.send_raw(b"GARBAGE GARBAGE GARBAGE GARBAGE GARBAGE!"),
        b"nopong" => {
            conn.pong_enabled = false;
            conn.send_frame(true, OP_TEXT, b"nopong");
        }
        b"headers" => {
            let head = conn.head.clone();
            conn.send_frame(true, OP_TEXT, &head);
        }
        _ => conn.send_frame(true, OP_TEXT, b"unknown command"),
    }
    true
}

fn send_fragmented(conn: &mut Conn, op: u8, data: &[u8], parts: usize) {
    if parts <= 1 || data.len() < parts {
        conn.send_frame(true, op, data);
        return;
    }
    let each = data.len() / parts;
    let mut off = 0;
    for i in 0..parts {
        let last = i == parts - 1;
        let end = if last { data.len() } else { off + each };
        conn.send_frame(last, if i == 0 { op } else { OP_CONT }, &data[off..end]);
        off = end;
    }
}

#[cfg(test)]
mod tests {
    use crate::server;
    use crate::ws::{self, Client, Core, OP_BINARY, OP_TEXT};

    #[test]
    fn a_session_with_the_echo_and_the_server() {
        let port = super::start(0, 0, b"", b"");
        assert!(port > 0);
        let url = format!("ws://127.0.0.1:{port}/echo");
        let cl = Client::new(Core::default());
        ws::set_subprotocols(Some(&cl), b"chat, superchat");
        assert_eq!(ws::connect(Some(&cl), url.as_bytes()), 1, "{:?}", String::from_utf8_lossy(&ws::last_error(Some(&cl))));
        assert_eq!(ws::subprotocol(Some(&cl)), b"chat");
        assert_eq!(ws::send(Some(&cl), 1, b"Hello"), 1);
        assert_eq!(ws::recv(Some(&cl), 2000), 1);
        assert_eq!(ws::last_payload(Some(&cl)), b"Hello");
        let big = ws::pattern(70000, 7);
        assert_eq!(ws::send(Some(&cl), 2, &big), 1);
        assert_eq!(ws::recv(Some(&cl), 5000), 2);
        assert_eq!(ws::last_payload(Some(&cl)), big);
        assert_eq!(ws::send_fragmented(Some(&cl), 1, b"Hello, fragments", 3), 1);
        assert_eq!(ws::recv(Some(&cl), 2000), 1);
        assert_eq!(ws::send(Some(&cl), 1, b"!ping:hey"), 1);
        assert_eq!(ws::recv(Some(&cl), 2000), 1);
        assert_eq!(ws::last_payload(Some(&cl)), b"pinged");
        assert_eq!(ws::pongs_sent(Some(&cl)), 1);
        assert_eq!(ws::send(Some(&cl), 1, b"!masked"), 1);
        assert_eq!(ws::recv(Some(&cl), 2000), -1);
        assert_eq!(ws::close_code(Some(&cl)), 1002);
        assert_eq!(ws::last_error(Some(&cl)), b"protocol: masked server frame");
        assert_eq!(ws::connect(Some(&cl), url.as_bytes()), 1);
        assert_eq!(ws::close(Some(&cl), 1000, b"bye"), 1);
        assert_eq!(ws::connect(Some(&cl), url.as_bytes()), 1);
        assert_eq!(ws::send(Some(&cl), 1, b"!close:4000:server says bye"), 1);
        assert_eq!(ws::recv(Some(&cl), 2000), 4);
        assert_eq!(ws::close_reason(Some(&cl)), b"server says bye");
        super::set_handshake_mode(2);
        assert_eq!(ws::connect(Some(&cl), url.as_bytes()), 0);
        assert_eq!(ws::last_error(Some(&cl)), b"handshake: Sec-WebSocket-Accept mismatch");
        super::set_handshake_mode(0);
        assert_eq!(super::stop(), 1);

        // the server, both ends in one thread, with compression
        let sv = server::listen(b"127.0.0.1", 0, b"", b"").unwrap();
        server::set_compression(Some(&sv), 1);
        assert_eq!(server::begin_accept(Some(&sv), 5000), 1);
        let cl2 = Client::new(Core::default());
        ws::set_compression(Some(&cl2), 1);
        let url2 = format!("ws://127.0.0.1:{}/room?x=1", server::port(Some(&sv)));
        assert_eq!(ws::connect(Some(&cl2), url2.as_bytes()), 1);
        let sc = server::end_accept(Some(&sv)).unwrap();
        assert_eq!(ws::request_target(Some(&sc)), b"/room?x=1");
        assert_eq!(ws::compression_active(Some(&cl2)), 1);
        let text = vec![b'a'; 1000];
        assert_eq!(ws::send(Some(&cl2), u32::from(OP_TEXT), &text), 1);
        assert!(ws::last_wire_out(Some(&cl2)) < 1000);
        assert_eq!(ws::recv(Some(&sc), 2000), 1);
        assert_eq!(ws::last_payload(Some(&sc)), text);
        assert_eq!(ws::send(Some(&sc), u32::from(OP_BINARY), &[0, 255, 7]), 1);
        assert_eq!(ws::recv(Some(&cl2), 2000), 2);
        assert!(server::accept(Some(&sv), 50).is_none());
        assert_eq!(server::timed_out(Some(&sv)), 1);
        server::close(Some(sv));
    }
}
