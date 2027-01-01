//! The HTTP transport: what curlcore.zig asks of libcurl, written on std::net. https offers HTTP/2 and speaks it when
//! the server chooses it (h2.rs, RUST-HTTP2-01); what follows is the request itself, and HTTP/1.1.
//!
//! One request: the method by its code (GET 0, POST 1, PUT 2, DELETE 3, HEAD 4, OPTIONS 5, PATCH 6); the caller's
//! headers, one per line, each replacing a header of the same name the client writes itself (Host, User-Agent
//! "Softanza-HTTP/2.0", Accept */*, ...), and a header named with nothing after its colon removing it; a body, sent
//! with its Content-Length (and the form type when no Content-Type is given) for POST, and for the other methods when
//! there is one; redirects followed up to 10, a POST answered by 301, 302 or 303 going on as a GET, and credentials
//! sent to the first host only; a connect timeout and a timeout for the whole request; every answer's header block
//! captured, a redirect's included; connections kept for reuse when the server keeps them. The options blob of
//! curlcore.zig's applyOpts is read the same way: proxy, proxyuserpwd, userpwd, bearer, authtype, cookiefile,
//! cookiejar, acceptencoding, followredirects, and the TLS options (verifyssl, sslcert, sslkey), which plain http
//! does not use.
//!
//! A failure is described in the words of curl_easy_strerror of the vendored libcurl 8.22.0, lib/strerror.c ("Could
//! not connect to server", "Timeout was reached", ...), so a caller reading the last error reads what it read from
//! libcurl. A connect refused on 127.0.0.1 or ::1 fails at once, as libcurl's does (loopback.rs, RUST-LOOPBACKRTO-01).
//!
//! Differences from the Zig column, each recorded in the batch report:
//! * https runs over the vendored Mbed TLS (stz_tls, HTTP-HTTPS-01) where libcurl runs it over Schannel: the peer is
//!   verified by default against the Windows ROOT store with its host name checked, and `verifyssl=0` turns both checks
//!   off, as libcurl's VERIFYPEER and VERIFYHOST; `sslcert` and `sslkey` name a PEM certificate and key, where Schannel
//!   takes a PFX file or a store path; Schannel's revocation check and its fetching of missing intermediate
//!   certificates are not carried; through a proxy, https goes in a CONNECT tunnel, as libcurl's does;
//! * the header block is kept whole: curlcore.zig stops keeping headers past 64 KiB;
//! * a body past the caller's limit (Call::most) ends the request there, where curlcore.zig reads the rest and drops
//!   it: the status and the words are the same (HTTP-BODYLIMIT-01);
//! * authtype=digest, ntlm and negotiate are not carried, and authtype=any sends Basic at once where libcurl first
//!   asks the server which scheme it takes (HTTP-AUTH-01);
//! * encodings are read as libcurl reads them when the `acceptencoding` option is given (decode.rs, HTTP-GZIP-01);
//! * no Expect: 100-continue is sent before a large body.

use crate::address::{NOT_PUBLIC, Reach, is_public};
use crate::cookies::Jar;
use crate::decode::{self, Bad, Decoder};
use crate::h2;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = "Softanza-HTTP/2.0";
/// CURLOPT_MAXREDIRS as curlcore.zig sets it.
const MAX_REDIRS: u32 = 10;
/// The most bytes of head one request may be answered with: its interim answers, the answer's own head, and again its
/// trailers; the figure h2.rs has for a header block, which is libcurl's (RADAR-READBOUND-01).
const MOST_HEAD: usize = 300 * 1024;
/// The most bytes of a redirect's own body that are read past to keep its connection; past them another is opened.
const MOST_DROPPED: usize = 1024 * 1024;
/// The most bytes of the line that gives a chunk's size.
const MOST_CHUNK_LINE: usize = 16 * 1024;
/// How often a request the server refused unread is sent again (libcurl's CONN_MAX_RETRIES).
const MAX_REFUSED: u32 = 5;
/// How many idle connections the process keeps.
const MAX_IDLE: usize = 8;
/// A download gives up when a read waits this long for a byte (CURLOPT_LOW_SPEED_TIME, 60 s).
const DOWNLOAD_STALL: Duration = Duration::from_secs(60);

/// The header block of the last request's answers.
static HEADERS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static LAST_HTTP_VERSION: AtomicI32 = AtomicI32::new(0);
pub static OPENS: AtomicU64 = AtomicU64::new(0);
pub static REUSES: AtomicU64 = AtomicU64::new(0);
static POOL: Mutex<Vec<Idle>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The captured header block of the last request.
pub fn last_headers() -> Vec<u8> {
    lock(&HEADERS).clone()
}

/// Lets the credential broker mask a value out of the captured headers, in place.
pub fn mask_headers(f: impl FnOnce(&mut [u8]) -> usize) -> usize {
    let mut h = lock(&HEADERS);
    f(h.as_mut_slice())
}

/// Adds to the captured header block what an HTTP/2 answer says, written as HTTP/1's lines.
pub fn last_headers_push(text: &[u8]) {
    lock(&HEADERS).extend_from_slice(text);
}

/// The version of the last request that succeeded: 1 for HTTP/1.x, 2 for HTTP/2; 0 before any.
pub fn last_http_version() -> i32 {
    LAST_HTTP_VERSION.load(Ordering::Relaxed)
}

/// Drops every idle connection: subsequent requests open fresh ones.
pub fn reset_pool() {
    lock(&POOL).clear();
}

pub fn method_name(code: i32) -> Option<&'static str> {
    match code {
        0 => Some("GET"),
        1 => Some("POST"),
        2 => Some("PUT"),
        3 => Some("DELETE"),
        4 => Some("HEAD"),
        5 => Some("OPTIONS"),
        6 => Some("PATCH"),
        _ => None,
    }
}

// ---- the options blob ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Auth {
    Basic,
    Digest,
    Bearer,
    Ntlm,
    Negotiate,
    Any,
}

pub struct Options {
    proxy: Option<Vec<u8>>,
    proxy_userpwd: Option<Vec<u8>>,
    userpwd: Option<Vec<u8>>,
    bearer: Option<Vec<u8>>,
    auth: Auth,
    cookiefile: Option<String>,
    cookiejar: Option<String>,
    accept_encoding: Option<Vec<u8>>,
    pub follow: bool,
    /// CURLOPT_SSL_VERIFYPEER and VERIFYHOST: on unless `verifyssl=0`
    verify: bool,
    /// CURLOPT_SSLCERT and CURLOPT_SSLKEY: this side's certificate, presented when both are named
    sslcert: Option<Vec<u8>>,
    sslkey: Option<Vec<u8>>,
    /// `public=1` and `publicexcept=<host>:<port>`: the addresses the request may reach (address.rs)
    reach: Reach,
    /// a line about those addresses that cannot be read: the request fails, it does not go on unprotected
    bad: Option<&'static str>,
}

fn auth_mask(v: &[u8]) -> Auth {
    match v {
        b"basic" => Auth::Basic,
        b"digest" => Auth::Digest,
        b"bearer" => Auth::Bearer,
        b"ntlm" => Auth::Ntlm,
        b"negotiate" => Auth::Negotiate,
        _ => Auth::Any,
    }
}

/// The options blob: "key=value" lines; a line with no `=`, or a key it does not know, changes nothing. A `public` or
/// `publicexcept` that cannot be read is kept as `bad`, and the request fails.
pub fn parse_opts(opts: &[u8]) -> Options {
    let mut o = Options {
        proxy: None,
        proxy_userpwd: None,
        userpwd: None,
        bearer: None,
        auth: Auth::Basic,
        cookiefile: None,
        cookiejar: None,
        accept_encoding: None,
        follow: true,
        verify: true,
        sslcert: None,
        sslkey: None,
        reach: Reach::default(),
        bad: None,
    };
    for raw in opts.split(|&c| c == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        let Some(eq) = line.iter().position(|&c| c == b'=') else { continue };
        let (key, val) = (&line[..eq], &line[eq + 1..]);
        let text = || String::from_utf8_lossy(val).into_owned();
        match key {
            b"proxy" => o.proxy = Some(val.to_vec()),
            b"proxyuserpwd" => o.proxy_userpwd = Some(val.to_vec()),
            b"userpwd" => {
                o.userpwd = Some(val.to_vec());
                o.auth = Auth::Basic;
            }
            b"bearer" => {
                o.bearer = Some(val.to_vec());
                o.auth = Auth::Bearer;
            }
            b"authtype" => o.auth = auth_mask(val),
            b"cookiefile" => o.cookiefile = Some(text()),
            b"cookiejar" => o.cookiejar = Some(text()),
            b"acceptencoding" => o.accept_encoding = Some(val.to_vec()),
            b"followredirects" => {
                if val == b"0" {
                    o.follow = false;
                }
            }
            b"verifyssl" => {
                if val == b"0" {
                    o.verify = false;
                }
            }
            b"sslcert" => o.sslcert = Some(val.to_vec()),
            b"sslkey" => o.sslkey = Some(val.to_vec()),
            b"public" => o.bad = o.bad.or(o.reach.set_public(val).err()),
            b"publicexcept" => o.bad = o.bad.or(o.reach.set_except(val).err()),
            _ => {}
        }
    }
    o.bad = o.bad.or(o.reach.complete().err());
    o
}

// ---- small helpers ---------------------------------------------------------------------------------------------------------

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let idx = |shift: u32| usize::try_from((n >> shift) & 63).unwrap_or(0);
        out.push(char::from(T[idx(18)]));
        out.push(char::from(T[idx(12)]));
        out.push(if chunk.len() > 1 { char::from(T[idx(6)]) } else { '=' });
        out.push(if chunk.len() > 2 { char::from(T[idx(0)]) } else { '=' });
    }
    out
}

fn trim(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|c| *c != b' ' && *c != b'\t').unwrap_or(s.len());
    let end = s.iter().rposition(|c| *c != b' ' && *c != b'\t').map_or(start, |e| e + 1);
    &s[start..end]
}

fn percent_decode(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' && i + 2 < s.len() {
            let h = std::str::from_utf8(&s[i + 1..i + 3]).ok().and_then(|t| u8::from_str_radix(t, 16).ok());
            if let Some(b) = h {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

fn split_creds(s: &[u8]) -> (Vec<u8>, Vec<u8>) {
    match s.iter().position(|&c| c == b':') {
        Some(i) => (s[..i].to_vec(), s[i + 1..].to_vec()),
        None => (s.to_vec(), Vec::new()),
    }
}

// ---- the URL, as libcurl reads it ------------------------------------------------------------------------------------------

/// Why a request failed, in the words of curl_easy_strerror.
#[derive(Debug)]
pub enum Fail {
    /// the method code names no method (curlcore.zig's own message, with no "failed:" before it)
    Method,
    /// a transport failure
    Curl(String),
    /// the body's receiver refused a piece (a download past its size, or a file that cannot be written)
    Sink,
    /// an answer longer than Call::most
    TooLarge,
}

pub fn curl(s: &str) -> Fail {
    Fail::Curl(s.to_string())
}

struct Target {
    /// https
    secure: bool,
    /// for connecting: a name, or an IPv6 literal without its brackets
    host: String,
    port: u16,
    /// the Host header: the host, with its port when not the scheme's (80, or 443 for https)
    host_header: String,
    /// the path and the query, at least "/"
    path: String,
    /// the URL with no user information, as written to a proxy
    absolute: String,
    creds: Option<(Vec<u8>, Vec<u8>)>,
}

fn parse_target(url: &[u8]) -> Result<Target, Fail> {
    if url.iter().any(|&c| c <= b' ' || c == 0x7f) {
        return Err(curl("URL using bad/illegal format or missing URL"));
    }
    let text = std::str::from_utf8(url).map_err(|_| curl("URL using bad/illegal format or missing URL"))?;
    let (scheme, rest) = match text.find("://") {
        Some(i) => (text[..i].to_ascii_lowercase(), &text[i + 3..]),
        None => (String::from("http"), text),
    };
    let mut sc = scheme.chars();
    if !sc.next().is_some_and(|c| c.is_ascii_alphabetic()) || !sc.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return Err(curl("URL using bad/illegal format or missing URL"));
    }
    let secure = scheme == "https";
    if !secure && scheme != "http" {
        return Err(curl("Unsupported protocol"));
    }
    let default_port: u16 = if secure { 443 } else { 80 };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let mut authority = &rest[..end];
    let tail = &rest[end..];
    let tail = tail.split('#').next().unwrap_or("");
    let path = if tail.is_empty() {
        String::from("/")
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };
    let mut creds = None;
    if let Some(at) = authority.rfind('@') {
        let (u, p) = split_creds(authority[..at].as_bytes());
        creds = Some((percent_decode(&u), percent_decode(&p)));
        authority = &authority[at + 1..];
    }
    let (host, port_text) = if let Some(rest6) = authority.strip_prefix('[') {
        let close = rest6.find(']').ok_or_else(|| curl("URL using bad/illegal format or missing URL"))?;
        let after = &rest6[close + 1..];
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':').ok_or_else(|| curl("URL using bad/illegal format or missing URL"))?)
        };
        (rest6[..close].to_string(), port)
    } else {
        match authority.rfind(':') {
            Some(i) => (authority[..i].to_string(), Some(&authority[i + 1..])),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() {
        return Err(curl("URL using bad/illegal format or missing URL"));
    }
    let port = match port_text {
        None | Some("") => default_port,
        Some(p) => {
            if !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(curl("URL using bad/illegal format or missing URL"));
            }
            p.parse::<u16>().map_err(|_| curl("URL using bad/illegal format or missing URL"))?
        }
    };
    let bracketed = if host.contains(':') { format!("[{host}]") } else { host.clone() };
    let host_header = if port == default_port { bracketed.clone() } else { format!("{bracketed}:{port}") };
    let absolute = format!("{}://{host_header}{path}", if secure { "https" } else { "http" });
    Ok(Target { secure, host, port, host_header, path, absolute, creds })
}

/// The URL a Location names, read against the URL that answered it.
fn resolve_location(base: &Target, loc: &str) -> String {
    let lower = loc.to_ascii_lowercase();
    if let Some(i) = lower.find("://") {
        if lower[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && i > 0 {
            return loc.to_string();
        }
    }
    let scheme = if base.secure { "https" } else { "http" };
    if let Some(rest) = loc.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if loc.starts_with('/') {
        return format!("{scheme}://{}{}", base.host_header, loc);
    }
    let dir_end = base.path.split('?').next().unwrap_or("/").rfind('/').map_or(0, |i| i + 1);
    let dir = &base.path[..dir_end.max(1)];
    format!("{scheme}://{}{}{}", base.host_header, dir, loc)
}

// ---- a connection, read through its own buffer ----------------------------------------------------------------------------

/// The connection's byte stream: the socket itself, or a TLS session over it.
enum Wire {
    Plain(TcpStream),
    Tls(Box<stz_tls::Session>),
}

pub struct Conn {
    s: Wire,
    buf: Vec<u8>,
    pos: usize,
    /// HTTP/2, when the server chose it
    h2: Option<Box<h2::State>>,
    /// the peer's address is one of the public internet (address.rs)
    public: bool,
}

/// What a TLS connection was opened under: whether the certificate was checked, and this side's own certificate. A kept
/// connection serves only a request that asks for the same, so one opened without the check never answers one with it.
#[derive(Clone, PartialEq)]
struct Trust {
    verify: bool,
    cert: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
}

impl Trust {
    fn of(opts: &Options) -> Trust {
        match (&opts.sslcert, &opts.sslkey) {
            (Some(c), Some(k)) => Trust { verify: opts.verify, cert: Some(c.clone()), key: Some(k.clone()) },
            _ => Trust { verify: opts.verify, cert: None, key: None },
        }
    }
}

struct Idle {
    host: String,
    port: u16,
    /// None for plain http
    trust: Option<Trust>,
    conn: Conn,
}

/// When the request must be done (None: no total timeout), and how long one read may wait when there is none.
#[derive(Clone, Copy)]
pub struct Clock {
    deadline: Option<Instant>,
    stall: Option<Duration>,
}

impl Clock {
    /// For a last word nobody waits for.
    pub fn soon() -> Clock {
        Clock { deadline: Instant::now().checked_add(Duration::from_millis(200)), stall: None }
    }

    fn wait(&self) -> Result<Option<Duration>, Fail> {
        match self.deadline {
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    return Err(curl("Timeout was reached"));
                }
                Ok(Some(d - now))
            }
            None => Ok(self.stall),
        }
    }
}

fn io_fail(e: &std::io::Error, receiving: bool) -> Fail {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => curl("Timeout was reached"),
        _ if receiving => curl("Failure when receiving data from the peer"),
        _ => curl("Failed sending data to the peer"),
    }
}

impl Conn {
    fn over(s: Wire) -> Conn {
        Conn { s, buf: Vec::new(), pos: 0, h2: None, public: false }
    }

    /// Drops what was read from the buffer: all of it, or once there is much.
    fn tidy(&mut self) {
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        } else if self.pos > 64 * 1024 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
    }

    /// The bytes received and not yet read, and how many of them are.
    pub fn unread(&self) -> &[u8] {
        &self.buf[self.pos..]
    }
    pub fn used(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.buf.len());
    }

    /// What has already come over TLS, without waiting: None when nothing has, Some(0) at the end of the stream.
    pub fn fill_now(&mut self) -> Result<Option<usize>, Fail> {
        self.tidy();
        let Wire::Tls(t) = &mut self.s else { return Ok(None) };
        let mut chunk = [0u8; 16 * 1024];
        match t.read(&mut chunk, Some(Instant::now())) {
            Ok(n) => {
                self.buf.extend_from_slice(&chunk[..n]);
                Ok(Some(n))
            }
            Err(stz_tls::ReadError::Closed) => Ok(Some(0)),
            Err(stz_tls::ReadError::Timeout) => Ok(None),
            Err(stz_tls::ReadError::Failed) => Err(curl("Failure when receiving data from the peer")),
        }
    }

    /// Reads more bytes into the buffer; Ok(0) at the end of the stream.
    pub fn fill(&mut self, clock: Clock) -> Result<usize, Fail> {
        self.tidy();
        let wait = clock.wait()?;
        let mut chunk = [0u8; 16 * 1024];
        let s = match &mut self.s {
            Wire::Plain(s) => s,
            Wire::Tls(t) => {
                let deadline = wait.and_then(|w| Instant::now().checked_add(w.max(Duration::from_millis(1))));
                return match t.read(&mut chunk, deadline) {
                    Ok(n) => {
                        self.buf.extend_from_slice(&chunk[..n]);
                        Ok(n)
                    }
                    Err(stz_tls::ReadError::Closed) => Ok(0),
                    Err(stz_tls::ReadError::Timeout) => Err(curl("Timeout was reached")),
                    Err(stz_tls::ReadError::Failed) => Err(curl("Failure when receiving data from the peer")),
                };
            }
        };
        s.set_read_timeout(wait.map(|w| w.max(Duration::from_millis(1)))).map_err(|e| io_fail(&e, true))?;
        loop {
            match s.read(&mut chunk) {
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(io_fail(&e, true)),
            }
        }
    }

    /// One line, with its ending as received; None when the stream ends before any byte of it. `room` is what the peer
    /// may still send in lines: a line past it ends the request.
    fn line(&mut self, clock: Clock, room: &mut usize) -> Result<Option<Vec<u8>>, Fail> {
        // the bytes already searched, so that a line that comes in pieces is searched once
        let mut seen = 0;
        loop {
            let end = self.buf[self.pos + seen..].iter().position(|&c| c == b'\n').map(|i| seen + i + 1);
            seen = self.buf.len() - self.pos;
            if end.unwrap_or(seen) > *room {
                return Err(curl("Failure when receiving data from the peer"));
            }
            if let Some(n) = end {
                let line = self.buf[self.pos..self.pos + n].to_vec();
                self.pos += n;
                *room -= n;
                return Ok(Some(line));
            }
            if self.fill(clock)? == 0 {
                if self.pos == self.buf.len() {
                    return Ok(None);
                }
                let line = self.buf[self.pos..].to_vec();
                self.pos = self.buf.len();
                return Ok(Some(line));
            }
        }
    }

    /// Up to `max` buffered or freshly read bytes; empty at the end of the stream.
    fn some(&mut self, max: usize, clock: Clock) -> Result<Vec<u8>, Fail> {
        if self.pos == self.buf.len() && self.fill(clock)? == 0 {
            return Ok(Vec::new());
        }
        let n = max.min(self.buf.len() - self.pos);
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(out)
    }

    pub fn send(&mut self, bytes: &[u8], clock: Clock) -> Result<(), Fail> {
        let wait = clock.wait()?;
        match &mut self.s {
            Wire::Plain(s) => {
                s.set_write_timeout(wait.map(|w| w.max(Duration::from_millis(1)))).map_err(|e| io_fail(&e, false))?;
                s.write_all(bytes).map_err(|e| io_fail(&e, false))
            }
            Wire::Tls(t) => {
                let deadline = wait.and_then(|w| Instant::now().checked_add(w.max(Duration::from_millis(1))));
                t.write_all(bytes, deadline).map_err(|timed_out| {
                    if timed_out { curl("Timeout was reached") } else { curl("Failed sending data to the peer") }
                })
            }
        }
    }
}

/// A connection to the first address of `host` that takes one; with `only_public`, to a public address or none
/// (address.rs).
fn connect(host: &str, port: u16, connect_ms: u32, clock: Clock, proxy: bool, only_public: bool) -> Result<Conn, Fail> {
    let addrs: Vec<_> = match (host, port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => Vec::new(),
    };
    if addrs.is_empty() {
        return Err(curl(if proxy { "Could not resolve proxy name" } else { "Could not resolve hostname" }));
    }
    let mut timed_out = false;
    let mut tried = false;
    for addr in addrs {
        let public = is_public(&addr.ip());
        if only_public && !public {
            continue;
        }
        tried = true;
        let mut limit = if connect_ms > 0 { Some(Duration::from_millis(u64::from(connect_ms))) } else { None };
        if let Some(rem) = clock.wait()?.filter(|_| clock.deadline.is_some()) {
            limit = Some(limit.map_or(rem, |l| l.min(rem)));
        }
        // libcurl's rule: no SYN retransmissions to 127.0.0.1 and ::1, so a refused loopback connect fails at once
        let r = crate::loopback::connect(&addr, limit, crate::loopback::Rule::Curl);
        match r {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let mut c = Conn::over(Wire::Plain(s));
                c.public = public;
                return Ok(c);
            }
            Err(e) => {
                if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
                    timed_out = true;
                }
            }
        }
    }
    if !tried {
        return Err(curl(NOT_PUBLIC));
    }
    Err(curl(if timed_out { "Timeout was reached" } else { "Could not connect to server" }))
}

/// A kept connection to this server; `old`: one that speaks HTTP/1.1; `only_public`: one whose peer is public.
fn take_idle(host: &str, port: u16, trust: &Option<Trust>, old: bool, only_public: bool) -> Option<Conn> {
    let mut p = lock(&POOL);
    let i = p.iter().rposition(|c| c.port == port && c.trust == *trust && !(old && c.conn.h2.is_some()) && (c.conn.public || !only_public) && c.host.eq_ignore_ascii_case(host))?;
    Some(p.remove(i).conn)
}

fn put_idle(host: &str, port: u16, trust: Option<Trust>, conn: Conn) {
    let mut p = lock(&POOL);
    if p.len() >= MAX_IDLE {
        p.remove(0);
    }
    p.push(Idle { host: host.to_string(), port, trust, conn });
}

// ---- https: a tunnel through a proxy, then TLS --------------------------------------------------------------------------

/// The TLS configuration of a request's options, kept for the next request that asks the same (its trust store is
/// read once, not per request).
static TLS_CONF: Mutex<Option<(bool, Trust, stz_tls::Config)>> = Mutex::new(None);

/// `old`: offer HTTP/1.1 only.
fn tls_config(opts: &Options, old: bool) -> Result<stz_tls::Config, Fail> {
    let trust = Trust::of(opts);
    let mut cache = lock(&TLS_CONF);
    if let Some((o, t, conf)) = cache.as_ref() {
        if *o == old && *t == trust {
            return Ok(conf.clone());
        }
    }
    let ssl = |e: stz_tls::TlsError| match e {
        stz_tls::TlsError::NoAnchor | stz_tls::TlsError::CaFile => curl("Problem with the SSL CA cert (path? access rights?)"),
        stz_tls::TlsError::CertFile | stz_tls::TlsError::KeyFile => curl("Problem with the local SSL certificate"),
        _ => curl("SSL connect error"),
    };
    let mut b = stz_tls::Builder::client(b"softanza-http").map_err(ssl)?;
    if let (Some(c), Some(k)) = (&trust.cert, &trust.key) {
        b.own_files(c, k).map_err(ssl)?;
    }
    b.verify(if opts.verify { stz_tls::Verify::System } else { stz_tls::Verify::None }).map_err(ssl)?;
    b.protocols(if old { &stz_tls::HTTP_1 } else { &stz_tls::HTTP_2_OR_1 }).map_err(ssl)?;
    let conf = b.done();
    *cache = Some((old, trust, conf.clone()));
    Ok(conf)
}

/// Through a proxy: CONNECT to the target, then the TLS runs inside the tunnel, as libcurl does for https. A refusal
/// of the proxy is libcurl's CURLE_COULDNT_CONNECT.
fn tunnel(conn: &mut Conn, t: &Target, opts: &Options, clock: Clock, capture: bool) -> Result<(), Fail> {
    let bracketed = if t.host.contains(':') { format!("[{}]", t.host) } else { t.host.clone() };
    let authority = format!("{bracketed}:{}", t.port);
    let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n").into_bytes();
    if let Some(pu) = &opts.proxy_userpwd {
        req.extend_from_slice(format!("Proxy-Authorization: Basic {}\r\n", base64(pu)).as_bytes());
    }
    req.extend_from_slice(format!("User-Agent: {USER_AGENT}\r\nProxy-Connection: Keep-Alive\r\n\r\n").as_bytes());
    conn.send(&req, clock)?;
    let mut got_any = false;
    let head = read_head(conn, clock, capture, &mut got_any, &mut { MOST_HEAD })?;
    if !(200..300).contains(&head.status) {
        return Err(curl("Could not connect to server"));
    }
    Ok(())
}

/// The TLS handshake on a connected socket, within the connect timeout (libcurl's connect phase includes the
/// handshake) and the request's own.
fn tls_open(conn: Conn, t: &Target, opts: &Options, old: bool, connect_ms: u32, clock: Clock) -> Result<Conn, Fail> {
    let Wire::Plain(sock) = conn.s else { return Ok(conn) };
    let conf = tls_config(opts, old)?;
    let mut deadline = clock.deadline;
    if connect_ms > 0 {
        let c = Instant::now().checked_add(Duration::from_millis(u64::from(connect_ms)));
        deadline = match (deadline, c) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    match conf.connect(sock, &t.host, deadline, &|| false) {
        Ok(mut sess) => {
            let two = sess.is_http2();
            let mut c = Conn::over(Wire::Tls(Box::new(sess)));
            if two {
                c.h2 = Some(h2::open(&mut c, clock)?);
            }
            Ok(c)
        }
        Err(stz_tls::TlsError::VerifyFailed) => Err(curl("SSL peer certificate or SSH remote key was not OK")),
        Err(stz_tls::TlsError::Timeout) => Err(curl("Timeout was reached")),
        Err(_) => Err(curl("SSL connect error")),
    }
}

// ---- one exchange: a request written, an answer's head read ----------------------------------------------------------------

struct Head {
    status: i64,
    /// HTTP/1.1 (true) or HTTP/1.0
    one_one: bool,
    /// (lower-case name, value)
    fields: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Head {
    fn get(&self, name: &str) -> Option<&[u8]> {
        self.fields.iter().find(|(n, _)| n.as_slice() == name.as_bytes()).map(|(_, v)| v.as_slice())
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.fields.iter().filter(move |(n, _)| n.as_slice() == name.as_bytes()).map(|(_, v)| v.as_slice())
    }
}

/// Reads one answer's head; capture: append each line, as received, to the header block.
fn read_head(conn: &mut Conn, clock: Clock, capture: bool, got_any: &mut bool, room: &mut usize) -> Result<Head, Fail> {
    let first = conn.line(clock, room)?.ok_or_else(|| curl("Server returned nothing (no headers, no data)"))?;
    *got_any = true;
    if capture {
        lock(&HEADERS).extend_from_slice(&first);
    }
    let status_line = trim_end_crlf(&first);
    if !status_line.starts_with(b"HTTP/") || status_line.len() < 12 {
        return Err(curl("Weird server reply"));
    }
    let one_one = !status_line.starts_with(b"HTTP/1.0");
    let code = status_line
        .get(9..12)
        .and_then(|d| std::str::from_utf8(d).ok())
        .and_then(|d| d.parse::<i64>().ok())
        .ok_or_else(|| curl("Weird server reply"))?;
    let mut fields: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    loop {
        let line = conn.line(clock, room)?.ok_or_else(|| curl("Failure when receiving data from the peer"))?;
        if capture {
            lock(&HEADERS).extend_from_slice(&line);
        }
        let l = trim_end_crlf(&line);
        if l.is_empty() {
            break;
        }
        if (l[0] == b' ' || l[0] == b'\t') && !fields.is_empty() {
            if let Some(last) = fields.last_mut() {
                last.1.push(b' ');
                last.1.extend_from_slice(trim(l));
            }
            continue;
        }
        if let Some(colon) = l.iter().position(|&c| c == b':') {
            fields.push((trim(&l[..colon]).to_ascii_lowercase(), trim(&l[colon + 1..]).to_vec()));
        }
    }
    Ok(Head { status: code, one_one, fields })
}

fn trim_end_crlf(l: &[u8]) -> &[u8] {
    let l = l.strip_suffix(b"\n").unwrap_or(l);
    l.strip_suffix(b"\r").unwrap_or(l)
}

enum Framing {
    None,
    Length(u64),
    Chunked,
    UntilClose,
    /// HTTP/2 says itself where a body ends
    Stream,
}

fn framing(head: &Head, method: &str) -> Framing {
    if method == "HEAD" || head.status == 204 || head.status == 304 || (100..200).contains(&head.status) {
        return Framing::None;
    }
    if head.all("transfer-encoding").any(|v| v.to_ascii_lowercase().windows(7).any(|w| w == b"chunked")) {
        return Framing::Chunked;
    }
    if let Some(cl) = head.get("content-length") {
        if let Some(n) = std::str::from_utf8(cl).ok().and_then(|t| t.trim().parse::<u64>().ok()) {
            return Framing::Length(n);
        }
    }
    Framing::UntilClose
}

fn keeps_alive(head: &Head) -> bool {
    let conn = head.get("connection").map(|v| v.to_ascii_lowercase());
    match conn.as_deref() {
        Some(v) if v.windows(5).any(|w| w == b"close") => false,
        Some(v) if v.windows(10).any(|w| w == b"keep-alive") => true,
        _ => head.one_one,
    }
}

/// Reads a body; `sink` receives each piece and answers false to stop. Answers whether the stream is left at a
/// message boundary (so the connection may be kept).
fn read_body(
    conn: &mut Conn,
    framing: Framing,
    clock: Clock,
    capture: bool,
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<bool, Fail> {
    match framing {
        Framing::None => Ok(true),
        Framing::Stream => {
            let Some(mut st) = conn.h2.take() else { return Ok(false) };
            let r = h2::body(conn, &mut st, clock, capture, sink);
            conn.h2 = Some(st);
            r
        }
        Framing::Length(n) => {
            let mut left = n;
            while left > 0 {
                let want = usize::try_from(left.min(64 * 1024)).unwrap_or(64 * 1024);
                let piece = conn.some(want, clock)?;
                if piece.is_empty() {
                    return Err(curl("Transferred a partial file"));
                }
                left -= u64::try_from(piece.len()).unwrap_or(left);
                if !sink(&piece) {
                    return Err(Fail::Sink);
                }
            }
            Ok(true)
        }
        Framing::UntilClose => {
            loop {
                let piece = conn.some(64 * 1024, clock)?;
                if piece.is_empty() {
                    return Ok(false);
                }
                if !sink(&piece) {
                    return Err(Fail::Sink);
                }
            }
        }
        Framing::Chunked => {
            loop {
                let line = conn.line(clock, &mut { MOST_CHUNK_LINE })?.ok_or_else(|| curl("Transferred a partial file"))?;
                let size_text = trim_end_crlf(&line);
                let size_text = size_text.split(|&c| c == b';').next().unwrap_or(b"");
                let size = std::str::from_utf8(trim(size_text))
                    .ok()
                    .and_then(|t| u64::from_str_radix(t, 16).ok())
                    .ok_or_else(|| curl("Failure when receiving data from the peer"))?;
                if size == 0 {
                    // trailers, then the empty line; libcurl hands trailers to the header callback too
                    let mut room = MOST_HEAD;
                    loop {
                        let t = conn.line(clock, &mut room)?.ok_or_else(|| curl("Transferred a partial file"))?;
                        if trim_end_crlf(&t).is_empty() {
                            break;
                        }
                        if capture {
                            lock(&HEADERS).extend_from_slice(&t);
                        }
                    }
                    return Ok(true);
                }
                let mut left = size;
                while left > 0 {
                    let want = usize::try_from(left.min(64 * 1024)).unwrap_or(64 * 1024);
                    let piece = conn.some(want, clock)?;
                    if piece.is_empty() {
                        return Err(curl("Transferred a partial file"));
                    }
                    left -= u64::try_from(piece.len()).unwrap_or(left);
                    if !sink(&piece) {
                        return Err(Fail::Sink);
                    }
                }
                // the CRLF after the chunk's data
                conn.line(clock, &mut { MOST_CHUNK_LINE })?;
            }
        }
    }
}

/// A decoding that failed, as the request's failure.
fn undecoded(b: Bad) -> Fail {
    match b {
        Bad::Encoding => curl("Unrecognized or bad HTTP Content or Transfer-Encoding"),
        Bad::After => curl("Failed writing received data to disk/application"),
        Bad::Timeout => curl("Timeout was reached"),
        Bad::Sink => Fail::Sink,
    }
}

/// `read_body` with its encodings undone.
fn read_decoded(
    conn: &mut Conn,
    framing: Framing,
    clock: Clock,
    capture: bool,
    decoder: &mut Decoder,
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<bool, Fail> {
    let mut why: Option<Bad> = None;
    let r = read_body(conn, framing, clock, capture, &mut |piece| match decoder.feed(piece, sink) {
        Ok(()) => true,
        Err(b) => {
            why = Some(b);
            false
        }
    });
    if let Some(b) = why {
        return Err(undecoded(b));
    }
    let at_boundary = r?;
    decoder.finish().map_err(undecoded)?;
    Ok(at_boundary)
}

// ---- the request -----------------------------------------------------------------------------------------------------------

/// One request as curlcore.zig makes it.
pub struct Call<'a> {
    pub method: i32,
    pub url: &'a [u8],
    pub ct: &'a [u8],
    pub body: &'a [u8],
    pub headers: &'a [u8],
    pub connect_ms: u32,
    pub request_ms: u32,
    pub opts: &'a [u8],
    /// the most bytes of body to take, decoded; a download counts for itself
    pub most: usize,
    /// curl_download's request: no header capture, no counts, a read may stall for 60 s, no total timeout
    pub download: bool,
}

/// The caller's header lines: CR dropped, empty lines skipped; the type argument added as Content-Type unless a line
/// begins with content-type.
fn custom_lines(headers: &[u8], ct: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut ct_in_blob = false;
    for raw in headers.split(|&c| c == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        if line.len() >= 12 && line[..12].eq_ignore_ascii_case(b"content-type") {
            ct_in_blob = true;
        }
        out.push(line.to_vec());
    }
    if !ct.is_empty() && !ct_in_blob {
        let mut l = b"Content-Type: ".to_vec();
        l.extend_from_slice(ct);
        out.push(l);
    }
    out
}

/// A custom line's name, and whether it only removes the header of that name.
fn custom_name(line: &[u8]) -> Option<(Vec<u8>, bool)> {
    if let Some(colon) = line.iter().position(|&c| c == b':') {
        let removes = trim(&line[colon + 1..]).is_empty();
        return Some((trim(&line[..colon]).to_ascii_lowercase(), removes));
    }
    if let Some(name) = line.strip_suffix(b";") {
        return Some((trim(name).to_ascii_lowercase(), false));
    }
    None
}

struct Hop<'a> {
    method: &'a str,
    body: Option<&'a [u8]>,
    /// the request carries a form body: Content-Length, and the form type when the caller named none
    post_like: bool,
}

fn build_request(t: &Target, hop: &Hop, opts: &Options, custom: &[Vec<u8>], first_host: bool, cookie: Option<String>) -> Vec<u8> {
    let mut given: Vec<Vec<u8>> = Vec::new();
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for l in custom {
        let Some((name, removes)) = custom_name(l) else { continue };
        // a caller's Authorization or Cookie is not sent to another host after a redirect, as libcurl does
        if !first_host && (name == b"authorization" || name == b"cookie") {
            continue;
        }
        given.push(name.clone());
        if removes {
            continue;
        }
        if l.ends_with(b";") && !l.contains(&b':') {
            let mut x = l[..l.len() - 1].to_vec();
            x.push(b':');
            lines.push(x);
        } else {
            lines.push(l.clone());
        }
    }
    let has = |n: &str| given.iter().any(|g| g.as_slice() == n.as_bytes());
    // plain http through a proxy names the whole URL; https goes through a tunnel, where the request is the origin's
    let proxied = opts.proxy.is_some() && !t.secure;
    let target = if proxied { t.absolute.as_str() } else { t.path.as_str() };
    let mut r = format!("{} {} HTTP/1.1\r\n", hop.method, target).into_bytes();
    let mut push = |name: &str, value: &[u8]| {
        r.extend_from_slice(name.as_bytes());
        r.extend_from_slice(b": ");
        r.extend_from_slice(value);
        r.extend_from_slice(b"\r\n");
    };
    if !has("host") {
        push("Host", t.host_header.as_bytes());
    }
    if !has("authorization") && first_host {
        let creds = opts.userpwd.as_deref().map(split_creds).or_else(|| t.creds.clone());
        match opts.auth {
            Auth::Bearer => {
                if let Some(b) = &opts.bearer {
                    let mut v = b"Bearer ".to_vec();
                    v.extend_from_slice(b);
                    push("Authorization", &v);
                }
            }
            Auth::Basic | Auth::Any => {
                if let Some((u, p)) = creds {
                    let mut up = u;
                    up.push(b':');
                    up.extend_from_slice(&p);
                    push("Authorization", format!("Basic {}", base64(&up)).as_bytes());
                }
            }
            Auth::Digest | Auth::Ntlm | Auth::Negotiate => {}
        }
    }
    if proxied && !has("proxy-authorization") {
        if let Some(pu) = &opts.proxy_userpwd {
            push("Proxy-Authorization", format!("Basic {}", base64(pu)).as_bytes());
        }
    }
    if !has("user-agent") {
        push("User-Agent", USER_AGENT.as_bytes());
    }
    if !has("accept") {
        push("Accept", b"*/*");
    }
    if let Some(enc) = &opts.accept_encoding {
        if !has("accept-encoding") {
            // named with no value: every encoding this client reads, as libcurl's CURLOPT_ACCEPT_ENCODING ""
            push("Accept-Encoding", if enc.is_empty() { decode::ALL } else { enc });
        }
    }
    if proxied && !has("proxy-connection") {
        push("Proxy-Connection", b"Keep-Alive");
    }
    if let Some(c) = cookie {
        if !has("cookie") {
            push("Cookie", c.as_bytes());
        }
    }
    for l in &lines {
        r.extend_from_slice(l);
        r.extend_from_slice(b"\r\n");
    }
    if hop.post_like {
        let n = hop.body.map_or(0, <[u8]>::len);
        if !has("content-length") {
            r.extend_from_slice(format!("Content-Length: {n}\r\n").as_bytes());
        }
        if !has("content-type") {
            r.extend_from_slice(b"Content-Type: application/x-www-form-urlencoded\r\n");
        }
    }
    r.extend_from_slice(b"\r\n");
    if let Some(b) = hop.body {
        r.extend_from_slice(b);
    }
    r
}

/// Performs one request; the final answer's body goes to `sink`. Ok: the final status.
pub fn perform(call: &Call, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<i64, Fail> {
    let capture = !call.download;
    if capture {
        lock(&HEADERS).clear();
    }
    let method0 = method_name(call.method).ok_or(Fail::Method)?;
    let mut opts = parse_opts(call.opts);
    if let Some(why) = opts.bad {
        return Err(curl(why));
    }
    // a proxy resolves the name itself, so the address it reaches cannot be judged here
    if opts.reach.asked() && opts.proxy.is_some() {
        return Err(curl("public addresses only: not through a proxy"));
    }
    let mut reach = std::mem::take(&mut opts.reach);
    let clock = Clock {
        deadline: if call.request_ms > 0 && !call.download {
            Instant::now().checked_add(Duration::from_millis(u64::from(call.request_ms)))
        } else {
            None
        },
        stall: if call.download { Some(DOWNLOAD_STALL) } else { None },
    };
    let mut jar = if opts.cookiefile.is_some() || opts.cookiejar.is_some() {
        Some(opts.cookiefile.as_deref().map(Jar::load).unwrap_or_default())
    } else {
        None
    };
    let custom = custom_lines(call.headers, call.ct);
    let mut connects: u64 = 0;
    let mut version = 1;
    let r = run(call, method0, &opts, &mut reach, clock, &custom, &mut jar, &mut connects, &mut version, capture, sink);
    if let (Some(j), Some(path)) = (&jar, &opts.cookiejar) {
        let _ = j.save(path);
    }
    if r.is_ok() && !call.download {
        LAST_HTTP_VERSION.store(version, Ordering::Relaxed);
        if connects > 0 {
            OPENS.fetch_add(connects, Ordering::Relaxed);
        } else {
            REUSES.fetch_add(1, Ordering::Relaxed);
        }
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn run(
    call: &Call,
    method0: &'static str,
    opts: &Options,
    reach: &mut Reach,
    clock: Clock,
    custom: &[Vec<u8>],
    jar: &mut Option<Jar>,
    connects: &mut u64,
    version: &mut i32,
    capture: bool,
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<i64, Fail> {
    let mut url = call.url.to_vec();
    let mut method: &'static str = method0;
    let custom_method = !matches!(call.method, 0 | 1 | 4);
    let mut body: Option<&[u8]> = match call.method {
        1 => Some(call.body),
        0 | 4 => None,
        _ => (!call.body.is_empty()).then_some(call.body),
    };
    let mut redirects: u32 = 0;
    let mut old = false;
    let mut first_host: Option<String> = None;
    loop {
        let t = parse_target(&url)?;
        let only_public = reach.next(&t.host, t.port);
        let same_host = first_host.as_ref().is_none_or(|h| h.eq_ignore_ascii_case(&t.host));
        if first_host.is_none() {
            first_host = Some(t.host.clone());
        }
        let cookie = jar.as_ref().and_then(|j| j.header(&t.host, &t.path, t.secure));
        let hop = Hop { method, body, post_like: body.is_some() };
        let req = build_request(&t, &hop, opts, custom, same_host, cookie);
        let (conn_host, conn_port, via_proxy) = match &opts.proxy {
            Some(p) => {
                let pt = parse_proxy(p)?;
                (pt.0, pt.1, true)
            }
            None => (t.host.clone(), t.port, false),
        };
        // a kept connection first; if it turns out closed before any answer, once more on a fresh one
        let mut attempt = 0;
        let mut refused = 0;
        let trust = t.secure.then(|| Trust::of(opts));
        let (mut conn, head) = loop {
            attempt += 1;
            // a connection tunnelled through a proxy is never kept: it is bound to its target
            let tunnelled = via_proxy && t.secure;
            let idle = if attempt == 1 && !tunnelled { take_idle(&conn_host, conn_port, &trust, old, only_public) } else { None };
            let (mut conn, reused) = match idle {
                Some(c) => (c, true),
                None => {
                    let mut c = connect(&conn_host, conn_port, call.connect_ms, clock, via_proxy, only_public)?;
                    let public = c.public;
                    *connects += 1;
                    if t.secure {
                        if tunnelled {
                            tunnel(&mut c, &t, opts, clock, capture)?;
                        }
                        c = tls_open(c, &t, opts, old, call.connect_ms, clock)?;
                        c.public = public;
                    }
                    (c, false)
                }
            };
            let mark = if capture { lock(&HEADERS).len() } else { 0 };
            if let Some(mut st) = conn.h2.take() {
                let r = h2::exchange(&mut conn, &mut st, &req, method == "HEAD", reused, clock, capture);
                conn.h2 = Some(st);
                match r {
                    Ok(h) => break (conn, Head { status: h.status, one_one: true, fields: h.fields }),
                    Err(h2::Stop::Fail(e)) => return Err(e),
                    // the server wants HTTP/1.1: the rest of this request is made in it
                    Err(h2::Stop::Old) if !old => old = true,
                    Err(_) => {
                        refused += u32::from(!reused);
                        if refused > MAX_REFUSED {
                            return Err(curl("Failure when receiving data from the peer"));
                        }
                    }
                }
                if capture {
                    lock(&HEADERS).truncate(mark);
                }
                continue;
            }
            if let Err(e) = conn.send(&req, clock) {
                if reused {
                    continue;
                }
                return Err(e);
            }
            let mut got_any = false;
            // one allowance for all of them: interim answers without end are a head without end
            let mut room = MOST_HEAD;
            let mut head = read_head(&mut conn, clock, capture, &mut got_any, &mut room);
            // a 100 Continue (or any 1xx) is followed by the real answer
            while let Ok(h) = &head {
                if (100..200).contains(&h.status) {
                    head = read_head(&mut conn, clock, capture, &mut got_any, &mut room);
                } else {
                    break;
                }
            }
            match head {
                Ok(h) => break (conn, h),
                Err(e) => {
                    if reused && !got_any && !matches!(e, Fail::Sink) && !is_timeout(&e) {
                        if capture {
                            lock(&HEADERS).truncate(mark);
                        }
                        continue;
                    }
                    return Err(e);
                }
            }
        };
        if let Some(j) = jar.as_mut() {
            for v in head.all("set-cookie") {
                j.take_set_cookie(v, &t.host, &t.path);
            }
        }
        let fr = framing(&head, method);
        // libcurl looks at the encodings of an answer that may have a body, and only when the caller asked for some
        let mut decoder = if opts.accept_encoding.is_some() && !matches!(fr, Framing::None) {
            Some(Decoder::new(head.all("content-encoding"), clock.deadline).map_err(undecoded)?)
        } else {
            None
        };
        *version = if conn.h2.is_some() { 2 } else { 1 };
        // what the answer says its body weighs, as sent
        let declared = match &fr {
            Framing::Length(n) => Some(usize::try_from(*n).unwrap_or(usize::MAX)),
            _ => None,
        };
        let fr = if conn.h2.is_some() { Framing::Stream } else { fr };
        let keep = keeps_alive(&head);
        let redirect = opts.follow
            && matches!(head.status, 300 | 301 | 302 | 303 | 307 | 308)
            && head.get("location").is_some_and(|l| !l.is_empty());
        if redirect {
            if redirects >= MAX_REDIRS {
                return Err(curl("Number of redirects hit maximum amount"));
            }
            redirects += 1;
            let loc = String::from_utf8_lossy(head.get("location").unwrap_or(b"/")).into_owned();
            // the answer's own body is read past and dropped, a long one with its connection
            let mut dropped = 0usize;
            let mut drop_body = |piece: &[u8]| {
                dropped = dropped.saturating_add(piece.len());
                dropped <= MOST_DROPPED
            };
            let at_boundary = match (&fr, declared) {
                (Framing::UntilClose, _) => false,
                (_, Some(n)) if n > MOST_DROPPED => false,
                _ => match read_body(&mut conn, fr, clock, capture, &mut drop_body) {
                    Err(Fail::Sink) => false,
                    r => r?,
                },
            };
            if at_boundary && keep && !(via_proxy && t.secure) {
                put_idle(&conn_host, conn_port, trust, conn);
            }
            if !custom_method && method == "POST" && matches!(head.status, 301 | 302 | 303) {
                method = "GET";
                body = None;
            } else if !custom_method && method != "HEAD" && head.status == 303 {
                method = "GET";
                body = None;
            }
            url = resolve_location(&t, &loc).into_bytes();
            continue;
        }
        // before a byte of it is waited for
        if declared.is_some_and(|n| n > call.most) {
            return Err(Fail::TooLarge);
        }
        let mut left = call.most;
        let mut too_large = false;
        let mut within = |out: &[u8]| match left.checked_sub(out.len()) {
            Some(l) => {
                left = l;
                sink(out)
            }
            None => {
                too_large = true;
                false
            }
        };
        let at_boundary = match decoder.as_mut() {
            Some(d) => read_decoded(&mut conn, fr, clock, capture, d, &mut within),
            None => read_body(&mut conn, fr, clock, capture, &mut within),
        };
        if too_large {
            return Err(Fail::TooLarge);
        }
        let at_boundary = at_boundary?;
        if at_boundary && keep && !(via_proxy && t.secure) {
            put_idle(&conn_host, conn_port, trust, conn);
        }
        return Ok(head.status);
    }
}

fn is_timeout(e: &Fail) -> bool {
    matches!(e, Fail::Curl(s) if s == "Timeout was reached")
}

/// A proxy given as "host:port" or "http://host:port"; libcurl's default proxy port is 1080.
fn parse_proxy(p: &[u8]) -> Result<(String, u16), Fail> {
    let text = std::str::from_utf8(p).map_err(|_| curl("Could not resolve proxy name"))?;
    let rest = match text.find("://") {
        Some(i) => {
            if !text[..i].eq_ignore_ascii_case("http") {
                return Err(curl("Unsupported protocol"));
            }
            &text[i + 3..]
        }
        None => text,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if let Some(r6) = authority.strip_prefix('[') {
        let close = r6.find(']').ok_or_else(|| curl("Could not resolve proxy name"))?;
        let port = r6[close + 1..].strip_prefix(':').and_then(|p| p.parse::<u16>().ok()).unwrap_or(1080);
        (r6[..close].to_string(), port)
    } else {
        match authority.rfind(':') {
            Some(i) => (authority[..i].to_string(), authority[i + 1..].parse::<u16>().map_err(|_| curl("Could not resolve proxy name"))?),
            None => (authority.to_string(), 1080),
        }
    };
    if host.is_empty() {
        return Err(curl("Could not resolve proxy name"));
    }
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use super::{base64, parse_target, resolve_location};

    #[test]
    fn base64_of_credentials() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"u:p"), "dTpw");
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn urls_as_libcurl_reads_them() {
        let t = parse_target(b"http://127.0.0.1:8080").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.path.as_str(), t.host_header.as_str()), ("127.0.0.1", 8080, "/", "127.0.0.1:8080"));
        let t = parse_target(b"127.0.0.1:8080/headers?a=1#f").unwrap();
        assert_eq!(t.path, "/headers?a=1");
        let t = parse_target(concat!("http://user:pass", "@", "h/x").as_bytes()).unwrap();
        assert_eq!(t.creds, Some((b"user".to_vec(), b"pass".to_vec())));
        let t = parse_target(b"http://[::1]:81/").unwrap();
        assert_eq!((t.host.as_str(), t.host_header.as_str()), ("::1", "[::1]:81"));
        let t = parse_target(b"https://h/p").map_err(|_| ()).map(|t| (t.secure, t.port, t.host_header, t.absolute));
        assert_eq!(t, Ok((true, 443, String::from("h"), String::from("https://h/p"))));
        let t = parse_target(b"https://h:8443/").map_err(|_| ()).map(|t| (t.port, t.host_header));
        assert_eq!(t, Ok((8443, String::from("h:8443"))));
        assert!(parse_target(b"ftp://h/").is_err());
        if let Ok(b) = parse_target(b"https://s/a/b") {
            assert_eq!(resolve_location(&b, "/x"), "https://s/x");
            assert_eq!(resolve_location(&b, "//o/y"), "https://o/y");
        }
        assert!(parse_target(b"http://h/a b").is_err());
        let t = parse_target(b"http://h:9/a/b?q").unwrap();
        assert_eq!(resolve_location(&t, "/redirect/2"), "http://h:9/redirect/2");
        assert_eq!(resolve_location(&t, "c"), "http://h:9/a/c");
        assert_eq!(resolve_location(&t, "http://o/x"), "http://o/x");
    }

    use super::{Call, Fail, last_headers, perform, REUSES};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::Ordering;

    /// The limit of the calls below. A number of its own: stz_reactor compiles this file too, and has no http.rs.
    const MOST: usize = 4 * 1024 * 1024;

    /// A small server on 127.0.0.1 for the client's own tests: canned answers by path, one thread per connection,
    /// serving several requests on a connection while the answer keeps it alive.
    fn server() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut c = c;
                    loop {
                        let mut req = Vec::new();
                        let mut b = [0u8; 4096];
                        let head_end = loop {
                            if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                                break i + 4;
                            }
                            match c.read(&mut b) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => req.extend_from_slice(&b[..n]),
                            }
                        };
                        let head = String::from_utf8_lossy(&req[..head_end]).to_string();
                        let clen = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        while req.len() < head_end + clen {
                            match c.read(&mut b) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => req.extend_from_slice(&b[..n]),
                            }
                        }
                        let body = req[head_end..].to_vec();
                        let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                        let answer: Vec<u8> = match path.as_str() {
                            "/keep" => b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nkept".to_vec(),
                            "/chunked" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\nX-T: t\r\n\r\n".to_vec(),
                            "/hop" => b"HTTP/1.1 302 Found\r\nLocation: /keep\r\nContent-Length: 0\r\n\r\n".to_vec(),
                            "/echo" => {
                                let mut a = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                                a.extend_from_slice(&body);
                                a
                            }
                            "/slow" => {
                                std::thread::sleep(std::time::Duration::from_millis(800));
                                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow".to_vec()
                            }
                            _ => b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
                        };
                        if c.write_all(&answer).is_err() {
                            return;
                        }
                        if !path.starts_with("/keep") && path != "/chunked" && path != "/hop" {
                            return;
                        }
                    }
                });
            }
        });
        port
    }

    /// The captured headers and the counts belong to the process: the tests that make requests take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A server on 127.0.0.1 that answers every request with a redirect to `to`.
    fn redirector(to: String) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let _ = c.read(&mut [0u8; 4096]);
                let _ = c.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            }
        });
        port
    }

    fn ask(url: &str, opts: &str) -> String {
        let r = run(&Call { opts: opts.as_bytes(), ..call(0, url.as_bytes(), b"", 5000) });
        match r.0 {
            Ok(s) => format!("{s} {}", String::from_utf8_lossy(&r.1)),
            Err(Fail::Curl(w)) => w,
            Err(e) => format!("{e:?}"),
        }
    }

    #[test]
    fn a_request_for_public_addresses_stays_out_of_this_machine() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        let (a, b) = (server(), server());
        let no = super::NOT_PUBLIC;
        assert_eq!(ask(&format!("http://127.0.0.1:{a}/keep"), ""), "200 kept", "the server answers");
        // the connection just kept is private: it is not taken
        for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]", "0.0.0.0"] {
            assert_eq!(ask(&format!("http://{host}:{a}/keep"), "public=1"), no, "{host}");
        }
        // other spellings of 127.0.0.1: some resolvers read them and some do not, and neither way is a connection made
        for host in ["2130706433", "0x7f.1", "127.1", "0177.0.0.1"] {
            let r = ask(&format!("http://{host}:{a}/keep"), "public=1");
            assert!(r == no || r == "Could not resolve hostname", "{host}: {r}");
        }
        // the one place, its own redirect, another port, and a redirect to another port
        let home = format!("public=1\npublicexcept=127.0.0.1:{a}");
        assert_eq!(ask(&format!("http://127.0.0.1:{a}/keep"), &home), "200 kept");
        assert_eq!(ask(&format!("http://127.0.0.1:{a}/hop"), &home), "200 kept");
        assert_eq!(ask(&format!("http://127.0.0.1:{b}/keep"), &home), no);
        let c = redirector(format!("http://127.0.0.1:{a}/keep"));
        let away = format!("http://127.0.0.1:{c}/");
        assert_eq!(ask(&away, ""), "200 kept", "the redirect works");
        assert_eq!(ask(&away, &format!("public=1\npublicexcept=127.0.0.1:{c}")), no, "sent to another port");
        // fail closed
        assert_eq!(ask(&format!("http://127.0.0.1:{a}/keep"), "public=1\npublic=0"), no);
        for bad in ["public=yes", "public=", "publicexcept=127.0.0.1:80", "public=1\npublicexcept=127.0.0.1", "public=1\npublicexcept=a:1\npublicexcept=b:2"] {
            assert!(ask(&format!("http://127.0.0.1:{a}/keep"), bad).starts_with("the option public"), "{bad}");
        }
        assert_eq!(ask(&format!("http://127.0.0.1:{a}/keep"), "public=1\nproxy=127.0.0.1:1"), "public addresses only: not through a proxy");
    }

    fn call<'a>(method: i32, url: &'a [u8], body: &'a [u8], request_ms: u32) -> Call<'a> {
        Call { method, url, ct: b"", body, headers: b"", connect_ms: 2000, request_ms, opts: b"", most: MOST, download: false }
    }

    fn run(c: &Call) -> (Result<i64, Fail>, Vec<u8>) {
        let mut out = Vec::new();
        let mut sink = |p: &[u8]| {
            out.extend_from_slice(p);
            true
        };
        let r = perform(c, &mut sink);
        (r, out)
    }

    /// One answer with these headers and body, given in pieces, then the connection closed.
    fn once(head: &str, pieces: Vec<Vec<u8>>) -> (u16, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let head = head.to_string();
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut req = Vec::new();
            let mut b = [0u8; 4096];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = c.read(&mut b).unwrap();
                req.extend_from_slice(&b[..n]);
            }
            let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{head}\r\n").as_bytes());
            for p in pieces {
                if c.write_all(&p).is_err() {
                    break;
                }
            }
            String::from_utf8_lossy(&req).into_owned()
        });
        (port, h)
    }

    #[test]
    fn an_encoded_answer_is_decoded_only_when_asked() {
        let _turn = super::lock(&TURN);
        let gz: Vec<u8> = vec![31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 203, 72, 205, 201, 201, 7, 0, 134, 166, 16, 54, 5, 0, 0, 0];
        let ask = |opts: &[u8], head: &str, pieces: Vec<Vec<u8>>| {
            let (port, h) = once(head, pieces);
            let url = format!("http://127.0.0.1:{port}/");
            let (r, b) = run(&Call { opts, ..call(0, url.as_bytes(), b"", 0) });
            (r.map_err(|e| format!("{e:?}")), b, h.join().unwrap())
        };
        let len = format!("Content-Encoding: gzip\r\nContent-Length: {}\r\n", gz.len());
        // not asked for: as it came
        let (r, b, req) = ask(b"", &len, vec![gz.clone()]);
        assert_eq!((r, b), (Ok(200), gz.clone()));
        assert!(!req.contains("Accept-Encoding"), "{req}");
        // asked for with no value: every encoding is named, and the body is read
        let (r, b, req) = ask(b"acceptencoding=", &len, vec![gz.clone()]);
        assert_eq!((r, b.as_slice()), (Ok(200), &b"hello"[..]));
        assert!(req.contains("\r\nAccept-Encoding: deflate, gzip\r\n"), "{req}");
        // chunked, the stream cut across two chunks
        let chunk = |d: &[u8]| [format!("{:x}\r\n", d.len()).as_bytes(), d, b"\r\n"].concat();
        let pieces = vec![chunk(&gz[..9]), chunk(&gz[9..]), b"0\r\n\r\n".to_vec()];
        let (r, b, req) = ask(b"acceptencoding=gzip", "content-encoding: GZIP\r\nTransfer-Encoding: chunked\r\n", pieces);
        assert_eq!((r, b.as_slice()), (Ok(200), &b"hello"[..]));
        assert!(req.contains("\r\nAccept-Encoding: gzip\r\n"), "{req}");
        // until the connection closes, and the stream is short of its end
        let (r, _, _) = ask(b"acceptencoding=", "Content-Encoding: gzip\r\n", vec![gz[..12].to_vec()]);
        assert!(r.unwrap_err().contains("Unrecognized or bad HTTP Content"));
    }

    #[test]
    fn a_small_answer_may_not_grow_without_end() {
        let _turn = super::lock(&TURN);
        // python -I: zlib.compressobj(9, DEFLATED, -15) over 1 MiB of zeros with a full flush, 1,037 bytes; 80 of them
        // after a gzip header: 82,970 bytes that hold 80 MiB
        let unit = [&[236, 193, 49, 1, 0, 0, 0, 194, 160, 245, 79, 109, 8, 95, 160][..], &[0u8; 1016][..], &[62, 3, 0, 0, 255, 255][..]].concat();
        let bomb = [&[31u8, 139, 8, 0, 0, 0, 0, 0, 2, 255][..], &unit.repeat(80)[..]].concat();
        assert_eq!(bomb.len(), 82_970);
        let (port, h) = once("Content-Encoding: gzip\r\n", vec![bomb]);
        let url = format!("http://127.0.0.1:{port}/");
        let (r, b) = run(&Call { opts: b"acceptencoding=", ..call(0, url.as_bytes(), b"", 0) });
        assert!(matches!(r, Err(Fail::TooLarge)), "{r:?}");
        assert!(b.len() <= MOST);
        h.join().unwrap();
    }

    #[test]
    fn a_plain_answer_stops_at_the_limit_too() {
        let _turn = super::lock(&TURN);
        for (more, taken) in [(0, true), (1, false)] {
            let (port, h) = once("", vec![vec![b'x'; MOST + more]]);
            let url = format!("http://127.0.0.1:{port}/");
            let (r, b) = run(&call(0, url.as_bytes(), b"", 0));
            assert_eq!(r.is_ok(), taken, "{r:?}");
            assert!(!taken || b.len() == MOST);
            assert!(b.len() <= MOST);
            // the server may still be writing what is no longer read
            let _ = h.join();
        }
    }

    #[test]
    fn requests_against_a_loopback_server() {
        let _turn = super::lock(&TURN);
        let port = server();
        let u = |p: &str| format!("http://127.0.0.1:{port}{p}");
        let url = u("/");
        let (r, b) = run(&call(0, url.as_bytes(), b"", 0));
        assert_eq!((r.unwrap(), b.as_slice()), (200, &b"ok"[..]));
        assert_eq!(last_headers(), b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n");
        let url = u("/echo");
        let (r, b) = run(&call(1, url.as_bytes(), b"payload", 0));
        assert_eq!((r.unwrap(), b.as_slice()), (200, &b"payload"[..]));
        let url = u("/chunked");
        let (r, b) = run(&call(0, url.as_bytes(), b"", 0));
        assert_eq!((r.unwrap(), b.as_slice()), (200, &b"abcde"[..]));
        let url = u("/hop");
        let (r, b) = run(&call(0, url.as_bytes(), b"", 0));
        assert_eq!((r.unwrap(), b.as_slice()), (200, &b"kept"[..]));
        let before = REUSES.load(Ordering::Relaxed);
        let url = u("/keep");
        let (r, _) = run(&call(0, url.as_bytes(), b"", 0));
        assert_eq!(r.unwrap(), 200);
        assert_eq!(REUSES.load(Ordering::Relaxed), before + 1, "the kept connection is reused");
        let url = u("/slow");
        let (r, _) = run(&call(0, url.as_bytes(), b"", 200));
        assert!(matches!(r, Err(Fail::Curl(ref s)) if s == "Timeout was reached"), "{r:?}");
        let (r, _) = run(&call(0, b"http://127.0.0.1:1/", b"", 0));
        assert!(matches!(r, Err(Fail::Curl(_))));
    }

    // ---- heads and lines without end (RADAR-READBOUND-01) ----

    /// Sends `first`, then `more` without end; the client must give up by itself, well before its own timeout.
    fn gives_up(first: &'static [u8], more: &'static [u8]) {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b);
            let _ = s.write_all(first);
            let piece: Vec<u8> = more.iter().copied().cycle().take(more.len() * (65536 / more.len()).max(1)).collect();
            let mut sent = 0usize;
            while sent < 24 << 20 && s.write_all(&piece).is_ok() {
                sent += piece.len();
            }
            sent
        });
        let t = std::time::Instant::now();
        let mut n = 0usize;
        let u = format!("http://127.0.0.1:{port}/");
        let call = Call { method: 0, url: u.as_bytes(), ct: b"", body: b"", headers: b"", connect_ms: 2000, request_ms: 20_000, opts: b"", most: MOST, download: false };
        let r = perform(&call, &mut |p: &[u8]| {
            n += p.len();
            true
        });
        assert!(r.is_err(), "an answer without end was taken");
        assert!(t.elapsed() < std::time::Duration::from_secs(4), "{:?}", t.elapsed());
        let sent = h.join().unwrap();
        assert!(sent < 8 << 20, "{sent} bytes were taken");
    }

    #[test]
    fn a_head_without_end_is_given_up() {
        gives_up(b"HTTP/1.1 200 OK\r\n", b"X-More: 01234567890123456789012345678901234567890123456789\r\n");
    }

    #[test]
    fn a_header_line_without_end_is_given_up() {
        gives_up(b"HTTP/1.1 200 OK\r\nX-Long: ", b"0123456789abcdef");
    }

    #[test]
    fn interim_answers_without_end_are_given_up() {
        gives_up(b"", b"HTTP/1.1 100 Continue\r\n\r\n");
    }

    #[test]
    fn a_chunk_size_without_end_is_given_up() {
        gives_up(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=", b"0123456789abcdef");
    }

    #[test]
    fn trailers_without_end_are_given_up() {
        gives_up(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n", b"X-More: 0123456789\r\n");
    }

    #[test]
    fn a_declared_length_over_the_limit_is_refused_at_once() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let port = says(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 9000000000\r\n\r\nfew".to_vec()]);
        let t = std::time::Instant::now();
        assert!(matches!(asks(port), Err(Fail::TooLarge)));
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "{:?}", t.elapsed());
    }

    #[test]
    fn a_redirect_with_a_long_body_is_followed_without_it() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec();
        for h in ["Content-Length: 9000000000", "Transfer-Encoding: chunked"] {
            let mut hop = format!("HTTP/1.1 302 Found\r\nLocation: /b\r\n{h}\r\n\r\n8000000\r\n").into_bytes();
            hop.extend_from_slice(&vec![b'x'; 3 << 20]);
            let port = says(vec![hop, ok.clone()]);
            let t = std::time::Instant::now();
            assert!(matches!(asks(port), Ok(200)), "{h}");
            assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
        }
    }

    /// A server that gives each connection one of `answers`, in turn, and then says nothing more and does not hang up.
    fn says(answers: Vec<Vec<u8>>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for a in answers {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0u8; 4096]);
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                let mut back = s.try_clone().unwrap();
                open.push(s);
                std::thread::spawn(move || back.write_all(&a));
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        });
        port
    }

    fn asks(port: u16) -> Result<i64, Fail> {
        let u = format!("http://127.0.0.1:{port}/");
        let call = Call { method: 0, url: u.as_bytes(), ct: b"", body: b"", headers: b"", connect_ms: 2000, request_ms: 4000, opts: b"", most: MOST, download: false };
        perform(&call, &mut |_: &[u8]| true).map(i64::from)
    }
}
