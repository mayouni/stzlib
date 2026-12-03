//! The pool's one job kind, 0: an HTTP GET, written on std::net for the job pool.zig gives Zig's `std.http.Client`.
//!
//! It answers what `client.fetch(.{ .method = .GET, .location = .{ .url = .. } })` answers: the response's status and
//! its whole body, after following up to three redirects; anything that goes wrong -- a URL that does not parse, a
//! scheme other than http, a connection refused, a response that cannot be read -- is a transport error. As in Zig
//! there is no timeout: a server that never answers holds its worker.
//!
//! Differences from Zig's client, each named in the group's report:
//! * https (and wss) is a transport error: the standard library has no TLS, where Zig's std carries its own;
//! * it asks for no compression (`accept-encoding: identity`), and a body a server compresses anyway is a transport
//!   error; Zig asks for gzip and deflate and inflates them;
//! * a URL with user information (`user:pass@host`) is a transport error; Zig sends it as Basic authorization;
//! * a response's head may be up to 64 KiB.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};

/// The redirects Zig's fetch follows for a GET (`@enumFromInt(3)`); one more is an error.
const MAX_REDIRECTS: u32 = 3;
const MAX_HEAD: usize = 64 * 1024;

/// Runs the GET of `url`: the status and the body, or (-1, "transport error").
pub fn get(url: &[u8]) -> (i32, Vec<u8>) {
    match fetch(url) {
        Ok((status, body)) => (i32::from(status), body),
        Err(()) => (-1, b"transport error".to_vec()),
    }
}

struct Target {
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
    if scheme != "http" && scheme != "ws" {
        // https and wss need TLS; any other scheme is not HTTP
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
    if authority.contains('@') {
        return None;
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
        None | Some("") => 80,
        Some(p) => p.parse::<u16>().ok()?,
    };
    Some(Target { host: host.to_string(), port, authority: authority.to_string(), path })
}

/// The URL a redirect's Location names, from the URL that answered it.
fn resolve(base: &Target, location: &str) -> String {
    if let Some((scheme, _)) = location.split_once("://") {
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return location.to_string();
        }
    }
    if let Some(rest) = location.strip_prefix("//") {
        return format!("http://{rest}");
    }
    if location.starts_with('/') {
        return format!("http://{}{}", base.authority, location);
    }
    let path = base.path.split('?').next().unwrap_or("/");
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    format!("http://{}{}{}", base.authority, dir, location)
}

fn fetch(url: &[u8]) -> Result<(u16, Vec<u8>), ()> {
    let mut target = parse_url(url).ok_or(())?;
    let mut redirects_left = MAX_REDIRECTS;
    loop {
        let (status, location, body) = one_request(&target)?;
        if (300..400).contains(&status) && status != 304 {
            if redirects_left == 0 {
                return Err(());
            }
            redirects_left -= 1;
            let next = resolve(&target, &location.ok_or(())?);
            target = parse_url(next.as_bytes()).ok_or(())?;
            continue;
        }
        return Ok((status, body));
    }
}

fn connect(t: &Target) -> Result<TcpStream, ()> {
    let addrs = (t.host.as_str(), t.port).to_socket_addrs().map_err(|_| ())?;
    for a in addrs {
        if let Ok(s) = TcpStream::connect(a) {
            return Ok(s);
        }
    }
    Err(())
}

/// The bytes of one connection, read as they are needed.
struct Wire {
    s: TcpStream,
    buf: Vec<u8>,
    pos: usize,
}

impl Wire {
    /// Reads more; false at the end of the stream.
    fn fill(&mut self) -> Result<bool, ()> {
        let mut tmp = [0u8; 16384];
        let n = self.s.read(&mut tmp).map_err(|_| ())?;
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

    fn rest(&mut self) -> Result<Vec<u8>, ()> {
        while self.fill()? {}
        Ok(self.buf[self.pos..].to_vec())
    }
}

/// One GET: the status, the Location header, the body.
fn one_request(t: &Target) -> Result<(u16, Option<String>, Vec<u8>), ()> {
    let mut s = connect(t)?;
    let req = format!(
        "GET {} HTTP/1.1\r\nhost: {}\r\nuser-agent: stz_pool\r\naccept-encoding: identity\r\nconnection: close\r\n\r\n",
        t.path, t.authority
    );
    s.write_all(req.as_bytes()).map_err(|_| ())?;
    let mut w = Wire { s, buf: Vec::new(), pos: 0 };

    // the status line: HTTP/1.0 or HTTP/1.1, a space, three digits
    let first = w.line()?;
    if first.len() < 12 || !(first.starts_with(b"HTTP/1.0 ") || first.starts_with(b"HTTP/1.1 ")) {
        return Err(());
    }
    let digits = &first[9..12];
    if !digits.iter().all(u8::is_ascii_digit) {
        return Err(());
    }
    let status = digits.iter().fold(0u16, |acc, d| acc * 10 + u16::from(d - b'0'));

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    let mut location: Option<String> = None;
    let mut head_bytes = first.len();
    loop {
        let l = w.line()?;
        head_bytes += l.len() + 2;
        if head_bytes > MAX_HEAD {
            return Err(());
        }
        if l.is_empty() {
            break;
        }
        let text = std::str::from_utf8(&l).map_err(|_| ())?;
        let Some((name, value)) = text.split_once(':') else { return Err(()) };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "content-length" => {
                let n = value.parse::<usize>().map_err(|_| ())?;
                if content_length.is_some_and(|c| c != n) {
                    return Err(());
                }
                content_length = Some(n);
            }
            "transfer-encoding" => {
                let v = value.to_ascii_lowercase();
                if v == "chunked" {
                    chunked = true;
                } else if v != "identity" {
                    return Err(());
                }
            }
            "content-encoding" => {
                if !value.eq_ignore_ascii_case("identity") {
                    return Err(());
                }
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
                // the trailer, up to its empty line
                while !w.line()?.is_empty() {}
                break;
            }
            body.extend_from_slice(&w.take(size)?);
            if !w.line()?.is_empty() {
                return Err(());
            }
        }
        body
    } else if let Some(n) = content_length {
        w.take(n)?
    } else {
        w.rest()?
    };
    Ok((status, location, body))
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
    fn transport_errors() {
        for u in [&b"not a url"[..], b"bad1", b"ftp://127.0.0.1/x", b"https://127.0.0.1/", b"http://", b"http://u@127.0.0.1/"] {
            assert_eq!(get(u), (-1, b"transport error".to_vec()), "{}", String::from_utf8_lossy(u));
        }
    }
}
