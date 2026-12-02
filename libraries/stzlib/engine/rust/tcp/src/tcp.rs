//! Blocking TCP: a client that connects, sends and receives, and a server that listens and accepts. Ported from
//! `engine/src/tcp.zig` at stzlib 9f08c4dec, with the bridge's own conversions (receives capped at 64 KB, a null
//! handle answered as "no connection").
//!
//! As in Zig, one last-error text serves the process: empty after a success, or a cause after a prefix that names the
//! operation. A cause is named as Zig's std names it (`ConnectionRefused`, `AddressInUse`), since library code and
//! its documentation read those words.
//!
//! Differences from the Zig column, recorded in U4's report:
//! * names are resolved without tcp.zig's DNS cache (dns.zig): the same answer, asked of the system each time;
//! * listen does not set SO_REUSEADDR, which on Windows lets a second socket bind a port another socket listens on;
//!   a second listen on a port in use is refused with "listen bind failed: AddressInUse".

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Mutex;

/// What one receive answers at most: ring_bridge_tcp.zig's RECV_CAP.
const RECV_CAP: usize = 64 * 1024;
/// tcp.zig keeps 512 bytes of the last error.
const ERROR_CAP: usize = 512;

static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn set_error(msg: &str) {
    let mut e = LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner());
    e.clear();
    e.extend_from_slice(&msg.as_bytes()[..msg.len().min(ERROR_CAP)]);
}

fn clear_error() {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

/// A cause, in the words Zig's std.net uses for it.
fn cause(e: &std::io::Error) -> String {
    let w = match e.kind() {
        ErrorKind::ConnectionRefused => "ConnectionRefused",
        ErrorKind::ConnectionReset => "ConnectionResetByPeer",
        ErrorKind::ConnectionAborted => "ConnectionAborted",
        ErrorKind::TimedOut => "ConnectionTimedOut",
        ErrorKind::AddrInUse => "AddressInUse",
        ErrorKind::AddrNotAvailable => "AddressNotAvailable",
        ErrorKind::NetworkUnreachable => "NetworkUnreachable",
        ErrorKind::HostUnreachable => "HostUnreachable",
        ErrorKind::PermissionDenied => "AccessDenied",
        ErrorKind::BrokenPipe => "BrokenPipe",
        ErrorKind::WouldBlock => "WouldBlock",
        ErrorKind::NotConnected => "SocketNotConnected",
        _ => return format!("{:?}", e.kind()),
    };
    String::from(w)
}

pub struct TcpClient {
    stream: TcpStream,
}

pub struct TcpServer {
    listener: TcpListener,
}

pub fn last_error() -> Vec<u8> {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

pub fn connect(host: &[u8], port: u16) -> Option<TcpClient> {
    clear_error();
    if host.is_empty() {
        set_error("empty host");
        return None;
    }
    let addr = std::str::from_utf8(host)
        .ok()
        .and_then(|h| (h, port).to_socket_addrs().ok())
        .and_then(|mut list| list.next());
    let Some(addr) = addr else {
        set_error("connect failed: dns resolution failed");
        return None;
    };
    match TcpStream::connect(addr) {
        Ok(stream) => Some(TcpClient { stream }),
        Err(e) => {
            set_error(&format!("connect failed: {}", cause(&e)));
            None
        }
    }
}

pub fn send(c: Option<&TcpClient>, data: &[u8]) -> i32 {
    clear_error();
    let Some(c) = c else {
        set_error("null handle");
        return -1;
    };
    if data.is_empty() {
        return 0;
    }
    match (&c.stream).write(data) {
        Ok(n) => i32::try_from(n).unwrap_or(i32::MAX),
        Err(e) => {
            set_error(&format!("send failed: {}", cause(&e)));
            -1
        }
    }
}

/// At most `max` bytes, and never more than 64 KB; an empty text at the end of the stream or on an error.
pub fn recv(c: Option<&TcpClient>, max: usize) -> Vec<u8> {
    clear_error();
    let Some(c) = c else {
        set_error("null handle");
        return Vec::new();
    };
    let cap = max.min(RECV_CAP);
    if cap == 0 {
        return Vec::new();
    }
    // one 64 KB buffer per thread, made once, as the Zig bridge's static recv_buf: a buffer allocated and zeroed on
    // every call made the 60 KB transfer of U4's bench 1.9 times Zig's
    RECV_BUF.with(|b| {
        let mut buf = b.borrow_mut();
        if buf.len() < RECV_CAP {
            buf.resize(RECV_CAP, 0);
        }
        match (&c.stream).read(&mut buf[..cap]) {
            Ok(n) => buf[..n].to_vec(),
            Err(e) => {
                set_error(&format!("recv failed: {}", cause(&e)));
                Vec::new()
            }
        }
    })
}

thread_local! {
    static RECV_BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The connection closes when the released object is dropped; the null handle closes nothing.
pub fn close(c: Option<TcpClient>) {
    drop(c);
}

pub fn listen(host: &[u8], port: u16) -> Option<TcpServer> {
    clear_error();
    let text = if host.is_empty() { Some("0.0.0.0") } else { std::str::from_utf8(host).ok() };
    let Some(ip) = text.and_then(|t| t.parse::<IpAddr>().ok()) else {
        set_error("listen parse failed: InvalidIPAddressFormat");
        return None;
    };
    match TcpListener::bind(SocketAddr::new(ip, port)) {
        Ok(listener) => Some(TcpServer { listener }),
        Err(e) => {
            set_error(&format!("listen bind failed: {}", cause(&e)));
            None
        }
    }
}

pub fn accept(s: Option<&TcpServer>) -> Option<TcpClient> {
    clear_error();
    let Some(s) = s else {
        set_error("null handle");
        return None;
    };
    match s.listener.accept() {
        Ok((stream, _)) => Some(TcpClient { stream }),
        Err(e) => {
            set_error(&format!("accept failed: {}", cause(&e)));
            None
        }
    }
}

/// Accept, or give up after `ms` with the error "accept timed out", which a caller waiting to see nothing tests.
pub fn accept_timeout(s: Option<&TcpServer>, ms: u32) -> Option<TcpClient> {
    clear_error();
    let Some(srv) = s else {
        set_error("null handle");
        return None;
    };
    match crate::poll::readable(&srv.listener, ms) {
        Ok(true) => accept(s),
        Ok(false) => {
            set_error("accept timed out");
            None
        }
        Err(e) => {
            set_error(&format!("accept poll failed: {}", cause(&e)));
            None
        }
    }
}

pub fn server_close(s: Option<TcpServer>) {
    drop(s);
}
