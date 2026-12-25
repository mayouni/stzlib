//! A loopback HTTP test server, for testing the HTTP client offline. Ported from `engine/src/testserver.zig` at
//! stzlib 9f08c4dec, function by function.
//!
//! A tiny HTTP/1.1 server bound to 127.0.0.1, accepting on its own thread and answering each connection on a thread of
//! its own, with canned answers by path. It is a test fixture: one server per process, one request per connection
//! (Connection: close), Content-Length bodies. Every answer is "HTTP/1.1 <status> OK", a Content-Length,
//! "Connection: close", the route's own headers, an empty line and the body.
//!
//!   /status/{n}     status n                    /headers      200, "X-Test-Header: softanza"
//!   /echo           200, the request's body, "X-Method: <method>"
//!   /big/{n}        200, n bytes of x            /slow/{ms}    after ms milliseconds, 200
//!   /redirect/{n}   302 to /redirect/{n-1}; at 0, 200
//!   /auth           401 unless an Authorization header is present
//!   /setcookie      200, "Set-Cookie: sid=abc123"
//!   /checkcookie    200, the request's Cookie header (or "none")
//!   /reqheaders     200, the request's header block, and its X-Key header sent back as "X-Seen-Key"
//!   /encoded/{e}    200, the request's body, "Content-Encoding: {e}" (HTTP-GZIP-01, 2026-12-25)
//!   anything else   200 "ok"
//!
//! A number in a path or a Content-Length is read as Zig's `std.fmt.parseInt(usize, s, 10)` reads it (`parse_usize`).
//!
//! Differences from the Zig column, recorded in the batch report:
//! * the request's body is read whole, as its Content-Length declares; testserver.zig reads a request into 64 KB and
//!   cuts the body there. The header block must still end within the first 64 KB, or there is no answer, as in Zig;
//! * a route's headers are written whole; testserver.zig writes "X-Method" into 64 bytes and "X-Seen-Key" into 9,000
//!   (a longer one is left out) and the status line with the route's headers into 512 (a longer one sends NO answer);
//! * a status past 65,535 is read as no status, 200, and a Content-Length whose sum with the header's length passes
//!   the largest usize is read until the client closes; testserver.zig stops the host process on both (an @intCast
//!   and an addition that overflow, in ReleaseSafe). A /slow/{ms} whose nanoseconds pass the largest u64 sleeps that
//!   many milliseconds, where Zig's multiplication overflows;
//! * the listener does not set SO_REUSEADDR, which on Windows lets a second socket bind a port another socket listens
//!   on: a start on a port in use answers -1 (TCP-REUSEADDR-01, U4).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How much of a request is read before its header block must have ended: testserver.zig's buffer.
const HEADER_CAP: usize = 65536;

/// What /big/{n} writes, 64 KB at a time: testserver.zig's `big_buf`.
static BIG: [u8; 65536] = [b'x'; 65536];

struct State {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// testserver.zig's file-level `state`: the one server of the process.
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Starts the server on 127.0.0.1:`port` (0 = a port the system chooses). The port bound, or -1: a server already
/// runs, or the port cannot be bound, or the thread cannot be made.
pub fn server_start(port: u16) -> i32 {
    let mut st = lock(&STATE);
    if st.is_some() {
        return -1;
    }
    let Ok(listener) = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) else { return -1 };
    let Ok(addr) = listener.local_addr() else { return -1 };
    let bound = addr.port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let Ok(thread) = thread::Builder::new().spawn(move || accept_loop(listener, flag)) else { return -1 };
    *st = Some(State { port: bound, stop, thread });
    i32::from(bound)
}

/// Stops the server: the accept is woken by a connection to itself, its thread joined, the listener closed. Nothing
/// when none runs. A start waits until the stop is done, as in Zig, where the state is cleared last.
pub fn server_stop() {
    let mut st = lock(&STATE);
    let Some(s) = st.take() else { return };
    s.stop.store(true, Ordering::Release);
    if let Ok(c) = TcpStream::connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, s.port)) {
        drop(c);
    }
    // the thread returns when it sees the flag; a panic in it has nothing left to report
    let _ = s.thread.join();
}

fn accept_loop(listener: TcpListener, stop: Arc<AtomicBool>) {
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
        // one detached thread per connection, so a /slow request does not hold the others; answered on this
        // thread when no thread can be made
        let slot = Arc::new(Mutex::new(Some(conn)));
        let theirs = Arc::clone(&slot);
        let spawned = thread::Builder::new().spawn(move || {
            let taken = lock(&theirs).take();
            if let Some(c) = taken {
                handle_conn(c);
            }
        });
        if spawned.is_err() {
            let taken = lock(&slot).take();
            if let Some(c) = taken {
                handle_conn(c);
            }
        }
    }
}

fn handle_conn(stream: TcpStream) {
    handle(&stream);
    drop(stream);
}

fn send_all(mut stream: &TcpStream, bytes: &[u8]) {
    // an error ends the answer, as sendAll's return in Zig
    let _ = stream.write_all(bytes);
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn handle(stream: &TcpStream) {
    let mut reader: &TcpStream = stream;
    let mut req: Vec<u8> = Vec::with_capacity(HEADER_CAP);
    let mut chunk = vec![0u8; HEADER_CAP];
    let mut header_end: usize = 0;
    // read until the end of the headers, then the body its Content-Length declares
    loop {
        // before the header block has ended, no more than 64 KB is read, as in Zig
        let room = if header_end == 0 { HEADER_CAP - req.len() } else { HEADER_CAP };
        if room == 0 {
            break;
        }
        let n = match reader.read(&mut chunk[..room]) {
            Ok(n) => n,
            Err(_) => return,
        };
        if n == 0 {
            break;
        }
        req.extend_from_slice(&chunk[..n]);
        if header_end == 0 {
            if let Some(he) = find(&req, b"\r\n\r\n") {
                header_end = he + 4;
            }
        }
        if header_end != 0 {
            let clen = content_length(&req[..header_end]);
            // a sum past the largest usize is a body never complete: read until the client closes
            if let Some(want) = header_end.checked_add(clen) {
                if req.len() >= want {
                    break;
                }
            }
        }
    }
    if header_end == 0 {
        return;
    }

    let method = first_token(&req);
    let path = second_token(&req);
    let body: &[u8] = if req.len() > header_end { &req[header_end..] } else { &[] };

    if let Some(tail) = path.strip_prefix(b"/status/") {
        // a status past 65,535 is read as no status, as a tail that is no number
        let status = parse_usize(tail).and_then(|n| u16::try_from(n).ok()).unwrap_or(200);
        respond(stream, status, b"status", b"");
    } else if path == b"/headers" {
        respond(stream, 200, b"headers", b"X-Test-Header: softanza\r\n");
    } else if path == b"/echo" {
        let xm = [b"X-Method: ", method, b"\r\n"].concat();
        respond(stream, 200, body, &xm);
    } else if let Some(tail) = path.strip_prefix(b"/big/") {
        respond_big(stream, parse_usize(tail).unwrap_or(0));
    } else if let Some(tail) = path.strip_prefix(b"/slow/") {
        let ms = parse_usize(tail).unwrap_or(0);
        thread::sleep(Duration::from_millis(u64::try_from(ms).unwrap_or(u64::MAX)));
        respond(stream, 200, b"slow", b"");
    } else if let Some(tail) = path.strip_prefix(b"/redirect/") {
        let n = parse_usize(tail).unwrap_or(0);
        if n > 0 {
            let loc = format!("Location: /redirect/{}\r\n", n - 1);
            respond(stream, 302, b"", loc.as_bytes());
        } else {
            respond(stream, 200, b"redirected", b"");
        }
    } else if path == b"/reqheaders" {
        let key = header_value(&req, b"x-key").unwrap_or(b"none");
        let seen = [b"X-Seen-Key: ", key, b"\r\n"].concat();
        respond(stream, 200, &req[..header_end], &seen);
    } else if path == b"/auth" {
        if header_value(&req, b"authorization").is_some() {
            respond(stream, 200, b"authed", b"");
        } else {
            respond(stream, 401, b"", b"WWW-Authenticate: Basic realm=\"softanza\"\r\n");
        }
    } else if path == b"/setcookie" {
        respond(stream, 200, b"set", b"Set-Cookie: sid=abc123\r\n");
    } else if path == b"/checkcookie" {
        let cv = header_value(&req, b"cookie").unwrap_or(b"none");
        respond(stream, 200, cv, b"");
    } else if let Some(names) = path.strip_prefix(b"/encoded/") {
        let ce = [b"Content-Encoding: ", names, b"\r\n"].concat();
        respond(stream, 200, body, &ce);
    } else {
        respond(stream, 200, b"ok", b"");
    }
}

// ---- answer writers --------------------------------------------------------------------------------------------------------

/// The status line, Content-Length, Connection, the route's headers `extra` (each ending in CR LF), the empty line;
/// then the body.
fn respond(stream: &TcpStream, status: u16, body: &[u8], extra: &[u8]) {
    let mut head = format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n", body.len()).into_bytes();
    head.extend_from_slice(extra);
    head.extend_from_slice(b"\r\n");
    send_all(stream, &head);
    if !body.is_empty() {
        send_all(stream, body);
    }
}

fn respond_big(stream: &TcpStream, n: usize) {
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n");
    send_all(stream, head.as_bytes());
    let mut left = n;
    while left > 0 {
        let piece = left.min(BIG.len());
        send_all(stream, &BIG[..piece]);
        left -= piece;
    }
}

// ---- request parsing -------------------------------------------------------------------------------------------------------

/// The request up to its first space: the method.
fn first_token(req: &[u8]) -> &[u8] {
    match req.iter().position(|&c| c == b' ') {
        Some(sp) => &req[..sp],
        None => &[],
    }
}

/// The request from its first space to its second: the path.
fn second_token(req: &[u8]) -> &[u8] {
    let Some(sp1) = req.iter().position(|&c| c == b' ') else { return &[] };
    let rest = &req[sp1 + 1..];
    match rest.iter().position(|&c| c == b' ') {
        Some(sp2) => &rest[..sp2],
        None => &[],
    }
}

/// `s` without the spaces and tabs at either end: std.mem.trim(u8, s, " \t").
fn trim(s: &[u8]) -> &[u8] {
    let blank = |c: &u8| *c == b' ' || *c == b'\t';
    let start = s.iter().position(|c| !blank(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !blank(c)).map_or(start, |e| e + 1);
    &s[start..end]
}

/// The Content-Length the headers declare, 0 when none or when it is no number.
fn content_length(headers: &[u8]) -> usize {
    parse_usize(trim(header_value(headers, b"content-length").unwrap_or(b"0"))).unwrap_or(0)
}

/// The value of the first header named `name_lower` (in any case), trimmed of spaces and tabs; the request line is
/// skipped and the search ends at the first empty line.
fn header_value<'r>(req: &'r [u8], name_lower: &[u8]) -> Option<&'r [u8]> {
    let mut lines = SplitCrlf { rest: Some(req) };
    let _ = lines.next(); // the request line
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|&c| c == b':') else { continue };
        if trim(&line[..colon]).eq_ignore_ascii_case(name_lower) {
            return Some(trim(&line[colon + 1..]));
        }
    }
    None
}

/// The pieces of a text between its CR LF pairs, as std.mem.splitSequence(u8, s, "\r\n").
struct SplitCrlf<'r> {
    rest: Option<&'r [u8]>,
}

impl<'r> Iterator for SplitCrlf<'r> {
    type Item = &'r [u8];
    fn next(&mut self) -> Option<&'r [u8]> {
        let s = self.rest?;
        match find(s, b"\r\n") {
            Some(i) => {
                self.rest = Some(&s[i + 2..]);
                Some(&s[..i])
            }
            None => {
                self.rest = None;
                Some(s)
            }
        }
    }
}

/// A usize as Zig's std.fmt.parseInt(usize, s, 10) reads it: an optional sign, decimal digits, an _ between digits
/// taken and skipped (never first or last); a minus only before a value of 0; None for anything else or a value past
/// the largest usize.
fn parse_usize(s: &[u8]) -> Option<usize> {
    let (neg, digits) = match s.first() {
        None => return None,
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        Some(_) => (false, s),
    };
    let (Some(&first), Some(&last)) = (digits.first(), digits.last()) else { return None };
    if first == b'_' || last == b'_' {
        return None;
    }
    let mut acc: usize = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = usize::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if neg {
            // the first digit of a negative number: only 0 has a place in an unsigned type
            if d != 0 {
                return None;
            }
            continue;
        }
        acc = acc.checked_add(d)?;
    }
    Some(acc)
}

#[cfg(test)]
mod tests {
    use super::{header_value, parse_usize, trim};

    #[test]
    fn parse_usize_reads_as_zig_parse_int() {
        assert_eq!(parse_usize(b"404"), Some(404));
        assert_eq!(parse_usize(b"+204"), Some(204));
        assert_eq!(parse_usize(b"1_000"), Some(1000));
        assert_eq!(parse_usize(b"1__0"), Some(10));
        assert_eq!(parse_usize(b"-0"), Some(0));
        assert_eq!(parse_usize(b"-00"), Some(0));
        assert_eq!(parse_usize(b"-5"), None);
        assert_eq!(parse_usize(b"_1"), None);
        assert_eq!(parse_usize(b"1_"), None);
        assert_eq!(parse_usize(b""), None);
        assert_eq!(parse_usize(b"+"), None);
        assert_eq!(parse_usize(b"abc"), None);
        assert_eq!(parse_usize(b"18446744073709551615"), Some(usize::MAX));
        assert_eq!(parse_usize(b"18446744073709551616"), None);
    }

    #[test]
    fn header_value_skips_the_request_line_and_stops_at_the_empty_line() {
        let req = b"GET /x HTTP/1.1\r\nHost: h\r\nCookie:   sid=1 \t\r\nx-KEY: k1\r\nX-Key: k2\r\n\r\nCookie: body";
        assert_eq!(header_value(req, b"cookie"), Some(&b"sid=1"[..]));
        assert_eq!(header_value(req, b"x-key"), Some(&b"k1"[..]));
        assert_eq!(header_value(req, b"authorization"), None);
        assert_eq!(trim(b" \t a \t"), b"a");
        assert_eq!(trim(b" \t "), b"");
    }
}
