//! The pool's one job kind, 0: an HTTP GET, written on std::net for the job pool.zig gives Zig's `std.http.Client`.
//!
//! It answers what `client.fetch(.{ .method = .GET, .location = .{ .url = .. } })` answers: the response's status and
//! its whole body, after following up to three redirects; anything that goes wrong -- a URL that does not parse, a
//! scheme other than http, a connection refused, a response that cannot be read -- is a transport error. Unlike
//! Zig's it has limits (RADAR-READBOUND-01): ten seconds to connect, two minutes in all, and 16 MB for an answer once
//! inflated, and says so past it. Without them a server that never ended held its worker, or took the memory.
//!
//! As Zig's client (POOL-HTTPS-01): https (and wss) runs over TLS -- here the vendored Mbed TLS through stz_tls, the
//! server's certificate checked against the operating system's trust store and its host name, as std.crypto.tls
//! checks it against the bundle std rescans from the system; it asks for `accept-encoding: gzip, deflate` and inflates
//! a body so encoded (here through the vendored zlib), refusing any other content-encoding; and a URL's user
//! information is sent as `authorization: Basic`, the base64 of the user and password as written in the URL.
//!
//! Differences from Zig's client, each named in the group's report:
//! * a response's head may be up to 64 KiB;
//! * a user or password longer than 255 bytes is sent whole, where Zig's fixed buffer stops the host.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// The redirects Zig's fetch follows for a GET (`@enumFromInt(3)`); one more is an error.
const MAX_REDIRECTS: u32 = 3;
const MAX_HEAD: usize = 64 * 1024;
/// The most bytes an answer may hold, inflated: a WebSocket message's limit. The frozen guard takes 5,000,000.
const MOST_BODY: usize = 16 * 1024 * 1024;
const CONNECT_TIME: Duration = Duration::from_secs(10);
const WHOLE_TIME: Duration = Duration::from_secs(120);

/// Why a request got no answer.
enum Stop {
    Failed,
    TooLarge,
}

impl From<()> for Stop {
    fn from((): ()) -> Stop {
        Stop::Failed
    }
}

/// Runs the GET of `url`: the status and the body, or -1 and why (-2 is the poll's own word for a job it does not hold).
pub fn get(url: &[u8]) -> (i32, Vec<u8>) {
    get_within(url, WHOLE_TIME)
}

fn get_within(url: &[u8], time: Duration) -> (i32, Vec<u8>) {
    match fetch(url, Instant::now() + time) {
        Ok((status, body)) => (i32::from(status), body),
        Err(Stop::Failed) => (-1, b"transport error".to_vec()),
        Err(Stop::TooLarge) => (-1, b"the answer is larger than 16 MB".to_vec()),
    }
}

struct Target {
    secure: bool,
    /// `authorization: Basic ...` from the URL's user information
    basic: Option<String>,
    host: String,
    port: u16,
    /// the Host header: the host, and the port when the URL names one
    authority: String,
    /// the path and query, at least "/"
    path: String,
}

fn parse_url(raw: &[u8]) -> Option<Target> {
    let url = std::str::from_utf8(raw).ok()?;
    if url.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let mut sc = scheme.chars();
    if !sc.next().is_some_and(|c| c.is_ascii_alphabetic())
        || !sc.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let secure = scheme == "https" || scheme == "wss";
    if !secure && scheme != "http" && scheme != "ws" {
        // any other scheme is not HTTP
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let tail = &rest[end..];
    let tail = tail.split('#').next().unwrap_or("");
    let path = if tail.is_empty() {
        String::from("/")
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };
    // user information: Zig's Uri splits it at its first ':' and std.http writes each part as written in the URL
    let mut basic = None;
    let mut authority = authority;
    if let Some(at) = authority.rfind('@') {
        let info = &authority[..at];
        let (user, password) = info.split_once(':').unwrap_or((info, ""));
        basic = Some(format!("Basic {}", base64(format!("{user}:{password}").as_bytes())));
        authority = &authority[at + 1..];
    }
    let (host, port_text) = if let Some(v6) = authority.strip_prefix('[') {
        let close = v6.find(']')?;
        let after = &v6[close + 1..];
        let port = if after.is_empty() { None } else { Some(after.strip_prefix(':')?) };
        (&v6[..close], port)
    } else {
        match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = match port_text {
        None | Some("") => {
            if secure {
                443
            } else {
                80
            }
        }
        Some(p) => p.parse::<u16>().ok()?,
    };
    Some(Target { secure, basic, host: host.to_string(), port, authority: authority.to_string(), path })
}

/// The URL a redirect's Location names, from the URL that answered it.
fn resolve(base: &Target, location: &str) -> String {
    if let Some((scheme, _)) = location.split_once("://") {
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return location.to_string();
        }
    }
    let scheme = if base.secure { "https" } else { "http" };
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        return format!("{scheme}://{}{}", base.authority, location);
    }
    let path = base.path.split('?').next().unwrap_or("/");
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    format!("{scheme}://{}{}{}", base.authority, dir, location)
}

fn fetch(url: &[u8], end: Instant) -> Result<(u16, Vec<u8>), Stop> {
    let mut target = parse_url(url).ok_or(())?;
    let mut redirects_left = MAX_REDIRECTS;
    loop {
        let (status, location, body) = one_request(&target, end)?;
        if (300..400).contains(&status) && status != 304 {
            if redirects_left == 0 {
                return Err(Stop::Failed);
            }
            redirects_left -= 1;
            let next = resolve(&target, &location.ok_or(())?);
            target = parse_url(next.as_bytes()).ok_or(())?;
            continue;
        }
        return Ok((status, body));
    }
}

/// What is left before `end`; none left is a failure.
fn left(end: Instant) -> Result<Duration, ()> {
    end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(())
}

fn connect(t: &Target, end: Instant) -> Result<Stream, ()> {
    let addrs = (t.host.as_str(), t.port).to_socket_addrs().map_err(|_| ())?;
    for a in addrs {
        if let Ok(s) = TcpStream::connect_timeout(&a, left(end)?.min(CONNECT_TIME)) {
            if !t.secure {
                return Ok(Stream::Plain(s));
            }
            // as std.http.Client: the certificate checked against the system's roots and the host name
            let conf = tls_config()?;
            return conf.connect(s, &t.host, Some(end), &|| false).map(|t| Stream::Tls(Box::new(t))).map_err(|_| ());
        }
    }
    Err(())
}

/// The client configuration every https GET of the library shares: the system's roots are read once, as std.http's
/// client rescans them once.
fn tls_config() -> Result<stz_tls::Config, ()> {
    static CONF: std::sync::Mutex<Option<stz_tls::Config>> = std::sync::Mutex::new(None);
    let mut c = CONF.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(conf) = c.as_ref() {
        return Ok(conf.clone());
    }
    let mut b = stz_tls::Builder::client(b"softanza-pool").map_err(|_| ())?;
    b.verify(stz_tls::Verify::System).map_err(|_| ())?;
    let conf = b.done();
    *c = Some(conf.clone());
    Ok(conf)
}

/// The socket, or a TLS session over it.
enum Stream {
    Plain(TcpStream),
    Tls(Box<stz_tls::Session>),
}

/// The bytes of one connection, read as they are needed.
struct Wire {
    s: Stream,
    buf: Vec<u8>,
    pos: usize,
    /// when the whole request ends
    end: Instant,
}

impl Wire {
    /// Reads more; false at the end of the stream.
    fn fill(&mut self) -> Result<bool, ()> {
        let mut tmp = [0u8; 16384];
        let n = match &mut self.s {
            Stream::Plain(s) => {
                s.set_read_timeout(Some(left(self.end)?)).map_err(|_| ())?;
                s.read(&mut tmp).map_err(|_| ())?
            }
            Stream::Tls(t) => match t.read(&mut tmp, Some(self.end)) {
                Ok(n) => n,
                // allow_truncation_attacks = true: an end without close_notify is the end
                Err(stz_tls::ReadError::Closed) => 0,
                Err(_) => return Err(()),
            },
        };
        if n == 0 {
            return Ok(false);
        }
        self.buf.extend_from_slice(&tmp[..n]);
        Ok(true)
    }

    /// The next line, without its line end.
    fn line(&mut self) -> Result<Vec<u8>, ()> {
        loop {
            if let Some(i) = self.buf[self.pos..].iter().position(|&b| b == b'\n') {
                let mut l = self.buf[self.pos..self.pos + i].to_vec();
                self.pos += i + 1;
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
                return Ok(l);
            }
            if self.buf.len() - self.pos > MAX_HEAD || !self.fill()? {
                return Err(());
            }
        }
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, ()> {
        while self.buf.len() - self.pos < n {
            if !self.fill()? {
                return Err(());
            }
        }
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(out)
    }

    fn rest(&mut self) -> Result<Vec<u8>, Stop> {
        while self.fill()? {
            if self.buf.len() - self.pos > MOST_BODY {
                return Err(Stop::TooLarge);
            }
        }
        Ok(self.buf[self.pos..].to_vec())
    }
}

/// One GET: the status, the Location header, the body.
fn one_request(t: &Target, end: Instant) -> Result<(u16, Option<String>, Vec<u8>), Stop> {
    let mut s = connect(t, end)?;
    let auth = t.basic.as_ref().map(|b| format!("authorization: {b}\r\n")).unwrap_or_default();
    let req = format!(
        "GET {} HTTP/1.1\r\nhost: {}\r\nuser-agent: stz_pool\r\n{auth}accept-encoding: gzip, deflate\r\nconnection: close\r\n\r\n",
        t.path, t.authority
    );
    match &mut s {
        Stream::Plain(p) => {
            p.set_write_timeout(Some(left(end)?)).map_err(|_| ())?;
            p.write_all(req.as_bytes()).map_err(|_| ())?;
        }
        Stream::Tls(x) => x.write_all(req.as_bytes(), Some(end)).map_err(|_| ())?,
    }
    let mut w = Wire { s, buf: Vec::new(), pos: 0, end };

    // the status line: HTTP/1.0 or HTTP/1.1, a space, three digits
    let first = w.line()?;
    if first.len() < 12 || !(first.starts_with(b"HTTP/1.0 ") || first.starts_with(b"HTTP/1.1 ")) {
        return Err(Stop::Failed);
    }
    let digits = &first[9..12];
    if !digits.iter().all(u8::is_ascii_digit) {
        return Err(Stop::Failed);
    }
    let status = digits.iter().fold(0u16, |acc, d| acc * 10 + u16::from(d - b'0'));

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    let mut location: Option<String> = None;
    // the body's encoding: None identity, Some(window bits) for zlib's inflateInit2 (31 gzip, 15 deflate)
    let mut encoding: Option<i32> = None;
    let mut head_bytes = first.len();
    loop {
        let l = w.line()?;
        head_bytes += l.len() + 2;
        if head_bytes > MAX_HEAD {
            return Err(Stop::Failed);
        }
        if l.is_empty() {
            break;
        }
        let text = std::str::from_utf8(&l).map_err(|_| ())?;
        let Some((name, value)) = text.split_once(':') else { return Err(Stop::Failed) };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "content-length" => {
                let n = value.parse::<usize>().map_err(|_| ())?;
                if content_length.is_some_and(|c| c != n) {
                    return Err(Stop::Failed);
                }
                content_length = Some(n);
            }
            "transfer-encoding" => {
                let v = value.to_ascii_lowercase();
                if v == "chunked" {
                    chunked = true;
                } else if v != "identity" {
                    return Err(Stop::Failed);
                }
            }
            "content-encoding" => {
                // std.http: one encoding, named exactly; it must be one the request accepted (gzip, deflate)
                if encoding.is_some() {
                    return Err(Stop::Failed);
                }
                encoding = match value {
                    "gzip" | "x-gzip" => Some(31),
                    "deflate" => Some(15),
                    "identity" => None,
                    _ => return Err(Stop::Failed),
                };
            }
            "location" => location = Some(value.to_string()),
            _ => {}
        }
    }

    // a 1xx, 204 or 304 response ends at its head
    if (100..200).contains(&status) || status == 204 || status == 304 {
        return Ok((status, location, Vec::new()));
    }
    let body = if chunked {
        let mut body = Vec::new();
        loop {
            let size_line = w.line()?;
            let size_text = std::str::from_utf8(&size_line).map_err(|_| ())?;
            let hex = size_text.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| ())?;
            if size == 0 {
                // the trailer, up to its empty line, with the room of a head
                let mut room = MAX_HEAD;
                loop {
                    let l = w.line()?;
                    if l.is_empty() {
                        break;
                    }
                    room = room.checked_sub(l.len() + 2).ok_or(Stop::Failed)?;
                }
                break;
            }
            if size > MOST_BODY - body.len() {
                return Err(Stop::TooLarge);
            }
            body.extend_from_slice(&w.take(size)?);
            if !w.line()?.is_empty() {
                return Err(Stop::Failed);
            }
        }
        body
    } else if let Some(n) = content_length {
        // before a byte of it is waited for
        if n > MOST_BODY {
            return Err(Stop::TooLarge);
        }
        w.take(n)?
    } else {
        w.rest()?
    };
    let body = match encoding {
        Some(bits) => inflate(&body, bits)?,
        None => body,
    };
    Ok((status, location, body))
}

/// The whole body inflated by zlib: `bits` 31 reads gzip (its CRC and size checked), 15 the zlib format of HTTP's
/// deflate. Failed for bytes that are not a whole stream of that format, TooLarge as soon as it holds too much.
fn inflate(data: &[u8], bits: i32) -> Result<Vec<u8>, Stop> {
    use crate::zffi;
    let mut z = Box::new(zffi::ZStream::zeroed());
    let size = std::ffi::c_int::try_from(size_of::<zffi::ZStream>()).map_err(|_| Stop::Failed)?;
    // SAFETY: z is a zeroed z_stream at a stable address; the version is zlib's own.
    if unsafe { zffi::inflateInit2_(&mut *z, bits, zffi::zlibVersion(), size) } != zffi::Z_OK {
        return Err(Stop::Failed);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    z.next_in = data.as_ptr();
    let ok = match std::ffi::c_uint::try_from(data.len()) {
        Err(_) => false,
        Ok(n) => {
            z.avail_in = n;
            loop {
                z.next_out = chunk.as_mut_ptr();
                z.avail_out = std::ffi::c_uint::try_from(chunk.len()).unwrap_or(0);
                // SAFETY: next_in and next_out name live buffers of the lengths given
                let rc = unsafe { zffi::inflate(&mut *z, 0) };
                let produced = chunk.len() - usize::try_from(z.avail_out).unwrap_or(0);
                out.extend_from_slice(&chunk[..produced]);
                if out.len() > MOST_BODY {
                    break false;
                }
                if rc == zffi::Z_STREAM_END {
                    break true;
                }
                // input used up before the stream's end, or an error: not a whole stream
                if rc != zffi::Z_OK || (z.avail_in == 0 && produced == 0) {
                    break false;
                }
            }
        }
    };
    // SAFETY: z was started by inflateInit2_ and is ended once.
    unsafe { zffi::inflateEnd(&mut *z) };
    if out.len() > MOST_BODY {
        return Err(Stop::TooLarge);
    }
    if ok { Ok(out) } else { Err(Stop::Failed) }
}

/// Standard base64 with padding, as std.base64.standard writes it.
fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= c.len() {
                out.push(char::from(T[usize::try_from((n >> (18 - 6 * i)) & 63).unwrap_or(0)]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::get;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A server on 127.0.0.1 that answers each of `replies` to one connection, in turn.
    fn serve(replies: Vec<Vec<u8>>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for r in replies {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                s.write_all(&r).unwrap();
            }
        });
        port
    }

    fn url(port: u16, path: &str) -> Vec<u8> {
        format!("http://127.0.0.1:{port}{path}").into_bytes()
    }

    #[test]
    fn content_length_chunked_and_close() {
        let p = serve(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".to_vec()]);
        assert_eq!(get(&url(p, "/")), (200, b"hello".to_vec()));
        let p = serve(vec![b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n".to_vec()]);
        assert_eq!(get(&url(p, "/x?q=1")), (404, b"abcde".to_vec()));
        let p = serve(vec![b"HTTP/1.0 200 OK\r\n\r\nto the end".to_vec()]);
        assert_eq!(get(&url(p, "/")), (200, b"to the end".to_vec()));
    }

    #[test]
    fn redirects_up_to_three() {
        let r = |loc: &str| format!("HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\n\r\n").into_bytes();
        let p = serve(vec![r("/b"), r("c"), r("/d"), b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()]);
        assert_eq!(get(&url(p, "/a")), (200, b"ok".to_vec()));
        let p = serve(vec![r("/b"), r("/c"), r("/d"), r("/e")]);
        assert_eq!(get(&url(p, "/a")).0, -1);
    }

    #[test]
    fn gzip_and_deflate_bodies_are_inflated_and_others_refused() {
        let gz: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 203, 72, 205, 201, 201, 87, 72, 175, 202, 44, 0, 0, 25, 106, 210, 223, 10, 0, 0, 0];
        let zl: &[u8] = &[120, 156, 203, 72, 205, 201, 201, 87, 72, 73, 77, 203, 73, 44, 73, 5, 0, 35, 12, 5, 10];
        let reply = |enc: &str, body: &[u8]| {
            let mut r = format!("HTTP/1.1 200 OK\r\nContent-Encoding: {enc}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            r.extend_from_slice(body);
            r
        };
        let p = serve(vec![reply("gzip", gz), reply("deflate", zl), reply("br", b"x"), reply("gzip", b"not gzip")]);
        assert_eq!(get(&url(p, "/")), (200, b"hello gzip".to_vec()));
        assert_eq!(get(&url(p, "/")), (200, b"hello deflate".to_vec()));
        assert_eq!(get(&url(p, "/")).0, -1);
        assert_eq!(get(&url(p, "/")).0, -1);
    }

    #[test]
    fn user_information_goes_as_basic_and_the_request_asks_for_gzip_and_deflate() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        let u = format!("http://user:pass{}127.0.0.1:{port}/", char::from(64));
        assert_eq!(get(u.as_bytes()).0, 200);
        let req = seen.join().unwrap_or_default();
        assert!(req.contains("authorization: Basic dXNlcjpwYXNz\r\n"), "{req}");
        assert!(req.contains("accept-encoding: gzip, deflate\r\n"), "{req}");
        assert_eq!(super::base64(b"u%40x:"), "dSU0MHg6");
    }

    #[test]
    fn transport_errors() {
        for u in [&b"not a url"[..], b"bad1", b"ftp://127.0.0.1/x", b"https://127.0.0.1:1/", b"http://", b"http://u@127.0.0.1:1/"] {
            assert_eq!(get(u), (-1, b"transport error".to_vec()), "{}", String::from_utf8_lossy(u));
        }
    }

    // ---- a server that says more than is there, or sends without end (RADAR-READBOUND-01) ----

    use std::time::{Duration, Instant};

    /// A server that sends `first`, then `more` again and again, and keeps the connection open. Answers its port and
    /// how many bytes of `more` it could send.
    fn hostile(first: &[u8], more: &[u8], times: usize) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let sent = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (first, more, count) = (first.to_vec(), more.to_vec(), sent.clone());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(&first);
            for _ in 0..times {
                if s.write_all(&more).is_err() {
                    return;
                }
                count.fetch_add(more.len(), std::sync::atomic::Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_secs(4));
        });
        (port, sent)
    }

    fn refused_fast(first: &[u8], more: &[u8], times: usize) {
        let (p, sent) = hostile(first, more, times);
        let t = Instant::now();
        let (status, body) = get(&url(p, "/"));
        assert!(status < 0, "status {status}, {} bytes", body.len());
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        let n = sent.load(std::sync::atomic::Ordering::SeqCst);
        assert!(n < 24 << 20, "{n} bytes were taken");
    }

    #[test]
    fn a_declared_length_over_the_limit_is_refused_at_once() {
        refused_fast(b"HTTP/1.1 200 OK\r\nContent-Length: 9000000000\r\n\r\nfew", b"", 0);
    }

    #[test]
    fn a_chunk_over_the_limit_is_refused_at_once() {
        refused_fast(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nfffffff0\r\nfew", b"", 0);
    }

    #[test]
    fn a_body_without_end_stops_at_the_limit() {
        refused_fast(b"HTTP/1.0 200 OK\r\n\r\n", &[b'x'; 65536], 640);
        let mut c = b"10000\r\n".to_vec();
        c.extend_from_slice(&[b'x'; 65536]);
        c.extend_from_slice(b"\r\n");
        refused_fast(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n", &c, 640);
    }

    #[test]
    fn a_trailer_without_end_stops() {
        refused_fast(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n", b"X-More: 0123456789012345678901234567890123456789\r\n", 800_000);
    }

    /// `n` zero bytes in the zlib format, 160 times smaller: one literal, then repeats of 258 from distance 1.
    fn bomb(n: usize) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let (mut acc, mut bits) = (0u32, 0u32);
        let mut put = |v: u32, len: u32, out: &mut Vec<u8>| {
            for i in 0..len {
                acc |= ((v >> i) & 1) << bits;
                bits += 1;
                if bits == 8 {
                    out.push(u8::try_from(acc).unwrap());
                    acc = 0;
                    bits = 0;
                }
            }
        };
        // a final block, fixed codes; a code goes in from its highest bit, so it is written reversed
        put(0b011, 3, &mut out);
        put(0b0000_1100, 8, &mut out);
        let times = (n - 1) / 258;
        for _ in 0..times {
            put(0b1010_0011, 8, &mut out);
            put(0, 5, &mut out);
        }
        put(0, 7, &mut out);
        put(0, 7, &mut out);
        let made = u32::try_from((times * 258 + 1) % 65521).unwrap();
        out.extend_from_slice(&((made << 16) | 1).to_be_bytes());
        out
    }

    #[test]
    fn a_small_body_that_inflates_past_the_limit_is_refused() {
        let answer = |n: usize| {
            let b = bomb(n);
            let mut a = format!("HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nContent-Length: {}\r\n\r\n", b.len()).into_bytes();
            a.extend_from_slice(&b);
            a
        };
        let (status, body) = get(&url(serve(vec![answer(1 << 20)]), "/"));
        assert_eq!((status, body.len() > 1_000_000), (200, true));
        let small = answer(200 << 20);
        assert!(small.len() < 2 << 20, "{}", small.len());
        assert_eq!(get(&url(serve(vec![small]), "/")), (-1, b"the answer is larger than 16 MB".to_vec()));
    }

    #[test]
    fn a_server_that_never_answers_is_left() {
        let (p, _) = hostile(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel", b"", 0);
        let t = Instant::now();
        assert_eq!(super::get_within(&url(p, "/"), Duration::from_millis(400)).0, -1);
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn an_answer_of_exactly_the_limit_is_taken() {
        let mut a = b"HTTP/1.1 200 OK\r\nContent-Length: 16777216\r\n\r\n".to_vec();
        a.extend_from_slice(&vec![b'x'; 16 << 20]);
        assert_eq!(get(&url(serve(vec![a]), "/")).1.len(), 16 << 20);
    }
}
