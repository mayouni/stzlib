//! The WebSocket client (RFC 6455), ported from `engine/src/ws.zig` at stzlib 9f08c4dec: the frame codec, the opening
//! handshake (client and server side), sending, receiving with its strictness, the close handshake; and the functions
//! ring_bridge_ws.zig registers on a client.
//!
//! STRICTNESS, because a frame length comes from the peer: nothing is allocated from a length before it is checked
//! against the maximum; a frame from the wrong side's masking, a reserved bit, an unknown opcode, a control frame over
//! 125 bytes or fragmented, a continuation with no start, a text that is not UTF-8 (1007) or a message over the
//! maximum (1009) closes the connection with a named error and the matching close code. Every wait is bounded on the
//! socket's timeout, never a spin.
//!
//! Differences from the Zig column, recorded in the batch report:
//! * wss runs over the vendored Mbed TLS through stz_tls (WS-HTTPS-01), as ws_tls.zig runs it: the peer verified
//!   against the CA file set or the system's trust store with its host name checked, `insecure` the named opt-out;
//!   a failure is "tls: " and ws_tls.zig's words; every Mbed TLS call of the library is under one lock (stz_tls);
//! * an error and a close reason are kept whole (ws.zig keeps 256 bytes of an error);
//! * a timeout of 0 waits one millisecond, the shortest wait a socket's timeout can be (ws.zig polls once).

use crate::deflate::{self, Deflater, InflateResult, Inflater};
use crate::util::{self, accept_key, has_token, header_value};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_MESSAGE: u64 = 16 * 1024 * 1024;
const MAX_HANDSHAKE: usize = 16 * 1024;
/// How long a recv with a shorter wait goes on while bytes keep coming and make no message (milliseconds).
const MOST_HOLD_MS: i64 = 50;
/// How long a send may stand still because the peer does not read. The Zig had no limit, so a peer that asked with pings
/// and read no answer held its caller for ever (RADAR-READBOUND-01).
const STALL: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
const CHUNK: usize = 64 * 1024;
/// Messages under this many bytes go out uncompressed: deflate cannot shrink them and each costs a flush.
const COMPRESS_MIN: usize = 64;

pub const OP_CONT: u8 = 0x0;
pub const OP_TEXT: u8 = 0x1;
pub const OP_BINARY: u8 = 0x2;
pub const OP_CLOSE: u8 = 0x8;
pub const OP_PING: u8 = 0x9;
pub const OP_PONG: u8 = 0xA;

// ---- the frame codec ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub fin: bool,
    pub opcode: u8,
    pub masked: bool,
    pub len: u64,
    pub mask: [u8; 4],
    pub header_len: usize,
    pub rsv1: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParseError {
    Incomplete,
    ReservedBits,
    BadOpcode,
    ControlTooLong,
    FragmentedControl,
    BadLength,
    TooLarge,
    MaskedFromServer,
    UnmaskedFromClient,
}

impl ParseError {
    /// The error's name as Zig's @errorName writes it.
    pub fn name(self) -> &'static str {
        match self {
            ParseError::Incomplete => "Incomplete",
            ParseError::ReservedBits => "ReservedBits",
            ParseError::BadOpcode => "BadOpcode",
            ParseError::ControlTooLong => "ControlTooLong",
            ParseError::FragmentedControl => "FragmentedControl",
            ParseError::BadLength => "BadLength",
            ParseError::TooLarge => "TooLarge",
            ParseError::MaskedFromServer => "MaskedFromServer",
            ParseError::UnmaskedFromClient => "UnmaskedFromClient",
        }
    }
}

/// Parses one frame header; RSV1 is let through on a text or binary frame when `allow_rsv1` (a compression extension
/// was negotiated). Never reads past `buf`.
pub fn parse_header(buf: &[u8], expect_masked: bool, max_payload: u64, allow_rsv1: bool) -> Result<Header, ParseError> {
    if buf.len() < 2 {
        return Err(ParseError::Incomplete);
    }
    let (b0, b1) = (buf[0], buf[1]);
    let rsv1 = (b0 & 0x40) != 0;
    if (b0 & 0x30) != 0 {
        return Err(ParseError::ReservedBits);
    }
    if rsv1 && !allow_rsv1 {
        return Err(ParseError::ReservedBits);
    }
    let opcode = b0 & 0x0F;
    let fin = (b0 & 0x80) != 0;
    let control = opcode >= 0x8;
    if !matches!(opcode, OP_CONT | OP_TEXT | OP_BINARY | OP_CLOSE | OP_PING | OP_PONG) {
        return Err(ParseError::BadOpcode);
    }
    if rsv1 && (control || opcode == OP_CONT) {
        return Err(ParseError::ReservedBits);
    }
    let masked = (b1 & 0x80) != 0;
    if masked && !expect_masked {
        return Err(ParseError::MaskedFromServer);
    }
    if !masked && expect_masked {
        return Err(ParseError::UnmaskedFromClient);
    }
    let len7 = b1 & 0x7F;
    let mut pos = 2;
    let mut len = u64::from(len7);
    if control {
        if !fin {
            return Err(ParseError::FragmentedControl);
        }
        if len7 > 125 {
            return Err(ParseError::ControlTooLong);
        }
    } else if len7 == 126 {
        if buf.len() < 4 {
            return Err(ParseError::Incomplete);
        }
        len = (u64::from(buf[2]) << 8) | u64::from(buf[3]);
        if len < 126 {
            return Err(ParseError::BadLength);
        }
        pos = 4;
    } else if len7 == 127 {
        if buf.len() < 10 {
            return Err(ParseError::Incomplete);
        }
        if (buf[2] & 0x80) != 0 {
            return Err(ParseError::BadLength);
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&buf[2..10]);
        len = u64::from_be_bytes(b);
        if len < 65536 {
            return Err(ParseError::BadLength);
        }
        pos = 10;
    }
    if len > max_payload {
        return Err(ParseError::TooLarge);
    }
    let mut mask = [0u8; 4];
    if masked {
        if buf.len() < pos + 4 {
            return Err(ParseError::Incomplete);
        }
        mask.copy_from_slice(&buf[pos..pos + 4]);
        pos += 4;
    }
    Ok(Header { fin, opcode, masked, len, mask, header_len: pos, rsv1 })
}

/// A frame header with the RSV1 bit (set on the first frame of a compressed message); 2 to 14 bytes.
pub fn write_header(fin: bool, rsv1: bool, opcode: u8, masked: bool, len: u64, mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(14);
    out.push((if fin { 0x80 } else { 0 }) | (if rsv1 { 0x40 } else { 0 }) | (opcode & 0x0F));
    if len <= 125 {
        out.push(u8::try_from(len).unwrap_or(125));
    } else if len <= 65535 {
        out.push(126);
        out.extend_from_slice(&u16::try_from(len).unwrap_or(u16::MAX).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&len.to_be_bytes());
    }
    if masked {
        out[1] |= 0x80;
        out.extend_from_slice(&mask);
    }
    out
}

/// XORs `data` with the 4-byte key, starting at key offset `start` (so a payload can be masked in chunks).
pub fn apply_mask(data: &mut [u8], key: [u8; 4], start: usize) {
    for (i, b) in data.iter_mut().enumerate() {
        *b ^= key[(start + i) & 3];
    }
}

pub fn valid_close_code(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1011 | 3000..=4999)
}

// ---- the URL -----------------------------------------------------------------------------------------------------------------

struct Url {
    secure: bool,
    host: Vec<u8>,
    port: u16,
    /// path and query as written; empty or not starting with / gets "/" in front
    target: Vec<u8>,
}

#[derive(Debug)]
enum UrlError {
    BadScheme,
    NoHost,
    BadPort,
}

fn parse_url(url: &[u8]) -> Result<Url, UrlError> {
    let (secure, rest) = if url.len() >= 5 && url[..5].eq_ignore_ascii_case(b"ws://") {
        (false, &url[5..])
    } else if url.len() >= 6 && url[..6].eq_ignore_ascii_case(b"wss://") {
        (true, &url[6..])
    } else {
        return Err(UrlError::BadScheme);
    };
    let slash = rest.iter().position(|&c| c == b'/' || c == b'?' || c == b'#').unwrap_or(rest.len());
    let authority = &rest[..slash];
    let target = &rest[slash..];
    if authority.is_empty() {
        return Err(UrlError::NoHost);
    }
    let mut host = authority;
    let mut port: u16 = if secure { 443 } else { 80 };
    if authority[0] == b'[' {
        let close = authority.iter().position(|&c| c == b']').ok_or(UrlError::NoHost)?;
        host = &authority[1..close];
        if close + 1 < authority.len() {
            if authority[close + 1] != b':' {
                return Err(UrlError::BadPort);
            }
            port = util::parse_u16(&authority[close + 2..]).ok_or(UrlError::BadPort)?;
        }
    } else if let Some(c) = authority.iter().rposition(|&ch| ch == b':') {
        host = &authority[..c];
        port = util::parse_u16(&authority[c + 1..]).ok_or(UrlError::BadPort)?;
    }
    if host.is_empty() {
        return Err(UrlError::NoHost);
    }
    Ok(Url { secure, host: host.to_vec(), port, target: target.to_vec() })
}

// ---- the transport: a blocking socket with timed reads ---------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum ReadError {
    Timeout,
    Closed,
    Failed,
}

/// The socket itself, or a TLS session over it (wss).
enum Wire {
    Plain(TcpStream),
    Tls(Box<stz_tls::Session>),
}

pub struct Transport {
    s: Wire,
}

impl Transport {
    pub fn new(s: TcpStream) -> Transport {
        let _ = s.set_nodelay(true);
        Transport { s: Wire::Plain(s) }
    }

    /// A TLS session as the transport (a wss client's, or a connection a wss server accepted).
    pub fn tls(t: stz_tls::Session) -> Transport {
        let _ = t.socket().set_nodelay(true);
        Transport { s: Wire::Tls(Box::new(t)) }
    }

    /// The plain socket, for a TLS handshake to be run on it; None when it already carries one.
    pub fn into_plain(self) -> Option<TcpStream> {
        match self.s {
            Wire::Plain(s) => Some(s),
            Wire::Tls(_) => None,
        }
    }

    /// Connects within `timeout_ms` (0: the system's own limit).
    fn connect(addr: SocketAddr, timeout_ms: u32) -> Result<Transport, &'static str> {
        let r = if timeout_ms == 0 {
            TcpStream::connect(addr)
        } else {
            TcpStream::connect_timeout(&addr, Duration::from_millis(u64::from(timeout_ms)))
        };
        match r {
            Ok(s) => Ok(Transport::new(s)),
            Err(e) => Err(match e.kind() {
                ErrorKind::TimedOut | ErrorKind::WouldBlock => "timeout",
                ErrorKind::ConnectionRefused => "refused",
                _ => "failed",
            }),
        }
    }

    /// Reads what is there, waiting at most `timeout_ms` (-1: for ever). Never 0 bytes.
    pub fn read_some(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, ReadError> {
        let s = match &mut self.s {
            Wire::Plain(s) => s,
            Wire::Tls(t) => {
                // ws_tls.zig's read: -1 waits for ever, 0 polls once (1 ms), else that long
                let deadline = match u64::try_from(timeout_ms) {
                    Err(_) => None,
                    Ok(ms) => Instant::now().checked_add(Duration::from_millis(ms.max(1))),
                };
                return t.read(buf, deadline).map_err(|e| match e {
                    stz_tls::ReadError::Timeout => ReadError::Timeout,
                    stz_tls::ReadError::Closed => ReadError::Closed,
                    stz_tls::ReadError::Failed => ReadError::Failed,
                });
            }
        };
        let t = match u64::try_from(timeout_ms) {
            Err(_) => None,
            Ok(0) => Some(Duration::from_millis(1)),
            Ok(ms) => Some(Duration::from_millis(ms)),
        };
        if s.set_read_timeout(t).is_err() {
            return Err(ReadError::Failed);
        }
        loop {
            match s.read(buf) {
                Ok(0) => return Err(ReadError::Closed),
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Err(ReadError::Timeout),
                Err(_) => return Err(ReadError::Failed),
            }
        }
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), ()> {
        match &mut self.s {
            Wire::Plain(s) => {
                s.set_write_timeout(Some(STALL)).map_err(|_| ())?;
                s.write_all(bytes).map_err(|_| ())
            }
            Wire::Tls(t) => t.write_all(bytes, Instant::now().checked_add(STALL)).map_err(|_| ()),
        }
    }

    pub fn close(self) {
        match self.s {
            Wire::Plain(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
            Wire::Tls(mut t) => {
                // close_notify first, as ws_tls.zig's deinit sends it
                t.close();
                let _ = t.socket().shutdown(Shutdown::Both);
            }
        }
    }
}

fn now_ms() -> i64 {
    // milliseconds of a process-wide monotonic clock; only differences are used
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    i64::try_from(ORIGIN.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(i64::MAX)
}

fn ms_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX)
}

// ---- the client --------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Idle,
    Open,
    Closing,
    Closed,
}

pub struct Core {
    tr: Option<Transport>,
    pub state: State,
    pub server_side: bool,
    req_target: Vec<u8>,
    req_head: Vec<u8>,
    rbuf: Vec<u8>,
    rpos: usize,
    msg: Vec<u8>,
    msg_opcode: u8,
    fragmented: bool,
    pub last: Vec<u8>,
    pub last_kind: i32,
    pub max_message: u64,
    pub connect_timeout_ms: u32,
    pub close_wait_ms: u32,
    insecure: bool,
    subprotocols: Vec<u8>,
    headers: Vec<u8>,
    ca_file: Vec<u8>,
    pub negotiated: Vec<u8>,
    pub compression: bool,
    compression_nct: bool,
    deflate_active: bool,
    send_reset: bool,
    deflate_bits: u8,
    deflater: Deflater,
    inflater: Inflater,
    cbuf: Vec<u8>,
    msg_compressed: bool,
    last_wire_in: usize,
    last_wire_out: usize,
    pub close_code: i32,
    close_reason: Vec<u8>,
    close_by_peer: bool,
    close_handshake_done: bool,
    close_sent: bool,
    err: Vec<u8>,
    pings_received: u32,
    pongs_sent: u32,
    frames_sent: u32,
}

/// A client, or a connection a server accepted: one object behind a lock, so its handle may be driven from any thread.
pub struct Client {
    core: Mutex<Core>,
}

impl Default for Core {
    fn default() -> Core {
        Core {
            tr: None,
            state: State::Idle,
            server_side: false,
            req_target: Vec::new(),
            req_head: Vec::new(),
            rbuf: Vec::new(),
            rpos: 0,
            msg: Vec::new(),
            msg_opcode: 0,
            fragmented: false,
            last: Vec::new(),
            last_kind: 0,
            max_message: DEFAULT_MAX_MESSAGE,
            connect_timeout_ms: 5000,
            close_wait_ms: 2000,
            insecure: false,
            subprotocols: Vec::new(),
            headers: Vec::new(),
            ca_file: Vec::new(),
            negotiated: Vec::new(),
            compression: false,
            compression_nct: false,
            deflate_active: false,
            send_reset: false,
            deflate_bits: 15,
            deflater: Deflater::default(),
            inflater: Inflater::default(),
            cbuf: Vec::new(),
            msg_compressed: false,
            last_wire_in: 0,
            last_wire_out: 0,
            close_code: 0,
            close_reason: Vec::new(),
            close_by_peer: false,
            close_handshake_done: false,
            close_sent: false,
            err: Vec::new(),
            pings_received: 0,
            pongs_sent: 0,
            frames_sent: 0,
        }
    }
}

impl Client {
    pub fn new(core: Core) -> Client {
        Client { core: Mutex::new(core) }
    }

    pub fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(t) = self.tr.take() {
            t.close();
        }
    }
}

impl Core {
    /// ws_tls.zig's connect: a client configuration (its generator seeded, the trust set: none when insecure, the CA
    /// file when one is set, else the system's), then the handshake on the connected socket within the connect
    /// timeout (a timeout of 0 allows 1 ms, as there), and the verification's result checked.
    fn tls_connect(&self, tr: Transport, host: &[u8]) -> Result<Transport, stz_tls::TlsError> {
        let sock = tr.into_plain().ok_or(stz_tls::TlsError::Setup)?;
        // a name that is not UTF-8 cannot be set (ws_tls.zig's Hostname)
        let host = std::str::from_utf8(host).map_err(|_| stz_tls::TlsError::Hostname)?;
        let mut b = stz_tls::Builder::client(b"softanza-ws")?;
        let v = if self.insecure {
            stz_tls::Verify::None
        } else if !self.ca_file.is_empty() {
            stz_tls::Verify::CaFile(&self.ca_file)
        } else {
            stz_tls::Verify::System
        };
        if let Err(e) = b.verify(v) {
            let _ = sock.shutdown(Shutdown::Both);
            return Err(e);
        }
        let deadline = Instant::now().checked_add(Duration::from_millis(u64::from(self.connect_timeout_ms.max(1))));
        let probe = sock.try_clone().ok();
        match b.done().connect(sock, host, deadline, &|| false) {
            Ok(t) => Ok(Transport::tls(t)),
            Err(e) => {
                if let Some(p) = probe {
                    let _ = p.shutdown(Shutdown::Both);
                }
                Err(e)
            }
        }
    }

    fn set_err(&mut self, msg: impl AsRef<str>) {
        self.err.clear();
        self.err.extend_from_slice(msg.as_ref().as_bytes());
    }

    fn clear_err(&mut self) {
        self.err.clear();
    }

    pub fn last_error(&self) -> &[u8] {
        &self.err
    }

    /// A connection a server accepted, on this socket, with the server's settings; the handshake is run next.
    pub fn accepted(s: TcpStream, max_message: u64, handshake_ms: u32, close_wait_ms: u32, compression: bool) -> Core {
        Core::accepted_on(Transport::new(s), max_message, handshake_ms, close_wait_ms, compression)
    }

    /// As `accepted`, on a transport already made (a wss server's TLS session).
    pub fn accepted_on(tr: Transport, max_message: u64, handshake_ms: u32, close_wait_ms: u32, compression: bool) -> Core {
        let mut c = Core::default();
        c.tr = Some(tr);
        c.max_message = max_message;
        c.connect_timeout_ms = handshake_ms;
        c.close_wait_ms = close_wait_ms;
        c.compression = compression;
        c
    }

    fn compact(&mut self) {
        if self.rpos == 0 {
            return;
        }
        self.rbuf.drain(..self.rpos);
        self.rpos = 0;
    }

    /// Reads more bytes into rbuf, at most `timeout_ms`.
    fn fill(&mut self, timeout_ms: i32) -> Result<(), ReadError> {
        let Some(tr) = self.tr.as_mut() else { return Err(ReadError::Failed) };
        let mut chunk = vec![0u8; CHUNK];
        let n = tr.read_some(&mut chunk, timeout_ms)?;
        self.rbuf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    // ---- connect and the handshake ----

    pub fn connect(&mut self, url: &[u8]) -> bool {
        self.clear_err();
        if self.state != State::Idle && self.state != State::Closed {
            self.set_err("already open");
            return false;
        }
        let u = match parse_url(url) {
            Ok(u) => u,
            Err(UrlError::BadScheme) => {
                let shown = match util::find(url, b"://") {
                    Some(sep) if sep > 0 && sep <= 32 => String::from_utf8_lossy(&url[..sep]).to_ascii_lowercase(),
                    _ => String::from("none"),
                };
                self.set_err(format!("Bad WebSocket scheme: {shown} (use ws:// or wss://)"));
                return false;
            }
            Err(UrlError::NoHost) => {
                let s = if url.len() >= 4 && url[..3].eq_ignore_ascii_case(b"wss") { "wss" } else { "ws" };
                self.set_err(format!("Bad WebSocket address: no host after {s}://"));
                return false;
            }
            Err(UrlError::BadPort) => {
                self.set_err("Bad WebSocket address: the port is not a number");
                return false;
            }
        };
        let Ok(addr) = crate::dns::lookup(&u.host, u.port) else {
            self.set_err("connect failed: dns resolution failed");
            return false;
        };
        let tr = match Transport::connect(addr, self.connect_timeout_ms) {
            Ok(t) => t,
            Err(kind) => {
                match kind {
                    "timeout" => {
                        let ms = self.connect_timeout_ms;
                        self.set_err(format!("connect timed out after {ms} ms"));
                    }
                    "refused" => self.set_err("connect failed: ConnectionRefused"),
                    _ => self.set_err("connect failed"),
                }
                return false;
            }
        };
        let tr = if u.secure {
            match self.tls_connect(tr, &u.host) {
                Ok(t) => t,
                Err(e) => {
                    self.set_err(format!("tls: {}", e.describe()));
                    return false;
                }
            }
        } else {
            tr
        };
        self.tr = Some(tr);
        self.rbuf.clear();
        self.rpos = 0;
        self.msg.clear();
        self.fragmented = false;
        self.negotiated.clear();
        self.close_code = 0;
        self.close_reason.clear();
        self.close_by_peer = false;
        self.close_handshake_done = false;
        self.close_sent = false;
        self.pings_received = 0;
        self.pongs_sent = 0;
        self.frames_sent = 0;
        self.deflate_active = false;
        self.send_reset = false;
        self.last_wire_in = 0;
        self.last_wire_out = 0;
        if !self.handshake(&u) {
            if let Some(t) = self.tr.take() {
                t.close();
            }
            self.state = State::Closed;
            return false;
        }
        self.state = State::Open;
        true
    }

    fn handshake(&mut self, u: &Url) -> bool {
        let mut raw = [0u8; 16];
        util::random(&mut raw);
        let key = util::base64(&raw);
        let expect = accept_key(key.as_bytes());
        let mut req = b"GET ".to_vec();
        if u.target.first() != Some(&b'/') {
            req.push(b'/');
        }
        req.extend_from_slice(&u.target);
        req.extend_from_slice(b" HTTP/1.1\r\nHost: ");
        req.extend_from_slice(&u.host);
        let default_port = if u.secure { 443 } else { 80 };
        if u.port != default_port {
            req.extend_from_slice(format!(":{}", u.port).as_bytes());
        }
        req.extend_from_slice(
            format!("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n")
                .as_bytes(),
        );
        if !self.subprotocols.is_empty() {
            req.extend_from_slice(b"Sec-WebSocket-Protocol: ");
            req.extend_from_slice(&self.subprotocols);
            req.extend_from_slice(b"\r\n");
        }
        if self.compression {
            // client_max_window_bits is NOT offered: without it the server may not limit our window, so ours is 15
            let nct = if self.compression_nct { "; client_no_context_takeover; server_no_context_takeover" } else { "" };
            req.extend_from_slice(format!("Sec-WebSocket-Extensions: permessage-deflate{nct}\r\n").as_bytes());
        }
        for raw_line in self.headers.split(|&c| c == b'\n') {
            let line = raw_line.iter().position(|c| !b" \t\r".contains(c)).map_or(&raw_line[..0], |s| {
                let e = raw_line.iter().rposition(|c| !b" \t\r".contains(c)).map_or(s, |e| e + 1);
                &raw_line[s..e]
            });
            if line.is_empty() {
                continue;
            }
            req.extend_from_slice(line);
            req.extend_from_slice(b"\r\n");
        }
        req.extend_from_slice(b"\r\n");
        let sent = self.tr.as_mut().is_some_and(|t| t.write_all(&req).is_ok());
        if !sent {
            self.set_err("handshake: send failed");
            return false;
        }
        let Some(head_end) = self.read_head() else { return false };
        let head = self.rbuf[..head_end].to_vec();
        let eol = util::find(&head, b"\r\n").unwrap_or(0);
        let status_line = &head[..eol];
        if status_line.len() < 12 || !status_line.starts_with(b"HTTP/1.1 ") {
            self.set_err("handshake: not an HTTP/1.1 response");
            return false;
        }
        let status = util::parse_u16(&status_line[9..12]).unwrap_or(0);
        if status != 101 {
            self.set_err(format!("handshake: status {status} not 101"));
            return false;
        }
        let Some(upgrade) = header_value(&head, b"Upgrade") else {
            self.set_err("handshake: no Upgrade header");
            return false;
        };
        if !upgrade.eq_ignore_ascii_case(b"websocket") {
            self.set_err("handshake: Upgrade is not websocket");
            return false;
        }
        let Some(conn) = header_value(&head, b"Connection") else {
            self.set_err("handshake: no Connection header");
            return false;
        };
        if !has_token(conn, b"upgrade") {
            self.set_err("handshake: Connection lacks upgrade");
            return false;
        }
        let Some(accept) = header_value(&head, b"Sec-WebSocket-Accept") else {
            self.set_err("handshake: Sec-WebSocket-Accept missing");
            return false;
        };
        if accept != expect.as_bytes() {
            self.set_err("handshake: Sec-WebSocket-Accept mismatch");
            return false;
        }
        if let Some(ext) = header_value(&head, b"Sec-WebSocket-Extensions") {
            if !ext.is_empty() {
                let ext_s = String::from_utf8_lossy(ext).into_owned();
                if !self.compression {
                    self.set_err(format!("handshake: extension not negotiated: {ext_s}"));
                    return false;
                }
                let Some(p) = deflate::parse_offer(&ext_s) else {
                    self.set_err(format!("handshake: extension refused: {ext_s}"));
                    return false;
                };
                if p.client_bits_present {
                    self.set_err("handshake: server answered client_max_window_bits, which was not offered");
                    return false;
                }
                if p.server_bits != 0 && p.server_bits < 8 {
                    self.set_err("handshake: server_max_window_bits out of range");
                    return false;
                }
                self.deflate_active = true;
                self.send_reset = p.client_nct || self.compression_nct;
                self.deflate_bits = 15;
            }
        }
        if let Some(proto) = header_value(&head, b"Sec-WebSocket-Protocol") {
            if !proto.is_empty() {
                if !has_token(&self.subprotocols, proto) {
                    let p = String::from_utf8_lossy(proto).into_owned();
                    self.set_err(format!("handshake: subprotocol not offered: {p}"));
                    return false;
                }
                self.negotiated = proto.to_vec();
            }
        }
        // whatever followed the head is the first frame's bytes
        self.rpos = head_end;
        self.compact();
        true
    }

    /// Reads until the blank line that ends an HTTP head, within the handshake timeout and 16 KiB; the head's length.
    fn read_head(&mut self) -> Option<usize> {
        let ms = self.connect_timeout_ms;
        let deadline = now_ms() + i64::from(ms);
        loop {
            if let Some(he) = util::find(&self.rbuf, b"\r\n\r\n") {
                return Some(he + 4);
            }
            if self.rbuf.len() >= MAX_HANDSHAKE {
                self.set_err(format!("handshake: head over {MAX_HANDSHAKE} bytes"));
                return None;
            }
            let left = deadline - now_ms();
            if left <= 0 {
                self.set_err(format!("handshake: timed out after {ms} ms"));
                return None;
            }
            match self.fill(ms_i32(left)) {
                Ok(()) => {}
                Err(ReadError::Timeout) => {
                    self.set_err(format!("handshake: timed out after {ms} ms"));
                    return None;
                }
                Err(ReadError::Closed) => {
                    self.set_err("handshake: the peer closed before finishing");
                    return None;
                }
                Err(ReadError::Failed) => {
                    self.set_err("handshake: read failed");
                    return None;
                }
            }
        }
    }

    fn refuse(&mut self, status: &str, extra: &str, what: &str) -> bool {
        let resp = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n{extra}\r\n");
        if let Some(t) = self.tr.as_mut() {
            let _ = t.write_all(resp.as_bytes());
        }
        self.set_err(what);
        false
    }

    /// SERVER SIDE: reads the client's opening handshake and answers it. `supported` lists the subprotocols this
    /// server speaks; `origins` the Origin values it allows (empty: any; a request with no Origin is allowed).
    pub fn accept_handshake(&mut self, supported: &[u8], origins: &[u8]) -> bool {
        self.clear_err();
        self.server_side = true;
        if self.tr.is_none() {
            return false;
        }
        let Some(head_end) = self.read_head() else { return false };
        let head = self.rbuf[..head_end].to_vec();
        let eol = util::find(&head, b"\r\n").unwrap_or(0);
        let line = &head[..eol];
        if !line.starts_with(b"GET ") || !line.ends_with(b" HTTP/1.1") || line.len() < 14 {
            return self.refuse("400 Bad Request", "", "handshake: not a GET ... HTTP/1.1 request");
        }
        let target = line[4..line.len() - 9].to_vec();
        if !header_value(&head, b"Upgrade").unwrap_or(b"").eq_ignore_ascii_case(b"websocket") {
            return self.refuse("400 Bad Request", "", "handshake: no Upgrade: websocket");
        }
        if !has_token(header_value(&head, b"Connection").unwrap_or(b""), b"upgrade") {
            return self.refuse("400 Bad Request", "", "handshake: Connection lacks upgrade");
        }
        if header_value(&head, b"Sec-WebSocket-Version").unwrap_or(b"") != b"13" {
            return self.refuse("426 Upgrade Required", "Sec-WebSocket-Version: 13\r\n", "handshake: version is not 13");
        }
        let key = header_value(&head, b"Sec-WebSocket-Key").unwrap_or(b"").to_vec();
        let decoded_ok = key.len() == 24 && util::base64_decode(&key).is_some_and(|d| d.len() == 16);
        if !decoded_ok {
            return self.refuse("400 Bad Request", "", "handshake: Sec-WebSocket-Key is not 16 bytes in base64");
        }
        if !origins.is_empty() {
            if let Some(o) = header_value(&head, b"Origin") {
                if !has_token(origins, o) {
                    return self.refuse("403 Forbidden", "", "handshake: Origin not allowed");
                }
            }
        }
        let mut chosen: Vec<u8> = Vec::new();
        if let Some(offered) = header_value(&head, b"Sec-WebSocket-Protocol") {
            for t in offered.split(|&c| c == b',') {
                let name = util::trim_ws(t);
                if !name.is_empty() && has_token(supported, name) {
                    chosen = name.to_vec();
                    break;
                }
            }
        }
        let mut ext_params = None;
        if self.compression {
            if let Some(offers) = header_value(&head, b"Sec-WebSocket-Extensions") {
                for offer in offers.split(|&c| c == b',') {
                    let Some(p) = deflate::parse_offer(&String::from_utf8_lossy(util::trim_ws(offer))) else { continue };
                    // zlib's raw deflater cannot use an 8-bit window
                    if p.server_bits != 0 && p.server_bits < 9 {
                        continue;
                    }
                    ext_params = Some(p);
                    break;
                }
            }
        }
        let accept = accept_key(&key);
        let mut resp =
            format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n")
                .into_bytes();
        if !chosen.is_empty() {
            resp.extend_from_slice(b"Sec-WebSocket-Protocol: ");
            resp.extend_from_slice(&chosen);
            resp.extend_from_slice(b"\r\n");
        }
        if let Some(p) = ext_params {
            resp.extend_from_slice(b"Sec-WebSocket-Extensions: permessage-deflate");
            if p.server_nct {
                resp.extend_from_slice(b"; server_no_context_takeover");
            }
            if p.client_nct {
                resp.extend_from_slice(b"; client_no_context_takeover");
            }
            if p.server_bits != 0 {
                resp.extend_from_slice(format!("; server_max_window_bits={}", p.server_bits).as_bytes());
            }
            resp.extend_from_slice(b"\r\n");
        }
        resp.extend_from_slice(b"\r\n");
        let sent = self.tr.as_mut().is_some_and(|t| t.write_all(&resp).is_ok());
        if !sent {
            self.set_err("handshake: send failed");
            return false;
        }
        self.req_target = target;
        self.req_head = head;
        self.negotiated = chosen;
        self.deflate_active = ext_params.is_some();
        if let Some(p) = ext_params {
            self.send_reset = p.server_nct;
            self.deflate_bits = if p.server_bits != 0 { p.server_bits } else { 15 };
        }
        self.rpos = head_end;
        self.compact();
        self.state = State::Open;
        true
    }

    // ---- sending ----

    /// A frame stopped part way: what follows on the wire would be read as its rest, so nothing follows.
    fn cut(&mut self) {
        if let Some(t) = self.tr.take() {
            t.close();
        }
    }

    /// Whether a message can still go through: a send cut part way took the transport, before recv has said so.
    fn open(&self) -> bool {
        self.state == State::Open && self.tr.is_some()
    }

    fn send_frame(&mut self, fin: bool, rsv1: bool, opcode: u8, payload: &[u8]) -> bool {
        let masked = !self.server_side;
        let mut mask = [0u8; 4];
        if masked {
            util::random(&mut mask);
        }
        let hdr = write_header(fin, rsv1, opcode, masked, u64::try_from(payload.len()).unwrap_or(u64::MAX), mask);
        let Some(tr) = self.tr.as_mut() else { return false };
        if tr.write_all(&hdr).is_err() {
            self.cut();
            self.set_err("send failed");
            return false;
        }
        // mask and write in chunks: no allocation the size of the payload
        let mut off = 0;
        while off < payload.len() {
            let n = CHUNK.min(payload.len() - off);
            let mut chunk = payload[off..off + n].to_vec();
            if masked {
                apply_mask(&mut chunk, mask, off);
            }
            let ok = self.tr.as_mut().is_some_and(|t| t.write_all(&chunk).is_ok());
            if !ok {
                self.cut();
                self.set_err("send failed");
                return false;
            }
            off += n;
        }
        self.frames_sent = self.frames_sent.wrapping_add(1);
        true
    }

    /// Sends a text (1) or binary (2) message in one frame.
    pub fn send(&mut self, opcode: u8, payload: &[u8]) -> bool {
        self.clear_err();
        if self.state != State::Open {
            self.set_err("not open");
            return false;
        }
        if opcode != OP_TEXT && opcode != OP_BINARY {
            self.set_err("send: opcode must be 1 (text) or 2 (binary)");
            return false;
        }
        if opcode == OP_TEXT && std::str::from_utf8(payload).is_err() {
            self.set_err("send: text is not valid UTF-8 (send it as binary)");
            return false;
        }
        self.send_data(opcode, payload, 1)
    }

    /// One data message, compressed when the extension is on and it is worth it, in `parts` frames.
    fn send_data(&mut self, opcode: u8, payload: &[u8], parts: usize) -> bool {
        let mut rsv1 = false;
        let compressed;
        let body: &[u8] = if self.deflate_active && payload.len() >= COMPRESS_MIN {
            if !self.deflater.ready() && !self.deflater.init(self.deflate_bits) {
                self.set_err("send: compression could not start");
                return false;
            }
            if self.send_reset {
                self.deflater.reset();
            }
            let mut out = std::mem::take(&mut self.cbuf);
            if !self.deflater.compress(payload, &mut out) {
                self.cbuf = out;
                self.set_err("send: compression failed");
                return false;
            }
            compressed = out;
            rsv1 = true;
            &compressed
        } else {
            payload
        };
        self.last_wire_out = body.len();
        let ok = if parts <= 1 || body.len() < parts {
            self.send_frame(true, rsv1, opcode, body)
        } else {
            let each = body.len() / parts;
            let mut off = 0;
            let mut ok = true;
            for i in 0..parts {
                let last = i == parts - 1;
                let end = if last { body.len() } else { off + each };
                let op = if i == 0 { opcode } else { OP_CONT };
                if !self.send_frame(last, rsv1 && i == 0, op, &body[off..end]) {
                    ok = false;
                    break;
                }
                off = end;
            }
            ok
        };
        ok
    }

    /// Sends a message as `parts` fragments (0 or 1: one frame).
    pub fn send_fragmented(&mut self, opcode: u8, payload: &[u8], parts: usize) -> bool {
        self.clear_err();
        if self.state != State::Open {
            self.set_err("not open");
            return false;
        }
        self.send_data(opcode, payload, parts)
    }

    pub fn ping(&mut self, payload: &[u8]) -> bool {
        self.clear_err();
        if self.state != State::Open {
            self.set_err("not open");
            return false;
        }
        if payload.len() > 125 {
            self.set_err("ping: payload over 125 bytes");
            return false;
        }
        self.send_frame(true, false, OP_PING, payload)
    }

    // ---- receiving ----

    /// Closes on a protocol failure: a close frame with `code`, the reason as the last error, the transport torn down.
    fn fail(&mut self, code: u16, what: String) -> i32 {
        self.set_err(&what);
        let r = if what.len() <= 125 { what.clone() } else { String::from("protocol error") };
        if self.tr.is_some() && !self.close_sent && self.state == State::Open {
            let mut body = code.to_be_bytes().to_vec();
            let rl = r.len().min(123);
            body.extend_from_slice(&r.as_bytes()[..rl]);
            // what sat in the buffer was the violation itself: drop it, then wait for the answer
            self.rbuf.clear();
            self.rpos = 0;
            if self.send_frame(true, false, OP_CLOSE, &body) {
                let wait = self.close_wait_ms.min(1000);
                self.drain_for_close(wait);
            }
            self.close_sent = true;
            self.set_err(&what);
        }
        self.close_code = i32::from(code);
        self.close_reason = r.into_bytes();
        self.close_by_peer = false;
        self.teardown();
        -1
    }

    fn deliver_compressed(&mut self, input: &[u8], opcode: u8) -> i32 {
        self.last_wire_in = input.len();
        let mut out = std::mem::take(&mut self.last);
        let r = self.inflater.run(input, &mut out, self.max_message);
        self.last = out;
        match r {
            InflateResult::Ok => {}
            InflateResult::TooLarge => {
                let m = self.max_message;
                return self.fail(1009, format!("protocol: message over max {m} bytes after decompression (1009)"));
            }
            InflateResult::Bad => return self.fail(1007, String::from("protocol: bad compressed data (1007)")),
            InflateResult::Oom => return self.fail(1011, String::from("out of memory")),
        }
        if opcode == OP_TEXT && std::str::from_utf8(&self.last).is_err() {
            return self.fail(1007, String::from("protocol: invalid UTF-8 in text (1007)"));
        }
        self.last_kind = i32::from(opcode);
        self.last_kind
    }

    /// After our close frame: waits at most `ms` for the peer's close, skipping anything else.
    fn drain_for_close(&mut self, ms: u32) {
        let deadline = now_ms() + i64::from(ms);
        loop {
            let avail = &self.rbuf[self.rpos..];
            let hdr = match parse_header(avail, self.server_side, self.max_message, self.deflate_active) {
                Ok(h) => h,
                Err(ParseError::Incomplete) => {
                    let left = deadline - now_ms();
                    if left <= 0 {
                        return;
                    }
                    self.compact();
                    if self.fill(ms_i32(left)).is_err() {
                        return;
                    }
                    continue;
                }
                Err(_) => return,
            };
            let need = hdr.header_len + usize::try_from(hdr.len).unwrap_or(usize::MAX);
            if avail.len() < need {
                let left = deadline - now_ms();
                if left <= 0 {
                    return;
                }
                self.compact();
                if self.fill(ms_i32(left)).is_err() {
                    return;
                }
                continue;
            }
            self.rpos += need;
            if hdr.opcode == OP_CLOSE {
                self.close_handshake_done = true;
                return;
            }
        }
    }

    fn teardown(&mut self) {
        if let Some(t) = self.tr.take() {
            t.close();
        }
        self.state = State::Closed;
        self.fragmented = false;
        self.msg = Vec::new();
        self.rbuf = Vec::new();
        self.rpos = 0;
    }

    /// Waits for the next message: 0 nothing within `timeout_ms` (0: poll once, -1: for ever), 1 text, 2 binary, 3 pong,
    /// 4 the peer closed (handshake answered), -1 failed (closed).
    pub fn recv(&mut self, timeout_ms: i32) -> i32 {
        self.clear_err();
        if self.state != State::Open && self.state != State::Closing {
            self.set_err("not open");
            return -1;
        }
        let start = now_ms();
        let hold = i64::from(timeout_ms).max(MOST_HOLD_MS);
        loop {
            // a peer that never stops sending has its turn too; what came is kept for the next call
            if timeout_ms >= 0 && now_ms() - start > hold {
                return 0;
            }
            let avail_len = self.rbuf.len() - self.rpos;
            let parsed = parse_header(&self.rbuf[self.rpos..], self.server_side, self.max_message, self.deflate_active);
            let hdr = match parsed {
                Ok(h) => h,
                Err(ParseError::Incomplete) => {
                    let mut wait = timeout_ms;
                    if timeout_ms > 0 {
                        let spent = now_ms() - start;
                        if spent >= i64::from(timeout_ms) {
                            return 0;
                        }
                        wait = ms_i32(i64::from(timeout_ms) - spent);
                    }
                    self.compact();
                    if self.tr.is_none() {
                        return self.fail(1006, String::from("connection lost"));
                    }
                    match self.fill(wait) {
                        Ok(()) => continue,
                        Err(ReadError::Timeout) => return 0,
                        Err(ReadError::Closed) => {
                            if !self.rbuf.is_empty() || self.fragmented {
                                return self.fail(1006, String::from("connection closed mid-frame"));
                            }
                            if self.state == State::Closing {
                                // we sent close; the peer just dropped the socket
                                self.teardown();
                                return 4;
                            }
                            return self.fail(1006, String::from("connection closed without a close frame"));
                        }
                        Err(ReadError::Failed) => return self.fail(1006, String::from("read failed")),
                    }
                }
                Err(ParseError::ReservedBits) => return self.fail(1002, String::from("protocol: reserved bits set")),
                Err(ParseError::BadOpcode) => {
                    let op = self.rbuf[self.rpos] & 0x0F;
                    return self.fail(1002, format!("protocol: bad opcode {op}"));
                }
                Err(ParseError::ControlTooLong) => {
                    return self.fail(1002, String::from("protocol: control frame over 125 bytes"));
                }
                Err(ParseError::FragmentedControl) => {
                    return self.fail(1002, String::from("protocol: fragmented control frame"));
                }
                Err(ParseError::BadLength) => return self.fail(1002, String::from("protocol: bad length encoding")),
                Err(ParseError::TooLarge) => {
                    let m = self.max_message;
                    return self.fail(1009, format!("protocol: frame over max {m} bytes (1009)"));
                }
                Err(ParseError::MaskedFromServer) => return self.fail(1002, String::from("protocol: masked server frame")),
                Err(ParseError::UnmaskedFromClient) => {
                    return self.fail(1002, String::from("protocol: unmasked client frame"));
                }
            };
            // the whole payload must be in the buffer (its length is checked against the maximum, so growing is safe)
            let plen = usize::try_from(hdr.len).unwrap_or(usize::MAX);
            let need = hdr.header_len.saturating_add(plen);
            if avail_len < need {
                if self.fragmented
                    && hdr.opcode == OP_CONT
                    && u64::try_from(self.msg.len()).unwrap_or(u64::MAX).saturating_add(hdr.len) > self.max_message
                {
                    let m = self.max_message;
                    return self.fail(1009, format!("protocol: message over max {m} bytes (1009)"));
                }
                let mut wait = timeout_ms;
                if timeout_ms > 0 {
                    let spent = now_ms() - start;
                    if spent >= i64::from(timeout_ms) {
                        return 0;
                    }
                    wait = ms_i32(i64::from(timeout_ms) - spent);
                }
                self.compact();
                if self.tr.is_none() {
                    return self.fail(1006, String::from("connection lost"));
                }
                match self.fill(wait) {
                    Ok(()) => continue,
                    Err(ReadError::Timeout) => return 0,
                    Err(ReadError::Closed) => return self.fail(1006, String::from("connection closed mid-frame")),
                    Err(ReadError::Failed) => return self.fail(1006, String::from("read failed")),
                }
            }
            let mut payload = self.rbuf[self.rpos + hdr.header_len..self.rpos + need].to_vec();
            self.rpos += need;
            if hdr.masked {
                apply_mask(&mut payload, hdr.mask, 0);
            }
            match hdr.opcode {
                OP_PING => {
                    self.pings_received = self.pings_received.wrapping_add(1);
                    if self.state == State::Open && self.send_frame(true, false, OP_PONG, &payload) {
                        self.pongs_sent = self.pongs_sent.wrapping_add(1);
                    }
                    continue;
                }
                OP_PONG => {
                    self.last = payload;
                    self.last_kind = 3;
                    return 3;
                }
                OP_CLOSE => {
                    let mut code: u16 = 1005;
                    let mut reason: Vec<u8> = Vec::new();
                    if payload.len() == 1 {
                        return self.fail(1002, String::from("protocol: close frame with a 1-byte body"));
                    }
                    if payload.len() >= 2 {
                        code = u16::from_be_bytes([payload[0], payload[1]]);
                        reason = payload[2..].to_vec();
                        if !valid_close_code(code) {
                            return self.fail(1002, format!("protocol: bad close code {code}"));
                        }
                        if std::str::from_utf8(&reason).is_err() {
                            return self.fail(1007, String::from("protocol: close reason is not UTF-8 (1007)"));
                        }
                    }
                    if self.state == State::Open || payload.len() >= 2 {
                        self.close_code = i32::from(code);
                    }
                    if self.state == State::Open || !reason.is_empty() {
                        self.close_reason = reason.clone();
                    }
                    self.close_by_peer = self.state == State::Open;
                    self.close_handshake_done = true;
                    if !self.close_sent {
                        // answer with the same code (or none when none was sent)
                        let body = code.to_be_bytes();
                        let answer: &[u8] = if payload.len() >= 2 { &body } else { &[] };
                        let _ = self.send_frame(true, false, OP_CLOSE, answer);
                        self.close_sent = true;
                    }
                    self.last = reason;
                    self.last_kind = 4;
                    self.teardown();
                    return 4;
                }
                OP_TEXT | OP_BINARY => {
                    if self.fragmented {
                        return self.fail(1002, String::from("protocol: new message while fragmented"));
                    }
                    if hdr.fin {
                        if hdr.rsv1 {
                            return self.deliver_compressed(&payload, hdr.opcode);
                        }
                        if hdr.opcode == OP_TEXT && std::str::from_utf8(&payload).is_err() {
                            return self.fail(1007, String::from("protocol: invalid UTF-8 in text (1007)"));
                        }
                        self.last_wire_in = payload.len();
                        self.last = payload;
                        self.last_kind = i32::from(hdr.opcode);
                        return self.last_kind;
                    }
                    self.fragmented = true;
                    self.msg_compressed = hdr.rsv1;
                    self.msg_opcode = hdr.opcode;
                    self.msg = payload;
                    continue;
                }
                OP_CONT => {
                    if !self.fragmented {
                        return self.fail(1002, String::from("protocol: continuation without a start"));
                    }
                    if u64::try_from(self.msg.len() + payload.len()).unwrap_or(u64::MAX) > self.max_message {
                        let m = self.max_message;
                        return self.fail(1009, format!("protocol: message over max {m} bytes (1009)"));
                    }
                    self.msg.extend_from_slice(&payload);
                    if !hdr.fin {
                        continue;
                    }
                    self.fragmented = false;
                    let whole = std::mem::take(&mut self.msg);
                    if self.msg_compressed {
                        return self.deliver_compressed(&whole, self.msg_opcode);
                    }
                    self.last_wire_in = whole.len();
                    if self.msg_opcode == OP_TEXT && std::str::from_utf8(&whole).is_err() {
                        return self.fail(1007, String::from("protocol: invalid UTF-8 in text (1007)"));
                    }
                    self.last = whole;
                    self.last_kind = i32::from(self.msg_opcode);
                    return self.last_kind;
                }
                _ => return self.fail(1002, String::from("protocol: bad opcode")),
            }
        }
    }

    // ---- closing ----

    /// Starts the close handshake, waits up to close_wait_ms for the peer's close, then closes the socket. Does
    /// nothing on a client that is not open. True when the peer answered.
    pub fn close(&mut self, code: u16, reason: &[u8]) -> bool {
        if self.state != State::Open {
            return false;
        }
        self.clear_err();
        let rl = reason.len().min(123);
        let mut body = code.to_be_bytes().to_vec();
        body.extend_from_slice(&reason[..rl]);
        self.close_code = i32::from(code);
        self.close_reason = reason[..rl].to_vec();
        self.close_by_peer = false;
        if self.send_frame(true, false, OP_CLOSE, &body) {
            self.close_sent = true;
            self.state = State::Closing;
            let deadline = now_ms() + i64::from(self.close_wait_ms);
            while self.state == State::Closing {
                let left = deadline - now_ms();
                if left <= 0 {
                    break;
                }
                let k = self.recv(ms_i32(left));
                if k == 4 || k == -1 || k == 0 {
                    break;
                }
                // data frames that were in flight are dropped
            }
        }
        if self.state != State::Closed {
            self.teardown();
        }
        self.close_handshake_done
    }
}

// ---- the functions the library registers on a client -------------------------------------------------------------------------

pub fn new_client() -> Client {
    Client::new(Core::default())
}

/// The object is dropped (its socket closed) when the released handle's value is dropped.
pub fn free(c: Option<Client>) {
    drop(c);
}

fn with<T>(c: Option<&Client>, none: T, f: impl FnOnce(&mut Core) -> T) -> T {
    match c {
        Some(c) => f(&mut c.lock()),
        None => none,
    }
}

pub fn set_max_message(c: Option<&Client>, max: u64) {
    with(c, (), |k| k.max_message = if max == 0 { DEFAULT_MAX_MESSAGE } else { max });
}

pub fn set_connect_timeout(c: Option<&Client>, ms: u32) {
    with(c, (), |k| k.connect_timeout_ms = ms);
}

pub fn set_close_wait(c: Option<&Client>, ms: u32) {
    with(c, (), |k| k.close_wait_ms = ms);
}

pub fn set_subprotocols(c: Option<&Client>, v: &[u8]) {
    with(c, (), |k| k.subprotocols = v.to_vec());
}

pub fn set_headers(c: Option<&Client>, v: &[u8]) {
    with(c, (), |k| k.headers = v.to_vec());
}

/// The CA file a wss connection checks its server against (empty: the system's trust store).
pub fn set_ca_file(c: Option<&Client>, v: &[u8]) {
    with(c, (), |k| k.ca_file = v.to_vec());
}

/// Turns a wss connection's verification off: the opt-out a caller must name.
pub fn set_insecure(c: Option<&Client>, on: i32) {
    with(c, (), |k| k.insecure = on != 0);
}

/// 0 off, 1 offer and accept permessage-deflate, 2 also offer both no_context_takeover parameters.
pub fn set_compression(c: Option<&Client>, mode: i32) {
    with(c, (), |k| {
        k.compression = mode >= 1;
        k.compression_nct = mode >= 2;
    });
}

pub fn compression_active(c: Option<&Client>) -> i32 {
    with(c, 0, |k| i32::from(k.deflate_active))
}

pub fn last_wire_in(c: Option<&Client>) -> usize {
    with(c, 0, |k| k.last_wire_in)
}

pub fn last_wire_out(c: Option<&Client>) -> usize {
    with(c, 0, |k| k.last_wire_out)
}

pub fn connect(c: Option<&Client>, url: &[u8]) -> i32 {
    with(c, 0, |k| i32::from(k.connect(url)))
}

/// The bridge clamps the opcode to 15, as ring_bridge_ws.zig does for a number in range.
pub fn send(c: Option<&Client>, opcode: u32, data: &[u8]) -> i32 {
    let op = u8::try_from(opcode.min(15)).unwrap_or(15);
    with(c, 0, |k| i32::from(k.send(op, data)))
}

pub fn send_fragmented(c: Option<&Client>, opcode: u32, data: &[u8], parts: u32) -> i32 {
    let op = u8::try_from(opcode.min(15)).unwrap_or(15);
    let parts = usize::try_from(parts).unwrap_or(usize::MAX);
    with(c, 0, |k| i32::from(k.send_fragmented(op, data, parts)))
}

pub fn ping(c: Option<&Client>, data: &[u8]) -> i32 {
    with(c, 0, |k| i32::from(k.ping(data)))
}

pub fn recv(c: Option<&Client>, timeout_ms: i32) -> i32 {
    with(c, -1, |k| k.recv(timeout_ms))
}

pub fn last_payload(c: Option<&Client>) -> Vec<u8> {
    with(c, Vec::new(), |k| k.last.clone())
}

pub fn last_kind(c: Option<&Client>) -> i32 {
    with(c, 0, |k| k.last_kind)
}

pub fn close(c: Option<&Client>, code: u16, reason: &[u8]) -> i32 {
    with(c, 0, |k| i32::from(k.close(code, reason)))
}

pub fn is_open(c: Option<&Client>) -> i32 {
    with(c, 0, |k| i32::from(k.open()))
}

pub fn close_code(c: Option<&Client>) -> i32 {
    with(c, 0, |k| k.close_code)
}

pub fn close_reason(c: Option<&Client>) -> Vec<u8> {
    with(c, Vec::new(), |k| k.close_reason.clone())
}

pub fn close_by_peer(c: Option<&Client>) -> i32 {
    with(c, 0, |k| i32::from(k.close_by_peer))
}

pub fn close_handshake_done(c: Option<&Client>) -> i32 {
    with(c, 0, |k| i32::from(k.close_handshake_done))
}

pub fn subprotocol(c: Option<&Client>) -> Vec<u8> {
    with(c, Vec::new(), |k| k.negotiated.clone())
}

pub fn last_error(c: Option<&Client>) -> Vec<u8> {
    with(c, Vec::new(), |k| k.last_error().to_vec())
}

pub fn pings_received(c: Option<&Client>) -> u32 {
    with(c, 0, |k| k.pings_received)
}

pub fn pongs_sent(c: Option<&Client>) -> u32 {
    with(c, 0, |k| k.pongs_sent)
}

pub fn frames_sent(c: Option<&Client>) -> u32 {
    with(c, 0, |k| k.frames_sent)
}

pub fn request_target(c: Option<&Client>) -> Vec<u8> {
    with(c, Vec::new(), |k| k.req_target.clone())
}

/// The value of a header of the opening request a server received; empty when it had none.
pub fn request_header(c: Option<&Client>, name: &[u8]) -> Vec<u8> {
    with(c, Vec::new(), |k| header_value(&k.req_head, name).map(<[u8]>::to_vec).unwrap_or_default())
}

pub fn is_server_side(c: Option<&Client>) -> i32 {
    with(c, 0, |k| i32::from(k.server_side))
}

/// 1 when two byte strings are the same length and every byte agrees.
pub fn bytes_equal(a: &[u8], b: &[u8]) -> i32 {
    i32::from(a == b)
}

/// A deterministic byte pattern that covers every value 0..255 (test support): ws.zig's ws_pattern.
pub fn pattern(len: usize, seed: u32) -> Vec<u8> {
    let mut x: u32 = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push(x.to_be_bytes()[0]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{OP_BINARY, OP_TEXT, ParseError, apply_mask, parse_header, pattern, write_header};
    use std::time::{Duration, Instant};

    #[test]
    fn rfc_6455_frames() {
        let mut f = write_header(true, false, OP_TEXT, false, 5, [0; 4]);
        f.extend_from_slice(b"Hello");
        assert_eq!(f, [0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f]);
        let mut m = write_header(true, false, OP_TEXT, true, 5, [0x37, 0xfa, 0x21, 0x3d]);
        let mut p = b"Hello".to_vec();
        apply_mask(&mut p, [0x37, 0xfa, 0x21, 0x3d], 0);
        m.extend_from_slice(&p);
        assert_eq!(m, [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]);
        assert_eq!(parse_header(&m, false, 100, false).unwrap_err(), ParseError::MaskedFromServer);
        assert_eq!(write_header(true, false, OP_BINARY, false, 256, [0; 4]), [0x82, 0x7E, 0x01, 0x00]);
        assert_eq!(write_header(true, false, OP_BINARY, false, 65536, [0; 4]), [0x82, 0x7F, 0, 0, 0, 0, 0, 1, 0, 0]);
        assert_eq!(parse_header(&[0x82, 0x7F, 0, 0, 0, 1, 0, 0, 0, 0], false, 1 << 24, false).unwrap_err(), ParseError::TooLarge);
        assert_eq!(parse_header(&[0x82, 0x7E, 0x00, 0x05], false, 1 << 24, false).unwrap_err(), ParseError::BadLength);
        assert_eq!(pattern(8, 1), [66, 70, 116, 30, 43, 218, 145, 221]);
    }

    // ---- a peer that never lets go (RADAR-READBOUND-01) ----

    /// A server-side connection whose client sends `frame` without end, and reads the answers or never does.
    /// The longest a recv(`wait`) kept its caller, over four seconds or until the connection ended.
    fn held_by(frame: &'static [u8], times: usize, reads: bool, wait: i32) -> (i32, Duration) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        let h = std::thread::spawn(move || {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.set_write_timeout(Some(Duration::from_millis(100))).unwrap();
            if reads {
                let mut back = s.try_clone().unwrap();
                std::thread::spawn(move || while back.read(&mut [0u8; 65536]).is_ok_and(|n| n > 0) {});
            }
            let piece = frame.repeat(times);
            let mut whole = true;
            let t = Instant::now();
            // a write cut short leaves half a frame: from then on it only keeps the connection open
            while !halt.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(12) {
                whole = whole && s.write_all(&piece).is_ok();
                if !whole {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let (s, _) = l.accept().unwrap();
        let mut c = super::Core::accepted(s, 1 << 20, 1000, 100, false);
        c.state = super::State::Open;
        c.server_side = true;
        std::thread::sleep(Duration::from_millis(100));
        let whole = Instant::now();
        let (mut r, mut most) = (0, Duration::ZERO);
        while r == 0 && whole.elapsed() < Duration::from_secs(4) {
            let t = Instant::now();
            r = c.recv(wait);
            most = most.max(t.elapsed());
        }
        stop.store(true, Ordering::SeqCst);
        drop(c);
        let _ = h.join();
        (r, most)
    }

    const PING: &[u8] = &[0x89, 0x80, 0, 0, 0, 0];

    #[test]
    fn pings_without_end_do_not_hold_the_caller() {
        for wait in [0, 200] {
            let (r, d) = held_by(PING, 4000, true, wait);
            assert!(d < Duration::from_millis(900), "recv({wait}) kept the caller {d:?}, answer {r}");
            assert_eq!(r, 0);
        }
    }

    #[test]
    fn a_frame_that_trickles_does_not_hold_the_caller() {
        // the head of a frame of 1,000,000 bytes, then zeros, one at a time
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.set_nodelay(true).unwrap();
            let _ = s.write_all(&[0x82, 0xFF, 0, 0, 0, 0, 0, 0x0F, 0x42, 0x40, 0, 0, 0, 0]);
            let t = Instant::now();
            // a send refused for want of buffers does not hang up
            while t.elapsed() < Duration::from_secs(3) {
                let _ = s.write_all(&[0]);
            }
        });
        let (s, _) = l.accept().unwrap();
        let mut c = super::Core::accepted(s, 1 << 20, 1000, 100, false);
        c.state = super::State::Open;
        c.server_side = true;
        let t = Instant::now();
        let r = c.recv(0);
        assert!(t.elapsed() < Duration::from_millis(900), "recv(0) kept the caller {:?}, answer {r}", t.elapsed());
        assert_eq!((r, String::from_utf8_lossy(&c.err).as_ref()), (0, ""));
    }

    #[test]
    fn a_peer_that_reads_nothing_is_let_go() {
        // the pongs fill its side until one cannot be sent
        static LONG: [u8; 131] = {
            let mut f = [0; 131];
            f[0] = 0x89;
            f[1] = 0xFD;
            f
        };
        let (r, d) = held_by(&LONG, 500, false, 0);
        assert_eq!(r, -1);
        assert!(d < Duration::from_millis(2500), "recv(0) kept the caller {d:?}");
    }

    #[test]
    fn a_connection_whose_send_was_cut_is_not_open() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        let mut c = super::Core::accepted(s, 1 << 20, 1000, 100, false);
        c.state = super::State::Open;
        c.server_side = true;
        assert!(c.open());
        // its peer reads nothing: 64 MB do not fit in what the two sides hold
        assert!(!c.send(2, &vec![0; 64 << 20]));
        assert!(!c.open());
        assert!(c.state == super::State::Open, "recv has still to tell the end");
        drop(peer);
    }
}
